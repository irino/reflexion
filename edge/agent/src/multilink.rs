// SPDX-License-Identifier: AGPL-3.0-or-later
//! The multilink target: the label registry (design
//! section 5.1), the persisted multilink state, and the
//! [`PlanTarget`] that programs the D1 multilink plan
//! lines into a running VPP through a
//! [`FwabfTransport`] (design section 5.3).
//!
//! Convergence model: like the bundled `FileTarget`,
//! this target converges VPP to the *resulting* plan of
//! each sync — the sync engine's contract explicitly
//! allows whole-plan targets to adopt it. The target
//! diffs the plan's multilink content against its
//! recorded state (links and policies it programmed
//! before, kept in the sync engine's applied state so a
//! restart keeps label IDs stable) and issues only the
//! transport calls that change something:
//!
//! - a policy whose classification rules alone changed
//!   is updated in place (`acl_add_replace` on its
//!   recorded ACL index; the policy ID and its label
//!   references are untouched);
//! - a policy changed in any other field is deleted and
//!   recreated under a fresh policy ID (the original's
//!   translator allocates policy IDs from a monotonic
//!   counter, never reusing them);
//! - a link whose label set changed is re-programmed
//!   after releasing the old set's references.
//!
//! Before diffing, convergence reconciles the recorded
//! state against the plugin's own dumps (maintainer
//! decision 2026-12-21, option (i); design
//! `docs/edge/phase5/phase5-multilink-dump-reconcile.md`):
//! the recorded policy IDs must be exactly the dumped
//! policy IDs (both families), and every recorded link's
//! labels must appear in the matching family's label
//! dump on the recorded interface, with no unknown or
//! extra label/interface pairs. A mismatch — the shape a
//! VPP restart under a running agent leaves, plugin
//! empty while the record claims links and policies —
//! invalidates the recorded links/policies/attachments
//! and ACL/policy indexes and re-injects the desired
//! state in full, under fresh policy IDs (the monotonic
//! counter is kept, never rewound) and the same label
//! IDs (the registry's allocations are kept; only its
//! reference counts are rebuilt). Without this check the
//! diff against the record reports success against an
//! empty plugin.
//!
//! On any transport error the in-memory state is rolled
//! back to the snapshot taken at the start of the apply,
//! so the persisted state never claims objects the
//! target does not believe it programmed; the engine
//! marks the sync failed and the next (full) sync
//! re-converges. Individual transport operations are
//! replace-shaped, so re-convergence is idempotent.

use crate::edge::EdgePlan;
use crate::fwabf::{
    AclRule, FwabfTransport, GroupOrder, GroupSpec, LabelCounters, LinkSpec, PolicyCounters,
    PolicySpec, RequirementOverride,
};
use crate::sync::{FileTarget, PlanTarget};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

// ----------------------------------------------------------------
// The label registry (design 5.1).
// ----------------------------------------------------------------

/// Label name → `u8` ID allocation with reference
/// counts, a port of the original `FwMultilink`'s label
/// bookkeeping:
///
/// - IDs come from a vacant pool kept as a list; a fresh
///   registry hands out the smallest ID first, and a
///   freed ID goes back at the *front* of the pool, so
///   the most recently freed ID is the next one reused.
/// - A name's ID is released when its reference count
///   reaches zero; releasing an unknown name is an
///   error, as is exhausting the 256 IDs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelRegistry {
    /// Allocated IDs by label name.
    ids: HashMap<String, u8>,
    /// Live reference counts by label name (an entry
    /// exists exactly while the name is allocated).
    refcounts: HashMap<String, u32>,
    /// The vacant pool, in reuse order (front first).
    vacant: Vec<u8>,
}

impl Default for LabelRegistry {
    fn default() -> Self {
        LabelRegistry {
            ids: HashMap::new(),
            refcounts: HashMap::new(),
            vacant: (0..=255).collect(),
        }
    }
}

impl LabelRegistry {
    /// Takes one reference to `name`, allocating an ID
    /// for a new name. Returns the name's ID.
    pub fn acquire(&mut self, name: &str) -> Result<u8, String> {
        if let Some(id) = self.ids.get(name) {
            *self
                .refcounts
                .get_mut(name)
                .expect("allocated name has a count") += 1;
            return Ok(*id);
        }
        if self.vacant.is_empty() {
            return Err(format!(
                "multilink label {name}: all 256 label IDs are in use"
            ));
        }
        let id = self.vacant.remove(0);
        self.ids.insert(name.to_string(), id);
        self.refcounts.insert(name.to_string(), 1);
        Ok(id)
    }

    /// Drops one reference to `name`; the ID returns to
    /// the front of the vacant pool when the count
    /// reaches zero. Releasing an unknown name is an
    /// error (the original raises).
    pub fn release(&mut self, name: &str) -> Result<(), String> {
        let count = self
            .refcounts
            .get_mut(name)
            .ok_or_else(|| format!("multilink label {name}: release of an unknown label"))?;
        *count -= 1;
        if *count == 0 {
            self.refcounts.remove(name);
            let id = self.ids.remove(name).expect("counted name is allocated");
            self.vacant.insert(0, id);
        }
        Ok(())
    }

    /// The ID allocated to `name`, if any.
    pub fn id_of(&self, name: &str) -> Option<u8> {
        self.ids.get(name).copied()
    }

    /// The name allocated ID `id`, if any.
    pub fn name_of(&self, id: u8) -> Option<&str> {
        self.ids
            .iter()
            .find(|(_, allocated)| **allocated == id)
            .map(|(name, _)| name.as_str())
    }

    /// The live reference count of `name` (0 when
    /// unallocated).
    pub fn refcount(&self, name: &str) -> u32 {
        self.refcounts.get(name).copied().unwrap_or(0)
    }

    /// All allocated label names, sorted.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.ids.keys().cloned().collect();
        names.sort();
        names
    }

    /// Zeroes every reference count while keeping the
    /// name → ID allocations and the vacant pool: the
    /// dump-reconcile invalidation step. The recorded
    /// links/policies that held the references are being
    /// discarded and the desired state re-injected, which
    /// re-acquires each label it still uses under its
    /// existing ID (label IDs stay stable across the
    /// re-inject, so a surviving plugin object's label
    /// references still name the same labels); labels the
    /// re-injected state does not use are freed by
    /// [`LabelRegistry::prune_unreferenced`] once the
    /// converge succeeds.
    pub fn reset_refcounts_preserving_ids(&mut self) {
        for count in self.refcounts.values_mut() {
            *count = 0;
        }
    }

    /// Frees every allocation whose reference count is
    /// zero (the residue of
    /// [`LabelRegistry::reset_refcounts_preserving_ids`]
    /// for labels the re-injected state dropped). Freed
    /// IDs return to the front of the vacant pool in
    /// sorted-name order, so the most recently freed —
    /// the last name in sorted order — is reused first,
    /// matching [`LabelRegistry::release`]'s discipline.
    pub fn prune_unreferenced(&mut self) {
        let dead: Vec<String> = self
            .names()
            .into_iter()
            .filter(|name| self.refcount(name) == 0)
            .collect();
        for name in dead {
            self.refcounts.remove(&name);
            if let Some(id) = self.ids.remove(&name) {
                self.vacant.insert(0, id);
            }
        }
    }
}

// ----------------------------------------------------------------
// The persisted multilink state.
// ----------------------------------------------------------------

/// The category of an interface for attach-set purposes
/// (design section 2.3). Only categorized interfaces
/// receive policy attachments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IfKind {
    /// A bridge-domain BVI (`switch` in the original).
    SwitchBvi,
    /// A LAN-side interface.
    Lan,
    /// A routing tunnel's loopback.
    TunnelLoopback,
    /// An internal peer-tunnel transport loopback
    /// (PSK/IKEv2): carried in the plan as a bridge
    /// BVI, but never attached — the original excludes
    /// it as a `peer-tunnel`.
    PeerTunnel,
    /// An application-owned LAN interface.
    AppLan,
    /// A WAN-side interface (attached only for
    /// apply-on-wan-rx policies).
    Wan,
}

/// A link this target has programmed, keyed in
/// [`MultilinkState::links`] by its plan key (the
/// interface's `dev_id`, or `tunnel-<id>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedLink {
    /// The VPP interface name the link was programmed
    /// on.
    pub if_name: String,
    /// The next hop as rendered in the plan line
    /// (`0.0.0.0` for a `?` / direct link).
    pub next_hop: String,
    /// The link's label names, in plan order.
    pub labels: Vec<String>,
}

/// A policy this target has programmed, keyed in
/// [`MultilinkState::policies`] by management rule ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedPolicy {
    /// The allocated VPP policy ID.
    pub policy_id: u32,
    /// The classification ACL's index, if the policy
    /// has one.
    pub acl_index: Option<u32>,
    /// The ACL rules the ACL was created with (for
    /// in-place replacement when only they change).
    pub rules: Vec<AclRule>,
    /// The attach priority (the rule's `priority`).
    pub priority: u32,
    /// Whether the policy attaches on WAN interfaces
    /// too (`attach wan-rx`).
    pub attach_wan: bool,
    /// `fallback drop` (else by-destination).
    pub fallback_drop: bool,
    /// The policy-level order token of the plan line
    /// (`load-balancing` = select a random group
    /// first).
    pub order: String,
    /// `override-default-route`.
    pub override_route: bool,
    /// The quality profile name.
    pub class: String,
    /// The per-policy quality-requirement override
    /// (ML-03) as its canonical plan token, `None` when
    /// the policy carries none. Defaulted so state
    /// persisted before the extension still loads.
    #[serde(default)]
    pub requirements: Option<String>,
    /// The groups as (order token, label names), in
    /// plan order. Each occurrence of a label name in
    /// these groups holds one registry reference.
    pub groups: Vec<(String, Vec<String>)>,
    /// The VPP interface names the policy is currently
    /// attached to (IPv4 attachments).
    pub attached: Vec<String>,
    /// The VPP interface names the policy is attached
    /// to for IPv6 (the ML-02 extension). A policy
    /// attaches per family, derived from its rules'
    /// families. Defaulted so state persisted before
    /// the extension still loads.
    #[serde(default)]
    pub attached6: Vec<String>,
}

/// Everything the multilink target must remember across
/// restarts; persisted inside the sync engine's applied
/// state (design 5.1).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MultilinkState {
    /// The label registry.
    pub registry: LabelRegistry,
    /// Programmed links by plan key.
    pub links: HashMap<String, AppliedLink>,
    /// Programmed policies by management rule ID.
    pub policies: HashMap<String, AppliedPolicy>,
    /// ACL index → management rule ID (design 5.1; the
    /// original joins its stats through this map).
    pub rule_by_acl: HashMap<u32, String>,
    /// Policy ID → management rule ID (this plug-in's
    /// policy dump carries no ACL index, so its stats
    /// join through the policy ID instead).
    pub rule_by_policy: HashMap<u32, String>,
    /// The next policy ID to allocate: a monotonic
    /// counter starting at 1, never reused (the
    /// original translator's discipline), wrapping at
    /// 2^32.
    pub next_policy_id: u32,
    /// The interface inventory's classification by VPP
    /// interface name.
    pub interfaces: HashMap<String, IfKind>,
    /// dev_id → VPP interface name registrations (the
    /// agent's own records of design 11.5).
    pub registered_names: HashMap<String, String>,
}

impl MultilinkState {
    fn alloc_policy_id(&mut self) -> u32 {
        if self.next_policy_id == 0 {
            self.next_policy_id = 1;
        }
        let id = self.next_policy_id;
        self.next_policy_id = self.next_policy_id.wrapping_add(1);
        if self.next_policy_id == 0 {
            self.next_policy_id = 1;
        }
        id
    }
}

// ----------------------------------------------------------------
// Statistics (design 2.5, the original's get_stats shape).
// ----------------------------------------------------------------

/// Per-rule counters in the original agent's
/// `get-router-stats` shape.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct RuleStats {
    /// Packets matched by the classification ACL.
    pub matched: u64,
    /// Packets the policy steered onto a link.
    pub applied: u64,
    /// Packets dropped by the fallback.
    pub dropped: u64,
    /// Packets that fell back to the destination lookup.
    pub fallback: u64,
}

/// Per-label counters in the original's shape.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct LabelStats {
    /// Selections of this label.
    pub hits: u64,
    /// Times this label was considered but unusable.
    pub misses: u64,
    /// Enforced selections.
    pub enforced_hits: u64,
    /// Enforced selections that found the label
    /// unusable.
    pub enforced_misses: u64,
}

/// The `path selection` entry of a `get-router-stats`
/// answer: rules by management rule ID, labels by name.
#[derive(Debug, Clone, Default, Serialize)]
pub struct MultilinkStats {
    /// Per-rule counters.
    pub rules: HashMap<String, RuleStats>,
    /// Per-label counters (labels with no interface in
    /// use are omitted, as in the original).
    pub labels: HashMap<String, LabelStats>,
}

// ----------------------------------------------------------------
// Plan-line parsing.
// ----------------------------------------------------------------

/// One parsed multilink policy line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PolicyLine {
    pub(crate) rule_id: String,
    pub(crate) priority: u32,
    pub(crate) acl_tag: String,
    pub(crate) fallback_drop: bool,
    pub(crate) order: String,
    pub(crate) attach_wan: bool,
    pub(crate) override_route: bool,
    pub(crate) class: String,
    /// The quality-requirement override (ML-03) as its
    /// canonical token; `None` = no override.
    pub(crate) requirements: Option<String>,
    pub(crate) groups: Vec<(String, Vec<String>)>,
}

/// One parsed multilink link line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkLine {
    pub(crate) key: String,
    pub(crate) labels: Vec<String>,
    pub(crate) next_hop: String,
    pub(crate) if_name: String,
}

/// The multilink content of one plan.
#[derive(Debug, Default)]
pub(crate) struct Desired {
    pub(crate) links: Vec<LinkLine>,
    pub(crate) policies: Vec<PolicyLine>,
    /// ACL rules by tag (the `ml-<rule>` classification
    /// ACLs), in plan order.
    pub(crate) acl_rules: HashMap<String, Vec<AclRule>>,
}

/// Parses the multilink lines of a plan's API section
/// (the grammar the D1 translator emits; anything else
/// is ignored — other targets own the other lines).
pub(crate) fn parse_desired(plan: &EdgePlan) -> Desired {
    let mut desired = Desired::default();
    for line in &plan.vpp_api {
        if let Some((tag, rule)) = AclRule::parse_plan_line(line) {
            desired.acl_rules.entry(tag).or_default().push(rule);
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks.as_slice() {
            ["multilink", "link", "add", key, "labels", labels, "via", via, "if", if_name] => {
                desired.links.push(LinkLine {
                    key: key.to_string(),
                    labels: labels
                        .split(',')
                        .filter(|label| !label.is_empty())
                        .map(str::to_string)
                        .collect(),
                    next_hop: if *via == "?" {
                        // The original programs the tap
                        // gateway, or 0.0.0.0 when there
                        // is none; the plan's `?` is the
                        // "no gateway known" case.
                        "0.0.0.0".to_string()
                    } else {
                        via.to_string()
                    },
                    if_name: if_name.to_string(),
                });
            }
            ["multilink", "link", "del", ..] | ["multilink", "policy", "del", ..] => {
                // Deletion lines appear in retract plans;
                // this target converges to the resulting
                // plan, whose add lines are the truth.
            }
            ["multilink", "policy", "rule", ..] => {
                if let Some(policy) = parse_policy_line(&toks) {
                    desired.policies.push(policy);
                }
            }
            _ => {}
        }
    }
    desired
}

/// Parses `multilink policy rule <id> priority <p> acl
/// <tag> fallback <f> order <o> attach <a>
/// override-default-route <b> class <c> groups <g>
/// requirements <token>`. The trailing requirements
/// pair is the ML-03 extension; the pre-extension
/// 20-token form (no pair) still parses, as no
/// override, so plans persisted before the extension
/// converge unchanged.
fn parse_policy_line(toks: &[&str]) -> Option<PolicyLine> {
    // Fixed-position fields, per the translator's
    // rendering (edge.rs add_multilink_policy):
    // multilink(0) policy(1) rule(2) <id>(3)
    // priority(4) <p>(5) acl(6) <tag>(7) fallback(8)
    // <f>(9) order(10) <o>(11) attach(12) <a>(13)
    // override-default-route(14) <b>(15) class(16)
    // <c>(17) groups(18) <g>(19) [requirements(20)
    // <token>(21)].
    if toks.len() != 20 && toks.len() != 22 {
        return None;
    }
    let expect = |index: usize, want: &str| -> Option<()> {
        if toks[index] == want {
            Some(())
        } else {
            None
        }
    };
    expect(4, "priority")?;
    expect(6, "acl")?;
    expect(8, "fallback")?;
    expect(10, "order")?;
    expect(12, "attach")?;
    expect(14, "override-default-route")?;
    expect(16, "class")?;
    expect(18, "groups")?;
    let requirements = if toks.len() == 22 {
        expect(20, "requirements")?;
        // Validate and canonicalise; a malformed token
        // is not a policy line.
        RequirementOverride::from_token(toks[21])
            .ok()?
            .map(|over| over.to_token())
    } else {
        None
    };
    let groups = if toks[19] == "-" {
        Vec::new()
    } else {
        toks[19]
            .split(';')
            .filter(|group| !group.is_empty())
            .map(|group| {
                let (order, labels) = group.split_once(':').unwrap_or((group, ""));
                (
                    order.to_string(),
                    labels
                        .split(',')
                        .filter(|label| !label.is_empty())
                        .map(str::to_string)
                        .collect(),
                )
            })
            .collect()
    };
    Some(PolicyLine {
        rule_id: toks[3].to_string(),
        priority: toks[5].parse().ok()?,
        acl_tag: toks[7].to_string(),
        fallback_drop: toks[9] == "drop",
        order: toks[11].to_string(),
        attach_wan: toks[13] == "wan-rx",
        override_route: toks[15] == "true",
        class: toks[17].to_string(),
        requirements,
        groups,
    })
}

// ----------------------------------------------------------------
// The interface inventory (design 2.3).
// ----------------------------------------------------------------

/// Recomputes the inventory classification from a
/// plan's CLI section and link lines, merging into
/// `inventory` (explicit classifications and earlier
/// knowledge are kept unless the plan says otherwise):
///
/// - a bridge's BVI (its `l2 bridge ... bvi` member)
///   is classified by the bridge's other members and
///   by whether the BVI is mirrored to Linux:
///   a bridge with a `gre*` member is a routing
///   tunnel bridge and its BVI is a tunnel loopback;
///   a bridge whose only tunnel member is a
///   `vxlan_tunnel*` is a transport bridge — its BVI
///   is a tunnel loopback when it has an `lcp create`
///   line (the unencrypted mode, where that loopback
///   is the routing loopback), and a peer tunnel
///   otherwise (the PSK/IKEv2 internal transport
///   loopback, which the translator creates without
///   a Linux mirror and the original excludes from
///   attach sets as a `peer-tunnel`); any other BVI
///   is a switch BVI. Routing loopbacks and switch
///   BVIs are always mirrored via `lcp create`
///   (translator `add_loopback` with a host name /
///   `add_switch`); the internal transport loopback
///   never is, which is what tells the two apart;
/// - physical bridge members are LAN interfaces;
/// - `lcp create` names and link-line interfaces are
///   physical interfaces (LAN unless already
///   classified, e.g. as WAN by an explicit
///   classification);
/// - a tunnel link line's interface is a tunnel
///   loopback;
/// - the plan's typed physical-interface records are
///   authoritative for the interfaces they name: a
///   type-`WAN` record classifies its resolved name
///   WAN and a type-`LAN` record LAN, written
///   unconditionally over the plan-line defaults
///   above (F92: no plan line distinguishes a WAN
///   from a LAN — both carry `lcp create` and, when
///   labelled, a multilink link line — and the
///   explicit `classify_interface` recording this
///   inventory originally expected had no caller, so
///   every WAN classified LAN and a lan-rx policy
///   attached on WAN ingress, re-steering replies
///   whose destination matched the classification
///   prefix back out the WAN). A kernel-owned
///   interface never enters VPP, so its record does
///   not enter the inventory.
///
/// The BVI classification is written unconditionally,
/// so a stale classification persisted by an earlier
/// version (e.g. a transport loopback recorded as a
/// switch BVI, or a WAN recorded as LAN before F92)
/// is repaired on the next converge.
pub(crate) fn update_inventory(plan: &EdgePlan, inventory: &mut HashMap<String, IfKind>) {
    let mut bvi_of: HashMap<String, String> = HashMap::new();
    let mut gre_bridge: HashSet<String> = HashSet::new();
    let mut vxlan_bridge: HashSet<String> = HashSet::new();
    let mut lcp_created: HashSet<String> = HashSet::new();
    for line in &plan.vpp_cli {
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks.as_slice() {
            ["set", "interface", "l2", "bridge", name, bd, "bvi"] => {
                bvi_of.insert(bd.to_string(), name.to_string());
            }
            ["set", "interface", "l2", "bridge", name, bd] => {
                if name.starts_with("gre") {
                    gre_bridge.insert(bd.to_string());
                }
                if name.starts_with("vxlan_tunnel") {
                    vxlan_bridge.insert(bd.to_string());
                }
                inventory.entry(name.to_string()).or_insert(IfKind::Lan);
            }
            ["lcp", "create", name, ..] => {
                lcp_created.insert(name.to_string());
                inventory.entry(name.to_string()).or_insert(IfKind::Lan);
            }
            _ => {}
        }
    }
    for (bd, bvi) in &bvi_of {
        let kind = match (
            gre_bridge.contains(bd),
            vxlan_bridge.contains(bd),
            lcp_created.contains(bvi),
        ) {
            (true, _, _) => IfKind::TunnelLoopback,
            (false, true, false) => IfKind::PeerTunnel,
            (false, true, true) => IfKind::TunnelLoopback,
            (false, false, _) => IfKind::SwitchBvi,
        };
        inventory.insert(bvi.clone(), kind);
    }
    // Link lines classify their own interface: a
    // tunnel's link interface is its routing loopback,
    // a physical interface's is a LAN interface (unless
    // already classified, e.g. WAN).
    for line in &plan.vpp_api {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if let ["multilink", "link", "add", key, .., "if", if_name] = toks.as_slice() {
            if key.starts_with("tunnel-") {
                inventory.insert(if_name.to_string(), IfKind::TunnelLoopback);
            } else {
                inventory.entry(if_name.to_string()).or_insert(IfKind::Lan);
            }
        }
    }
    // The typed physical records decide LAN vs WAN
    // (F92, see the doc comment): unconditional, so a
    // stale LAN classification of a WAN persisted
    // before the fix is repaired here, and a type
    // change in the set reclassifies on the next
    // converge. Other types (and kernel-owned
    // interfaces, which never enter VPP) leave the
    // plan-line classification standing.
    for iface in &plan.physical_interfaces {
        if iface.kernel_owned {
            continue;
        }
        let kind = if iface.iface_type.eq_ignore_ascii_case("WAN") {
            IfKind::Wan
        } else if iface.iface_type.eq_ignore_ascii_case("LAN") {
            IfKind::Lan
        } else {
            continue;
        };
        inventory.insert(iface.resolved_name.clone(), kind);
    }
}

/// The attach set of a policy (design 2.3): the LAN,
/// switch-BVI, tunnel-loopback and application-LAN
/// interfaces, plus the WAN interfaces when the policy
/// is apply-on-wan-rx. Peer tunnels (the internal
/// PSK/IKEv2 transport loopbacks) are never attached.
/// Sorted for determinism.
pub fn attach_set(inventory: &HashMap<String, IfKind>, attach_wan: bool) -> Vec<String> {
    let mut set: Vec<String> = inventory
        .iter()
        .filter(|(_, kind)| match kind {
            IfKind::Lan | IfKind::SwitchBvi | IfKind::TunnelLoopback | IfKind::AppLan => true,
            IfKind::PeerTunnel => false,
            IfKind::Wan => attach_wan,
        })
        .map(|(name, _)| name.clone())
        .collect();
    set.sort();
    set
}

// ----------------------------------------------------------------
// The target.
// ----------------------------------------------------------------

/// The real multilink [`PlanTarget`]: programs a plan's
/// multilink lines into VPP through a
/// [`FwabfTransport`], and keeps the rest of the plan in
/// a bundled [`FileTarget`] record (the other sections
/// belong to their own targets; the file record is the
/// seam they read until they land).
pub struct MultilinkTarget {
    transport: Box<dyn FwabfTransport>,
    fallback: FileTarget,
    state: MultilinkState,
}

impl MultilinkTarget {
    /// A target over `transport`, with the file record
    /// rooted at `dir` and the registry/state restored
    /// from `state` (the applied state's multilink part,
    /// or default for a fresh device).
    pub fn new(
        transport: Box<dyn FwabfTransport>,
        dir: impl AsRef<Path>,
        state: MultilinkState,
    ) -> Result<Self, crate::applier::ApplyError> {
        Ok(MultilinkTarget {
            transport,
            fallback: FileTarget::new(dir)?,
            state,
        })
    }

    /// Registers the VPP interface name for a backend
    /// `dev_id` (the agent's own records, design 11.5)
    /// and optionally its inventory classification.
    pub fn register_interface(&mut self, dev_id: &str, vpp_name: &str, kind: Option<IfKind>) {
        self.state
            .registered_names
            .insert(dev_id.to_string(), vpp_name.to_string());
        if let Some(kind) = kind {
            self.state.interfaces.insert(vpp_name.to_string(), kind);
        }
    }

    /// Classifies one interface in the inventory
    /// (e.g. marking a physical interface WAN, which no
    /// plan line can express).
    pub fn classify_interface(&mut self, vpp_name: &str, kind: IfKind) {
        self.state.interfaces.insert(vpp_name.to_string(), kind);
    }

    /// Converges VPP's multilink state to `plan`'s
    /// multilink content WITHOUT storing the file record
    /// (the composed real target stores it last, itself).
    pub fn converge_plan(&mut self, plan: &EdgePlan) -> Result<(), String> {
        self.converge(plan)
    }

    /// Whether converging to `plan` touches the
    /// multilink plugin at all (F6): the plan wants
    /// links or policies, or recorded state must be
    /// retracted. A plan with neither, on a device that
    /// never programmed any, must not send the plugin a
    /// single message — a VPP without
    /// `reflexion_fwabf_plugin.so` loaded is a valid
    /// dataplane for such a configuration.
    pub fn needs_plugin(&self, plan: &EdgePlan) -> bool {
        let desired = parse_desired(plan);
        !desired.links.is_empty()
            || !desired.policies.is_empty()
            || !self.state.links.is_empty()
            || !self.state.policies.is_empty()
    }

    /// Whether the multilink plugin is loaded in the
    /// dataplane (the F6 preflight probe).
    pub fn plugin_present(&mut self) -> Result<bool, String> {
        Ok(self.transport.plugin_present()?)
    }

    /// The current multilink state (what the sync
    /// engine persists after a successful apply).
    pub fn state(&self) -> &MultilinkState {
        &self.state
    }

    /// Collects the multilink statistics through the
    /// transport and maps them back to management IDs
    /// (design 2.5). With `reset`, every recorded
    /// policy's and label's counters are reset *before*
    /// the dump — the original's order.
    pub fn collect_stats(&mut self, reset: bool) -> Result<MultilinkStats, String> {
        // Nothing programmed, nothing to count (F6): the
        // dumps are plugin messages, and a device that
        // never used multilink must not send them — its
        // VPP may not load the plugin at all.
        if self.state.policies.is_empty() && self.state.registry.names().is_empty() {
            return Ok(MultilinkStats::default());
        }
        if reset {
            let policy_ids: Vec<u32> = self.state.policies.values().map(|p| p.policy_id).collect();
            for policy_id in policy_ids {
                self.transport.reset_policy_stats(policy_id)?;
                self.transport.reset_policy_stats6(policy_id)?;
            }
            let label_ids: Vec<u8> = self
                .state
                .registry
                .names()
                .iter()
                .filter_map(|name| self.state.registry.id_of(name))
                .collect();
            for label_id in label_ids {
                self.transport.reset_label_stats(label_id)?;
                self.transport.reset_label_stats6(label_id)?;
            }
        }
        let mut stats = MultilinkStats::default();
        // The management stats shape has no family
        // dimension (design 2.5 predates the extension),
        // so the two families' counters merge into the
        // one per-rule / per-label totals: a rule is
        // single-family in practice, and a label's total
        // is the sum over its links of both families.
        let mut policy_counters: HashMap<u32, PolicyCounters> = HashMap::new();
        for (policy_id, counters) in self
            .transport
            .dump_policies()?
            .into_iter()
            .chain(self.transport.dump_policies6()?)
        {
            let total = policy_counters.entry(policy_id).or_default();
            total.matched += counters.matched;
            total.applied += counters.applied;
            total.dropped += counters.dropped;
            total.fallback += counters.fallback;
        }
        for (policy_id, counters) in policy_counters {
            let Some(rule_id) = self.state.rule_by_policy.get(&policy_id) else {
                continue; // not programmed by this target
            };
            stats.rules.insert(
                rule_id.clone(),
                RuleStats {
                    matched: counters.matched,
                    applied: counters.applied,
                    dropped: counters.dropped,
                    fallback: counters.fallback,
                },
            );
        }
        let mut label_counters: HashMap<u8, LabelCounters> = HashMap::new();
        for counters in self
            .transport
            .dump_labels()?
            .into_iter()
            .chain(self.transport.dump_labels6()?)
        {
            let total = label_counters.entry(counters.label_id).or_default();
            total.label_id = counters.label_id;
            for index in counters.sw_if_indexes {
                if !total.sw_if_indexes.contains(&index) {
                    total.sw_if_indexes.push(index);
                }
            }
            total.hits += counters.hits;
            total.misses += counters.misses;
            total.enforced_hits += counters.enforced_hits;
            total.enforced_misses += counters.enforced_misses;
        }
        for counters in label_counters.into_values() {
            if counters.sw_if_indexes.is_empty() {
                continue; // not in use (the original skips these too)
            }
            let Some(name) = self.state.registry.name_of(counters.label_id) else {
                continue; // not allocated by this target
            };
            stats.labels.insert(
                name.to_string(),
                LabelStats {
                    hits: counters.hits,
                    misses: counters.misses,
                    enforced_hits: counters.enforced_hits,
                    enforced_misses: counters.enforced_misses,
                },
            );
        }
        Ok(stats)
    }

    /// Resolves interface names to dataplane indexes
    /// through the transport's interface dump.
    fn index_map(&mut self) -> Result<HashMap<String, u32>, String> {
        Ok(self
            .transport
            .interfaces()?
            .into_iter()
            .map(|(index, name)| (name, index))
            .collect())
    }

    /// Converges VPP's multilink state to `plan`'s
    /// multilink content. On error the recorded state
    /// is restored from the pre-apply snapshot.
    fn converge(&mut self, plan: &EdgePlan) -> Result<(), String> {
        let snapshot = self.state.clone();
        if let Err(err) = self.converge_inner(plan) {
            self.state = snapshot;
            return Err(err);
        }
        Ok(())
    }

    fn converge_inner(&mut self, plan: &EdgePlan) -> Result<(), String> {
        let desired = parse_desired(plan);
        update_inventory(plan, &mut self.state.interfaces);
        // No desired and no recorded multilink state
        // (F6): convergence is already reached and the
        // plugin is not touched — not even the interface
        // dump, so a plugin-less VPP applies cleanly.
        if desired.links.is_empty()
            && desired.policies.is_empty()
            && self.state.links.is_empty()
            && self.state.policies.is_empty()
        {
            return Ok(());
        }
        let indexes = self.index_map()?;
        // Dump-reconcile pre-check (design
        // phase5-multilink-dump-reconcile): never diff
        // against a record the plugin's own dumps
        // contradict. On mismatch the record is
        // invalidated here and the steps below re-inject
        // the desired state in full.
        let invalidated = self.reconcile_recorded(&indexes)?;
        let resolve = |name: &str| -> Result<u32, String> {
            indexes
                .get(name)
                .copied()
                .ok_or_else(|| format!("multilink: interface {name} not in the dataplane"))
        };

        // 1. Policies that vanished or changed shape are
        //    deleted (their labels released, their ACL
        //    deleted). A rules-only change is replaced
        //    in place below, not here.
        let desired_by_id: HashMap<&str, &PolicyLine> = desired
            .policies
            .iter()
            .map(|p| (p.rule_id.as_str(), p))
            .collect();
        let recorded: Vec<String> = self.state.policies.keys().cloned().collect();
        for rule_id in recorded {
            let applied = self.state.policies.get(&rule_id).expect("recorded").clone();
            let keep = match desired_by_id.get(rule_id.as_str()) {
                None => false,
                Some(line) => policy_shape_matches(line, &applied),
            };
            if keep {
                continue;
            }
            self.delete_policy(&rule_id, &applied, &indexes)?;
        }

        // 2. Links that vanished are deleted.
        let desired_keys: HashSet<&str> = desired.links.iter().map(|l| l.key.as_str()).collect();
        let recorded_links: Vec<String> = self.state.links.keys().cloned().collect();
        for key in recorded_links {
            if desired_keys.contains(key.as_str()) {
                continue;
            }
            let applied = self.state.links.remove(&key).expect("recorded");
            if let Some(index) = indexes.get(&applied.if_name) {
                let spec = LinkSpec {
                    sw_if_index: *index,
                    next_hop: parse_ip(&applied.next_hop),
                    label_ids: applied
                        .labels
                        .iter()
                        .filter_map(|name| self.state.registry.id_of(name))
                        .collect(),
                };
                self.transport.link_del(&spec)?;
            }
            for name in &applied.labels {
                self.state.registry.release(name)?;
            }
        }

        // 3. Links are added or replaced.
        for link in &desired.links {
            let index = resolve(&link.if_name)?;
            let unchanged = self.state.links.get(&link.key).is_some_and(|applied| {
                applied.if_name == link.if_name
                    && applied.next_hop == link.next_hop
                    && applied.labels == link.labels
            });
            if unchanged {
                continue;
            }
            if let Some(old) = self.state.links.remove(&link.key) {
                for name in &old.labels {
                    self.state.registry.release(name)?;
                }
            }
            let mut label_ids = Vec::new();
            for name in &link.labels {
                label_ids.push(self.state.registry.acquire(name)?);
            }
            self.transport.link_add(&LinkSpec {
                sw_if_index: index,
                next_hop: parse_ip(&link.next_hop),
                label_ids,
            })?;
            self.state.links.insert(
                link.key.clone(),
                AppliedLink {
                    if_name: link.if_name.clone(),
                    next_hop: link.next_hop.clone(),
                    labels: link.labels.clone(),
                },
            );
        }

        // 4. Policies are created, replaced in place
        //    (rules-only change), or re-attached to the
        //    current attach set.
        for line in &desired.policies {
            let rules = desired
                .acl_rules
                .get(&line.acl_tag)
                .cloned()
                .unwrap_or_default();
            match self.state.policies.get(&line.rule_id).cloned() {
                Some(applied) => {
                    if applied.rules != rules {
                        // Classification-only change:
                        // replace the ACL in place (or
                        // drop it when the rules vanished).
                        let new_index = if rules.is_empty() {
                            if let Some(index) = applied.acl_index {
                                self.transport.delete_acl(index)?;
                                self.state.rule_by_acl.remove(&index);
                            }
                            None
                        } else {
                            Some(match applied.acl_index {
                                Some(index) => {
                                    self.transport.replace_acl(index, &line.acl_tag, &rules)?
                                }
                                None => self.transport.create_acl(&line.acl_tag, &rules)?,
                            })
                        };
                        if let Some(acl_index) = new_index {
                            self.state
                                .rule_by_acl
                                .insert(acl_index, line.rule_id.clone());
                        }
                        let record = self
                            .state
                            .policies
                            .get_mut(&line.rule_id)
                            .expect("recorded");
                        record.acl_index = new_index;
                        record.rules = rules;
                    }
                    // An override-only change is applied
                    // in place, like a rules-only change:
                    // the policy keeps its ID, ACL and
                    // attachments.
                    if applied.requirements != line.requirements {
                        let over = line
                            .requirements
                            .as_deref()
                            .map(RequirementOverride::from_token)
                            .transpose()?
                            .flatten();
                        self.transport
                            .set_policy_quality_requirements(applied.policy_id, over.as_ref())?;
                        self.state
                            .policies
                            .get_mut(&line.rule_id)
                            .expect("recorded")
                            .requirements = line.requirements.clone();
                    }
                    self.reconcile_attach(line, &indexes)?;
                }
                None => {
                    self.create_policy(line, &rules, &indexes)?;
                }
            }
        }
        if invalidated {
            // Labels the re-injected state did not
            // re-acquire are freed only now, on success:
            // a failed converge rolls the whole record
            // back to the pre-apply snapshot, allocations
            // included.
            self.state.registry.prune_unreferenced();
        }
        Ok(())
    }

    /// The dump-reconcile pre-check: compares the
    /// recorded links/policies against the plugin's
    /// policy and label dumps (both families) and, on
    /// any mismatch, tears down what the dump shows
    /// still present, invalidates the recorded state,
    /// and returns `true` so the caller re-injects the
    /// desired state in full. Returns `false` — having
    /// issued no mutating call — when the dump matches
    /// the record, and when nothing is recorded (a fresh
    /// device has no record that could lie; the F6
    /// no-plugin-touch rule for the empty/empty case is
    /// handled by the caller before this runs).
    ///
    /// What the dump can and cannot prove (design
    /// phase5-multilink-dump-reconcile): the policy dump
    /// enumerates exactly the programmed policy IDs, and
    /// the label dump enumerates, per family, every
    /// label with counters or links plus the interfaces
    /// its links sit on. Attachments, ACL indexes, group
    /// contents and quality overrides are not in either
    /// dump, so policy presence is their proxy: a VPP
    /// restart drops all of them together with the
    /// policy itself, which the dump does show. A label
    /// referenced only by policy groups (no link) may be
    /// absent from the label dump until it has counters,
    /// so only recorded *links* create label
    /// expectations. The binary-API label dump caps the
    /// interface list at 16 entries; at the cap the
    /// check degrades to label presence rather than
    /// risking a false mismatch (and a full re-inject)
    /// on every apply.
    fn reconcile_recorded(&mut self, indexes: &HashMap<String, u32>) -> Result<bool, String> {
        if self.state.links.is_empty() && self.state.policies.is_empty() {
            return Ok(false);
        }
        let dumped_policies: HashSet<u32> = self
            .transport
            .dump_policies()?
            .into_iter()
            .chain(self.transport.dump_policies6()?)
            .map(|(policy_id, _)| policy_id)
            .collect();
        // (is_ipv6, label_id) -> dumped interface indexes.
        let mut dumped_labels: HashMap<(bool, u8), Vec<u32>> = HashMap::new();
        for (v6, rows) in [
            (false, self.transport.dump_labels()?),
            (true, self.transport.dump_labels6()?),
        ] {
            for row in rows {
                dumped_labels
                    .entry((v6, row.label_id))
                    .or_default()
                    .extend(row.sw_if_indexes);
            }
        }
        let mut reasons: Vec<String> = Vec::new();
        let recorded_policies: HashSet<u32> = self
            .state
            .policies
            .values()
            .map(|policy| policy.policy_id)
            .collect();
        let mut missing: Vec<u32> = recorded_policies
            .difference(&dumped_policies)
            .copied()
            .collect();
        missing.sort_unstable();
        if !missing.is_empty() {
            reasons.push(format!(
                "recorded policies {missing:?} are absent from the plugin dump"
            ));
        }
        let mut extra: Vec<u32> = dumped_policies
            .difference(&recorded_policies)
            .copied()
            .collect();
        extra.sort_unstable();
        if !extra.is_empty() {
            reasons.push(format!("plugin dump holds unrecorded policies {extra:?}"));
        }
        // Expected label -> interfaces, per family, from
        // the recorded links. A recorded link whose
        // interface is not in the dataplane cannot be
        // verified and counts as a mismatch: after a VPP
        // restart interfaces are recreated (possibly
        // under new indexes) before the next apply, and
        // a link the desired state drops is retracted
        // against the invalidated record just the same,
        // at the cost of one full re-inject.
        let mut expected: HashMap<(bool, u8), HashSet<u32>> = HashMap::new();
        let mut link_keys: Vec<&String> = self.state.links.keys().collect();
        link_keys.sort();
        for key in link_keys {
            let link = &self.state.links[key];
            let Some(index) = indexes.get(&link.if_name) else {
                reasons.push(format!(
                    "recorded link {key} interface {} is not in the dataplane",
                    link.if_name
                ));
                continue;
            };
            let v6 = parse_ip(&link.next_hop).is_ipv6();
            for name in &link.labels {
                match self.state.registry.id_of(name) {
                    Some(label_id) => {
                        expected.entry((v6, label_id)).or_default().insert(*index);
                    }
                    None => reasons.push(format!(
                        "recorded link {key} label {name} has no registry allocation"
                    )),
                }
            }
        }
        // The binary-API dump truncates each label's
        // interface list at 16 (the plugin's fixed
        // array); at the cap, subset/extra checks would
        // false-positive, so only presence is checked.
        const DUMP_IF_CAP: usize = 16;
        let mut expected_keys: Vec<&(bool, u8)> = expected.keys().collect();
        expected_keys.sort();
        for key in expected_keys {
            let want = &expected[key];
            match dumped_labels.get(key) {
                None => reasons.push(format!(
                    "recorded {} label {} is absent from the plugin dump",
                    if key.0 { "ipv6" } else { "ipv4" },
                    key.1
                )),
                Some(got) if got.len() < DUMP_IF_CAP && !want.iter().all(|i| got.contains(i)) => {
                    reasons.push(format!(
                        "recorded {} label {} is not on interfaces {want:?} in the plugin dump (dumped {got:?})",
                        if key.0 { "ipv6" } else { "ipv4" },
                        key.1
                    ));
                }
                Some(_) => {}
            }
        }
        let mut dumped_keys: Vec<&(bool, u8)> = dumped_labels.keys().collect();
        dumped_keys.sort();
        for key in dumped_keys {
            let got = &dumped_labels[key];
            if got.is_empty() {
                // Counters-only residue: the plugin keeps
                // a label's counters after its last link
                // is deleted, so an interface-less row
                // proves nothing either way.
                continue;
            }
            if self.state.registry.name_of(key.1).is_none() {
                reasons.push(format!(
                    "plugin dump holds unrecorded {} label {} on interfaces {got:?}",
                    if key.0 { "ipv6" } else { "ipv4" },
                    key.1
                ));
                continue;
            }
            let want = expected.get(key);
            if got.len() < DUMP_IF_CAP
                && got
                    .iter()
                    .any(|i| want.is_none_or(|want| !want.contains(i)))
            {
                reasons.push(format!(
                    "plugin dump holds {} label {} on unrecorded interfaces {got:?}",
                    if key.0 { "ipv6" } else { "ipv4" },
                    key.1
                ));
            }
        }
        if reasons.is_empty() {
            return Ok(false);
        }
        eprintln!(
            "reflexion-agent: multilink recorded state does not match the fwabf plugin dump ({}); invalidating the recorded state and re-injecting in full (VPP restart under a running agent?)",
            reasons.join("; ")
        );
        // Tear down what the dump shows still present,
        // so the re-inject does not leave a stale policy
        // attached beside its replacement. Deleting a
        // policy drops its attachments in the plugin, so
        // no detach pass is needed (and the recorded
        // attach sets may be exactly what is wrong).
        let mut present: Vec<u32> = dumped_policies.into_iter().collect();
        present.sort_unstable();
        for policy_id in present {
            self.transport.policy_del(policy_id)?;
        }
        // Recorded links the dump still shows (every
        // label on the recorded interface) are deleted
        // explicitly: a link the desired state no longer
        // carries would otherwise survive the re-inject
        // and keep steering. A link the dump does not
        // show is already gone — deleting it would error
        // ("no such link") — and a link with no labels
        // cannot be shown either way, so its delete is
        // attempted and a failure is logged by name
        // rather than failing the recovery.
        let recorded_links: Vec<AppliedLink> = self.state.links.values().cloned().collect();
        for link in &recorded_links {
            let Some(index) = indexes.get(&link.if_name) else {
                continue;
            };
            let v6 = parse_ip(&link.next_hop).is_ipv6();
            let shown = !link.labels.is_empty()
                && link.labels.iter().all(|name| {
                    self.state.registry.id_of(name).is_some_and(|label_id| {
                        dumped_labels
                            .get(&(v6, label_id))
                            .is_some_and(|got| got.contains(index))
                    })
                });
            if shown {
                self.transport.link_del(&LinkSpec {
                    sw_if_index: *index,
                    next_hop: parse_ip(&link.next_hop),
                    label_ids: link
                        .labels
                        .iter()
                        .filter_map(|name| self.state.registry.id_of(name))
                        .collect(),
                })?;
            } else if link.labels.is_empty() {
                if let Err(err) = self.transport.link_del(&LinkSpec {
                    sw_if_index: *index,
                    next_hop: parse_ip(&link.next_hop),
                    label_ids: Vec::new(),
                }) {
                    eprintln!(
                        "reflexion-agent: multilink dump-reconcile: deleting unlabelled recorded link on {} failed ({err}); continuing with the re-inject",
                        link.if_name
                    );
                }
            }
        }
        // Invalidate the record. Deliberately kept: the
        // label allocations (IDs stay stable; counts are
        // rebuilt by the re-inject and pruned after),
        // `next_policy_id` (monotonic, never rewound, so
        // a re-injected policy can never collide with a
        // survivor the dump somehow did not show), and
        // the interface inventory / registered names
        // (agent records, not plugin state). Deliberately
        // NOT deleted: the recorded ACLs — after a VPP
        // restart a recorded ACL index may have been
        // reallocated to an unrelated ACL earlier in this
        // same apply, and deleting it would break that
        // feature; a surviving multilink ACL is orphaned
        // (memory only, unattached once its policy is
        // deleted) and the re-inject creates fresh ACLs.
        self.state.links.clear();
        self.state.policies.clear();
        self.state.rule_by_acl.clear();
        self.state.rule_by_policy.clear();
        self.state.registry.reset_refcounts_preserving_ids();
        Ok(true)
    }

    /// Deletes one recorded policy: detach everywhere,
    /// delete the policy, delete its ACL, release its
    /// group labels.
    fn delete_policy(
        &mut self,
        rule_id: &str,
        applied: &AppliedPolicy,
        indexes: &HashMap<String, u32>,
    ) -> Result<(), String> {
        for if_name in &applied.attached {
            if let Some(index) = indexes.get(if_name) {
                self.transport.attach_del(*index, applied.policy_id)?;
            }
        }
        for if_name in &applied.attached6 {
            if let Some(index) = indexes.get(if_name) {
                self.transport.attach6_del(*index, applied.policy_id)?;
            }
        }
        self.transport.policy_del(applied.policy_id)?;
        if let Some(acl_index) = applied.acl_index {
            self.transport.delete_acl(acl_index)?;
            self.state.rule_by_acl.remove(&acl_index);
        }
        self.state.rule_by_policy.remove(&applied.policy_id);
        for (_, labels) in &applied.groups {
            for name in labels {
                self.state.registry.release(name)?;
            }
        }
        self.state.policies.remove(rule_id);
        Ok(())
    }

    /// Creates one policy: its ACL first, then the
    /// policy (labels acquired per group occurrence),
    /// then its attachments.
    fn create_policy(
        &mut self,
        line: &PolicyLine,
        rules: &[AclRule],
        indexes: &HashMap<String, u32>,
    ) -> Result<(), String> {
        let acl_index = if rules.is_empty() {
            None
        } else {
            Some(self.transport.create_acl(&line.acl_tag, rules)?)
        };
        let mut groups: Vec<GroupSpec> = Vec::new();
        for (order, labels) in &line.groups {
            let mut label_ids = Vec::new();
            for name in labels {
                label_ids.push(self.state.registry.acquire(name)?);
            }
            groups.push(GroupSpec {
                order: GroupOrder::from_token(order),
                label_ids,
            });
        }
        let policy_id = self.state.alloc_policy_id();
        self.transport.policy_add(&PolicySpec {
            policy_id,
            acl_index,
            override_default_route: line.override_route,
            fallback_drop: line.fallback_drop,
            select_group_random: line.order == "load-balancing",
            class: line.class.clone(),
            groups,
        })?;
        if let Some(token) = &line.requirements {
            let over = RequirementOverride::from_token(token)?;
            self.transport
                .set_policy_quality_requirements(policy_id, over.as_ref())?;
        }
        if let Some(acl_index) = acl_index {
            self.state
                .rule_by_acl
                .insert(acl_index, line.rule_id.clone());
        }
        self.state
            .rule_by_policy
            .insert(policy_id, line.rule_id.clone());
        self.state.policies.insert(
            line.rule_id.clone(),
            AppliedPolicy {
                policy_id,
                acl_index,
                rules: rules.to_vec(),
                priority: line.priority,
                attach_wan: line.attach_wan,
                fallback_drop: line.fallback_drop,
                order: line.order.clone(),
                override_route: line.override_route,
                class: line.class.clone(),
                requirements: line.requirements.clone(),
                groups: line.groups.clone(),
                attached: Vec::new(),
                attached6: Vec::new(),
            },
        );
        self.reconcile_attach(line, indexes)
    }

    /// Brings one recorded policy's attachments to the
    /// current attach set, per family: the policy
    /// attaches on the arcs its rules' families select
    /// (see [`policy_families`]). Detaches extras,
    /// attaches the missing. An attach target that is
    /// not in the dataplane is skipped (the original
    /// ignores attach failures the same way); a detach
    /// of a vanished interface is likewise skipped.
    fn reconcile_attach(
        &mut self,
        line: &PolicyLine,
        indexes: &HashMap<String, u32>,
    ) -> Result<(), String> {
        let applied = self
            .state
            .policies
            .get(&line.rule_id)
            .ok_or_else(|| format!("multilink policy {} not recorded", line.rule_id))?
            .clone();
        let (want_v4, want_v6) = policy_families(&applied.rules);
        self.reconcile_attach_family(line, indexes, false, want_v4)?;
        self.reconcile_attach_family(line, indexes, true, want_v6)?;
        Ok(())
    }

    /// One family's half of [`MultilinkTarget::reconcile_attach`]:
    /// converges the family's recorded attach set to the
    /// current attach set when the family is wanted, and
    /// to empty when it is not (a rules change that flips
    /// a policy's family detaches the old arc).
    fn reconcile_attach_family(
        &mut self,
        line: &PolicyLine,
        indexes: &HashMap<String, u32>,
        v6: bool,
        wanted: bool,
    ) -> Result<(), String> {
        let want: Vec<String> = if wanted {
            attach_set(&self.state.interfaces, line.attach_wan)
        } else {
            Vec::new()
        };
        let applied = self
            .state
            .policies
            .get(&line.rule_id)
            .ok_or_else(|| format!("multilink policy {} not recorded", line.rule_id))?
            .clone();
        let current = if v6 {
            &applied.attached6
        } else {
            &applied.attached
        };
        for if_name in current {
            if !want.contains(if_name) {
                if let Some(index) = indexes.get(if_name) {
                    if v6 {
                        self.transport.attach6_del(*index, applied.policy_id)?;
                    } else {
                        self.transport.attach_del(*index, applied.policy_id)?;
                    }
                }
            }
        }
        let mut attached: Vec<String> = want
            .iter()
            .filter(|name| current.contains(name))
            .cloned()
            .collect();
        for if_name in &want {
            if current.contains(if_name) {
                continue;
            }
            let Some(index) = indexes.get(if_name) else {
                continue; // not in the dataplane: skipped, as the original does
            };
            if v6 {
                self.transport
                    .attach6_add(*index, applied.policy_id, line.priority)?;
            } else {
                self.transport
                    .attach_add(*index, applied.policy_id, line.priority)?;
            }
            attached.push(if_name.clone());
        }
        attached.sort();
        let record = self
            .state
            .policies
            .get_mut(&line.rule_id)
            .expect("recorded");
        if v6 {
            record.attached6 = attached;
        } else {
            record.attached = attached;
        }
        Ok(())
    }
}

/// Whether a desired policy line and a recorded policy
/// agree in every field except the classification
/// rules (which are compared separately and replaced
/// in place).
fn policy_shape_matches(line: &PolicyLine, applied: &AppliedPolicy) -> bool {
    applied.priority == line.priority
        && applied.attach_wan == line.attach_wan
        && applied.fallback_drop == line.fallback_drop
        && applied.order == line.order
        && applied.override_route == line.override_route
        && applied.class == line.class
        && applied.groups == line.groups
}

/// Parses an IP address rendered in a plan line;
/// unparseable values become `0.0.0.0` (the plan's
/// rendering is translator-generated, so this is a
/// belt-and-braces default, not an expected path).
fn parse_ip(text: &str) -> IpAddr {
    text.parse().unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// The attach families of a policy, from its
/// classification rules: `(ipv4, ipv6)`. A policy with
/// no rules matches every packet in the original's
/// model, but its attach stays IPv4-only — the
/// pre-ML-02 behaviour — until it carries a rule; a
/// rule set spanning both families attaches on both
/// arcs (the plug-in's ACL holds both, and each arc's
/// match only ever sees its own family's rules).
fn policy_families(rules: &[AclRule]) -> (bool, bool) {
    if rules.is_empty() {
        return (true, false);
    }
    (
        rules.iter().any(|r| !r.is_ipv6()),
        rules.iter().any(|r| r.is_ipv6()),
    )
}

impl PlanTarget for MultilinkTarget {
    fn interface_names(&mut self, dev_ids: &[String]) -> HashMap<String, String> {
        // The file target's naming convention is the
        // base; the agent's own records override it
        // (design 11.5).
        let mut names = self.fallback.interface_names(dev_ids);
        for dev_id in dev_ids {
            if let Some(name) = self.state.registered_names.get(dev_id) {
                names.insert(dev_id.clone(), name.clone());
            }
        }
        names
    }

    fn apply_full(&mut self, plan: &EdgePlan) -> Result<(), String> {
        self.converge(plan)?;
        self.fallback.apply_full(plan)
    }

    fn apply_delta(
        &mut self,
        _apply: &EdgePlan,
        _retract: &EdgePlan,
        resulting: &EdgePlan,
    ) -> Result<(), String> {
        // Whole-plan convergence to the resulting plan,
        // as the trait allows (and the FileTarget does).
        self.converge(resulting)?;
        self.fallback.apply_delta(_apply, _retract, resulting)
    }

    fn multilink_state(&self) -> MultilinkState {
        self.state.clone()
    }

    fn router_stats(&mut self, reset: bool) -> Result<MultilinkStats, String> {
        self.collect_stats(reset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fwabf::{LabelCounters, PolicyCounters, Requirement};

    #[test]
    fn registry_allocates_smallest_first_and_reuses_most_recently_freed() {
        let mut registry = LabelRegistry::default();
        assert_eq!(registry.acquire("gold").unwrap(), 0);
        assert_eq!(registry.acquire("silver").unwrap(), 1);
        assert_eq!(registry.acquire("gold").unwrap(), 0);
        assert_eq!(registry.refcount("gold"), 2);
        registry.release("gold").unwrap();
        assert_eq!(registry.id_of("gold"), Some(0));
        registry.release("gold").unwrap();
        assert_eq!(registry.id_of("gold"), None);
        // The just-freed ID 0 is reused before the
        // never-allocated 2.
        assert_eq!(registry.acquire("bronze").unwrap(), 0);
        assert_eq!(registry.name_of(1), Some("silver"));
        assert!(registry.release("unknown").is_err());
    }

    #[test]
    fn registry_survives_a_serde_round_trip() {
        let mut registry = LabelRegistry::default();
        registry.acquire("a").unwrap();
        registry.acquire("b").unwrap();
        registry.acquire("c").unwrap();
        registry.release("b").unwrap(); // frees 1 to the front
        let text = serde_json::to_string(&registry).unwrap();
        let mut restored: LabelRegistry = serde_json::from_str(&text).unwrap();
        assert_eq!(restored.id_of("a"), Some(0));
        assert_eq!(restored.id_of("c"), Some(2));
        // Pool order survived: 1 (just freed) comes
        // before 3 (never allocated).
        assert_eq!(restored.acquire("d").unwrap(), 1);
        assert_eq!(restored.acquire("e").unwrap(), 3);
    }

    #[test]
    fn attach_set_follows_the_categories() {
        let mut inventory = HashMap::new();
        inventory.insert("lan0".to_string(), IfKind::Lan);
        inventory.insert("bvi1".to_string(), IfKind::SwitchBvi);
        inventory.insert("loop7".to_string(), IfKind::TunnelLoopback);
        inventory.insert("app0".to_string(), IfKind::AppLan);
        inventory.insert("wan0".to_string(), IfKind::Wan);
        assert_eq!(
            attach_set(&inventory, false),
            vec!["app0", "bvi1", "lan0", "loop7"]
        );
        assert_eq!(
            attach_set(&inventory, true),
            vec!["app0", "bvi1", "lan0", "loop7", "wan0"]
        );
    }

    #[test]
    fn inventory_classifies_bvls_and_members() {
        let plan = EdgePlan {
            vpp_cli: vec![
                "set interface l2 bridge GigabitEthernet0/8/0 1".into(),
                "create loopback interface".into(),
                "set interface l2 bridge loop1 1 bvi".into(),
                "set interface l2 bridge gre0 2".into(),
                "set interface l2 bridge loop2 2 bvi".into(),
            ],
            vpp_api: vec![
                "multilink link add tunnel-3 labels hq via 10.0.0.1 if loop9".into(),
                "multilink link add pci:1 labels gold via ? if eth7".into(),
            ],
            ..Default::default()
        };
        let mut inventory = HashMap::new();
        update_inventory(&plan, &mut inventory);
        assert_eq!(inventory.get("GigabitEthernet0/8/0"), Some(&IfKind::Lan));
        assert_eq!(inventory.get("loop1"), Some(&IfKind::SwitchBvi));
        assert_eq!(inventory.get("loop2"), Some(&IfKind::TunnelLoopback));
        // Link lines classify their own interfaces.
        assert_eq!(inventory.get("loop9"), Some(&IfKind::TunnelLoopback));
        assert_eq!(inventory.get("eth7"), Some(&IfKind::Lan));
    }

    /// The plan shape of a PSK tunnel: a routing bridge
    /// (loop0 BVI + gre0, loop0 mirrored via `lcp
    /// create`) and a transport bridge (loop1 BVI +
    /// vxlan_tunnel0, no `lcp create` for loop1).
    /// IKEv2 emits identical plan lines for its two
    /// bridges, so this shape covers both modes.
    fn psk_shaped_plan() -> EdgePlan {
        EdgePlan {
            vpp_cli: vec![
                "lcp create loop0 host-if vpp1".into(),
                "set interface l2 bridge loop0 1 bvi".into(),
                "set interface l2 bridge gre0 1".into(),
                "set interface l2 bridge loop1 2 bvi".into(),
                "set interface l2 bridge vxlan_tunnel0 2".into(),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn inventory_classifies_a_psk_transport_loopback_as_a_peer_tunnel() {
        let plan = psk_shaped_plan();
        let mut inventory = HashMap::new();
        update_inventory(&plan, &mut inventory);
        assert_eq!(inventory.get("loop0"), Some(&IfKind::TunnelLoopback));
        assert_eq!(inventory.get("loop1"), Some(&IfKind::PeerTunnel));
        let set = attach_set(&inventory, false);
        assert!(set.contains(&"loop0".to_string()));
        assert!(!set.contains(&"loop1".to_string()));
    }

    #[test]
    fn inventory_classifies_an_unencrypted_tunnel_loopback_with_lcp_as_a_tunnel_loopback() {
        // Mode `none`: the single vxlan bridge's BVI is
        // the routing loopback, and it is mirrored to
        // Linux via `lcp create`.
        let plan = EdgePlan {
            vpp_cli: vec![
                "lcp create loop0 host-if vpp0".into(),
                "set interface l2 bridge loop0 1 bvi".into(),
                "set interface l2 bridge vxlan_tunnel0 1".into(),
            ],
            ..Default::default()
        };
        let mut inventory = HashMap::new();
        update_inventory(&plan, &mut inventory);
        assert_eq!(inventory.get("loop0"), Some(&IfKind::TunnelLoopback));
        assert!(attach_set(&inventory, false).contains(&"loop0".to_string()));
    }

    #[test]
    fn inventory_repairs_a_stale_switch_bvi_classification() {
        // State persisted before the peer-tunnel
        // classification existed recorded the transport
        // loopback as a switch BVI; the next converge
        // must repair it and drop it from the attach set.
        let plan = psk_shaped_plan();
        let mut inventory = HashMap::new();
        inventory.insert("loop1".to_string(), IfKind::SwitchBvi);
        assert!(attach_set(&inventory, false).contains(&"loop1".to_string()));
        update_inventory(&plan, &mut inventory);
        assert_eq!(inventory.get("loop1"), Some(&IfKind::PeerTunnel));
        assert!(!attach_set(&inventory, false).contains(&"loop1".to_string()));
    }

    #[test]
    fn inventory_classifies_physical_interfaces_by_their_plan_type() {
        // F92 (tranche 46 leg 1): a WAN interface's
        // `lcp create` line and multilink link line both
        // classified it LAN, because nothing recorded
        // the WAN category the plan's typed physical
        // records carry. A lan-rx policy therefore
        // attached on WAN ingress too, and the reply
        // (destination = the LAN host, inside the
        // classification prefix) was re-steered out the
        // WAN in a loop. The typed records are
        // authoritative and repair a stale LAN
        // classification persisted by the old code.
        use crate::edge::PlanInterface;
        let physical =
            |dev_id: &str, iface_type: &str, name: &str, kernel_owned: bool| PlanInterface {
                dev_id: dev_id.to_string(),
                iface_type: iface_type.to_string(),
                resolved_name: name.to_string(),
                kernel_owned,
            };
        let plan = EdgePlan {
            vpp_cli: vec![
                "lcp create p6-lan1 host-if lan1".into(),
                "lcp create p6-wan-a host-if wan-a".into(),
                "lcp create p6-wan-b host-if wan-b".into(),
            ],
            vpp_api: vec![
                "multilink link add pci:1 labels gold via 10.10.1.2 if p6-wan-a".into(),
                "multilink link add pci:2 labels backup via 10.10.3.2 if p6-wan-b".into(),
            ],
            physical_interfaces: vec![
                physical("pci:0", "LAN", "p6-lan1", false),
                physical("pci:1", "WAN", "p6-wan-a", false),
                physical("pci:2", "WAN", "p6-wan-b", false),
                // A kernel-owned WAN never enters VPP;
                // its kernel name must not enter the
                // inventory either.
                physical("usb:1", "WAN", "wwan0", true),
            ],
            ..Default::default()
        };
        let mut inventory = HashMap::new();
        // The stale classification the pre-F92 code
        // persisted for both WANs.
        inventory.insert("p6-wan-a".to_string(), IfKind::Lan);
        inventory.insert("p6-wan-b".to_string(), IfKind::Lan);
        update_inventory(&plan, &mut inventory);
        assert_eq!(inventory.get("p6-lan1"), Some(&IfKind::Lan));
        assert_eq!(inventory.get("p6-wan-a"), Some(&IfKind::Wan));
        assert_eq!(inventory.get("p6-wan-b"), Some(&IfKind::Wan));
        assert_eq!(inventory.get("wwan0"), None);
        // lan-rx attaches on the LAN only; wan-rx adds
        // both WANs (apply-on-wan-rx semantics).
        assert_eq!(attach_set(&inventory, false), vec!["p6-lan1"]);
        assert_eq!(
            attach_set(&inventory, true),
            vec!["p6-lan1", "p6-wan-a", "p6-wan-b"]
        );
    }

    /// A scripted transport: records every call and
    /// maintains the plugin's dump-visible state with
    /// the real plugin's semantics (dump-reconcile
    /// tests): `policy_add`/`policy_del` maintain the
    /// policy dump rows of both families (the plugin
    /// enumerates its programmed policy ID set for
    /// each), and `link_add`/`link_del` maintain the
    /// label dump rows of the link's family (a label
    /// row exists while a link carries it or it has
    /// counters; deleting the last link leaves the
    /// counters-only row, interfaces empty, as the
    /// plugin does). Tests may still stage dump rows
    /// directly (stats tests), and
    /// [`FakeTransport::simulate_vpp_restart`] empties
    /// the dump-visible state the way a VPP restart
    /// under a running agent does.
    struct FakeTransport {
        calls: Vec<String>,
        interfaces: Vec<(u32, String)>,
        policies: Vec<(u32, PolicyCounters)>,
        labels: Vec<LabelCounters>,
        policies6: Vec<(u32, PolicyCounters)>,
        labels6: Vec<LabelCounters>,
        next_acl: u32,
        fail_on: Option<String>,
        /// Plugin dump invocations (F6: a device that
        /// never used multilink must send none).
        dump_calls: usize,
        /// Whether the plugin reports as loaded (F6).
        plugin_present: bool,
    }

    impl Default for FakeTransport {
        fn default() -> Self {
            FakeTransport {
                calls: Vec::new(),
                interfaces: Vec::new(),
                policies: Vec::new(),
                labels: Vec::new(),
                policies6: Vec::new(),
                labels6: Vec::new(),
                next_acl: 0,
                fail_on: None,
                dump_calls: 0,
                plugin_present: true,
            }
        }
    }

    impl FakeTransport {
        /// Empties every dump-visible object, as a VPP
        /// restart does to the fwabf plugin while the
        /// agent (and its recorded state) keeps running.
        /// Interfaces survive (recreated by the rest of
        /// the apply before multilink converges).
        fn simulate_vpp_restart(&mut self) {
            self.policies.clear();
            self.policies6.clear();
            self.labels.clear();
            self.labels6.clear();
        }

        fn label_rows(&mut self, v6: bool) -> &mut Vec<LabelCounters> {
            if v6 {
                &mut self.labels6
            } else {
                &mut self.labels
            }
        }

        fn check(&self, what: &str) -> Result<(), crate::fwabf::FwabfError> {
            if self.fail_on.as_deref() == Some(what) {
                return Err(crate::fwabf::FwabfError::Cli(format!("boom on {what}")));
            }
            Ok(())
        }
    }

    impl FwabfTransport for FakeTransport {
        fn link_add(&mut self, link: &LinkSpec) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!(
                "link_add {:?} via {}",
                link.label_ids, link.next_hop
            ));
            self.check("link_add")?;
            let rows = self.label_rows(link.next_hop.is_ipv6());
            for label_id in &link.label_ids {
                match rows.iter_mut().find(|row| row.label_id == *label_id) {
                    Some(row) => {
                        if !row.sw_if_indexes.contains(&link.sw_if_index) {
                            row.sw_if_indexes.push(link.sw_if_index);
                        }
                    }
                    None => rows.push(LabelCounters {
                        label_id: *label_id,
                        sw_if_indexes: vec![link.sw_if_index],
                        ..Default::default()
                    }),
                }
            }
            Ok(())
        }
        fn link_del(&mut self, link: &LinkSpec) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!(
                "link_del {:?} via {}",
                link.label_ids, link.next_hop
            ));
            self.check("link_del")?;
            // The plugin keeps the label's counters after
            // its last link goes: the row stays, its
            // interface list empties.
            let rows = self.label_rows(link.next_hop.is_ipv6());
            for row in rows.iter_mut() {
                if link.label_ids.contains(&row.label_id) {
                    row.sw_if_indexes.retain(|index| *index != link.sw_if_index);
                }
            }
            Ok(())
        }
        fn policy_add(&mut self, policy: &PolicySpec) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("policy_add {}", policy.policy_id));
            self.check("policy_add")?;
            for rows in [&mut self.policies, &mut self.policies6] {
                if !rows.iter().any(|(id, _)| *id == policy.policy_id) {
                    rows.push((policy.policy_id, PolicyCounters::default()));
                }
            }
            // The plugin creates label counter rows for a
            // policy's group labels in both families.
            for group in &policy.groups {
                for label_id in &group.label_ids {
                    for v6 in [false, true] {
                        let rows = self.label_rows(v6);
                        if !rows.iter().any(|row| row.label_id == *label_id) {
                            rows.push(LabelCounters {
                                label_id: *label_id,
                                ..Default::default()
                            });
                        }
                    }
                }
            }
            Ok(())
        }
        fn policy_del(&mut self, policy_id: u32) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("policy_del {policy_id}"));
            self.check("policy_del")?;
            self.policies.retain(|(id, _)| *id != policy_id);
            self.policies6.retain(|(id, _)| *id != policy_id);
            Ok(())
        }
        fn attach_add(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
            _priority: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            self.calls
                .push(format!("attach_add {sw_if_index} {policy_id}"));
            self.check("attach_add")
        }
        fn attach_del(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            self.calls
                .push(format!("attach_del {sw_if_index} {policy_id}"));
            self.check("attach_del")
        }
        fn attach6_add(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
            _priority: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            self.calls
                .push(format!("attach6_add {sw_if_index} {policy_id}"));
            self.check("attach6_add")
        }
        fn attach6_del(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            self.calls
                .push(format!("attach6_del {sw_if_index} {policy_id}"));
            self.check("attach6_del")
        }
        fn create_acl(
            &mut self,
            tag: &str,
            _rules: &[AclRule],
        ) -> Result<u32, crate::fwabf::FwabfError> {
            self.calls.push(format!("create_acl {tag}"));
            self.check("create_acl")?;
            let index = self.next_acl;
            self.next_acl += 1;
            Ok(index)
        }
        fn replace_acl(
            &mut self,
            acl_index: u32,
            tag: &str,
            _rules: &[AclRule],
        ) -> Result<u32, crate::fwabf::FwabfError> {
            self.calls.push(format!("replace_acl {acl_index} {tag}"));
            self.check("replace_acl")?;
            Ok(acl_index)
        }
        fn delete_acl(&mut self, acl_index: u32) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("delete_acl {acl_index}"));
            self.check("delete_acl")
        }
        fn set_quality(
            &mut self,
            _sw_if_index: u32,
            _l: f64,
            _d: f64,
            _j: f64,
        ) -> Result<(), crate::fwabf::FwabfError> {
            Ok(())
        }
        fn set_quality6(
            &mut self,
            _sw_if_index: u32,
            _l: f64,
            _d: f64,
            _j: f64,
        ) -> Result<(), crate::fwabf::FwabfError> {
            Ok(())
        }
        fn set_link_state(
            &mut self,
            sw_if_index: u32,
            host_carrier_up: Option<bool>,
        ) -> Result<(), crate::fwabf::FwabfError> {
            self.calls
                .push(format!("set_link_state {sw_if_index} {host_carrier_up:?}"));
            Ok(())
        }
        fn dump_link_states(
            &mut self,
        ) -> Result<Vec<crate::fwabf::LinkStateEntry>, crate::fwabf::FwabfError> {
            Ok(Vec::new())
        }
        fn set_quality_requirements(
            &mut self,
            _class: &str,
            _req: &Requirement,
        ) -> Result<(), crate::fwabf::FwabfError> {
            Ok(())
        }
        fn set_policy_quality_requirements(
            &mut self,
            policy_id: u32,
            over: Option<&RequirementOverride>,
        ) -> Result<(), crate::fwabf::FwabfError> {
            let token = over
                .map(|over| over.to_token())
                .unwrap_or_else(|| "-".into());
            self.calls
                .push(format!("set_policy_requirements {policy_id} {token}"));
            self.check("set_policy_requirements")
        }
        fn dump_policies(
            &mut self,
        ) -> Result<Vec<(u32, PolicyCounters)>, crate::fwabf::FwabfError> {
            self.dump_calls += 1;
            Ok(self.policies.clone())
        }
        fn dump_labels(&mut self) -> Result<Vec<LabelCounters>, crate::fwabf::FwabfError> {
            self.dump_calls += 1;
            Ok(self.labels.clone())
        }
        fn reset_policy_stats(&mut self, policy_id: u32) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("reset_policy {policy_id}"));
            Ok(())
        }
        fn reset_label_stats(&mut self, label_id: u8) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("reset_label {label_id}"));
            Ok(())
        }
        fn dump_policies6(
            &mut self,
        ) -> Result<Vec<(u32, PolicyCounters)>, crate::fwabf::FwabfError> {
            self.dump_calls += 1;
            Ok(self.policies6.clone())
        }
        fn dump_labels6(&mut self) -> Result<Vec<LabelCounters>, crate::fwabf::FwabfError> {
            self.dump_calls += 1;
            Ok(self.labels6.clone())
        }
        fn reset_policy_stats6(&mut self, policy_id: u32) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("reset_policy6 {policy_id}"));
            Ok(())
        }
        fn reset_label_stats6(&mut self, label_id: u8) -> Result<(), crate::fwabf::FwabfError> {
            self.calls.push(format!("reset_label6 {label_id}"));
            Ok(())
        }
        fn interfaces(&mut self) -> Result<Vec<(u32, String)>, crate::fwabf::FwabfError> {
            Ok(self.interfaces.clone())
        }
        fn plugin_present(&mut self) -> Result<bool, crate::fwabf::FwabfError> {
            Ok(self.plugin_present)
        }
    }

    /// A `FakeTransport` behind a shared handle, so a
    /// test can inspect the calls and stage the dumps
    /// after the target took ownership.
    #[derive(Clone, Default)]
    struct SharedTransport(std::sync::Arc<std::sync::Mutex<FakeTransport>>);

    impl SharedTransport {
        fn calls(&self) -> Vec<String> {
            self.0.lock().unwrap().calls.clone()
        }
    }

    macro_rules! delegate {
        ($self:ident, $method:ident, $($arg:ident),*) => {
            $self.0.lock().unwrap().$method($($arg),*)
        };
    }

    impl FwabfTransport for SharedTransport {
        fn link_add(&mut self, link: &LinkSpec) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, link_add, link)
        }
        fn link_del(&mut self, link: &LinkSpec) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, link_del, link)
        }
        fn policy_add(&mut self, policy: &PolicySpec) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, policy_add, policy)
        }
        fn policy_del(&mut self, policy_id: u32) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, policy_del, policy_id)
        }
        fn attach_add(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
            priority: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, attach_add, sw_if_index, policy_id, priority)
        }
        fn attach_del(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, attach_del, sw_if_index, policy_id)
        }
        fn attach6_add(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
            priority: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, attach6_add, sw_if_index, policy_id, priority)
        }
        fn attach6_del(
            &mut self,
            sw_if_index: u32,
            policy_id: u32,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, attach6_del, sw_if_index, policy_id)
        }
        fn create_acl(
            &mut self,
            tag: &str,
            rules: &[AclRule],
        ) -> Result<u32, crate::fwabf::FwabfError> {
            delegate!(self, create_acl, tag, rules)
        }
        fn replace_acl(
            &mut self,
            acl_index: u32,
            tag: &str,
            rules: &[AclRule],
        ) -> Result<u32, crate::fwabf::FwabfError> {
            delegate!(self, replace_acl, acl_index, tag, rules)
        }
        fn delete_acl(&mut self, acl_index: u32) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, delete_acl, acl_index)
        }
        fn set_quality(
            &mut self,
            sw_if_index: u32,
            l: f64,
            d: f64,
            j: f64,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, set_quality, sw_if_index, l, d, j)
        }
        fn set_quality6(
            &mut self,
            sw_if_index: u32,
            l: f64,
            d: f64,
            j: f64,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, set_quality6, sw_if_index, l, d, j)
        }
        fn set_link_state(
            &mut self,
            sw_if_index: u32,
            host_carrier_up: Option<bool>,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, set_link_state, sw_if_index, host_carrier_up)
        }
        fn dump_link_states(
            &mut self,
        ) -> Result<Vec<crate::fwabf::LinkStateEntry>, crate::fwabf::FwabfError> {
            delegate!(self, dump_link_states,)
        }
        fn set_quality_requirements(
            &mut self,
            class: &str,
            req: &Requirement,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, set_quality_requirements, class, req)
        }
        fn set_policy_quality_requirements(
            &mut self,
            policy_id: u32,
            over: Option<&RequirementOverride>,
        ) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, set_policy_quality_requirements, policy_id, over)
        }
        fn dump_policies(
            &mut self,
        ) -> Result<Vec<(u32, PolicyCounters)>, crate::fwabf::FwabfError> {
            delegate!(self, dump_policies,)
        }
        fn dump_labels(&mut self) -> Result<Vec<LabelCounters>, crate::fwabf::FwabfError> {
            delegate!(self, dump_labels,)
        }
        fn reset_policy_stats(&mut self, policy_id: u32) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, reset_policy_stats, policy_id)
        }
        fn reset_label_stats(&mut self, label_id: u8) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, reset_label_stats, label_id)
        }
        fn dump_policies6(
            &mut self,
        ) -> Result<Vec<(u32, PolicyCounters)>, crate::fwabf::FwabfError> {
            delegate!(self, dump_policies6,)
        }
        fn dump_labels6(&mut self) -> Result<Vec<LabelCounters>, crate::fwabf::FwabfError> {
            delegate!(self, dump_labels6,)
        }
        fn reset_policy_stats6(&mut self, policy_id: u32) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, reset_policy_stats6, policy_id)
        }
        fn reset_label_stats6(&mut self, label_id: u8) -> Result<(), crate::fwabf::FwabfError> {
            delegate!(self, reset_label_stats6, label_id)
        }
        fn interfaces(&mut self) -> Result<Vec<(u32, String)>, crate::fwabf::FwabfError> {
            delegate!(self, interfaces,)
        }
        fn plugin_present(&mut self) -> Result<bool, crate::fwabf::FwabfError> {
            delegate!(self, plugin_present,)
        }
    }

    fn plan_with(vpp_api: Vec<&str>, vpp_cli: Vec<&str>) -> EdgePlan {
        EdgePlan {
            vpp_api: vpp_api.into_iter().map(str::to_string).collect(),
            vpp_cli: vpp_cli.into_iter().map(str::to_string).collect(),
            ..Default::default()
        }
    }

    const POLICY_LINE: &str = "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order priority attach lan-rx override-default-route false class default groups priority:gold,hq";
    const ACL_LINE: &str = "acl ml-r1 permit src any sport any dst 8.8.8.8/32 proto any dport any";
    const LINK_LINE: &str = "multilink link add pci:1 labels gold via ? if loop1";

    fn target(transport: SharedTransport) -> (tempfile::TempDir, MultilinkTarget) {
        let dir = tempfile::tempdir().unwrap();
        let target =
            MultilinkTarget::new(Box::new(transport), dir.path(), MultilinkState::default())
                .unwrap();
        (dir, target)
    }

    #[test]
    fn plugin_is_untouched_without_multilink_state() {
        // F6: no desired and no recorded multilink
        // state means no plugin message at all — not
        // from convergence, not from stats collection —
        // so a VPP without reflexion_fwabf_plugin.so
        // loaded applies and reports cleanly. Desired
        // or recorded state is what makes the plugin
        // required (the preflight's input).
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().plugin_present = false;
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);

        let empty = plan_with(vec![], vec![]);
        assert!(!target.needs_plugin(&empty));
        assert!(!target.plugin_present().unwrap());
        target.converge_plan(&empty).unwrap();
        let stats = target.collect_stats(true).unwrap();
        assert!(stats.rules.is_empty() && stats.labels.is_empty());
        assert!(shared.calls().is_empty(), "{:?}", shared.calls());
        assert_eq!(shared.0.lock().unwrap().dump_calls, 0);

        // A desired link requires the plugin.
        let with_link = plan_with(vec![LINK_LINE], vec![]);
        assert!(target.needs_plugin(&with_link));

        // Once programmed, recorded state alone keeps
        // the requirement (retraction and stats are
        // plugin operations).
        shared.0.lock().unwrap().plugin_present = true;
        target.converge_plan(&with_link).unwrap();
        assert!(target.needs_plugin(&empty));
        let dumps_before = shared.0.lock().unwrap().dump_calls;
        target.collect_stats(false).unwrap();
        assert!(shared.0.lock().unwrap().dump_calls > dumps_before);
    }

    #[test]
    fn converge_programs_links_policies_and_attachments() {
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let plan = plan_with(
            vec![LINK_LINE, ACL_LINE, POLICY_LINE],
            vec!["lcp create loop1 host-if lan"],
        );
        target.apply_full(&plan).unwrap();
        let state = target.state();
        // gold is on the link and in the policy group:
        // two references. hq is group-only: one.
        assert_eq!(state.registry.refcount("gold"), 2);
        assert_eq!(state.registry.refcount("hq"), 1);
        let policy = &state.policies["r1"];
        assert_eq!(policy.policy_id, 1);
        assert_eq!(policy.acl_index, Some(0));
        assert_eq!(policy.attached, vec!["loop1".to_string()]);
        assert_eq!(state.rule_by_acl.get(&0), Some(&"r1".to_string()));
        assert_eq!(state.rule_by_policy.get(&1), Some(&"r1".to_string()));
        // Converging the same plan again makes no
        // mutating transport calls.
        let calls_before = shared.calls().len();
        target.apply_full(&plan).unwrap();
        let new_calls = &shared.calls()[calls_before..];
        assert!(
            new_calls
                .iter()
                .all(|call| !call.contains("add") && !call.contains("del")),
            "unexpected calls: {new_calls:?}"
        );
    }

    #[test]
    fn converge_attaches_a_lan_rx_policy_on_the_lan_only() {
        // F92 at the transport surface: the tranche 46
        // shape (one LAN, two labelled WANs, a lan-rx
        // policy) must attach on the LAN index only --
        // before the fix both WAN indexes were attached
        // too, which is what re-steered the reply. The
        // wan-rx form of the same policy attaches on
        // all three (apply-on-wan-rx), and switching
        // back detaches the WANs.
        use crate::edge::PlanInterface;
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![
            (1, "p6-lan1".into()),
            (2, "p6-wan-a".into()),
            (3, "p6-wan-b".into()),
        ];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let physical = |dev_id: &str, iface_type: &str, name: &str| PlanInterface {
            dev_id: dev_id.to_string(),
            iface_type: iface_type.to_string(),
            resolved_name: name.to_string(),
            kernel_owned: false,
        };
        let plan = |attach: &str| {
            let mut plan = plan_with(
                vec![
                    "multilink link add pci:1 labels gold via 10.10.1.2 if p6-wan-a",
                    "multilink link add pci:2 labels backup via 10.10.3.2 if p6-wan-b",
                    "acl ml-r1 permit src any sport any dst 0.0.0.0/0 proto any dport any",
                    &format!(
                        "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order priority attach {attach} override-default-route true class default groups priority:gold,backup"
                    ),
                ],
                vec![
                    "lcp create p6-lan1 host-if lan1",
                    "lcp create p6-wan-a host-if wan-a",
                    "lcp create p6-wan-b host-if wan-b",
                ],
            );
            plan.physical_interfaces = vec![
                physical("pci:0", "LAN", "p6-lan1"),
                physical("pci:1", "WAN", "p6-wan-a"),
                physical("pci:2", "WAN", "p6-wan-b"),
            ];
            plan
        };
        target.apply_full(&plan("lan-rx")).unwrap();
        assert_eq!(
            target.state().policies["r1"].attached,
            vec!["p6-lan1".to_string()]
        );
        let calls = shared.calls();
        assert!(calls.contains(&"attach_add 1 1".to_string()), "{calls:?}");
        assert!(
            !calls
                .iter()
                .any(|c| c == "attach_add 2 1" || c == "attach_add 3 1"),
            "{calls:?}"
        );
        // apply-on-wan-rx: the WANs join the attach set.
        target.apply_full(&plan("wan-rx")).unwrap();
        assert_eq!(
            target.state().policies["r1"].attached,
            vec![
                "p6-lan1".to_string(),
                "p6-wan-a".to_string(),
                "p6-wan-b".to_string()
            ]
        );
        // And back: the WAN attachments detach (the
        // attach-mode change recreates the policy under
        // a fresh ID, detaching the old one's WAN
        // attachments first).
        let before = shared.calls().len();
        target.apply_full(&plan("lan-rx")).unwrap();
        assert_eq!(
            target.state().policies["r1"].attached,
            vec!["p6-lan1".to_string()]
        );
        let new_calls = &shared.calls()[before..];
        assert!(
            new_calls.iter().any(|c| c.starts_with("attach_del 2 ")),
            "{new_calls:?}"
        );
        assert!(
            new_calls.iter().any(|c| c.starts_with("attach_del 3 ")),
            "{new_calls:?}"
        );
        assert!(
            !new_calls
                .iter()
                .any(|c| c.starts_with("attach_add 2 ") || c.starts_with("attach_add 3 ")),
            "{new_calls:?}"
        );
    }

    #[test]
    fn converge_dual_stack_links_and_retracts_only_the_v6_link() {
        // F57: {dev_id} and {dev_id}#v6 links share the
        // label and interface; applying twice is a
        // no-op, and removing gateway6 (the #v6 line)
        // deletes only the v6 link.
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let dual = plan_with(
            vec![
                "multilink link add pci:1 labels gold via 203.0.113.1 if loop1",
                "multilink link add pci:1#v6 labels gold via fe80::1 if loop1",
                ACL_LINE,
                POLICY_LINE,
            ],
            vec!["lcp create loop1 host-if lan"],
        );
        target.apply_full(&dual).unwrap();
        let state = target.state();
        assert!(state.links.contains_key("pci:1"));
        assert!(state.links.contains_key("pci:1#v6"));
        assert_eq!(state.registry.refcount("gold"), 3);
        let calls = shared.calls();
        assert!(
            calls
                .iter()
                .any(|c| c.contains("link_add") && c.contains("203.0.113.1")),
            "{calls:?}"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.contains("link_add") && c.contains("fe80::1")),
            "{calls:?}"
        );
        // Idempotent.
        let before = shared.calls().len();
        target.apply_full(&dual).unwrap();
        let new_calls = &shared.calls()[before..];
        assert!(
            new_calls
                .iter()
                .all(|call| !call.contains("add") && !call.contains("del")),
            "{new_calls:?}"
        );
        // gateway6 removed: only the v6 link retracts.
        let v4_only = plan_with(
            vec![
                "multilink link add pci:1 labels gold via 203.0.113.1 if loop1",
                ACL_LINE,
                POLICY_LINE,
            ],
            vec!["lcp create loop1 host-if lan"],
        );
        let before = shared.calls().len();
        target.apply_full(&v4_only).unwrap();
        let new_calls = &shared.calls()[before..];
        assert_eq!(
            new_calls
                .iter()
                .filter(|c| c.contains("link_del"))
                .collect::<Vec<_>>()
                .len(),
            1,
            "{new_calls:?}"
        );
        assert!(new_calls
            .iter()
            .any(|c| c.contains("link_del") && c.contains("fe80::1")));
        assert!(!new_calls.iter().any(|c| c.contains("203.0.113.1")));
        let state = target.state();
        assert!(state.links.contains_key("pci:1"));
        assert!(!state.links.contains_key("pci:1#v6"));
        assert_eq!(state.registry.refcount("gold"), 2);
    }

    #[test]
    fn converge_programs_updates_and_clears_the_requirement_override_in_place() {
        // ML-03: the override is programmed after policy
        // creation, an override-only change updates it in
        // place (same policy ID, no delete/recreate), and
        // removing it clears it.
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let line = |requirements: &str| format!("{POLICY_LINE} requirements {requirements}");
        let plan = |requirements: &str| {
            plan_with(
                vec![LINK_LINE, ACL_LINE, &line(requirements)],
                vec!["lcp create loop1 host-if lan"],
            )
        };
        target.apply_full(&plan("loss=20,metric=delay")).unwrap();
        assert_eq!(
            target.state().policies["r1"].requirements.as_deref(),
            Some("loss=20,metric=delay")
        );
        assert!(
            shared
                .calls()
                .contains(&"set_policy_requirements 1 loss=20,metric=delay".to_string()),
            "{:?}",
            shared.calls()
        );
        // Override-only change: in place, no policy
        // delete/recreate.
        let before = shared.calls().len();
        target.apply_full(&plan("rtt=120")).unwrap();
        let calls = &shared.calls()[before..];
        assert_eq!(calls, ["set_policy_requirements 1 rtt=120"], "{calls:?}");
        assert_eq!(target.state().policies["r1"].policy_id, 1);
        // Clearing: the `-` token clears in place.
        let before = shared.calls().len();
        target.apply_full(&plan("-")).unwrap();
        let calls = &shared.calls()[before..];
        assert_eq!(calls, ["set_policy_requirements 1 -"], "{calls:?}");
        assert_eq!(target.state().policies["r1"].requirements, None);
        // The pre-extension line form (no requirements
        // pair) converges as no override, with no calls.
        let before = shared.calls().len();
        target
            .apply_full(&plan_with(
                vec![LINK_LINE, ACL_LINE, POLICY_LINE],
                vec!["lcp create loop1 host-if lan"],
            ))
            .unwrap();
        assert_eq!(shared.calls().len(), before, "{:?}", shared.calls());
    }

    const POLICY_LINE6: &str = "multilink policy rule r6 priority 10 acl ml-r6 fallback by-destination order priority attach lan-rx override-default-route false class default groups priority:gold,hq";
    const ACL_LINE6: &str =
        "acl ml-r6 permit src any sport any dst 2001:db8::/32 proto any dport any";
    const LINK_LINE6: &str = "multilink link add pci:1 labels gold via 2001:db8::1 if loop1";

    #[test]
    fn converge_attaches_ipv6_policies_on_the_ip6_arc_only() {
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let plan = plan_with(
            vec![LINK_LINE6, ACL_LINE6, POLICY_LINE6],
            vec!["lcp create loop1 host-if lan"],
        );
        target.apply_full(&plan).unwrap();
        let state = target.state();
        let policy = &state.policies["r6"];
        assert!(policy.attached.is_empty());
        assert_eq!(policy.attached6, vec!["loop1".to_string()]);
        let calls = shared.calls();
        assert!(
            calls.iter().any(|c| c == "attach6_add 2 1"),
            "calls: {calls:?}"
        );
        assert!(
            !calls.iter().any(|c| c.starts_with("attach_add")),
            "calls: {calls:?}"
        );
        // Deleting the plan detaches the ip6 arc too.
        target.apply_full(&EdgePlan::default()).unwrap();
        let calls = shared.calls();
        assert!(
            calls.iter().any(|c| c == "attach6_del 2 1"),
            "calls: {calls:?}"
        );
        assert!(target.state().policies.is_empty());
    }

    #[test]
    fn converge_moves_the_attach_when_the_rules_change_family() {
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let cli = vec!["lcp create loop1 host-if lan"];
        target
            .apply_full(&plan_with(
                vec![LINK_LINE, ACL_LINE, POLICY_LINE],
                cli.clone(),
            ))
            .unwrap();
        assert_eq!(
            target.state().policies["r1"].attached,
            vec!["loop1".to_string()]
        );
        // The same rule, now classifying an IPv6 prefix:
        // the ACL is replaced in place and the attach
        // moves to the ip6 arc.
        let acl6 = "acl ml-r1 permit src any sport any dst 2001:db8::/32 proto any dport any";
        target
            .apply_full(&plan_with(vec![LINK_LINE, acl6, POLICY_LINE], cli))
            .unwrap();
        let policy = &target.state().policies["r1"];
        assert!(policy.attached.is_empty());
        assert_eq!(policy.attached6, vec!["loop1".to_string()]);
        let calls = shared.calls();
        assert!(
            calls.iter().any(|c| c.starts_with("replace_acl")),
            "calls: {calls:?}"
        );
        assert!(
            calls.iter().any(|c| c == "attach_del 2 1"),
            "calls: {calls:?}"
        );
        assert!(
            calls.iter().any(|c| c == "attach6_add 2 1"),
            "calls: {calls:?}"
        );
    }

    #[test]
    fn converge_deletes_what_vanished_and_releases_labels() {
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let (_dir, mut target) = target(transport);
        let plan = plan_with(
            vec![LINK_LINE, ACL_LINE, POLICY_LINE],
            vec!["lcp create loop1 host-if lan"],
        );
        target.apply_full(&plan).unwrap();
        target.apply_full(&EdgePlan::default()).unwrap();
        let state = target.state();
        assert!(state.policies.is_empty());
        assert!(state.links.is_empty());
        assert_eq!(state.registry.refcount("gold"), 0);
        assert_eq!(state.registry.id_of("gold"), None);
        assert!(state.rule_by_acl.is_empty());
    }

    #[test]
    fn rules_only_change_replaces_the_acl_in_place() {
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(2, "loop1".into())];
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let plan = plan_with(vec![ACL_LINE, POLICY_LINE], vec![]);
        target.apply_full(&plan).unwrap();
        let changed_acl = "acl ml-r1 permit src any sport any dst 9.9.9.9/32 proto any dport any";
        let plan2 = plan_with(vec![changed_acl, POLICY_LINE], vec![]);
        target.apply_full(&plan2).unwrap();
        let state = target.state();
        // Same policy ID, same ACL index, new rules.
        assert_eq!(state.policies["r1"].policy_id, 1);
        assert_eq!(state.policies["r1"].acl_index, Some(0));
        assert_eq!(
            state.policies["r1"].rules[0].dst,
            (std::net::IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)), 32)
        );
        assert!(
            shared
                .calls()
                .iter()
                .any(|call| call == "replace_acl 0 ml-r1"),
            "calls: {:?}",
            shared.calls()
        );
    }

    #[test]
    fn stats_map_back_to_management_ids() {
        let transport = SharedTransport::default();
        {
            let mut fake = transport.0.lock().unwrap();
            fake.interfaces = vec![(2, "loop1".into())];
            fake.policies = vec![(
                1,
                PolicyCounters {
                    matched: 5,
                    applied: 4,
                    dropped: 1,
                    fallback: 0,
                },
            )];
        }
        let shared = transport.clone();
        let (_dir, mut target) = target(transport);
        let plan = plan_with(vec![ACL_LINE, POLICY_LINE], vec![]);
        target.apply_full(&plan).unwrap();
        // gold's ID was allocated first (0). Label 99 is
        // not the registry's and must be skipped; a
        // label with no interfaces is skipped too.
        let gold_id = target.state().registry.id_of("gold").unwrap();
        shared.0.lock().unwrap().labels = vec![
            LabelCounters {
                label_id: gold_id,
                sw_if_indexes: vec![2],
                hits: 7,
                misses: 1,
                enforced_hits: 0,
                enforced_misses: 0,
            },
            LabelCounters {
                label_id: 99,
                sw_if_indexes: vec![2],
                hits: 3,
                ..Default::default()
            },
        ];
        let stats = target.collect_stats(false).unwrap();
        assert_eq!(stats.rules["r1"].matched, 5);
        assert_eq!(stats.rules["r1"].applied, 4);
        assert_eq!(stats.labels["gold"].hits, 7);
        assert_eq!(stats.labels.len(), 1);
        // Reset runs before the dump and covers the
        // recorded policy and labels.
        let stats = target.collect_stats(true).unwrap();
        assert_eq!(stats.rules["r1"].matched, 5);
        let calls = shared.calls();
        let reset_at = calls.iter().position(|c| c == "reset_policy 1").unwrap();
        assert!(calls[..reset_at].iter().all(|c| !c.starts_with("reset_")));
    }
    fn ml_plan() -> EdgePlan {
        plan_with(
            vec![LINK_LINE, ACL_LINE, POLICY_LINE],
            vec!["lcp create loop1 host-if lan"],
        )
    }

    fn ml_target() -> (SharedTransport, tempfile::TempDir, MultilinkTarget) {
        let transport = SharedTransport::default();
        transport.0.lock().unwrap().interfaces = vec![(1, "loop0".into()), (2, "loop1".into())];
        let shared = transport.clone();
        let (dir, target) = target(transport);
        (shared, dir, target)
    }

    #[test]
    fn dump_reconcile_reinjects_after_a_vpp_restart() {
        // The high-severity shape: VPP restarts under a
        // running agent, the fwabf plugin comes back
        // empty, and the recorded state still claims the
        // link and policy. The next apply of the SAME
        // plan must re-inject in full instead of diffing
        // against the record and reporting success.
        let (shared, _dir, mut target) = ml_target();
        let plan = ml_plan();
        target.apply_full(&plan).unwrap();
        let gold_id = target.state().registry.id_of("gold").unwrap();
        assert_eq!(target.state().policies["r1"].policy_id, 1);

        shared.0.lock().unwrap().simulate_vpp_restart();
        let before = shared.calls().len();
        target.apply_full(&plan).unwrap();
        let calls = &shared.calls()[before..];
        // Full re-inject: link, fresh ACL, policy under a
        // FRESH policy ID (the monotonic counter is never
        // rewound), attachment.
        assert!(calls.iter().any(|c| c.starts_with("link_add")), "{calls:?}");
        assert!(
            calls.iter().any(|c| c.starts_with("create_acl")),
            "{calls:?}"
        );
        assert!(calls.contains(&"policy_add 2".to_string()), "{calls:?}");
        assert!(calls.contains(&"attach_add 2 2".to_string()), "{calls:?}");
        // No delete of the vanished objects is attempted.
        assert!(!calls.iter().any(|c| c.contains("_del")), "{calls:?}");
        let state = target.state();
        assert_eq!(state.policies["r1"].policy_id, 2);
        assert_eq!(state.policies["r1"].attached, vec!["loop1".to_string()]);
        // Label IDs are stable across the re-inject and
        // the reference counts are rebuilt, not doubled.
        assert_eq!(state.registry.id_of("gold"), Some(gold_id));
        assert_eq!(state.registry.refcount("gold"), 2);
        assert_eq!(state.registry.refcount("hq"), 1);
        assert_eq!(state.rule_by_policy.get(&2), Some(&"r1".to_string()));
        assert!(!state.rule_by_policy.contains_key(&1));
        // And the apply after that is a no-op again: the
        // dump now matches the record.
        let before = shared.calls().len();
        target.apply_full(&plan).unwrap();
        assert_eq!(shared.calls().len(), before, "{:?}", shared.calls());
    }

    #[test]
    fn dump_reconcile_is_idempotent_when_the_dump_matches() {
        let (shared, _dir, mut target) = ml_target();
        let plan = ml_plan();
        target.apply_full(&plan).unwrap();
        let before = shared.calls().len();
        let dumps_before = shared.0.lock().unwrap().dump_calls;
        target.apply_full(&plan).unwrap();
        // The pre-check dumps, but issues no mutating
        // call and keeps the recorded IDs.
        assert!(shared.0.lock().unwrap().dump_calls > dumps_before);
        assert_eq!(shared.calls().len(), before, "{:?}", shared.calls());
        assert_eq!(target.state().policies["r1"].policy_id, 1);
    }

    #[test]
    fn dump_reconcile_handles_partial_loss() {
        // Policy present, link gone (partial plugin
        // state): mismatch, the surviving policy is torn
        // down, and the desired state is re-injected.
        let (shared, _dir, mut target) = ml_target();
        let plan = ml_plan();
        target.apply_full(&plan).unwrap();
        shared.0.lock().unwrap().labels.clear();
        shared.0.lock().unwrap().labels6.clear();
        let before = shared.calls().len();
        target.apply_full(&plan).unwrap();
        let calls = &shared.calls()[before..];
        assert!(calls.contains(&"policy_del 1".to_string()), "{calls:?}");
        assert!(calls.contains(&"policy_add 2".to_string()), "{calls:?}");
        assert!(calls.iter().any(|c| c.starts_with("link_add")), "{calls:?}");
        assert_eq!(target.state().policies["r1"].policy_id, 2);

        // Link present, policy gone: the surviving link
        // is deleted explicitly before the re-inject, so
        // no stale link is left steering.
        let (shared, _dir, mut target) = ml_target();
        target.apply_full(&plan).unwrap();
        shared.0.lock().unwrap().policies.clear();
        shared.0.lock().unwrap().policies6.clear();
        let before = shared.calls().len();
        target.apply_full(&plan).unwrap();
        let calls = &shared.calls()[before..];
        assert!(calls.iter().any(|c| c.starts_with("link_del")), "{calls:?}");
        assert!(calls.contains(&"policy_add 2".to_string()), "{calls:?}");
        assert_eq!(target.state().registry.refcount("gold"), 2);
    }

    #[test]
    fn dump_reconcile_removes_unrecorded_plugin_objects() {
        // An unrecorded policy in the dump (agent state
        // lost, plugin kept its objects, or a stale
        // survivor): mismatch, it is deleted, and the
        // desired state is re-injected under a fresh ID
        // that cannot collide with it.
        let (shared, _dir, mut target) = ml_target();
        let plan = ml_plan();
        target.apply_full(&plan).unwrap();
        shared
            .0
            .lock()
            .unwrap()
            .policies
            .push((99, PolicyCounters::default()));
        let before = shared.calls().len();
        target.apply_full(&plan).unwrap();
        let calls = &shared.calls()[before..];
        assert!(calls.contains(&"policy_del 99".to_string()), "{calls:?}");
        assert!(calls.contains(&"policy_del 1".to_string()), "{calls:?}");
        assert!(calls.contains(&"policy_add 2".to_string()), "{calls:?}");
        assert!(
            !shared
                .0
                .lock()
                .unwrap()
                .policies
                .iter()
                .any(|(id, _)| *id == 99),
            "unrecorded policy survived"
        );
    }

    #[test]
    fn dump_reconcile_retracts_cleanly_after_a_vpp_restart() {
        // Desired state empty, record non-empty, plugin
        // empty: convergence succeeds by invalidation,
        // without deleting objects that do not exist,
        // and every label allocation is pruned.
        let (shared, _dir, mut target) = ml_target();
        target.apply_full(&ml_plan()).unwrap();
        shared.0.lock().unwrap().simulate_vpp_restart();
        let before = shared.calls().len();
        target.apply_full(&EdgePlan::default()).unwrap();
        let calls = &shared.calls()[before..];
        assert!(calls.is_empty(), "{calls:?}");
        let state = target.state();
        assert!(state.links.is_empty() && state.policies.is_empty());
        assert!(
            state.registry.names().is_empty(),
            "{:?}",
            state.registry.names()
        );
        assert!(state.rule_by_acl.is_empty() && state.rule_by_policy.is_empty());
        // The policy-ID counter is not rewound even by a
        // full retraction.
        assert_eq!(state.next_policy_id, 2);
    }

    #[test]
    fn dump_reconcile_prunes_labels_the_reinject_drops() {
        // After a restart the plan also changed: the
        // re-injected state no longer uses `hq`, whose
        // allocation is pruned (not leaked at refcount
        // zero), while `gold` keeps its ID.
        let (shared, _dir, mut target) = ml_target();
        target.apply_full(&ml_plan()).unwrap();
        let gold_id = target.state().registry.id_of("gold").unwrap();
        let hq_id = target.state().registry.id_of("hq").unwrap();
        shared.0.lock().unwrap().simulate_vpp_restart();
        let policy = "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination order priority attach lan-rx override-default-route false class default groups priority:gold";
        target
            .apply_full(&plan_with(
                vec![LINK_LINE, ACL_LINE, policy],
                vec!["lcp create loop1 host-if lan"],
            ))
            .unwrap();
        let state = target.state();
        assert_eq!(state.registry.id_of("gold"), Some(gold_id));
        assert_eq!(state.registry.id_of("hq"), None);
        // The freed ID is the next one reused.
        let mut registry = state.registry.clone();
        assert_eq!(registry.acquire("bronze").unwrap(), hq_id);
    }
}
