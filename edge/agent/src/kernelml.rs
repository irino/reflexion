// SPDX-License-Identifier: AGPL-3.0-or-later
//! Kernel-plane multilink: route-level steering (ED-07,
//! phase5-design section 12.3, as built by patch 61).
//!
//! The maintainer's decision (2026-12-09): with four data
//! planes to choose from, multilink must exist on the
//! kernel plane too. The VPP form decides per packet
//! inside the plug-in; the kernel has no per-packet
//! decision point in the agent's reach, so the kernel
//! form steers at route level:
//!
//! - one agent-owned routing table and one `ip rule` per
//!   (steered policy rule, ingress interface) pair
//!   (`ip rule add iif INGRESS to PREFIX lookup
//!   TABLE`), the prefix being the rule's
//!   classification prefix (its `ml-*` ACL's destination)
//!   and the ingress interfaces the plan's forwarding
//!   interfaces (LAN interfaces and tunnel routing
//!   devices — the kernel form of the VPP form's lan-rx
//!   attach set). The `iif` restriction is load-bearing
//!   (F92): an unrestricted `to PREFIX` rule also
//!   matches replies arriving on a WAN whose destination
//!   (the LAN host) lies inside the classification
//!   prefix — the default prefix always — and steers
//!   them back out the WAN in a loop, the same mechanism
//!   tranche 46 measured on the VPP form. A plan with no
//!   forwarding interface installs no steering rule at
//!   all, as a lan-rx policy with an empty attach set
//!   attaches nowhere; locally originated traffic is
//!   likewise not steered, matching lan-rx;
//! - the rule priorities and table numbers come from the
//!   agent's allocated band — priorities
//!   [`RULE_PRIORITY_BASE`]..+[`MAX_STEERED_RULES`],
//!   tables [`TABLE_BASE`]..+[`MAX_STEERED_RULES`] —
//!   outside everything the routing daemons use: the
//!   kernel's own rules sit at 0 / 32766 / 32767 and its
//!   reserved tables at 253 / 254 / 255, and FRR and
//!   zebra-rs (the repo's evidence) install daemon routes
//!   in the main table (254) only and allocate no fib
//!   rules at all. Reconciliation only ever touches
//!   rules and tables inside the band;
//! - group orders map as the maintainer accepted:
//!   `priority` is the first usable label, `link-quality`
//!   is evaluated by the shared ml-core engine (the same
//!   SLA eligibility, hysteresis and best-effort metric
//!   semantics the VPP plug-in embeds), and
//!   `load-balancing` is ECMP multipath — the kernel
//!   distributes *flows* by hash, not packets, a semantic
//!   difference from the VPP form that the translator
//!   discloses in the plan notes wherever such a policy
//!   renders on this plane. The policy-level
//!   load-balancing group rotation is a packet-level
//!   distribution device and is not reproduced: groups
//!   are tried in declared order;
//! - fallback `by-destination` removes the rule (the
//!   normal FIB decides), fallback `drop` installs a
//!   blackhole route in the rule's table;
//! - `wan-rx` rules are not rendered at all (the
//!   translator counts them in a note): the return
//!   direction is the peer site's decision and has no
//!   route-level expression here.
//!
//! Two writers share the work, one discipline: the
//! [`KernelMultilinkTarget`] composed into the real
//! target converges the rules/tables whenever a plan is
//! applied (using the last quality the steering loop
//! fed, when it is still fresh), and the resident
//! steering loop ([`spawn_kernel_steering`]) re-evaluates
//! selections as the ML-07 quality monitor reports, on
//! the monitor's 1-second tick. Both go through
//! [`reconcile`], which is idempotent and only ever
//! touches the agent's band. Steering state (the desired
//! set, the fed quality, the current selections) is
//! persisted as `kernel-multilink.json` in the state
//! directory, with the store's stage + fsync + rename
//! discipline.
//!
//! Fail-safe design (the loop sits on the forwarding
//! path, so its failure modes are part of the design):
//!
//! - a probe failure is loss: the monitor's trackers
//!   count it in the link's loss window, so a dying link
//!   degrades in link-quality selection exactly as on
//!   the VPP form (priority groups, as in ml-core, do
//!   not consult quality — a link whose device is *down*
//!   is unusable via its operstate instead);
//! - quality older than [`QUALITY_STALE_SECS`] is never
//!   trusted: a converge that finds only stale samples
//!   computes with the no-data defaults, the same
//!   starting point the VPP plug-in has;
//! - a loop that cannot read the applied state (or
//!   fails to reconcile) [`FAILSAFE_FAILURES`] cycles in
//!   a row retracts every agent rule and table: stale
//!   steering must not outlive the loop's knowledge.
//!   The same retraction runs when the applied
//!   configuration disappears or stops carrying
//!   multilink rules.
//!
//! Quality and usability are keyed per link / per
//! (interface, family) since F57: a dual-stack WAN's
//! IPv4 and IPv6 links share the interface and labels
//! under distinct link keys (`{dev_id}` /
//! `{dev_id}#v6`), and neither family's probe sample or
//! next-hop usability may poison the other's selection.
//!
//! IPv6 (ML-02, patch 68 — a reflexion extension; the
//! original has no multilink IPv6 on any plane): a rule
//! whose classification prefix is IPv6 steers in the
//! `ip -6` rule/table space with the same discipline —
//! the same priority/table band, but slots allocated
//! per family (the two families' rule spaces are
//! independent in the kernel, so a v4 rule and a v6
//! rule each take their family's slot 0), the same
//! eligibility and fail-safe semantics, and selections
//! that only ever name links of the rule's own family.
//! The persisted state's `v6` flag defaults to false,
//! so state written before the extension loads as the
//! IPv4 set it was.
//!
//! Cradle planes do not take this steering form:
//! cradle's forwarding is its own eBPF pipeline fed by
//! zebra-rs over the gRPC tee and does not consult
//! kernel policy rules, so route steering cannot
//! compose with it. The cradle form (ED-08, patch 98)
//! reuses this module's desired set, selection engine
//! and quality discipline, and steers through zebra-rs
//! static routes instead (see [`crate::cradleml`]).
//!
//! Live route manipulation is not exercisable in the
//! development environment (no `CAP_NET_ADMIN`): the
//! steering decisions and the reconciliation are
//! verified against fake quality feeds and a fake
//! command runner; live confirmation joins ED-02.

use crate::applier::Applier;
use crate::edge::{DataPlane, EdgePlan};
use crate::monitor::{IcmpProbe, ProbeTransport, QualityFeed, QualityMonitor};
use crate::multilink::{parse_desired, AppliedLink, AppliedPolicy, MultilinkState};
use crate::realtarget::{
    absent_table, host_command_idempotent, CmdOutput, CommandRunner, SystemRunner,
};
use ml_core::{
    Decision, Engine, Fallback, FibInfo, Group, GroupOrder, Link, Metric, Policy, Quality,
    RequirementOverride, Rng,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The first `ip rule` priority of the agent's band.
pub const RULE_PRIORITY_BASE: u32 = 20000;
/// The first routing-table number of the agent's band.
pub const TABLE_BASE: u32 = 200;
/// How many rules the band holds: tables
/// `TABLE_BASE..TABLE_BASE + MAX` stay clear of the
/// reserved 253 (default) / 254 (main) / 255 (local).
pub const MAX_STEERED_RULES: usize = 53;
/// Fed quality older than this is ignored (the
/// steering loop feeds every second; ten missed feeds
/// mean the feeder is gone, not that the values are
/// merely old).
pub const QUALITY_STALE_SECS: u64 = 10;
/// Consecutive failed steering cycles before the
/// fail-safe retraction runs.
pub const FAILSAFE_FAILURES: u32 = 3;

/// The state file's name in the agent state directory.
pub const STATE_FILE: &str = "kernel-multilink.json";

// ----------------------------------------------------------------
// The desired set.
// ----------------------------------------------------------------

/// One steering nexthop: out `dev`, optionally `via` a
/// next hop (the WAN gateway, or the tunnel peer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nexthop {
    /// The egress device (kernel interface name).
    pub dev: String,
    /// The next-hop address, when the link has one.
    pub via: Option<String>,
}

/// What one rule currently steers its prefix to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SteeringSelection {
    /// Route via these nexthops (more than one is an
    /// ECMP multipath route).
    Forward(Vec<Nexthop>),
    /// No rule installed: the normal FIB decides.
    ByDestination,
    /// A blackhole route in the rule's table.
    Drop,
}

/// One link of the desired set (the plan's `multilink
/// link add` content, kernel-shaped).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelLink {
    /// The link's plan key (`dev_id`, or `tunnel-<id>`).
    pub key: String,
    /// The kernel interface name.
    pub if_name: String,
    /// The probe target / route next hop as rendered in
    /// the plan line (`0.0.0.0` for a direct link).
    pub next_hop: String,
    /// The link's label names, in plan order.
    pub labels: Vec<String>,
}

/// One steered rule of the desired set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelRule {
    /// The management rule ID.
    pub rule_id: String,
    /// Whether the rule classifies IPv6 traffic (its
    /// prefix is an IPv6 prefix): it steers in the
    /// `ip -6` rule/table space, in its family's own
    /// band slots. Defaulted so persisted state from
    /// before the ML-02 extension loads as IPv4.
    #[serde(default)]
    pub v6: bool,
    /// The classification destination prefix (the
    /// rule's `ip rule ... to` key).
    pub prefix: String,
    /// The rule's attach priority (evaluation order:
    /// ascending, ties by rule ID).
    pub priority: u32,
    /// `fallback drop` (else by-destination).
    pub fallback_drop: bool,
    /// The policy-level order token of the plan line.
    pub order: String,
    /// `override-default-route`.
    pub override_route: bool,
    /// The quality profile name.
    pub class: String,
    /// The per-policy quality-requirement override
    /// (ML-03) as its canonical plan token; `None` =
    /// the class profile alone. Defaulted so persisted
    /// state from before the extension loads as no
    /// override.
    #[serde(default)]
    pub requirements: Option<String>,
    /// The groups as (order token, label names).
    pub groups: Vec<(String, Vec<String>)>,
}

impl KernelRule {
    /// The rule's override as an ml-core value (the
    /// shared eligibility logic applies it exactly as
    /// the VPP form does). The token is
    /// translator-rendered and was validated when the
    /// plan line was parsed; a token that somehow does
    /// not parse reads as no override rather than
    /// steering on a guess.
    fn requirement_override(&self) -> Option<RequirementOverride> {
        let token = self.requirements.as_deref()?;
        let over = crate::fwabf::RequirementOverride::from_token(token).ok()??;
        Some(RequirementOverride {
            max_delay_ms: over.max_delay_ms,
            max_loss_pct: over.max_loss_pct,
            max_jitter_ms: over.max_jitter_ms,
            metric: over.metric.map(|metric| match metric {
                crate::fwabf::Metric::Loss => Metric::Loss,
                crate::fwabf::Metric::Delay => Metric::Delay,
                crate::fwabf::Metric::Jitter => Metric::Jitter,
            }),
        })
    }
}

/// The kernel multilink content of one plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelDesired {
    /// The links, in plan order.
    pub links: Vec<KernelLink>,
    /// The rules, sorted into evaluation order
    /// (priority, then rule ID); a rule's index here is
    /// its band allocation (priority and table offsets).
    pub rules: Vec<KernelRule>,
    /// The ingress interfaces steering applies to (the
    /// plan's forwarding interfaces; F92). Defaulted
    /// so state persisted before the restriction loads
    /// as no ingress — the steering cycle re-derives
    /// the desired set from the applied plan on every
    /// tick, so the first cycle after an upgrade
    /// rewrites it with the plan's list and migrates
    /// the live rules. The cradle form shares this
    /// desired set and ignores the field (its steering
    /// is a main-table static route, where the
    /// connected LAN route wins by longest prefix).
    #[serde(default)]
    pub ingress: Vec<String>,
}

/// Derives the kernel desired set from a plan's
/// multilink lines (the same parse the VPP multilink
/// target performs; the rule's prefix is its
/// classification ACL's destination).
pub fn desired_from_plan(plan: &EdgePlan) -> Result<KernelDesired, String> {
    let desired = parse_desired(plan);
    let links = desired
        .links
        .iter()
        .map(|link| KernelLink {
            key: link.key.clone(),
            if_name: link.if_name.clone(),
            next_hop: link.next_hop.clone(),
            labels: link.labels.clone(),
        })
        .collect();
    let mut rules = Vec::new();
    for policy in &desired.policies {
        let acl = desired
            .acl_rules
            .get(&policy.acl_tag)
            .and_then(|rules| rules.first())
            .ok_or_else(|| {
                format!(
                    "kernel multilink: rule {} has no classification ACL to take its prefix from",
                    policy.rule_id
                )
            })?;
        rules.push(KernelRule {
            rule_id: policy.rule_id.clone(),
            v6: acl.dst.0.is_ipv6(),
            prefix: format!("{}/{}", acl.dst.0, acl.dst.1),
            priority: policy.priority,
            fallback_drop: policy.fallback_drop,
            order: policy.order.clone(),
            override_route: policy.override_route,
            class: policy.class.clone(),
            requirements: policy.requirements.clone(),
            groups: policy.groups.clone(),
        });
    }
    rules.sort_by(|a, b| (a.priority, &a.rule_id).cmp(&(b.priority, &b.rule_id)));
    // The band capacity is per family: the two families'
    // rule spaces are independent, so each family may
    // hold a full band of steered rules.
    for v6 in [false, true] {
        let count = rules.iter().filter(|rule| rule.v6 == v6).count();
        if count > MAX_STEERED_RULES {
            return Err(format!(
                "kernel multilink: {count} steered IPv{} rules exceed the allocated band capacity ({MAX_STEERED_RULES} rules, priorities {RULE_PRIORITY_BASE}.., tables {TABLE_BASE}..)",
                if v6 { 6 } else { 4 }
            ));
        }
    }
    Ok(KernelDesired {
        links,
        rules,
        ingress: plan.forwarding_interfaces.clone(),
    })
}

// ----------------------------------------------------------------
// Persisted steering state.
// ----------------------------------------------------------------

/// One fed quality sample for an interface.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct QualitySample {
    /// Loss, percent.
    pub loss_pct: f64,
    /// RTT, milliseconds.
    pub delay_ms: f64,
    /// Jitter, milliseconds.
    pub jitter_ms: f64,
    /// When the steering loop fed it (unix seconds).
    pub at_unix: u64,
}

/// Everything the kernel steering must remember across
/// restarts; persisted as [`STATE_FILE`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KernelMlState {
    /// The desired set last converged.
    pub desired: KernelDesired,
    /// The last quality the steering loop fed, by
    /// interface name.
    #[serde(default)]
    pub quality: HashMap<String, QualitySample>,
    /// The selections last reconciled, by rule ID.
    #[serde(default)]
    pub selections: HashMap<String, SteeringSelection>,
}

/// Loads the persisted steering state (the default,
/// empty state when none was ever written).
pub fn load_state(state_dir: &Path) -> Result<KernelMlState, String> {
    load_state_from(state_dir, STATE_FILE)
}

/// [`load_state`] for a named state file (the cradle
/// form keeps its own file, same shape).
pub(crate) fn load_state_from(state_dir: &Path, file: &str) -> Result<KernelMlState, String> {
    match std::fs::read_to_string(state_dir.join(file)) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|err| format!("cannot parse {file}: {err}"))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(KernelMlState::default()),
        Err(err) => Err(format!("cannot read {file}: {err}")),
    }
}

/// Persists the steering state (stage + fsync +
/// rename, the state store's discipline).
pub fn save_state(state_dir: &Path, state: &KernelMlState) -> Result<(), String> {
    save_state_to(state_dir, STATE_FILE, state)
}

/// [`save_state`] for a named state file.
pub(crate) fn save_state_to(
    state_dir: &Path,
    file: &str,
    state: &KernelMlState,
) -> Result<(), String> {
    let staging = state_dir.join(format!("{file}.staging"));
    let target = state_dir.join(file);
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&staging)?;
        file.write_all(serde_json::to_string(state).unwrap_or_default().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&staging, &target)
    })();
    write.map_err(|err| format!("cannot persist {file}: {err}"))
}

pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The persisted/captured quality key for one
/// interface in one family (F57): the plain interface
/// name for IPv4 (so state persisted before the
/// extension loads as the IPv4 samples it was), and
/// `{name}#v6` for IPv6 -- the same family-ization as
/// the link keys.
pub(crate) fn quality_key(if_name: &str, v6: bool) -> String {
    if v6 {
        format!("{if_name}#v6")
    } else {
        if_name.to_string()
    }
}

/// The quality view a computation may use at `now`:
/// only samples fed within [`QUALITY_STALE_SECS`],
/// keyed by [`quality_key`].
pub(crate) fn fresh_quality_view(
    state: &KernelMlState,
    now: u64,
) -> HashMap<String, (f64, f64, f64)> {
    state
        .quality
        .iter()
        .filter(|(_, sample)| now.saturating_sub(sample.at_unix) <= QUALITY_STALE_SECS)
        .map(|(name, sample)| {
            (
                name.clone(),
                (sample.loss_pct, sample.delay_ms, sample.jitter_ms),
            )
        })
        .collect()
}

// ----------------------------------------------------------------
// Link usability.
// ----------------------------------------------------------------

/// Whether a link's device is usable, from the host's
/// view of the device. A seam so tests can script it.
pub trait LinkStateSource: Send {
    /// True when the device is up and usable.
    fn usable(&mut self, if_name: &str) -> bool;
}

/// The production source: the device's `operstate`
/// (`up` and `unknown` — tunnel devices commonly
/// report `unknown` — are usable; `down`, and a device
/// that is not there, are not).
pub struct SysLinkState;

impl LinkStateSource for SysLinkState {
    fn usable(&mut self, if_name: &str) -> bool {
        match std::fs::read_to_string(format!("/sys/class/net/{if_name}/operstate")) {
            Ok(text) => matches!(text.trim(), "up" | "unknown"),
            Err(_) => false,
        }
    }
}

/// Usability by link key (F57): the operstate read is
/// per interface, but the map is per link, so a
/// family-specific unusable mark (cradle's unknown-next-hop
/// rule) on one family's link never poisons the other
/// family's link on the same interface.
pub(crate) fn usable_map(
    desired: &KernelDesired,
    source: &mut dyn LinkStateSource,
) -> HashMap<String, bool> {
    desired
        .links
        .iter()
        .map(|link| (link.key.clone(), source.usable(&link.if_name)))
        .collect()
}

// ----------------------------------------------------------------
// Selection.
// ----------------------------------------------------------------

/// The selection machinery: one ml-core engine per
/// (rule, link-quality group), kept across steering
/// cycles so eligibility hysteresis (three consecutive
/// evaluations) has the same memory the VPP plug-in's
/// engine has. Rebuilt whenever the desired set
/// changes.
pub struct SteeringEngine {
    fingerprint: u64,
    engines: HashMap<(String, usize), Engine>,
    rng: Rng,
}

impl Default for SteeringEngine {
    fn default() -> Self {
        SteeringEngine {
            fingerprint: 0,
            engines: HashMap::new(),
            rng: Rng::new(0xED07),
        }
    }
}

fn fingerprint(desired: &KernelDesired) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{desired:?}").hash(&mut hasher);
    hasher.finish()
}

/// Label name → ml-core label ID, allocated in desired
/// order (links first, then group references), stable
/// for a given desired set.
fn label_ids(desired: &KernelDesired) -> HashMap<String, u8> {
    fn assign(ids: &mut HashMap<String, u8>, next: &mut u8, name: &str) {
        if !ids.contains_key(name) {
            ids.insert(name.to_string(), *next);
            *next = next.wrapping_add(1);
        }
    }
    let mut ids: HashMap<String, u8> = HashMap::new();
    let mut next = 0u8;
    for link in &desired.links {
        for label in &link.labels {
            assign(&mut ids, &mut next, label);
        }
    }
    for rule in &desired.rules {
        for (_, labels) in &rule.groups {
            for label in labels {
                assign(&mut ids, &mut next, label);
            }
        }
    }
    ids
}

fn nexthop_of(link: &KernelLink) -> Nexthop {
    Nexthop {
        dev: link.if_name.clone(),
        via: match link.next_hop.parse::<std::net::IpAddr>() {
            // The unspecified address of either family
            // is a direct link: no `via`.
            Ok(addr) if addr.is_unspecified() => None,
            _ => Some(link.next_hop.clone()),
        },
    }
}

/// A link's family, from its next hop as rendered in
/// the plan line; unparseable values read as IPv4 (the
/// pre-extension default, as in the multilink target's
/// `parse_ip`).
fn link_is_v6(link: &KernelLink) -> bool {
    link.next_hop
        .parse::<std::net::IpAddr>()
        .is_ok_and(|addr| addr.is_ipv6())
}

/// Whether `prefix` is the default prefix of its
/// family (`0.0.0.0/0` or `::/0`).
fn is_default_prefix(prefix: &str) -> bool {
    prefix == "0.0.0.0/0" || prefix == "::/0"
}

/// Computes every rule's selection for one steering
/// evaluation. `quality` is keyed by `quality_key`
/// (interface + family), `usable` by link key;
/// `default_via_labels` is, per
/// family `(ipv4, ipv6)`, the label whose link the main
/// table's default route of that family currently
/// egresses through, when known (the ml-core
/// override-default-route gate's input).
pub fn compute_selections(
    engine: &mut SteeringEngine,
    desired: &KernelDesired,
    quality: &HashMap<String, (f64, f64, f64)>,
    usable: &HashMap<String, bool>,
    default_via_labels: (Option<&str>, Option<&str>),
) -> HashMap<String, SteeringSelection> {
    let print = fingerprint(desired);
    if engine.fingerprint != print {
        engine.fingerprint = print;
        engine.engines.clear();
    }
    let ids = label_ids(desired);
    let link_usable = |link: &KernelLink| usable.get(&link.key).copied().unwrap_or(false);
    // First usable link per label, in plan order, per
    // family: a rule only ever steers over links of its
    // own family (a label naming both a v4 and a v6
    // link resolves to the family's link here).
    let first_usable = |v6: bool| -> HashMap<&str, &KernelLink> {
        let mut map: HashMap<&str, &KernelLink> = HashMap::new();
        for link in &desired.links {
            if link_is_v6(link) != v6 || !link_usable(link) {
                continue;
            }
            for label in &link.labels {
                map.entry(label.as_str()).or_insert(link);
            }
        }
        map
    };
    let first_usable4 = first_usable(false);
    let first_usable6 = first_usable(true);

    let mut out = HashMap::new();
    for rule in &desired.rules {
        let first_usable = if rule.v6 {
            &first_usable6
        } else {
            &first_usable4
        };
        let default_via_label = if rule.v6 {
            default_via_labels.1
        } else {
            default_via_labels.0
        };
        // The override-default-route gate (ml-core step
        // 2): a rule classifying the default prefix does
        // not steer a default route that egresses
        // outside the policy, unless it overrides.
        if is_default_prefix(&rule.prefix) {
            let via_in_groups = default_via_label.is_some_and(|label| {
                rule.groups
                    .iter()
                    .any(|(_, labels)| labels.iter().any(|l| l == label))
            });
            if !via_in_groups && !rule.override_route {
                out.insert(rule.rule_id.clone(), SteeringSelection::ByDestination);
                continue;
            }
        }
        let mut selection: Option<SteeringSelection> = None;
        for (group_idx, (order, labels)) in rule.groups.iter().enumerate() {
            let usable_labels: Vec<&String> = labels
                .iter()
                .filter(|label| first_usable.contains_key(label.as_str()))
                .collect();
            if usable_labels.is_empty() {
                continue;
            }
            match order.as_str() {
                "load-balancing" => {
                    // ECMP: every usable label of the
                    // group contributes its first usable
                    // link as a nexthop.
                    let mut hops: Vec<Nexthop> = Vec::new();
                    for label in &usable_labels {
                        let hop = nexthop_of(first_usable[label.as_str()]);
                        if !hops.contains(&hop) {
                            hops.push(hop);
                        }
                    }
                    selection = Some(SteeringSelection::Forward(hops));
                    break;
                }
                "link-quality" => {
                    if let Some(hop) = engine.decide_quality(
                        desired,
                        rule,
                        group_idx,
                        labels,
                        &ids,
                        quality,
                        usable,
                        default_via_label,
                    ) {
                        selection = Some(SteeringSelection::Forward(vec![hop]));
                        break;
                    }
                }
                _ => {
                    // Priority: the first usable label.
                    let link = first_usable[usable_labels[0].as_str()];
                    selection = Some(SteeringSelection::Forward(vec![nexthop_of(link)]));
                    break;
                }
            }
        }
        let selection = selection.unwrap_or(if rule.fallback_drop {
            SteeringSelection::Drop
        } else {
            SteeringSelection::ByDestination
        });
        out.insert(rule.rule_id.clone(), selection);
    }
    out
}

impl SteeringEngine {
    /// Evaluates one link-quality group through its
    /// persistent ml-core engine: all of the desired
    /// set's links, this rule's single group as the
    /// policy. Returns the chosen link's nexthop, or
    /// `None` when the group yields nothing (the caller
    /// has already established a usable link exists, so
    /// this is the defensive path only).
    #[allow(clippy::too_many_arguments)]
    fn decide_quality(
        &mut self,
        desired: &KernelDesired,
        rule: &KernelRule,
        group_idx: usize,
        labels: &[String],
        ids: &HashMap<String, u8>,
        quality: &HashMap<String, (f64, f64, f64)>,
        usable: &HashMap<String, bool>,
        default_via_label: Option<&str>,
    ) -> Option<Nexthop> {
        let key = (rule.rule_id.clone(), group_idx);
        if !self.engines.contains_key(&key) {
            let mut core = Engine::new();
            for (idx, link) in desired.links.iter().enumerate() {
                let if_index = (idx + 1) as u32;
                core.set_interface_state(
                    if_index,
                    true,
                    usable.get(&link.key).copied().unwrap_or(false),
                );
                if let Some(&(loss, delay, jitter)) =
                    quality.get(&quality_key(&link.if_name, link_is_v6(link)))
                {
                    core.set_quality(
                        if_index,
                        if link_is_v6(link) {
                            ml_core::Family::V6
                        } else {
                            ml_core::Family::V4
                        },
                        Quality {
                            loss_pct: loss,
                            delay_ms: delay,
                            jitter_ms: jitter,
                        },
                    );
                }
                core.add_link(Link {
                    labels: link
                        .labels
                        .iter()
                        .filter_map(|label| ids.get(label).copied())
                        .collect(),
                    next_hop: link
                        .next_hop
                        .parse::<std::net::IpAddr>()
                        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)),
                    if_index,
                });
            }
            core.add_policy(Policy {
                id: 1,
                acl_index: None,
                override_default_route: rule.override_route,
                fallback: if rule.fallback_drop {
                    Fallback::Drop
                } else {
                    Fallback::ByDestination
                },
                select_group_random: false,
                class: rule.class.clone(),
                requirement_override: rule.requirement_override(),
                groups: vec![Group {
                    order: GroupOrder::LinkQuality,
                    labels: labels
                        .iter()
                        .filter_map(|label| ids.get(label).copied())
                        .collect(),
                }],
            });
            self.engines.insert(key.clone(), core);
        }
        let core = self.engines.get_mut(&key).expect("inserted above");
        // Refresh the dynamic inputs; the hysteresis
        // state is what persists.
        for (idx, link) in desired.links.iter().enumerate() {
            let if_index = (idx + 1) as u32;
            core.set_interface_state(
                if_index,
                true,
                usable.get(&link.key).copied().unwrap_or(false),
            );
            let (loss, delay, jitter) = quality
                .get(&quality_key(&link.if_name, link_is_v6(link)))
                .copied()
                .unwrap_or((0.0, 0.0, 0.0));
            core.set_quality(
                if_index,
                if link_is_v6(link) {
                    ml_core::Family::V6
                } else {
                    ml_core::Family::V4
                },
                Quality {
                    loss_pct: loss,
                    delay_ms: delay,
                    jitter_ms: jitter,
                },
            );
        }
        let fib = FibInfo {
            family: if rule.v6 {
                ml_core::Family::V6
            } else {
                ml_core::Family::V4
            },
            is_default_route: is_default_prefix(&rule.prefix),
            via_label: default_via_label.and_then(|label| ids.get(label).copied()),
        };
        match core.decide(1, fib, &mut self.rng) {
            Decision::Forward { link, .. } => Some(nexthop_of(&desired.links[link])),
            _ => None,
        }
    }
}

// ----------------------------------------------------------------
// Reconciliation against the live rule/table state.
// ----------------------------------------------------------------

/// The route content of one agent table, parsed from
/// `ip route show table <n>` output.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TableRoute {
    /// A blackhole route for the prefix.
    Blackhole(String),
    /// A route for the prefix via the nexthops, in
    /// order.
    Route(String, Vec<Nexthop>),
}

struct LiveRule {
    priority: u32,
    /// The `iif` ingress restriction, when the live
    /// rule carries one (F92; rules installed before
    /// the restriction have none and are migrated by
    /// retraction + reinstall).
    iif: Option<String>,
    prefix: Option<String>,
    table: u32,
}

fn parse_rules(text: &str) -> Vec<LiveRule> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((prio, rest)) = line.split_once(':') else {
            continue;
        };
        let Ok(priority) = prio.trim().parse::<u32>() else {
            continue;
        };
        let toks: Vec<&str> = rest.split_whitespace().collect();
        let mut iif = None;
        let mut prefix = None;
        let mut table = None;
        let mut iter = toks.iter().peekable();
        while let Some(tok) = iter.next() {
            match *tok {
                "iif" => iif = iter.next().map(|s| s.to_string()),
                "to" => prefix = iter.next().map(|s| s.to_string()),
                "lookup" => table = iter.next().and_then(|s| s.parse::<u32>().ok()),
                _ => {}
            }
        }
        if let Some(table) = table {
            out.push(LiveRule {
                priority,
                iif,
                prefix,
                table,
            });
        }
    }
    out
}

fn parse_table_route(text: &str, v6: bool) -> Option<TableRoute> {
    let mut prefix: Option<String> = None;
    let mut hops: Vec<Nexthop> = Vec::new();
    let mut pending_via: Option<String> = None;
    for line in text.lines() {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        if toks[0] == "blackhole" {
            return toks.get(1).map(|p| TableRoute::Blackhole(p.to_string()));
        }
        if prefix.is_none() {
            prefix = Some(if toks[0] == "default" {
                if v6 {
                    "::/0".to_string()
                } else {
                    "0.0.0.0/0".to_string()
                }
            } else {
                toks[0].to_string()
            });
        }
        let mut iter = toks.iter().peekable();
        while let Some(tok) = iter.next() {
            match *tok {
                "via" => pending_via = iter.next().map(|s| s.to_string()),
                "dev" => {
                    if let Some(dev) = iter.next() {
                        hops.push(Nexthop {
                            dev: dev.to_string(),
                            via: pending_via.take(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    prefix.map(|prefix| TableRoute::Route(prefix, hops))
}

fn run_checked(
    runner: &mut dyn CommandRunner,
    argv: &[&str],
    what: &str,
) -> Result<CmdOutput, String> {
    let output = runner.run(argv, None)?;
    // Idempotence by intent (F5/F14), shared with the
    // real target's host commands: a rule/route add of
    // present state and a del/flush of absent state are
    // success; a failed `show` never is. This used to
    // tolerate `File exists` for every verb, including
    // deletes and reads.
    let combined = format!("{}{}", output.stdout, output.stderr);
    if output.success || host_command_idempotent(argv, &combined) {
        return Ok(output);
    }
    let detail = if output.stderr.trim().is_empty() {
        output.stdout.trim()
    } else {
        output.stderr.trim()
    };
    Err(format!("{what} failed: {detail}"))
}

/// The `ip route replace` argv installing `route` in
/// `table`. `table` belongs to the NODE_SPEC
/// (`[TYPE] PREFIX [table TABLE_ID] ...`), before the
/// INFO_SPEC nexthop sections: trailing it after
/// `nexthop` sections is a syntax error (`"nexthop"
/// or end of line is expected instead of "table"`,
/// F59, Phase 6 tranche 23), so every shape — single
/// hop, ECMP and blackhole — puts it right after the
/// prefix.
fn route_argv(prefix: &str, route: &TableRoute, table: u32, v6: bool) -> Vec<String> {
    let mut argv: Vec<String> = vec!["ip".into()];
    if v6 {
        argv.push("-6".into());
    }
    argv.extend(["route".into(), "replace".into()]);
    match route {
        TableRoute::Blackhole(prefix) => {
            argv.push("blackhole".into());
            argv.push(prefix.clone());
            argv.push("table".into());
            argv.push(table.to_string());
        }
        TableRoute::Route(_, hops) => {
            argv.push(prefix.to_string());
            argv.push("table".into());
            argv.push(table.to_string());
            if hops.len() == 1 {
                if let Some(via) = &hops[0].via {
                    argv.push("via".into());
                    argv.push(via.clone());
                }
                argv.push("dev".into());
                argv.push(hops[0].dev.clone());
            } else {
                for hop in hops {
                    argv.push("nexthop".into());
                    if let Some(via) = &hop.via {
                        argv.push("via".into());
                        argv.push(via.clone());
                    }
                    argv.push("dev".into());
                    argv.push(hop.dev.clone());
                }
            }
        }
    }
    argv
}

/// The `ip` command prefix for one family: `ip` or
/// `ip -6`.
fn ip_prefix(v6: bool) -> Vec<&'static str> {
    if v6 {
        vec!["ip", "-6"]
    } else {
        vec!["ip"]
    }
}

/// Converges the live `ip rule` / table state to
/// `selections` over `desired`, touching only the
/// agent's band. Idempotent: when the live state
/// already matches, no mutating command runs. Each
/// family is converged in its own rule space (the
/// `ip -6` forms for IPv6 rules), with band slots
/// allocated per family.
pub fn reconcile(
    runner: &mut dyn CommandRunner,
    desired: &KernelDesired,
    selections: &HashMap<String, SteeringSelection>,
) -> Result<(), String> {
    reconcile_family(runner, desired, selections, false)?;
    reconcile_family(runner, desired, selections, true)
}

/// One family's half of [`reconcile`].
fn reconcile_family(
    runner: &mut dyn CommandRunner,
    desired: &KernelDesired,
    selections: &HashMap<String, SteeringSelection>,
    v6: bool,
) -> Result<(), String> {
    let prefix_cmd = ip_prefix(v6);
    let in_band = |priority: u32, table: u32| {
        (RULE_PRIORITY_BASE..RULE_PRIORITY_BASE + MAX_STEERED_RULES as u32).contains(&priority)
            && (TABLE_BASE..TABLE_BASE + MAX_STEERED_RULES as u32).contains(&table)
    };
    // The rules that should be installed, by band slot
    // (the slot is the rule's index within its family).
    let mut wanted: Vec<(u32, u32, &KernelRule, &SteeringSelection)> = Vec::new();
    for (slot, rule) in desired
        .rules
        .iter()
        .filter(|rule| rule.v6 == v6)
        .enumerate()
    {
        let idx = slot as u32;
        if let Some(sel @ (SteeringSelection::Forward(_) | SteeringSelection::Drop)) =
            selections.get(&rule.rule_id)
        {
            wanted.push((RULE_PRIORITY_BASE + idx, TABLE_BASE + idx, rule, sel));
        }
    }
    // Steering applies per ingress interface (F92):
    // one live rule per (band slot, ingress), all
    // pointing at the slot's table. An empty ingress
    // list installs no live rule (the table content
    // still converges, so a later LAN addition only
    // adds rules).
    let mut ingress: Vec<&str> = Vec::new();
    for name in &desired.ingress {
        if !ingress.contains(&name.as_str()) {
            ingress.push(name.as_str());
        }
    }
    let wanted_keys: HashSet<(u32, u32, Option<String>, String)> = wanted
        .iter()
        .flat_map(|(prio, table, rule, _)| {
            ingress
                .iter()
                .map(move |iif| (*prio, *table, Some(iif.to_string()), rule.prefix.clone()))
        })
        .collect();
    let wanted_tables: HashSet<u32> = wanted.iter().map(|(_, table, _, _)| *table).collect();

    let mut show: Vec<&str> = prefix_cmd.clone();
    show.extend(["rule", "show"]);
    let output = run_checked(runner, &show, "ip rule show")?;
    let live = parse_rules(&output.stdout);
    // Retract agent rules that no longer match a wanted
    // (priority, table, iif, prefix) key -- including
    // the unrestricted pre-F92 shape, whose iif is
    // absent and so never matches a wanted key -- and
    // flush tables no wanted rule uses.
    let mut flushed: HashSet<u32> = HashSet::new();
    for rule in &live {
        if !in_band(rule.priority, rule.table) {
            continue;
        }
        let Some(prefix) = &rule.prefix else {
            continue; // not a shape this agent installs
        };
        if wanted_keys.contains(&(rule.priority, rule.table, rule.iif.clone(), prefix.clone())) {
            continue;
        }
        let prio = rule.priority.to_string();
        let table = rule.table.to_string();
        let mut del: Vec<&str> = prefix_cmd.clone();
        del.extend(["rule", "del"]);
        if let Some(iif) = &rule.iif {
            del.extend(["iif", iif]);
        }
        del.extend(["to", prefix, "priority", &prio, "table", &table]);
        run_checked(runner, &del, "ip rule del")?;
        if !wanted_tables.contains(&rule.table) && flushed.insert(rule.table) {
            let mut flush: Vec<&str> = prefix_cmd.clone();
            flush.extend(["route", "flush", "table", &table]);
            run_checked(runner, &flush, "ip route flush")?;
        }
    }
    // Install missing rules and converge table content.
    for (prio, table, rule, sel) in &wanted {
        let prio_s = prio.to_string();
        let table_s = table.to_string();
        for iif in &ingress {
            let present = live.iter().any(|live| {
                live.priority == *prio
                    && live.table == *table
                    && live.iif.as_deref() == Some(*iif)
                    && live.prefix.as_deref() == Some(rule.prefix.as_str())
            });
            if !present {
                let mut add: Vec<&str> = prefix_cmd.clone();
                add.extend([
                    "rule",
                    "add",
                    "iif",
                    iif,
                    "to",
                    &rule.prefix,
                    "priority",
                    &prio_s,
                    "table",
                    &table_s,
                ]);
                run_checked(runner, &add, "ip rule add")?;
            }
        }
        let want = match sel {
            SteeringSelection::Drop => TableRoute::Blackhole(rule.prefix.clone()),
            SteeringSelection::Forward(hops) => {
                TableRoute::Route(rule.prefix.clone(), hops.clone())
            }
            SteeringSelection::ByDestination => unreachable!("filtered above"),
        };
        let mut show_route: Vec<&str> = prefix_cmd.clone();
        show_route.extend(["route", "show", "table", &table_s]);
        // On the first apply the band table does not
        // exist yet (adding the rule does not create
        // it; the replace below does), and iproute2
        // answers the read with a failure, not an empty
        // dump (F58). That one failure is the empty
        // state; every other read failure is real.
        let output = runner.run(&show_route, None)?;
        let live_route = if output.success {
            parse_table_route(&output.stdout, v6)
        } else if absent_table(&output) {
            None
        } else {
            let detail = if output.stderr.trim().is_empty() {
                output.stdout.trim()
            } else {
                output.stderr.trim()
            };
            return Err(format!("ip route show failed: {detail}"));
        };
        if live_route.as_ref() != Some(&want) {
            let argv = route_argv(&rule.prefix, &want, *table, v6);
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            run_checked(runner, &refs, "ip route replace")?;
        }
    }
    Ok(())
}

/// The label whose link the main table's default route
/// of one family egresses through, when it egresses
/// through a link of that family in the desired set at
/// all (the override gate's input). Best-effort: any
/// failure reads as "unknown" (None).
pub(crate) fn default_via_label(
    runner: &mut dyn CommandRunner,
    desired: &KernelDesired,
    v6: bool,
) -> Option<String> {
    let mut cmd = ip_prefix(v6);
    cmd.extend(["route", "show", "default"]);
    let output = runner.run(&cmd, None).ok()?;
    if !output.success {
        return None;
    }
    let dev = output
        .stdout
        .lines()
        .next()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .windows(2)
        .find(|pair| pair[0] == "dev")
        .map(|pair| pair[1].to_string())?;
    desired
        .links
        .iter()
        .find(|link| link.if_name == dev && link_is_v6(link) == v6)
        .and_then(|link| link.labels.first().cloned())
}

// ----------------------------------------------------------------
// The composed target (plan applies).
// ----------------------------------------------------------------

/// The kernel multilink component of the real target:
/// converges the steering rules/tables whenever a
/// kernel plan is applied, through the target's own
/// runner. Selections are computed from the steering
/// loop's last fed quality when fresh (the loop
/// re-evaluates every second regardless); the persisted
/// state only advances after a successful reconcile,
/// mirroring the VPP multilink target's discipline.
pub struct KernelMultilinkTarget {
    state_dir: PathBuf,
    state: KernelMlState,
    link_states: Box<dyn LinkStateSource>,
}

impl KernelMultilinkTarget {
    /// A target over `state_dir`, restoring the
    /// persisted steering state when present.
    pub fn load(state_dir: impl AsRef<Path>) -> Result<Self, String> {
        let state_dir = state_dir.as_ref().to_path_buf();
        let state = load_state(&state_dir)?;
        Ok(KernelMultilinkTarget {
            state_dir,
            state,
            link_states: Box::new(SysLinkState),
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

    /// The persisted steering state.
    pub fn state(&self) -> &KernelMlState {
        &self.state
    }

    /// Converges the steering to `plan`'s multilink
    /// content. Non-kernel plans are ignored (the
    /// component is only composed for the kernel data
    /// plane, and the engine forces full syncs across
    /// plane changes, so a stray plan must not steer).
    pub fn converge_plan(
        &mut self,
        plan: &EdgePlan,
        runner: &mut dyn CommandRunner,
    ) -> Result<(), String> {
        if plan.dataplane != DataPlane::Kernel {
            return Ok(());
        }
        let snapshot = self.state.clone();
        let result = (|| {
            let desired = desired_from_plan(plan)?;
            let quality = fresh_quality_view(&self.state, now_unix());
            let usable = usable_map(&desired, &mut *self.link_states);
            let default4 = default_via_label(runner, &desired, false);
            let default6 = default_via_label(runner, &desired, true);
            let mut engine = SteeringEngine::default();
            let selections = compute_selections(
                &mut engine,
                &desired,
                &quality,
                &usable,
                (default4.as_deref(), default6.as_deref()),
            );
            reconcile(runner, &desired, &selections)?;
            self.state.desired = desired;
            self.state.selections = selections;
            save_state(&self.state_dir, &self.state)
        })();
        if result.is_err() {
            self.state = snapshot;
        }
        result
    }

    /// Retracts all kernel steering (F29): reconciles
    /// the live `ip rule` band and its routing tables
    /// to the empty desired set and clears the
    /// persisted desired/selections. The real target
    /// calls this on the first apply after a plane
    /// switch away from the kernel data plane, where
    /// this component is not composed: the steering is
    /// host state that would otherwise outlive the
    /// plane and keep steering traffic into tables the
    /// new plane does not own. Idempotent — a second
    /// call finds an empty band.
    pub fn retract_steering(&mut self, runner: &mut dyn CommandRunner) -> Result<(), String> {
        let snapshot = self.state.clone();
        let result = (|| {
            let empty = KernelDesired::default();
            reconcile(runner, &empty, &HashMap::new())?;
            self.state.desired = empty;
            self.state.selections = HashMap::new();
            save_state(&self.state_dir, &self.state)
        })();
        if result.is_err() {
            self.state = snapshot;
        }
        result
    }
}

// ----------------------------------------------------------------
// The resident steering loop.
// ----------------------------------------------------------------

/// The monitor view of the desired set: the persisted
/// shapes the ML-07 quality monitor consumes.
pub(crate) fn monitor_view(desired: &KernelDesired) -> MultilinkState {
    let mut view = MultilinkState::default();
    for link in &desired.links {
        view.links.insert(
            link.key.clone(),
            AppliedLink {
                if_name: link.if_name.clone(),
                next_hop: link.next_hop.clone(),
                labels: link.labels.clone(),
            },
        );
    }
    for rule in &desired.rules {
        view.policies.insert(
            rule.rule_id.clone(),
            AppliedPolicy {
                policy_id: 0,
                acl_index: None,
                rules: Vec::new(),
                priority: rule.priority,
                attach_wan: false,
                fallback_drop: rule.fallback_drop,
                order: rule.order.clone(),
                override_route: rule.override_route,
                class: rule.class.clone(),
                requirements: rule.requirements.clone(),
                groups: rule.groups.clone(),
                attached: Vec::new(),
                attached6: Vec::new(),
            },
        );
    }
    view
}

/// A [`QualityFeed`] that captures the monitor's fed
/// values into a map instead of a dataplane: the
/// steering computation is the consumer here. Interface
/// indexes are synthetic (desired order); the monitor
/// only needs a stable name <-> index mapping.
pub(crate) struct CaptureFeed {
    indexes: HashMap<String, u32>,
    /// Captured samples by [`quality_key`].
    pub(crate) quality: HashMap<String, (f64, f64, f64)>,
}

impl CaptureFeed {
    pub(crate) fn new(desired: &KernelDesired) -> Self {
        // One synthetic index per interface name: the
        // index identifies the interface and the feed's
        // family flag identifies the sample, exactly as
        // on the VPP form (F57) -- a dual-stack
        // interface's two links share the index and
        // feed distinct quality keys.
        let mut indexes: HashMap<String, u32> = HashMap::new();
        for link in &desired.links {
            let next = indexes.len() as u32 + 1;
            indexes.entry(link.if_name.clone()).or_insert(next);
        }
        CaptureFeed {
            indexes,
            quality: HashMap::new(),
        }
    }
}

impl QualityFeed for CaptureFeed {
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String> {
        Ok(self
            .indexes
            .iter()
            .map(|(name, idx)| (*idx, name.clone()))
            .collect())
    }

    fn set_quality(
        &mut self,
        sw_if_index: u32,
        v6: bool,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), String> {
        if let Some((name, _)) = self.indexes.iter().find(|(_, idx)| **idx == sw_if_index) {
            self.quality
                .insert(quality_key(name, v6), (loss_pct, delay_ms, jitter_ms));
        }
        Ok(())
    }
}

/// One steering cycle (see [`spawn_kernel_steering`]).
/// Factored out of the thread so tests can drive it
/// with fakes.
#[allow(clippy::too_many_arguments)]
fn steering_cycle<P: ProbeTransport>(
    state_dir: &Path,
    applier: &Applier,
    runner: &mut dyn CommandRunner,
    link_states: &mut dyn LinkStateSource,
    monitor: &mut QualityMonitor<P>,
    engine: &mut SteeringEngine,
) -> Result<(), String> {
    let mut stored = load_state(state_dir)?;
    let applied = applier.applied_state().map_err(|err| err.to_string())?;
    let Some(applied) = applied else {
        // No applied configuration: nothing may stay
        // steered.
        if !stored.desired.rules.is_empty() {
            reconcile(runner, &KernelDesired::default(), &HashMap::new())?;
            stored = KernelMlState::default();
            save_state(state_dir, &stored)?;
        }
        return Ok(());
    };
    if applied.plan.dataplane != DataPlane::Kernel {
        return Ok(());
    }
    let desired = desired_from_plan(&applied.plan)?;
    if desired.rules.is_empty() {
        if !stored.desired.rules.is_empty() {
            reconcile(runner, &KernelDesired::default(), &HashMap::new())?;
            stored.desired = KernelDesired::default();
            stored.selections.clear();
            save_state(state_dir, &stored)?;
        }
        return Ok(());
    }
    // Probe the links and capture the fed quality (the
    // monitor feeds only while a link-quality group
    // exists, exactly as on the VPP form; priority and
    // ECMP selections run on operstate alone).
    let view = monitor_view(&desired);
    let mut feed = CaptureFeed::new(&desired);
    monitor.cycle(&view, &mut feed)?;
    let now = now_unix();
    // Publish the same quality snapshot the VPP
    // feeder publishes (ED-17): on this plane the
    // steering loop is the ML-07 monitor's only
    // runner, and the healing engine reads the file
    // whichever loop produced it.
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
    let usable = usable_map(&desired, link_states);
    let default4 = default_via_label(runner, &desired, false);
    let default6 = default_via_label(runner, &desired, true);
    let selections = compute_selections(
        engine,
        &desired,
        &quality,
        &usable,
        (default4.as_deref(), default6.as_deref()),
    );
    reconcile(runner, &desired, &selections)?;
    stored.desired = desired;
    stored.selections = selections;
    save_state(state_dir, &stored)?;
    Ok(())
}

/// Spawns the production steering thread: every
/// monitor tick it re-reads the persisted applied state
/// (so it follows whatever the sync engine last
/// converged, across restarts and re-applies), probes
/// the applied links through the ML-07 quality monitor,
/// re-evaluates the selections, and reconciles the
/// agent's rules/tables. After [`FAILSAFE_FAILURES`]
/// consecutive failed cycles it retracts all agent
/// steering (see the module documentation). All route
/// manipulation happens on this thread and in plan
/// applies — never inside the channel-loop task.
pub fn spawn_kernel_steering(state_dir: PathBuf) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let applier = match Applier::new(&state_dir) {
            Ok(applier) => applier,
            Err(err) => {
                eprintln!("kernel multilink steering: cannot open state dir: {err}");
                return;
            }
        };
        let mut runner = SystemRunner;
        let mut link_states = SysLinkState;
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
            ) {
                Ok(()) => failures = 0,
                Err(err) => {
                    failures += 1;
                    eprintln!("kernel multilink steering: cycle failed: {err}");
                    if failures >= FAILSAFE_FAILURES {
                        if let Err(err) =
                            reconcile(&mut runner, &KernelDesired::default(), &HashMap::new())
                        {
                            eprintln!(
                                "kernel multilink steering: fail-safe retraction failed: {err}"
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
    use crate::edge::{ControlPlane, EdgePlan};
    use std::collections::VecDeque;
    use std::time::Duration;

    // -- fakes ------------------------------------------------

    /// A stateful fake kernel: holds the rule list and
    /// per-table routes, answers the `show` commands
    /// from the model, and applies the mutating ones.
    #[derive(Default)]
    struct FakeKernel {
        rules: Vec<(u32, Option<String>, String, u32)>,
        routes: HashMap<u32, TableRoute>,
        rules6: Vec<(u32, Option<String>, String, u32)>,
        routes6: HashMap<u32, TableRoute>,
        calls: Vec<Vec<String>>,
        fail_on: Vec<String>,
    }

    impl FakeKernel {
        fn mutating_calls(&self) -> usize {
            self.calls
                .iter()
                .filter(|argv| {
                    argv.iter()
                        .any(|arg| ["add", "del", "replace", "flush"].contains(&arg.as_str()))
                })
                .count()
        }
        fn calls_containing(&self, needle: &str) -> usize {
            self.calls
                .iter()
                .filter(|argv| argv.join(" ").contains(needle))
                .count()
        }
    }

    impl CommandRunner for FakeKernel {
        fn run(&mut self, argv: &[&str], _stdin: Option<&str>) -> Result<CmdOutput, String> {
            let owned: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
            self.calls.push(owned.clone());
            let joined = owned.join(" ");
            if self.fail_on.iter().any(|n| joined.contains(n)) {
                return Ok(CmdOutput::failed("fake failure"));
            }
            let v6 = argv.get(1) == Some(&"-6");
            let a: Vec<&str> = if v6 {
                let mut a = vec![argv[0]];
                a.extend_from_slice(&argv[2..]);
                a
            } else {
                argv.to_vec()
            };
            let rules = if v6 {
                &mut self.rules6
            } else {
                &mut self.rules
            };
            let routes = if v6 {
                &mut self.routes6
            } else {
                &mut self.routes
            };
            match a.as_slice() {
                ["ip", "rule", "show"] => {
                    let mut rules = rules.clone();
                    rules.sort();
                    let text = rules
                        .iter()
                        .map(|(prio, iif, prefix, table)| match iif {
                            // iproute2's rendering of an
                            // iif-restricted rule.
                            Some(iif) => {
                                format!("{prio}:\tfrom all iif {iif} to {prefix} lookup {table}")
                            }
                            None => {
                                format!("{prio}:\tfrom all to {prefix} lookup {table}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    Ok(CmdOutput::ok(text))
                }
                ["ip", "rule", verb, rest @ ..]
                    if (*verb == "add" || *verb == "del") && rest.len() >= 6 =>
                {
                    // `rule add|del [iif <if>] to <prefix>
                    // priority <p> table <t>` (F92: the
                    // iif form is what the agent installs;
                    // the bare form is the pre-F92 shape a
                    // migration retracts).
                    let (iif, rest) = match rest {
                        ["iif", iif, rest @ ..] => (Some(iif.to_string()), rest),
                        _ => (None, rest),
                    };
                    let ["to", prefix, "priority", prio, "table", table] = rest else {
                        return Ok(CmdOutput::failed("fake: bad rule argv"));
                    };
                    let entry = (
                        prio.parse().unwrap(),
                        iif,
                        prefix.to_string(),
                        table.parse().unwrap(),
                    );
                    if *verb == "add" {
                        if rules.contains(&entry) {
                            return Ok(CmdOutput::failed("RTNETLINK answers: File exists"));
                        }
                        rules.push(entry);
                        Ok(CmdOutput::ok(""))
                    } else if let Some(pos) = rules.iter().position(|r| *r == entry) {
                        rules.remove(pos);
                        Ok(CmdOutput::ok(""))
                    } else {
                        Ok(CmdOutput::failed("RTNETLINK answers: No such file"))
                    }
                }
                ["ip", "route", "show", "table", table] => {
                    let table: u32 = table.parse().unwrap();
                    // Real iproute2 fails the read of a
                    // table that does not exist yet
                    // (exit 2, probed on 6.1.0; F58),
                    // instead of dumping it empty. A
                    // table with no route in the model
                    // is absent.
                    if !routes.contains_key(&table) {
                        let family = if v6 { "ipv6" } else { "ipv4" };
                        return Ok(CmdOutput::failed(format!(
                            "Error: {family}: FIB table does not exist.\nDump terminated"
                        )));
                    }
                    let text = match routes.get(&table) {
                        None => String::new(),
                        Some(TableRoute::Blackhole(prefix)) => {
                            format!("blackhole {prefix} proto static")
                        }
                        Some(TableRoute::Route(prefix, hops)) => {
                            if hops.len() == 1 {
                                match &hops[0].via {
                                    Some(via) => format!(
                                        "{prefix} via {via} dev {} proto static",
                                        hops[0].dev
                                    ),
                                    None => format!("{prefix} dev {} proto static", hops[0].dev),
                                }
                            } else {
                                let mut text = format!("{prefix} proto static");
                                for hop in hops {
                                    text.push_str("\n\tnexthop ");
                                    if let Some(via) = &hop.via {
                                        text.push_str(&format!("via {via} "));
                                    }
                                    text.push_str(&format!("dev {} weight 1", hop.dev));
                                }
                                text
                            }
                        }
                    };
                    Ok(CmdOutput::ok(text))
                }
                ["ip", "route", "replace", ..] => {
                    // argv: ip route replace
                    // <prefix|blackhole prefix> table T
                    // [via X dev Y | nexthop ...]. The
                    // table is part of the NODE_SPEC:
                    // real iproute2 rejects it after
                    // nexthop sections (F59), so the fake
                    // does too.
                    let body = &a[3..];
                    let table_at = body.iter().position(|tok| *tok == "table");
                    let nexthop_at = body.iter().position(|tok| *tok == "nexthop");
                    if let (Some(table_at), Some(nexthop_at)) = (table_at, nexthop_at) {
                        if table_at > nexthop_at {
                            return Ok(CmdOutput::failed(
                                "Error: \"nexthop\" or end of line is expected instead of \"table\".",
                            ));
                        }
                    }
                    let Some(table_at) = table_at else {
                        return Ok(CmdOutput::failed("Error: table is required."));
                    };
                    let table: u32 = body[table_at + 1].parse().unwrap();
                    let head = &body[..table_at];
                    let tail = &body[table_at + 2..];
                    let route = if head[0] == "blackhole" {
                        TableRoute::Blackhole(head[1].to_string())
                    } else {
                        let prefix = head[0].to_string();
                        let mut hops = Vec::new();
                        let mut via: Option<String> = None;
                        let mut iter = tail.iter().peekable();
                        while let Some(tok) = iter.next() {
                            match *tok {
                                "via" => via = iter.next().map(|s| s.to_string()),
                                "dev" => {
                                    if let Some(dev) = iter.next() {
                                        hops.push(Nexthop {
                                            dev: dev.to_string(),
                                            via: via.take(),
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                        TableRoute::Route(prefix, hops)
                    };
                    routes.insert(table, route);
                    Ok(CmdOutput::ok(""))
                }
                ["ip", "route", "flush", "table", table] => {
                    routes.remove(&table.parse().unwrap());
                    Ok(CmdOutput::ok(""))
                }
                ["ip", "route", "show", "default"] => Ok(CmdOutput::ok(
                    "default via 203.0.113.1 dev eth1 proto static",
                )),
                _ => Ok(CmdOutput::ok("")),
            }
        }
    }

    /// A link-state source with a scripted map (default
    /// usable).
    #[derive(Default)]
    struct FakeLinkStates {
        down: HashSet<String>,
    }

    impl LinkStateSource for FakeLinkStates {
        fn usable(&mut self, if_name: &str) -> bool {
            !self.down.contains(if_name)
        }
    }

    /// A probe with scripted per-address outcomes.
    #[derive(Default)]
    struct FakeProbe {
        script: HashMap<std::net::IpAddr, VecDeque<Option<Duration>>>,
    }

    impl ProbeTransport for FakeProbe {
        fn probe(
            &mut self,
            target: std::net::IpAddr,
            _scope: Option<&str>,
            _timeout: Duration,
        ) -> Option<Duration> {
            self.script
                .get_mut(&target)
                .and_then(|queue| queue.pop_front())
                .unwrap_or(None)
        }
    }

    // -- fixtures ----------------------------------------------

    fn plan_with(lines: Vec<&str>) -> EdgePlan {
        EdgePlan {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::Kernel,
            vpp_api: lines.iter().map(|s| s.to_string()).collect(),
            // One LAN ingress (F92): steering rules are
            // installed per forwarding interface.
            forwarding_interfaces: vec!["lan0".to_string()],
            ..Default::default()
        }
    }

    /// Two links (gold on eth1 via a gateway, backup on
    /// eth2 direct) and one rule over both.
    fn two_link_plan(groups: &str, fallback: &str, class_order: &str) -> EdgePlan {
        plan_with(vec![
            "multilink link add pci:1 labels gold via 203.0.113.1 if eth1",
            "multilink link add pci:2 labels backup via ? if eth2",
            "acl ml-r1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
            &format!(
                "multilink policy rule r1 priority 10 acl ml-r1 fallback {fallback} order {class_order} attach lan-rx override-default-route false class default groups {groups}"
            ),
        ])
    }

    fn usable_all(desired: &KernelDesired) -> HashMap<String, bool> {
        desired
            .links
            .iter()
            .map(|link| (link.key.clone(), true))
            .collect()
    }

    // -- tests --------------------------------------------------

    #[test]
    fn desired_parses_prefixes_and_sorts_rules() {
        let plan = plan_with(vec![
            "multilink link add tunnel-1 labels to-hq via 10.100.0.3 if fwvx1",
            "acl ml-b permit src any sport any dst 10.60.0.0/16 proto any dport any",
            "multilink policy rule b priority 20 acl ml-b fallback drop order priority attach lan-rx override-default-route false class default groups priority:to-hq",
            "acl ml-a permit src any sport any dst 10.50.0.0/16 proto any dport any",
            "multilink policy rule a priority 10 acl ml-a fallback by-destination order priority attach lan-rx override-default-route false class default groups priority:to-hq",
        ]);
        let desired = desired_from_plan(&plan).unwrap();
        assert_eq!(desired.links.len(), 1);
        assert_eq!(desired.links[0].if_name, "fwvx1");
        // Evaluation order is (priority, rule id): a
        // takes band slot 0, b slot 1.
        assert_eq!(desired.rules[0].rule_id, "a");
        assert_eq!(desired.rules[0].prefix, "10.50.0.0/16");
        assert_eq!(desired.rules[1].rule_id, "b");
        assert!(desired.rules[1].fallback_drop);
    }

    #[test]
    fn priority_steering_installs_and_reconcile_is_idempotent() {
        let plan = two_link_plan("priority:gold,backup", "by-destination", "priority");
        let desired = desired_from_plan(&plan).unwrap();
        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable_all(&desired),
            (None, None),
        );
        assert_eq!(
            selections["r1"],
            SteeringSelection::Forward(vec![Nexthop {
                dev: "eth1".into(),
                via: Some("203.0.113.1".into()),
            }])
        );
        let mut kernel = FakeKernel::default();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(
            kernel.rules,
            vec![(
                20000,
                Some("lan0".to_string()),
                "10.50.0.0/16".to_string(),
                200
            )]
        );
        assert_eq!(
            kernel.routes[&200],
            TableRoute::Route(
                "10.50.0.0/16".into(),
                vec![Nexthop {
                    dev: "eth1".into(),
                    via: Some("203.0.113.1".into()),
                }],
            )
        );
        let mutations = kernel.mutating_calls();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(
            kernel.mutating_calls(),
            mutations,
            "a second reconcile must not mutate anything"
        );
    }

    #[test]
    fn link_quality_switches_after_hysteresis_and_best_effort_holds() {
        // low-latency class: ranks by delay, loss
        // ceiling 1%. Gold is faster; backup is slower.
        let plan = plan_with(vec![
            "multilink link add pci:1 labels gold via 203.0.113.1 if eth1",
            "multilink link add pci:2 labels backup via ? if eth2",
            "acl ml-r1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
            "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order link-quality attach lan-rx override-default-route false class low-latency groups link-quality:gold,backup",
        ]);
        let desired = desired_from_plan(&plan).unwrap();
        let usable = usable_all(&desired);
        let mut engine = SteeringEngine::default();
        let mut quality: HashMap<String, (f64, f64, f64)> = HashMap::new();
        quality.insert("eth1".into(), (0.0, 100.0, 0.0));
        quality.insert("eth2".into(), (0.0, 300.0, 0.0));
        let pick =
            |engine: &mut SteeringEngine, quality: &HashMap<String, (f64, f64, f64)>| -> String {
                match &compute_selections(engine, &desired, quality, &usable, (None, None))["r1"] {
                    SteeringSelection::Forward(hops) => hops[0].dev.clone(),
                    other => panic!("expected Forward, got {other:?}"),
                }
            };
        assert_eq!(pick(&mut engine, &quality), "eth1");
        // Gold's loss jumps over the ceiling; its delay
        // stays best. Hysteresis: two evaluations keep
        // it, the third flips eligibility to backup.
        quality.insert("eth1".into(), (5.0, 100.0, 0.0));
        assert_eq!(pick(&mut engine, &quality), "eth1", "1st evaluation");
        assert_eq!(pick(&mut engine, &quality), "eth1", "2nd evaluation");
        assert_eq!(pick(&mut engine, &quality), "eth2", "3rd evaluation flips");
        // Best-effort: with both links over the default
        // class's loss ceiling, the lower-loss one is
        // used anyway (a fresh engine, the default
        // class profile).
        let plan = two_link_plan("link-quality:gold,backup", "by-destination", "link-quality");
        let desired = desired_from_plan(&plan).unwrap();
        let usable = usable_all(&desired);
        let mut engine = SteeringEngine::default();
        let mut quality: HashMap<String, (f64, f64, f64)> = HashMap::new();
        quality.insert("eth1".into(), (20.0, 50.0, 0.0));
        quality.insert("eth2".into(), (8.0, 50.0, 0.0));
        let selections = compute_selections(&mut engine, &desired, &quality, &usable, (None, None));
        match &selections["r1"] {
            SteeringSelection::Forward(hops) => assert_eq!(hops[0].dev, "eth2"),
            other => panic!("expected Forward, got {other:?}"),
        }
    }

    #[test]
    fn requirement_override_changes_the_kernel_steering_selection() {
        // ML-03 on the kernel plane: the same override
        // the VPP form applies. Telephony's loss ceiling
        // is 3%, so gold at 10% loss is ineligible and
        // the clean, slower backup wins; a per-policy
        // override raising the loss ceiling to 20% and
        // ranking by delay makes the fast link win.
        let plan = |requirements: &str| {
            plan_with(vec![
                "multilink link add pci:1 labels gold via 203.0.113.1 if eth1",
                "multilink link add pci:2 labels backup via ? if eth2",
                "acl ml-r1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
                &format!(
                    "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order link-quality attach lan-rx override-default-route false class telephony groups link-quality:gold,backup requirements {requirements}"
                ),
            ])
        };
        let mut quality: HashMap<String, (f64, f64, f64)> = HashMap::new();
        quality.insert("eth1".into(), (10.0, 10.0, 1.0));
        quality.insert("eth2".into(), (0.0, 100.0, 1.0));
        let pick = |requirements: &str| -> String {
            let desired = desired_from_plan(&plan(requirements)).unwrap();
            let usable = usable_all(&desired);
            let mut engine = SteeringEngine::default();
            match &compute_selections(&mut engine, &desired, &quality, &usable, (None, None))["r1"]
            {
                SteeringSelection::Forward(hops) => hops[0].dev.clone(),
                other => panic!("expected Forward, got {other:?}"),
            }
        };
        assert_eq!(pick("-"), "eth2");
        assert_eq!(pick("loss=20,metric=delay"), "eth1");
    }

    #[test]
    fn fallback_by_destination_retracts_and_drop_blackholes() {
        let plan = two_link_plan("priority:gold,backup", "by-destination", "priority");
        let desired = desired_from_plan(&plan).unwrap();
        let mut engine = SteeringEngine::default();
        let mut kernel = FakeKernel::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable_all(&desired),
            (None, None),
        );
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(kernel.rules.len(), 1);
        // Both devices go down: nothing is usable, the
        // by-destination fallback removes the rule and
        // flushes the table.
        let mut down: HashMap<String, bool> = HashMap::new();
        down.insert("eth1".into(), false);
        down.insert("eth2".into(), false);
        let selections =
            compute_selections(&mut engine, &desired, &HashMap::new(), &down, (None, None));
        assert_eq!(selections["r1"], SteeringSelection::ByDestination);
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert!(kernel.rules.is_empty());
        assert!(kernel.routes.is_empty());

        // The drop fallback blackholes instead.
        let plan = two_link_plan("priority:gold,backup", "drop", "priority");
        let desired = desired_from_plan(&plan).unwrap();
        let selections =
            compute_selections(&mut engine, &desired, &HashMap::new(), &down, (None, None));
        assert_eq!(selections["r1"], SteeringSelection::Drop);
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(kernel.rules.len(), 1);
        assert_eq!(
            kernel.routes[&200],
            TableRoute::Blackhole("10.50.0.0/16".into())
        );
    }

    #[test]
    fn load_balancing_renders_ecmp_and_shrinks_with_the_usable_set() {
        let plan = two_link_plan(
            "load-balancing:gold,backup",
            "by-destination",
            "load-balancing",
        );
        let desired = desired_from_plan(&plan).unwrap();
        let mut engine = SteeringEngine::default();
        let mut kernel = FakeKernel::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable_all(&desired),
            (None, None),
        );
        match &selections["r1"] {
            SteeringSelection::Forward(hops) => {
                assert_eq!(hops.len(), 2, "ECMP carries both usable labels");
                assert_eq!(hops[0].dev, "eth1");
                assert_eq!(hops[1].dev, "eth2");
            }
            other => panic!("expected Forward, got {other:?}"),
        }
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(
            kernel.routes[&200],
            TableRoute::Route(
                "10.50.0.0/16".into(),
                vec![
                    Nexthop {
                        dev: "eth1".into(),
                        via: Some("203.0.113.1".into()),
                    },
                    Nexthop {
                        dev: "eth2".into(),
                        via: None,
                    },
                ],
            )
        );
        // eth2 goes down: the multipath shrinks to the
        // surviving nexthop.
        let mut usable = usable_all(&desired);
        usable.insert("pci:2".into(), false);
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable,
            (None, None),
        );
        reconcile(&mut kernel, &desired, &selections).unwrap();
        match &kernel.routes[&200] {
            TableRoute::Route(_, hops) => assert_eq!(hops.len(), 1),
            other => panic!("expected a route, got {other:?}"),
        }
    }

    #[test]
    fn first_reconcile_on_an_absent_table_installs_the_route() {
        // F58 (Phase 6 tranche 23): the first kernel
        // multilink apply answered 502 because the
        // band table did not exist yet and
        // `ip route show table 200` fails on an absent
        // table instead of dumping it empty; the
        // replace that would create it was never
        // reached. The fake models the probed
        // iproute2 failure, so a fresh kernel here is
        // the first-apply state.
        let plan = two_link_plan("priority:gold,backup", "by-destination", "priority");
        let desired = desired_from_plan(&plan).unwrap();
        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable_all(&desired),
            (None, None),
        );
        let mut kernel = FakeKernel::default();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert!(kernel.routes.contains_key(&200));
        assert_eq!(kernel.calls_containing("ip route show table 200"), 1);
        assert_eq!(kernel.calls_containing("ip route replace"), 1);

        // The absent-table tolerance is narrow: any
        // other failure of the same read still fails
        // the reconcile, and no replace is attempted.
        let mut kernel = FakeKernel::default();
        kernel.fail_on.push("route show table".into());
        let err = reconcile(&mut kernel, &desired, &selections).unwrap_err();
        assert!(err.contains("ip route show failed"), "{err}");
        assert_eq!(kernel.calls_containing("ip route replace"), 0);
    }

    #[test]
    fn route_argv_puts_table_before_the_nexthop_sections() {
        // F59 (Phase 6 tranche 23): the ECMP form
        // trailed `table 200` after the nexthop
        // sections, which iproute2 rejects; `table`
        // is part of the NODE_SPEC and precedes the
        // INFO_SPEC in every shape.
        let hop = |dev: &str, via: Option<&str>| Nexthop {
            dev: dev.into(),
            via: via.map(str::to_string),
        };
        let ecmp = TableRoute::Route(
            "10.50.0.0/16".into(),
            vec![hop("eth1", Some("203.0.113.1")), hop("eth2", None)],
        );
        assert_eq!(
            route_argv("10.50.0.0/16", &ecmp, 200, false),
            vec![
                "ip",
                "route",
                "replace",
                "10.50.0.0/16",
                "table",
                "200",
                "nexthop",
                "via",
                "203.0.113.1",
                "dev",
                "eth1",
                "nexthop",
                "dev",
                "eth2",
            ]
        );
        let single = TableRoute::Route(
            "10.50.0.0/16".into(),
            vec![hop("eth1", Some("203.0.113.1"))],
        );
        assert_eq!(
            route_argv("10.50.0.0/16", &single, 200, false),
            vec![
                "ip",
                "route",
                "replace",
                "10.50.0.0/16",
                "table",
                "200",
                "via",
                "203.0.113.1",
                "dev",
                "eth1",
            ]
        );
        let blackhole = TableRoute::Blackhole("fd00:50::/64".into());
        assert_eq!(
            route_argv("fd00:50::/64", &blackhole, 201, true),
            vec![
                "ip",
                "-6",
                "route",
                "replace",
                "blackhole",
                "fd00:50::/64",
                "table",
                "201",
            ]
        );
    }

    #[test]
    fn retraction_only_touches_the_agent_band() {
        let mut kernel = FakeKernel::default();
        // A foreign rule (another owner's band) and an
        // agent rule.
        kernel
            .rules
            .push((1000, None, "10.0.0.0/8".to_string(), 100));
        kernel.rules.push((
            20000,
            Some("lan0".to_string()),
            "10.50.0.0/16".to_string(),
            200,
        ));
        kernel.routes.insert(
            200,
            TableRoute::Route(
                "10.50.0.0/16".into(),
                vec![Nexthop {
                    dev: "eth1".into(),
                    via: None,
                }],
            ),
        );
        reconcile(&mut kernel, &KernelDesired::default(), &HashMap::new()).unwrap();
        assert_eq!(
            kernel.rules,
            vec![(1000, None, "10.0.0.0/8".to_string(), 100)]
        );
        assert!(kernel.routes.is_empty());
    }

    #[test]
    fn steering_rules_are_restricted_to_the_ingress_interfaces() {
        // F92, kernel form: the unrestricted pre-F92
        // rule matched WAN-ingress replies too. One
        // rule per forwarding interface is installed,
        // a live unrestricted rule is migrated
        // (retracted, then the iif forms installed),
        // and a plan with no forwarding interface
        // installs no steering rule.
        let mut plan = two_link_plan("priority:gold,backup", "by-destination", "priority");
        plan.forwarding_interfaces = vec!["lan0".to_string(), "fwvx1".to_string()];
        let desired = desired_from_plan(&plan).unwrap();
        assert_eq!(desired.ingress, vec!["lan0", "fwvx1"]);
        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable_all(&desired),
            (None, None),
        );
        let mut kernel = FakeKernel::default();
        // The live pre-F92 shape: same slot, no iif.
        kernel
            .rules
            .push((20000, None, "10.50.0.0/16".to_string(), 200));
        reconcile(&mut kernel, &desired, &selections).unwrap();
        let mut rules = kernel.rules.clone();
        rules.sort();
        assert_eq!(
            rules,
            vec![
                (
                    20000,
                    Some("fwvx1".to_string()),
                    "10.50.0.0/16".to_string(),
                    200
                ),
                (
                    20000,
                    Some("lan0".to_string()),
                    "10.50.0.0/16".to_string(),
                    200
                ),
            ]
        );
        // Idempotent: no further mutating command.
        let mutations = kernel.mutating_calls();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(kernel.mutating_calls(), mutations);
        // No forwarding interface: no steering rule
        // (the table content still converges).
        let mut plan = two_link_plan("priority:gold,backup", "by-destination", "priority");
        plan.forwarding_interfaces = Vec::new();
        let desired = desired_from_plan(&plan).unwrap();
        let mut kernel = FakeKernel::default();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert!(kernel.rules.is_empty(), "{:?}", kernel.rules);
        assert_eq!(kernel.calls_containing("ip rule add"), 0);
    }

    #[test]
    fn target_converge_uses_fresh_quality_and_ignores_stale() {
        // Fresh quality says the gold link is dead
        // (loss 100 under the default class): the
        // converge steers to backup.
        let plan = two_link_plan("link-quality:gold,backup", "by-destination", "link-quality");
        for (age_secs, expect_dev) in [(0u64, "eth2"), (3600u64, "eth1")] {
            let dir = tempfile::tempdir().unwrap();
            let mut state = KernelMlState::default();
            state.quality.insert(
                "eth1".into(),
                QualitySample {
                    loss_pct: 100.0,
                    delay_ms: 50.0,
                    jitter_ms: 0.0,
                    at_unix: now_unix().saturating_sub(age_secs),
                },
            );
            save_state(dir.path(), &state).unwrap();
            let mut target = KernelMultilinkTarget::with_link_states(
                dir.path(),
                Box::new(FakeLinkStates::default()),
            )
            .unwrap();
            let mut kernel = FakeKernel::default();
            target.converge_plan(&plan, &mut kernel).unwrap();
            match &target.state().selections["r1"] {
                SteeringSelection::Forward(hops) => {
                    assert_eq!(hops[0].dev, expect_dev, "age {age_secs}s")
                }
                other => panic!("expected Forward, got {other:?}"),
            }
            assert_eq!(kernel.rules.len(), 1);
        }
    }

    #[test]
    fn steering_cycle_installs_then_retracts_with_the_applied_state() {
        let dir = tempfile::tempdir().unwrap();
        let applier = Applier::new(dir.path()).unwrap();
        let plan = two_link_plan("priority:gold,backup", "by-destination", "priority");
        applier
            .save_applied(&crate::applier::AppliedState {
                requests: Vec::new(),
                plan,
                failed: false,
                multilink: MultilinkState::default(),
            })
            .unwrap();
        let mut kernel = FakeKernel::default();
        let mut states = FakeLinkStates::default();
        let mut monitor = QualityMonitor::new(FakeProbe::default());
        let mut engine = SteeringEngine::default();
        steering_cycle(
            dir.path(),
            &applier,
            &mut kernel,
            &mut states,
            &mut monitor,
            &mut engine,
        )
        .unwrap();
        assert_eq!(kernel.rules.len(), 1);
        assert_eq!(kernel.calls_containing("ip rule add"), 1);
        // The applied state disappears (a reset): the
        // next cycle retracts the steering.
        std::fs::remove_file(dir.path().join("applied.json")).unwrap();
        steering_cycle(
            dir.path(),
            &applier,
            &mut kernel,
            &mut states,
            &mut monitor,
            &mut engine,
        )
        .unwrap();
        assert!(kernel.rules.is_empty());
        assert!(kernel.routes.is_empty());
    }

    /// One dual-stack plan: the same label on a v4 link
    /// (eth1) and a v6 link (eth2), one rule per family.
    fn dual_stack_plan() -> EdgePlan {
        plan_with(vec![
            "multilink link add pci:1 labels gold via 203.0.113.1 if eth1",
            "multilink link add pci:2 labels gold via 2001:db8::1 if eth2",
            "acl ml-r1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
            "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order priority attach lan-rx override-default-route false class default groups priority:gold",
            "acl ml-r6 permit src any sport any dst 2001:db8:1::/48 proto any dport any",
            "multilink policy rule r6 priority 10 acl ml-r6 fallback drop order priority attach lan-rx override-default-route false class default groups priority:gold",
        ])
    }

    #[test]
    fn ipv6_rules_steer_in_the_v6_space_with_family_local_slots() {
        let desired = desired_from_plan(&dual_stack_plan()).unwrap();
        let v6_rule = desired.rules.iter().find(|r| r.rule_id == "r6").unwrap();
        assert!(v6_rule.v6);
        assert_eq!(v6_rule.prefix, "2001:db8:1::/48");
        let v4_rule = desired.rules.iter().find(|r| r.rule_id == "r1").unwrap();
        assert!(!v4_rule.v6);

        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &HashMap::new(),
            &usable_all(&desired),
            (None, None),
        );
        // The v6 rule steers over the v6 link only, even
        // though its label also names the v4 link.
        assert_eq!(
            selections["r6"],
            SteeringSelection::Forward(vec![Nexthop {
                dev: "eth2".into(),
                via: Some("2001:db8::1".into()),
            }])
        );
        assert_eq!(
            selections["r1"],
            SteeringSelection::Forward(vec![Nexthop {
                dev: "eth1".into(),
                via: Some("203.0.113.1".into()),
            }])
        );

        let mut kernel = FakeKernel::default();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        // Each family takes its own slot 0: the same
        // priority and table numbers in separate rule
        // spaces.
        assert_eq!(
            kernel.rules,
            vec![(
                20000,
                Some("lan0".to_string()),
                "10.50.0.0/16".to_string(),
                200
            )]
        );
        assert_eq!(
            kernel.rules6,
            vec![(
                20000,
                Some("lan0".to_string()),
                "2001:db8:1::/48".to_string(),
                200
            )]
        );
        assert_eq!(
            kernel.routes6[&200],
            TableRoute::Route(
                "2001:db8:1::/48".into(),
                vec![Nexthop {
                    dev: "eth2".into(),
                    via: Some("2001:db8::1".into()),
                }],
            )
        );
        assert!(kernel.calls.iter().any(|argv| argv.join(" ")
            == "ip -6 rule add iif lan0 to 2001:db8:1::/48 priority 20000 table 200"));
        // Idempotent in both families.
        let mutations = kernel.mutating_calls();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(kernel.mutating_calls(), mutations);
        // Retraction clears both families' bands.
        reconcile(&mut kernel, &KernelDesired::default(), &HashMap::new()).unwrap();
        assert!(kernel.rules.is_empty());
        assert!(kernel.rules6.is_empty());
        assert!(kernel.routes6.is_empty());
    }

    #[test]
    fn gateway6_dual_stack_quality_and_retract_are_per_family() {
        // F57: two dual-stack WANs, same labels per
        // family, distinct link keys on the same
        // interfaces. Reversed per-family quality must
        // steer each family over a different WAN, and
        // removing the v6 links retracts only the v6
        // band.
        let plan = plan_with(vec![
            "multilink link add pci:1 labels gold via 203.0.113.1 if eth1",
            "multilink link add pci:1#v6 labels gold via fe80::1 if eth1",
            "multilink link add pci:2 labels backup via 198.51.100.1 if eth2",
            "multilink link add pci:2#v6 labels backup via 2001:db8:2::1 if eth2",
            "acl ml-r1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
            "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order priority attach lan-rx override-default-route false class default groups link-quality:gold,backup",
            "acl ml-r6 permit src any sport any dst 2001:db8:1::/48 proto any dport any",
            "multilink policy rule r6 priority 10 acl ml-r6 fallback drop order priority attach lan-rx override-default-route false class default groups link-quality:gold,backup",
        ]);
        let desired = desired_from_plan(&plan).unwrap();
        let keys: Vec<&str> = desired.links.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, vec!["pci:1", "pci:1#v6", "pci:2", "pci:2#v6"]);
        // IPv4: gold bad, backup good. IPv6: reversed.
        let quality = HashMap::from([
            ("eth1".to_string(), (100.0, 10.0, 0.0)),
            ("eth1#v6".to_string(), (0.0, 10.0, 0.0)),
            ("eth2".to_string(), (0.0, 10.0, 0.0)),
            ("eth2#v6".to_string(), (100.0, 10.0, 0.0)),
        ]);
        let mut engine = SteeringEngine::default();
        let selections = compute_selections(
            &mut engine,
            &desired,
            &quality,
            &usable_all(&desired),
            (None, None),
        );
        assert_eq!(
            selections["r1"],
            SteeringSelection::Forward(vec![Nexthop {
                dev: "eth2".into(),
                via: Some("198.51.100.1".into()),
            }])
        );
        assert_eq!(
            selections["r6"],
            SteeringSelection::Forward(vec![Nexthop {
                dev: "eth1".into(),
                via: Some("fe80::1".into()),
            }])
        );
        let mut kernel = FakeKernel::default();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert!(kernel.calls.iter().any(|argv| argv
            .join(" ")
            .contains("ip -6 route replace 2001:db8:1::/48 table 200 via fe80::1 dev eth1")));
        let mutations = kernel.mutating_calls();
        reconcile(&mut kernel, &desired, &selections).unwrap();
        assert_eq!(kernel.mutating_calls(), mutations);
        // gateway6 removed on both WANs: only the v6
        // band retracts, IPv4 steering stands.
        let plan_v4 = plan_with(vec![
            "multilink link add pci:1 labels gold via 203.0.113.1 if eth1",
            "multilink link add pci:2 labels backup via 198.51.100.1 if eth2",
            "acl ml-r1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
            "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order priority attach lan-rx override-default-route false class default groups link-quality:gold,backup",
        ]);
        let desired_v4 = desired_from_plan(&plan_v4).unwrap();
        let selections_v4 = compute_selections(
            &mut engine,
            &desired_v4,
            &quality,
            &usable_all(&desired_v4),
            (None, None),
        );
        reconcile(&mut kernel, &desired_v4, &selections_v4).unwrap();
        assert!(kernel.rules6.is_empty());
        assert!(kernel.routes6.is_empty());
        assert_eq!(kernel.rules.len(), 1);
        assert_eq!(kernel.routes.len(), 1);
    }

    #[test]
    fn ipv6_state_written_before_the_extension_loads_as_ipv4() {
        // A persisted rule without the `v6` flag (the
        // pre-extension shape) deserialises as IPv4.
        let text = r#"{"links":[],"rules":[{"rule_id":"r1","prefix":"10.50.0.0/16","priority":10,"fallback_drop":false,"order":"priority","override_route":false,"class":"default","groups":[]}]}"#;
        let desired: KernelDesired = serde_json::from_str(text).unwrap();
        assert!(!desired.rules[0].v6);
    }
}
