// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `fwabf` CLI: the grammar the original agent emits
//! (measured from `fwutils.py`, `fwmultilink.py`,
//! `fwpolicies.py`, `fwwan_monitor.py` and
//! `fwtunnel_stats.py`), plus the `quality-requirements`
//! extension of design section 9.4 and `show` dumps in the
//! original's spirit.
//!
//! Every handler parses its arguments into `ml-core` values
//! and calls the shared control-plane operations in
//! [`crate::control`], so the CLI and the binary API cannot
//! drift apart.

use std::ffi::CString;
use std::net::IpAddr;

use ml_core::{
    Fallback, Family, Group, GroupOrder, Metric, Policy, Requirement, RequirementOverride,
};
use vpp_plugin::vlib::BarrierHeldMainRef;
use vpp_plugin::vlib_cli_command;
use vpp_plugin::vnet::types::SwIfIndex;
use vpp_plugin::vppinfra::error::ErrorStack;

use crate::control;
use crate::state::with_state;

/// Prints one line to the CLI session.
fn out(vm: &mut BarrierHeldMainRef, text: &str) {
    let Ok(text) = CString::new(text) else {
        return;
    };
    // SAFETY: vlib_cli_output is VPP's CLI print function;
    // vm is the CLI's main, and the format and argument are
    // NUL-terminated C strings that outlive the call.
    unsafe {
        vpp_plugin::bindings::vlib_cli_output(
            vm.as_ptr(),
            c"%s".as_ptr().cast_mut(),
            text.as_ptr(),
        );
    }
}

fn bad(msg: impl Into<String>) -> ErrorStack {
    ErrorStack::msg(msg.into())
}

/// A whitespace-token cursor with the parse errors CLI
/// handlers report.
struct Tokens<'a> {
    toks: Vec<&'a str>,
    pos: usize,
}

impl<'a> Tokens<'a> {
    fn new(input: &'a str) -> Self {
        Tokens {
            toks: input.split_whitespace().collect(),
            pos: 0,
        }
    }

    fn next(&mut self) -> Result<&'a str, ErrorStack> {
        let tok = self.toks.get(self.pos).copied();
        match tok {
            Some(t) => {
                self.pos += 1;
                Ok(t)
            }
            None => Err(bad("unexpected end of command")),
        }
    }

    fn peek(&self) -> Option<&'a str> {
        self.toks.get(self.pos).copied()
    }

    fn expect(&mut self, want: &str) -> Result<(), ErrorStack> {
        let got = self.next()?;
        if got == want {
            Ok(())
        } else {
            Err(bad(format!("expected '{want}', got '{got}'")))
        }
    }

    fn u32(&mut self) -> Result<u32, ErrorStack> {
        let tok = self.next()?;
        tok.parse()
            .map_err(|_| bad(format!("invalid number '{tok}'")))
    }

    fn f64(&mut self) -> Result<f64, ErrorStack> {
        let tok = self.next()?;
        tok.parse()
            .map_err(|_| bad(format!("invalid number '{tok}'")))
    }

    fn labels(&mut self) -> Result<Vec<u8>, ErrorStack> {
        let tok = self.next()?;
        tok.split(',')
            .map(|p| {
                p.parse::<u8>()
                    .map_err(|_| bad(format!("invalid label id '{p}'")))
            })
            .collect()
    }

    fn done(&self) -> Result<(), ErrorStack> {
        match self.toks.get(self.pos) {
            None => Ok(()),
            Some(t) => Err(bad(format!("unrecognised option '{t}'"))),
        }
    }
}

fn parse_if(vm: &BarrierHeldMainRef, name: &str) -> Result<u32, ErrorStack> {
    let idx =
        SwIfIndex::parse(vm, name).map_err(|_| bad(format!("invalid interface name '{name}'")))?;
    Ok(u32::from(idx))
}

fn parse_ip(tok: &str) -> Result<IpAddr, ErrorStack> {
    tok.parse()
        .map_err(|_| bad(format!("invalid IP address '{tok}'")))
}

// ----------------------------------------------------------------
// fwabf link add|del label <id,...> via <next-hop> <interface>
// ----------------------------------------------------------------

#[vlib_cli_command(
    path = "fwabf link",
    short_help = "fwabf link add|del label <id,...> via <next-hop> <interface>"
)]
fn link_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    let mut t = Tokens::new(input);
    let is_add = match t.next()? {
        "add" => true,
        "del" => false,
        other => return Err(bad(format!("expected add|del, got '{other}'"))),
    };
    t.expect("label")?;
    let labels = t.labels()?;
    t.expect("via")?;
    let next_hop = parse_ip(t.next()?)?;
    let if_index = parse_if(vm, t.next()?)?;
    t.done()?;
    let r = if is_add {
        control::add_link(labels, next_hop, if_index)
    } else {
        control::del_link(labels, next_hop, if_index)
    };
    r.map_err(bad)
}

// ----------------------------------------------------------------
// fwabf policy add|del id <id> [acl <idx>]
//   [override_default_route] [class <name>] action
//   [fallback drop] [select_group random]
//   group <n> [random|quality] labels <id,...> [group ...]
//
// The original's emitted form has the literal separator
// "action" before the fallback/order tokens; the class
// profile is the section 9.4 extension. "action" is
// accepted but not required, matching the grammar summary
// in design section 2.2.
// ----------------------------------------------------------------

#[vlib_cli_command(
    path = "fwabf policy",
    short_help = "fwabf policy add|del id <id> [acl <idx>] [override_default_route] [class <name>] action [fallback drop] [select_group random] group <n> [random|quality] labels <id,...> [group ...]"
)]
fn policy_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    let mut t = Tokens::new(input);
    let is_add = match t.next()? {
        "add" => true,
        "del" => false,
        other => return Err(bad(format!("expected add|del, got '{other}'"))),
    };
    t.expect("id")?;
    let id = t.u32()?;
    let mut policy = Policy::new(id, Vec::new());

    // Option tokens up to the first group.
    loop {
        match t.peek() {
            None => break,
            Some("group") => break,
            Some("acl") => {
                t.next()?;
                policy.acl_index = Some(t.u32()?);
            }
            Some("override_default_route") => {
                t.next()?;
                policy.override_default_route = true;
            }
            Some("class") => {
                t.next()?;
                policy.class = t.next()?.to_string();
            }
            Some("action") => {
                t.next()?;
            }
            Some("fallback") => {
                t.next()?;
                match t.next()? {
                    "drop" => policy.fallback = Fallback::Drop,
                    "by-destination" => policy.fallback = Fallback::ByDestination,
                    other => return Err(bad(format!("invalid fallback '{other}'"))),
                }
            }
            Some("select_group") => {
                t.next()?;
                match t.next()? {
                    "random" => policy.select_group_random = true,
                    other => {
                        return Err(bad(format!("invalid select_group value '{other}'")));
                    }
                }
            }
            Some(other) => return Err(bad(format!("unrecognised option '{other}'"))),
        }
    }

    // Groups: group <n> [random|quality] labels <id,...>
    while t.peek() == Some("group") {
        t.next()?;
        let _group_no = t.u32()?;
        let order = match t.peek() {
            Some("random") => {
                t.next()?;
                GroupOrder::LoadBalancing
            }
            Some("quality") => {
                t.next()?;
                GroupOrder::LinkQuality
            }
            _ => GroupOrder::Priority,
        };
        t.expect("labels")?;
        let labels = t.labels()?;
        policy.groups.push(Group { order, labels });
    }
    t.done()?;

    if is_add {
        control::add_policy(policy).map_err(bad)
    } else {
        control::del_policy(vm, id).map_err(bad)
    }
}

// ----------------------------------------------------------------
// fwabf attach ip4 add|del policy <id> priority <prio> <interface>
// fwabf attach ip6 add|del policy <id> priority <prio> <interface>
//   (the ip6 form is the ML-02 extension; the original has
//   ip4 only)
// ----------------------------------------------------------------

fn attach_impl(vm: &mut BarrierHeldMainRef, input: &str, family: Family) -> Result<(), ErrorStack> {
    let mut t = Tokens::new(input);
    let is_add = match t.next()? {
        "add" => true,
        "del" => false,
        other => return Err(bad(format!("expected add|del, got '{other}'"))),
    };
    t.expect("policy")?;
    let policy_id = t.u32()?;
    t.expect("priority")?;
    let priority = t.u32()?;
    let if_index = parse_if(vm, t.next()?)?;
    t.done()?;
    let r = if is_add {
        control::attach(vm, if_index, policy_id, priority, family)
    } else {
        control::detach(vm, if_index, policy_id, family)
    };
    r.map_err(bad)
}

#[vlib_cli_command(
    path = "fwabf attach ip4",
    short_help = "fwabf attach ip4 add|del policy <id> priority <prio> <interface>"
)]
fn attach_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    attach_impl(vm, input, Family::V4)
}

#[vlib_cli_command(
    path = "fwabf attach ip6",
    short_help = "fwabf attach ip6 add|del policy <id> priority <prio> <interface>"
)]
fn attach6_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    attach_impl(vm, input, Family::V6)
}

// ----------------------------------------------------------------
// fwabf quality <interface> [loss <pct>] [delay <ms>] [jitter <ms>]
// The original's monitors always send all three; any subset
// is accepted and merged with the values fed before.
// ----------------------------------------------------------------

#[vlib_cli_command(
    path = "fwabf quality",
    short_help = "fwabf quality <interface> loss <pct> delay <ms> jitter <ms>"
)]
fn quality_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    quality_impl(vm, input, Family::V4)
}

#[vlib_cli_command(
    path = "fwabf quality ip6",
    short_help = "fwabf quality ip6 <interface> loss <pct> delay <ms> jitter <ms>"
)]
fn quality6_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    quality_impl(vm, input, Family::V6)
}

fn quality_impl(
    vm: &mut BarrierHeldMainRef,
    input: &str,
    family: Family,
) -> Result<(), ErrorStack> {
    let mut t = Tokens::new(input);
    let if_index = parse_if(vm, t.next()?)?;
    let (mut loss, mut delay, mut jitter) = (None, None, None);
    while t.peek().is_some() {
        match t.next()? {
            "loss" => loss = Some(t.f64()?),
            "delay" => delay = Some(t.f64()?),
            "jitter" => jitter = Some(t.f64()?),
            other => return Err(bad(format!("unrecognised option '{other}'"))),
        }
    }
    control::set_quality(if_index, family, loss, delay, jitter).map_err(bad)
}

// ----------------------------------------------------------------
// fwabf quality-requirements class <name>
//   [rtt <ms>|none] [loss <pct>|none] [jitter <ms>|none]
//   [metric loss|delay|jitter]
// fwabf quality-requirements policy <id>
//   [rtt <ms>|none] [loss <pct>|none] [jitter <ms>|none]
//   [metric loss|delay|jitter]
// fwabf quality-requirements policy <id> clear
//   (the policy forms are the ML-03 extension: a partial
//   override merged over the policy's class profile;
//   only the stated fields are overridden, `none` makes
//   a metric non-binding for that policy)
// ----------------------------------------------------------------

fn ceiling(t: &mut Tokens) -> Result<Option<f64>, ErrorStack> {
    match t.next()? {
        "none" => Ok(None),
        tok => tok
            .parse()
            .map(Some)
            .map_err(|_| bad(format!("invalid number '{tok}'"))),
    }
}

#[vlib_cli_command(
    path = "fwabf quality-requirements",
    short_help = "fwabf quality-requirements class <name>|policy <id> [clear] [rtt <ms>|none] [loss <pct>|none] [jitter <ms>|none] [metric loss|delay|jitter]"
)]
fn quality_requirements_command(
    _vm: &mut BarrierHeldMainRef,
    input: &str,
) -> Result<(), ErrorStack> {
    let mut t = Tokens::new(input);
    match t.next()? {
        "class" => {
            let class = t.next()?.to_string();
            let mut req: Requirement = with_state(|s| s.engine.requirements().get(&class));
            while t.peek().is_some() {
                match t.next()? {
                    "rtt" => req.max_delay_ms = ceiling(&mut t)?,
                    "loss" => req.max_loss_pct = ceiling(&mut t)?,
                    "jitter" => req.max_jitter_ms = ceiling(&mut t)?,
                    "metric" => {
                        req.metric = match t.next()? {
                            "loss" => Metric::Loss,
                            "delay" => Metric::Delay,
                            "jitter" => Metric::Jitter,
                            other => return Err(bad(format!("invalid metric '{other}'"))),
                        };
                    }
                    other => return Err(bad(format!("unrecognised option '{other}'"))),
                }
            }
            control::set_requirement(&class, req).map_err(bad)
        }
        "policy" => {
            let policy_id = t.u32()?;
            if t.peek() == Some("clear") {
                t.next()?;
                t.done()?;
                return control::set_policy_requirement(policy_id, None).map_err(bad);
            }
            let mut over = RequirementOverride::default();
            while t.peek().is_some() {
                match t.next()? {
                    "rtt" => over.max_delay_ms = Some(ceiling(&mut t)?),
                    "loss" => over.max_loss_pct = Some(ceiling(&mut t)?),
                    "jitter" => over.max_jitter_ms = Some(ceiling(&mut t)?),
                    "metric" => {
                        over.metric = Some(match t.next()? {
                            "loss" => Metric::Loss,
                            "delay" => Metric::Delay,
                            "jitter" => Metric::Jitter,
                            other => return Err(bad(format!("invalid metric '{other}'"))),
                        });
                    }
                    other => return Err(bad(format!("unrecognised option '{other}'"))),
                }
            }
            if over.is_empty() {
                return Err(bad(
                    "no override fields given (state rtt/loss/jitter/metric, or clear)",
                ));
            }
            control::set_policy_requirement(policy_id, Some(over)).map_err(bad)
        }
        other => Err(bad(format!("expected class|policy, got '{other}'"))),
    }
}

// ----------------------------------------------------------------
// fwabf link-state <interface> up|down|clear
//   (carrier-down failover extension: feed the host
//   netdev's carrier for an interface; the datapath ANDs
//   a fresh feed into the hardware link flag, a feed
//   stale by 5 s is ignored, clear removes it)
// show fwabf link-state
// ----------------------------------------------------------------

#[vlib_cli_command(
    path = "fwabf link-state",
    short_help = "fwabf link-state <interface> up|down|clear"
)]
fn link_state_command(vm: &mut BarrierHeldMainRef, input: &str) -> Result<(), ErrorStack> {
    let mut t = Tokens::new(input);
    let if_index = parse_if(vm, t.next()?)?;
    let state = match t.next()? {
        "up" => Some(true),
        "down" => Some(false),
        "clear" => None,
        other => return Err(bad(format!("expected up|down|clear, got '{other}'"))),
    };
    t.done()?;
    control::set_link_state(if_index, state).map_err(bad)
}

#[vlib_cli_command(path = "show fwabf link-state", short_help = "show fwabf link-state")]
fn show_link_state_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    for entry in control::link_state_dump() {
        out(
            vm,
            &format!(
                "fwabf: link-state {} host-carrier {} age {}ms {}",
                SwIfIndex::new(entry.if_index).display(vm),
                if entry.host_carrier_up { "up" } else { "down" },
                entry.age_ms,
                if entry.fresh { "fresh" } else { "stale" }
            ),
        );
    }
    Ok(())
}

// ----------------------------------------------------------------
// show commands
// ----------------------------------------------------------------

fn show_policy_impl(vm: &mut BarrierHeldMainRef, family: Family) -> Result<(), ErrorStack> {
    let lines: Vec<String> = with_state(|s| {
        s.policy_ids
            .iter()
            .filter_map(|&id| s.engine.policy(id))
            .map(|p| {
                let st = s.engine.policy_stats_in(p.id, family);
                format!(
                    "{} matched {} applied {} dropped {} fallback {}",
                    control::describe_policy(p),
                    st.matched,
                    st.applied,
                    st.dropped,
                    st.fallback
                )
            })
            .collect()
    });
    for line in lines {
        out(vm, &line);
    }
    Ok(())
}

#[vlib_cli_command(path = "show fwabf policy", short_help = "show fwabf policy")]
fn show_policy_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    show_policy_impl(vm, Family::V4)
}

#[vlib_cli_command(path = "show fwabf policy6", short_help = "show fwabf policy6")]
fn show_policy6_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    show_policy_impl(vm, Family::V6)
}

fn show_label_impl(vm: &mut BarrierHeldMainRef, family: Family) -> Result<(), ErrorStack> {
    let dump = with_state(|s| s.engine.label_dump_in(family));
    for (label, ifs, st) in dump {
        let names: Vec<String> = ifs
            .iter()
            .map(|&i| format!("{}", SwIfIndex::new(i).display(vm)))
            .collect();
        out(
            vm,
            &format!(
                "fwabf: label {} interfaces {} hits {} misses {} enforced_hits {} enforced_misses {}",
                label,
                names.join(","),
                st.hits,
                st.misses,
                st.enforced_hits,
                st.enforced_misses
            ),
        );
    }
    Ok(())
}

#[vlib_cli_command(path = "show fwabf label", short_help = "show fwabf label")]
fn show_label_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    show_label_impl(vm, Family::V4)
}

#[vlib_cli_command(path = "show fwabf label6", short_help = "show fwabf label6")]
fn show_label6_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    show_label_impl(vm, Family::V6)
}

#[vlib_cli_command(
    path = "show fwabf quality-requirements",
    short_help = "show fwabf quality-requirements"
)]
fn show_requirements_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    let lines: Vec<String> = with_state(|s| {
        let reqs = s.engine.requirements();
        let mut lines: Vec<String> = reqs
            .classes()
            .iter()
            .map(|c| control::describe_requirement(c, &reqs.get(c)))
            .collect();
        // Per-policy overrides (ML-03), with the
        // effective merged profile beside each.
        for &id in &s.policy_ids {
            if let Some(policy) = s.engine.policy(id)
                && let Some(over) = &policy.requirement_override
            {
                lines.push(format!(
                    "policy {} override {} effective {}",
                    id,
                    control::describe_override(over),
                    control::describe_requirement(
                        &policy.class,
                        &s.engine.effective_requirement(policy),
                    )
                ));
            }
        }
        lines
    });
    for line in lines {
        out(vm, &line);
    }
    Ok(())
}

#[vlib_cli_command(path = "show fwabf version", short_help = "show fwabf version")]
fn show_version_command(vm: &mut BarrierHeldMainRef, _input: &str) -> Result<(), ErrorStack> {
    out(
        vm,
        &format!(
            "reflexion-fwabf plugin version {}, built for VPP {}",
            env!("CARGO_PKG_VERSION"),
            vpp_plugin::VPP_BUILD_VER
        ),
    );
    Ok(())
}
