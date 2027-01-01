// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cradle-plane multilink: steering through zebra-rs
//! static routes (ED-08, patch 98; phase5-design
//! section 12.10).
//!
//! Cradle's forwarding is its own eBPF pipeline fed by
//! zebra-rs over the gRPC tee; it does not consult
//! kernel policy rules, so the kernel form's
//! `ip rule` / table steering ([`crate::kernelml`])
//! cannot compose with it. What cradle does consult is
//! zebra-rs's RIB: a static route in the zebra-rs
//! configuration document is teed into the eBPF
//! pipeline like every other route. The cradle form
//! therefore steers at route level through the
//! document the sync engine already owns — the
//! sync-engine-owned injection channel ED-08 waited
//! for:
//!
//! - the translator renders the multilink link/policy
//!   lines into the plan exactly as on the kernel
//!   plane (the steering input), with the same counted
//!   degradations (`wan-rx` has no route-level
//!   expression; `load-balancing` is ECMP multipath —
//!   zebra-rs distributes flows by hash, not packets);
//! - the desired set, the ml-core selection engine
//!   (SLA eligibility, hysteresis, best-effort), the
//!   quality monitor and the fail-safe discipline are
//!   the kernel form's, reused unchanged;
//! - a selection becomes a zebra-rs static route for
//!   the rule's classification prefix, merged into the
//!   plan's `routing_yaml` before the real target
//!   applies the document, so the document stays
//!   single-writer: the steering component composed
//!   into the target computes the merged document, the
//!   target applies it, and the resident loop only
//!   re-applies the same derived document when a
//!   selection changes (the kernel loop's discipline,
//!   one level up). The loop re-reads the applied
//!   state after computing and skips its apply if a
//!   sync landed meanwhile, so it never overwrites a
//!   newer plan with a stale derivation. An
//!   overlay-only change (carrier / monitor verdict /
//!   learned gateway, finding F61) is not the loop's
//!   to apply: it converges through the sync engine's
//!   runtime re-convergence into the real target,
//!   which re-applies the candidate-merged document
//!   when it differs from the saved one. The loop
//!   re-reads the overlay whenever a selection change
//!   makes it apply, so its document never reverts a
//!   candidate merge the re-convergence installed;
//! - the WAN default-route candidates (F60) merge
//!   into the same document first, as one static entry
//!   per family whose nexthops carry their effective
//!   metrics; a `::/0` / `0.0.0.0/0` steering selection
//!   then replaces the candidate entry when its
//!   nexthops are a subset of it, and retracting the
//!   rule restores the candidate entry from the base
//!   merge. The pinned zebra-rs static model has no
//!   interface leaf on a nexthop (measured F60:
//!   `unknown key interface`), so steering and
//!   candidate nexthops render address-only and zebra
//!   resolves the egress from its FIB;
//! - fallback `by-destination` omits the steering
//!   route (the normal RIB decides), fallback `drop`
//!   renders the nexthop-key `blackhole` discard form
//!   of zebra-rs's static-route model
//!   (`router/static/{ipv4,ipv6}/route`, verified
//!   against upstream `config-static.yang` at
//!   implementation time; acceptance by the pinned
//!   zebra-rs 26.12.1 is a Phase 6 live leg);
//! - overlapping rules share one FIB, unlike the
//!   kernel form's per-rule tables: the longest prefix
//!   wins by FIB construction, and two rules for the
//!   same prefix resolve to the first in evaluation
//!   order (priority, then rule ID), the other
//!   contributing nothing. A steering prefix that
//!   collides with an operator static route in the
//!   same plan is refused by name instead of silently
//!   replacing it;
//! - a link with no known next hop (a WAN interface
//!   without a gateway in the request) cannot be a
//!   zebra-rs nexthop — the model keys nexthops by
//!   address and has no interface-only form — so such
//!   a link is unusable for cradle steering (the
//!   translator discloses it); tunnel links steer
//!   toward the tunnel peer address, and the egress
//!   device is the kernel tunnel device, which is not
//!   an eBPF port (the tunnel verbs' standing cradle
//!   disclosure): whether cradle punts such a route to
//!   the kernel or drops it is exactly what the live
//!   leg must establish, and the register records it
//!   as unverified rather than claiming parity;
//! - a selection whose egress device is the
//!   management interface is refused (F5), and the
//!   merged document still passes the real target's
//!   nexthop preflight, so an unresolved steering
//!   gateway cannot leak onto the management path.
//!
//! Fail-safe mirrors the kernel form: stale quality is
//! never trusted, and after [`FAILSAFE_FAILURES`]
//! consecutive failed cycles the loop re-applies the
//! document without steering routes — stale steering
//! must not outlive the loop's knowledge. Retraction
//! is declarative: a plan without multilink rules
//! merges to its own document, which removes the
//! steering routes by absence (patch 85 discipline).

use crate::applier::Applier;
use crate::edge::{DataPlane, EdgePlan};
use crate::kernelml::{
    compute_selections, default_via_label, desired_from_plan, fresh_quality_view, load_state_from,
    monitor_view, now_unix, save_state_to, usable_map, CaptureFeed, KernelDesired, KernelMlState,
    LinkStateSource, QualitySample, SteeringEngine, SteeringSelection, FAILSAFE_FAILURES,
};
use crate::monitor::{IcmpProbe, ProbeTransport, QualityMonitor};
use crate::realtarget::{CmdOutput, CommandRunner, SystemRunner};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The state file's name in the agent state directory
/// (same shape as the kernel form's, separate file so
/// a plane change never mixes the two).
pub const STATE_FILE: &str = "cradle-multilink.json";

/// One steering route to merge into the zebra-rs
/// document: the rule's prefix and its selected
/// nexthops (empty nexthops with `blackhole` set is
/// the fallback-drop discard form).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteeringRoute {
    /// The classification destination prefix.
    pub prefix: String,
    /// Whether the prefix is IPv6.
    pub v6: bool,
    /// The selected nexthops (more than one is ECMP).
    pub hops: Vec<crate::kernelml::Nexthop>,
    /// Render the discard (`blackhole`) form.
    pub blackhole: bool,
}

/// The steering routes for one evaluation, in rule
/// evaluation order. `ByDestination` selections
/// contribute no route; two rules for the same prefix
/// resolve to the first in evaluation order (one FIB,
/// unlike the kernel form's per-rule tables).
pub fn steering_routes(
    desired: &KernelDesired,
    selections: &HashMap<String, SteeringSelection>,
) -> Vec<SteeringRoute> {
    let mut out: Vec<SteeringRoute> = Vec::new();
    for rule in &desired.rules {
        if out.iter().any(|route| route.prefix == rule.prefix) {
            continue;
        }
        match selections.get(&rule.rule_id) {
            Some(SteeringSelection::Forward(hops)) if !hops.is_empty() => {
                out.push(SteeringRoute {
                    prefix: rule.prefix.clone(),
                    v6: rule.v6,
                    hops: hops.clone(),
                    blackhole: false,
                });
            }
            Some(SteeringSelection::Drop) => {
                out.push(SteeringRoute {
                    prefix: rule.prefix.clone(),
                    v6: rule.v6,
                    hops: Vec::new(),
                    blackhole: true,
                });
            }
            _ => {}
        }
    }
    out
}

/// Renders one steering route in the zebra-rs static
/// YAML shape (`- prefix:` / `nexthop:` /
/// `- address:`), at route-list indentation. No
/// interface leaf: the pinned model rejects it
/// (`unknown key interface`, F60 probe), so the egress
/// is zebra's FIB resolution of the nexthop. The
/// discard form keys the nexthop by the `blackhole`
/// enumeration value, as upstream's model defines it.
fn render_route(route: &SteeringRoute) -> Vec<String> {
    let mut out = vec![format!("      - prefix: {}", route.prefix)];
    out.push("        nexthop:".to_string());
    if route.blackhole {
        out.push("        - address: blackhole".to_string());
    } else {
        for hop in &route.hops {
            // A hop without a via cannot be keyed in
            // the zebra-rs model; such links are
            // unusable for cradle steering and never
            // reach a selection (see `cradle_usable`).
            if let Some(via) = &hop.via {
                out.push(format!("        - address: {via}"));
            }
        }
    }
    out
}

/// Finds the line index of `needle` at exactly
/// `indent` spaces within `lines[start..end]`.
fn find_line(
    lines: &[String],
    start: usize,
    end: usize,
    indent: usize,
    needle: &str,
) -> Option<usize> {
    (start..end).find(|&idx| {
        let line = &lines[idx];
        line.len() - line.trim_start().len() == indent && line.trim() == needle
    })
}

/// The end of the block that starts at `start` (a line
/// at `indent`): the first following line indented no
/// deeper, or the end of the document.
fn block_end(lines: &[String], start: usize, indent: usize) -> usize {
    let mut idx = start + 1;
    while idx < lines.len() {
        let line = &lines[idx];
        if !line.trim().is_empty() && line.len() - line.trim_start().len() <= indent {
            break;
        }
        idx += 1;
    }
    idx
}

/// Merges steering routes into a plan's `routing_yaml`
/// (the translator's own rendering, whose shape this
/// merge relies on): routes land in
/// `router/static/{ipv4,ipv6}/route`, creating the
/// sections that do not exist yet and appending to the
/// ones that do. A steering prefix that already has
/// an operator static route in the same family is
/// refused by name — replacing an operator route
/// silently would be a second writer in effect. The
/// one exception is the IPv6 default (F57): the
/// translator itself renders a `::/0` entry from each
/// `gateway6`, and a `::/0` steering selection whose
/// nexthops are a subset of that entry's replaces it
/// -- steering the default is the rule's whole point,
/// and retracting the rule restores the derived entry
/// from the base plan on the next merge. A `::/0`
/// entry whose nexthops the selection does not cover
/// (an operator default through another gateway) is
/// still refused.
pub fn merge_steering_yaml(
    base: &[String],
    routes: &[SteeringRoute],
) -> Result<Vec<String>, String> {
    let mut lines: Vec<String> = base.to_vec();
    // F66: a routing document referencing the
    // forwarding VRF in the nested per-VRF form takes
    // steering routes under
    // `router/static/vrf[name=fwd]/{ipv4,ipv6}/route`,
    // two indent levels deeper, beside the candidates.
    // The top-level declaration rides `system_config`,
    // not this document (F71), so the nested reference
    // at indent 4 is the signal.
    let vrf_form = crate::defaultroute::has_nested_vrf_reference(&lines);
    let shift = if vrf_form { 2 } else { 0 };
    for route in routes {
        let family = if route.v6 { "ipv6:" } else { "ipv4:" };
        // Locate (or create) router/static/<family>/route.
        let router = match find_line(&lines, 0, lines.len(), 0, "router:") {
            Some(idx) => idx,
            None => {
                lines.push("router:".to_string());
                lines.len() - 1
            }
        };
        let router_end = block_end(&lines, router, 0);
        let static_idx = match find_line(&lines, router + 1, router_end, 2, "static:") {
            Some(idx) => idx,
            None => {
                lines.insert(router_end, "  static:".to_string());
                router_end
            }
        };
        let static_end = block_end(&lines, static_idx, 2);
        let (parent_idx, parent_indent) = if vrf_form {
            let vrf_idx = match find_line(&lines, static_idx + 1, static_end, 4, "vrf:") {
                Some(idx) => idx,
                None => {
                    lines.insert(static_end, "    vrf:".to_string());
                    static_end
                }
            };
            let vrf_end = block_end(&lines, vrf_idx, 3);
            let name_line = format!("- name: {}", crate::defaultroute::FORWARDING_VRF);
            let entry_idx = match find_line(&lines, vrf_idx + 1, vrf_end, 4, &name_line) {
                Some(idx) => idx,
                None => {
                    lines.insert(vrf_end, format!("    {name_line}"));
                    vrf_end
                }
            };
            (entry_idx, 4)
        } else {
            (static_idx, 2)
        };
        let parent_end = block_end(&lines, parent_idx, parent_indent - 1);
        let family_indent = parent_indent + 2;
        let family_idx = match find_line(&lines, parent_idx + 1, parent_end, family_indent, family)
        {
            Some(idx) => idx,
            None => {
                lines.insert(parent_end, format!("{}{family}", " ".repeat(family_indent)));
                parent_end
            }
        };
        let family_end = block_end(&lines, family_idx, family_indent);
        let route_indent = family_indent + 2;
        let route_idx = match find_line(&lines, family_idx + 1, family_end, route_indent, "route:")
        {
            Some(idx) => idx,
            None => {
                lines.insert(family_end, format!("{}route:", " ".repeat(route_indent)));
                family_end
            }
        };
        // Route entries sit at the same indent as the
        // `route:` key itself (YAML list style), so the
        // block ends at the first line shallower than
        // the entries, not at the first entry.
        let route_end = block_end(&lines, route_idx, route_indent - 1);
        // Conflict: an existing route entry for the
        // same prefix in this family.
        let prefix_line = format!("- prefix: {}", route.prefix);
        let mut insert_at = route_end;
        if let Some(existing) =
            find_line(&lines, route_idx + 1, route_end, route_indent, &prefix_line)
        {
            let entry_end = (existing + 1..route_end)
                .find(|&idx| {
                    let line = &lines[idx];
                    line.len() - line.trim_start().len() == route_indent
                        && line.trim_start().starts_with("- prefix:")
                })
                .unwrap_or(route_end);
            // The gateway6-derived default exception
            // (see the doc comment): replace the entry
            // only when every steering nexthop already
            // is one of its nexthops.
            let existing_hops: Vec<(String, Option<String>)> = {
                let mut hops: Vec<(String, Option<String>)> = Vec::new();
                for line in &lines[existing..entry_end] {
                    let trimmed = line.trim();
                    if let Some(value) = trimmed.strip_prefix("- address: ") {
                        hops.push((value.to_string(), None));
                    } else if let Some(value) = trimmed.strip_prefix("interface: ") {
                        if let Some(last) = hops.last_mut() {
                            last.1 = Some(value.to_string());
                        }
                    }
                }
                hops
            };
            let replaces_derived_default = (route.prefix == "::/0" || route.prefix == "0.0.0.0/0")
                && !route.blackhole
                && !route.hops.is_empty()
                && route.hops.iter().all(|hop| {
                    hop.via.as_ref().is_some_and(|via| {
                        existing_hops.iter().any(|(address, dev)| {
                            address == via && dev.as_deref().is_none_or(|dev| dev == hop.dev)
                        })
                    })
                });
            if !replaces_derived_default {
                return Err(format!(
                    "cradle multilink: steering prefix {} collides with an operator static route in the same plan; refusing to replace it",
                    route.prefix
                ));
            }
            lines.drain(existing..entry_end);
            insert_at = block_end(&lines, route_idx, route_indent - 1);
        }
        for (offset, line) in render_route(route).into_iter().enumerate() {
            lines.insert(insert_at + offset, format!("{}{line}", " ".repeat(shift)));
        }
    }
    Ok(lines)
}

/// The usable map for cradle steering: the kernel
/// form's operstate view, minus links with no known
/// next hop (no zebra-rs nexthop form keys them) and
/// minus the management interface (F5: steering must
/// never egress the management path; a selection that
/// still names it is refused in `converge`).
fn cradle_usable(
    desired: &KernelDesired,
    source: &mut dyn LinkStateSource,
    management: Option<&str>,
) -> HashMap<String, bool> {
    let mut usable = usable_map(desired, source);
    for link in &desired.links {
        let via_known = link
            .next_hop
            .parse::<std::net::IpAddr>()
            .is_ok_and(|addr| !addr.is_unspecified());
        if !via_known || management == Some(link.if_name.as_str()) {
            // Per link key (F57): an unknown IPv4 next
            // hop on a dual-stack interface must not
            // mark its IPv6 link unusable, or vice versa.
            usable.insert(link.key.clone(), false);
        }
    }
    usable
}

/// Refuses a selection set that egresses the
/// management interface. `cradle_usable` already
/// excludes it, so this is the belt to that brace: a
/// stale persisted selection must not slip through.
fn refuse_management_egress(
    selections: &HashMap<String, SteeringSelection>,
    management: Option<&str>,
) -> Result<(), String> {
    let Some(management) = management else {
        return Ok(());
    };
    for selection in selections.values() {
        if let SteeringSelection::Forward(hops) = selection {
            if hops.iter().any(|hop| hop.dev == management) {
                return Err(format!(
                    "cradle multilink: steering selection egresses the management interface {management}; refusing"
                ));
            }
        }
    }
    Ok(())
}

/// The cradle multilink component of the real target:
/// computes the merged zebra-rs document (the plan's
/// `routing_yaml` plus the current steering routes)
/// whenever a cradle plan is applied. Selections use
/// the steering loop's last fed quality when fresh;
/// the persisted state only advances after the merged
/// document is computed without refusal, mirroring the
/// kernel target's discipline. The caller applies the
/// returned document (single writer: the target).
pub struct CradleMultilinkTarget {
    state_dir: PathBuf,
    state: KernelMlState,
    link_states: Box<dyn LinkStateSource>,
    engine: SteeringEngine,
}

impl CradleMultilinkTarget {
    /// A target over `state_dir`, restoring the
    /// persisted steering state when present.
    pub fn load(state_dir: impl AsRef<Path>) -> Result<Self, String> {
        let state_dir = state_dir.as_ref().to_path_buf();
        let state = load_state_from(&state_dir, STATE_FILE)?;
        Ok(CradleMultilinkTarget {
            state_dir,
            state,
            link_states: Box::new(crate::kernelml::SysLinkState),
            engine: SteeringEngine::default(),
        })
    }

    /// A target with a scripted link-state source
    /// (tests).
    #[cfg(test)]
    pub(crate) fn with_link_states(
        state_dir: impl AsRef<Path>,
        link_states: Box<dyn LinkStateSource>,
    ) -> Result<Self, String> {
        let mut target = Self::load(state_dir)?;
        target.link_states = link_states;
        Ok(target)
    }

    /// The merged `routing_yaml` for `plan`: the plan's
    /// own lines with the current steering routes
    /// merged in. Non-cradle plans merge to themselves.
    /// `runner` answers the default-route lookups the
    /// override-default-route gate reads.
    pub fn merged_routing_yaml(
        &mut self,
        plan: &EdgePlan,
        runner: &mut dyn CommandRunner,
        management: Option<&str>,
    ) -> Result<Vec<String>, String> {
        if plan.dataplane != DataPlane::Cradle {
            return Ok(plan.routing_yaml.clone());
        }
        let snapshot = self.state.clone();
        let result = (|| {
            let desired = desired_from_plan(plan)?;
            let quality = fresh_quality_view(&self.state, now_unix());
            let usable = cradle_usable(&desired, &mut *self.link_states, management);
            let default4 = default_via_label(runner, &desired, false);
            let default6 = default_via_label(runner, &desired, true);
            let selections = compute_selections(
                &mut self.engine,
                &desired,
                &quality,
                &usable,
                (default4.as_deref(), default6.as_deref()),
            );
            refuse_management_egress(&selections, management)?;
            let runtime = crate::defaultroute::load_runtime_state(&self.state_dir);
            let (with_candidates, notes) = crate::defaultroute::merge_zebra_candidates(
                &plan.routing_yaml,
                &plan.default_routes,
                &runtime,
            );
            for note in notes {
                eprintln!("reflexion-agent: {note}");
            }
            let merged =
                merge_steering_yaml(&with_candidates, &steering_routes(&desired, &selections))?;
            self.state.desired = desired;
            self.state.selections = selections;
            save_state_to(&self.state_dir, STATE_FILE, &self.state)?;
            Ok(merged)
        })();
        if result.is_err() {
            self.state = snapshot;
        }
        result
    }
}

/// Judges one `vtyctl apply` outcome (finding F63).
/// The exit code alone cannot decide the result: a
/// rejected document (unknown key, YAML parse error)
/// still exits 0, printing `error reply: ...` on
/// stdout while the previous document stays running;
/// success prints `applied`. Measured on zebra-rs
/// 26.12.1 and 26.12.4 alike. The rejection is named
/// in the error (secret-redacted: a parse error may
/// echo a document line, and the document can carry
/// a BGP password).
pub(crate) fn check_apply_output(output: &CmdOutput) -> Result<(), String> {
    check(output, "vtyctl apply")?;
    for line in output.stdout.lines().chain(output.stderr.lines()) {
        let line = line.trim();
        if line.starts_with("error reply:") {
            return Err(format!(
                "vtyctl apply rejected the document: {}",
                crate::vppgen::redact_secrets(line)
            ));
        }
    }
    Ok(())
}

/// Verifies a zebra-rs readback against the applied
/// document: every top-level line of the document
/// must be present in the running config. The
/// readback is the native YAML form (`vtyctl show
/// "show running-config yaml"`); the vtysh form
/// returns CLI brace syntax in both pinned versions
/// and never contains the YAML lines (finding F63).
/// Section order in the readback is zebra-rs's own,
/// so presence is checked per line, not by position.
pub(crate) fn verify_readback(doc: &[&str], readback: &str) -> Result<(), String> {
    let present: Vec<&str> = readback.lines().collect();
    for line in doc {
        let key = line.trim();
        if key.is_empty() || line.starts_with([' ', '\t']) {
            continue; // only top-level lines are key lines
        }
        // F71: the forwarding VRF's top-level
        // declaration (`vrf:` / `- name: fwd` at indent
        // 0) must not be satisfied by a nested
        // reference in the readback (`router/static/
        // vrf:` and its `- name: fwd` entry at indent
        // 4): a readback carrying only the references
        // is a document whose declaration never landed,
        // and the trimmed match this replaces called it
        // verified. Other top-level lines keep the
        // trimmed match (section order and list-entry
        // indentation are zebra-rs's own, F63).
        let declaration_line =
            key == "vrf:" || key == format!("- name: {}", crate::defaultroute::FORWARDING_VRF);
        let found = present.iter().any(|seen| {
            seen.trim() == key && (!declaration_line || !seen.starts_with([' ', '\t']))
        });
        if !found {
            return Err(format!(
                "zebra-rs readback does not contain the applied line `{key}`"
            ));
        }
    }
    Ok(())
}

/// Applies one zebra-rs document (system config +
/// routing YAML) through `vtyctl`, with the real
/// target's readback discipline: the running config
/// must contain the document's top-level lines. An
/// empty document applies as `{}` (declarative
/// retraction, F5). The steering loop's writer; the
/// sync path applies through the real target instead.
fn apply_document(
    runner: &mut dyn CommandRunner,
    vtyctl: &Path,
    path: &Path,
    system_config: &[String],
    routing_yaml: &[String],
) -> Result<(), String> {
    let doc: Vec<&str> = system_config
        .iter()
        .chain(routing_yaml.iter())
        .map(String::as_str)
        .collect();
    let text = if doc.is_empty() {
        "{}\n".to_string()
    } else {
        let mut text = doc.join("\n");
        text.push('\n');
        text
    };
    let staging = path.with_extension("yaml.staging");
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&staging)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&staging, path)
    })();
    write.map_err(|err| format!("cannot stage zebra-rs document: {err}"))?;
    let vtyctl = vtyctl.display().to_string();
    let file = path.display().to_string();
    let output = runner.run(&[&vtyctl, "apply", "--filename", &file], None)?;
    check_apply_output(&output)?;
    let output = runner.run(&[&vtyctl, "show", "show running-config yaml"], None)?;
    check(&output, "vtyctl readback")?;
    verify_readback(&doc, &output.stdout)
}

fn check(output: &CmdOutput, what: &str) -> Result<(), String> {
    if output.success {
        Ok(())
    } else {
        Err(format!(
            "{what} failed: {}",
            if output.stderr.trim().is_empty() {
                output.stdout.trim()
            } else {
                output.stderr.trim()
            }
        ))
    }
}

/// One steering cycle (see [`spawn_cradle_steering`]).
/// Factored out of the thread so tests can drive it
/// with fakes. Applies the derived document only when
/// the selections changed since the last converged
/// state, and only if the applied plan did not change
/// under the computation.
#[allow(clippy::too_many_arguments)]
fn steering_cycle<P: ProbeTransport>(
    state_dir: &Path,
    applier: &Applier,
    runner: &mut dyn CommandRunner,
    link_states: &mut dyn LinkStateSource,
    monitor: &mut QualityMonitor<P>,
    engine: &mut SteeringEngine,
    vtyctl: &Path,
    management: Option<&str>,
) -> Result<(), String> {
    let mut stored = load_state_from(state_dir, STATE_FILE)?;
    let applied = applier.applied_state().map_err(|err| err.to_string())?;
    let Some(applied) = applied else {
        // No applied configuration: nothing may stay
        // steered. The document itself is the sync
        // engine's to retract; only the steering state
        // is cleared here.
        if !stored.desired.rules.is_empty() {
            stored = KernelMlState::default();
            save_state_to(state_dir, STATE_FILE, &stored)?;
        }
        return Ok(());
    };
    if applied.plan.dataplane != DataPlane::Cradle {
        return Ok(());
    }
    let desired = desired_from_plan(&applied.plan)?;
    // No steering rules: nothing for this loop to do.
    // Plain-DIA candidate changes from the overlay
    // still converge — through the sync engine's
    // runtime re-convergence into the real target
    // (F61), not through a second writer here.
    if desired.rules.is_empty() {
        if !stored.desired.rules.is_empty() {
            stored.desired = KernelDesired::default();
            stored.selections.clear();
            save_state_to(state_dir, STATE_FILE, &stored)?;
        }
        return Ok(());
    }
    // Probe and capture quality exactly as the kernel
    // loop does (the monitor feeds only while a
    // link-quality group exists).
    let view = monitor_view(&desired);
    let mut feed = CaptureFeed::new(&desired);
    monitor.cycle(&view, &mut feed)?;
    let now = now_unix();
    crate::monitor::publish_quality_snapshot(monitor, state_dir, now);
    for (if_name, values) in &feed.quality {
        stored.quality.insert(
            if_name.clone(),
            QualitySample {
                loss_pct: values.0,
                delay_ms: values.1,
                jitter_ms: values.2,
                at_unix: now,
            },
        );
    }
    let quality = fresh_quality_view(&stored, now);
    let usable = cradle_usable(&desired, link_states, management);
    let default4 = default_via_label(runner, &desired, false);
    let default6 = default_via_label(runner, &desired, true);
    let selections = compute_selections(
        engine,
        &desired,
        &quality,
        &usable,
        (default4.as_deref(), default6.as_deref()),
    );
    refuse_management_egress(&selections, management)?;
    // The gate is selection/desired change only: an
    // overlay-only change (F61) converges through the
    // sync engine's runtime re-convergence, not here,
    // so the document keeps one writer per cause. The
    // overlay is re-read inside the gate, so a
    // selection-driven apply carries the latest
    // candidate merge and never reverts it.
    if selections != stored.selections || desired != stored.desired {
        // A sync may have landed while probing: never
        // overwrite a newer plan with a stale
        // derivation. The next cycle re-derives from
        // whatever is applied then.
        let current = applier.applied_state().map_err(|err| err.to_string())?;
        let unchanged = current
            .as_ref()
            .is_some_and(|state| state.plan == applied.plan);
        if unchanged {
            let runtime = crate::defaultroute::load_runtime_state(state_dir);
            let (with_candidates, notes) = crate::defaultroute::merge_zebra_candidates(
                &applied.plan.routing_yaml,
                &applied.plan.default_routes,
                &runtime,
            );
            for note in notes {
                eprintln!("reflexion-agent: {note}");
            }
            let merged =
                merge_steering_yaml(&with_candidates, &steering_routes(&desired, &selections))?;
            apply_document(
                runner,
                vtyctl,
                &state_dir.join("zebra-config.yaml"),
                &applied.plan.system_config,
                &merged,
            )?;
        }
    }
    stored.desired = desired;
    stored.selections = selections;
    save_state_to(state_dir, STATE_FILE, &stored)?;
    Ok(())
}

/// The fail-safe retraction: re-apply the applied
/// plan's document without steering routes.
fn retract_steering(
    state_dir: &Path,
    applier: &Applier,
    runner: &mut dyn CommandRunner,
    vtyctl: &Path,
) -> Result<(), String> {
    let applied = applier.applied_state().map_err(|err| err.to_string())?;
    let Some(applied) = applied else {
        return Ok(());
    };
    if applied.plan.dataplane != DataPlane::Cradle {
        return Ok(());
    }
    // The fail-safe document keeps the plain-DIA
    // candidate defaults; only steering leaves.
    let runtime = crate::defaultroute::load_runtime_state(state_dir);
    let (with_candidates, _) = crate::defaultroute::merge_zebra_candidates(
        &applied.plan.routing_yaml,
        &applied.plan.default_routes,
        &runtime,
    );
    apply_document(
        runner,
        vtyctl,
        &state_dir.join("zebra-config.yaml"),
        &applied.plan.system_config,
        &with_candidates,
    )?;
    let mut stored = load_state_from(state_dir, STATE_FILE)?;
    stored.selections.clear();
    save_state_to(state_dir, STATE_FILE, &stored)
}

/// Spawns the production steering thread for the
/// cradle plane: every monitor tick it re-reads the
/// persisted applied state, probes the applied links
/// through the ML-07 quality monitor, re-evaluates the
/// selections with the shared ml-core eligibility,
/// and re-applies the derived zebra-rs document when
/// a selection changes. After [`FAILSAFE_FAILURES`]
/// consecutive failed cycles it retracts the steering
/// routes (see the module documentation).
pub fn spawn_cradle_steering(
    state_dir: PathBuf,
    vtyctl: PathBuf,
    management: Option<String>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let applier = match Applier::new(&state_dir) {
            Ok(applier) => applier,
            Err(err) => {
                eprintln!("cradle multilink steering: cannot open state dir: {err}");
                return;
            }
        };
        let mut runner = SystemRunner;
        let mut link_states = crate::kernelml::SysLinkState;
        let mut monitor = QualityMonitor::new(IcmpProbe::new());
        let mut engine = SteeringEngine::default();
        let mut failures = 0u32;
        loop {
            match steering_cycle(
                &state_dir,
                &applier,
                &mut runner,
                &mut link_states,
                &mut monitor,
                &mut engine,
                &vtyctl,
                management.as_deref(),
            ) {
                Ok(()) => failures = 0,
                Err(err) => {
                    failures += 1;
                    eprintln!("cradle multilink steering: cycle failed: {err}");
                    if failures >= FAILSAFE_FAILURES {
                        if let Err(err) =
                            retract_steering(&state_dir, &applier, &mut runner, &vtyctl)
                        {
                            eprintln!(
                                "cradle multilink steering: fail-safe retraction failed: {err}"
                            );
                        }
                        failures = 0;
                    }
                }
            }
            std::thread::sleep(crate::monitor::TICK);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edge::ControlPlane;
    use crate::kernelml::{KernelLink, KernelRule, Nexthop};

    fn hop(dev: &str, via: &str) -> Nexthop {
        Nexthop {
            dev: dev.to_string(),
            via: Some(via.to_string()),
        }
    }

    fn route(prefix: &str, v6: bool, hops: Vec<Nexthop>) -> SteeringRoute {
        SteeringRoute {
            prefix: prefix.to_string(),
            v6,
            hops,
            blackhole: false,
        }
    }

    #[test]
    fn merge_creates_the_router_static_tree() {
        let merged = merge_steering_yaml(
            &["system:".to_string(), "  ebpf:".to_string()],
            &[route(
                "10.50.0.0/16",
                false,
                vec![hop("eth1", "203.0.113.1")],
            )],
        )
        .unwrap();
        assert_eq!(
            merged.join("\n"),
            "system:\n  ebpf:\nrouter:\n  static:\n    ipv4:\n      route:\n      - prefix: 10.50.0.0/16\n        nexthop:\n        - address: 203.0.113.1"
        );
    }

    #[test]
    fn merge_targets_the_forwarding_vrf() {
        // F66 steering beside candidates in static/vrf[fwd].
        let base: Vec<String> = [
            "router:",
            "  static:",
            "    vrf:",
            "    - name: fwd",
            "      ipv4:",
            "        route:",
            "        - prefix: 0.0.0.0/0",
            "          nexthop:",
            "          - address: 203.0.113.1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let merged = merge_steering_yaml(
            &base,
            &[route(
                "10.50.0.0/16",
                false,
                vec![hop("eth1", "203.0.113.1")],
            )],
        )
        .unwrap();
        let text = merged.join("\n");
        assert!(
            text.contains(
                "        - prefix: 10.50.0.0/16\n          nexthop:\n          - address: 203.0.113.1"
            ),
            "{text}"
        );
    }

    #[test]
    fn merge_ignores_a_top_level_declaration_alone() {
        // F71: steering merges read `routing_yaml`,
        // which never carries the top-level declaration;
        // only the nested indent-4 reference selects
        // the per-VRF form.
        let base: Vec<String> = ["vrf:", "- name: fwd", "router:"]
            .iter()
            .map(|line| line.to_string())
            .collect();
        let merged = merge_steering_yaml(
            &base,
            &[route(
                "10.50.0.0/16",
                false,
                vec![hop("eth1", "203.0.113.1")],
            )],
        )
        .unwrap();
        let text = merged.join("\n");
        assert!(
            text.contains("  static:\n    ipv4:\n      route:\n      - prefix: 10.50.0.0/16"),
            "{text}"
        );
        assert!(!text.contains("    vrf:"), "{text}");
    }

    #[test]
    fn readback_nested_reference_does_not_satisfy_the_declaration() {
        // F71: a readback carrying only the nested
        // references is a declaration that never landed;
        // the trimmed match called it verified.
        let doc = ["vrf:", "- name: fwd", "router:"];
        let nested_only = "router:\n  static:\n    vrf:\n    - name: fwd\n";
        let err = verify_readback(&doc, nested_only).unwrap_err();
        assert!(err.contains("`vrf:`"), "{err}");
        let declared = "vrf:\n- name: fwd\nrouter:\n  static:\n    vrf:\n    - name: fwd\n";
        verify_readback(&doc, declared).unwrap();
    }

    #[test]
    fn merge_appends_beside_operator_routes_and_other_sections() {
        let base: Vec<String> = [
            "router:",
            "  static:",
            "    ipv4:",
            "      route:",
            "      - prefix: 10.20.0.0/16",
            "        nexthop:",
            "        - address: 192.0.2.1",
            "  ospf:",
            "    router-id: 10.0.0.1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let merged = merge_steering_yaml(
            &base,
            &[
                route(
                    "10.50.0.0/16",
                    false,
                    vec![hop("eth1", "203.0.113.1"), hop("eth2", "198.51.100.1")],
                ),
                SteeringRoute {
                    prefix: "2001:db8:50::/48".to_string(),
                    v6: true,
                    hops: vec![hop("eth1", "2001:db8::1")],
                    blackhole: false,
                },
                SteeringRoute {
                    prefix: "10.60.0.0/16".to_string(),
                    v6: false,
                    hops: Vec::new(),
                    blackhole: true,
                },
            ],
        )
        .unwrap();
        let text = merged.join("\n");
        // ECMP: both nexthops under one route entry,
        // appended inside the existing ipv4 list, the
        // ospf section untouched after it.
        assert!(text.contains(
            "      - prefix: 10.50.0.0/16\n        nexthop:\n        - address: 203.0.113.1\n        - address: 198.51.100.1\n      - prefix: 10.60.0.0/16\n        nexthop:\n        - address: blackhole"
        ), "{text}");
        assert!(text.contains("  ospf:\n    router-id: 10.0.0.1"), "{text}");
        // IPv6 gets its own family section.
        assert!(text.contains(
            "    ipv6:\n      route:\n      - prefix: 2001:db8:50::/48\n        nexthop:\n        - address: 2001:db8::1"
        ), "{text}");
    }

    #[test]
    fn merge_refuses_an_operator_route_collision_by_name() {
        let base: Vec<String> = [
            "router:",
            "  static:",
            "    ipv4:",
            "      route:",
            "      - prefix: 10.50.0.0/16",
            "        nexthop:",
            "        - address: 192.0.2.1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let err = merge_steering_yaml(
            &base,
            &[route(
                "10.50.0.0/16",
                false,
                vec![hop("eth1", "203.0.113.1")],
            )],
        )
        .unwrap_err();
        assert!(err.contains("10.50.0.0/16"), "{err}");
        assert!(err.contains("operator static route"), "{err}");
    }

    fn desired() -> KernelDesired {
        KernelDesired {
            links: vec![
                KernelLink {
                    key: "pci:1".to_string(),
                    if_name: "eth1".to_string(),
                    next_hop: "203.0.113.1".to_string(),
                    labels: vec!["gold".to_string()],
                },
                KernelLink {
                    key: "pci:2".to_string(),
                    if_name: "eth2".to_string(),
                    next_hop: "0.0.0.0".to_string(),
                    labels: vec!["backup".to_string()],
                },
            ],
            rules: vec![KernelRule {
                rule_id: "mlr1".to_string(),
                v6: false,
                prefix: "10.50.0.0/16".to_string(),
                priority: 10,
                fallback_drop: false,
                order: "priority".to_string(),
                override_route: true,
                class: "default".to_string(),
                requirements: None,
                groups: vec![(
                    "priority".to_string(),
                    vec!["backup".to_string(), "gold".to_string()],
                )],
            }],
            ingress: Vec::new(),
        }
    }

    #[derive(Default)]
    struct AllUsable;
    impl LinkStateSource for AllUsable {
        fn usable(&mut self, _if_name: &str) -> bool {
            true
        }
    }

    #[test]
    fn a_link_without_a_next_hop_is_unusable_for_cradle_steering() {
        // eth2 (backup, first in the group) has no
        // gateway: no zebra-rs nexthop form keys it, so
        // selection falls to gold on eth1.
        let desired = desired();
        let usable = cradle_usable(&desired, &mut AllUsable, None);
        assert_eq!(usable.get("pci:2"), Some(&false));
        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable,
            (None, None),
        );
        let routes = steering_routes(&desired, &selections);
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].hops, vec![hop("eth1", "203.0.113.1")]);
    }

    #[test]
    fn dual_stack_unknown_ipv4_next_hop_does_not_poison_the_v6_link() {
        // F57: eth1's IPv4 link has no known next hop
        // (unusable for cradle steering), its IPv6 link
        // (gateway6) on the same interface stays usable
        // and steers with the link-local nexthop
        // (address-only in the document: the pinned
        // model has no interface leaf, F60).
        let mut desired = desired();
        desired.links[0].next_hop = "0.0.0.0".to_string();
        desired.links.push(KernelLink {
            key: "pci:1#v6".to_string(),
            if_name: "eth1".to_string(),
            next_hop: "fe80::1".to_string(),
            labels: vec!["gold".to_string()],
        });
        desired.rules.push(KernelRule {
            rule_id: "mlr6".to_string(),
            v6: true,
            prefix: "2001:db8:1::/48".to_string(),
            priority: 10,
            fallback_drop: false,
            order: "priority".to_string(),
            override_route: false,
            class: "default".to_string(),
            requirements: None,
            groups: vec![("priority".to_string(), vec!["gold".to_string()])],
        });
        let usable = cradle_usable(&desired, &mut AllUsable, None);
        assert_eq!(usable.get("pci:1"), Some(&false));
        assert_eq!(usable.get("pci:1#v6"), Some(&true));
        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable,
            (None, None),
        );
        let routes = steering_routes(&desired, &selections);
        let v6_route = routes.iter().find(|r| r.v6).unwrap();
        assert_eq!(v6_route.hops, vec![hop("eth1", "fe80::1")]);
        let merged = merge_steering_yaml(&[], &routes).unwrap();
        let text = merged.join("\n");
        assert!(text.contains("- prefix: 2001:db8:1::/48"), "{text}");
        assert!(text.contains("- address: fe80::1"), "{text}");
        assert!(!text.contains("interface:"), "{text}");
    }

    #[test]
    fn steering_the_default_replaces_only_the_gateway6_derived_entry() {
        // F57: the translator's gateway6-derived ::/0
        // entry (two nexthops) is replaced by a ::/0
        // steering selection over one of them; an
        // operator ::/0 through another gateway is
        // refused by name.
        let base: Vec<String> = [
            "router:",
            "  static:",
            "    ipv6:",
            "      route:",
            "      - prefix: ::/0",
            "        nexthop:",
            "        - address: fe80::1",
            "          interface: eth1",
            "        - address: 2001:db8:2::1",
            "          interface: eth2",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let merged =
            merge_steering_yaml(&base, &[route("::/0", true, vec![hop("eth1", "fe80::1")])])
                .unwrap();
        let text = merged.join("\n");
        assert_eq!(text.matches("- prefix: ::/0").count(), 1, "{text}");
        assert!(text.contains("- address: fe80::1"), "{text}");
        assert!(!text.contains("2001:db8:2::1"), "{text}");
        // Retracting the rule restores the derived
        // entry: merging no routes returns the base.
        assert_eq!(merge_steering_yaml(&base, &[]).unwrap(), base);
        // Operator default elsewhere: refused.
        let err = merge_steering_yaml(&base, &[route("::/0", true, vec![hop("eth3", "fe80::9")])])
            .unwrap_err();
        assert!(err.contains("::/0"), "{err}");
        assert!(err.contains("operator static route"), "{err}");
    }

    #[test]
    fn management_egress_is_excluded_and_refused() {
        let desired = desired();
        let usable = cradle_usable(&desired, &mut AllUsable, Some("eth1"));
        assert_eq!(usable.get("pci:1"), Some(&false));
        let mut selections = HashMap::new();
        selections.insert(
            "mlr1".to_string(),
            SteeringSelection::Forward(vec![hop("eth1", "203.0.113.1")]),
        );
        let err = refuse_management_egress(&selections, Some("eth1")).unwrap_err();
        assert!(err.contains("management interface eth1"), "{err}");
    }

    #[test]
    fn same_prefix_rules_resolve_to_the_first_in_evaluation_order() {
        let mut desired = desired();
        let mut second = desired.rules[0].clone();
        second.rule_id = "mlr2".to_string();
        second.priority = 20;
        desired.rules.push(second);
        let mut selections = HashMap::new();
        selections.insert(
            "mlr1".to_string(),
            SteeringSelection::Forward(vec![hop("eth1", "203.0.113.1")]),
        );
        selections.insert("mlr2".to_string(), SteeringSelection::Drop);
        let routes = steering_routes(&desired, &selections);
        assert_eq!(routes.len(), 1);
        assert!(!routes[0].blackhole);
    }

    /// A runner that answers the default-route lookups
    /// with no default and records vtyctl applies.
    #[derive(Default)]
    struct FakeRunner {
        calls: Vec<Vec<String>>,
        /// Scripted `vtyctl apply` stdout (default the
        /// measured success shape, `applied`).
        apply_stdout: Option<String>,
        /// Scripted readback stdout.
        readback_stdout: Option<String>,
    }
    impl CommandRunner for FakeRunner {
        fn run(&mut self, argv: &[&str], _stdin: Option<&str>) -> Result<CmdOutput, String> {
            self.calls
                .push(argv.iter().map(|s| s.to_string()).collect());
            if argv.get(1) == Some(&"apply") {
                return Ok(CmdOutput::ok(
                    self.apply_stdout
                        .clone()
                        .unwrap_or_else(|| "applied\n".to_string()),
                ));
            }
            if argv.contains(&"show") {
                return Ok(CmdOutput::ok(
                    self.readback_stdout
                        .clone()
                        .unwrap_or_else(|| "system:\nrouter:\n".to_string()),
                ));
            }
            Ok(CmdOutput::ok(""))
        }
    }

    fn cradle_plan() -> EdgePlan {
        EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Cradle,
            system_config: vec!["system:".to_string()],
            routing_yaml: Vec::new(),
            vpp_api: vec![
                "acl ml-mlr1 permit src any sport any dst 10.50.0.0/16 proto any dport any".to_string(),
                "multilink link add pci:1 labels gold via 203.0.113.1 if eth1".to_string(),
                "multilink policy rule mlr1 priority 10 acl ml-mlr1 fallback by-destination order priority attach lan-rx override-default-route true class default groups priority:gold requirements -".to_string(),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn converge_merges_the_steering_route_into_the_document() {
        let dir = tempfile::tempdir().unwrap();
        let mut target =
            CradleMultilinkTarget::with_link_states(dir.path(), Box::new(AllUsable)).unwrap();
        let mut runner = FakeRunner::default();
        let merged = target
            .merged_routing_yaml(&cradle_plan(), &mut runner, Some("mgmt0"))
            .unwrap();
        let text = merged.join("\n");
        assert!(text.contains("- prefix: 10.50.0.0/16"), "{text}");
        assert!(text.contains("- address: 203.0.113.1"), "{text}");
        // State persisted for the loop.
        let stored = load_state_from(dir.path(), STATE_FILE).unwrap();
        assert_eq!(stored.desired.rules.len(), 1);
        // A plan without rules merges to itself:
        // retraction by absence.
        let mut empty = cradle_plan();
        empty.vpp_api.clear();
        let merged = target
            .merged_routing_yaml(&empty, &mut runner, Some("mgmt0"))
            .unwrap();
        assert!(merged.is_empty(), "{merged:?}");
    }

    /// The measured native-YAML readback (zebra-rs
    /// 26.12.4 probe, byte-identical on 26.12.1):
    /// sections in zebra-rs's own order — bridge,
    /// interface, prefix-set, policy, router, system —
    /// not the document's.
    const MEASURED_YAML_READBACK: &str = "bridge:\n- name: br1\ninterface:\n- if-name: lo\n  ebpf:\n    enabled: true\nprefix-set:\n- name: ps1\n  prefixes:\n  - prefix: 10.0.0.0/8\npolicy:\n- name: pol1\n  entry:\n  - number: 10\n    match:\n      prefix-set: ps1\n    action: permit\nrouter:\n  ospf:\n    area:\n    - area-id: 0.0.0.0\n      interface:\n      - if-name: lo\n        enabled: true\n    router-id: 1.2.3.4\n  static:\n    ipv4:\n      route:\n      - prefix: 0.0.0.0/0\n        nexthop:\n        - address: 127.0.0.1\n          metric: 100\n        - address: 127.0.0.2\n          metric: 200\nsystem:\n  ebpf:\n    enabled: true\n";

    fn zebra_doc() -> (Vec<String>, Vec<String>) {
        (
            vec![
                "system:".to_string(),
                "  ebpf:".to_string(),
                "    enabled: true".to_string(),
            ],
            vec![
                "interface:".to_string(),
                "- if-name: lo".to_string(),
                "bridge:".to_string(),
                "- name: br1".to_string(),
                "prefix-set:".to_string(),
                "- name: ps1".to_string(),
                "policy:".to_string(),
                "- name: pol1".to_string(),
                "router:".to_string(),
            ],
        )
    }

    #[test]
    fn apply_document_verifies_the_native_yaml_readback() {
        // F63: the readback argv is the native form
        // and the measured YAML (sections reordered)
        // verifies against the document.
        let dir = tempfile::tempdir().unwrap();
        let (system, routing) = zebra_doc();
        let mut runner = FakeRunner {
            readback_stdout: Some(MEASURED_YAML_READBACK.to_string()),
            ..Default::default()
        };
        apply_document(
            &mut runner,
            Path::new("/usr/bin/vtyctl"),
            &dir.path().join("zebra-config.yaml"),
            &system,
            &routing,
        )
        .unwrap();
        assert_eq!(
            runner.calls,
            vec![
                vec![
                    "/usr/bin/vtyctl".to_string(),
                    "apply".to_string(),
                    "--filename".to_string(),
                    dir.path().join("zebra-config.yaml").display().to_string(),
                ],
                vec![
                    "/usr/bin/vtyctl".to_string(),
                    "show".to_string(),
                    "show running-config yaml".to_string(),
                ],
            ]
        );
    }

    #[test]
    fn brace_form_readback_fails_verification() {
        // F63: the vtysh brace form (what the old
        // readback argv returned on both versions)
        // contains none of the YAML top-level lines.
        let dir = tempfile::tempdir().unwrap();
        let (system, routing) = zebra_doc();
        let mut runner = FakeRunner {
            readback_stdout: Some(
                "bridge br1;\ninterface lo {\n  ebpf {\n    enabled true;\n  }\n}\nsystem {\n  ebpf {\n    enabled true;\n  }\n}\n"
                    .to_string(),
            ),
            ..Default::default()
        };
        let err = apply_document(
            &mut runner,
            Path::new("/usr/bin/vtyctl"),
            &dir.path().join("zebra-config.yaml"),
            &system,
            &routing,
        )
        .unwrap_err();
        assert!(err.contains("does not contain the applied line"), "{err}");
    }

    #[test]
    fn error_reply_apply_fails_even_with_a_complete_readback() {
        // F63: `vtyctl apply` exits 0 on a rejected
        // document, printing `error reply: ...`; the
        // previous document stays running, so even a
        // readback containing every line must not
        // pass — the rejection itself fails the apply,
        // named.
        let dir = tempfile::tempdir().unwrap();
        let (system, routing) = zebra_doc();
        let mut runner = FakeRunner {
            apply_stdout: Some(
                "error reply: line 19: router bgp afi-safi ipv4 redistribute: unknown key `kernel`\n"
                    .to_string(),
            ),
            readback_stdout: Some(MEASURED_YAML_READBACK.to_string()),
            ..Default::default()
        };
        let err = apply_document(
            &mut runner,
            Path::new("/usr/bin/vtyctl"),
            &dir.path().join("zebra-config.yaml"),
            &system,
            &routing,
        )
        .unwrap_err();
        assert!(err.contains("error reply:"), "{err}");
        assert!(err.contains("unknown key `kernel`"), "{err}");
    }
}
