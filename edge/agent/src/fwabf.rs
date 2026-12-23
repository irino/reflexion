// SPDX-License-Identifier: AGPL-3.0-or-later
//! The multilink (fwabf) transport: the operations the
//! multilink target needs from the dataplane, behind a
//! trait so the wire mechanism can change (design
//! section 5.3).
//!
//! Two implementations:
//!
//! - [`ApiTransport`] — the design's main path: the
//!   plug-in's binary API over the API socket, via
//!   [`crate::vppapi`]. Verified live against VPP 27.02
//!   (D5): every message below round-trips. The ML-02
//!   IPv6 extension messages (`fwabf_link6_add_del`,
//!   `fwabf_attach6_add_del`, the policy6/label6 dumps
//!   and resets) round-trip on both pinned trees (D6,
//!   patch 68); links and attaches dispatch on the
//!   next hop's family.
//! - [`CliTransport`] — the bring-up path: the plug-in's
//!   `fwabf` CLI through `vppctl`. The ACL operations are
//!   the exception: this VPP build's acl plug-in has no
//!   ACL-creation CLI at all, and the fwabf CLI has no
//!   stats-reset commands, so those operations return a
//!   precise error on this transport (policies without a
//!   classification ACL work fully over the CLI).
//!
//! Wire layouts the API transport must honour (measured,
//! D5): the plug-in's api-gen renders `string class[64]`
//! as a fixed 64-byte NUL-padded field — *not* a
//! length-prefixed `vl_api_string_t` — and the acl
//! plug-in's `acl_add_replace` tag is likewise a fixed
//! `u8[64]`. Messages must be sent at exactly the
//! generated size: the vendored api-gen's dispatch casts
//! the received buffer to the message struct before any
//! length validation, so an undersized message is not
//! merely rejected (see the design doc, section 5.3).

use crate::vppapi::{BeReader, BeWriter, CallIntent, VppApiClient, VppApiError};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::process::Command;

/// How the labels within one policy group are tried
/// (mirrors ml-core's `GroupOrder` and the plug-in's
/// `fwabf_group_order` enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupOrder {
    /// First usable label wins.
    Priority,
    /// Labels are load-balanced.
    LoadBalancing,
    /// Labels are chosen by measured link quality.
    LinkQuality,
}

impl GroupOrder {
    /// The plan-line / request token for this order.
    pub fn token(&self) -> &'static str {
        match self {
            GroupOrder::Priority => "priority",
            GroupOrder::LoadBalancing => "load-balancing",
            GroupOrder::LinkQuality => "link-quality",
        }
    }

    /// Parses a plan-line order token (unknown tokens
    /// fall back to priority, as the translator does).
    pub fn from_token(token: &str) -> Self {
        match token {
            "load-balancing" | "load-balance" => GroupOrder::LoadBalancing,
            "link-quality" => GroupOrder::LinkQuality,
            _ => GroupOrder::Priority,
        }
    }

    /// The `fwabf_group_order` wire value.
    fn wire(&self) -> u32 {
        match self {
            GroupOrder::Priority => 0,
            GroupOrder::LoadBalancing => 1,
            GroupOrder::LinkQuality => 2,
        }
    }

    /// The fwabf CLI group-order suffix (`random` /
    /// `quality`; priority is spelled by its absence).
    fn cli_suffix(&self) -> Option<&'static str> {
        match self {
            GroupOrder::Priority => None,
            GroupOrder::LoadBalancing => Some("random"),
            GroupOrder::LinkQuality => Some("quality"),
        }
    }
}

/// The metric a class profile ranks best-effort links by
/// (mirrors ml-core's `Metric`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Metric {
    /// Packet loss, percent.
    Loss,
    /// Round-trip delay, milliseconds.
    Delay,
    /// Jitter, milliseconds.
    Jitter,
}

impl Metric {
    fn wire(&self) -> u32 {
        match self {
            Metric::Loss => 0,
            Metric::Delay => 1,
            Metric::Jitter => 2,
        }
    }

    fn cli_token(&self) -> &'static str {
        match self {
            Metric::Loss => "loss",
            Metric::Delay => "delay",
            Metric::Jitter => "jitter",
        }
    }
}

/// One class profile of the quality-requirement table
/// (design section 9): ceilings per metric; a `None`
/// ceiling does not bind.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Requirement {
    /// RTT ceiling, milliseconds.
    pub max_delay_ms: Option<f64>,
    /// Loss ceiling, percent.
    pub max_loss_pct: Option<f64>,
    /// Jitter ceiling, milliseconds.
    pub max_jitter_ms: Option<f64>,
    /// The best-effort ranking metric.
    pub metric: Metric,
}

/// A per-policy quality-requirement override (ML-03,
/// patch 69 — a reflexion extension; the fork's
/// multilink policy model carries no per-policy numeric
/// thresholds). A *partial* profile merged field by
/// field over the policy's class profile: each ceiling
/// is tri-state — `None` inherits the class ceiling,
/// `Some(Some(v))` replaces it, `Some(None)` makes the
/// metric non-binding for this policy. Mirrors
/// ml-core's `RequirementOverride`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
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
    /// no override).
    pub fn is_empty(&self) -> bool {
        self.max_delay_ms.is_none()
            && self.max_loss_pct.is_none()
            && self.max_jitter_ms.is_none()
            && self.metric.is_none()
    }

    /// Validates the ceilings (finite, non-negative,
    /// loss at most 100 percent), as ml-core does.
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

    /// The plan-line token: `-` for no override, else a
    /// comma list in fixed field order, e.g.
    /// `rtt=120,loss=none,metric=delay` (only overridden
    /// fields appear; `none` is the non-binding form).
    pub fn to_token(&self) -> String {
        fn ceiling(name: &str, value: Option<Option<f64>>, parts: &mut Vec<String>) {
            match value {
                None => {}
                Some(None) => parts.push(format!("{name}=none")),
                Some(Some(v)) => parts.push(format!("{name}={v}")),
            }
        }
        let mut parts = Vec::new();
        ceiling("rtt", self.max_delay_ms, &mut parts);
        ceiling("loss", self.max_loss_pct, &mut parts);
        ceiling("jitter", self.max_jitter_ms, &mut parts);
        if let Some(metric) = self.metric {
            parts.push(format!("metric={}", metric.cli_token()));
        }
        if parts.is_empty() {
            "-".to_string()
        } else {
            parts.join(",")
        }
    }

    /// Parses a plan-line token (`-` = no override).
    /// Unknown fields, duplicates and invalid values are
    /// errors, never silently dropped.
    pub fn from_token(token: &str) -> Result<Option<RequirementOverride>, String> {
        if token == "-" {
            return Ok(None);
        }
        let mut over = RequirementOverride::default();
        for part in token.split(',') {
            let (name, value) = part
                .split_once('=')
                .ok_or_else(|| format!("quality requirement override: malformed field '{part}'"))?;
            fn ceiling(
                slot: &mut Option<Option<f64>>,
                name: &str,
                value: &str,
            ) -> Result<(), String> {
                if slot.is_some() {
                    return Err(format!(
                        "quality requirement override: duplicate field '{name}'"
                    ));
                }
                *slot = Some(if value == "none" {
                    None
                } else {
                    Some(value.parse::<f64>().map_err(|_| {
                        format!("quality requirement override: invalid {name} value '{value}'")
                    })?)
                });
                Ok(())
            }
            match name {
                "rtt" => ceiling(&mut over.max_delay_ms, name, value)?,
                "loss" => ceiling(&mut over.max_loss_pct, name, value)?,
                "jitter" => ceiling(&mut over.max_jitter_ms, name, value)?,
                "metric" => {
                    if over.metric.is_some() {
                        return Err("quality requirement override: duplicate field 'metric'".into());
                    }
                    over.metric = Some(match value {
                        "loss" => Metric::Loss,
                        "delay" => Metric::Delay,
                        "jitter" => Metric::Jitter,
                        other => {
                            return Err(format!(
                                "quality requirement override: invalid metric '{other}'"
                            ));
                        }
                    });
                }
                other => {
                    return Err(format!(
                        "quality requirement override: unknown field '{other}'"
                    ));
                }
            }
        }
        over.validate()?;
        Ok(if over.is_empty() { None } else { Some(over) })
    }
}

/// One link to program: a label set reachable via a
/// next hop on one interface. The next hop's family is
/// the link's family (the ML-02 IPv6 extension programs
/// IPv6 links through `fwabf_link6_add_del`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpec {
    /// The link's interface.
    pub sw_if_index: u32,
    /// The next hop (`0.0.0.0` / `::` = directly
    /// connected).
    pub next_hop: IpAddr,
    /// The label IDs naming this link.
    pub label_ids: Vec<u8>,
}

/// One policy group: an order plus its label IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSpec {
    /// How labels in the group are tried.
    pub order: GroupOrder,
    /// The group's label IDs.
    pub label_ids: Vec<u8>,
}

/// One policy to program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicySpec {
    /// The agent-allocated policy ID.
    pub policy_id: u32,
    /// The classification ACL's index, if the policy
    /// classifies by prefix.
    pub acl_index: Option<u32>,
    /// Enforce even when the FIB result is a default
    /// route via no policy link.
    pub override_default_route: bool,
    /// Drop when no group yields a label (else fall back
    /// to the destination lookup).
    pub fallback_drop: bool,
    /// Try a random group first (the request's
    /// policy-level `load-balancing` order).
    pub select_group_random: bool,
    /// The quality requirement profile name.
    pub class: String,
    /// The policy's groups, in order.
    pub groups: Vec<GroupSpec>,
}

/// Per-policy counters (design section 2.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PolicyCounters {
    /// Packets matched by the classification ACL.
    pub matched: u64,
    /// Packets the policy steered onto a link.
    pub applied: u64,
    /// Packets dropped by the fallback.
    pub dropped: u64,
    /// Packets that fell back to the destination lookup.
    pub fallback: u64,
}

/// Per-label counters and attachments (design 2.5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelCounters {
    /// The label ID these counters belong to.
    pub label_id: u8,
    /// The interfaces a link with this label exists on.
    pub sw_if_indexes: Vec<u32>,
    /// Selections of this label.
    pub hits: u64,
    /// Times this label was considered but unusable.
    pub misses: u64,
    /// Enforced (default-route-overriding) selections.
    pub enforced_hits: u64,
    /// Enforced selections that found the label unusable.
    pub enforced_misses: u64,
}

/// One fed host-carrier state, as dumped by the plugin
/// (carrier-down failover, patch 172).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkStateEntry {
    /// The VPP interface the state was fed for.
    pub sw_if_index: u32,
    /// The last fed host-carrier state.
    pub host_carrier_up: bool,
    /// Milliseconds since the last feed, at dump time.
    pub age_ms: u64,
    /// Whether the feed is still fresh (ANDed into the
    /// effective link state) or stale (ignored).
    pub fresh: bool,
}

/// One ACL rule (the acl plug-in's `acl_rule` layout).
/// Both prefixes are of one family: the wire form's
/// address union is family-tagged per prefix, and a
/// rule's prefixes are same-family in every plan the
/// translator renders. IPv6 rules are the ML-02
/// extension (the original's classification lines are
/// IPv4; reflexion's translator renders IPv6 prefixes
/// verbatim, and this type carries them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclRule {
    /// 0 = deny, 1 = permit, 2 = permit+reflect.
    pub action: u8,
    /// Source prefix (address, length).
    pub src: (IpAddr, u8),
    /// Destination prefix (address, length).
    pub dst: (IpAddr, u8),
    /// IP protocol number, 0 = any.
    pub proto: u8,
    /// Source port range (first, last).
    pub src_ports: (u16, u16),
    /// Destination port range (first, last).
    pub dst_ports: (u16, u16),
    /// TCP flags (mask, value).
    pub tcp_flags: (u8, u8),
}

impl AclRule {
    /// Parses one ACL plan line:
    /// `acl <tag> <permit|deny> src <ip|any> sport
    /// <a-b|any> dst <ip|any> proto <n|any> dport
    /// <a-b|any>`. Returns the tag and the rule, or
    /// `None` when the line is not an ACL definition
    /// line (other plan lines, `acl-apply ...`, ...).
    pub fn parse_plan_line(line: &str) -> Option<(String, AclRule)> {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() != 13 || toks[0] != "acl" {
            return None;
        }
        let action = match toks[2] {
            "permit" => 1,
            "deny" => 0,
            _ => return None,
        };
        if toks[3] != "src"
            || toks[5] != "sport"
            || toks[7] != "dst"
            || toks[9] != "proto"
            || toks[11] != "dport"
        {
            return None;
        }
        let prefix = |tok: &str| -> Option<(IpAddr, u8)> {
            if tok == "any" {
                return Some((IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0));
            }
            match tok.split_once('/') {
                Some((addr, len)) => Some((addr.parse().ok()?, len.parse().ok()?)),
                None => {
                    let addr: IpAddr = tok.parse().ok()?;
                    Some((addr, if addr.is_ipv6() { 128 } else { 32 }))
                }
            }
        };
        let ports = |tok: &str| -> Option<(u16, u16)> {
            if tok == "any" {
                return Some((0, 65535));
            }
            let (first, last) = tok.split_once('-')?;
            Some((first.parse().ok()?, last.parse().ok()?))
        };
        let proto = if toks[10] == "any" {
            0
        } else {
            toks[10].parse::<u16>().ok()?.try_into().ok()?
        };
        let mut src = prefix(toks[4])?;
        let mut dst = prefix(toks[8])?;
        // One rule, one family: an `any` prefix takes the
        // other prefix's family (0.0.0.0/0 next to a v6
        // prefix means ::/0); two concrete prefixes of
        // different families are not a rule.
        let any4 = (IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        if src == any4 && dst.0.is_ipv6() {
            src = (IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0);
        } else if dst == any4 && src.0.is_ipv6() {
            dst = (IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0);
        }
        if src.0.is_ipv6() != dst.0.is_ipv6() {
            return None;
        }
        Some((
            toks[1].to_string(),
            AclRule {
                action,
                src,
                dst,
                proto,
                src_ports: ports(toks[6])?,
                dst_ports: ports(toks[12])?,
                tcp_flags: (0, 0),
            },
        ))
    }

    /// Whether this rule classifies IPv6 traffic (both
    /// prefixes are IPv6 by construction).
    pub fn is_ipv6(&self) -> bool {
        self.dst.0.is_ipv6()
    }

    /// The 48-byte wire form (`vl_api_acl_rule_t`): the
    /// address union is 16 bytes either way, tagged with
    /// the family (0 = IPv4, 1 = IPv6).
    fn encode(&self, w: &mut BeWriter) {
        fn prefix(w: &mut BeWriter, (addr, len): (IpAddr, u8)) {
            match addr {
                IpAddr::V4(addr) => {
                    w.u8(0); // address family: IP4
                    w.bytes(&addr.octets());
                    w.bytes(&[0u8; 12]);
                }
                IpAddr::V6(addr) => {
                    w.u8(1); // address family: IP6
                    w.bytes(&addr.octets());
                }
            }
            w.u8(len);
        }
        w.u8(self.action);
        prefix(w, self.src);
        prefix(w, self.dst);
        w.u8(self.proto);
        w.u16(self.src_ports.0);
        w.u16(self.src_ports.1);
        w.u16(self.dst_ports.0);
        w.u16(self.dst_ports.1);
        w.u8(self.tcp_flags.0);
        w.u8(self.tcp_flags.1);
    }
}

/// Errors of a multilink transport.
#[derive(Debug)]
pub enum FwabfError {
    /// The binary-API client failed.
    Api(VppApiError),
    /// The CLI transport failed (or the operation is not
    /// available over the CLI).
    Cli(String),
}

impl std::fmt::Display for FwabfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FwabfError::Api(err) => write!(f, "{err}"),
            FwabfError::Cli(why) => write!(f, "fwabf cli transport: {why}"),
        }
    }
}

impl std::error::Error for FwabfError {}

impl From<VppApiError> for FwabfError {
    fn from(err: VppApiError) -> Self {
        FwabfError::Api(err)
    }
}

impl From<FwabfError> for String {
    fn from(err: FwabfError) -> Self {
        err.to_string()
    }
}

/// The dataplane operations the multilink target needs.
pub trait FwabfTransport: Send {
    /// Programs (or replaces) a link.
    fn link_add(&mut self, link: &LinkSpec) -> Result<(), FwabfError>;
    /// Removes a link (the same spec that added it).
    fn link_del(&mut self, link: &LinkSpec) -> Result<(), FwabfError>;
    /// Creates or replaces a policy.
    fn policy_add(&mut self, policy: &PolicySpec) -> Result<(), FwabfError>;
    /// Deletes a policy by ID.
    fn policy_del(&mut self, policy_id: u32) -> Result<(), FwabfError>;
    /// Attaches a policy to an interface at a priority
    /// (lower wins).
    fn attach_add(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
    ) -> Result<(), FwabfError>;
    /// Detaches a policy from an interface.
    fn attach_del(&mut self, sw_if_index: u32, policy_id: u32) -> Result<(), FwabfError>;
    /// Attaches a policy to an interface for IPv6 (the
    /// ML-02 extension's `fwabf attach ip6` surface).
    fn attach6_add(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
    ) -> Result<(), FwabfError>;
    /// Detaches a policy from an interface for IPv6.
    fn attach6_del(&mut self, sw_if_index: u32, policy_id: u32) -> Result<(), FwabfError>;
    /// Creates an ACL from `rules` under `tag`; returns
    /// the new ACL index.
    fn create_acl(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, FwabfError>;
    /// Replaces the ACL at `acl_index` with `rules`
    /// (same tag); returns the (unchanged) index.
    fn replace_acl(
        &mut self,
        acl_index: u32,
        tag: &str,
        rules: &[AclRule],
    ) -> Result<u32, FwabfError>;
    /// Deletes an ACL.
    fn delete_acl(&mut self, acl_index: u32) -> Result<(), FwabfError>;
    /// Feeds one interface's measured IPv4 quality
    /// values.
    fn set_quality(
        &mut self,
        sw_if_index: u32,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError>;
    /// Feeds one interface's measured IPv6 quality
    /// values (F57: quality is per family, so a
    /// dual-stack interface's gateway6 probe never
    /// overwrites its IPv4 sample, or vice versa).
    fn set_quality6(
        &mut self,
        sw_if_index: u32,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError>;
    /// Feeds (`Some(up)`) or clears (`None`) one
    /// interface's host-carrier state (carrier-down
    /// failover): the plugin ANDs a fresh feed into the
    /// hardware link flag its selection engine sees.
    fn set_link_state(
        &mut self,
        sw_if_index: u32,
        host_carrier_up: Option<bool>,
    ) -> Result<(), FwabfError>;
    /// Dumps every fed host-carrier state with age and
    /// freshness (readback / convergence check).
    fn dump_link_states(&mut self) -> Result<Vec<LinkStateEntry>, FwabfError>;
    /// Replaces one class profile of the
    /// quality-requirement table.
    fn set_quality_requirements(
        &mut self,
        class: &str,
        req: &Requirement,
    ) -> Result<(), FwabfError>;
    /// Sets or clears (`None`) one policy's
    /// quality-requirement override (ML-03).
    fn set_policy_quality_requirements(
        &mut self,
        policy_id: u32,
        over: Option<&RequirementOverride>,
    ) -> Result<(), FwabfError>;
    /// Dumps per-policy counters, by policy ID.
    fn dump_policies(&mut self) -> Result<Vec<(u32, PolicyCounters)>, FwabfError>;
    /// Dumps per-label counters and attachments.
    fn dump_labels(&mut self) -> Result<Vec<LabelCounters>, FwabfError>;
    /// Resets one policy's counters.
    fn reset_policy_stats(&mut self, policy_id: u32) -> Result<(), FwabfError>;
    /// Resets one label's counters.
    fn reset_label_stats(&mut self, label_id: u8) -> Result<(), FwabfError>;
    /// Dumps per-policy IPv6 counters, by policy ID.
    fn dump_policies6(&mut self) -> Result<Vec<(u32, PolicyCounters)>, FwabfError>;
    /// Dumps per-label IPv6 counters and attachments.
    fn dump_labels6(&mut self) -> Result<Vec<LabelCounters>, FwabfError>;
    /// Resets one policy's IPv6 counters.
    fn reset_policy_stats6(&mut self, policy_id: u32) -> Result<(), FwabfError>;
    /// Resets one label's IPv6 counters.
    fn reset_label_stats6(&mut self, label_id: u8) -> Result<(), FwabfError>;
    /// The dataplane's interfaces as
    /// `(sw_if_index, name)` pairs.
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, FwabfError>;
    /// Whether the multilink plugin
    /// (`reflexion_fwabf_plugin.so`) is loaded in the
    /// dataplane (F6 preflight): a configuration that
    /// uses multilink must fail before any state is
    /// programmed when it is not, and one that does not
    /// must never touch the plugin's messages. The
    /// default assumes presence (test transports, the
    /// CLI transport whose own errors name the missing
    /// command); the binary-API transport decides from
    /// the server's message table.
    fn plugin_present(&mut self) -> Result<bool, FwabfError> {
        Ok(true)
    }
}

// ----------------------------------------------------------------
// The binary-API transport.
// ----------------------------------------------------------------

/// The multilink transport over the plug-in's binary
/// API (design 5.3's main path).
pub struct ApiTransport {
    client: VppApiClient,
}

impl ApiTransport {
    /// A transport speaking to the API socket at
    /// `socket_path` (connected lazily).
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        ApiTransport {
            client: VppApiClient::new(socket_path, "reflexion-agent"),
        }
    }

    fn acl_add_replace(
        &mut self,
        acl_index: u32,
        tag: &str,
        rules: &[AclRule],
    ) -> Result<u32, FwabfError> {
        let mut body = BeWriter::default();
        body.u32(acl_index);
        // The acl plug-in's tag is a fixed u8[64], not a
        // string (measured, D5).
        body.fixed_string(tag, 64);
        body.u32(rules.len() as u32);
        for rule in rules {
            rule.encode(&mut body);
        }
        let reply = self.client.call("acl_add_replace", &body.0)?;
        // Reply: {id, context, acl_index, retval}.
        let mut r = BeReader::new(&reply);
        let _id = r.u16()?;
        let _context = r.u32()?;
        let new_index = r.u32()?;
        let retval = r.i32()?;
        let intent = if acl_index == u32::MAX {
            CallIntent::Add
        } else {
            CallIntent::Set
        };
        if retval != 0 && !crate::vppapi::idempotent_retval("acl_add_replace", intent, retval) {
            return Err(VppApiError::Retval {
                call: "acl_add_replace".into(),
                code: retval,
            }
            .into());
        }
        Ok(new_index)
    }
}

/// Checks a standard plug-in reply's retval (at offset
/// 6: `{u16 id, u32 context, i32 retval}`) under
/// `intent`: a retval the central classification
/// ([`crate::vppapi::idempotent_retval`], F17) lists
/// for this call and intent is already-in-desired-state
/// success (only `acl_del` of an absent ACL, -6, in
/// this family — the fwabf plugin collapses its own
/// errors to -73, so its deletes are not classified).
fn plugin_retval(call: &str, intent: CallIntent, reply: &[u8]) -> Result<(), FwabfError> {
    match crate::vppapi::check_retval(call, reply, 6) {
        Ok(()) => Ok(()),
        Err(err)
            if err
                .retval_code()
                .is_some_and(|code| crate::vppapi::idempotent_retval(call, intent, code)) =>
        {
            Ok(())
        }
        Err(err) => Err(FwabfError::Api(err)),
    }
}

impl FwabfTransport for ApiTransport {
    fn link_add(&mut self, link: &LinkSpec) -> Result<(), FwabfError> {
        self.link_add_del(link, true)
    }

    fn link_del(&mut self, link: &LinkSpec) -> Result<(), FwabfError> {
        self.link_add_del(link, false)
    }

    fn policy_add(&mut self, policy: &PolicySpec) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u8(1);
        body.u32(policy.policy_id);
        body.u32(policy.acl_index.unwrap_or(u32::MAX));
        body.u8(policy.override_default_route as u8);
        body.u8(policy.fallback_drop as u8);
        body.u8(policy.select_group_random as u8);
        // ApiFixedString<64> on the plug-in side (D5).
        body.fixed_string(&policy.class, 64);
        body.u8(policy.groups.len() as u8);
        for i in 0..8 {
            match policy.groups.get(i) {
                Some(group) => {
                    body.u32(group.order.wire());
                    body.u8(group.label_ids.len() as u8);
                    let mut labels = [0u8; 32];
                    labels[..group.label_ids.len()].copy_from_slice(&group.label_ids);
                    body.bytes(&labels);
                }
                None => {
                    body.u32(0);
                    body.u8(0);
                    body.bytes(&[0u8; 32]);
                }
            }
        }
        let reply = self.client.call("fwabf_policy_add_del", &body.0)?;
        plugin_retval("fwabf_policy_add_del", CallIntent::Add, &reply)
    }

    fn policy_del(&mut self, policy_id: u32) -> Result<(), FwabfError> {
        // The handler only reads policy_id on delete, but
        // the message must still be sent at its exact
        // generated size (see the module doc).
        let mut body = BeWriter::default();
        body.u8(0);
        body.u32(policy_id);
        body.u32(u32::MAX);
        body.u8(0);
        body.u8(0);
        body.u8(0);
        body.fixed_string("", 64);
        body.u8(0);
        for _ in 0..8 {
            body.u32(0);
            body.u8(0);
            body.bytes(&[0u8; 32]);
        }
        let reply = self.client.call("fwabf_policy_add_del", &body.0)?;
        plugin_retval("fwabf_policy_add_del", CallIntent::Delete, &reply)
    }

    fn attach_add(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
    ) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, priority, true, false)
    }

    fn attach_del(&mut self, sw_if_index: u32, policy_id: u32) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, 0, false, false)
    }

    fn attach6_add(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
    ) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, priority, true, true)
    }

    fn attach6_del(&mut self, sw_if_index: u32, policy_id: u32) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, 0, false, true)
    }

    fn create_acl(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, FwabfError> {
        self.acl_add_replace(u32::MAX, tag, rules)
    }

    fn replace_acl(
        &mut self,
        acl_index: u32,
        tag: &str,
        rules: &[AclRule],
    ) -> Result<u32, FwabfError> {
        self.acl_add_replace(acl_index, tag, rules)
    }

    fn delete_acl(&mut self, acl_index: u32) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u32(acl_index);
        let reply = self.client.call("acl_del", &body.0)?;
        plugin_retval("acl_del", CallIntent::Delete, &reply)
    }

    fn set_quality(
        &mut self,
        sw_if_index: u32,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError> {
        self.set_quality_family(sw_if_index, false, loss_pct, delay_ms, jitter_ms)
    }

    fn set_quality6(
        &mut self,
        sw_if_index: u32,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError> {
        self.set_quality_family(sw_if_index, true, loss_pct, delay_ms, jitter_ms)
    }

    fn set_link_state(
        &mut self,
        sw_if_index: u32,
        host_carrier_up: Option<bool>,
    ) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u8(host_carrier_up.is_some() as u8);
        body.u32(sw_if_index);
        body.u8(host_carrier_up.unwrap_or(false) as u8);
        let reply = self.client.call("fwabf_link_state_set", &body.0)?;
        plugin_retval("fwabf_link_state_set", CallIntent::Set, &reply)
    }

    fn dump_link_states(&mut self) -> Result<Vec<LinkStateEntry>, FwabfError> {
        let frames = self
            .client
            .dump("fwabf_link_state_dump", "fwabf_link_state_details", &[])?;
        let mut out = Vec::new();
        for frame in &frames {
            let mut r = BeReader::new(frame);
            let _id = r.u16()?;
            let _context = r.u32()?;
            out.push(LinkStateEntry {
                sw_if_index: r.u32()?,
                host_carrier_up: r.u8()? != 0,
                age_ms: r.u64()?,
                fresh: r.u8()? != 0,
            });
        }
        Ok(out)
    }

    fn set_quality_requirements(
        &mut self,
        class: &str,
        req: &Requirement,
    ) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.fixed_string(class, 64);
        body.u8(req.max_delay_ms.is_some() as u8);
        body.f64(req.max_delay_ms.unwrap_or(0.0));
        body.u8(req.max_loss_pct.is_some() as u8);
        body.f64(req.max_loss_pct.unwrap_or(0.0));
        body.u8(req.max_jitter_ms.is_some() as u8);
        body.f64(req.max_jitter_ms.unwrap_or(0.0));
        body.u32(req.metric.wire());
        let reply = self
            .client
            .call("fwabf_quality_requirements_set", &body.0)?;
        plugin_retval("fwabf_quality_requirements_set", CallIntent::Set, &reply)
    }

    fn set_policy_quality_requirements(
        &mut self,
        policy_id: u32,
        over: Option<&RequirementOverride>,
    ) -> Result<(), FwabfError> {
        // fwabf_policy_quality_requirements_set body:
        // {is_add, policy_id, override_rtt, has_rtt, rtt,
        // override_loss, has_loss, loss,
        // override_jitter, has_jitter, jitter,
        // override_metric, metric}. is_add=0 clears.
        let empty = RequirementOverride::default();
        let over = over.unwrap_or(&empty);
        let mut body = BeWriter::default();
        body.u8(over.is_empty() as u8 ^ 1);
        body.u32(policy_id);
        for ceiling in [over.max_delay_ms, over.max_loss_pct, over.max_jitter_ms] {
            body.u8(ceiling.is_some() as u8);
            body.u8(ceiling.flatten().is_some() as u8);
            body.f64(ceiling.flatten().unwrap_or(0.0));
        }
        body.u8(over.metric.is_some() as u8);
        body.u32(over.metric.map_or(0, |m| m.wire()));
        let reply = self
            .client
            .call("fwabf_policy_quality_requirements_set", &body.0)?;
        plugin_retval(
            "fwabf_policy_quality_requirements_set",
            CallIntent::Set,
            &reply,
        )
    }

    fn dump_policies(&mut self) -> Result<Vec<(u32, PolicyCounters)>, FwabfError> {
        self.dump_policies_named("fwabf_policy_dump", "fwabf_policy_details")
    }

    fn dump_labels(&mut self) -> Result<Vec<LabelCounters>, FwabfError> {
        self.dump_labels_named("fwabf_label_dump", "fwabf_label_details")
    }

    fn reset_policy_stats(&mut self, policy_id: u32) -> Result<(), FwabfError> {
        self.reset_stats_named("fwabf_policy_reset_stats", policy_id)
    }

    fn reset_label_stats(&mut self, label_id: u8) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u8(label_id);
        let reply = self.client.call("fwabf_label_reset_stats", &body.0)?;
        plugin_retval("fwabf_label_reset_stats", CallIntent::Action, &reply)
    }

    fn dump_policies6(&mut self) -> Result<Vec<(u32, PolicyCounters)>, FwabfError> {
        self.dump_policies_named("fwabf_policy6_dump", "fwabf_policy6_details")
    }

    fn dump_labels6(&mut self) -> Result<Vec<LabelCounters>, FwabfError> {
        self.dump_labels_named("fwabf_label6_dump", "fwabf_label6_details")
    }

    fn reset_policy_stats6(&mut self, policy_id: u32) -> Result<(), FwabfError> {
        self.reset_stats_named("fwabf_policy6_reset_stats", policy_id)
    }

    fn reset_label_stats6(&mut self, label_id: u8) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u8(label_id);
        let reply = self.client.call("fwabf_label6_reset_stats", &body.0)?;
        plugin_retval("fwabf_label6_reset_stats", CallIntent::Action, &reply)
    }

    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, FwabfError> {
        // sw_interface_dump body: {sw_if_index (~0 =
        // all), name_filter_valid (0), name_filter ("")}.
        let mut body = BeWriter::default();
        body.u32(u32::MAX);
        body.u8(0);
        body.u32(0);
        let frames = self
            .client
            .dump("sw_interface_dump", "sw_interface_details", &body.0)?;
        let mut out = Vec::new();
        for frame in &frames {
            // sw_if_index at offset 6, interface_name a
            // fixed u8[64] at offset 103 (layout per
            // interface.api_types.h; the details frame is
            // 295 bytes).
            let mut r = BeReader::new(frame);
            let _id = r.u16()?;
            let _context = r.u32()?;
            let sw_if_index = r.u32()?;
            let _rest = r.bytes(93)?;
            let name = r.fixed_string(64)?;
            out.push((sw_if_index, name));
        }
        Ok(out)
    }

    fn plugin_present(&mut self) -> Result<bool, FwabfError> {
        // The plugin registers its whole message family
        // at load; one representative message decides.
        Ok(self.client.has_message("fwabf_link_add_del")?)
    }
}

impl ApiTransport {
    /// One family's quality feed: the message is per
    /// family (`fwabf_quality_set` / `fwabf_quality6_set`,
    /// F57), the body shape identical.
    fn set_quality_family(
        &mut self,
        sw_if_index: u32,
        v6: bool,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u32(sw_if_index);
        body.f64(loss_pct);
        body.f64(delay_ms);
        body.f64(jitter_ms);
        let call = if v6 {
            "fwabf_quality6_set"
        } else {
            "fwabf_quality_set"
        };
        let reply = self.client.call(call, &body.0)?;
        plugin_retval(call, CallIntent::Set, &reply)
    }

    fn link_add_del(&mut self, link: &LinkSpec, is_add: bool) -> Result<(), FwabfError> {
        // The link message is per family: the IPv4 form
        // carries a 4-byte next hop, the ML-02 IPv6 form
        // a 16-byte one; the rest of the body is the same.
        let mut body = BeWriter::default();
        body.u8(is_add as u8);
        body.u32(link.sw_if_index);
        let message = match link.next_hop {
            IpAddr::V4(addr) => {
                body.bytes(&addr.octets());
                "fwabf_link_add_del"
            }
            IpAddr::V6(addr) => {
                body.bytes(&addr.octets());
                "fwabf_link6_add_del"
            }
        };
        body.u8(link.label_ids.len() as u8);
        body.bytes(&link.label_ids);
        let reply = self.client.call(message, &body.0)?;
        plugin_retval(
            message,
            if is_add {
                CallIntent::Add
            } else {
                CallIntent::Delete
            },
            &reply,
        )
    }

    fn attach_add_del(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
        is_add: bool,
        is_ip6: bool,
    ) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u8(is_add as u8);
        body.u32(policy_id);
        body.u32(priority);
        body.u32(sw_if_index);
        let message = if is_ip6 {
            "fwabf_attach6_add_del"
        } else {
            "fwabf_attach_add_del"
        };
        let reply = self.client.call(message, &body.0)?;
        plugin_retval(
            message,
            if is_add {
                CallIntent::Add
            } else {
                CallIntent::Delete
            },
            &reply,
        )
    }

    fn dump_policies_named(
        &mut self,
        dump: &str,
        details: &str,
    ) -> Result<Vec<(u32, PolicyCounters)>, FwabfError> {
        let frames = self.client.dump(dump, details, &[])?;
        let mut out = Vec::new();
        for frame in &frames {
            // {id, context, policy_id, matched, applied,
            // dropped, fallback}
            let mut r = BeReader::new(frame);
            let _id = r.u16()?;
            let _context = r.u32()?;
            let policy_id = r.u32()?;
            let counters = PolicyCounters {
                matched: r.u64()?,
                applied: r.u64()?,
                dropped: r.u64()?,
                fallback: r.u64()?,
            };
            out.push((policy_id, counters));
        }
        Ok(out)
    }

    fn dump_labels_named(
        &mut self,
        dump: &str,
        details: &str,
    ) -> Result<Vec<LabelCounters>, FwabfError> {
        let frames = self.client.dump(dump, details, &[])?;
        let mut out = Vec::new();
        for frame in &frames {
            // {id, context, label_id, count,
            // sw_if_indexes[16], hits, misses,
            // enforced_hits, enforced_misses}
            let mut r = BeReader::new(frame);
            let _id = r.u16()?;
            let _context = r.u32()?;
            let label_id = r.u8()?;
            let count = r.u8()? as usize;
            let mut indexes = Vec::new();
            for _ in 0..16 {
                indexes.push(r.u32()?);
            }
            indexes.truncate(count);
            let counters = LabelCounters {
                label_id,
                sw_if_indexes: indexes,
                hits: r.u64()?,
                misses: r.u64()?,
                enforced_hits: r.u64()?,
                enforced_misses: r.u64()?,
            };
            out.push(counters);
        }
        Ok(out)
    }

    fn reset_stats_named(&mut self, message: &str, policy_id: u32) -> Result<(), FwabfError> {
        let mut body = BeWriter::default();
        body.u32(policy_id);
        let reply = self.client.call(message, &body.0)?;
        plugin_retval(message, CallIntent::Action, &reply)
    }
}

// ----------------------------------------------------------------
// The CLI transport (bring-up path).
// ----------------------------------------------------------------

/// The multilink transport over the plug-in's `fwabf`
/// CLI, driven through `vppctl` (design 5.3's bring-up
/// path). Interface references are by name, as the CLI
/// takes them; the target resolves names through
/// [`FwabfTransport::interfaces`] either way.
pub struct CliTransport {
    cli_socket: PathBuf,
    vppctl: PathBuf,
}

impl CliTransport {
    /// A transport driving the CLI socket at
    /// `cli_socket` through a `vppctl` binary found on
    /// the `PATH`.
    pub fn new(cli_socket: impl Into<PathBuf>) -> Self {
        CliTransport {
            cli_socket: cli_socket.into(),
            vppctl: PathBuf::from("vppctl"),
        }
    }

    /// Overrides the `vppctl` binary (e.g. one from an
    /// extracted VPP tree).
    pub fn with_vppctl(mut self, vppctl: impl Into<PathBuf>) -> Self {
        self.vppctl = vppctl.into();
        self
    }

    /// Runs one CLI command and returns its output.
    /// `vppctl` exits 0 even for rejected commands, so
    /// the output is scanned for the CLI's error
    /// markers.
    fn run(&mut self, command: &str) -> Result<String, FwabfError> {
        let output = Command::new(&self.vppctl)
            .arg("-s")
            .arg(&self.cli_socket)
            .arg(command)
            .output()
            .map_err(|err| FwabfError::Cli(format!("cannot run vppctl: {err}")))?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if !output.status.success() {
            return Err(FwabfError::Cli(format!(
                "vppctl failed for `{command}`: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        if text.contains("unknown input") || text.contains("parse error") {
            return Err(FwabfError::Cli(format!(
                "vpp rejected `{command}`: {}",
                text.trim()
            )));
        }
        Ok(text)
    }

    fn if_name(&mut self, sw_if_index: u32) -> Result<String, FwabfError> {
        self.interfaces()?
            .into_iter()
            .find(|(index, _)| *index == sw_if_index)
            .map(|(_, name)| name)
            .ok_or_else(|| FwabfError::Cli(format!("no interface with index {sw_if_index}")))
    }
}

impl FwabfTransport for CliTransport {
    fn link_add(&mut self, link: &LinkSpec) -> Result<(), FwabfError> {
        self.link_add_del(link, "add")
    }

    fn link_del(&mut self, link: &LinkSpec) -> Result<(), FwabfError> {
        self.link_add_del(link, "del")
    }

    fn policy_add(&mut self, policy: &PolicySpec) -> Result<(), FwabfError> {
        let mut cmd = format!("fwabf policy add id {}", policy.policy_id);
        if let Some(acl_index) = policy.acl_index {
            cmd += &format!(" acl {acl_index}");
        }
        if policy.override_default_route {
            cmd += " override_default_route";
        }
        cmd += &format!(" class {}", policy.class);
        cmd += " action";
        if policy.fallback_drop {
            cmd += " fallback drop";
        }
        if policy.select_group_random {
            cmd += " select_group random";
        }
        for (i, group) in policy.groups.iter().enumerate() {
            cmd += &format!(" group {}", i + 1);
            if let Some(suffix) = group.order.cli_suffix() {
                cmd += &format!(" {suffix}");
            }
            let labels: Vec<String> = group.label_ids.iter().map(u8::to_string).collect();
            cmd += &format!(" labels {}", labels.join(","));
        }
        self.run(&cmd)?;
        Ok(())
    }

    fn policy_del(&mut self, policy_id: u32) -> Result<(), FwabfError> {
        self.run(&format!("fwabf policy del id {policy_id}"))?;
        Ok(())
    }

    fn attach_add(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
    ) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, priority, true, "ip4")
    }

    fn attach_del(&mut self, sw_if_index: u32, policy_id: u32) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, 0, false, "ip4")
    }

    fn attach6_add(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
    ) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, priority, true, "ip6")
    }

    fn attach6_del(&mut self, sw_if_index: u32, policy_id: u32) -> Result<(), FwabfError> {
        self.attach_add_del(sw_if_index, policy_id, 0, false, "ip6")
    }

    fn create_acl(&mut self, _tag: &str, _rules: &[AclRule]) -> Result<u32, FwabfError> {
        Err(FwabfError::Cli(
            "ACL creation is not available over the CLI transport: this VPP build's \
             acl plug-in exposes no ACL-creation CLI; use the binary-API transport"
                .into(),
        ))
    }

    fn replace_acl(
        &mut self,
        _acl_index: u32,
        _tag: &str,
        _rules: &[AclRule],
    ) -> Result<u32, FwabfError> {
        Err(FwabfError::Cli(
            "ACL replacement is not available over the CLI transport; use the \
             binary-API transport"
                .into(),
        ))
    }

    fn delete_acl(&mut self, _acl_index: u32) -> Result<(), FwabfError> {
        Err(FwabfError::Cli(
            "ACL deletion is not available over the CLI transport; use the \
             binary-API transport"
                .into(),
        ))
    }

    fn set_quality(
        &mut self,
        sw_if_index: u32,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError> {
        let name = self.if_name(sw_if_index)?;
        self.run(&format!(
            "fwabf quality {name} loss {loss_pct} delay {delay_ms} jitter {jitter_ms}"
        ))?;
        Ok(())
    }

    fn set_quality6(
        &mut self,
        sw_if_index: u32,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), FwabfError> {
        let name = self.if_name(sw_if_index)?;
        self.run(&format!(
            "fwabf quality ip6 {name} loss {loss_pct} delay {delay_ms} jitter {jitter_ms}"
        ))?;
        Ok(())
    }

    fn set_link_state(
        &mut self,
        sw_if_index: u32,
        host_carrier_up: Option<bool>,
    ) -> Result<(), FwabfError> {
        let name = self.if_name(sw_if_index)?;
        let verb = match host_carrier_up {
            Some(true) => "up",
            Some(false) => "down",
            None => "clear",
        };
        self.run(&format!("fwabf link-state {name} {verb}"))?;
        Ok(())
    }

    fn dump_link_states(&mut self) -> Result<Vec<LinkStateEntry>, FwabfError> {
        let text = self.run("show fwabf link-state")?;
        let names: std::collections::HashMap<String, u32> = self
            .interfaces()?
            .into_iter()
            .map(|(index, name)| (name, index))
            .collect();
        let mut out = Vec::new();
        for line in text.lines() {
            // fwabf: link-state <name> host-carrier
            // up|down age <n>ms fresh|stale
            let Some(rest) = line.strip_prefix("fwabf: link-state ") else {
                continue;
            };
            let parts: Vec<&str> = rest.split_whitespace().collect();
            let parsed = (|| {
                let name = parts.first()?;
                let sw_if_index = *names.get(*name)?;
                if parts.get(1) != Some(&"host-carrier") {
                    return None;
                }
                let host_carrier_up = match parts.get(2) {
                    Some(&"up") => true,
                    Some(&"down") => false,
                    _ => return None,
                };
                if parts.get(3) != Some(&"age") {
                    return None;
                }
                let age_ms: u64 = parts.get(4)?.strip_suffix("ms")?.parse().ok()?;
                let fresh = match parts.get(5) {
                    Some(&"fresh") => true,
                    Some(&"stale") => false,
                    _ => return None,
                };
                Some(LinkStateEntry {
                    sw_if_index,
                    host_carrier_up,
                    age_ms,
                    fresh,
                })
            })();
            out.push(
                parsed.ok_or_else(|| {
                    FwabfError::Cli(format!("unparsable link-state line: {line}"))
                })?,
            );
        }
        Ok(out)
    }

    fn set_quality_requirements(
        &mut self,
        class: &str,
        req: &Requirement,
    ) -> Result<(), FwabfError> {
        let opt = |value: Option<f64>| match value {
            Some(v) => v.to_string(),
            None => "none".to_string(),
        };
        self.run(&format!(
            "fwabf quality-requirements class {class} rtt {} loss {} jitter {} metric {}",
            opt(req.max_delay_ms),
            opt(req.max_loss_pct),
            opt(req.max_jitter_ms),
            req.metric.cli_token()
        ))?;
        Ok(())
    }

    fn set_policy_quality_requirements(
        &mut self,
        policy_id: u32,
        over: Option<&RequirementOverride>,
    ) -> Result<(), FwabfError> {
        match over.filter(|over| !over.is_empty()) {
            None => {
                self.run(&format!(
                    "fwabf quality-requirements policy {policy_id} clear"
                ))?;
            }
            Some(over) => {
                let mut cmd = format!("fwabf quality-requirements policy {policy_id}");
                let mut ceiling = |name: &str, value: Option<Option<f64>>| match value {
                    None => {}
                    Some(None) => cmd += &format!(" {name} none"),
                    Some(Some(v)) => cmd += &format!(" {name} {v}"),
                };
                ceiling("rtt", over.max_delay_ms);
                ceiling("loss", over.max_loss_pct);
                ceiling("jitter", over.max_jitter_ms);
                if let Some(metric) = over.metric {
                    cmd += &format!(" metric {}", metric.cli_token());
                }
                self.run(&cmd)?;
            }
        }
        Ok(())
    }

    fn dump_policies(&mut self) -> Result<Vec<(u32, PolicyCounters)>, FwabfError> {
        self.dump_policies_command("show fwabf policy")
    }

    fn dump_policies6(&mut self) -> Result<Vec<(u32, PolicyCounters)>, FwabfError> {
        self.dump_policies_command("show fwabf policy6")
    }

    fn dump_labels(&mut self) -> Result<Vec<LabelCounters>, FwabfError> {
        self.dump_labels_command("show fwabf label")
    }

    fn dump_labels6(&mut self) -> Result<Vec<LabelCounters>, FwabfError> {
        self.dump_labels_command("show fwabf label6")
    }

    fn reset_policy_stats6(&mut self, _policy_id: u32) -> Result<(), FwabfError> {
        Err(FwabfError::Cli(
            "stats reset is not available over the CLI transport: the fwabf CLI \
             has no reset commands; use the binary-API transport"
                .into(),
        ))
    }

    fn reset_label_stats6(&mut self, _label_id: u8) -> Result<(), FwabfError> {
        Err(FwabfError::Cli(
            "stats reset is not available over the CLI transport; use the \
             binary-API transport"
                .into(),
        ))
    }
    fn reset_policy_stats(&mut self, _policy_id: u32) -> Result<(), FwabfError> {
        Err(FwabfError::Cli(
            "stats reset is not available over the CLI transport: the fwabf CLI \
             has no reset commands; use the binary-API transport"
                .into(),
        ))
    }

    fn reset_label_stats(&mut self, _label_id: u8) -> Result<(), FwabfError> {
        Err(FwabfError::Cli(
            "stats reset is not available over the CLI transport; use the \
             binary-API transport"
                .into(),
        ))
    }

    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, FwabfError> {
        let text = self.run("show interface")?;
        let mut out = Vec::new();
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let (Some(name), Some(idx)) = (parts.next(), parts.next()) else {
                continue;
            };
            if name == "Name" {
                continue;
            }
            if let Ok(index) = idx.parse::<u32>() {
                out.push((index, name.to_string()));
            }
        }
        Ok(out)
    }
}

impl CliTransport {
    fn link_add_del(&mut self, link: &LinkSpec, verb: &str) -> Result<(), FwabfError> {
        let name = self.if_name(link.sw_if_index)?;
        let labels: Vec<String> = link.label_ids.iter().map(u8::to_string).collect();
        self.run(&format!(
            "fwabf link {verb} label {} via {} {name}",
            labels.join(","),
            link.next_hop
        ))?;
        Ok(())
    }

    fn attach_add_del(
        &mut self,
        sw_if_index: u32,
        policy_id: u32,
        priority: u32,
        is_add: bool,
        family: &str,
    ) -> Result<(), FwabfError> {
        let name = self.if_name(sw_if_index)?;
        let verb = if is_add { "add" } else { "del" };
        self.run(&format!(
            "fwabf attach {family} {verb} policy {policy_id} priority {priority} {name}"
        ))?;
        Ok(())
    }

    fn dump_policies_command(
        &mut self,
        command: &str,
    ) -> Result<Vec<(u32, PolicyCounters)>, FwabfError> {
        let text = self.run(command)?;
        let mut out = Vec::new();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("fwabf: policy id ") else {
                continue;
            };
            let mut parts = rest.splitn(2, ' ');
            let id: u32 = parts
                .next()
                .and_then(|tok| tok.parse().ok())
                .ok_or_else(|| FwabfError::Cli(format!("unparsable policy line: {line}")))?;
            let counters = parse_counters(line)?;
            out.push((id, counters));
        }
        Ok(out)
    }

    fn dump_labels_command(&mut self, command: &str) -> Result<Vec<LabelCounters>, FwabfError> {
        let text = self.run(command)?;
        let names = self.interfaces()?;
        let mut out = Vec::new();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("fwabf: label ") else {
                continue;
            };
            // label <id> interfaces <csv> hits H misses M
            // enforced_hits EH enforced_misses EM
            let toks: Vec<&str> = rest.split_whitespace().collect();
            if toks.len() < 3 || toks[1] != "interfaces" {
                return Err(FwabfError::Cli(format!("unparsable label line: {line}")));
            }
            let label_id: u8 = toks[0]
                .parse()
                .map_err(|_| FwabfError::Cli(format!("unparsable label line: {line}")))?;
            // The interface list is empty for a label
            // with no link of this family: the line then
            // goes straight to `hits`. Anchor on the
            // `hits` token instead of a fixed position.
            let hits_at = toks
                .iter()
                .position(|tok| *tok == "hits")
                .ok_or_else(|| FwabfError::Cli(format!("unparsable label line: {line}")))?;
            let mut sw_if_indexes = Vec::new();
            if hits_at > 2 {
                for name in toks[2].split(',') {
                    let index = names
                        .iter()
                        .find(|(_, n)| n == name)
                        .map(|(i, _)| *i)
                        .ok_or_else(|| {
                            FwabfError::Cli(format!("label line names unknown interface {name}"))
                        })?;
                    sw_if_indexes.push(index);
                }
            }
            let field = |key: &str| -> Result<u64, FwabfError> {
                toks.windows(2)
                    .find(|pair| pair[0] == key)
                    .and_then(|pair| pair[1].parse().ok())
                    .ok_or_else(|| FwabfError::Cli(format!("label line lacks {key}: {line}")))
            };
            out.push(LabelCounters {
                label_id,
                sw_if_indexes,
                hits: field("hits")?,
                misses: field("misses")?,
                enforced_hits: field("enforced_hits")?,
                enforced_misses: field("enforced_misses")?,
            });
        }
        Ok(out)
    }
}

/// Parses the trailing `matched N applied N dropped N
/// fallback N` counters of a `show fwabf policy` line.
fn parse_counters(line: &str) -> Result<PolicyCounters, FwabfError> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    let field = |key: &str| -> Result<u64, FwabfError> {
        toks.windows(2)
            .find(|pair| pair[0] == key)
            .and_then(|pair| pair[1].parse().ok())
            .ok_or_else(|| FwabfError::Cli(format!("policy line lacks {key}: {line}")))
    };
    Ok(PolicyCounters {
        matched: field("matched")?,
        applied: field("applied")?,
        dropped: field("dropped")?,
        fallback: field("fallback")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_acl_plan_lines() {
        let (tag, rule) = AclRule::parse_plan_line(
            "acl ml-r1 permit src any sport any dst 8.8.8.8/32 proto any dport any",
        )
        .unwrap();
        assert_eq!(tag, "ml-r1");
        assert_eq!(rule.action, 1);
        assert_eq!(rule.src, (IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0));
        assert_eq!(rule.dst, (IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 32));
        assert_eq!(rule.proto, 0);
        assert_eq!(rule.src_ports, (0, 65535));
        assert_eq!(rule.dst_ports, (0, 65535));

        let (tag, rule) = AclRule::parse_plan_line(
            "acl fw-r1 deny src 192.168.1.0/24 sport any dst 203.0.113.0/24 proto 6 dport 80-80",
        )
        .unwrap();
        assert_eq!(tag, "fw-r1");
        assert_eq!(rule.action, 0);
        assert_eq!(rule.src, (IpAddr::V4(Ipv4Addr::new(192, 168, 1, 0)), 24));
        assert_eq!(rule.proto, 6);
        assert_eq!(rule.dst_ports, (80, 80));
    }

    #[test]
    fn acl_plan_line_rejects_other_lines() {
        assert!(AclRule::parse_plan_line("acl-apply loop0 input ml-r1").is_none());
        assert!(
            AclRule::parse_plan_line("multilink link add x labels a via 0.0.0.0 if loop0")
                .is_none()
        );
        assert!(
            AclRule::parse_plan_line("acl t permit src any sport any dst any proto any dport")
                .is_none()
        );
    }

    #[test]
    fn acl_rule_wire_form_is_48_bytes() {
        let (_, rule) = AclRule::parse_plan_line(
            "acl ml-r1 permit src any sport any dst 8.8.8.8/32 proto any dport any",
        )
        .unwrap();
        let mut w = BeWriter::default();
        rule.encode(&mut w);
        assert_eq!(w.0.len(), 48);
        assert_eq!(w.0[0], 1); // permit
                               // dst prefix starts at 1 + 18 = 19: af 0, addr, len 32.
        assert_eq!(w.0[19], 0);
        assert_eq!(&w.0[20..24], &[8, 8, 8, 8]);
        assert_eq!(w.0[19 + 17], 32);
    }

    #[test]
    fn parses_ipv6_acl_plan_lines() {
        let (tag, rule) = AclRule::parse_plan_line(
            "acl ml-r6 permit src any sport any dst 2001:db8::/32 proto any dport any",
        )
        .unwrap();
        assert_eq!(tag, "ml-r6");
        assert!(rule.is_ipv6());
        // `any` was promoted to the v6 wildcard.
        assert_eq!(rule.src, (IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0));
        assert_eq!(rule.dst, ("2001:db8::".parse::<IpAddr>().unwrap(), 32));

        // A bare IPv6 address is a /128 host prefix.
        let (_, rule) = AclRule::parse_plan_line(
            "acl ml-r6 permit src 2001:db8::1 sport any dst any proto any dport any",
        )
        .unwrap();
        assert_eq!(rule.src, ("2001:db8::1".parse::<IpAddr>().unwrap(), 128));
        assert_eq!(rule.dst, (IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0));

        // Mixed concrete families are not a rule.
        assert!(AclRule::parse_plan_line(
            "acl ml-r6 permit src 10.0.0.0/8 sport any dst 2001:db8::/32 proto any dport any"
        )
        .is_none());
    }

    #[test]
    fn acl_rule_wire_form_is_48_bytes_for_ipv6_too() {
        let (_, rule) = AclRule::parse_plan_line(
            "acl ml-r6 permit src any sport any dst 2001:db8::1/128 proto any dport any",
        )
        .unwrap();
        let mut w = BeWriter::default();
        rule.encode(&mut w);
        assert_eq!(w.0.len(), 48);
        assert_eq!(w.0[1], 1); // src prefix family: IP6
        assert_eq!(w.0[19], 1); // dst prefix family: IP6
        assert_eq!(
            &w.0[20..36],
            &"2001:db8::1".parse::<Ipv6Addr>().unwrap().octets()
        );
        assert_eq!(w.0[19 + 17], 128);
    }

    #[test]
    fn requirement_override_token_round_trips_and_validates() {
        // ML-03 plan token: canonical field order,
        // `none` for a non-binding ceiling, `-` for no
        // override.
        let over = RequirementOverride {
            max_delay_ms: Some(Some(120.0)),
            max_loss_pct: Some(None),
            max_jitter_ms: None,
            metric: Some(Metric::Delay),
        };
        assert_eq!(over.to_token(), "rtt=120,loss=none,metric=delay");
        assert_eq!(
            RequirementOverride::from_token("metric=delay,loss=none,rtt=120").unwrap(),
            Some(over)
        );
        assert_eq!(RequirementOverride::from_token("-").unwrap(), None);
        for bad in [
            "rtt=120,rtt=90",
            "bandwidth=100",
            "metric=score",
            "loss=101",
            "rtt=-1",
            "rtt=soon",
            "",
        ] {
            assert!(
                RequirementOverride::from_token(bad).is_err(),
                "{bad} must be rejected"
            );
        }
    }

    #[test]
    fn parses_show_policy_counters() {
        let line = "fwabf: policy id 3 acl 1 class default group 1 labels 7,9 matched 10 applied 8 dropped 1 fallback 1";
        let counters = parse_counters(line).unwrap();
        assert_eq!(
            counters,
            PolicyCounters {
                matched: 10,
                applied: 8,
                dropped: 1,
                fallback: 1
            }
        );
    }
}
