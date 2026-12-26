// SPDX-License-Identifier: AGPL-3.0-or-later
//! WAN default-route candidates (F60).
//!
//! The original rendered every WAN gateway into a host
//! default route (netplan `routes: - to: 0.0.0.0/0` with the
//! interface metric, DHCP defaults with a route metric) and
//! let the link monitor demote a failed WAN by adding
//! 2,000,000,000 to that route's metric. reflexion keeps the
//! forwarding semantics without taking the management host
//! route: the translator derives one candidate per WAN
//! gateway / learned gateway / operator default route, and
//! each data plane renders the same candidate set into its
//! forwarding FIB (VPP FIB directly, the kernel forwarding
//! table, or zebra-rs static routes on cradle).
//!
//! Runtime facts (monitor verdicts, carrier, learned DHCP /
//! RA gateways) live in an overlay file written by the
//! observers; they never write routes themselves. A change
//! asks the sync engine to re-converge, and the apply reads
//! the overlay to compute effective metrics — the single
//! applier stays the only route writer.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::IpAddr;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The original's link-monitor demotion watermark: a
/// monitored candidate whose family probe is down keeps its
/// route, at base metric + this value, so any healthy
/// candidate wins and an all-down set still forwards.
pub const MONITOR_DOWN_WATERMARK: u32 = 2_000_000_000;

/// Runtime overlay file name inside the agent state dir.
pub const RUNTIME_STATE_FILE: &str = "default-route-runtime.json";

/// Address family of a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultRouteFamily {
    /// IPv4 (`0.0.0.0/0`).
    Ipv4,
    /// IPv6 (`::/0`).
    Ipv6,
}

impl DefaultRouteFamily {
    /// The default prefix of this family.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Ipv4 => "0.0.0.0/0",
            Self::Ipv6 => "::/0",
        }
    }

    /// Short token for keys and plan rendering.
    pub fn token(self) -> &'static str {
        match self {
            Self::Ipv4 => "ipv4",
            Self::Ipv6 => "ipv6",
        }
    }

    /// Whether this is the IPv6 family.
    pub fn is_ipv6(self) -> bool {
        matches!(self, Self::Ipv6)
    }
}

/// Where a candidate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultRouteOrigin {
    /// A saved static WAN `gateway` / `gateway6`.
    StaticWan,
    /// A DHCP-learned IPv4 gateway on an assigned WAN.
    Dhcp,
    /// An RA / DHCPv6-learned IPv6 gateway on an assigned
    /// WAN without a static `gateway6`.
    Ra,
    /// A NetworkManager-learned gateway (LTE / WiFi).
    NetworkManager,
    /// An operator `add-route` default route (including
    /// tunnel defaults).
    Operator,
}

impl DefaultRouteOrigin {
    /// Short token for keys and plan rendering.
    pub fn token(self) -> &'static str {
        match self {
            Self::StaticWan => "static-wan",
            Self::Dhcp => "dhcp",
            Self::Ra => "ra",
            Self::NetworkManager => "network-manager",
            Self::Operator => "operator",
        }
    }

    /// Whether the nexthop is learned at runtime (DHCP /
    /// RA / NetworkManager) rather than saved.
    pub fn learned(self) -> bool {
        matches!(self, Self::Dhcp | Self::Ra | Self::NetworkManager)
    }
}

/// One default-route candidate in the desired state.
///
/// The base `metric` is the saved value; the effective
/// metric at apply time folds in the runtime overlay
/// (carrier exclusion, monitor watermark). `interface` is
/// the forwarding-plane egress name (VPP name, kernel
/// netdev, or tunnel loopback / routing host);
/// `host_interface` is the host netdev the learned gateway
/// and carrier are observed on, when one exists.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DefaultRouteCandidate {
    /// Address family.
    pub family: DefaultRouteFamily,
    /// Candidate origin.
    pub origin: DefaultRouteOrigin,
    /// Owning device id (WAN dev_id, or the operator
    /// route's device / tunnel host).
    pub dev_id: String,
    /// Saved nexthop; `None` for learned candidates and
    /// interface-only operator defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nexthop: Option<String>,
    /// Forwarding-plane egress interface name; empty when
    /// an operator default could not be bound.
    pub interface: String,
    /// Host netdev for learned-gateway / carrier
    /// observation, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_interface: Option<String>,
    /// Base metric (`0 <= metric < 2,000,000,000`).
    pub metric: u32,
    /// Link-monitor definition id, when monitored with a
    /// named definition; `None` with `monitored` means the
    /// built-in defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor_id: Option<String>,
    /// Whether the link monitor watches this candidate's
    /// WAN (`monitorInternet` present).
    #[serde(default)]
    pub monitored: bool,
}

impl DefaultRouteCandidate {
    /// Stable identity: family, origin, device, nexthop,
    /// egress interface.
    pub fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.family.token(),
            self.origin.token(),
            self.dev_id,
            self.nexthop.as_deref().unwrap_or(""),
            self.interface
        )
    }

    /// The nexthop to render: the saved value, or the
    /// learned value from the runtime overlay.
    pub fn effective_nexthop<'a>(&'a self, runtime: &'a RuntimeState) -> Option<&'a str> {
        if self.origin.learned() {
            runtime
                .learned
                .get(&self.key())
                .map(|learned| learned.nexthop.as_str())
        } else {
            self.nexthop.as_deref()
        }
    }

    /// The effective metric at apply time, or `None` when
    /// carrier-down excludes the candidate from selection.
    /// A monitored candidate whose family verdict is down
    /// takes the watermark; unmonitored and unobserved
    /// candidates keep their base metric.
    pub fn effective_metric(&self, runtime: &RuntimeState) -> Option<u32> {
        if runtime.carrier.get(&self.key()) == Some(&false) {
            return None;
        }
        let down = self.monitored
            && runtime.monitor.get(&monitor_key(&self.dev_id, self.family)) == Some(&false);
        Some(if down {
            self.metric + MONITOR_DOWN_WATERMARK
        } else {
            self.metric
        })
    }
}

/// Monitor overlay key for one device and family.
pub fn monitor_key(dev_id: &str, family: DefaultRouteFamily) -> String {
    format!("{dev_id}|{}", family.token())
}

/// A gateway learned from DHCP / RA / NetworkManager on an
/// assigned WAN's host interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnedGateway {
    /// Learned nexthop address.
    pub nexthop: String,
    /// Host interface it was learned on.
    pub interface: String,
}

/// Runtime overlay: observer-written facts the apply folds
/// into candidate selection. Absent entries are unobserved
/// and never demote or exclude a candidate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeState {
    /// Monitor verdicts by [`monitor_key`]: `true` up,
    /// `false` down.
    #[serde(default)]
    pub monitor: BTreeMap<String, bool>,
    /// Carrier by candidate key: `true` up, `false` down.
    #[serde(default)]
    pub carrier: BTreeMap<String, bool>,
    /// Learned gateways by candidate key.
    #[serde(default)]
    pub learned: BTreeMap<String, LearnedGateway>,
}

/// Loads the runtime overlay from the state directory. A
/// missing or unreadable file is an empty overlay (nothing
/// observed yet), never an apply failure.
pub fn load_runtime_state(state_dir: &Path) -> RuntimeState {
    let path = state_dir.join(RUNTIME_STATE_FILE);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Persists the runtime overlay atomically (stage, fsync,
/// rename), matching the agent's other state files.
pub fn save_runtime_state(state_dir: &Path, state: &RuntimeState) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = state_dir.join(RUNTIME_STATE_FILE);
    let staged = state_dir.join(format!("{RUNTIME_STATE_FILE}.tmp"));
    let text = serde_json::to_string(state).unwrap_or_else(|_| "{}".to_string());
    {
        let mut file = std::fs::File::create(&staged)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&staged, &path)
}

/// A candidate with its effective metric and rank. Equal
/// effective metrics share a rank (ECMP); ranks are dense
/// from 0 in ascending metric order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedCandidate<'a> {
    /// The candidate.
    pub candidate: &'a DefaultRouteCandidate,
    /// Effective metric after the runtime overlay.
    pub effective_metric: u32,
    /// Dense rank among the family's distinct metrics.
    pub rank: usize,
}

/// Ranks one family's candidates for rendering: carrier-
/// down candidates are excluded, the rest sort by
/// effective metric then key (deterministic), and equal
/// metrics share a rank.
pub fn rank_family<'a>(
    candidates: &'a [DefaultRouteCandidate],
    family: DefaultRouteFamily,
    runtime: &RuntimeState,
) -> Vec<RankedCandidate<'a>> {
    let mut ranked: Vec<RankedCandidate<'a>> = candidates
        .iter()
        .filter(|candidate| candidate.family == family)
        .filter_map(|candidate| {
            candidate
                .effective_metric(runtime)
                .map(|effective_metric| RankedCandidate {
                    candidate,
                    effective_metric,
                    rank: 0,
                })
        })
        .collect();
    ranked.sort_by(|a, b| {
        (a.effective_metric, a.candidate.key()).cmp(&(b.effective_metric, b.candidate.key()))
    });
    let mut rank = 0usize;
    let mut previous: Option<u32> = None;
    for entry in &mut ranked {
        if let Some(prev) = previous {
            if entry.effective_metric != prev {
                rank += 1;
            }
        }
        entry.rank = rank;
        previous = Some(entry.effective_metric);
    }
    ranked
}

/// The winning group of a ranked family: the rank-0
/// candidates (one, or several for ECMP).
pub fn winning_group<'a>(ranked: &'a [RankedCandidate<'a>]) -> Vec<&'a RankedCandidate<'a>> {
    ranked.iter().filter(|entry| entry.rank == 0).collect()
}

/// Validates a saved metric: it must leave room for the
/// monitor watermark without overflowing `u32`.
pub fn validate_metric(value: u64, context: &str) -> Result<u32, String> {
    if value >= u64::from(MONITOR_DOWN_WATERMARK) {
        return Err(format!(
            "{context}: metric {value} must be below {MONITOR_DOWN_WATERMARK} so the link-monitor watermark cannot overflow"
        ));
    }
    Ok(value as u32)
}

/// The family of a default prefix (`0.0.0.0/0` / `::/0`),
/// or `None` for any other prefix.
pub fn default_family(prefix: &str) -> Option<DefaultRouteFamily> {
    match prefix {
        "0.0.0.0/0" => Some(DefaultRouteFamily::Ipv4),
        "::/0" => Some(DefaultRouteFamily::Ipv6),
        _ => None,
    }
}

/// Whether an address literal is IPv6 link-local
/// (`fe80::/10`), which needs an egress interface beside
/// it wherever it is rendered.
pub fn is_link_local(address: &str) -> bool {
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V6(v6)) => {
            let segments = v6.segments();
            segments[0] & 0xffc0 == 0xfe80
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        family: DefaultRouteFamily,
        dev_id: &str,
        nexthop: Option<&str>,
        metric: u32,
        monitored: bool,
    ) -> DefaultRouteCandidate {
        DefaultRouteCandidate {
            family,
            origin: if nexthop.is_some() {
                DefaultRouteOrigin::StaticWan
            } else {
                DefaultRouteOrigin::Dhcp
            },
            dev_id: dev_id.to_string(),
            nexthop: nexthop.map(str::to_string),
            interface: format!("{dev_id}-if"),
            host_interface: Some(format!("{dev_id}-host")),
            metric,
            monitor_id: None,
            monitored,
        }
    }

    #[test]
    fn monitor_down_takes_the_watermark_and_all_down_still_ranks() {
        let wan1 = candidate(
            DefaultRouteFamily::Ipv4,
            "wan1",
            Some("192.0.2.1"),
            100,
            true,
        );
        let wan2 = candidate(
            DefaultRouteFamily::Ipv4,
            "wan2",
            Some("198.51.100.1"),
            200,
            true,
        );
        let candidates = vec![wan1, wan2];
        let mut runtime = RuntimeState::default();
        runtime
            .monitor
            .insert(monitor_key("wan1", DefaultRouteFamily::Ipv4), false);
        let ranked = rank_family(&candidates, DefaultRouteFamily::Ipv4, &runtime);
        assert_eq!(ranked[0].candidate.dev_id, "wan2");
        assert_eq!(ranked[1].effective_metric, 100 + MONITOR_DOWN_WATERMARK);
        runtime
            .monitor
            .insert(monitor_key("wan2", DefaultRouteFamily::Ipv4), false);
        let ranked = rank_family(&candidates, DefaultRouteFamily::Ipv4, &runtime);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].candidate.dev_id, "wan1");
    }

    #[test]
    fn equal_metrics_share_a_rank_and_carrier_down_excludes() {
        let wan1 = candidate(
            DefaultRouteFamily::Ipv6,
            "wan1",
            Some("2001:db8::1"),
            100,
            false,
        );
        let wan2 = candidate(
            DefaultRouteFamily::Ipv6,
            "wan2",
            Some("2001:db8:1::1"),
            100,
            false,
        );
        let wan3 = candidate(
            DefaultRouteFamily::Ipv6,
            "wan3",
            Some("2001:db8:2::1"),
            300,
            false,
        );
        let candidates = vec![wan1, wan2, wan3];
        let runtime = RuntimeState::default();
        let ranked = rank_family(&candidates, DefaultRouteFamily::Ipv6, &runtime);
        assert_eq!(winning_group(&ranked).len(), 2);
        assert_eq!(ranked[2].rank, 1);
        let mut runtime = RuntimeState::default();
        runtime.carrier.insert(candidates[0].key(), false);
        let ranked = rank_family(&candidates, DefaultRouteFamily::Ipv6, &runtime);
        assert_eq!(ranked.len(), 2);
        assert_eq!(winning_group(&ranked).len(), 1);
    }

    #[test]
    fn unmonitored_and_unobserved_candidates_keep_their_metric() {
        let unmonitored = candidate(
            DefaultRouteFamily::Ipv4,
            "wan1",
            Some("192.0.2.1"),
            100,
            false,
        );
        let unobserved = candidate(
            DefaultRouteFamily::Ipv4,
            "wan2",
            Some("198.51.100.1"),
            200,
            true,
        );
        let mut runtime = RuntimeState::default();
        runtime
            .monitor
            .insert(monitor_key("wan1", DefaultRouteFamily::Ipv4), false);
        assert_eq!(unmonitored.effective_metric(&runtime), Some(100));
        assert_eq!(unobserved.effective_metric(&runtime), Some(200));
        runtime
            .monitor
            .insert(monitor_key("wan2", DefaultRouteFamily::Ipv6), false);
        assert_eq!(unobserved.effective_metric(&runtime), Some(200));
    }

    #[test]
    fn learned_nexthop_comes_from_the_overlay() {
        let learned = candidate(DefaultRouteFamily::Ipv4, "wan1", None, 100, false);
        let mut runtime = RuntimeState::default();
        assert_eq!(learned.effective_nexthop(&runtime), None);
        runtime.learned.insert(
            learned.key(),
            LearnedGateway {
                nexthop: "203.0.113.1".to_string(),
                interface: "wan1-host".to_string(),
            },
        );
        assert_eq!(learned.effective_nexthop(&runtime), Some("203.0.113.1"));
    }

    #[test]
    fn metric_validation_and_prefix_helpers() {
        assert_eq!(validate_metric(0, "x"), Ok(0));
        assert_eq!(
            validate_metric(u64::from(MONITOR_DOWN_WATERMARK) - 1, "x"),
            Ok(MONITOR_DOWN_WATERMARK - 1)
        );
        assert!(validate_metric(u64::from(MONITOR_DOWN_WATERMARK), "x").is_err());
        assert_eq!(default_family("0.0.0.0/0"), Some(DefaultRouteFamily::Ipv4));
        assert_eq!(default_family("::/0"), Some(DefaultRouteFamily::Ipv6));
        assert_eq!(default_family("10.0.0.0/8"), None);
        assert!(is_link_local("fe80::1"));
        assert!(is_link_local("febf::1"));
        assert!(!is_link_local("fec0::1"));
        assert!(!is_link_local("2001:db8::1"));
        assert!(!is_link_local("192.0.2.1"));
    }
}

/// Kernel forwarding table for plain-DIA candidates. The
/// kernel multilink steering band is tables 200..=252;
/// 199 is the candidate table, reserved the same way.
pub const KERNEL_FORWARDING_TABLE: u32 = 199;
/// Policy-rule priority for forwarding ingress. Kernel
/// multilink steering rules sit at 20000+, so steering
/// wins and plain fallback reaches this rule.
pub const KERNEL_FORWARDING_RULE_PRIORITY: u32 = 21000;

/// One VPP FIB path for a candidate: preference is the
/// dense rank of the effective metric (equal metrics share
/// a preference and ECMP), capped at the u8 path field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VppPath {
    /// Address family.
    pub family: DefaultRouteFamily,
    /// Nexthop address; `None` is an interface-only path.
    pub nexthop: Option<String>,
    /// VPP egress interface name.
    pub interface: String,
    /// Path preference (rank of the effective metric).
    pub preference: u8,
    /// Candidate key this path came from (record keeping).
    pub key: String,
}

/// The VPP paths for a candidate set plus operator notes
/// for candidates that cannot render yet (learned gateway
/// not observed, unbound interface, rank overflow).
pub fn vpp_paths(
    candidates: &[DefaultRouteCandidate],
    runtime: &RuntimeState,
) -> (Vec<VppPath>, Vec<String>) {
    let mut paths = Vec::new();
    let mut notes = Vec::new();
    for family in [DefaultRouteFamily::Ipv4, DefaultRouteFamily::Ipv6] {
        for ranked in rank_family(candidates, family, runtime) {
            let candidate = ranked.candidate;
            if candidate.interface.is_empty() {
                notes.push(format!(
                    "default-route candidate {} has no bound egress interface; not rendered into the VPP FIB",
                    candidate.key()
                ));
                continue;
            }
            let nexthop = candidate.effective_nexthop(runtime);
            if candidate.origin.learned() && nexthop.is_none() {
                notes.push(format!(
                    "default-route candidate {}: no learned gateway observed yet; not rendered into the VPP FIB",
                    candidate.key()
                ));
                continue;
            }
            if ranked.rank > 254 {
                notes.push(format!(
                    "default-route candidate {}: more than 255 distinct effective metrics; preference capped at 254",
                    candidate.key()
                ));
            }
            paths.push(VppPath {
                family,
                nexthop: nexthop.map(str::to_string),
                interface: candidate.interface.clone(),
                preference: ranked.rank.min(254) as u8,
                key: candidate.key(),
            });
        }
    }
    (paths, notes)
}

/// One kernel route row, normalized from `ip -json route`
/// output or built as desired state for the forwarding
/// table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KernelRoute {
    /// Address family.
    pub family: DefaultRouteFamily,
    /// Destination prefix (`default` normalized to the
    /// family default prefix).
    pub prefix: String,
    /// Nexthop address, when the route has one.
    pub nexthop: Option<String>,
    /// Egress device.
    pub dev: String,
    /// Route metric.
    pub metric: u32,
    /// Kernel protocol token (`kernel`, `static`, `dhcp`,
    /// `ra`, ...), empty for desired rows.
    pub protocol: String,
}

impl KernelRoute {
    fn identity(&self) -> (DefaultRouteFamily, &str, Option<&str>, &str, u32) {
        (
            self.family,
            &self.prefix,
            self.nexthop.as_deref(),
            &self.dev,
            self.metric,
        )
    }
}

/// Parses `ip -json route show` output (one family) into
/// normalized rows. Multipath entries expand to one row
/// per nexthop. Unparseable input yields no rows; callers
/// treat that as "nothing observed", never as desired
/// state.
pub fn parse_kernel_routes(text: &str, family: DefaultRouteFamily) -> Vec<KernelRoute> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let Some(entries) = value.as_array() else {
        return Vec::new();
    };
    let mut routes = Vec::new();
    for entry in entries {
        let Some(dst) = entry.get("dst").and_then(|v| v.as_str()) else {
            continue;
        };
        let prefix = if dst == "default" {
            family.prefix().to_string()
        } else if dst.contains('/') {
            dst.to_string()
        } else {
            format!("{dst}/{}", if family.is_ipv6() { 128 } else { 32 })
        };
        let metric = entry
            .get("metric")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32;
        let protocol = entry
            .get("protocol")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(nexthops) = entry.get("nexthops").and_then(|v| v.as_array()) {
            for hop in nexthops {
                let Some(dev) = hop.get("dev").and_then(|v| v.as_str()) else {
                    continue;
                };
                routes.push(KernelRoute {
                    family,
                    prefix: prefix.clone(),
                    nexthop: hop
                        .get("gateway")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    dev: dev.to_string(),
                    metric,
                    protocol: protocol.clone(),
                });
            }
        } else if let Some(dev) = entry.get("dev").and_then(|v| v.as_str()) {
            routes.push(KernelRoute {
                family,
                prefix,
                nexthop: entry
                    .get("gateway")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                dev: dev.to_string(),
                metric,
                protocol,
            });
        }
    }
    routes.sort();
    routes.dedup();
    routes
}

/// Whether `prefix` (CIDR or bare host address) covers
/// `nexthop`. Unparseable input covers nothing.
fn prefix_covers(prefix: &str, nexthop: &str) -> bool {
    use std::net::IpAddr;
    let Ok(nexthop) = nexthop.parse::<IpAddr>() else {
        return false;
    };
    let (network, len) = match prefix.split_once('/') {
        Some((network, len)) => match len.parse::<u32>() {
            Ok(len) => (network, len),
            Err(_) => return false,
        },
        None => (prefix, if nexthop.is_ipv4() { 32 } else { 128 }),
    };
    let Ok(network) = network.parse::<IpAddr>() else {
        return false;
    };
    match (network, nexthop) {
        (IpAddr::V4(network), IpAddr::V4(nexthop)) => {
            len <= 32 && {
                let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
                u32::from(network) & mask == u32::from(nexthop) & mask
            }
        }
        (IpAddr::V6(network), IpAddr::V6(nexthop)) => {
            len <= 128 && {
                let mask = if len == 0 {
                    0
                } else {
                    u128::MAX << (128 - len)
                };
                u128::from(network) & mask == u128::from(nexthop) & mask
            }
        }
        _ => false,
    }
}

/// The learned gateway for one candidate from observed
/// main-table routes: the lowest-metric DHCP/RA default
/// route on the candidate's host interface whose
/// nexthop is covered by a connected (gateway-less,
/// non-default) route on the same device. Operator and
/// routing-daemon defaults (`static`, `zebra`, `bgp`,
/// `ospf`) are never learned candidates.
///
/// The coverage condition is finding F67's guard: a
/// learned default with no connected route behind it
/// means the lease's address has not landed (or the
/// shape was injected without one), so the egress
/// interface has no source address for ARP/ND and the
/// candidate would win and blackhole. Withholding it
/// keeps the standby candidate winning until the
/// address appears, when the overlay change
/// re-converges and the learned candidate actuates.
pub fn learned_gateway(
    candidate: &DefaultRouteCandidate,
    main_routes: &[KernelRoute],
) -> Option<LearnedGateway> {
    let host = candidate.host_interface.as_deref()?;
    main_routes
        .iter()
        .filter(|route| {
            route.family == candidate.family
                && route.prefix == candidate.family.prefix()
                && route.dev == host
                && matches!(route.protocol.as_str(), "dhcp" | "ra")
        })
        .filter(|route| {
            route.nexthop.as_deref().is_some_and(|nexthop| {
                main_routes.iter().any(|connected| {
                    connected.family == candidate.family
                        && connected.dev == host
                        && connected.nexthop.is_none()
                        && connected.prefix != candidate.family.prefix()
                        && prefix_covers(&connected.prefix, nexthop)
                })
            })
        })
        .min_by_key(|route| route.metric)
        .and_then(|route| {
            route.nexthop.as_ref().map(|nexthop| LearnedGateway {
                nexthop: nexthop.clone(),
                interface: host.to_string(),
            })
        })
}

/// Desired kernel forwarding-table rows: every candidate
/// at its effective metric, plus a mirror of the main
/// table's non-default routes (connected, tunnel,
/// operator and dynamic routes) so forwarded traffic
/// keeps its destination-specific routes. The management
/// interface's routes and the main defaults never mirror:
/// the host management default is not the forwarding
/// default.
pub fn kernel_forwarding_routes(
    candidates: &[DefaultRouteCandidate],
    runtime: &RuntimeState,
    main_routes: &[KernelRoute],
    management: Option<&str>,
) -> (Vec<KernelRoute>, Vec<String>) {
    let mut routes: Vec<KernelRoute> = Vec::new();
    let mut notes = Vec::new();
    for route in main_routes {
        if route.prefix == route.family.prefix() {
            continue;
        }
        if Some(route.dev.as_str()) == management {
            continue;
        }
        if matches!(route.protocol.as_str(), "local" | "cache") {
            continue;
        }
        let mut mirrored = route.clone();
        mirrored.protocol = String::new();
        if !routes.contains(&mirrored) {
            routes.push(mirrored);
        }
    }
    for family in [DefaultRouteFamily::Ipv4, DefaultRouteFamily::Ipv6] {
        for ranked in rank_family(candidates, family, runtime) {
            let candidate = ranked.candidate;
            let dev = candidate
                .host_interface
                .clone()
                .unwrap_or_else(|| candidate.interface.clone());
            if dev.is_empty() {
                notes.push(format!(
                    "default-route candidate {} has no bound egress interface; not rendered into the kernel forwarding table",
                    candidate.key()
                ));
                continue;
            }
            let nexthop = candidate.effective_nexthop(runtime);
            if candidate.origin.learned() && nexthop.is_none() {
                notes.push(format!(
                    "default-route candidate {}: no learned gateway observed yet; not rendered into the kernel forwarding table",
                    candidate.key()
                ));
                continue;
            }
            routes.push(KernelRoute {
                family,
                prefix: family.prefix().to_string(),
                nexthop: nexthop.map(str::to_string),
                dev,
                metric: ranked.effective_metric,
                protocol: String::new(),
            });
        }
    }
    routes.sort();
    routes.dedup();
    (routes, notes)
}

/// `ip route` argv rows converging the forwarding table
/// from `current` to `desired`: stale rows delete first,
/// then every desired row replaces (idempotent). Rows are
/// compared by identity; the protocol token is not part
/// of it.
pub fn kernel_route_commands(desired: &[KernelRoute], current: &[KernelRoute]) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    for route in current {
        if !desired
            .iter()
            .any(|want| want.identity() == route.identity())
        {
            commands.push(kernel_route_argv("del", route));
        }
    }
    for route in desired {
        commands.push(kernel_route_argv("replace", route));
    }
    commands
}

fn kernel_route_argv(verb: &str, route: &KernelRoute) -> Vec<String> {
    let mut argv = vec!["ip".to_string()];
    if route.family.is_ipv6() {
        argv.push("-6".to_string());
    }
    argv.push("route".to_string());
    argv.push(verb.to_string());
    argv.push(route.prefix.clone());
    if let Some(nexthop) = &route.nexthop {
        argv.push("via".to_string());
        argv.push(nexthop.clone());
        // The gateway may sit outside the mirrored
        // connected set during convergence; the egress
        // device is explicit, so on-link is the intent
        // (the zebra-rs static form installs the same
        // way, measured in the F60 probe).
        argv.push("onlink".to_string());
    }
    argv.push("dev".to_string());
    argv.push(route.dev.clone());
    argv.push("table".to_string());
    argv.push(KERNEL_FORWARDING_TABLE.to_string());
    argv.push("metric".to_string());
    argv.push(route.metric.to_string());
    argv
}

/// Parses `ip rule show` output for this agent's
/// forwarding rules: `(family, ingress interface)` pairs
/// at the forwarding priority looking up the forwarding
/// table.
pub fn parse_forwarding_rules(
    text: &str,
    family: DefaultRouteFamily,
) -> Vec<(DefaultRouteFamily, String)> {
    let mut rules = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((priority, rest)) = line.split_once(':') else {
            continue;
        };
        if priority.trim().parse::<u32>() != Ok(KERNEL_FORWARDING_RULE_PRIORITY) {
            continue;
        }
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        let mut ingress = None;
        let mut lookup = None;
        let mut idx = 0;
        while idx + 1 < tokens.len() {
            match tokens[idx] {
                "iif" => ingress = Some(tokens[idx + 1].to_string()),
                "lookup" => lookup = Some(tokens[idx + 1].to_string()),
                _ => {}
            }
            idx += 1;
        }
        if lookup.as_deref() == Some(&KERNEL_FORWARDING_TABLE.to_string()) {
            if let Some(ingress) = ingress {
                rules.push((family, ingress));
            }
        }
    }
    rules.sort();
    rules.dedup();
    rules
}

/// `ip rule` argv rows converging the forwarding ingress
/// rules from `current` to `desired` interfaces (both
/// families; an interface with no candidate family still
/// gets both rules so return traffic keeps its table).
pub fn kernel_rule_commands(
    desired_interfaces: &[String],
    current: &[(DefaultRouteFamily, String)],
) -> Vec<Vec<String>> {
    let mut desired: Vec<(DefaultRouteFamily, String)> = Vec::new();
    for interface in desired_interfaces {
        for family in [DefaultRouteFamily::Ipv4, DefaultRouteFamily::Ipv6] {
            desired.push((family, interface.clone()));
        }
    }
    desired.sort();
    desired.dedup();
    let mut commands = Vec::new();
    for (family, interface) in current {
        if !desired.contains(&(*family, interface.clone())) {
            commands.push(kernel_rule_argv("del", *family, interface));
        }
    }
    for (family, interface) in &desired {
        if !current.contains(&(*family, interface.clone())) {
            commands.push(kernel_rule_argv("add", *family, interface));
        }
    }
    commands
}

fn kernel_rule_argv(verb: &str, family: DefaultRouteFamily, interface: &str) -> Vec<String> {
    let mut argv = vec!["ip".to_string()];
    if family.is_ipv6() {
        argv.push("-6".to_string());
    }
    argv.push("rule".to_string());
    argv.push(verb.to_string());
    argv.push("pref".to_string());
    argv.push(KERNEL_FORWARDING_RULE_PRIORITY.to_string());
    argv.push("iif".to_string());
    argv.push(interface.to_string());
    argv.push("lookup".to_string());
    argv.push(KERNEL_FORWARDING_TABLE.to_string());
    argv
}

/// Renders the candidate set as zebra-rs static-route
/// YAML entries (cradle), one entry per family with every
/// candidate as a nexthop carrying its effective metric.
/// The pinned zebra-rs model has no interface leaf on a
/// static nexthop (measured: `unknown key interface`), so
/// a link-local candidate renders address-only and zebra
/// resolves the egress from its FIB; two candidates with
/// the same nexthop address collapse to the better
/// metric with a note, because the model keys nexthops by
/// address.
pub fn zebra_candidate_entries(
    candidates: &[DefaultRouteCandidate],
    runtime: &RuntimeState,
) -> (Vec<(DefaultRouteFamily, Vec<String>)>, Vec<String>) {
    let mut entries = Vec::new();
    let mut notes = Vec::new();
    for family in [DefaultRouteFamily::Ipv4, DefaultRouteFamily::Ipv6] {
        let mut hops: Vec<(String, u32)> = Vec::new();
        // Winning group only: zebra-rs installs one
        // metric group per prefix (measured source
        // behaviour: later groups keep only their first
        // nexthop), so rendering backups would silently
        // drop ECMP members. Backups stay in the
        // candidate set; a monitor/carrier change
        // re-converges and renders the new winner.
        for ranked in rank_family(candidates, family, runtime) {
            if ranked.rank > 0 {
                notes.push(format!(
                    "default-route candidate {}: backup at effective metric {}; zebra-rs renders the winning group only, re-convergence promotes it on failure",
                    ranked.candidate.key(),
                    ranked.effective_metric
                ));
                continue;
            }
            let candidate = ranked.candidate;
            let Some(nexthop) = candidate.effective_nexthop(runtime) else {
                notes.push(format!(
                    "default-route candidate {}: no {} gateway to render into zebra-rs yet",
                    candidate.key(),
                    if candidate.origin.learned() {
                        "learned"
                    } else {
                        "saved"
                    }
                ));
                continue;
            };
            if let Some(existing) = hops.iter_mut().find(|(addr, _)| addr == nexthop) {
                notes.push(format!(
                    "default-route candidate {}: nexthop {nexthop} already rendered for {} (the zebra-rs model keys nexthops by address and has no interface leaf); keeping the better metric",
                    candidate.key(),
                    family.prefix()
                ));
                existing.1 = existing.1.min(ranked.effective_metric);
                continue;
            }
            hops.push((nexthop.to_string(), ranked.effective_metric));
        }
        if hops.is_empty() {
            continue;
        }
        let mut lines = vec![format!("      - prefix: {}", family.prefix())];
        lines.push("        nexthop:".to_string());
        for (nexthop, metric) in hops {
            lines.push(format!("        - address: {nexthop}"));
            lines.push(format!("          metric: {metric}"));
        }
        entries.push((family, lines));
    }
    (entries, notes)
}

/// The forwarding VRF name on the cradle plane
/// (finding F66): forwarding interfaces and routes
/// live in this VRF so the management default route
/// in the default VRF never competes with the
/// candidates. Shared by the translator, the merges
/// and the observer's learned-gateway table read.
pub const FORWARDING_VRF: &str = "fwd";

/// Whether a zebra-rs document declares the forwarding
/// VRF at the top level (finding F71): an indent-0
/// `vrf:` section whose list carries `- name: fwd` at
/// indent 0. Nested references (`router/static/vrf:`,
/// `router/ospf/vrf:`, `router/bgp/vrf:` at indent 4,
/// and the `vrf: fwd` port leaf) do not declare
/// anything — a document carrying only those references
/// a VRF that was never declared, which is exactly the
/// retract shape that wedged tranche 30's recovery
/// apply. The declaration lives in the plan's
/// `system_config`; the references live in
/// `routing_yaml`, so every consumer must say which of
/// the two it is looking at instead of matching a
/// trimmed `vrf:` anywhere.
pub(crate) fn declares_forwarding_vrf<'a>(lines: impl IntoIterator<Item = &'a str>) -> bool {
    let mut in_vrf_section = false;
    for line in lines {
        if line == "vrf:" {
            in_vrf_section = true;
            continue;
        }
        if in_vrf_section {
            if line == format!("- name: {FORWARDING_VRF}") {
                return true;
            }
            // The section ends at the first line that is
            // not one of its indent-0 list entries.
            if !line.starts_with("- name: ") {
                in_vrf_section = false;
            }
        }
    }
    false
}

/// Whether a `routing_yaml` document references the
/// forwarding VRF in the nested per-VRF form (finding
/// F71): a `vrf:` key at indent 4 under
/// `router/{static,ospf,bgp}`. This is the merge
/// target signal for candidate and steering routes —
/// the top-level declaration is not part of
/// `routing_yaml` (it rides `system_config`), so
/// matching it here would be matching a line the
/// merges never see, and matching a trimmed `vrf:`
/// anywhere conflates the two.
pub(crate) fn has_nested_vrf_reference(lines: &[String]) -> bool {
    lines
        .iter()
        .any(|line| line.len() - line.trim_start().len() == 4 && line.trim() == "vrf:")
}

/// Merges candidate entries into a zebra-rs document's
/// `router/static/{ipv4,ipv6}/route` lists (or the
/// per-VRF lists when the document references the
/// forwarding VRF in the nested form, findings
/// F66/F71), replacing an
/// existing default entry in the same family (the
/// candidate set is the default's owner on cradle; a
/// steering selection merges after this and may replace
/// it again). Creates the sections that do not exist.
pub fn merge_zebra_candidates(
    base: &[String],
    candidates: &[DefaultRouteCandidate],
    runtime: &RuntimeState,
) -> (Vec<String>, Vec<String>) {
    let (entries, notes) = zebra_candidate_entries(candidates, runtime);
    let mut lines: Vec<String> = base.to_vec();
    // F66: a routing document referencing the
    // forwarding VRF in the nested per-VRF form takes
    // candidates under
    // `router/static/vrf[name=fwd]/{ipv4,ipv6}/route`,
    // two indent levels deeper. The top-level
    // declaration rides `system_config`, not this
    // document (F71), so the nested reference at
    // indent 4 is the signal.
    let vrf_form = has_nested_vrf_reference(&lines);
    let shift = if vrf_form { 2 } else { 0 };
    for (family, entry) in entries {
        let entry: Vec<String> = entry
            .into_iter()
            .map(|line| format!("{}{line}", " ".repeat(shift)))
            .collect();
        let family_key = if family.is_ipv6() { "ipv6:" } else { "ipv4:" };
        let router = match find_yaml_line(&lines, 0, lines.len(), 0, "router:") {
            Some(idx) => idx,
            None => {
                lines.push("router:".to_string());
                lines.len() - 1
            }
        };
        let router_end = yaml_block_end(&lines, router, 0);
        let static_idx = match find_yaml_line(&lines, router + 1, router_end, 2, "static:") {
            Some(idx) => idx,
            None => {
                lines.insert(router_end, "  static:".to_string());
                router_end
            }
        };
        let static_end = yaml_block_end(&lines, static_idx, 2);
        // The family list's parent: `static:` itself, or
        // the forwarding VRF's entry under `static/vrf:`.
        let (parent_idx, parent_indent) = if vrf_form {
            let vrf_idx = match find_yaml_line(&lines, static_idx + 1, static_end, 4, "vrf:") {
                Some(idx) => idx,
                None => {
                    lines.insert(static_end, "    vrf:".to_string());
                    static_end
                }
            };
            let vrf_end = yaml_block_end(&lines, vrf_idx, 3);
            let name_line = format!("- name: {FORWARDING_VRF}");
            let entry_idx = match find_yaml_line(&lines, vrf_idx + 1, vrf_end, 4, &name_line) {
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
        let parent_end = yaml_block_end(&lines, parent_idx, parent_indent - 1);
        let family_indent = parent_indent + 2;
        let family_idx = match find_yaml_line(
            &lines,
            parent_idx + 1,
            parent_end,
            family_indent,
            family_key,
        ) {
            Some(idx) => idx,
            None => {
                lines.insert(
                    parent_end,
                    format!("{}{family_key}", " ".repeat(family_indent)),
                );
                parent_end
            }
        };
        let family_end = yaml_block_end(&lines, family_idx, family_indent);
        let route_indent = family_indent + 2;
        let route_idx =
            match find_yaml_line(&lines, family_idx + 1, family_end, route_indent, "route:") {
                Some(idx) => idx,
                None => {
                    lines.insert(family_end, format!("{}route:", " ".repeat(route_indent)));
                    family_end
                }
            };
        let route_end = yaml_block_end(&lines, route_idx, route_indent - 1);
        let prefix_line = format!("- prefix: {}", family.prefix());
        if let Some(existing) =
            find_yaml_line(&lines, route_idx + 1, route_end, route_indent, &prefix_line)
        {
            let entry_end = (existing + 1..route_end)
                .find(|&idx| {
                    let line = &lines[idx];
                    line.len() - line.trim_start().len() == route_indent
                        && line.trim_start().starts_with("- prefix:")
                })
                .unwrap_or(route_end);
            lines.drain(existing..entry_end);
        }
        let insert_at = yaml_block_end(&lines, route_idx, route_indent - 1);
        for (offset, line) in entry.into_iter().enumerate() {
            lines.insert(insert_at + offset, line);
        }
    }
    (lines, notes)
}

fn find_yaml_line(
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

fn yaml_block_end(lines: &[String], start: usize, indent: usize) -> usize {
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

#[cfg(test)]
mod render_tests {
    use super::*;

    fn wan(
        family: DefaultRouteFamily,
        dev_id: &str,
        nexthop: Option<&str>,
        metric: u32,
    ) -> DefaultRouteCandidate {
        DefaultRouteCandidate {
            family,
            origin: if nexthop.is_some() {
                DefaultRouteOrigin::StaticWan
            } else {
                DefaultRouteOrigin::Ra
            },
            dev_id: dev_id.to_string(),
            nexthop: nexthop.map(str::to_string),
            interface: format!("{dev_id}-vpp"),
            host_interface: Some(format!("{dev_id}-host")),
            metric,
            monitor_id: None,
            monitored: false,
        }
    }

    #[test]
    fn vpp_paths_rank_by_metric_and_skip_unlearned() {
        let candidates = vec![
            wan(DefaultRouteFamily::Ipv4, "wan1", Some("192.0.2.1"), 200),
            wan(DefaultRouteFamily::Ipv4, "wan2", Some("198.51.100.1"), 100),
            wan(DefaultRouteFamily::Ipv6, "wan1", None, 100),
        ];
        let (paths, notes) = vpp_paths(&candidates, &RuntimeState::default());
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0].interface, "wan2-vpp");
        assert_eq!(paths[0].preference, 0);
        assert_eq!(paths[1].preference, 1);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("no learned gateway"));
    }

    #[test]
    fn kernel_table_mirrors_non_defaults_and_never_management() {
        let main = parse_kernel_routes(
            r#"[
              {"dst":"default","gateway":"192.0.2.1","dev":"wan1-host","protocol":"dhcp","metric":100},
              {"dst":"default","gateway":"203.0.113.1","dev":"mgmt0","protocol":"dhcp","metric":50},
              {"dst":"192.0.2.0/24","dev":"wan1-host","protocol":"kernel","scope":"link"},
              {"dst":"10.50.0.0/16","gateway":"10.10.1.2","dev":"fwg1","protocol":"static","metric":0},
              {"dst":"172.16.0.0/12","gateway":"203.0.113.1","dev":"mgmt0","protocol":"static"}
            ]"#,
            DefaultRouteFamily::Ipv4,
        );
        let candidates = vec![wan(
            DefaultRouteFamily::Ipv4,
            "wan1",
            Some("192.0.2.1"),
            100,
        )];
        let (routes, notes) =
            kernel_forwarding_routes(&candidates, &RuntimeState::default(), &main, Some("mgmt0"));
        assert!(notes.is_empty());
        let prefixes: Vec<&str> = routes.iter().map(|r| r.prefix.as_str()).collect();
        assert_eq!(prefixes, ["0.0.0.0/0", "10.50.0.0/16", "192.0.2.0/24"]);
        let commands = kernel_route_commands(&routes, &[]);
        assert!(commands
            .iter()
            .all(|argv| argv.contains(&"199".to_string())));
        assert!(commands[0].contains(&"onlink".to_string()));
    }

    #[test]
    fn nhid_form_routes_still_carry_the_gateway() {
        // F64 check, measured against iproute2 6.1.0
        // in a network namespace: a default route
        // installed through a nexthop id (the
        // systemd-networkd DHCP/RA shape) still
        // renders `gateway` and `dev` beside `nhid` in
        // `ip -json route` output, both families, so
        // the learned-gateway pickup needs no nexthop
        // resolution of its own.
        let main4 = parse_kernel_routes(
            r#"[{"dst":"default","nhid":42,"gateway":"192.0.2.1","dev":"wan0","protocol":"dhcp","metric":100,"flags":[]},{"dst":"192.0.2.0/24","dev":"wan0","protocol":"kernel","scope":"link","prefsrc":"192.0.2.2","flags":[]}]"#,
            DefaultRouteFamily::Ipv4,
        );
        let candidate4 = DefaultRouteCandidate {
            host_interface: Some("wan0".to_string()),
            ..wan(DefaultRouteFamily::Ipv4, "wan1", None, 100)
        };
        assert_eq!(
            learned_gateway(&candidate4, &main4).unwrap().nexthop,
            "192.0.2.1"
        );
        let main6 = parse_kernel_routes(
            r#"[{"dst":"default","nhid":43,"gateway":"fe80::1","dev":"wan0","protocol":"ra","metric":100,"flags":[],"pref":"medium"},{"dst":"fe80::/64","dev":"wan0","protocol":"kernel","scope":"link","flags":[]}]"#,
            DefaultRouteFamily::Ipv6,
        );
        let candidate6 = DefaultRouteCandidate {
            host_interface: Some("wan0".to_string()),
            ..wan(DefaultRouteFamily::Ipv6, "wan1", None, 100)
        };
        assert_eq!(
            learned_gateway(&candidate6, &main6).unwrap().nexthop,
            "fe80::1"
        );
    }

    #[test]
    fn learned_gateway_takes_only_dhcp_or_ra_defaults() {
        let candidate = wan(DefaultRouteFamily::Ipv6, "wan1", None, 100);
        let main = parse_kernel_routes(
            r#"[
              {"dst":"default","gateway":"2001:db8::1","dev":"wan1-host","protocol":"static","metric":10},
              {"dst":"default","gateway":"fe80::1","dev":"wan1-host","protocol":"ra","metric":100},
              {"dst":"default","gateway":"fe80::2","dev":"wan2-host","protocol":"ra","metric":50},
              {"dst":"fe80::/64","dev":"wan1-host","protocol":"kernel","scope":"link"}
            ]"#,
            DefaultRouteFamily::Ipv6,
        );
        let learned = learned_gateway(&candidate, &main).unwrap();
        assert_eq!(learned.nexthop, "fe80::1");
    }

    #[test]
    fn kernel_route_and_rule_argv_are_exact() {
        // F62: the forwarding-table argv is pinned
        // whole — verb, prefix, via/onlink, dev,
        // table, metric, and the family flag's place —
        // because a fake accepting any order masks a
        // misplaced argument iproute2 rejects (the
        // F59 shape).
        let desired = vec![
            KernelRoute {
                family: DefaultRouteFamily::Ipv4,
                prefix: "0.0.0.0/0".to_string(),
                nexthop: Some("192.0.2.1".to_string()),
                dev: "wan0".to_string(),
                metric: 100,
                protocol: String::new(),
            },
            KernelRoute {
                family: DefaultRouteFamily::Ipv6,
                prefix: "::/0".to_string(),
                nexthop: Some("fe80::1".to_string()),
                dev: "wan0".to_string(),
                metric: 200,
                protocol: String::new(),
            },
            KernelRoute {
                family: DefaultRouteFamily::Ipv4,
                prefix: "192.0.2.0/24".to_string(),
                nexthop: None,
                dev: "wan0".to_string(),
                metric: 0,
                protocol: String::new(),
            },
        ];
        let stale = vec![KernelRoute {
            family: DefaultRouteFamily::Ipv6,
            prefix: "2001:db8::/32".to_string(),
            nexthop: Some("fe80::9".to_string()),
            dev: "wan9".to_string(),
            metric: 50,
            protocol: String::new(),
        }];
        assert_eq!(
            kernel_route_commands(&desired, &stale),
            vec![
                vec![
                    "ip",
                    "-6",
                    "route",
                    "del",
                    "2001:db8::/32",
                    "via",
                    "fe80::9",
                    "onlink",
                    "dev",
                    "wan9",
                    "table",
                    "199",
                    "metric",
                    "50",
                ],
                vec![
                    "ip",
                    "route",
                    "replace",
                    "0.0.0.0/0",
                    "via",
                    "192.0.2.1",
                    "onlink",
                    "dev",
                    "wan0",
                    "table",
                    "199",
                    "metric",
                    "100",
                ],
                vec![
                    "ip", "-6", "route", "replace", "::/0", "via", "fe80::1", "onlink", "dev",
                    "wan0", "table", "199", "metric", "200",
                ],
                vec![
                    "ip",
                    "route",
                    "replace",
                    "192.0.2.0/24",
                    "dev",
                    "wan0",
                    "table",
                    "199",
                    "metric",
                    "0",
                ],
            ]
        );
        assert_eq!(
            kernel_rule_commands(&["lan0".to_string()], &[]),
            vec![
                vec!["ip", "rule", "add", "pref", "21000", "iif", "lan0", "lookup", "199",],
                vec!["ip", "-6", "rule", "add", "pref", "21000", "iif", "lan0", "lookup", "199",],
            ]
        );
        assert_eq!(
            kernel_rule_commands(&[], &[(DefaultRouteFamily::Ipv4, "lan0".to_string())]),
            vec![vec![
                "ip", "rule", "del", "pref", "21000", "iif", "lan0", "lookup", "199",
            ]]
        );
    }

    #[test]
    fn forwarding_rules_parse_and_converge() {
        let current = parse_forwarding_rules(
            "0:\tfrom all lookup local\n21000:\tfrom all iif lan0 lookup 199\n20000:\tfrom all iif lan0 lookup 200\n",
            DefaultRouteFamily::Ipv4,
        );
        assert_eq!(
            current,
            vec![(DefaultRouteFamily::Ipv4, "lan0".to_string())]
        );
        let commands = kernel_rule_commands(&["lan0".to_string()], &current);
        // Only the IPv6 rule is missing.
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0][1], "-6");
        let retract = kernel_rule_commands(&[], &current);
        assert_eq!(retract[0][2], "del");
    }

    #[test]
    fn zebra_entries_carry_metric_and_collapse_same_nexthop() {
        let candidates = vec![
            wan(DefaultRouteFamily::Ipv6, "wan1", Some("fe80::1"), 100),
            wan(DefaultRouteFamily::Ipv6, "wan2", Some("fe80::1"), 200),
            wan(DefaultRouteFamily::Ipv6, "wan3", Some("2001:db8::1"), 300),
        ];
        let (entries, notes) = zebra_candidate_entries(&candidates, &RuntimeState::default());
        assert_eq!(entries.len(), 1);
        let text = entries[0].1.join("\n");
        assert!(text.contains("- address: fe80::1\n          metric: 100"));
        // Backups are not rendered (winning group only).
        assert!(!text.contains("2001:db8::1"));
        assert!(!text.contains("interface:"));
        assert_eq!(notes.len(), 2);
        let (merged, _) = merge_zebra_candidates(
            &["router:".to_string()],
            &candidates,
            &RuntimeState::default(),
        );
        let text = merged.join("\n");
        assert!(text.contains("  static:\n    ipv6:\n      route:\n      - prefix: ::/0"));
    }

    #[test]
    fn zebra_merge_targets_the_forwarding_vrf() {
        // F66: a document declaring the forwarding VRF
        // takes candidates under static/vrf[fwd].
        let candidates = vec![wan(
            DefaultRouteFamily::Ipv4,
            "wan1",
            Some("203.0.113.1"),
            100,
        )];
        let base: Vec<String> = ["router:", "  static:", "    vrf:", "    - name: fwd"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (merged, _) = merge_zebra_candidates(&base, &candidates, &RuntimeState::default());
        let text = merged.join("\n");
        assert!(
            text.contains(
                "    - name: fwd\n      ipv4:\n        route:\n        - prefix: 0.0.0.0/0\n          nexthop:\n          - address: 203.0.113.1"
            ),
            "{text}"
        );
    }

    #[test]
    fn forwarding_vrf_declaration_is_the_top_level_pair_only() {
        // F71: nested references and port leaves never
        // declare; only the indent-0 `vrf:` section
        // listing `fwd` does.
        assert!(declares_forwarding_vrf(["vrf:", "- name: fwd"]));
        assert!(declares_forwarding_vrf([
            "system:",
            "vrf:",
            "- name: other",
            "- name: fwd",
            "interface:",
        ]));
        assert!(!declares_forwarding_vrf([
            "router:",
            "  static:",
            "    vrf:",
            "    - name: fwd",
        ]));
        assert!(!declares_forwarding_vrf(["- if-name: eth0", "  vrf: fwd"]));
        assert!(!declares_forwarding_vrf(["vrf:", "- name: other"]));
        assert!(!declares_forwarding_vrf(["- name: fwd"]));
        assert!(!declares_forwarding_vrf([
            "vrf:",
            "interface:",
            "- name: fwd",
        ]));
        // The nested-reference signal is the mirror:
        // indent 4 only, never the declaration.
        let nested: Vec<String> = ["router:", "  static:", "    vrf:", "    - name: fwd"]
            .iter()
            .map(|line| line.to_string())
            .collect();
        assert!(has_nested_vrf_reference(&nested));
        let declared: Vec<String> = ["vrf:", "- name: fwd"]
            .iter()
            .map(|line| line.to_string())
            .collect();
        assert!(!has_nested_vrf_reference(&declared));
    }

    #[test]
    fn zebra_merge_ignores_a_top_level_declaration_alone() {
        // F71: the merges read `routing_yaml`, which
        // never carries the top-level declaration; a
        // declaration-only base is not the per-VRF form
        // and candidates land in the plain lists (the
        // trimmed-`vrf:` match this replaces shifted
        // them two levels into a section that did not
        // exist).
        let candidates = vec![wan(
            DefaultRouteFamily::Ipv4,
            "wan1",
            Some("203.0.113.1"),
            100,
        )];
        let base: Vec<String> = ["vrf:", "- name: fwd", "router:"]
            .iter()
            .map(|line| line.to_string())
            .collect();
        let (merged, _) = merge_zebra_candidates(&base, &candidates, &RuntimeState::default());
        let text = merged.join("\n");
        assert!(
            text.contains("  static:\n    ipv4:\n      route:\n      - prefix: 0.0.0.0/0"),
            "{text}"
        );
        assert!(!text.contains("    vrf:"), "{text}");
    }

    #[test]
    fn learned_gateway_requires_connected_coverage() {
        // F67: a learned default with no connected
        // route behind it (lease address not landed)
        // is withheld, so the candidate cannot win and
        // blackhole on an unresolved adjacency.
        let candidate = wan(DefaultRouteFamily::Ipv4, "wan1", None, 100);
        let uncovered = parse_kernel_routes(
            r#"[{"dst":"default","gateway":"10.10.1.2","dev":"wan1-host","protocol":"dhcp","metric":200}]"#,
            DefaultRouteFamily::Ipv4,
        );
        assert!(learned_gateway(&candidate, &uncovered).is_none());
        let covered = parse_kernel_routes(
            r#"[{"dst":"default","gateway":"10.10.1.2","dev":"wan1-host","protocol":"dhcp","metric":200},{"dst":"10.10.1.0/30","dev":"wan1-host","protocol":"kernel","scope":"link"}]"#,
            DefaultRouteFamily::Ipv4,
        );
        assert_eq!(
            learned_gateway(&candidate, &covered).unwrap().nexthop,
            "10.10.1.2"
        );
        // A DHCP /32 host route covers its gateway too.
        let host_route = parse_kernel_routes(
            r#"[{"dst":"default","gateway":"10.0.2.2","dev":"wan1-host","protocol":"dhcp","metric":100},{"dst":"10.0.2.2","dev":"wan1-host","protocol":"dhcp","scope":"link"}]"#,
            DefaultRouteFamily::Ipv4,
        );
        assert_eq!(
            learned_gateway(&candidate, &host_route).unwrap().nexthop,
            "10.0.2.2"
        );
    }
}
