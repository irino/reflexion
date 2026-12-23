// SPDX-License-Identifier: AGPL-3.0-or-later
//! ml-core: the VPP-independent core of the reflexion
//! multilink node (Phase 5 design, `phase5-multilink-node-
//! design.md` sections 2, 3 and 9).
//!
//! This crate holds the fwabf-equivalent tables — labels,
//! links, policies, attach sets, per-interface quality — and
//! the forwarding-decision algorithm of design section 3,
//! with no VPP dependency, so the whole behaviour is unit-
//! testable. The VPP plugin (design D2/D3) owns packet
//! handling, the ACL lookup and the FIB lookup; it feeds
//! their results into [`Engine::decide`] and enforces the
//! returned decision.
//!
//! Quality selection is threshold eligibility only (user
//! decision 2026-12-04: a weighted-sum score mode was
//! dropped, because the original fwabf formula is not
//! published and threshold eligibility is the documented
//! mainstream shape). The per-class requirement profiles
//! default to the ITU-T G.1010-derived table of design
//! section 9.3 and are replaceable at runtime through
//! [`Engine::set_requirement`] /
//! [`Engine::replace_requirements`]. A policy may also
//! carry a per-policy [`RequirementOverride`] (ML-03,
//! patch 69 — a reflexion extension; neither the fork's
//! multilink policy model nor the original agent carries
//! per-policy numeric thresholds), merged field by field
//! over its class profile.

use std::collections::HashMap;
use std::net::IpAddr;

/// A path-label ID. The agent allocates names to IDs; the
/// data plane only ever sees IDs (design section 2.1).
pub type LabelId = u8;

/// An address family. The original fwabf is IPv4-only;
/// IPv6 support is a reflexion extension (ML-02, patch
/// 68), so the family is carried explicitly wherever the
/// two families' state must not mix: attachments are
/// per-family (a policy attaches on the ip4 arc, the ip6
/// arc, or both), counters are kept per family, quality
/// is fed per family (F57: a dual-stack interface's IPv4
/// and IPv6 gateways are probed separately, so one
/// family's loss must not mark the other family's link
/// ineligible), and a packet is only ever steered over
/// a link whose next hop is of the packet's own family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    V4,
    V6,
}

impl Family {
    /// The family of an address.
    pub fn of(addr: IpAddr) -> Self {
        if addr.is_ipv6() {
            Family::V6
        } else {
            Family::V4
        }
    }
}

/// One link: the triple *(label ID set, next hop, VPP
/// interface)* of design section 2.1. Links are identified
/// by their position in programming order; [`Engine::links`]
/// exposes the table and [`Decision::Forward`] refers to a
/// link by that index. The next hop's family is the link's
/// family: a link carries traffic of its own family only.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub labels: Vec<LabelId>,
    pub next_hop: IpAddr,
    pub if_index: u32,
}

/// How the labels of one group are tried (design 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupOrder {
    /// The first usable label wins.
    Priority,
    /// A random usable label wins (`random` in the CLI).
    LoadBalancing,
    /// The label whose link has the best current quality
    /// wins (`quality` in the CLI).
    LinkQuality,
}

/// One group of a policy: an ordered label list with its
/// own selection order.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub order: GroupOrder,
    pub labels: Vec<LabelId>,
}

/// What happens when no group yields a usable label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Pass to the normal destination FIB lookup (default).
    ByDestination,
    /// Drop the packet (counted).
    Drop,
}

/// A multilink policy (design section 2.2), created per
/// multilink rule. `class` names the quality requirement
/// profile (design section 9.4); it defaults to `default`.
#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub id: u32,
    pub acl_index: Option<u32>,
    pub override_default_route: bool,
    pub fallback: Fallback,
    /// Policy-level order: try a random group first, then
    /// the remaining groups in order (`select_group
    /// random` in the CLI).
    pub select_group_random: bool,
    pub class: String,
    /// Per-policy quality-requirement override (ML-03),
    /// merged over the `class` profile at evaluation
    /// time; `None` is the pre-extension behaviour,
    /// bit-identical.
    pub requirement_override: Option<RequirementOverride>,
    pub groups: Vec<Group>,
}

impl Policy {
    /// A policy with the documented defaults: by-destination
    /// fallback, groups in order, no default-route override,
    /// the `default` class profile.
    pub fn new(id: u32, groups: Vec<Group>) -> Self {
        Policy {
            id,
            acl_index: None,
            override_default_route: false,
            fallback: Fallback::ByDestination,
            select_group_random: false,
            class: "default".to_string(),
            requirement_override: None,
            groups,
        }
    }
}

/// The quality metrics of one interface, as fed by the
/// agent's monitors (design section 2.4): loss in percent,
/// delay (RTT) and jitter in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    pub loss_pct: f64,
    pub delay_ms: f64,
    pub jitter_ms: f64,
}

/// The single metric a requirement profile ranks links by
/// when none is eligible (best-effort) — and the general
/// tie-break direction (design section 9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Loss,
    Delay,
    Jitter,
}

impl Metric {
    fn value(self, q: Quality) -> f64 {
        match self {
            Metric::Loss => q.loss_pct,
            Metric::Delay => q.delay_ms,
            Metric::Jitter => q.jitter_ms,
        }
    }
}

/// One class profile of the requirement table: eligibility
/// ceilings per metric. A `None` ceiling is non-binding
/// (design section 9.2 rule 4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Requirement {
    pub max_delay_ms: Option<f64>,
    pub max_loss_pct: Option<f64>,
    pub max_jitter_ms: Option<f64>,
    pub metric: Metric,
}

impl Requirement {
    /// True when every binding metric of `q` is at or under
    /// its ceiling.
    pub fn is_eligible(&self, q: &Quality) -> bool {
        fn under(value: f64, ceiling: Option<f64>) -> bool {
            ceiling.is_none_or(|c| value <= c)
        }
        under(q.delay_ms, self.max_delay_ms)
            && under(q.loss_pct, self.max_loss_pct)
            && under(q.jitter_ms, self.max_jitter_ms)
    }
}

/// A per-policy quality-requirement override (ML-03,
/// patch 69): a *partial* profile merged field by field
/// over the policy's class profile from the global
/// table. Each ceiling field is tri-state:
///
/// - `None` — inherit the class profile's ceiling;
/// - `Some(Some(v))` — replace it with ceiling `v`;
/// - `Some(None)` — replace it with *non-binding*
///   (the metric no longer gates eligibility for this
///   policy, whatever the class profile says).
///
/// `metric: None` inherits the class profile's
/// best-effort ranking metric; `Some(m)` replaces it.
/// An override with every field `None` is empty and
/// equivalent to no override (the setters normalise it
/// away). Clearing an override returns the policy to
/// its class profile exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RequirementOverride {
    /// RTT ceiling override, milliseconds.
    pub max_delay_ms: Option<Option<f64>>,
    /// Loss ceiling override, percent.
    pub max_loss_pct: Option<Option<f64>>,
    /// Jitter ceiling override, milliseconds.
    pub max_jitter_ms: Option<Option<f64>>,
    /// Best-effort ranking metric override.
    pub metric: Option<Metric>,
}

impl RequirementOverride {
    /// True when no field is overridden (equivalent to
    /// no override at all).
    pub fn is_empty(&self) -> bool {
        self.max_delay_ms.is_none()
            && self.max_loss_pct.is_none()
            && self.max_jitter_ms.is_none()
            && self.metric.is_none()
    }

    /// Validates the ceilings: each stated ceiling must
    /// be finite and non-negative, and a loss ceiling
    /// must not exceed 100 percent (a larger value is
    /// the non-binding form's job — `Some(None)`).
    pub fn validate(&self) -> Result<(), String> {
        fn ceiling(name: &str, value: Option<Option<f64>>, max: f64) -> Result<(), String> {
            match value {
                Some(Some(v)) if !v.is_finite() || v < 0.0 || v > max => Err(format!(
                    "quality requirement override: {name} ceiling {v} is outside 0..={max}"
                )),
                _ => Ok(()),
            }
        }
        ceiling("rtt", self.max_delay_ms, f64::MAX)?;
        ceiling("loss", self.max_loss_pct, 100.0)?;
        ceiling("jitter", self.max_jitter_ms, f64::MAX)
    }

    /// The effective profile: this override merged over
    /// `base` (the policy's class profile).
    pub fn merge(&self, base: Requirement) -> Requirement {
        Requirement {
            max_delay_ms: self.max_delay_ms.unwrap_or(base.max_delay_ms),
            max_loss_pct: self.max_loss_pct.unwrap_or(base.max_loss_pct),
            max_jitter_ms: self.max_jitter_ms.unwrap_or(base.max_jitter_ms),
            metric: self.metric.unwrap_or(base.metric),
        }
    }
}

/// The requirement table: service-class name -> profile.
/// Unknown classes resolve to the `default` profile, as in
/// the original's traffic identification.
#[derive(Clone, Debug, PartialEq)]
pub struct Requirements {
    table: HashMap<String, Requirement>,
}

impl Requirements {
    /// The ITU-T G.1010-derived defaults of design
    /// section 9.3.
    pub fn g1010_defaults() -> Self {
        fn req(
            max_delay_ms: Option<f64>,
            max_loss_pct: Option<f64>,
            max_jitter_ms: Option<f64>,
            metric: Metric,
        ) -> Requirement {
            Requirement {
                max_delay_ms,
                max_loss_pct,
                max_jitter_ms,
                metric,
            }
        }
        let mut table = HashMap::new();
        // Conversational voice: 150 ms one-way preferred ->
        // 300 ms RTT; loss < 3%; jitter 10 ms operational.
        table.insert(
            "telephony".into(),
            req(Some(300.0), Some(3.0), Some(10.0), Metric::Loss),
        );
        // Videophone: same delay, loss < 1%.
        table.insert(
            "multimedia-conferencing".into(),
            req(Some(300.0), Some(1.0), Some(10.0), Metric::Loss),
        );
        // Interactive games / conversational video: 200 ms
        // one-way -> 400 ms RTT; loss zero -> 1% operational.
        table.insert(
            "real-time".into(),
            req(Some(400.0), Some(1.0), Some(20.0), Metric::Loss),
        );
        // Command/control: 250 ms one-way -> 500 ms RTT.
        for class in ["signaling", "network-control", "oam"] {
            table.insert(
                class.into(),
                req(Some(500.0), Some(1.0), None, Metric::Loss),
            );
        }
        // Telnet / interactive games, delay-ranked.
        table.insert(
            "low-latency".into(),
            req(Some(400.0), Some(1.0), None, Metric::Delay),
        );
        // One-way video and bulk data: delay is a response
        // time in seconds, hence non-binding; loss decides.
        for class in [
            "multimedia-streaming",
            "broadcast-video",
            "high-throughput",
            "default",
        ] {
            table.insert(class.into(), req(None, Some(1.0), None, Metric::Loss));
        }
        Requirements { table }
    }

    /// The profile for `class`, falling back to `default`.
    pub fn get(&self, class: &str) -> Requirement {
        self.table
            .get(class)
            .or_else(|| self.table.get("default"))
            .copied()
            .unwrap_or(Requirement {
                max_delay_ms: None,
                max_loss_pct: None,
                max_jitter_ms: None,
                metric: Metric::Loss,
            })
    }

    /// Sets (or replaces) one class profile at runtime.
    pub fn set(&mut self, class: &str, requirement: Requirement) {
        self.table.insert(class.to_string(), requirement);
    }

    /// The class names present in the table.
    pub fn classes(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.table.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
}

impl Default for Requirements {
    fn default() -> Self {
        Self::g1010_defaults()
    }
}

/// Per-policy counters, the `fwabf_policy_dump` shape of
/// design section 2.5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolicyStats {
    pub matched: u64,
    pub applied: u64,
    pub dropped: u64,
    pub fallback: u64,
}

/// Per-label counters, the `fwabf_label_dump` shape of
/// design section 2.5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LabelStats {
    pub hits: u64,
    pub misses: u64,
    pub enforced_hits: u64,
    pub enforced_misses: u64,
}

/// The FIB disposition of a packet's destination, as
/// computed by the plugin's own FIB lookup in the
/// packet's family (design section 3 step 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FibInfo {
    /// The packet's address family. Only links whose
    /// next hop is of this family are steering
    /// candidates, and the decision's counters are
    /// recorded in this family's buckets.
    pub family: Family,
    /// The FIB result is a default route.
    pub is_default_route: bool,
    /// The label whose link the default route egresses
    /// through, when it uses one of the policy's links.
    pub via_label: Option<LabelId>,
}

/// The outcome of [`Engine::decide`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Enforce the label: forward via the link at this
    /// index in [`Engine::links`] (programming order).
    Forward { label: LabelId, link: usize },
    /// Let the packet continue to the normal destination
    /// lookup (fallback by-destination, or the
    /// override-default-route gate).
    ByDestination,
    /// Drop the packet (fallback drop).
    Drop,
}

/// A small internal PRNG (xorshift64*) for the random
/// selections, so the crate needs no external dependency.
/// The caller provides the seed (the plugin seeds it from
/// its worker state; tests seed it deterministically).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // Zero is a fixed point of xorshift; map it away.
        Rng(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value in `0..n` (`n` must be positive).
    pub fn below(&mut self, n: usize) -> usize {
        debug_assert!(n > 0);
        (self.next_u64() % n as u64) as usize
    }
}

/// Consecutive evaluations required before an eligibility
/// change takes effect (design sections 3 and 9.4).
pub const HYSTERESIS_EVALUATIONS: u32 = 3;

#[derive(Clone, Copy, Default)]
struct Eligibility {
    /// The effective (hysteresis-filtered) state; `None`
    /// until the first evaluation.
    effective: Option<bool>,
    /// Consecutive raw evaluations disagreeing with the
    /// effective state.
    streak: u32,
}

/// How long a fed host-carrier state stays authoritative
/// without a refresh, in milliseconds. The agent feeds
/// every second while multilink is applied on the AF-XDP
/// plane (patch 173), so five missed feeds mean the
/// feeder is gone (agent stopped, plane switched,
/// multilink removed without a clear) and the plugin
/// must fall back to the VPP hardware link flag alone
/// rather than pinning a stale down (or up) forever --
/// the fail-safe shape of the kernel form's quality
/// staleness. Five seconds bounds a feeder outage's
/// wrong-state window while tolerating scheduling
/// hiccups in the 1 s feed loop.
pub const CARRIER_FEED_STALE_MS: u64 = 5_000;

/// One interface's fed host-carrier state, as dumped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarrierFeedEntry {
    /// The VPP interface index the state was fed for.
    pub if_index: u32,
    /// The last fed host-carrier state.
    pub host_carrier_up: bool,
    /// Milliseconds since the last feed, at dump time.
    pub age_ms: u64,
    /// Whether the feed is still within
    /// [`CARRIER_FEED_STALE_MS`] (and therefore still
    /// ANDed into the effective link state).
    pub fresh: bool,
}

/// The host-carrier override feed (carrier-down failover,
/// maintainer decision 2026-12-23, option (a)).
///
/// On the AF-XDP plane the VPP hardware link flag does
/// not follow the host netdev's carrier (measured in
/// tranches 20/21: carrier down, label hits kept rising
/// on the down WAN, no failover), so the agent feeds the
/// host carrier per interface and the plugin supplies
/// the engine `hw_link_up && host_carrier_up`. On DPDK
/// the hardware flag already is the carrier and nothing
/// is fed; an unfed interface behaves exactly as before.
///
/// Time is a caller-supplied monotonic millisecond
/// clock, so the staleness rule is unit-testable without
/// sleeping. A feed older than [`CARRIER_FEED_STALE_MS`]
/// is ignored (hardware flag only) until refreshed or
/// cleared; clearing removes the entry outright.
#[derive(Default)]
pub struct CarrierFeed {
    /// if_index -> (host_carrier_up, fed_at_ms).
    entries: HashMap<u32, (bool, u64)>,
}

impl CarrierFeed {
    /// An empty feed: every interface is hardware-flag
    /// only.
    pub fn new() -> Self {
        CarrierFeed::default()
    }

    /// Records `host_carrier_up` for `if_index` at
    /// `now_ms`, replacing any previous feed and
    /// restarting its freshness window.
    pub fn set(&mut self, if_index: u32, host_carrier_up: bool, now_ms: u64) {
        self.entries.insert(if_index, (host_carrier_up, now_ms));
    }

    /// Removes any fed state for `if_index` (the feeder
    /// stopped deliberately: multilink removed or plane
    /// changed). Clearing an unfed interface is a no-op.
    pub fn clear(&mut self, if_index: u32) {
        self.entries.remove(&if_index);
    }

    /// The effective link state for `if_index`:
    /// `hw_link_up` ANDed with the fed host carrier
    /// while the feed is fresh, `hw_link_up` alone when
    /// nothing was fed or the feed went stale. The AND
    /// is one-directional: a fed up can never resurrect
    /// an interface VPP itself reports link-down.
    pub fn effective_link_up(&self, if_index: u32, hw_link_up: bool, now_ms: u64) -> bool {
        match self.entries.get(&if_index) {
            Some(&(host_carrier_up, fed_at_ms))
                if now_ms.saturating_sub(fed_at_ms) <= CARRIER_FEED_STALE_MS =>
            {
                hw_link_up && host_carrier_up
            }
            _ => hw_link_up,
        }
    }

    /// Every fed entry, sorted by interface index, with
    /// its age and freshness at `now_ms` (the dump /
    /// readback surface).
    pub fn dump(&self, now_ms: u64) -> Vec<CarrierFeedEntry> {
        let mut entries: Vec<CarrierFeedEntry> = self
            .entries
            .iter()
            .map(|(&if_index, &(host_carrier_up, fed_at_ms))| {
                let age_ms = now_ms.saturating_sub(fed_at_ms);
                CarrierFeedEntry {
                    if_index,
                    host_carrier_up,
                    age_ms,
                    fresh: age_ms <= CARRIER_FEED_STALE_MS,
                }
            })
            .collect();
        entries.sort_by_key(|entry| entry.if_index);
        entries
    }
}

#[derive(Default)]
struct IfState {
    admin_up: bool,
    link_up: bool,
    /// Measured quality per family: the two families'
    /// gateways on one interface are distinct probe
    /// targets (F57), so their samples never merge.
    quality: [Quality; 2],
}

impl IfState {
    fn quality_mut(&mut self, family: Family) -> &mut Quality {
        match family {
            Family::V4 => &mut self.quality[0],
            Family::V6 => &mut self.quality[1],
        }
    }

    fn quality(&self, family: Family) -> Quality {
        match family {
            Family::V4 => self.quality[0],
            Family::V6 => self.quality[1],
        }
    }
}

/// The multilink engine: all tables plus the decision
/// algorithm. One instance per plugin (per worker shard in
/// the plugin; the core itself is single-threaded state).
#[derive(Default)]
pub struct Engine {
    ifs: HashMap<u32, IfState>,
    links: Vec<Link>,
    policies: HashMap<u32, Policy>,
    policy_stats: HashMap<(u32, Family), PolicyStats>,
    label_stats: HashMap<(LabelId, Family), LabelStats>,
    /// (interface, policy, priority, family) attachments.
    attach: Vec<(u32, u32, u32, Family)>,
    requirements: Requirements,
    /// Eligibility hysteresis, keyed by (policy, link).
    eligibility: HashMap<(u32, usize), Eligibility>,
}

impl Engine {
    pub fn new() -> Self {
        Engine {
            requirements: Requirements::g1010_defaults(),
            ..Default::default()
        }
    }

    // ---- interface state -----------------------------------

    /// Sets an interface's admin/link state. Interfaces are
    /// down until first set.
    pub fn set_interface_state(&mut self, if_index: u32, admin_up: bool, link_up: bool) {
        let state = self.ifs.entry(if_index).or_default();
        state.admin_up = admin_up;
        state.link_up = link_up;
    }

    /// Feeds one interface's quality values for one
    /// family (the monitors' smoothed values; design
    /// section 2.4). Per family since F57: a dual-stack
    /// WAN's IPv4 and IPv6 links share the interface but
    /// probe different gateways, and eligibility reads
    /// the link's own family's sample.
    pub fn set_quality(&mut self, if_index: u32, family: Family, quality: Quality) {
        *self.ifs.entry(if_index).or_default().quality_mut(family) = quality;
    }

    fn if_usable(&self, if_index: u32) -> bool {
        self.ifs
            .get(&if_index)
            .is_some_and(|state| state.admin_up && state.link_up)
    }

    fn quality_of(&self, if_index: u32, family: Family) -> Quality {
        self.ifs
            .get(&if_index)
            .map_or(Quality::default(), |s| s.quality(family))
    }

    /// The quality sample a link is judged by: its own
    /// family's sample on its interface.
    fn link_quality(&self, link_idx: usize) -> Quality {
        let link = &self.links[link_idx];
        self.quality_of(link.if_index, Family::of(link.next_hop))
    }

    // ---- links ---------------------------------------------

    /// Programs a link (`fwabf link add`). Re-adding the
    /// same (labels, next hop, interface) triple replaces
    /// it in place, keeping its programming position.
    pub fn add_link(&mut self, link: Link) {
        if let Some(existing) = self.links.iter_mut().find(|l| **l == link) {
            *existing = link;
        } else {
            self.links.push(link);
        }
    }

    /// Removes a link (`fwabf link del`); false when no such
    /// link was programmed.
    pub fn del_link(&mut self, link: &Link) -> bool {
        match self.links.iter().position(|l| l == link) {
            Some(pos) => {
                self.links.remove(pos);
                // Link indexes shift; hysteresis state is
                // keyed by index, so drop it rather than let
                // it attach to a different link.
                self.eligibility.clear();
                true
            }
            None => false,
        }
    }

    /// The link table, in programming order.
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// The indexes of the links carrying `label`, in
    /// programming order.
    fn links_of(&self, label: LabelId) -> Vec<usize> {
        self.links
            .iter()
            .enumerate()
            .filter(|(_, link)| link.labels.contains(&label))
            .map(|(idx, _)| idx)
            .collect()
    }

    /// The first usable link carrying `label` whose next
    /// hop is of `family`, if any. A link only ever
    /// carries traffic of its own family.
    fn first_usable_link(&self, label: LabelId, family: Family) -> Option<usize> {
        self.links_of(label).into_iter().find(|&idx| {
            Family::of(self.links[idx].next_hop) == family
                && self.if_usable(self.links[idx].if_index)
        })
    }

    // ---- policies and attach --------------------------------

    /// Creates or replaces a policy (`fwabf policy add`).
    /// Counters survive a re-add, as the original's do
    /// (they are reset only by the reset-stats call).
    pub fn add_policy(&mut self, policy: Policy) {
        for family in [Family::V4, Family::V6] {
            self.policy_stats.entry((policy.id, family)).or_default();
            for group in &policy.groups {
                for label in &group.labels {
                    self.label_stats.entry((*label, family)).or_default();
                }
            }
        }
        self.policies.insert(policy.id, policy);
    }

    /// Removes a policy (`fwabf policy del`) and its
    /// attachments. Counters are kept for a final dump.
    pub fn del_policy(&mut self, id: u32) -> bool {
        self.attach.retain(|&(_, pid, _, _)| pid != id);
        self.eligibility.retain(|&(pid, _), _| pid != id);
        self.policies.remove(&id).is_some()
    }

    pub fn policy(&self, id: u32) -> Option<&Policy> {
        self.policies.get(&id)
    }

    /// Attaches a policy to an interface with a priority
    /// in one address family (`fwabf attach ip4 add` /
    /// `fwabf attach ip6 add`); re-attaching the same
    /// (interface, policy, family) triple replaces its
    /// priority. The two families attach independently:
    /// a policy may sit on the ip4 arc, the ip6 arc, or
    /// both.
    pub fn attach(&mut self, if_index: u32, policy_id: u32, priority: u32, family: Family) {
        self.detach(if_index, policy_id, family);
        self.attach.push((if_index, policy_id, priority, family));
    }

    /// Detaches a policy from an interface in one family
    /// (`fwabf attach ip4 del` / `fwabf attach ip6 del`);
    /// false when it was not attached in that family.
    pub fn detach(&mut self, if_index: u32, policy_id: u32, family: Family) -> bool {
        let before = self.attach.len();
        self.attach
            .retain(|&(i, pid, _, f)| !(i == if_index && pid == policy_id && f == family));
        self.attach.len() != before
    }

    /// The policies attached to an interface in one
    /// family, in evaluation order (ascending priority;
    /// ties keep attach order). The plugin tries each
    /// policy's ACL in this order; the first match is
    /// decided by [`Engine::decide`].
    pub fn attached_policies(&self, if_index: u32, family: Family) -> Vec<u32> {
        let mut attached: Vec<(u32, u32)> = self
            .attach
            .iter()
            .filter(|&&(i, _, _, f)| i == if_index && f == family)
            .map(|&(_, pid, prio, _)| (prio, pid))
            .collect();
        attached.sort_by_key(|&(prio, _)| prio);
        attached.into_iter().map(|(_, pid)| pid).collect()
    }

    // ---- requirements ---------------------------------------

    /// The active requirement table.
    pub fn requirements(&self) -> &Requirements {
        &self.requirements
    }

    /// Replaces one class profile at runtime (the
    /// `fwabf quality-requirements` surface of design 9.4).
    /// Hysteresis state is kept: the next evaluations
    /// re-derive eligibility under the new ceilings.
    pub fn set_requirement(&mut self, class: &str, requirement: Requirement) {
        self.requirements.set(class, requirement);
    }

    /// Replaces the whole requirement table at runtime.
    pub fn replace_requirements(&mut self, requirements: Requirements) {
        self.requirements = requirements;
        self.eligibility.clear();
    }

    /// The effective requirement profile of a policy:
    /// its per-policy override (ML-03) merged over its
    /// class profile, or the class profile alone when
    /// the policy carries no override.
    pub fn effective_requirement(&self, policy: &Policy) -> Requirement {
        let base = self.requirements.get(&policy.class);
        match &policy.requirement_override {
            Some(over) => over.merge(base),
            None => base,
        }
    }

    /// Sets or clears (`None`, or an empty override) one
    /// policy's quality-requirement override (ML-03).
    /// Returns false when no such policy exists; an
    /// invalid override is rejected with the reason and
    /// changes nothing. The policy's eligibility
    /// hysteresis is cleared, so the new ceilings take
    /// effect from the next evaluation rather than
    /// after a hysteresis streak under the old ones.
    /// The override applies to the policy in both
    /// address families (the policy definition is
    /// shared; only attachment and counters are
    /// per-family).
    pub fn set_policy_requirement_override(
        &mut self,
        policy_id: u32,
        over: Option<RequirementOverride>,
    ) -> Result<bool, String> {
        let over = match over {
            Some(over) if !over.is_empty() => {
                over.validate()?;
                Some(over)
            }
            _ => None,
        };
        let Some(policy) = self.policies.get_mut(&policy_id) else {
            return Ok(false);
        };
        policy.requirement_override = over;
        self.eligibility.retain(|&(pid, _), _| pid != policy_id);
        Ok(true)
    }

    // ---- statistics ------------------------------------------

    /// A policy's IPv4 counters (the `fwabf_policy_dump`
    /// shape of design 2.5).
    pub fn policy_stats(&self, id: u32) -> PolicyStats {
        self.policy_stats_in(id, Family::V4)
    }

    /// A policy's IPv6 counters (the `fwabf_policy6_dump`
    /// shape; the IPv6 extension of design 2.5).
    pub fn policy_stats6(&self, id: u32) -> PolicyStats {
        self.policy_stats_in(id, Family::V6)
    }

    /// A policy's counters in one family.
    pub fn policy_stats_in(&self, id: u32, family: Family) -> PolicyStats {
        self.policy_stats
            .get(&(id, family))
            .copied()
            .unwrap_or_default()
    }

    /// A label's IPv4 counters (the `fwabf_label_dump`
    /// shape of design 2.5).
    pub fn label_stats(&self, label: LabelId) -> LabelStats {
        self.label_stats_in(label, Family::V4)
    }

    /// A label's IPv6 counters (the `fwabf_label6_dump`
    /// shape; the IPv6 extension of design 2.5).
    pub fn label_stats6(&self, label: LabelId) -> LabelStats {
        self.label_stats_in(label, Family::V6)
    }

    /// A label's counters in one family.
    pub fn label_stats_in(&self, label: LabelId, family: Family) -> LabelStats {
        self.label_stats
            .get(&(label, family))
            .copied()
            .unwrap_or_default()
    }

    /// The IPv4 label dump of design 2.5: for every label
    /// with IPv4 counters or IPv4 links, its `sw_if_index`
    /// list (from the IPv4 links carrying it) and its
    /// IPv4 counters.
    pub fn label_dump(&self) -> Vec<(LabelId, Vec<u32>, LabelStats)> {
        self.label_dump_in(Family::V4)
    }

    /// The IPv6 label dump: the same shape as
    /// [`Engine::label_dump`], over the IPv6 counters and
    /// links.
    pub fn label_dump6(&self) -> Vec<(LabelId, Vec<u32>, LabelStats)> {
        self.label_dump_in(Family::V6)
    }

    /// The label dump of one family.
    pub fn label_dump_in(&self, family: Family) -> Vec<(LabelId, Vec<u32>, LabelStats)> {
        let mut labels: Vec<LabelId> = self
            .label_stats
            .keys()
            .filter(|&&(_, f)| f == family)
            .map(|&(label, _)| label)
            .collect();
        for link in &self.links {
            if Family::of(link.next_hop) != family {
                continue;
            }
            for label in &link.labels {
                if !labels.contains(label) {
                    labels.push(*label);
                }
            }
        }
        labels.sort_unstable();
        labels
            .into_iter()
            .map(|label| {
                let ifs = self
                    .links_of(label)
                    .into_iter()
                    .filter(|&idx| Family::of(self.links[idx].next_hop) == family)
                    .map(|idx| self.links[idx].if_index)
                    .collect();
                (label, ifs, self.label_stats_in(label, family))
            })
            .collect()
    }

    /// Resets a policy's IPv4 counters.
    pub fn reset_policy_stats(&mut self, id: u32) {
        self.reset_policy_stats_in(id, Family::V4);
    }

    /// Resets a policy's IPv6 counters.
    pub fn reset_policy_stats6(&mut self, id: u32) {
        self.reset_policy_stats_in(id, Family::V6);
    }

    /// Resets a policy's counters in one family.
    pub fn reset_policy_stats_in(&mut self, id: u32, family: Family) {
        if let Some(stats) = self.policy_stats.get_mut(&(id, family)) {
            *stats = PolicyStats::default();
        }
    }

    /// Resets a label's IPv4 counters.
    pub fn reset_label_stats(&mut self, label: LabelId) {
        self.reset_label_stats_in(label, Family::V4);
    }

    /// Resets a label's IPv6 counters.
    pub fn reset_label_stats6(&mut self, label: LabelId) {
        self.reset_label_stats_in(label, Family::V6);
    }

    /// Resets a label's counters in one family.
    pub fn reset_label_stats_in(&mut self, label: LabelId, family: Family) {
        if let Some(stats) = self.label_stats.get_mut(&(label, family)) {
            *stats = LabelStats::default();
        }
    }

    // ---- the decision (design section 3) ---------------------

    /// Evaluates one raw eligibility sample for a link under
    /// a policy's profile and returns the effective
    /// (hysteresis-filtered) state. The first evaluation
    /// takes effect immediately; later changes need
    /// [`HYSTERESIS_EVALUATIONS`] consecutive samples.
    fn eligible(&mut self, policy_id: u32, profile: &Requirement, link_idx: usize) -> bool {
        let raw = profile.is_eligible(&self.link_quality(link_idx));
        let state = self.eligibility.entry((policy_id, link_idx)).or_default();
        match state.effective {
            None => state.effective = Some(raw),
            Some(effective) if effective == raw => state.streak = 0,
            Some(_) => {
                state.streak += 1;
                if state.streak >= HYSTERESIS_EVALUATIONS {
                    state.effective = Some(raw);
                    state.streak = 0;
                }
            }
        }
        state.effective.unwrap()
    }

    /// Decides one packet that matched `policy_id`'s ACL
    /// (design section 3 steps 2-5), updating the policy and
    /// label counters. `rng` drives the random selections.
    pub fn decide(&mut self, policy_id: u32, fib: FibInfo, rng: &mut Rng) -> Decision {
        let policy = match self.policies.get(&policy_id) {
            Some(policy) => policy.clone(),
            None => return Decision::ByDestination,
        };
        let family = fib.family;
        self.policy_stats
            .entry((policy_id, family))
            .or_default()
            .matched += 1;

        // Step 2: the override-default-route gate.
        let mut enforced = false;
        if fib.is_default_route {
            let via_policy = fib
                .via_label
                .is_some_and(|label| policy.groups.iter().any(|g| g.labels.contains(&label)));
            if !via_policy {
                if policy.override_default_route {
                    enforced = true;
                } else {
                    self.policy_stats
                        .entry((policy_id, family))
                        .or_default()
                        .fallback += 1;
                    return Decision::ByDestination;
                }
            }
        }

        // Step 3: group iteration order.
        let n_groups = policy.groups.len();
        let mut group_order: Vec<usize> = (0..n_groups).collect();
        if policy.select_group_random && n_groups > 1 {
            let start = rng.below(n_groups);
            group_order.rotate_left(start);
        }

        for &gi in &group_order {
            let group = &policy.groups[gi];
            if let Some((label, link)) = self.select_in_group(&policy, group, rng, enforced, family)
            {
                let stats = self.policy_stats.entry((policy_id, family)).or_default();
                stats.applied += 1;
                let lstats = self.label_stats.entry((label, family)).or_default();
                lstats.hits += 1;
                if enforced {
                    lstats.enforced_hits += 1;
                }
                return Decision::Forward { label, link };
            }
        }

        // Step 5: the policy fallback.
        match policy.fallback {
            Fallback::ByDestination => {
                self.policy_stats
                    .entry((policy_id, family))
                    .or_default()
                    .fallback += 1;
                Decision::ByDestination
            }
            Fallback::Drop => {
                self.policy_stats
                    .entry((policy_id, family))
                    .or_default()
                    .dropped += 1;
                Decision::Drop
            }
        }
    }

    /// Step 3 within one group: returns the chosen
    /// (label, link), counting misses for labels that were
    /// tried and found unusable.
    fn select_in_group(
        &mut self,
        policy: &Policy,
        group: &Group,
        rng: &mut Rng,
        enforced: bool,
        family: Family,
    ) -> Option<(LabelId, usize)> {
        match group.order {
            GroupOrder::Priority => {
                for &label in &group.labels {
                    match self.first_usable_link(label, family) {
                        Some(link) => return Some((label, link)),
                        None => self.count_miss(label, enforced, family),
                    }
                }
                None
            }
            GroupOrder::LoadBalancing => {
                let usable: Vec<LabelId> = group
                    .labels
                    .iter()
                    .copied()
                    .filter(|&label| self.first_usable_link(label, family).is_some())
                    .collect();
                if usable.is_empty() {
                    // The group was tried and yielded
                    // nothing: every label missed.
                    for &label in &group.labels {
                        self.count_miss(label, enforced, family);
                    }
                    return None;
                }
                let label = usable[rng.below(usable.len())];
                let link = self.first_usable_link(label, family).unwrap();
                Some((label, link))
            }
            GroupOrder::LinkQuality => self.select_by_quality(policy, group, enforced, family),
        }
    }

    /// Link-quality selection: among the usable links
    /// behind the group's labels, prefer the eligible ones
    /// and rank by the profile's best-effort metric; when
    /// none is eligible, the best link by that metric is
    /// used anyway (best-effort fallback — quality
    /// selection never makes a group unusable by itself).
    fn select_by_quality(
        &mut self,
        policy: &Policy,
        group: &Group,
        enforced: bool,
        family: Family,
    ) -> Option<(LabelId, usize)> {
        let profile = self.effective_requirement(policy);
        // Candidate link per label: its best usable link
        // (eligible first, then by metric, then by
        // programming order).
        let mut candidates: Vec<(LabelId, usize, bool)> = Vec::new();
        for &label in &group.labels {
            let usable: Vec<usize> = self
                .links_of(label)
                .into_iter()
                .filter(|&idx| {
                    Family::of(self.links[idx].next_hop) == family
                        && self.if_usable(self.links[idx].if_index)
                })
                .collect();
            if usable.is_empty() {
                self.count_miss(label, enforced, family);
                continue;
            }
            let mut best: Option<(usize, bool)> = None;
            for idx in usable {
                let eligible = self.eligible(policy.id, &profile, idx);
                let better = match best {
                    None => true,
                    Some((bidx, beligible)) => {
                        if eligible != beligible {
                            eligible
                        } else {
                            profile.metric.value(self.link_quality(idx))
                                < profile.metric.value(self.link_quality(bidx))
                        }
                    }
                };
                if better {
                    best = Some((idx, eligible));
                }
            }
            let (idx, eligible) = best.unwrap();
            candidates.push((label, idx, eligible));
        }
        if candidates.is_empty() {
            return None;
        }
        // Across labels: an eligible candidate beats an
        // ineligible one; within the same eligibility, the
        // best metric wins; ties keep programming order.
        let mut best: Option<(LabelId, usize, bool)> = None;
        for cand in candidates {
            let better = match best {
                None => true,
                Some((_, bidx, beligible)) => {
                    if cand.2 != beligible {
                        cand.2
                    } else {
                        profile.metric.value(self.link_quality(cand.1))
                            < profile.metric.value(self.link_quality(bidx))
                    }
                }
            };
            if better {
                best = Some(cand);
            }
        }
        let (label, idx, _) = best.unwrap();
        Some((label, idx))
    }

    fn count_miss(&mut self, label: LabelId, enforced: bool, family: Family) {
        let stats = self.label_stats.entry((label, family)).or_default();
        stats.misses += 1;
        if enforced {
            stats.enforced_misses += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn link(labels: &[u8], if_index: u32) -> Link {
        Link {
            labels: labels.to_vec(),
            next_hop: ip("0.0.0.0"),
            if_index,
        }
    }

    fn group(order: GroupOrder, labels: &[u8]) -> Group {
        Group {
            order,
            labels: labels.to_vec(),
        }
    }

    fn fib() -> FibInfo {
        FibInfo {
            family: Family::V4,
            is_default_route: false,
            via_label: None,
        }
    }

    fn fib6() -> FibInfo {
        FibInfo {
            family: Family::V6,
            ..fib()
        }
    }

    /// An engine with interfaces 10/11/12 up and links
    /// label 1 -> if 10, label 2 -> if 11, label 3 -> if 12.
    fn three_links() -> Engine {
        let mut e = Engine::new();
        for if_index in [10, 11, 12] {
            e.set_interface_state(if_index, true, true);
        }
        e.add_link(link(&[1], 10));
        e.add_link(link(&[2], 11));
        e.add_link(link(&[3], 12));
        e
    }

    #[test]
    fn priority_takes_the_first_usable_label() {
        let mut e = three_links();
        e.add_policy(Policy::new(
            1,
            vec![group(GroupOrder::Priority, &[1, 2, 3])],
        ));
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
        // Link 10 down: the next label wins, and label 1
        // counted a miss.
        e.set_interface_state(10, true, false);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        assert_eq!(e.label_stats(1).misses, 1);
        assert_eq!(e.label_stats(2).hits, 1);
    }

    #[test]
    fn groups_are_tried_in_order() {
        let mut e = three_links();
        e.set_interface_state(10, true, false);
        e.add_policy(Policy::new(
            1,
            vec![
                group(GroupOrder::Priority, &[1]),
                group(GroupOrder::Priority, &[2]),
            ],
        ));
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
    }

    #[test]
    fn fallback_by_destination_and_drop() {
        let mut e = three_links();
        e.set_interface_state(10, true, false);
        e.set_interface_state(11, true, false);
        e.set_interface_state(12, false, false);
        e.add_policy(Policy::new(1, vec![group(GroupOrder::Priority, &[1, 2])]));
        let mut drop_policy = Policy::new(2, vec![group(GroupOrder::Priority, &[3])]);
        drop_policy.fallback = Fallback::Drop;
        e.add_policy(drop_policy);
        let mut rng = Rng::new(1);
        assert_eq!(e.decide(1, fib(), &mut rng), Decision::ByDestination);
        assert_eq!(e.decide(2, fib(), &mut rng), Decision::Drop);
        assert_eq!(e.policy_stats(1).fallback, 1);
        assert_eq!(e.policy_stats(2).dropped, 1);
        assert_eq!(e.policy_stats(1).matched, 1);
        assert_eq!(e.policy_stats(1).applied, 0);
    }

    #[test]
    fn override_gate_bypasses_without_override() {
        let mut e = three_links();
        e.add_policy(Policy::new(1, vec![group(GroupOrder::Priority, &[1])]));
        let default_via_other = FibInfo {
            family: Family::V4,
            is_default_route: true,
            via_label: Some(9),
        };
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, default_via_other, &mut rng),
            Decision::ByDestination
        );
        assert_eq!(e.policy_stats(1).fallback, 1);
        assert_eq!(e.policy_stats(1).applied, 0);
        // A default route via one of the policy's own
        // labels is not gated.
        let default_via_own = FibInfo {
            family: Family::V4,
            is_default_route: true,
            via_label: Some(1),
        };
        assert_eq!(
            e.decide(1, default_via_own, &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
        assert_eq!(e.label_stats(1).enforced_hits, 0);
    }

    #[test]
    fn override_gate_enforces_with_override() {
        let mut e = three_links();
        let mut policy = Policy::new(1, vec![group(GroupOrder::Priority, &[1, 2])]);
        policy.override_default_route = true;
        e.add_policy(policy);
        let default_via_other = FibInfo {
            family: Family::V4,
            is_default_route: true,
            via_label: None,
        };
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, default_via_other, &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
        assert_eq!(e.label_stats(1).enforced_hits, 1);
        // With the first label's link down, the enforced
        // miss is counted too.
        e.set_interface_state(10, true, false);
        assert_eq!(
            e.decide(1, default_via_other, &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        assert_eq!(e.label_stats(1).enforced_misses, 1);
        assert_eq!(e.label_stats(1).misses, 1);
    }

    #[test]
    fn load_balancing_stays_within_the_usable_set() {
        let mut e = three_links();
        e.set_interface_state(11, true, false); // label 2 unusable
        e.add_policy(Policy::new(
            1,
            vec![group(GroupOrder::LoadBalancing, &[1, 2, 3])],
        ));
        let mut rng = Rng::new(42);
        let mut counts = [0usize; 4];
        for _ in 0..600 {
            match e.decide(1, fib(), &mut rng) {
                Decision::Forward { label, .. } => counts[label as usize] += 1,
                other => panic!("expected Forward, got {other:?}"),
            }
        }
        assert_eq!(counts[2], 0, "an unusable label was chosen");
        // Distribution sanity: both usable labels get a
        // substantial share.
        assert!(counts[1] > 200 && counts[3] > 200, "counts: {counts:?}");
        assert_eq!(e.policy_stats(1).applied, 600);
    }

    #[test]
    fn random_group_selection_covers_all_groups() {
        let mut e = three_links();
        let mut policy = Policy::new(
            1,
            vec![
                group(GroupOrder::Priority, &[1]),
                group(GroupOrder::Priority, &[2]),
                group(GroupOrder::Priority, &[3]),
            ],
        );
        policy.select_group_random = true;
        e.add_policy(policy);
        let mut rng = Rng::new(7);
        let mut seen = [false; 4];
        for _ in 0..300 {
            match e.decide(1, fib(), &mut rng) {
                Decision::Forward { label, .. } => seen[label as usize] = true,
                other => panic!("expected Forward, got {other:?}"),
            }
        }
        assert!(seen[1] && seen[2] && seen[3], "seen: {seen:?}");
    }

    #[test]
    fn quality_prefers_the_eligible_link() {
        let mut e = three_links();
        // telephony: loss ceiling 3%. Link on if 10 loses
        // 10%, if 11 loses 0%.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 10.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 80.0,
                jitter_ms: 1.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "telephony".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
    }

    #[test]
    fn quality_best_effort_when_nothing_is_eligible() {
        let mut e = three_links();
        // Both links break the telephony loss ceiling; the
        // lower-loss one is used anyway (best-effort metric
        // for telephony is loss).
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 20.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 8.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "telephony".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
    }

    #[test]
    fn quality_delay_metric_for_low_latency_class() {
        let mut e = three_links();
        // low-latency ranks by delay; both eligible, the
        // lower-delay link wins even with higher loss.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 300.0,
                jitter_ms: 0.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.5,
                delay_ms: 100.0,
                jitter_ms: 0.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "low-latency".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
    }

    #[test]
    fn hysteresis_delays_degradation() {
        let mut e = three_links();
        // low-latency: loss ceiling 1%, ranking metric is
        // delay. if 10 is eligible and faster; if 11 is
        // eligible and slower.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 100.0,
                jitter_ms: 0.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 300.0,
                jitter_ms: 0.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "low-latency".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
        // if 10's loss jumps over the ceiling (its delay
        // stays best). The first two evaluations still
        // treat it as eligible, so it keeps winning on
        // delay; the 3rd consecutive evaluation flips it
        // to ineligible and the eligible if 11 wins.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 5.0,
                delay_ms: 100.0,
                jitter_ms: 0.0,
            },
        );
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 },
            "1st evaluation after degradation must not flip"
        );
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 },
            "2nd evaluation after degradation must not flip"
        );
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 },
            "3rd consecutive evaluation flips eligibility"
        );
    }

    #[test]
    fn hysteresis_with_delay_metric() {
        let mut e = three_links();
        // low-latency: delay ceiling 400, metric delay.
        // if 10: delay 500 (ineligible), if 11: delay 300
        // (eligible). Eligible wins -> label 2.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 500.0,
                jitter_ms: 0.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 300.0,
                jitter_ms: 0.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "low-latency".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        // if 10 improves to delay 100 (eligible, and better
        // on the metric). Hysteresis: evaluations 1 and 2
        // still treat if 10 as ineligible, so the eligible
        // if 11 keeps winning; the 3rd evaluation flips
        // if 10 to eligible and it wins on delay.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 100.0,
                jitter_ms: 0.0,
            },
        );
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 },
            "1st evaluation after recovery must not flip"
        );
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 },
            "2nd evaluation after recovery must not flip"
        );
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 },
            "3rd consecutive evaluation flips eligibility"
        );
    }

    #[test]
    fn requirement_table_is_replaceable_at_runtime() {
        let mut e = three_links();
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 10.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "telephony".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        // Loosening the telephony loss ceiling to 20%
        // makes the if-10 quality eligible under the new
        // profile.
        e.set_requirement(
            "telephony",
            Requirement {
                max_delay_ms: Some(300.0),
                max_loss_pct: Some(20.0),
                max_jitter_ms: Some(10.0),
                metric: Metric::Loss,
            },
        );
        assert_eq!(e.requirements().get("telephony").max_loss_pct, Some(20.0));
        assert!(e.requirements().get("telephony").is_eligible(&Quality {
            loss_pct: 10.0,
            delay_ms: 50.0,
            jitter_ms: 1.0,
        }));
    }

    #[test]
    fn g1010_defaults_match_design_section_9_3() {
        let r = Requirements::g1010_defaults();
        let telephony = r.get("telephony");
        assert_eq!(telephony.max_delay_ms, Some(300.0));
        assert_eq!(telephony.max_loss_pct, Some(3.0));
        assert_eq!(telephony.max_jitter_ms, Some(10.0));
        assert_eq!(telephony.metric, Metric::Loss);
        let low_latency = r.get("low-latency");
        assert_eq!(low_latency.max_delay_ms, Some(400.0));
        assert_eq!(low_latency.metric, Metric::Delay);
        let dflt = r.get("default");
        assert_eq!(dflt.max_delay_ms, None);
        assert_eq!(dflt.max_loss_pct, Some(1.0));
        // Unknown classes fall back to the default profile.
        assert_eq!(r.get("no-such-class"), dflt);
        assert_eq!(r.classes().len(), 11);
    }

    #[test]
    fn counters_and_dumps_follow_section_2_5() {
        let mut e = three_links();
        e.add_policy(Policy::new(
            7,
            vec![
                group(GroupOrder::Priority, &[1, 2]),
                group(GroupOrder::Priority, &[3]),
            ],
        ));
        e.attach(100, 7, 10, Family::V4);
        assert_eq!(e.attached_policies(100, Family::V4), vec![7]);
        let mut rng = Rng::new(1);
        e.decide(7, fib(), &mut rng);
        e.decide(7, fib(), &mut rng);
        let stats = e.policy_stats(7);
        assert_eq!(
            stats,
            PolicyStats {
                matched: 2,
                applied: 2,
                dropped: 0,
                fallback: 0
            }
        );
        let dump = e.label_dump();
        let label1 = dump.iter().find(|(l, _, _)| *l == 1).unwrap();
        assert_eq!(label1.1, vec![10]);
        assert_eq!(label1.2.hits, 2);
        e.reset_policy_stats(7);
        e.reset_label_stats(1);
        assert_eq!(e.policy_stats(7), PolicyStats::default());
        assert_eq!(e.label_stats(1), LabelStats::default());
    }

    #[test]
    fn attach_priority_orders_evaluation() {
        let mut e = three_links();
        e.add_policy(Policy::new(1, vec![group(GroupOrder::Priority, &[1])]));
        e.add_policy(Policy::new(2, vec![group(GroupOrder::Priority, &[2])]));
        e.attach(100, 1, 20, Family::V4);
        e.attach(100, 2, 5, Family::V4);
        assert_eq!(e.attached_policies(100, Family::V4), vec![2, 1]);
        assert!(e.detach(100, 2, Family::V4));
        assert_eq!(e.attached_policies(100, Family::V4), vec![1]);
        assert!(!e.detach(100, 2, Family::V4));
    }

    #[test]
    fn label_with_several_links_uses_the_first_usable() {
        let mut e = Engine::new();
        e.set_interface_state(10, true, false); // down
        e.set_interface_state(11, true, true);
        e.add_link(link(&[1], 10));
        e.add_link(link(&[1], 11));
        e.add_policy(Policy::new(1, vec![group(GroupOrder::Priority, &[1])]));
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 1 }
        );
        // The label dump lists both interfaces.
        let dump = e.label_dump();
        assert_eq!(dump[0].1, vec![10, 11]);
    }

    #[test]
    fn link_add_replaces_and_del_removes() {
        let mut e = Engine::new();
        e.add_link(link(&[1], 10));
        e.add_link(link(&[1], 10));
        assert_eq!(e.links().len(), 1);
        assert!(e.del_link(&link(&[1], 10)));
        assert!(!e.del_link(&link(&[1], 10)));
        assert!(e.links().is_empty());
    }

    fn link6(labels: &[u8], if_index: u32) -> Link {
        Link {
            labels: labels.to_vec(),
            next_hop: ip("::"),
            if_index,
        }
    }

    #[test]
    fn ipv6_packets_steer_only_over_ipv6_links() {
        let mut e = Engine::new();
        for if_index in [10, 11] {
            e.set_interface_state(if_index, true, true);
        }
        // Label 1 rides an IPv4 link, label 2 an IPv6 one;
        // the policy lists label 1 first.
        e.add_link(link(&[1], 10));
        e.add_link(link6(&[2], 11));
        e.add_policy(Policy::new(1, vec![group(GroupOrder::Priority, &[1, 2])]));
        let mut rng = Rng::new(1);
        // An IPv6 packet skips the IPv4 link (a v6-bucket
        // miss for label 1) and forwards over the v6 link.
        assert_eq!(
            e.decide(1, fib6(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        assert_eq!(e.label_stats6(1).misses, 1);
        assert_eq!(e.label_stats6(2).hits, 1);
        assert_eq!(e.policy_stats6(1).matched, 1);
        assert_eq!(e.policy_stats6(1).applied, 1);
        // The IPv4 counters are untouched by the v6 packet.
        assert_eq!(e.policy_stats(1).matched, 0);
        assert_eq!(e.label_stats(1).misses, 0);
        // An IPv4 packet takes label 1 as before.
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
        assert_eq!(e.label_stats(1).hits, 1);
        assert_eq!(e.policy_stats(1).matched, 1);
    }

    #[test]
    fn attach_is_per_family() {
        let mut e = Engine::new();
        e.attach(100, 7, 10, Family::V4);
        e.attach(100, 7, 20, Family::V6);
        assert_eq!(e.attached_policies(100, Family::V4), vec![7]);
        assert_eq!(e.attached_policies(100, Family::V6), vec![7]);
        // Re-attaching in one family replaces only that
        // family's priority.
        e.attach(100, 7, 5, Family::V6);
        assert_eq!(e.attached_policies(100, Family::V4), vec![7]);
        // Detaching in one family leaves the other alone.
        assert!(e.detach(100, 7, Family::V4));
        assert!(e.attached_policies(100, Family::V4).is_empty());
        assert_eq!(e.attached_policies(100, Family::V6), vec![7]);
        // Deleting the policy clears both families.
        e.add_policy(Policy::new(7, vec![]));
        e.attach(100, 7, 10, Family::V4);
        assert!(e.del_policy(7));
        assert!(e.attached_policies(100, Family::V4).is_empty());
        assert!(e.attached_policies(100, Family::V6).is_empty());
    }

    #[test]
    fn label_dumps_are_split_by_family() {
        let mut e = Engine::new();
        e.add_link(link(&[1], 10));
        e.add_link(link6(&[1], 11));
        let dump4 = e.label_dump();
        assert_eq!(dump4.len(), 1);
        assert_eq!(dump4[0].0, 1);
        assert_eq!(dump4[0].1, vec![10]);
        let dump6 = e.label_dump6();
        assert_eq!(dump6.len(), 1);
        assert_eq!(dump6[0].0, 1);
        assert_eq!(dump6[0].1, vec![11]);
    }

    #[test]
    fn override_merges_field_by_field_over_the_class_profile() {
        let base = Requirements::g1010_defaults().get("telephony");
        // Inherit everything: the empty override is the
        // identity, and is_empty.
        let empty = RequirementOverride::default();
        assert!(empty.is_empty());
        assert_eq!(empty.merge(base), base);
        // Replace one ceiling, make another non-binding,
        // inherit the third and the metric.
        let over = RequirementOverride {
            max_delay_ms: Some(Some(120.0)),
            max_loss_pct: Some(None),
            max_jitter_ms: None,
            metric: None,
        };
        assert!(!over.is_empty());
        let merged = over.merge(base);
        assert_eq!(merged.max_delay_ms, Some(120.0));
        assert_eq!(merged.max_loss_pct, None);
        assert_eq!(merged.max_jitter_ms, base.max_jitter_ms);
        assert_eq!(merged.metric, base.metric);
        // A metric override replaces only the metric.
        let over = RequirementOverride {
            metric: Some(Metric::Delay),
            ..Default::default()
        };
        assert_eq!(over.merge(base).metric, Metric::Delay);
        assert_eq!(over.merge(base).max_loss_pct, base.max_loss_pct);
    }

    #[test]
    fn override_changes_the_eligibility_outcome_and_clearing_restores_it() {
        let mut e = three_links();
        // telephony loss ceiling 3%: if 10 (loss 10, delay
        // 50) is ineligible, if 11 (loss 0, delay 80) wins.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 10.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 80.0,
                jitter_ms: 1.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "telephony".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        // Loosen this policy's loss ceiling to 20% and rank
        // by delay: both links become eligible and the
        // faster if 10 wins — immediately, because setting
        // the override clears the policy's hysteresis.
        let over = RequirementOverride {
            max_loss_pct: Some(Some(20.0)),
            metric: Some(Metric::Delay),
            ..Default::default()
        };
        assert_eq!(e.set_policy_requirement_override(1, Some(over)), Ok(true));
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
        // A second policy on the same links and class,
        // without an override, still sees the class
        // profile: the override is per-policy.
        let mut other = Policy::new(2, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        other.class = "telephony".to_string();
        e.add_policy(other);
        assert_eq!(
            e.decide(2, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        // Clearing restores the class profile exactly.
        assert_eq!(e.set_policy_requirement_override(1, None), Ok(true));
        assert_eq!(e.policy(1).unwrap().requirement_override, None);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        // An empty override normalises to cleared.
        assert_eq!(
            e.set_policy_requirement_override(1, Some(RequirementOverride::default())),
            Ok(true)
        );
        assert_eq!(e.policy(1).unwrap().requirement_override, None);
    }

    #[test]
    fn override_non_binding_ceiling_unbinds_the_metric() {
        let mut e = three_links();
        // default class: loss ceiling 1%, delay
        // non-binding, metric loss. if 10 loses 50% but is
        // fast; if 11 loses 0% but is slow.
        e.set_quality(
            10,
            Family::V4,
            Quality {
                loss_pct: 50.0,
                delay_ms: 10.0,
                jitter_ms: 0.0,
            },
        );
        e.set_quality(
            11,
            Family::V4,
            Quality {
                loss_pct: 0.0,
                delay_ms: 900.0,
                jitter_ms: 0.0,
            },
        );
        e.add_policy(Policy::new(
            1,
            vec![group(GroupOrder::LinkQuality, &[1, 2])],
        ));
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        // Unbind loss and rank by delay for this policy:
        // both eligible, the fast link wins.
        let over = RequirementOverride {
            max_loss_pct: Some(None),
            metric: Some(Metric::Delay),
            ..Default::default()
        };
        assert_eq!(e.set_policy_requirement_override(1, Some(over)), Ok(true));
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
    }

    #[test]
    fn override_validation_and_unknown_policy() {
        let mut e = three_links();
        e.add_policy(Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1])]));
        // Unknown policy: false, not an error.
        assert_eq!(
            e.set_policy_requirement_override(
                99,
                Some(RequirementOverride {
                    max_loss_pct: Some(Some(5.0)),
                    ..Default::default()
                })
            ),
            Ok(false)
        );
        // Invalid ceilings are rejected and change
        // nothing.
        for bad in [
            RequirementOverride {
                max_delay_ms: Some(Some(-1.0)),
                ..Default::default()
            },
            RequirementOverride {
                max_loss_pct: Some(Some(100.1)),
                ..Default::default()
            },
            RequirementOverride {
                max_jitter_ms: Some(Some(f64::NAN)),
                ..Default::default()
            },
            RequirementOverride {
                max_delay_ms: Some(Some(f64::INFINITY)),
                ..Default::default()
            },
        ] {
            assert!(e.set_policy_requirement_override(1, Some(bad)).is_err());
            assert_eq!(e.policy(1).unwrap().requirement_override, None);
        }
        // Boundary values are accepted.
        let edge = RequirementOverride {
            max_delay_ms: Some(Some(0.0)),
            max_loss_pct: Some(Some(100.0)),
            ..Default::default()
        };
        assert_eq!(e.set_policy_requirement_override(1, Some(edge)), Ok(true));
    }

    #[test]
    fn override_applies_in_both_families() {
        let mut e = Engine::new();
        for if_index in [10, 11] {
            e.set_interface_state(if_index, true, true);
        }
        e.add_link(link6(&[1], 10));
        e.add_link(link6(&[2], 11));
        e.set_quality(
            10,
            Family::V6,
            Quality {
                loss_pct: 10.0,
                delay_ms: 50.0,
                jitter_ms: 1.0,
            },
        );
        e.set_quality(
            11,
            Family::V6,
            Quality {
                loss_pct: 0.0,
                delay_ms: 80.0,
                jitter_ms: 1.0,
            },
        );
        let mut policy = Policy::new(1, vec![group(GroupOrder::LinkQuality, &[1, 2])]);
        policy.class = "telephony".to_string();
        e.add_policy(policy);
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib6(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        let over = RequirementOverride {
            max_loss_pct: Some(Some(20.0)),
            metric: Some(Metric::Delay),
            ..Default::default()
        };
        assert_eq!(e.set_policy_requirement_override(1, Some(over)), Ok(true));
        assert_eq!(
            e.decide(1, fib6(), &mut rng),
            Decision::Forward { label: 1, link: 0 }
        );
    }

    #[test]
    fn quality_is_per_family_on_one_interface() {
        // F57: a dual-stack WAN's IPv4 and IPv6 links
        // share the interface but probe different
        // gateways. Feeding one family's loss must not
        // mark the other family's link ineligible.
        let mut e = Engine::new();
        for if_index in [10, 11] {
            e.set_interface_state(if_index, true, true);
        }
        // Label 1 on if 10 and label 2 on if 11, both
        // families (the gateway6 shape).
        e.add_link(link(&[1], 10));
        e.add_link(link(&[2], 11));
        e.add_link(link6(&[1], 10));
        e.add_link(link6(&[2], 11));
        let bad = Quality {
            loss_pct: 50.0,
            delay_ms: 50.0,
            jitter_ms: 1.0,
        };
        let good = Quality {
            loss_pct: 0.0,
            delay_ms: 50.0,
            jitter_ms: 1.0,
        };
        // IPv4: if 10 bad, if 11 good. IPv6: reversed.
        e.set_quality(10, Family::V4, bad);
        e.set_quality(11, Family::V4, good);
        e.set_quality(10, Family::V6, good);
        e.set_quality(11, Family::V6, bad);
        e.add_policy(Policy::new(
            1,
            vec![group(GroupOrder::LinkQuality, &[1, 2])],
        ));
        let mut rng = Rng::new(1);
        assert_eq!(
            e.decide(1, fib(), &mut rng),
            Decision::Forward { label: 2, link: 1 }
        );
        assert_eq!(
            e.decide(1, fib6(), &mut rng),
            Decision::Forward { label: 1, link: 2 }
        );
    }

    #[test]
    fn carrier_feed_ands_with_the_hw_flag_only_while_fresh() {
        let mut feed = CarrierFeed::new();
        // Unfed: hardware flag alone, both ways.
        assert!(feed.effective_link_up(7, true, 0));
        assert!(!feed.effective_link_up(7, false, 0));
        // Fed down at t=1000: fresh down overrides a
        // hardware up (the AF-XDP carrier case).
        feed.set(7, false, 1_000);
        assert!(!feed.effective_link_up(7, true, 1_000));
        assert!(!feed.effective_link_up(7, true, 1_000 + CARRIER_FEED_STALE_MS));
        // Stale: falls back to the hardware flag alone,
        // so a dead feeder cannot pin the link down.
        assert!(feed.effective_link_up(7, true, 1_001 + CARRIER_FEED_STALE_MS));
        // Fed up never resurrects a hardware down.
        feed.set(7, true, 10_000);
        assert!(feed.effective_link_up(7, true, 10_000));
        assert!(!feed.effective_link_up(7, false, 10_000));
        // A refresh restarts the freshness window.
        feed.set(7, false, 20_000);
        feed.set(7, false, 24_000);
        assert!(!feed.effective_link_up(7, true, 24_000 + CARRIER_FEED_STALE_MS));
        assert!(feed.effective_link_up(7, true, 24_001 + CARRIER_FEED_STALE_MS));
        // Other interfaces are unaffected.
        assert!(feed.effective_link_up(8, true, 24_000));
        // Clear removes the override immediately;
        // clearing again is a no-op.
        feed.clear(7);
        assert!(feed.effective_link_up(7, true, 24_000));
        feed.clear(7);
        assert!(feed.dump(24_000).is_empty());
    }

    #[test]
    fn carrier_feed_dump_reports_age_and_freshness() {
        let mut feed = CarrierFeed::new();
        feed.set(9, true, 1_000);
        feed.set(3, false, 2_000);
        let dump = feed.dump(2_500);
        assert_eq!(
            dump,
            vec![
                CarrierFeedEntry {
                    if_index: 3,
                    host_carrier_up: false,
                    age_ms: 500,
                    fresh: true,
                },
                CarrierFeedEntry {
                    if_index: 9,
                    host_carrier_up: true,
                    age_ms: 1_500,
                    fresh: true,
                },
            ]
        );
        // Past the bound the entry stays visible but
        // reports stale, so readback shows why the
        // override stopped applying.
        let dump = feed.dump(2_000 + CARRIER_FEED_STALE_MS + 1);
        assert!(dump.iter().all(|entry| !entry.fresh));
        assert_eq!(dump[0].age_ms, CARRIER_FEED_STALE_MS + 1);
    }

    #[test]
    fn rng_stays_in_bounds() {
        let mut rng = Rng::new(12345);
        for _ in 0..1000 {
            assert!(rng.below(3) < 3);
        }
        let mut rng = Rng::new(0); // zero seed is mapped away
        assert!(rng.below(2) < 2);
    }
}
