// SPDX-License-Identifier: AGPL-3.0-or-later
//! Translation of a device configuration into an edge plan
//! (Phase 5, slices 1–6).
//!
//! The backend delivers configuration as a *request set*: the
//! `requests` array of a `sync-device` payload, whose entries are
//! `{entity, message, params}` verbs in the fork's deviceLogic
//! vocabulary (`add-interface`, `add-route`, ...). This module
//! translates a whole request set into an [`EdgePlan`] — a
//! deterministic, side-effect-free description of what the edge
//! must look like:
//!
//! - `vpp_cli`: VPP CLI commands, in application order. Only
//!   dataplane constructs live here (interfaces, tunnels, NAT,
//!   ACLs).
//! - `default_routes`: the typed WAN default-route
//!   candidates ([`crate::defaultroute`]). Non-default
//!   routes are never programmed into VPP by the agent;
//!   default candidates are the one exception, rendered
//!   by the applier into each plane's forwarding FIB so
//!   plain DIA follows the original's gateway/metric
//!   policy without taking the host management route
//!   (finding F60).
//! - `frr_config`: the routing daemon's configuration text.
//!   Non-default static routes and OSPF/BGP live here; they
//!   reach the VPP FIB through the kernel FIB and linux-cp,
//!   exactly as FRR's routes did on the original flexiEdge
//!   through VPPSB tap-inject (see
//!   `phase5-frr-vpp-sync-findings.md`).
//! - `vpp_api`: operations the original agent performs
//!   through the VPP binary API rather than the CLI — the
//!   ACL plugin and NAT44 — in a deterministic textual form
//!   (`acl ...`, `acl-apply ...`, `nat44 ...`). The applier
//!   maps each line to the corresponding API call.
//! - `host_config`: configuration text for host services
//!   (the DHCP server), in the service's native syntax.
//! - `host_files`: whole files the applier provisions on
//!   the host (IKEv2 certificate files, the strongSwan
//!   configuration for kernel-family IKEv2 tunnels),
//!   each with its path and permission bits (ED-10).
//! - `link_monitors` / `monitored_links`: the link-monitor
//!   definitions (`add-link-monitor`, ED-15) and the WAN
//!   interfaces attached to them through their
//!   `monitorInternet` setting. Like the original's
//!   translator, the verb generates no dataplane lines —
//!   the definition is configuration for the agent's
//!   link-monitor runtime ([`crate::linkmonitor`]), which
//!   reads it back from the persisted applied plan.
//! - `healing_policies`: the healing policies
//!   (`add-healing-policy`, ED-17), likewise runtime
//!   configuration — for the agent's healing engine
//!   ([`crate::healing`]), which reads them back from
//!   the persisted applied plan.
//! - `notes`: decisions a human or the applier must know about
//!   (kernel-owned device types, DHCP direction, lifecycle verbs).
//!
//! VPP interface names are not knowable at translation time —
//! they depend on the machine's PCI topology — so the caller
//! supplies a resolver map from the backend's `dev_id` (a PCI
//! address) to the VPP interface name, built by the applier from
//! `show interface`. Linux host names for the linux-cp pairs
//! follow the legacy convention: `vpp<N>`, numbered in
//! `add-interface` order.
//!
//! An unknown verb fails the whole translation
//! ([`EdgeError::Unsupported`]): silently applying half a
//! configuration is worse than applying none of it.

use crate::fwabf::{Metric, RequirementOverride};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;

/// The routing control plane the plan's routing
/// configuration targets. The dataplane (VPP, linux-cp) is
/// the same either way; only the routing daemon and its
/// configuration language differ.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ControlPlane {
    /// FRR, configured with vtysh text (the original edge's
    /// daemon).
    #[default]
    Frr,
    /// zebra-rs, configured with its YANG-shaped YAML
    /// (`vtyctl apply`).
    ZebraRs,
}

impl ControlPlane {
    /// Parses the `--plane` spellings (`frr`, `zebrars`).
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "frr" => Some(ControlPlane::Frr),
            "zebrars" | "zebra-rs" => Some(ControlPlane::ZebraRs),
            _ => None,
        }
    }

    /// The `--plane` spelling.
    pub fn as_str(&self) -> &'static str {
        match self {
            ControlPlane::Frr => "frr",
            ControlPlane::ZebraRs => "zebrars",
        }
    }
}

/// The data plane a plan targets. The control plane
/// computes the routes; the data plane forwards the
/// packets. `Kernel` and `Cradle` need no VPP; the VPP
/// planes differ in how VPP attaches to the NICs (a host
/// setup concern). `VppAfXdp` translates identically to
/// `VppDpdk`; `VppDpdkAfPacketWan` (ED-18a) keeps LAN
/// ports on DPDK and attaches the WAN ports through
/// kernel-owned af-packet host interfaces so tc HTB on
/// the physical netdev schedules egress (step 3): it
/// translates like `VppDpdk` plus the HTB tree rendered
/// as host commands on each af-packet WAN interface a
/// QoS policy binds, whose scheduling rows are then
/// applied, not counted as dropped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DataPlane {
    /// The kernel forwards from its own FIB (the routing
    /// daemon installs routes by netlink).
    Kernel,
    /// cradle-rs, the eBPF (XDP + TC) engine zebra-rs
    /// spawns and tees its routes into. zebra-rs only.
    Cradle,
    /// VPP attached to the NICs through AF_XDP sockets;
    /// the kernel keeps owning the devices.
    VppAfXdp,
    /// VPP with DPDK poll-mode drivers; VPP owns the
    /// NICs.
    #[default]
    VppDpdk,
    /// ED-18a: LAN ports stay on DPDK, the listed WAN
    /// ports stay kernel-owned and VPP attaches to them
    /// through af-packet host interfaces (created by the
    /// Edge Ansible with qdisc bypass disabled), so the
    /// kernel transmit path — and tc HTB on the physical
    /// netdev — schedules WAN egress. Classification and
    /// DSCP marking stay in VPP.
    VppDpdkAfPacketWan,
}

impl DataPlane {
    /// Parses the `--dataplane` spellings.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "kernel" => Some(DataPlane::Kernel),
            "cradle" => Some(DataPlane::Cradle),
            "vpp-af-xdp" | "af-xdp" => Some(DataPlane::VppAfXdp),
            "vpp-dpdk" | "dpdk" => Some(DataPlane::VppDpdk),
            "vpp-dpdk-afpacket-wan" => Some(DataPlane::VppDpdkAfPacketWan),
            _ => None,
        }
    }

    /// The `--dataplane` spelling.
    pub fn as_str(&self) -> &'static str {
        match self {
            DataPlane::Kernel => "kernel",
            DataPlane::Cradle => "cradle",
            DataPlane::VppAfXdp => "vpp-af-xdp",
            DataPlane::VppDpdk => "vpp-dpdk",
            DataPlane::VppDpdkAfPacketWan => "vpp-dpdk-afpacket-wan",
        }
    }

    /// Whether this data plane runs VPP. The ED-18a
    /// hybrid uses VPP (it is not kernel-family): only
    /// the WAN ports' transmit path crosses the kernel.
    pub fn uses_vpp(&self) -> bool {
        matches!(
            self,
            DataPlane::VppAfXdp | DataPlane::VppDpdk | DataPlane::VppDpdkAfPacketWan
        )
    }
}

/// The directory holding the IKEv2 certificate files
/// on the host (the original's `IKEV2_FOLDER` rule,
/// under the agent state directory): the applier
/// provisions `remote_certificate_<device-id>.pem`
/// files there for the VPP binary-API auth call, which
/// names the path (ED-10).
pub const IKEV2_CERT_DIR: &str = "/var/lib/reflexion-agent/ikev2";

/// The strongSwan configuration file the applier
/// manages for kernel-family IKEv2 tunnels (ED-10):
/// one include file in swanctl's `conf.d`, holding the
/// plan's `connections` and `secrets` sections. The
/// stock `swanctl.conf` includes `conf.d/*.conf`.
pub const SWANCTL_CONF_PATH: &str = "/etc/swanctl/conf.d/reflexion.conf";

/// strongSwan's certificate directory: the remote
/// peers' certificates are provisioned there under the
/// original's file-name rule
/// (`remote_certificate_<device-id>.pem`), and a
/// connection's `remote.certs` names the file (ED-10).
pub const SWANCTL_X509_DIR: &str = "/etc/swanctl/x509";

/// strongSwan's private-key directory: the device's
/// own IKEv2 key is mirrored there (0600) by the
/// `get-device-certificate` job, and `swanctl
/// --load-all` loads it beside the local certificate
/// in [`SWANCTL_X509_DIR`] (ED-02a.1, P6-13b). The
/// key never rides a plan — plans are persisted and
/// reported, keys are not.
pub const SWANCTL_PRIVATE_DIR: &str = "/etc/swanctl/private";

/// One host file the applier provisions: a whole file
/// (path, permission bits, content) carried by the
/// plan and converged by the real target before the
/// sections that reference it run — the IKEv2
/// certificate files and the strongSwan configuration
/// (ED-10). The file target only stores it, like every
/// other section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct HostFile {
    /// Absolute path of the file on the host.
    pub path: String,
    /// Unix permission bits for the file (e.g. `0o600`
    /// for key-bearing content).
    pub mode: u32,
    /// The file's full content.
    pub content: String,
}

/// The probe protocol of a link monitor (ED-15): the
/// management model's `type` and the `add-link-monitor`
/// job's branch key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LinkMonitorKind {
    /// ICMP echo probes to the definition's `servers`.
    Icmp,
    /// HTTP probes to the definition's `urls`. Carried
    /// as configuration only: the original's device-side
    /// WAN monitor reads just the `icmp` branch of a
    /// stored monitor (see design 12.7), so no probe
    /// path exists for this kind here either.
    Http,
}

/// One link-monitor definition, normalised from an
/// `add-link-monitor` request (ED-15). The wire shape is
/// the original agent's: `{id, icmp: {servers, timeout,
/// attempts, threshold}}` or the `http` branch with
/// `urls`. On this side of the boundary `threshold` is a
/// *count* of probes in the `attempts` window (the
/// original example carries 12 of 20); the management
/// model stores a success-rate percentage instead, and
/// the percentage-to-count conversion belongs to the
/// device-logic bridge that would emit the job (the
/// fork backend never built it — design 12.7).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LinkMonitorDef {
    /// The monitor's id (the management document's id,
    /// the value an interface's `monitorInternet` names).
    pub id: String,
    /// ICMP or HTTP probing.
    pub kind: LinkMonitorKind,
    /// Probe targets: server addresses for
    /// [`LinkMonitorKind::Icmp`], URLs for
    /// [`LinkMonitorKind::Http`].
    pub targets: Vec<String>,
    /// Per-probe timeout, milliseconds.
    pub timeout_ms: u64,
    /// Sliding-window size, in probes per target.
    pub attempts: u64,
    /// Hysteresis count: failures in the window flip a
    /// target down, successes flip it back up.
    pub threshold: u64,
}

/// The built-in monitoring parameters, used when an
/// interface's `monitorInternet` names no stored
/// monitor (or a monitor the set does not carry): the
/// original WAN monitor's fallbacks — `fwagent_conf`'s
/// `monitor_wan.servers` / `probe_timeout` and the
/// `WAN_MONITORING_WINDOW_SIZE` /
/// `WAN_MONITORING_THRESHOLD` globals (20 probes, 12 to
/// flip).
pub const LINK_MONITOR_DEFAULT_TARGETS: [&str; 2] = ["1.1.1.1", "8.8.8.8"];
/// Built-in IPv6 link-monitor targets (F60): the same
/// two anycast operators as the IPv4 defaults.
pub const LINK_MONITOR_DEFAULT_TARGETS6: [&str; 2] =
    ["2606:4700:4700::1111", "2001:4860:4860::8888"];
/// The built-in per-probe timeout, milliseconds.
pub const LINK_MONITOR_DEFAULT_TIMEOUT_MS: u64 = 1000;
/// The built-in sliding-window size, in probes.
pub const LINK_MONITOR_DEFAULT_ATTEMPTS: u64 = 20;
/// The built-in hysteresis count.
pub const LINK_MONITOR_DEFAULT_THRESHOLD: u64 = 12;

/// One interface under link monitoring (ED-15): a WAN
/// interface whose `monitorInternet` setting did not
/// disable monitoring, resolved at translation time so
/// the monitor runtime can work from the plan alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct MonitoredLink {
    /// The interface's backend device id (the key the
    /// state is reported under, as in the original's
    /// `wan_monitoring` stats object).
    pub dev_id: String,
    /// The interface name the applier resolved for this
    /// device (the stats report's `ifname`).
    pub ifname: String,
    /// The link-monitor definition this link probes
    /// with, when `monitorInternet` named one; `None`
    /// selects the built-in defaults
    /// ([`LINK_MONITOR_DEFAULT_TARGETS`] and friends).
    pub monitor_id: Option<String>,
}

/// What a healing policy watches (ED-17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HealingTargetKind {
    /// A tunnel, watched through the ML-07 quality
    /// monitor's published per-tunnel quality.
    Tunnel,
    /// A monitored WAN link, watched through the
    /// link monitor's published state (ED-15).
    Link,
}

/// What a healing policy does when its trigger holds
/// (ED-17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HealingAction {
    /// Re-establish the tunnel: the healing engine
    /// re-converges the applied set without the
    /// tunnel's requests and then with them, through
    /// the sync engine (the only applier). Tunnel
    /// targets only — a link has no equivalent safe
    /// executor.
    RestartTunnel,
    /// Record and report the trigger; actuate
    /// nothing.
    Report,
}

/// One healing policy, normalised from an
/// `add-healing-policy` request (ED-17). The carriage
/// is reflexion-designed: the original's healing is
/// always-on automation in its management backend and
/// has no device-side policy resource, so reflexion
/// makes healing opt-in per policy instead (design
/// 12.9). A policy whose action is
/// [`HealingAction::Report`] never actuates anything.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HealingPolicy {
    /// The policy's id (the sync engine's entity key
    /// is `healing-policy:<id>`).
    pub id: String,
    /// What the policy watches.
    pub target: HealingTargetKind,
    /// The tunnel id, for
    /// [`HealingTargetKind::Tunnel`] (the quality key
    /// is `tunnel-<tunnel_id>`, as in the multilink
    /// state).
    #[serde(default)]
    pub tunnel_id: Option<String>,
    /// The monitored link's device id, for
    /// [`HealingTargetKind::Link`] (the link-monitor
    /// state's key).
    #[serde(default)]
    pub dev_id: Option<String>,
    /// Loss ceiling in percent: a tunnel breaches
    /// while its measured loss is above this. At
    /// least one of `max_loss_pct` / `max_rtt_ms`
    /// must be set for a tunnel policy.
    #[serde(default)]
    pub max_loss_pct: Option<f64>,
    /// RTT ceiling in milliseconds: a tunnel
    /// breaches while its measured RTT is above
    /// this.
    #[serde(default)]
    pub max_rtt_ms: Option<f64>,
    /// Consecutive breaching evaluations the trigger
    /// must hold for before the policy acts.
    pub sustain_cycles: u64,
    /// What the policy does when the trigger holds.
    pub action: HealingAction,
    /// Minimum seconds between two actions of this
    /// policy on its target.
    pub cooldown_secs: u64,
    /// Actions allowed before the policy stops
    /// (escalates) until the target is seen healthy
    /// again.
    pub max_attempts: u64,
}

/// The default `sustain-cycles` of a healing policy.
pub const HEALING_DEFAULT_SUSTAIN_CYCLES: u64 = 3;
/// The default `cooldown-secs` of a healing policy.
pub const HEALING_DEFAULT_COOLDOWN_SECS: u64 = 900;
/// The default `max-attempts` of a healing policy.
pub const HEALING_DEFAULT_MAX_ATTEMPTS: u64 = 3;

/// A translated edge configuration.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EdgePlan {
    /// The control plane `frr_config` / `routing_yaml`
    /// target.
    #[serde(default)]
    pub plane: ControlPlane,
    /// The data plane this plan targets.
    #[serde(default)]
    pub dataplane: DataPlane,
    /// zebra-rs system-level YAML lines (the cradle eBPF
    /// enablement; empty unless the data plane is cradle).
    #[serde(default)]
    pub system_config: Vec<String>,
    /// zebra-rs YAML configuration lines (empty unless the
    /// plane is zebra-rs).
    #[serde(default)]
    pub routing_yaml: Vec<String>,
    /// VPP CLI commands in application order.
    pub vpp_cli: Vec<String>,
    /// Routing-daemon configuration lines (FRR text format).
    pub frr_config: Vec<String>,
    /// VPP binary-API operations (ACL plugin, NAT44) in
    /// textual form, in application order.
    pub vpp_api: Vec<String>,
    /// Configuration text for host services (DHCP), in
    /// the service's native syntax.
    pub host_config: Vec<String>,
    /// Host commands (`ip`, `nft`, `ip xfrm`) for the
    /// kernel-family data planes, in application order.
    #[serde(default)]
    pub host_commands: Vec<String>,
    /// Host files the applier provisions (IKEv2
    /// certificates, the strongSwan configuration),
    /// converged before the sections that reference
    /// them run (ED-10).
    #[serde(default)]
    pub host_files: Vec<HostFile>,
    /// Link-monitor definitions carried by the set
    /// (ED-15): runtime configuration for the agent's
    /// link-monitor thread, converged with the plan
    /// like every other section — they program nothing
    /// on the host or the dataplane.
    #[serde(default)]
    pub link_monitors: Vec<LinkMonitorDef>,
    /// The WAN interfaces under link monitoring
    /// (ED-15), with the definition each one resolves
    /// to.
    #[serde(default)]
    pub monitored_links: Vec<MonitoredLink>,
    /// Healing policies carried by the set (ED-17):
    /// opt-in automation configuration for the agent's
    /// healing engine, converged with the plan like
    /// every other section — they program nothing on
    /// the host or the dataplane.
    #[serde(default)]
    pub healing_policies: Vec<HealingPolicy>,
    /// The devices whose counters the statistics poll
    /// reports (F7): one entry per physical interface
    /// (keyed by backend `devId`) and per tunnel (keyed
    /// by tunnel number), naming the dataplane device to
    /// read. Derived in `finish` from the set's
    /// interfaces and tunnels; converged with the plan
    /// like every other section — it programs nothing.
    #[serde(default)]
    pub stat_interfaces: Vec<StatInterface>,
    /// NetworkManager connections for designated
    /// kernel-owned interfaces (AG-11): a WiFi/LTE
    /// interface whose management model carries a
    /// `configuration` is brought up by NetworkManager
    /// through these typed records, converged by the
    /// real target against its own record of created
    /// connections. Empty unless a configuration
    /// designates NM — a kernel-owned interface without
    /// one keeps the plain host-`ip` treatment (AG-08)
    /// and NetworkManager is never invoked.
    #[serde(default)]
    pub nm_connections: Vec<crate::nm::NmConnection>,
    /// The request set's physical interfaces as typed
    /// records (ED-18a step 2): `dev_id`, backend type
    /// and the name translation resolved, derived in
    /// `finish` like `stat_interfaces` and converged
    /// with the plan — it programs nothing. The real
    /// target's af-packet pre-flight cross-checks the
    /// operator's WAN netdev list against these records
    /// (every type-`WAN` DPDK-style interface listed,
    /// every listed netdev a type-`WAN` interface);
    /// Edge Loopbacks are excluded, as in
    /// `stat_interfaces`.
    #[serde(default)]
    pub physical_interfaces: Vec<PlanInterface>,
    /// WAN default-route candidates (finding F60): the
    /// plain-DIA fallback set, derived from static WAN
    /// gateways, DHCP/RA/NM learning designations and
    /// operator default routes, competing by metric.
    /// Converged by the real target into the forwarding
    /// FIB of the plan's data plane; the host management
    /// default route is never part of this set.
    #[serde(default)]
    pub default_routes: Vec<crate::defaultroute::DefaultRouteCandidate>,
    /// Ingress interfaces whose forwarded traffic the
    /// kernel forwarding table serves (LAN interfaces
    /// and tunnel routing devices, kernel names). Empty
    /// on VPP/cradle plans, whose FIB needs no ingress
    /// rule.
    #[serde(default)]
    pub forwarding_interfaces: Vec<String>,
    /// The cradle tcx punt desired state (findings
    /// F68/F74): interfaces to attach `reflexion_punt`
    /// on ahead of `cradle_tc`, and the plan-static
    /// local addresses its map punts unicast for.
    /// Empty unless the data plane is cradle with the
    /// zebra-rs control plane. Converged by the real
    /// target around the zebra-rs document apply; the
    /// runtime-collected local addresses fold in there,
    /// never into this record.
    #[serde(default)]
    pub cradle_punt: crate::cradlepunt::CradlePunt,
    /// Notes for the operator / applier.
    pub notes: Vec<String>,
}

/// One physical interface of the request set, as the
/// plan carries it for the real target's pre-flights
/// (ED-18a step 2).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PlanInterface {
    /// The backend device id (`pci:…`, `usb:…`).
    pub dev_id: String,
    /// The backend interface type (`LAN`, `WAN`, ...;
    /// empty when the request carried none).
    pub iface_type: String,
    /// The interface name translation resolved for this
    /// device (the VPP name on VPP data planes, the
    /// kernel name on kernel-family planes and for
    /// kernel-owned devices).
    pub resolved_name: String,
    /// Whether the kernel owns the device (LTE/WiFi,
    /// AG-08): it never enters VPP, so on the ED-18a
    /// hybrid plane it is not an af-packet WAN
    /// candidate even when typed `WAN`.
    pub kernel_owned: bool,
}

/// One counter source for the statistics poll (F7): the
/// wire key the backend stores the entry under, and the
/// dataplane device whose cumulative counters feed it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatInterface {
    /// The wire key: the backend `devId` for a physical
    /// interface, the tunnel number (decimal) for a
    /// tunnel — the original agent's keying
    /// (`fwstats.py`).
    pub key: String,
    /// Whether this entry is a tunnel (reported under
    /// `tunnel_stats`, with quality fields when measured)
    /// rather than a physical interface (`stats`).
    pub tunnel: bool,
    /// The dataplane device to read: the VPP interface
    /// name on VPP data planes (`vxlan_tunnel<N>` for a
    /// tunnel), the kernel device name on kernel-family
    /// planes (`fwvx<N>` / `fwg<N>` for a tunnel) and for
    /// kernel-owned devices.
    pub device: String,
    /// Whether the counters live in the kernel
    /// (`/sys/class/net/<device>/statistics`) rather than
    /// in VPP (`vppctl show interface`).
    pub kernel: bool,
}

impl StatInterface {
    /// The key under which the previous-sample snapshot
    /// persists this entry's cumulative counters
    /// (`crate::stats`); the prefix keeps a tunnel number
    /// from colliding with an interface key.
    pub fn snapshot_key(&self) -> String {
        if self.tunnel {
            format!("tunnel:{}", self.key)
        } else {
            format!("stats:{}", self.key)
        }
    }
}

/// Why a request set could not be translated.
#[derive(Debug, Clone, PartialEq)]
pub enum EdgeError {
    /// A verb this translator does not implement yet.
    Unsupported(String),
    /// A request is malformed or references an unknown device.
    Invalid(String),
}

impl fmt::Display for EdgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EdgeError::Unsupported(verb) => write!(f, "unsupported device verb: {verb}"),
            EdgeError::Invalid(why) => write!(f, "invalid device request: {why}"),
        }
    }
}

impl std::error::Error for EdgeError {}

/// One interface seen in the request set.
#[derive(Clone)]
struct Iface {
    /// Backend device id (PCI address).
    dev_id: String,
    /// Linux host name of the linux-cp pair (`vpp<N>`).
    host_name: String,
    /// Backend interface type (`LAN`, `WAN`, ...), used by
    /// the policy slices to pick attachment points.
    iface_type: String,
    /// First static IPv4 address (bare, no prefix), when
    /// the interface has one; NAT rules key off it.
    addr: Option<String>,
    /// The same address in CIDR form, when present.
    addr_cidr: Option<String>,
    /// The static IPv6 address in CIDR form, when present.
    addr6_cidr: Option<String>,
    /// Whether the IPv4 address was programmed on the
    /// interface itself (false for switch members, whose
    /// address lives on the bridge BVI, and for DHCP
    /// interfaces, whose lease owns it).
    addr_programmed: bool,
    /// Whether the IPv6 address was programmed on the
    /// interface itself. DHCP suppresses only the IPv4
    /// address (finding F67): the static addr6 stays,
    /// or a DHCPv4 WAN loses its IPv6 side entirely.
    addr6_programmed: bool,
    /// The interface name the applier resolved for this
    /// device (the port name in the cradle system config,
    /// and the device host `ip` commands target on the
    /// kernel-family data planes).
    resolved_name: String,
    /// Path labels carried by this interface
    /// (`multilink.labels` in the request), for the
    /// multilink link lines.
    ml_labels: Vec<String>,
    /// Whether the IPv4 multilink link line was emitted
    /// for this interface (labels present and an IPv4
    /// side to steer: a gateway, an address, DHCP, or
    /// the legacy no-gateway6 shape). A v6-only WAN
    /// (gateway6 with no IPv4 gateway/address/DHCP)
    /// carries only its `#v6` link, so a same-set
    /// removal deletes exactly the links that exist.
    ml_link_v4: bool,
    /// The canonical `gateway6` next hop (F57 stage 2),
    /// when the request carried one and this interface
    /// renders it (not a switch member / loopback, which
    /// note and skip it). Drives the `#v6` multilink link
    /// and the IPv6 default-route candidate (F60).
    gateway6: Option<String>,
    /// The static IPv4 WAN gateway, when the request
    /// carried one: the IPv4 default-route candidate's
    /// next hop (F60) and the multilink link's via.
    gateway: Option<String>,
    /// The shared WAN metric (`metric`, auto-assigned by
    /// the backend in 100 steps): both families'
    /// default-route candidate metric. Absent at this
    /// boundary reads as 100, noted in `finish`.
    metric: Option<u32>,
    /// Whether the interface acquires its IPv4 address
    /// (and gateway) by DHCP: a learned default-route
    /// candidate instead of a static one.
    dhcp: bool,
    /// Whether this interface is a switch-bridge member
    /// (its address lives on the BVI): no default-route
    /// candidate renders for it, noted in `finish`.
    switch_member: bool,
    /// Whether the device is owned by the kernel, not by
    /// VPP (LTE/WiFi under the kernel-delegation policy,
    /// AG-08): it is addressed through host `ip` commands
    /// on every data plane and never enters VPP.
    kernel_owned: bool,
    /// Whether this kernel-owned interface is designated
    /// for NetworkManager bring-up (AG-11): its
    /// addressing and link state belong to the NM
    /// connection, so no host `ip` commands are emitted
    /// for it and same-set removal drops the connection
    /// record instead.
    nm_managed: bool,
    /// Whether this interface is an operator-configured
    /// Edge Loopback (ED-16): a virtual device the plan
    /// itself creates (a VPP loopback instance, or a
    /// kernel dummy device), so its teardown deletes the
    /// device, not just its addresses.
    edge_loopback: bool,
    /// Whether general outbound NAT is enabled on this
    /// (WAN) interface: the request's `wanNatEnabled`,
    /// defaulting to true as on the original edge (its
    /// backend never sends the field, so a WAN interface
    /// NATs LAN traffic unless explicitly disabled).
    /// Rendered in `finish`, once the set's LAN subnets
    /// are all known (F4).
    wan_nat_enabled: bool,
    /// Extra NAT pool addresses (`wanNatAddresses` in
    /// the request): outbound NAT sources from these
    /// instead of the interface address when present.
    wan_nat_addresses: Vec<String>,
    /// The interface MTU the request carries (`mtu`,
    /// defaulting to 1500 as the backend's device view
    /// does — F47): rendered onto the VPP interface and
    /// its linux-cp pair, or onto the kernel device on
    /// kernel-family planes. Before patch 153 nothing
    /// consumed the field, so a VPP interface and its
    /// tap kept VPP's 9000 default while the saved
    /// interface said 1500, and OSPF DBD packets
    /// advertising MTU 9000 were rejected by the peer.
    mtu: u64,
}

/// One LAN-NAT 1:1 rule in the canonical (original)
/// shape, normalised by `Translator::lan_nat_entries`
/// (F30): the source half names the ingress (LAN)
/// interface and the inside-to-mapped prefix pair; the
/// optional destination half is an additional forward
/// DNAT pair, never the inbound return pair (every
/// renderer derives the return translation from the
/// source pair). `interface` is `None` only for a
/// migrated kernel-workaround rule whose LAN interface
/// could not be inferred uniquely; the kernel-family
/// rendering of a destination-less rule does not need
/// it, the VPP rendering refuses it by name.
struct LanNatEntry {
    /// Ingress interface dev_id, when known.
    interface: Option<String>,
    /// Inside (source match) prefix.
    src_match: String,
    /// Mapped (source action) prefix.
    src_action: String,
    /// Optional destination (match, action) pair.
    dst: Option<(String, String)>,
}

/// The VPP loopback instance range the original edge
/// reserves for Edge Loopback (logical) interfaces
/// (`LOOPBACK_ID_LOGICAL_INTERFACE` in the original's
/// globals): the request's `loopback:<n>` index maps to
/// instance `16290 + n`, so at most ten edge loopbacks
/// exist per device, named `loop<instance>` in VPP.
const EDGE_LOOPBACK_INSTANCE_MIN: u64 = 16290;
const EDGE_LOOPBACK_INSTANCE_MAX: u64 = 16299;

/// The QoS scheduling queues in their fixed order —
/// the order `add_qos_policy` walks them — with the
/// HTB class minor each queue takes on kernel-family
/// data planes (ED-07, design 12.3). A queue's
/// position in the table is also its HTB priority:
/// the realtime queue is served first, as in the
/// original's scheduler.
const QOS_QUEUE_CLASSES: [(&str, u32); 5] = [
    ("realtimeQueue", 10),
    ("controlSignalingQueue", 11),
    ("primeSelectQueue", 12),
    ("standardSelectQueue", 13),
    ("bestEffortQueue", 14),
];

/// One configured scheduling queue of a QoS policy,
/// collected for the kernel-family HTB rendering:
/// the realtime queue carries a `limit` (its
/// bandwidth limit percent), the data queues carry a
/// `weight` (their WRR weight); never both.
struct QueueCfg {
    /// The queue name (a `QOS_QUEUE_CLASSES` key).
    queue: &'static str,
    /// The HTB class minor (1:<minor>).
    minor: u32,
    /// The HTB class priority (the fixed-order index).
    prio: u32,
    /// The queue's DSCP rewrite value, as a codepoint.
    dscp: u8,
    /// The realtime queue's bandwidth limit percent.
    limit: Option<u64>,
    /// A data queue's WRR weight.
    weight: Option<u64>,
}

/// One application identification (ED-11, design
/// 12.6), normalised from an `add-application` entry:
/// the backend model's `id` / `serviceClass` /
/// `importance` and its IP rules. (The model's
/// `name` / `category` are display data the
/// classification does not read.) FQDN rules are not
/// kept (reflexion has no resolver subsystem; the
/// verb counts them in the plan notes).
struct AppIdent {
    /// The application's id (the wire key the
    /// original's identification DB and ACL names use).
    id: String,
    /// The service class name (`serviceClass`).
    service_class: String,
    /// The importance name (`importance`).
    importance: String,
    /// The normalised IP rules.
    rules: Vec<AppRule>,
}

/// One normalised application rule: an IPv4 prefix
/// with an optional port range and protocol set, in
/// the shape the original's `convert_match_to_acl_param`
/// produces (an absent IP is the any-prefix, ports
/// without protocols expand to TCP+UDP, and no
/// protocol at all matches any).
struct AppRule {
    /// The IPv4 prefix (`a.b.c.d/nn`).
    ip: String,
    /// The inclusive port range, when the rule
    /// carries ports.
    ports: Option<(u16, u16)>,
    /// The IP protocol numbers; empty matches any.
    protos: Vec<u8>,
}

/// One LAN switch bridge built by `add-switch`, keyed by
/// its BVI address. Member interfaces are the ones whose
/// address equals the bridge address, as in the backend's
/// bridge computation.
struct Switch {
    /// Bridge address (CIDR).
    addr: String,
    /// Bridge IPv6 address (canonical CIDR), when the
    /// `add-switch` request carried the members' shared
    /// addr6 (finding F73). The bridge identity is
    /// dual-stack: without this the members' addr6 had
    /// nowhere to land and was dropped at the ports.
    addr6: Option<String>,
    /// VPP bridge-domain id.
    bridge: u64,
    /// Member dev_ids already joined to the bridge.
    joined: Vec<String>,
}

/// One route-map entry to render (see
/// `Translator::route_map_entry`).
struct RouteMapEntry<'a> {
    name: &'a str,
    description: &'a str,
    action: &'a str,
    seq: u64,
    acl: Option<&'a str>,
    next_hop: &'a str,
    custom: &'a [String],
}

/// One BGP neighbor, from `add-routing-bgp` or derived
/// from a `routing: bgp` tunnel in the same set.
struct BgpNeighbor {
    ip: String,
    remote_asn: u64,
    secret: Option<String>,
    keepalive: Option<u64>,
    hold: Option<u64>,
    multi_hop: u64,
    inbound_filter: String,
    outbound_filter: String,
    send_community: Option<String>,
    custom: Vec<String>,
}

/// The VXLAN delete identity (src, dst, src_port);
/// see `Tunnel::vxlan_delete`.
type VxlanDelete = (String, String, Option<u64>);

/// One tunnel built by the request set, remembered so a
/// `remove-tunnel` in the same set can tear it down.
struct Tunnel {
    /// Backend tunnel number.
    id: u64,
    /// The routing loopback (`loop<N>`).
    loop0: String,
    /// The internal transport loopback (PSK mode only).
    loop1: Option<String>,
    /// The GRE tunnel interface (PSK mode only).
    gre: Option<String>,
    /// The VXLAN tunnel interface.
    vxlan: String,
    /// IPsec SA ids, inbound (local-sa) and outbound
    /// (remote-sa); PSK mode only.
    sa_ids: Option<(u64, u64)>,
    /// The routing loopback's address (`10.100.0.7/31`).
    loop0_addr: String,
    /// Host-side routing interface for static-route binding.
    routing_host: String,
    /// For `routing: bgp` tunnels, the peer's ASN from the
    /// request (`bgp-remote-asn`); the neighbor itself is
    /// emitted by `add-routing-bgp`.
    bgp_remote_asn: Option<u64>,
    /// The IKEv2 profile name (ikev2 mode only), for
    /// same-set removal.
    ikev2_profile: Option<String>,
    /// Kernel data planes only: the tunnel endpoints and
    /// SA SPIs (src, dst, local SPI, remote SPI) a PSK
    /// tunnel's xfrm teardown needs.
    kernel_sa: Option<(String, String, u64, u64)>,
    /// VPP planes only: the VXLAN delete identity
    /// (src, dst, src_port) a same-set removal needs.
    /// The pinned VPP has no name-only VXLAN delete:
    /// deletion is the create form plus `del`, repeating
    /// src/dst/vni (the vni is the tunnel id) and the
    /// src_port when one was rendered — src_port is part
    /// of the identity, dst_port is not, so dst_port is
    /// deliberately not retained (probe-measured on the
    /// pinned 27.02, patch 118).
    vxlan_delete: Option<VxlanDelete>,
    /// VPP planes only: the GRE delete identity
    /// (src, dst) of a PSK/IKEv2 tunnel, for the same
    /// reason: deletion is `create gre tunnel src ..
    /// dst .. teb del` (`teb` is part of the identity),
    /// never a name-only delete.
    gre_delete: Option<(String, String)>,
    /// VPP planes only: the VXLAN tunnel's effective
    /// local UDP port (`dstPort`, else the org-wide
    /// VXLAN port, else VPP's 4789 default). Inbound
    /// tunnel traffic arrives on this port at the WAN
    /// address, where the NAT44 out2in feature would
    /// drop it as untranslated before VXLAN decap
    /// (F24); `finish` emits a NAT44 identity mapping
    /// for it on every NAT WAN, as the original agent
    /// does for the org VXLAN port
    /// (`fwtranslate_add_vxlan_config.py`).
    vxlan_dst_port: Option<u64>,
    /// Path labels carried by the tunnel's routing
    /// loopback (`multilink.labels` in the loopback
    /// settings), for the multilink link lines.
    ml_labels: Vec<String>,
}

/// Name prefix for the agent-internal FRR objects (the
/// kernel-redistribution ACL and route-maps), mirroring the
/// original agent's `frr.config_prefix` device setting. The
/// exact prefix is a device-config value; confirm it against
/// a live edge in Phase 6.
const FRR_NAME_PREFIX: &str = "flexiwan";

/// The host dummy device the LAN NAT mapped-prefix
/// FRR statics point at (F33): a kernel device with no
/// linux-cp pair, so the static route exists in the
/// FRR RIB for redistribution while linux-cp has no
/// interface to sync it through into the VPP FIB,
/// where the receive route on the LAN NAT loopback
/// stays the only path. The name stays inside the
/// kernel's 15-byte interface-name limit.
pub(crate) const LAN_NAT_DUMMY: &str = "fw-lannat0";

/// The most mapped addresses one LAN NAT prefix may
/// expand to for NAT44 identity mappings (F33): the
/// mapping is per address (the original's NAT44 1:1
/// ACL actions were prefix-native; reflexion's own
/// plugin is not NAT44, so identity mappings are the
/// bridge), and a /24 is the widest prefix that stays
/// a bounded plan section. Wider mapped prefixes are
/// refused by name instead of silently leaving
/// inbound initiation to die in out2in.
const LAN_NAT_IDENTITY_MAX: u32 = 256;

/// One zebra-rs OSPF area interface entry.
struct ZebraOspfIface {
    if_name: String,
    network_type: Option<String>,
    cost: Option<u64>,
}

/// One zebra-rs policy entry (a routing filter group or the
/// filter's default rule).
struct ZebraPolicyEntry {
    action: String,
    prefix_set: Option<String>,
}

/// One locally configured interface (the `configure` tree's
/// `add-local-interface`, AG-05): everything a delete needs
/// to render the teardown, kept beside the interface table
/// because the request is self-describing by design.
struct LocalIface {
    /// The VPP tap id the local store allocated.
    tap_id: u64,
    /// The host-side interface name (`host-if-name`).
    host_if_name: String,
    /// The tap flavour was requested (the original's
    /// `--tap`); the kernel form honours it, the VPP form
    /// always creates a tapv2 device.
    tap: bool,
    /// The configured CIDR address, when not `NONE`.
    addr: Option<String>,
}

/// One deferred routing announcement of a local interface:
/// decided in `finish`, when the set's routing state is
/// known (a BGP announcement needs a BGP configuration in
/// the same set to attach to; the original announces
/// unconditionally against its live daemons).
struct LocalAnnounce {
    addr_cidr: String,
    host_name: String,
    ospf: bool,
    bgp: bool,
}

/// The zebra-rs BGP state of a request set.
struct ZebraBgp {
    asn: u64,
    router_id: Option<String>,
    neighbors: Vec<BgpNeighbor>,
    networks: Vec<String>,
    redistribute_ospf: bool,
}

/// One static route, rendered in `finish` so an unbound
/// gateway can be pinned to the resulting set's connected
/// interface or tunnel before it reaches a routing daemon
/// (F5: an unresolved dataplane nexthop must not fall back
/// to the management default route).
struct StaticRoute {
    prefix: String,
    via: String,
    host: Option<String>,
    /// A tunnel-device reference (`fwvx<N>` / `fwg<N>`, the
    /// kernel device name the management workflow names in
    /// `ifname`) awaiting resolution in `finish`: the route
    /// verb precedes the tunnel verb in a sync set, so the
    /// tunnel is not yet in the table when the route is
    /// translated (F15).
    tunnel_ref: Option<String>,
    remove: bool,
    /// The route's metric (`metric`, absent = 0): kept
    /// for the routing-daemon rendering of non-default
    /// routes and as the candidate metric when the route
    /// is a default route (F60). Before F60 it was
    /// dropped at this boundary.
    metric: u32,
    /// The device the route named (`dev_id`), when any:
    /// the operator candidate's identity and monitor
    /// attachment key.
    dev_id: Option<String>,
    /// Link-monitor attachment from the route's
    /// `monitorInternet`, for a default route.
    monitor_id: Option<String>,
    /// Whether `monitorInternet` attaches monitoring.
    monitored: bool,
}

/// The tunnel number a tunnel-device reference names
/// (`fwvx<N>` for a VXLAN tunnel device, `fwg<N>` for a
/// GRE one — the kernel-family device names), or `None`
/// when `dev_id` is not of that form.
fn tunnel_ref_number(dev_id: &str) -> Option<u64> {
    let digits = dev_id
        .strip_prefix("fwvx")
        .or_else(|| dev_id.strip_prefix("fwg"))?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Mutable translation state for one request set.
struct Translator {
    plane: ControlPlane,
    dataplane: DataPlane,
    ifaces: Vec<Iface>,
    /// zebra-rs static routes.
    zebra_static: Vec<StaticRoute>,
    /// zebra-rs OSPF router-id.
    zebra_ospf_router_id: Option<String>,
    /// zebra-rs OSPF redistributed protocols, in order.
    zebra_ospf_redistribute: Vec<String>,
    /// zebra-rs OSPF areas in first-seen order, each with
    /// its interface entries.
    zebra_ospf_areas: Vec<(String, Vec<ZebraOspfIface>)>,
    /// zebra-rs BGP state, when a routing-bgp verb ran.
    zebra_bgp: Option<ZebraBgp>,
    /// zebra-rs prefix sets: (name, prefixes).
    zebra_prefix_sets: Vec<(String, Vec<String>)>,
    /// zebra-rs policies: (filter name, entries).
    zebra_policies: Vec<(String, Vec<ZebraPolicyEntry>)>,
    vpp_cli: Vec<String>,
    vpp_api: Vec<String>,
    host_config: Vec<String>,
    host_commands: Vec<String>,
    /// Host files the applier provisions (ED-10): the
    /// IKEv2 remote-certificate files on every plane,
    /// and on kernel-family planes the strongSwan
    /// certificate files. The strongSwan configuration
    /// file itself is assembled in `finish` from
    /// `swanctl_connections` / `swanctl_secrets`.
    host_files: Vec<HostFile>,
    /// Rendered strongSwan `connections` entries
    /// (kernel-family IKEv2 tunnels), in request order.
    swanctl_connections: Vec<String>,
    /// Rendered strongSwan `secrets` entries (the
    /// kernel-family IKEv2 PSKs), in request order.
    swanctl_secrets: Vec<String>,
    notes: Vec<String>,
    /// `interface <host>` FRR blocks, keyed by host name.
    frr_interfaces: Vec<(String, Vec<String>)>,
    /// Lines for the `router ospf` block.
    frr_ospf: Vec<String>,
    /// FRR static routes, rendered in `finish`.
    frr_routes: Vec<StaticRoute>,
    /// `ip prefix-list ...` lines from routing filters.
    frr_prefix_lists: Vec<String>,
    /// Route-map blocks (filters, redistribution skeletons),
    /// each self-terminated with `!`.
    frr_route_maps: Vec<String>,
    /// The ASN from `add-routing-bgp`, when present.
    frr_bgp_asn: Option<u64>,
    /// Lines for the `router bgp` block.
    frr_bgp: Vec<String>,
    /// The kernel-redistribution route-map skeleton has
    /// been emitted (once per set).
    bgp_skeleton_done: bool,
    /// Verbatim global FRR lines (`add-routing-general`).
    frr_general: Vec<String>,
    /// Any static route asked for OSPF redistribution.
    redistribute_static: bool,
    /// Next linux-cp host name number (`vpp<N>`), shared by
    /// physical interfaces and tunnel loopbacks.
    host_seq: usize,
    /// Next VPP loopback instance number.
    loop_seq: u64,
    /// Next GRE tunnel number.
    gre_seq: u64,
    /// Next VXLAN tunnel number.
    vxlan_seq: u64,
    /// Next L2 bridge id (1-based; 0 is VPP's default bridge).
    bridge_seq: u64,
    /// Next IPsec SA id.
    sa_seq: u64,
    /// Tunnels built so far, for same-set removal.
    tunnels: Vec<Tunnel>,
    /// The LAN NAT loopback has been created.
    lan_nat_loopback_done: bool,
    /// The LAN NAT loopback's VPP name, once created;
    /// the mapped-prefix receive routes name it (F27).
    lan_nat_loopback_name: Option<String>,
    /// The LAN NAT source action (mapped) prefixes
    /// already advertised, deduplicated in first-seen
    /// order: one VPP receive route and one FRR static
    /// route per prefix, however many rules share it
    /// (F27).
    lan_nat_prefixes: Vec<String>,
    /// The LAN NAT advertisement dummy device has been
    /// created in the plan (F33).
    lan_nat_dummy_done: bool,
    /// The NAT44 interface feature lines have been emitted.
    nat_feature_done: bool,
    /// The address-only static mapping external
    /// addresses (nat1to1) rendered so far: an
    /// address-only identity mapping for the same
    /// address must not be rendered beside one
    /// (finding F90's nat1to1 face, tranche 42).
    nat1_external_addrs: Vec<String>,
    /// The nftables table has been created in the plan.
    nft_table_done: bool,
    /// The nftables NAT chains have been created.
    nft_nat_done: bool,
    /// The nftables filter chains have been created.
    nft_filter_done: bool,
    /// The cradle nft ingress-tag chain has been
    /// created (F76 sub-mechanism).
    nft_ingress_done: bool,
    /// Cradle nft ingress tags by interface name, in
    /// first-seen order (F76 sub-mechanism: under the
    /// fwd VRF the forward/input/classify hooks see
    /// IN=fwd, not the physical ingress name — tranche
    /// 36 counter/log-measured — so ingress identity
    /// is tagged into the conntrack mark at prerouting,
    /// where the physical iifname still matches, and
    /// the later hooks match the tag).
    nft_ingress_tags: Vec<(String, u32)>,
    /// Default VXLAN UDP port from `add-vxlan-config`.
    vxlan_port: Option<u64>,
    /// Switch bridges built so far.
    switches: Vec<Switch>,
    /// Configured RX bandwidth (Mbps) per `dev_id`,
    /// from the `add-interface` params'
    /// `bandwidthMbps` (the management config); the QoS
    /// policy slice derives its policer rates from it,
    /// as the original does from its stored interface
    /// params. Collected in a pre-pass so the request
    /// order in the set does not matter.
    iface_rx_mbps: HashMap<String, u64>,
    /// Configured TX bandwidth (Mbps) per `dev_id`,
    /// collected in the same pre-pass; the kernel-family
    /// QoS slice (ED-07) derives its HTB tree rates
    /// from it.
    iface_tx_mbps: HashMap<String, u64>,
    /// Kernel-family QoS (ED-07): the interface names
    /// that already carry a rendered tc tree, mapped to
    /// the policy that rendered it. One HTB root exists
    /// per interface, so the first policy to name an
    /// interface owns its tree; later policies for the
    /// same interface are counted in the notes.
    qos_tc_owner: HashMap<String, String>,
    /// ED-18a step 3: the af-packet WAN interfaces'
    /// physical kernel netdev names by `dev_id` (the
    /// listed WANs only, resolved by the target from
    /// the host inventory / interface map — design
    /// section 3.4). A QoS policy bound to a `dev_id`
    /// present here renders its HTB tree on that
    /// physical name; a policy bound anywhere else
    /// keeps patch 47's counted degradation. Empty on
    /// every other data plane.
    af_packet_physical: HashMap<String, String>,
    /// Application identification (ED-11, design
    /// 12.6): the set's applications, from the latest
    /// `add-application` (the verb replaces the whole
    /// identification set — the wire update path, as in
    /// the original's router API, which simulates a
    /// remove of the stored set in front of every add).
    /// Rendered in `finish`, once the QoS state the
    /// DSCP derivation reads is complete.
    applications: Vec<AppIdent>,
    /// The QoS traffic map as (service class,
    /// importance) → queue, collected from
    /// `add-qos-traffic-map` on every data plane (the
    /// VPP form also emits its plan lines; the kernel
    /// form's only consumer is the application
    /// identification derivation, ED-11).
    qos_traffic_map: HashMap<(String, String), String>,
    /// The QoS queues' DSCP rewrites (queue → tag),
    /// collected from `add-qos-policy` on every data
    /// plane; the application identification derivation
    /// reads them exactly as the egress map does.
    qos_queue_dscp: HashMap<String, String>,
    /// VPP QoS (patch 47): the outbound scheduling
    /// parameters counted as not applied; the plan note
    /// is deferred to `finish`, where ED-11 decides the
    /// classification-policer half of the same note.
    qos_vpp_scheduling_dropped: usize,
    /// VPP QoS (patch 47): the (policy, interface)
    /// classification-policer attachments; their fate
    /// (attached in per-importance form by ED-11, or
    /// counted as not applied) is decided in `finish`.
    qos_vpp_attach_pending: usize,
    /// Kernel-family QoS (ED-07): the traffic-map
    /// entries counted at the verb; the note is
    /// deferred to `finish`, where ED-11 decides
    /// whether the set's application identification
    /// consumed the map.
    qos_map_kernel_entries: usize,
    /// Kernel-family QoS (patch 60): the
    /// classification policers counted at the verb;
    /// the note is deferred to `finish`, where ED-11
    /// decides whether the classification ladder
    /// applied them.
    qos_kernel_classification_dropped: usize,
    /// Kernel-family QoS policy interfaces that carry
    /// an inbound policer section, as (interface, RX
    /// kbps, high %, medium %, low %): the ED-11
    /// classification ladder's rates basis on kernel
    /// planes (the VPP form's applier reads the same
    /// figures from the plan's `qos` lines instead).
    qos_kernel_policies: Vec<(String, u64, u64, u64, u64)>,
    /// The nftables classification chain has been
    /// created in the plan (ED-11).
    nft_classify_done: bool,
    /// Locally configured interfaces (AG-05), by dev_id.
    local_ifaces: Vec<(String, LocalIface)>,
    /// Kernel-family device-creation lines of local
    /// interfaces, rendered by `finish` ahead of the
    /// generated address commands (a device must exist
    /// before it is addressed).
    local_creates: Vec<String>,
    /// Deferred OSPF/BGP announcements of local
    /// interfaces (AG-05), resolved in `finish`.
    local_announce: Vec<LocalAnnounce>,
    /// Link-monitor definitions (ED-15), upserted by
    /// id as the `add-link-monitor` verbs arrive (the
    /// original stores the requests in its system
    /// configuration under the same key).
    link_monitors: Vec<LinkMonitorDef>,
    /// Interfaces under link monitoring (ED-15), one
    /// per device id, collected from the
    /// `monitorInternet` setting of WAN interfaces and
    /// of static default routes.
    monitored_links: Vec<MonitoredLink>,
    /// Healing policies (ED-17), upserted by id as
    /// the `add-healing-policy` verbs arrive.
    healing_policies: Vec<HealingPolicy>,
    /// NetworkManager connections designated by the
    /// set's kernel-owned interfaces (AG-11), upserted
    /// by connection name as the verbs arrive.
    nm_connections: Vec<crate::nm::NmConnection>,
}

impl Default for Translator {
    fn default() -> Self {
        Translator {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::VppDpdk,
            zebra_static: Vec::new(),
            zebra_ospf_router_id: None,
            zebra_ospf_redistribute: Vec::new(),
            zebra_ospf_areas: Vec::new(),
            zebra_bgp: None,
            zebra_prefix_sets: Vec::new(),
            zebra_policies: Vec::new(),
            ifaces: Vec::new(),
            vpp_cli: Vec::new(),
            vpp_api: Vec::new(),
            host_config: Vec::new(),
            host_commands: Vec::new(),
            host_files: Vec::new(),
            swanctl_connections: Vec::new(),
            swanctl_secrets: Vec::new(),
            notes: Vec::new(),
            frr_interfaces: Vec::new(),
            frr_ospf: Vec::new(),
            frr_routes: Vec::new(),
            frr_prefix_lists: Vec::new(),
            frr_route_maps: Vec::new(),
            frr_bgp_asn: None,
            frr_bgp: Vec::new(),
            bgp_skeleton_done: false,
            frr_general: Vec::new(),
            redistribute_static: false,
            host_seq: 0,
            loop_seq: 0,
            gre_seq: 0,
            vxlan_seq: 0,
            bridge_seq: 1,
            sa_seq: 100,
            tunnels: Vec::new(),
            lan_nat_loopback_done: false,
            lan_nat_loopback_name: None,
            lan_nat_prefixes: Vec::new(),
            lan_nat_dummy_done: false,
            nat_feature_done: false,
            nat1_external_addrs: Vec::new(),
            nft_table_done: false,
            nft_nat_done: false,
            nft_filter_done: false,
            nft_ingress_done: false,
            nft_ingress_tags: Vec::new(),
            vxlan_port: None,
            switches: Vec::new(),
            iface_rx_mbps: HashMap::new(),
            iface_tx_mbps: HashMap::new(),
            qos_tc_owner: HashMap::new(),
            af_packet_physical: HashMap::new(),
            applications: Vec::new(),
            qos_traffic_map: HashMap::new(),
            qos_queue_dscp: HashMap::new(),
            qos_vpp_scheduling_dropped: 0,
            qos_vpp_attach_pending: 0,
            qos_map_kernel_entries: 0,
            qos_kernel_classification_dropped: 0,
            qos_kernel_policies: Vec::new(),
            nft_classify_done: false,
            local_ifaces: Vec::new(),
            local_creates: Vec::new(),
            local_announce: Vec::new(),
            link_monitors: Vec::new(),
            monitored_links: Vec::new(),
            healing_policies: Vec::new(),
            nm_connections: Vec::new(),
        }
    }
}

impl Translator {
    /// A translator for one request set, rendering routing
    /// configuration for `plane`.
    /// A translator for one request set, rendering for
    /// the given control and data planes.
    fn with_options(plane: ControlPlane, dataplane: DataPlane) -> Self {
        Translator {
            plane,
            dataplane,
            ..Default::default()
        }
    }
}

impl Translator {
    /// The request's `wanNatEnabled` (bool or the
    /// string forms the fork shapes carry); absent means
    /// enabled, the original agent's default.
    fn wan_nat_enabled_of(params: &Value) -> bool {
        params
            .get("wanNatEnabled")
            .and_then(bool_value)
            .unwrap_or(true)
    }

    /// The request's `wanNatAddresses` pool, as strings.
    fn wan_nat_addresses_of(params: &Value) -> Vec<String> {
        params
            .get("wanNatAddresses")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Allocates the next linux-cp host name (`vpp<N>`).
    fn alloc_host(&mut self) -> String {
        let name = format!("vpp{}", self.host_seq);
        self.host_seq += 1;
        name
    }

    fn host_name_for(&self, dev_id: &str) -> Result<String, EdgeError> {
        self.ifaces
            .iter()
            .find(|iface| iface.dev_id == dev_id)
            .map(|iface| iface.host_name.clone())
            .ok_or_else(|| EdgeError::Invalid(format!("unknown dev_id {dev_id}")))
    }

    /// The binding a static route's `dev_id` names, as
    /// `(host, tunnel_ref)`: a physical interface already
    /// in the set resolves to its host name at once; a
    /// tunnel-device reference (`fwvx<N>` / `fwg<N>`) is
    /// carried to `finish`, where the tunnel verb has run
    /// and the reference resolves to the tunnel's routing
    /// host (the tunnel device itself on kernel-family
    /// planes, its loopback pair on VPP planes) — or is
    /// refused there as an unknown dev_id when the set
    /// carries no such tunnel (F15). Anything else is an
    /// unknown dev_id here, as before.
    fn route_binding(&self, dev_id: &str) -> Result<(Option<String>, Option<String>), EdgeError> {
        if self.ifaces.iter().any(|iface| iface.dev_id == dev_id) {
            return Ok((Some(self.host_name_for(dev_id)?), None));
        }
        if tunnel_ref_number(dev_id).is_some() {
            return Ok((None, Some(dev_id.to_string())));
        }
        Err(EdgeError::Invalid(format!("unknown dev_id {dev_id}")))
    }

    fn add_interface(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        // An Edge Loopback (ED-16) is classified by its
        // dev_id alone, as on the original edge
        // (`fwutils.is_loopback_interface`): the request is
        // an ordinary add-interface whose dev_id is
        // `loopback:<n>`, independent of the deviceType
        // fields a physical device carries.
        if dev_id.starts_with("loopback:") {
            return self.add_edge_loopback(params);
        }
        let device_type = params
            .get("deviceType")
            .and_then(Value::as_str)
            .unwrap_or("dpdk");
        if device_type != "dpdk" {
            // LTE / WiFi devices are kernel-owned (AG-08):
            // they get the kernel-owned treatment, not a
            // linux-cp pair. The remaining non-DPDK types
            // keep the standing note.
            if device_type.eq_ignore_ascii_case("lte") || device_type.eq_ignore_ascii_case("wifi") {
                return self.add_kernel_interface(params, names, device_type);
            }
            self.notes.push(format!(
                "add-interface {dev_id}: deviceType {device_type} is Linux-owned; deferred to a later slice"
            ));
            return Ok(());
        }
        let vpp_name = names.get(dev_id).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "no VPP interface name resolved for dev_id {dev_id}"
            ))
        })?;
        let ml_labels = ml_labels_of(params);
        let host_name = if self.dataplane.uses_vpp() {
            self.alloc_host()
        } else {
            // No linux-cp pair exists: the routing daemon
            // sees the interface under its real name.
            vpp_name.clone()
        };
        let dhcp = params.get("dhcp").and_then(bool_value) == Some(true);
        // An interface whose address equals a switch
        // bridge's address is an L2 member of that bridge:
        // the address lives on the BVI, not on the port.
        let member_of = params
            .get("addr")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .and_then(|addr| self.switches.iter().position(|switch| switch.addr == addr));
        if dhcp {
            // The IPv4 address is acquired on the Linux
            // side and linux-nl syncs it into VPP — the
            // reverse of the static case. DHCP is an IPv4
            // lease: it suppresses only the IPv4 address.
            // The static addr6 still renders (finding
            // F67: suppressing both families withdrew the
            // IPv6 address on the static-to-DHCP switch
            // and blackholed the gateway6 candidate).
            if self.dataplane.uses_vpp() {
                self.notes.push(format!(
                    "add-interface {dev_id}: DHCP interface; IPv4 address is learned on {host_name} and synced into VPP by linux-nl"
                ));
            } else {
                self.notes.push(format!(
                    "add-interface {dev_id}: DHCP interface; IPv4 address is acquired on {vpp_name} directly (no VPP on this data plane)"
                ));
            }
            if member_of.is_none() {
                if let Some(addr6) = params
                    .get("addr6")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    self.vpp_cli
                        .push(format!("set interface ip address {vpp_name} {addr6}"));
                }
            }
        } else if member_of.is_none() {
            for key in ["addr", "addr6"] {
                if let Some(addr) = params.get(key).and_then(Value::as_str) {
                    if !addr.is_empty() {
                        self.vpp_cli
                            .push(format!("set interface ip address {vpp_name} {addr}"));
                    }
                }
            }
        }
        // F47: the saved MTU reaches the VPP interface
        // before the linux-cp pair is created, so the
        // tap is born at the same MTU; the real target
        // additionally sets and reads back the tap side
        // after the CLI section, because linux-cp sync
        // alone left the tap at VPP's 9000 default in
        // tranche 17 (the field was consumed by nobody).
        // The packet form is the L3 MTU setter the
        // loopbacks already use (F25).
        let mtu = interface_mtu(params, &format!("add-interface {dev_id}"))?;
        self.vpp_cli
            .push(format!("set interface mtu packet {mtu} {vpp_name}"));
        self.vpp_cli
            .push(format!("set interface state {vpp_name} up"));
        self.vpp_cli
            .push(format!("lcp create {vpp_name} host-if {host_name}"));
        // F57 stage 2: consume the stage-1 `gateway6`
        // boundary field. A switch member's addresses
        // live on the bridge BVI, which carries no IPv6
        // form in this rendering, so its gateway6 cannot
        // render either -- noted, never silent (the
        // patch-178 audit then names any IPv6 rule the
        // labels cannot steer).
        let gateway6 = match gateway6_of(params, dev_id)? {
            Some(gateway6) if member_of.is_some() => {
                // F73: when the bridge carries the
                // members' shared addr6 the disclosure
                // changes shape — the address renders on
                // the bridge, but a switch member still
                // renders no gateway6 candidate.
                let bridge_addr6 = member_of.and_then(|idx| self.switches[idx].addr6.clone());
                self.notes.push(match bridge_addr6 {
                    Some(addr6) => format!(
                        "add-interface {dev_id}: gateway6 {gateway6} is not rendered — the interface is a switch member (the bridge carries addr6 {addr6}, but no default-route candidate renders for a member)"
                    ),
                    None => format!(
                        "add-interface {dev_id}: gateway6 {gateway6} is not rendered — the interface is a switch member and the bridge rendering carries no IPv6 address"
                    ),
                });
                None
            }
            other => other,
        };
        // F73: a member translated after its switch
        // whose addr6 the bridge does not carry loses
        // the address at the port; on VPP planes nothing
        // else discloses that (the kernel-family finish
        // note covers the other planes), so name it here
        // instead of dropping it silently. When the
        // bridge carries the same addr6 it renders on
        // the BVI and there is nothing to disclose.
        if let Some(switch_idx) = member_of {
            if self.dataplane.uses_vpp() {
                if let Some(addr6) = params
                    .get("addr6")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    let carried = self.switches[switch_idx].addr6.as_deref()
                        == canonical_ipv6_cidr(addr6).as_deref();
                    if !carried {
                        self.notes.push(format!(
                            "add-interface {dev_id}: addr6 {addr6} is not programmed — the interface is a switch member and the bridge carries no matching IPv6 address (F73)"
                        ));
                    }
                }
            }
        }
        let gateway = params
            .get("gateway")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let has_addr = params
            .get("addr")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
        // The IPv4 link renders exactly as before when
        // no gateway6 is present (existing sets are
        // byte-identical). With gateway6, a WAN with no
        // IPv4 gateway, address or DHCP is v6-only: an
        // IPv4 `via ?` link would claim an IPv4 link
        // behind the labels that does not exist.
        let ml_link_v4 =
            !ml_labels.is_empty() && (gateway6.is_none() || gateway.is_some() || has_addr || dhcp);
        if ml_link_v4 {
            // The interface carries path labels: program
            // the multilink link. The next hop is the
            // interface gateway when the request carries
            // one; otherwise the applier resolves it, as
            // in the original (design section 5.2).
            let via = gateway.unwrap_or("?");
            if via == "?" && self.dataplane == DataPlane::Cradle {
                // No zebra-rs nexthop form keys an
                // interface-only link (ED-08): the link
                // is recorded but unusable for cradle
                // steering until a gateway is known.
                self.notes.push(format!(
                    "add-interface {dev_id}: multilink link has no gateway; zebra-rs nexthops are keyed by address, so the link cannot steer on the cradle data plane"
                ));
            }
            self.vpp_api.push(format!(
                "multilink link add {dev_id} labels {} via {via} if {vpp_name}",
                ml_labels.join(",")
            ));
        }
        if let Some(gateway6) = &gateway6 {
            // The IPv6 multilink link: same labels, same
            // interface, via gateway6, under the
            // family-ized link key `{dev_id}#v6` so the
            // two families' links never collide in any
            // keyed state (the VPP target's recorded
            // links, the kernel/cradle desired sets, the
            // quality monitor's trackers). Every plane
            // consumes the same plan line: the VPP
            // plug-in's link6/policy6 surface (AF-XDP,
            // DPDK and the ED-18a af-packet hybrid alike
            // -- the hybrid's WAN is an af-packet host
            // interface in VPP, so the link and the ip6
            // attach arc render exactly as on DPDK; only
            // its carrier feed stays unwired, ED-18a),
            // the kernel form's `ip -6` rule/table
            // steering, and cradle's zebra-rs static
            // nexthop (address + interface, so a
            // link-local gateway6 is keyed with its
            // device). The patch-178 audit reads these
            // lines, so a rule with this link behind its
            // labels is no longer noted; addr6 without
            // gateway6 keeps the note.
            if !ml_labels.is_empty() {
                self.vpp_api.push(format!(
                    "multilink link add {dev_id}#v6 labels {} via {gateway6} if {vpp_name}",
                    ml_labels.join(",")
                ));
            }
            // The IPv6 default route is a candidate
            // derived in `finish` from this gateway6 and
            // the shared WAN metric (F60), competing with
            // operator and learned candidates instead of
            // rendering as an FRR/zebra static that a
            // host RA route could shadow (tranche 24).
        }
        let iface_type = params
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let addr_cidr = params
            .get("addr")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let addr6_cidr = params
            .get("addr6")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let addr = addr_cidr
            .as_deref()
            .map(|value| strip_prefix(value).to_string());
        let addr_programmed = !dhcp && member_of.is_none() && addr.is_some();
        let addr6_programmed = member_of.is_none() && addr6_cidr.is_some();
        let ospf_host = host_name.clone();
        let ospf_addr = if dhcp { None } else { addr_cidr.clone() };
        self.ifaces.push(Iface {
            dev_id: dev_id.to_string(),
            host_name,
            iface_type: iface_type.clone(),
            addr,
            addr_cidr,
            addr6_cidr,
            addr_programmed,
            addr6_programmed,
            resolved_name: vpp_name.clone(),
            ml_labels,
            ml_link_v4,
            gateway6,
            gateway: gateway.map(str::to_string),
            metric: interface_metric(params, dev_id)?,
            dhcp,
            switch_member: member_of.is_some(),
            kernel_owned: false,
            nm_managed: false,
            edge_loopback: false,
            wan_nat_enabled: Self::wan_nat_enabled_of(params),
            wan_nat_addresses: Self::wan_nat_addresses_of(params),
            mtu,
        });
        // Link monitoring (ED-15) attaches through the
        // WAN interface's `monitorInternet` setting —
        // the only attachment the management feature
        // defines.
        if iface_type == "WAN" {
            self.note_monitor_attachment(params, dev_id, vpp_name);
        }
        // G1: a physical interface's OSPF designation
        // renders here (it was parsed by nobody before
        // patch 150, so no network line ever reached
        // FRR). A bridge member carries no address of
        // its own — the BVI does — so its designation is
        // counted, not rendered on the member.
        if member_of.is_some() {
            if interface_ospf(params, dev_id)?.0.is_some() {
                self.notes.push(format!(
                    "add-interface {dev_id}: OSPF designated on a bridge member; the address lives on the BVI, so the designation is not rendered on the member"
                ));
            }
        } else {
            self.note_interface_ospf(params, dev_id, &ospf_host, ospf_addr.as_deref())?;
        }
        if let Some(switch_idx) = member_of {
            let bridge = self.switches[switch_idx].bridge;
            self.vpp_cli
                .push(format!("set interface l2 bridge {vpp_name} {bridge}"));
            self.switches[switch_idx].joined.push(dev_id.to_string());
        }
        Ok(())
    }

    /// `add-interface` for an Edge Loopback (ED-16,
    /// design 12.8): the operator-configured per-device
    /// loopback — an always-up local address, independent
    /// of the LAN/WAN interfaces' state, reachable from
    /// the other edges (the address an operator uses to
    /// reach the device itself when its LAN is down, and
    /// an inter-edge contact point that does not collide
    /// with site LAN ranges). The original classifies the
    /// request by dev_id alone
    /// (`fwutils.is_loopback_interface`: `loopback:<n>`)
    /// and maps the index into its reserved VPP loopback
    /// instance range (`get_loopback_interface_id`:
    /// 16290..=16299), creating the loopback with
    /// `create_loopback_instance`. An index outside the
    /// range has no instance on the original and its
    /// translation fails; here it is a conversion error
    /// naming the range.
    ///
    /// Rendering: on the VPP planes, a loopback of the
    /// reserved instance carrying the address, exposed to
    /// Linux through linux-cp like the routing loopbacks
    /// (the original reflects it into its netplan
    /// configuration the same way). On the kernel-family
    /// planes, a dummy device of the same name, created
    /// and addressed with host `ip` commands — the
    /// kernel-owned treatment, except that the plan
    /// creates this device, so its remove deletes it
    /// again. The loopback registers in the interface
    /// table, so routes and `add-ospf-interface` resolve
    /// it like any other interface.
    ///
    /// OSPF advertisement follows the original's generic
    /// interface rule (its add-interface translation calls
    /// `ospf_network_add` when the request's `routing`
    /// names OSPF): the loopback's address joins the
    /// routing rendering — a `network <addr> area <area>`
    /// line in the FRR `router ospf` block (area from
    /// `ospf.area`, default 0.0.0.0), and on the zebra-rs
    /// plane the per-interface area entry that is that
    /// model's equivalent (the form the local interfaces'
    /// announcements take in `finish`).
    fn add_edge_loopback(&mut self, params: &Value) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let suffix = dev_id.strip_prefix("loopback:").unwrap_or_default();
        let index: u64 = suffix.parse().map_err(|_| {
            EdgeError::Invalid(format!(
                "add-interface {dev_id}: not a loopback index (expected loopback:<n>)"
            ))
        })?;
        let instance = EDGE_LOOPBACK_INSTANCE_MIN + index;
        if instance > EDGE_LOOPBACK_INSTANCE_MAX {
            return Err(EdgeError::Invalid(format!(
                "add-interface {dev_id}: loopback index {index} is outside the original's logical loopback range (instances {EDGE_LOOPBACK_INSTANCE_MIN}..={EDGE_LOOPBACK_INSTANCE_MAX})"
            )));
        }
        let name = format!("loop{instance}");
        let addr_cidr = loopback_addr(params, "addr", dev_id)?.ok_or_else(|| {
            EdgeError::Invalid(format!("add-interface {dev_id}: loopback without an addr"))
        })?;
        let addr6_cidr = loopback_addr(params, "addr6", dev_id)?;
        if let Some(gateway6) = gateway6_of(params, dev_id)? {
            self.notes.push(format!(
                "add-interface {dev_id}: gateway6 {gateway6} is not rendered on an Edge Loopback (a logical interface has no WAN next hop)"
            ));
        }
        let iface_type = params
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        // F47 same-class audit: the edge loopback's pair
        // carried no MTU either, so its tap sat at VPP's
        // 9000 default; the request's MTU (default 1500)
        // now renders on both forms.
        let mtu = interface_mtu(params, &format!("add-interface {dev_id}"))?;
        let (host_name, addr_programmed) = if self.dataplane.uses_vpp() {
            let host_name = self.alloc_host();
            self.vpp_cli
                .push(format!("create loopback interface instance {instance}"));
            self.vpp_cli
                .push(format!("set interface ip address {name} {addr_cidr}"));
            if let Some(addr6) = &addr6_cidr {
                self.vpp_cli
                    .push(format!("set interface ip address {name} {addr6}"));
            }
            self.vpp_cli
                .push(format!("set interface mtu packet {mtu} {name}"));
            self.vpp_cli.push(format!("set interface state {name} up"));
            self.vpp_cli
                .push(format!("lcp create {name} host-if {host_name}"));
            (host_name, true)
        } else {
            self.host_commands
                .push(format!("ip link add {name} type dummy"));
            self.host_commands
                .push(format!("ip address add {addr_cidr} dev {name}"));
            if let Some(addr6) = &addr6_cidr {
                self.host_commands
                    .push(format!("ip address add {addr6} dev {name}"));
            }
            self.host_commands
                .push(format!("ip link set dev {name} mtu {mtu}"));
            self.host_commands
                .push(format!("ip link set dev {name} up"));
            (name.clone(), false)
        };
        self.ifaces.push(Iface {
            dev_id: dev_id.to_string(),
            host_name: host_name.clone(),
            iface_type,
            addr: Some(strip_prefix(&addr_cidr).to_string()),
            addr_cidr: Some(addr_cidr.clone()),
            addr6_cidr: addr6_cidr.clone(),
            addr_programmed,
            addr6_programmed: addr6_cidr.is_some(),
            resolved_name: name,
            ml_labels: Vec::new(),
            ml_link_v4: false,
            gateway6: None,
            gateway: None,
            metric: None,
            dhcp: false,
            switch_member: false,
            kernel_owned: false,
            nm_managed: false,
            edge_loopback: true,
            wan_nat_enabled: false,
            wan_nat_addresses: Vec::new(),
            mtu,
        });
        self.note_interface_ospf(params, dev_id, &host_name, Some(&addr_cidr))?;
        Ok(())
    }

    /// `add-interface` for a kernel-owned device (LTE /
    /// WiFi, AG-08): modem and WiFi control is delegated
    /// to the kernel by design (maintainer decision
    /// 2026-12-09) — the agent grows no modem tooling (no
    /// ModemManager/QMI/AT commands). Two forms:
    ///
    /// - No `configuration` in the request: the device is
    ///   configured like any other kernel-owned interface
    ///   — addresses and link state as host `ip` commands
    ///   on every data plane (AG-08), NetworkManager is
    ///   never invoked.
    /// - A fork-model `configuration` is present (WiFi
    ///   bands, or LTE APN/credentials): the interface is
    ///   designated for NetworkManager bring-up (AG-11) —
    ///   the plan carries one typed NM connection owning
    ///   the radio/bearer *and* the addressing, and no
    ///   host `ip` commands are emitted for it, so the
    ///   agent never fights NM for the same device.
    ///
    /// Either way the device never enters VPP and it
    /// registers in the interface table under its kernel
    /// name, so routes, OSPF and policies can reference it.
    fn add_kernel_interface(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
        device_type: &str,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let name = names
            .get(dev_id)
            .ok_or_else(|| {
                EdgeError::Invalid(format!("no interface name resolved for dev_id {dev_id}"))
            })?
            .clone();
        let ml_labels = ml_labels_of(params);
        if !ml_labels.is_empty() {
            self.notes.push(format!(
                "add-interface {dev_id}: multilink labels {} are not generated for a kernel-owned interface (multilink is a VPP-plane feature)",
                ml_labels.join(",")
            ));
        }
        let gateway6 = gateway6_of(params, dev_id)?;
        if let Some(gateway6) = &gateway6 {
            // The kernel-owned form's addressing belongs
            // to the host / NetworkManager (AG-08/AG-11),
            // so no `#v6` multilink link renders; the
            // IPv6 default-route candidate does (F60:
            // plain DIA parity for LTE/WiFi WANs), bound
            // to the kernel device. Named, never silent:
            // the patch-178 audit still names an IPv6
            // rule these labels cannot steer.
            self.notes.push(format!(
                "add-interface {dev_id}: gateway6 {gateway6} renders a default-route candidate on the kernel-owned interface; no IPv6 multilink link renders (its addressing is host/NetworkManager-owned)"
            ));
        }
        let gateway = params
            .get("gateway")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let dhcp = params.get("dhcp").and_then(bool_value) == Some(true);
        // F47 same-class audit: the kernel-owned form
        // ignored the saved MTU too.
        let mtu = interface_mtu(params, &format!("add-interface {dev_id}"))?;
        let iface_type = params
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let addr_cidr = params
            .get("addr")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let addr6_cidr = params
            .get("addr6")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let addr = addr_cidr
            .as_deref()
            .map(|value| strip_prefix(value).to_string());
        // AG-11: a non-empty fork-model configuration
        // designates NetworkManager bring-up. An empty or
        // absent one is the AG-08 plain form.
        let configuration = params
            .get("configuration")
            .filter(|value| value.as_object().map(|obj| !obj.is_empty()) == Some(true));
        let mut nm_managed = false;
        match configuration {
            Some(configuration) if device_type.eq_ignore_ascii_case("wifi") => {
                nm_managed = self.nm_wifi_connection(
                    dev_id,
                    &name,
                    configuration,
                    dhcp,
                    addr_cidr.as_deref(),
                    addr6_cidr.as_deref(),
                )?;
            }
            Some(configuration) => {
                nm_managed =
                    self.nm_gsm_connection(dev_id, &name, configuration, params.get("metric"))?;
            }
            None => {}
        }
        if nm_managed {
            self.notes.push(format!(
                "add-interface {dev_id}: deviceType {device_type} is kernel-owned and carries a configuration; brought up through NetworkManager (AG-11)"
            ));
            if mtu != 1500 {
                // No NM MTU property is rendered for the
                // WiFi/GSM forms (the property differs by
                // connection type and neither form was
                // probed); disclose instead of dropping.
                self.notes.push(format!(
                    "add-interface {dev_id}: mtu {mtu} is not rendered into the NetworkManager connection; the device keeps its NetworkManager MTU"
                ));
            }
        } else if configuration.is_some() {
            // Designated but disabled in the model (both
            // WiFi bands off, LTE enable=false): no
            // connection is desired, so a previously
            // created one retracts through the record; the
            // plain host form would fight that intent, so
            // only the note is emitted.
            self.notes.push(format!(
                "add-interface {dev_id}: deviceType {device_type} configuration is disabled; no NetworkManager connection is desired (AG-11)"
            ));
        } else {
            self.notes.push(format!(
                "add-interface {dev_id}: deviceType {device_type} is kernel-owned; configured as a plain host interface (modem/WiFi control is delegated to the kernel by design)"
            ));
            if dhcp {
                // The IPv4 address is acquired on the
                // device itself, by whatever the kernel
                // runs on it; the static addr6 still
                // renders (finding F67, as on the VPP
                // form).
                self.notes.push(format!(
                    "add-interface {dev_id}: DHCP interface; IPv4 address is acquired on {name} itself (kernel-owned device)"
                ));
                if let Some(addr6) = &addr6_cidr {
                    self.host_commands
                        .push(format!("ip address add {addr6} dev {name}"));
                }
            } else {
                for key in ["addr", "addr6"] {
                    if let Some(addr) = params.get(key).and_then(Value::as_str) {
                        if !addr.is_empty() {
                            self.host_commands
                                .push(format!("ip address add {addr} dev {name}"));
                        }
                    }
                }
            }
            self.host_commands
                .push(format!("ip link set dev {name} mtu {mtu}"));
            self.host_commands
                .push(format!("ip link set dev {name} up"));
        }
        let ospf_addr = if dhcp { None } else { addr_cidr.clone() };
        self.ifaces.push(Iface {
            dev_id: dev_id.to_string(),
            host_name: name.clone(),
            iface_type: iface_type.clone(),
            addr,
            addr_cidr,
            addr6_cidr,
            addr_programmed: false,
            addr6_programmed: false,
            resolved_name: name.clone(),
            ml_labels: Vec::new(),
            ml_link_v4: false,
            gateway6,
            gateway,
            metric: interface_metric(params, dev_id)?,
            dhcp,
            switch_member: false,
            kernel_owned: true,
            nm_managed,
            edge_loopback: false,
            wan_nat_enabled: Self::wan_nat_enabled_of(params),
            wan_nat_addresses: Self::wan_nat_addresses_of(params),
            mtu,
        });
        // A kernel-owned WAN device (an LTE modem is
        // the original's monitored case) attaches to
        // link monitoring the same way (ED-15).
        if iface_type == "WAN" {
            self.note_monitor_attachment(params, dev_id, &name);
        }
        // G1: the OSPF designation renders on the
        // kernel name, as on a physical interface.
        self.note_interface_ospf(params, dev_id, &name, ospf_addr.as_deref())?;
        Ok(())
    }

    /// Upserts one NM connection into the plan's set
    /// (AG-11), keyed by connection name: the interface
    /// configuration and the `add-lte` verb describe the
    /// same bearer, so the later verb wins wholesale.
    fn upsert_nm_connection(&mut self, conn: crate::nm::NmConnection) {
        self.nm_connections.retain(|seen| seen.name != conn.name);
        self.nm_connections.push(conn);
    }

    /// The addressing properties of an NM connection
    /// (AG-11): DHCP is `auto`, a static address is
    /// `manual`, neither is `disabled` — NetworkManager
    /// owns the addressing of a designated interface, so
    /// an unaddressed family must not acquire one behind
    /// the model's back.
    fn nm_addressing(
        dhcp: bool,
        addr_cidr: Option<&str>,
        addr6_cidr: Option<&str>,
    ) -> Vec<crate::nm::NmProperty> {
        use crate::nm::NmProperty;
        let mut properties = Vec::new();
        if dhcp {
            properties.push(NmProperty::new("ipv4.method", "auto"));
        } else if let Some(addr) = addr_cidr {
            properties.push(NmProperty::new("ipv4.method", "manual"));
            properties.push(NmProperty::new("ipv4.addresses", addr));
        } else {
            properties.push(NmProperty::new("ipv4.method", "disabled"));
        }
        if let Some(addr6) = addr6_cidr {
            properties.push(NmProperty::new("ipv6.method", "manual"));
            properties.push(NmProperty::new("ipv6.addresses", addr6));
        } else if dhcp {
            properties.push(NmProperty::new("ipv6.method", "auto"));
        } else {
            properties.push(NmProperty::new("ipv6.method", "disabled"));
        }
        properties
    }

    /// The WiFi form of AG-11: the fork model's
    /// per-band access-point configuration
    /// (`configuration.{"2.4GHz","5GHz"}` with `enable`,
    /// `ssid`, `password`, `operationMode`, `channel`,
    /// `securityMode`, `hideSsid`, `region`) as one NM
    /// AP-mode connection. Exactly one band may be
    /// enabled (the fork's own validation). Returns
    /// whether a connection is desired.
    fn nm_wifi_connection(
        &mut self,
        dev_id: &str,
        name: &str,
        configuration: &Value,
        dhcp: bool,
        addr_cidr: Option<&str>,
        addr6_cidr: Option<&str>,
    ) -> Result<bool, EdgeError> {
        use crate::nm::{connection_name, NmConnection, NmKind, NmProperty};
        let invalid = |why: String| {
            EdgeError::Invalid(format!("add-interface {dev_id}: wifi configuration {why}"))
        };
        let mut enabled: Vec<(&str, &Value)> = Vec::new();
        for band in ["2.4GHz", "5GHz"] {
            if let Some(cfg) = configuration.get(band) {
                if cfg.get("enable").and_then(bool_value) == Some(true) {
                    enabled.push((band, cfg));
                }
            }
        }
        if enabled.len() > 1 {
            return Err(invalid(
                "enables both bands; dual band at the same time is not supported".into(),
            ));
        }
        let Some((band, cfg)) = enabled.first() else {
            return Ok(false);
        };
        let text = |key: &str| {
            cfg.get(key)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        };
        let ssid = text("ssid").ok_or_else(|| invalid("is enabled without an ssid".into()))?;
        let security = text("securityMode").unwrap_or("open");
        let mut properties = vec![
            NmProperty::new("802-11-wireless.mode", "ap"),
            NmProperty::new("802-11-wireless.ssid", ssid),
            NmProperty::new(
                "802-11-wireless.band",
                if *band == "5GHz" { "a" } else { "bg" },
            ),
        ];
        if let Some(channel) = cfg.get("channel").filter(|value| !value.is_null()) {
            let channel: u64 = u64_value(channel)
                .ok_or_else(|| invalid(format!("channel {channel} is not a number")))?;
            if channel > 0 {
                properties.push(NmProperty::new(
                    "802-11-wireless.channel",
                    channel.to_string(),
                ));
            }
        }
        if cfg.get("hideSsid").and_then(bool_value) == Some(true) {
            properties.push(NmProperty::new("802-11-wireless.hidden", "yes"));
        }
        match security {
            "open" => {}
            "wpa-psk" | "wpa2-psk" => {
                let password = text("password").ok_or_else(|| {
                    invalid(format!("securityMode {security} without a password"))
                })?;
                if password.len() < 8 {
                    return Err(invalid("wifi password is shorter than 8 characters".into()));
                }
                properties.push(NmProperty::new(
                    "802-11-wireless-security.key-mgmt",
                    "wpa-psk",
                ));
                properties.push(NmProperty::new(
                    "802-11-wireless-security.proto",
                    if security == "wpa2-psk" { "rsn" } else { "wpa" },
                ));
                // The model's encryption is fixed to
                // aes-ccmp (the fork schema allows nothing
                // else).
                properties.push(NmProperty::new("802-11-wireless-security.pairwise", "ccmp"));
                properties.push(NmProperty::new("802-11-wireless-security.group", "ccmp"));
                properties.push(NmProperty::secret("802-11-wireless-security.psk", password));
            }
            other => {
                return Err(invalid(format!(
                    "securityMode {other} is not supported (open, wpa-psk, wpa2-psk)"
                )));
            }
        }
        // Counted degradations, never silent: the region
        // is a host-global kernel regulatory domain (not
        // per-connection in NM, and setting it would move
        // every radio on the host), and the operation
        // mode's PHY generation is the driver's choice
        // within the band.
        if let Some(region) = text("region") {
            self.notes.push(format!(
                "add-interface {dev_id}: wifi region {region} is not applied (the kernel regulatory domain is host-global, not per-connection; set it on the host)"
            ));
        }
        if let Some(mode) = text("operationMode") {
            self.notes.push(format!(
                "add-interface {dev_id}: wifi operationMode {mode} is expressed as the {band} band only (the PHY generation within the band is the driver's choice)"
            ));
        }
        properties.extend(Self::nm_addressing(dhcp, addr_cidr, addr6_cidr));
        self.upsert_nm_connection(NmConnection {
            name: connection_name(dev_id, NmKind::WifiAp),
            dev_id: dev_id.to_string(),
            ifname: name.to_string(),
            kind: NmKind::WifiAp,
            properties,
        });
        Ok(true)
    }

    /// The LTE form of AG-11: the fork model's modem
    /// configuration (`enable`, `apn`, `auth`, `user`,
    /// `password`, `pin`) as one NM GSM connection. The
    /// modem presents a kernel netdev and NetworkManager
    /// drives the bearer — the agent still never speaks
    /// to the modem (no ModemManager/QMI/AT tooling of
    /// its own; NM's own modem handling is the kernel
    /// delegation the maintainer permitted). Addressing
    /// is the carrier's (`auto`), with the model's metric
    /// as the route metric. Returns whether a connection
    /// is desired.
    fn nm_gsm_connection(
        &mut self,
        dev_id: &str,
        name: &str,
        configuration: &Value,
        metric: Option<&Value>,
    ) -> Result<bool, EdgeError> {
        use crate::nm::{connection_name, NmConnection, NmKind, NmProperty};
        let invalid = |why: String| {
            EdgeError::Invalid(format!("add-interface {dev_id}: lte configuration {why}"))
        };
        if configuration.get("enable").and_then(bool_value) == Some(false) {
            return Ok(false);
        }
        let text = |key: &str| {
            configuration
                .get(key)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        };
        let apn = text("apn").ok_or_else(|| invalid("is enabled without an apn".into()))?;
        let mut properties = vec![NmProperty::new("gsm.apn", apn)];
        if let Some(user) = text("user") {
            properties.push(NmProperty::new("gsm.username", user));
        }
        if let Some(password) = text("password") {
            properties.push(NmProperty::secret("gsm.password", password));
        }
        if let Some(pin) = text("pin") {
            properties.push(NmProperty::secret("gsm.pin", pin));
        }
        // The model's PPP authentication choice, as NM's
        // ppp refuse-* switches: exactly the named method
        // stays allowed.
        if let Some(auth) = text("auth") {
            let allowed = match auth.to_ascii_uppercase().as_str() {
                "PAP" => "pap",
                "CHAP" => "chap",
                "MSCHAPV2" => "mschapv2",
                other => {
                    return Err(invalid(format!(
                        "auth {other} is not supported (PAP, CHAP, MSCHAPV2)"
                    )));
                }
            };
            for method in ["pap", "chap", "mschap", "mschapv2", "eap"] {
                properties.push(NmProperty::new(
                    &format!("ppp.refuse-{method}"),
                    if method == allowed { "no" } else { "yes" },
                ));
            }
        }
        properties.push(NmProperty::new("ipv4.method", "auto"));
        properties.push(NmProperty::new("ipv6.method", "auto"));
        // The shared WAN metric is both families'
        // route metric (F60), so the learned NM default
        // competes in the same order the candidate set
        // renders. IPv6 route-metric 0 is forced to
        // 1024 by the kernel, so 0 renders only for
        // IPv4.
        let metric = match metric {
            Some(value) if !value.is_null() => {
                let raw = u64_value(value).ok_or_else(|| {
                    EdgeError::Invalid(format!(
                        "add-interface {dev_id}: metric {value} is not a non-negative integer"
                    ))
                })?;
                Some(
                    crate::defaultroute::validate_metric(raw, &format!("add-interface {dev_id}"))
                        .map_err(EdgeError::Invalid)?,
                )
            }
            _ => None,
        };
        if let Some(metric) = metric {
            properties.push(NmProperty::new("ipv4.route-metric", metric.to_string()));
            if metric > 0 {
                properties.push(NmProperty::new("ipv6.route-metric", metric.to_string()));
            }
        }
        self.upsert_nm_connection(NmConnection {
            name: connection_name(dev_id, NmKind::Gsm),
            dev_id: dev_id.to_string(),
            ifname: name.to_string(),
            kind: NmKind::Gsm,
            properties,
        });
        Ok(true)
    }

    fn remove_interface(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let Some(pos) = self.ifaces.iter().position(|iface| iface.dev_id == dev_id) else {
            // Removing an interface the set never added is a
            // no-op for the dataplane.
            self.notes.push(format!(
                "remove-interface {dev_id}: not a DPDK interface in this set; ignored"
            ));
            return Ok(());
        };
        let iface = self.ifaces.remove(pos);
        // A removed interface leaves link monitoring
        // with it (ED-15).
        self.monitored_links.retain(|link| link.dev_id != dev_id);
        if iface.edge_loopback {
            // Edge Loopback (ED-16): the plan created the
            // device, so the teardown deletes it — the
            // VPP loopback instance on the VPP planes
            // (the form remove-tunnel uses for its
            // loopbacks), the dummy device on the
            // kernel-family planes (deleting the device
            // takes its addresses with it).
            if self.dataplane.uses_vpp() {
                self.vpp_cli
                    .push(format!("lcp delete {}", iface.resolved_name));
                self.vpp_cli.push(format!(
                    "delete loopback interface intfc {}",
                    iface.resolved_name
                ));
            } else {
                self.host_commands
                    .push(format!("ip link set dev {} down", iface.resolved_name));
                self.host_commands
                    .push(format!("ip link del {}", iface.resolved_name));
            }
            return Ok(());
        }
        if iface.kernel_owned {
            if iface.nm_managed {
                // NM-designated device (AG-11): dropping
                // the desired connection retracts it
                // through the applier's record; no host
                // `ip` mirror runs against a device
                // NetworkManager owns.
                self.nm_connections.retain(|conn| conn.dev_id != dev_id);
                return Ok(());
            }
            // Kernel-owned device (AG-08): the teardown is
            // the host-command mirror of the add — the
            // device never entered VPP.
            for key in ["addr", "addr6"] {
                if let Some(addr) = params.get(key).and_then(Value::as_str) {
                    if !addr.is_empty() {
                        self.host_commands
                            .push(format!("ip address del {addr} dev {}", iface.resolved_name));
                    }
                }
            }
            self.host_commands
                .push(format!("ip link set dev {} down", iface.resolved_name));
            return Ok(());
        }
        if iface.ml_link_v4 {
            self.vpp_api.push(format!("multilink link del {dev_id}"));
        }
        if iface.gateway6.is_some() && !iface.ml_labels.is_empty() {
            self.vpp_api.push(format!("multilink link del {dev_id}#v6"));
        }
        let vpp_name = names.get(dev_id).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "no VPP interface name resolved for dev_id {dev_id}"
            ))
        })?;
        for key in ["addr", "addr6"] {
            if let Some(addr) = params.get(key).and_then(Value::as_str) {
                if !addr.is_empty() {
                    self.vpp_cli
                        .push(format!("set interface ip address del {vpp_name} {addr}"));
                }
            }
        }
        self.vpp_cli
            .push(format!("set interface state {vpp_name} down"));
        self.vpp_cli.push(format!("lcp delete {vpp_name}"));
        Ok(())
    }

    /// The zebra-rs form of `add-ospf-interface`: an entry
    /// in the area's interface list, keyed by the linux-cp
    /// host name. `priority` has no confirmed zebra-rs leaf
    /// and is noted; a missing area defaults to the backbone
    /// (the FRR form leaves the interface's area to network
    /// statements this translator does not emit either).
    fn add_ospf_interface_zebra(&mut self, params: &Value) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let host_name = self.host_name_for(dev_id)?;
        let context = format!("add-ospf-interface {dev_id}");
        let area = match params.get("area") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text.is_empty() => None,
            Some(value) => Some(area_value(value, &context)?),
        };
        let cost = u64_field(params, "cost", &context)?;
        let network_type = params
            .get("networkType")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(kebab_network_type);
        let priority = u64_field(params, "priority", &context)?;
        if area.is_none() && cost.is_none() && network_type.is_none() && priority.is_none() {
            return Err(EdgeError::Invalid(format!(
                "add-ospf-interface for {dev_id} carries no OSPF settings"
            )));
        }
        if area.is_none() {
            self.notes.push(format!(
                "add-ospf-interface {dev_id}: no area given; zebra-rs entry placed in area 0.0.0.0"
            ));
        }
        if priority.is_some() {
            self.notes.push(format!(
                "add-ospf-interface {dev_id}: priority has no confirmed zebra-rs leaf; skipped"
            ));
        }
        self.zebra_ospf_add_iface(
            area.as_deref().unwrap_or("0.0.0.0"),
            ZebraOspfIface {
                if_name: host_name,
                network_type,
                cost,
            },
        );
        Ok(())
    }

    /// Renders one interface's OSPF designation (G1):
    /// the original agent's generic add-interface rule
    /// (`ospf_network_add`) on every interface kind, not
    /// only loopbacks. On the FRR plane the interface
    /// address joins the `router ospf` block as a
    /// `network <addr> area <area>` line and the
    /// per-interface knobs (cost, priority, network
    /// type, timers) render in the host interface's
    /// block — the linux-cp pair name on VPP planes,
    /// the real name on kernel planes. An interface
    /// without a static address (DHCP) has no network
    /// line to emit, so the area itself renders as
    /// `ip ospf area` in the interface block, which
    /// enables OSPF on whatever address the interface
    /// acquires. On the zebra-rs plane the designation
    /// is the area's per-interface entry, as the local
    /// interfaces' announcements render.
    fn render_interface_ospf(
        &mut self,
        dev_id: &str,
        host_name: &str,
        addr_cidr: Option<&str>,
        ospf: IfaceOspf,
    ) {
        if ospf.auth_key_present {
            self.notes.push(format!(
                "add-interface {dev_id}: OSPF authentication key designated; no authentication rendering exists yet, so the adjacency will not authenticate"
            ));
        }
        if !ospf.unrendered_keys.is_empty() {
            self.notes.push(format!(
                "add-interface {dev_id}: ospf keys {} have no rendering; skipped",
                ospf.unrendered_keys.join(", ")
            ));
        }
        if self.plane == ControlPlane::ZebraRs {
            if ospf.priority.is_some()
                || ospf.hello_interval.is_some()
                || ospf.dead_interval.is_some()
            {
                self.notes.push(format!(
                    "add-interface {dev_id}: OSPF priority/hello/dead timers have no confirmed zebra-rs leaf; skipped"
                ));
            }
            self.zebra_ospf_add_iface(
                &ospf.area,
                ZebraOspfIface {
                    if_name: host_name.to_string(),
                    network_type: ospf.network_type,
                    cost: ospf.cost,
                },
            );
            return;
        }
        let mut lines = Vec::new();
        match addr_cidr {
            Some(addr) => self
                .frr_ospf
                .push(format!(" network {addr} area {}", ospf.area)),
            None => lines.push(format!(" ip ospf area {}", ospf.area)),
        }
        if let Some(cost) = ospf.cost {
            lines.push(format!(" ip ospf cost {cost}"));
        }
        if let Some(priority) = ospf.priority {
            lines.push(format!(" ip ospf priority {priority}"));
        }
        if let Some(network) = &ospf.network_type {
            lines.push(format!(" ip ospf network {network}"));
        }
        if let Some(hello) = ospf.hello_interval {
            lines.push(format!(" ip ospf hello-interval {hello}"));
        }
        if let Some(dead) = ospf.dead_interval {
            lines.push(format!(" ip ospf dead-interval {dead}"));
        }
        if !lines.is_empty() {
            match self
                .frr_interfaces
                .iter_mut()
                .find(|(name, _)| name == host_name)
            {
                Some((_, existing)) => existing.extend(lines),
                None => self.frr_interfaces.push((host_name.to_string(), lines)),
            }
        }
    }

    /// Parses and renders an `add-interface` request's
    /// OSPF designation, when it carries one (G1).
    fn note_interface_ospf(
        &mut self,
        params: &Value,
        dev_id: &str,
        host_name: &str,
        addr_cidr: Option<&str>,
    ) -> Result<(), EdgeError> {
        let (ospf, disabled_note) = interface_ospf(params, dev_id)?;
        if let Some(note) = disabled_note {
            self.notes.push(note);
        }
        if let Some(ospf) = ospf {
            self.render_interface_ospf(dev_id, host_name, addr_cidr, ospf);
        }
        Ok(())
    }

    fn add_ospf_interface(&mut self, params: &Value) -> Result<(), EdgeError> {
        if self.plane == ControlPlane::ZebraRs {
            return self.add_ospf_interface_zebra(params);
        }
        let dev_id = str_field(params, "dev_id")?;
        let host_name = self.host_name_for(dev_id)?;
        let context = format!("add-ospf-interface {dev_id}");
        let mut lines = Vec::new();
        match params.get("area") {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) if text.is_empty() => {}
            Some(value) => lines.push(format!(" ip ospf area {}", area_value(value, &context)?)),
        }
        if let Some(cost) = u64_field(params, "cost", &context)? {
            lines.push(format!(" ip ospf cost {cost}"));
        }
        if let Some(priority) = u64_field(params, "priority", &context)? {
            lines.push(format!(" ip ospf priority {priority}"));
        }
        if let Some(network) = params.get("networkType").and_then(Value::as_str) {
            if !network.is_empty() {
                lines.push(format!(" ip ospf network {}", kebab_network_type(network)));
            }
        }
        if lines.is_empty() {
            return Err(EdgeError::Invalid(format!(
                "add-ospf-interface for {dev_id} carries no OSPF settings"
            )));
        }
        match self
            .frr_interfaces
            .iter_mut()
            .find(|(name, _)| *name == host_name)
        {
            Some((_, existing)) => existing.extend(lines),
            None => self.frr_interfaces.push((host_name, lines)),
        }
        Ok(())
    }

    /// Records a zebra-rs OSPF redistribution source,
    /// deduplicated, in first-seen order.
    fn zebra_redistribute_ospf(&mut self, proto: &str) {
        if !self.zebra_ospf_redistribute.iter().any(|p| p == proto) {
            self.zebra_ospf_redistribute.push(proto.to_string());
        }
    }

    /// Adds one zebra-rs OSPF area interface entry, grouping
    /// by area in first-seen order.
    fn zebra_ospf_add_iface(&mut self, area: &str, entry: ZebraOspfIface) {
        match self.zebra_ospf_areas.iter_mut().find(|(id, _)| id == area) {
            Some((_, ifaces)) => ifaces.push(entry),
            None => self.zebra_ospf_areas.push((area.to_string(), vec![entry])),
        }
    }

    /// The zebra-rs form of `add-route` / `remove-route`.
    /// zebra-rs configuration is declarative — a set describes
    /// the whole desired state — so a removal is expressed by
    /// the route's absence, and an interface-only route (whose
    /// nexthop zebra-rs cannot key) is noted, not rendered.
    fn add_route_zebra(&mut self, params: &Value, remove: bool) -> Result<(), EdgeError> {
        let addr = str_field(params, "addr")?;
        if remove {
            self.notes.push(format!(
                "remove-route {addr}: zebra-rs config is declarative; the route is omitted"
            ));
            return Ok(());
        }
        let via = params.get("via").and_then(Value::as_str).unwrap_or("");
        let mut host = None;
        let mut tunnel_ref = None;
        if let Some(dev_id) = params
            .get("dev_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            (host, tunnel_ref) = self.route_binding(dev_id)?;
        }
        if via.is_empty() && host.is_none() && tunnel_ref.is_none() {
            return Err(EdgeError::Invalid(format!(
                "add-route {addr} has neither a gateway nor an interface"
            )));
        }
        if via.is_empty() && crate::defaultroute::default_family(addr).is_none() {
            self.notes.push(format!(
                "add-route {addr}: interface-only static routes have no zebra-rs YAML form yet; skipped"
            ));
            self.note_route_monitor(params, addr, remove);
            return Ok(());
        }
        if params
            .get("redistributeViaOSPF")
            .and_then(bool_value)
            .unwrap_or(false)
        {
            self.zebra_redistribute_ospf("static");
        }
        let (monitored, monitor_id) = monitor_attachment(params);
        self.zebra_static.push(StaticRoute {
            prefix: addr.to_string(),
            via: via.to_string(),
            host,
            tunnel_ref,
            remove: false,
            metric: route_metric(params, addr)?,
            dev_id: params
                .get("dev_id")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            monitor_id,
            monitored,
        });
        self.note_route_monitor(params, addr, remove);
        Ok(())
    }

    fn add_route(&mut self, params: &Value, remove: bool) -> Result<(), EdgeError> {
        if self.plane == ControlPlane::ZebraRs {
            return self.add_route_zebra(params, remove);
        }
        let addr = str_field(params, "addr")?;
        let via = params.get("via").and_then(Value::as_str).unwrap_or("");
        let mut host = None;
        let mut tunnel_ref = None;
        if let Some(dev_id) = params.get("dev_id").and_then(Value::as_str) {
            if !dev_id.is_empty() {
                (host, tunnel_ref) = self.route_binding(dev_id)?;
            }
        }
        if via.is_empty() && host.is_none() && tunnel_ref.is_none() {
            return Err(EdgeError::Invalid(format!(
                "add-route {addr} has neither a gateway nor an interface"
            )));
        }
        if !remove
            && params
                .get("redistributeViaOSPF")
                .and_then(bool_value)
                .unwrap_or(false)
        {
            self.redistribute_static = true;
        }
        let (monitored, monitor_id) = monitor_attachment(params);
        self.frr_routes.push(StaticRoute {
            prefix: addr.to_string(),
            via: via.to_string(),
            host,
            tunnel_ref,
            remove,
            metric: route_metric(params, addr)?,
            dev_id: params
                .get("dev_id")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            monitor_id,
            monitored,
        });
        self.note_route_monitor(params, addr, remove);
        Ok(())
    }

    /// Creates one loopback interface in the plan and returns
    /// its name. `host` is the linux-cp host name when the
    /// loopback is exposed to Linux (the routing loopback);
    /// the internal transport loopback passes `None`.
    fn add_loopback(&mut self, addr: &str, mac: &str, mtu: u64, host: Option<&str>) -> String {
        let idx = self.loop_seq;
        self.loop_seq += 1;
        let name = format!("loop{idx}");
        self.vpp_cli
            .push(format!("create loopback interface instance {idx}"));
        self.vpp_cli
            .push(format!("set interface ip address {name} {addr}"));
        self.vpp_cli
            .push(format!("set interface mac address {name} {mac}"));
        self.vpp_cli
            .push(format!("set interface mtu packet {mtu} {name}"));
        self.vpp_cli
            .push(format!("set interface l2 learn {name} disable"));
        self.vpp_cli.push(format!("set interface state {name} up"));
        if let Some(host) = host {
            self.vpp_cli
                .push(format!("lcp create {name} host-if {host}"));
        }
        name
    }

    /// Emits the VXLAN tunnel for one flexiWAN tunnel and
    /// returns its interface name plus the delete
    /// identity (src, dst, src_port) a same-set removal
    /// repeats in the `create .. del` form (patch 118;
    /// see `Tunnel::vxlan_delete`). The VNI is the tunnel
    /// number, as on the original edge. The port options
    /// are `src_port` / `dst_port` with underscores in
    /// the pinned VPP syntax (`create vxlan tunnel ?`);
    /// the hyphenated forms parse-error (F20).
    fn add_vxlan(
        &mut self,
        params: &Value,
        tunnel_id: u64,
    ) -> Result<(String, VxlanDelete, u64), EdgeError> {
        let src = str_field(params, "src")?;
        let dst = str_field(params, "dst")?;
        let idx = self.vxlan_seq;
        self.vxlan_seq += 1;
        let name = format!("vxlan_tunnel{idx}");
        let src_port = port_field(params, "srcPort");
        let mut cmd = format!("create vxlan tunnel src {src} dst {dst}");
        if let Some(port) = src_port {
            cmd.push_str(&format!(" src_port {port}"));
        }
        // The destination port falls back to the
        // org-wide VXLAN port from add-vxlan-config when
        // the tunnel request does not carry one (and that
        // request preceded the tunnel in the set).
        let dst_port = port_field(params, "dstPort").or(self.vxlan_port);
        if let Some(port) = dst_port {
            cmd.push_str(&format!(" dst_port {port}"));
        }
        cmd.push_str(&format!(" vni {tunnel_id}"));
        self.vpp_cli.push(cmd);
        self.vpp_cli.push(format!("set interface state {name} up"));
        // The effective local port inbound tunnel
        // traffic arrives on: the rendered dst_port, or
        // VPP's default 4789 when none was rendered.
        Ok((
            name,
            (src.to_string(), dst.to_string(), src_port),
            dst_port.unwrap_or(4789),
        ))
    }

    /// `add-local-interface` (AG-05): the `configure router
    /// interfaces create` branch, as a request. The original
    /// creates a VPPSB tap in the running VPP on the spot
    /// (`fwutils.create_tun_tap_in_vpp`); here the request
    /// renders the upstream equivalent through the normal
    /// plan: a tapv2 device with the store-allocated id
    /// (`create tap id <tap_id>` — the id makes the resulting
    /// name, `tap<tap_id>`, deterministic, so a delete can
    /// name it exactly), or a kernel tun/tap device on the
    /// kernel-family data planes. The interface is
    /// registered in the table like a backend one, so
    /// same-set verbs can reference it.
    ///
    /// Deliberate differences from the original, all noted
    /// in the plan: the fork's tun flavour and its
    /// `no-vppsb` form have no upstream equivalent (a tapv2
    /// device is always a tap with a host side), and the
    /// create-time feature attach is imperative there —
    /// here features are declarative, so policies in the
    /// set naming this dev_id resolve against it and there
    /// is no attach step of its own.
    fn add_local_interface(&mut self, params: &Value) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let host_if_name = str_field(params, "host_if_name")?;
        if host_if_name.chars().count() > 15 {
            return Err(EdgeError::Invalid(format!(
                "add-local-interface {dev_id}: host_if_name {host_if_name} is longer than 15 characters"
            )));
        }
        let addr_raw = str_field(params, "addr")?;
        let addr = (addr_raw != "NONE").then_some(addr_raw);
        let tap_id = params.get("tap_id").and_then(u64_value).ok_or_else(|| {
            EdgeError::Invalid(format!("add-local-interface {dev_id} without a tap_id"))
        })?;
        let tap_flavour = params.get("tap").and_then(bool_value).unwrap_or(false);
        let iface_type = params
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("lan")
            .to_ascii_uppercase();
        // F47 same-class audit: a local tap renders an
        // MTU only when the request carries one — the
        // application taps (remotevpn, monitorntop) carry
        // none and keep the tapv2 default, while an
        // explicit MTU now reaches both sides (the real
        // target sets and reads back the host side).
        let explicit_mtu = match params.get("mtu") {
            None | Some(Value::Null) => None,
            Some(_) => Some(interface_mtu(
                params,
                &format!("add-local-interface {dev_id}"),
            )?),
        };
        let mtu = explicit_mtu.unwrap_or(1500);
        let (host_name, resolved_name) = if self.dataplane.uses_vpp() {
            let name = format!("tap{tap_id}");
            self.vpp_cli.push(format!(
                "create tap id {tap_id} host-if-name {host_if_name}"
            ));
            if let Some(addr) = addr {
                self.vpp_cli
                    .push(format!("set interface ip address {name} {addr}"));
            }
            if let Some(mtu) = explicit_mtu {
                self.vpp_cli
                    .push(format!("set interface mtu packet {mtu} {name}"));
            }
            self.vpp_cli.push(format!("set interface state {name} up"));
            if !tap_flavour {
                self.notes.push(format!(
                    "add-local-interface {dev_id}: rendered as a tapv2 tap — upstream VPP has no tun device type (the fork's VPPSB provided it)"
                ));
            }
            (host_if_name.to_string(), name)
        } else {
            let mode = if tap_flavour { "tap" } else { "tun" };
            self.local_creates
                .push(format!("ip tuntap add name {host_if_name} mode {mode}"));
            (host_if_name.to_string(), host_if_name.to_string())
        };
        if params.get("no_vppsb").and_then(bool_value).unwrap_or(false) {
            self.notes.push(format!(
                "add-local-interface {dev_id}: no_vppsb has no upstream equivalent — a tapv2 device always has a host side (the fork's VPPSB tap was its own device type)"
            ));
        }
        if params.get("features").and_then(bool_value).unwrap_or(true) {
            self.notes.push(format!(
                "add-local-interface {dev_id}: feature attachment is declarative in this agent — firewall, NAT and QoS policies naming this dev_id attach through their own requests; there is no imperative attach step"
            ));
        }
        self.ifaces.push(Iface {
            dev_id: dev_id.to_string(),
            host_name,
            iface_type,
            addr: addr.map(|a| strip_prefix(a).to_string()),
            addr_cidr: addr.map(str::to_string),
            addr6_cidr: None,
            addr_programmed: addr.is_some(),
            addr6_programmed: false,
            resolved_name,
            ml_labels: Vec::new(),
            ml_link_v4: false,
            gateway6: None,
            gateway: None,
            metric: None,
            dhcp: false,
            switch_member: false,
            kernel_owned: false,
            nm_managed: false,
            edge_loopback: false,
            wan_nat_enabled: false,
            wan_nat_addresses: Vec::new(),
            mtu,
        });
        let local = LocalIface {
            tap_id,
            host_if_name: host_if_name.to_string(),
            tap: tap_flavour,
            addr: addr.map(str::to_string),
        };
        match self.local_ifaces.iter_mut().find(|(id, _)| id == dev_id) {
            Some(slot) => slot.1 = local,
            None => self.local_ifaces.push((dev_id.to_string(), local)),
        }
        let ospf = params.get("ospf").and_then(bool_value).unwrap_or(true);
        let bgp = params.get("bgp").and_then(bool_value).unwrap_or(true);
        match addr {
            Some(addr) if ospf || bgp => self.local_announce.push(LocalAnnounce {
                addr_cidr: addr.to_string(),
                host_name: host_if_name.to_string(),
                ospf,
                bgp,
            }),
            None if ospf => self.notes.push(format!(
                "add-local-interface {dev_id}: no address to announce to OSPF (addr is NONE)"
            )),
            _ => {}
        }
        Ok(())
    }

    /// `remove-local-interface` (AG-05): the delete branch.
    /// Unlike `remove-interface`, whose teardown needs the
    /// interface record a same-set add built, the local
    /// request is self-describing (the store put the tap id
    /// and the address in it), so the teardown also renders
    /// standalone — that is what lets a `configure … delete`
    /// converge carry the `delete tap` line in its resulting
    /// plan, which is how the real target removes the
    /// device. OSPF/BGP announcements need no lines here:
    /// they are rendered from the add's presence, so their
    /// absence retracts them (FRR negation / zebra document
    /// replacement), as with the backend verbs.
    fn remove_local_interface(&mut self, params: &Value) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        self.ifaces.retain(|iface| iface.dev_id != dev_id);
        let recorded = self
            .local_ifaces
            .iter()
            .position(|(id, _)| id == dev_id)
            .map(|pos| self.local_ifaces.remove(pos).1);
        let local = match recorded {
            Some(local) => Some(local),
            None => params.get("tap_id").and_then(u64_value).map(|tap_id| {
                let addr = params.get("addr").and_then(Value::as_str);
                LocalIface {
                    tap_id,
                    host_if_name: params
                        .get("host_if_name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    tap: params.get("tap").and_then(bool_value).unwrap_or(false),
                    addr: addr.filter(|addr| *addr != "NONE").map(str::to_string),
                }
            }),
        };
        let Some(local) = local else {
            self.notes.push(format!(
                "remove-local-interface {dev_id}: interface not built in this set and the request carries no tap_id; teardown is derived from the previous plan by the applier"
            ));
            return Ok(());
        };
        // A same-set create is retracted with its delete:
        // the kernel creation line and the announcement.
        let create_line = format!(
            "ip tuntap add name {} mode {}",
            local.host_if_name,
            if local.tap { "tap" } else { "tun" }
        );
        self.local_creates.retain(|line| line != &create_line);
        self.local_announce
            .retain(|item| item.host_name != local.host_if_name);
        if self.dataplane.uses_vpp() {
            let name = format!("tap{}", local.tap_id);
            if let Some(addr) = &local.addr {
                self.vpp_cli
                    .push(format!("set interface ip address del {name} {addr}"));
            }
            self.vpp_cli
                .push(format!("set interface state {name} down"));
            self.vpp_cli.push(format!("delete tap {name}"));
        }
        Ok(())
    }

    /// `add-local-span` / `remove-local-span` (AG-05): the
    /// `configure router span` branches. SPAN is a VPP
    /// feature; on the kernel-family data planes the verb
    /// is noted, not generated (the original has no kernel
    /// form either — its span is a VPP CLI line). The source
    /// name resolves: a local interface's own name first
    /// (the translator created that device and knows its
    /// name exactly — the target's name map only has a
    /// placeholder for it), then the plan's name map (the
    /// target-resolved names of backend interfaces), then
    /// this set's interface table.
    fn local_span(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
        remove: bool,
    ) -> Result<(), EdgeError> {
        let src_dev_id = str_field(params, "src_dev_id")?;
        let verb = if remove {
            "remove-local-span"
        } else {
            "add-local-span"
        };
        if !self.dataplane.uses_vpp() {
            self.notes.push(format!(
                "{verb} {src_dev_id}: SPAN mirroring is a VPP feature; not generated on the {} data plane",
                self.dataplane.as_str()
            ));
            return Ok(());
        }
        let local_name = self
            .local_ifaces
            .iter()
            .find(|(id, _)| id == src_dev_id)
            .map(|(_, local)| format!("tap{}", local.tap_id));
        let src = match local_name {
            Some(name) => name,
            None => match names.get(src_dev_id) {
                Some(name) => name.clone(),
                None => match self.ifaces.iter().find(|iface| iface.dev_id == src_dev_id) {
                    Some(iface) => iface.resolved_name.clone(),
                    None => {
                        return Err(EdgeError::Invalid(format!(
                            "{verb}: no VPP interface name resolved for dev_id {src_dev_id}"
                        )))
                    }
                },
            },
        };
        if remove {
            self.vpp_cli
                .push(format!("set interface span {src} disable"));
        } else {
            let dest = str_field(params, "dest_vpp_if_name")?;
            self.vpp_cli
                .push(format!("set interface span {src} destination {dest}"));
        }
        Ok(())
    }

    fn add_tunnel(&mut self, params: &Value) -> Result<(), EdgeError> {
        let tunnel_id = params
            .get("tunnel-id")
            .and_then(u64_value)
            .ok_or_else(|| EdgeError::Invalid("add-tunnel without a tunnel-id".into()))?;
        if self.tunnels.iter().any(|tunnel| tunnel.id == tunnel_id) {
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: tunnel already built in this set; rebuilt"
            ));
        }
        let mode = params
            .get("encryption-mode")
            .and_then(Value::as_str)
            .unwrap_or("none");
        // Peer tunnels carry the loopback settings under
        // `peer` instead of `loopback-iface`; the dataplane
        // construction is the same.
        let lb = params
            .get("loopback-iface")
            .or_else(|| params.get("peer"))
            .filter(|value| value.is_object())
            .ok_or_else(|| {
                EdgeError::Invalid(format!("add-tunnel {tunnel_id} without loopback settings"))
            })?;
        let addr = str_field(lb, "addr")?;
        let routing = lb.get("routing").and_then(Value::as_str).unwrap_or("ospf");
        let bgp_remote_asn = if routing == "bgp" {
            lb.get("bgp-remote-asn").and_then(u64_value)
        } else {
            None
        };
        let mac = params
            .get("loopback-iface")
            .and_then(|value| value.get("mac"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mtu = lb.get("mtu").and_then(u64_value).unwrap_or(1500);
        if !self.dataplane.uses_vpp() {
            return self.add_tunnel_kernel(
                params,
                tunnel_id,
                mode,
                lb,
                addr,
                routing,
                bgp_remote_asn,
                mtu,
            );
        }
        let ml_labels = ml_labels_of(lb);
        let host = self.alloc_host();
        // Peer tunnels have no assigned MAC in the request;
        // VPP assigns one when the loopback is created.
        let loop0 = if mac.is_empty() {
            let idx = self.loop_seq;
            self.loop_seq += 1;
            let name = format!("loop{idx}");
            self.vpp_cli
                .push(format!("create loopback interface instance {idx}"));
            self.vpp_cli
                .push(format!("set interface ip address {name} {addr}"));
            self.vpp_cli
                .push(format!("set interface mtu packet {mtu} {name}"));
            self.vpp_cli
                .push(format!("set interface l2 learn {name} disable"));
            self.vpp_cli.push(format!("set interface state {name} up"));
            self.vpp_cli
                .push(format!("lcp create {name} host-if {host}"));
            name
        } else {
            self.add_loopback(addr, mac, mtu, Some(&host))
        };

        if !ml_labels.is_empty() {
            // The routing loopback carries path labels:
            // program the multilink link. The next hop is
            // the tunnel peer, computed as the loopback
            // address XOR 0.0.0.1, as in the original.
            let via = tunnel_peer(addr).unwrap_or_else(|| "?".to_string());
            self.vpp_api.push(format!(
                "multilink link add tunnel-{tunnel_id} labels {} via {via} if {loop0}",
                ml_labels.join(",")
            ));
        }

        match mode {
            "none" => {
                let bridge = self.alloc_bridge();
                let (vxlan, vxlan_delete, vxlan_dst_port) = self.add_vxlan(params, tunnel_id)?;
                self.vpp_cli
                    .push(format!("set interface l2 bridge {loop0} {bridge} bvi"));
                self.vpp_cli
                    .push(format!("set interface l2 bridge {vxlan} {bridge}"));
                self.tunnels.push(Tunnel {
                    id: tunnel_id,
                    ml_labels: ml_labels.clone(),
                    loop0,
                    loop1: None,
                    gre: None,
                    vxlan,
                    sa_ids: None,
                    loop0_addr: addr.to_string(),
                    routing_host: host.clone(),
                    bgp_remote_asn,
                    ikev2_profile: None,
                    kernel_sa: None,
                    vxlan_delete: Some(vxlan_delete),
                    gre_delete: None,
                    vxlan_dst_port: Some(vxlan_dst_port),
                });
            }
            "psk" => {
                let ipsec = params
                    .get("ipsec")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-tunnel {tunnel_id}: psk mode without ipsec parameters"
                        ))
                    })?;
                let (internal, internal_remote) = internal_loopback_addrs(addr)?;
                let internal_mac = internal_loopback_mac(addr)?;
                let transport_loop = self.add_loopback(&internal, &internal_mac, 9000, None);
                let local_id = self.sa_seq;
                let remote_id = self.sa_seq + 1;
                self.sa_seq += 2;
                for (sa, id) in [("local-sa", local_id), ("remote-sa", remote_id)] {
                    let sa_params =
                        ipsec
                            .get(sa)
                            .filter(|value| value.is_object())
                            .ok_or_else(|| {
                                EdgeError::Invalid(format!(
                                    "add-tunnel {tunnel_id}: ipsec without {sa}"
                                ))
                            })?;
                    self.vpp_cli.push(ipsec_sa_command(sa_params, id)?);
                }
                let gre_idx = self.gre_seq;
                self.gre_seq += 1;
                let gre_name = format!("gre{gre_idx}");
                let gre_delete = (
                    strip_prefix(&internal).to_string(),
                    strip_prefix(&internal_remote).to_string(),
                );
                self.vpp_cli.push(format!(
                    "create gre tunnel src {} dst {} teb",
                    gre_delete.0, gre_delete.1
                ));
                // F45: a tunnel-mode peer (strongSwan, the
                // kernel plane's xfrm) sends ESP whose inner
                // packet is the GRE packet itself; VPP
                // decrypt delivers it as received on the
                // protected interface, and with IP4 disabled
                // on the bridge-member GRE it drops at
                // ip4-not-enabled (counted as ip4-local
                // unknown protocol). Borrowing the transport
                // loopback's address (unnumbered) enables
                // IP4 on the GRE so the inner packet reaches
                // the GRE handler; probed on both VPP pins,
                // idempotent on re-apply, and the GRE delete
                // subsumes it on retract. A VPP peer's
                // transport-mode delivery is unaffected.
                self.vpp_cli.push(format!(
                    "set interface unnumbered {gre_name} use {transport_loop}"
                ));
                // The verb precedes the interface in the
                // pinned syntax (`ipsec tunnel protect add
                // <if> sa-in .. sa-out ..`); the verb-less
                // form is unknown input (patch 118 probe).
                self.vpp_cli.push(format!(
                    "ipsec tunnel protect add {gre_name} sa-in {local_id} sa-out {remote_id}"
                ));
                self.vpp_cli
                    .push(format!("set interface state {gre_name} up"));
                let routing_bridge = self.alloc_bridge();
                let transport_bridge = self.alloc_bridge();
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {loop0} {routing_bridge} bvi"
                ));
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {gre_name} {routing_bridge}"
                ));
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {transport_loop} {transport_bridge} bvi"
                ));
                let (vxlan, vxlan_delete, vxlan_dst_port) = self.add_vxlan(params, tunnel_id)?;
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {vxlan} {transport_bridge}"
                ));
                self.tunnels.push(Tunnel {
                    id: tunnel_id,
                    ml_labels: ml_labels.clone(),
                    loop0,
                    loop1: Some(transport_loop),
                    gre: Some(gre_name),
                    vxlan,
                    sa_ids: Some((local_id, remote_id)),
                    loop0_addr: addr.to_string(),
                    routing_host: host.clone(),
                    bgp_remote_asn,
                    ikev2_profile: None,
                    kernel_sa: None,
                    vxlan_delete: Some(vxlan_delete),
                    gre_delete: Some(gre_delete),
                    vxlan_dst_port: Some(vxlan_dst_port),
                });
            }
            "ikev2" => {
                let ikev2 = params
                    .get("ikev2")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-tunnel {tunnel_id}: ikev2 mode without ikev2 parameters"
                        ))
                    })?;
                // The dataplane mirrors PSK mode — internal
                // transport loopback, GRE, two bridges,
                // VXLAN — except the GRE is protected by an
                // IKEv2 profile bound to it instead of
                // static SAs. The profile is API-level and
                // lands in the plan's API section.
                let (internal, internal_remote) = internal_loopback_addrs(addr)?;
                let internal_mac = internal_loopback_mac(addr)?;
                let transport_loop = self.add_loopback(&internal, &internal_mac, 9000, None);
                let gre_idx = self.gre_seq;
                self.gre_seq += 1;
                let gre_name = format!("gre{gre_idx}");
                let gre_delete = (
                    strip_prefix(&internal).to_string(),
                    strip_prefix(&internal_remote).to_string(),
                );
                self.vpp_cli.push(format!(
                    "create gre tunnel src {} dst {} teb",
                    gre_delete.0, gre_delete.1
                ));
                // F45: same unnumbered IP4 enable as PSK
                // mode above — a tunnel-mode peer's inner
                // GRE packet is delivered on the protected
                // GRE after ESP decrypt and drops at
                // ip4-not-enabled without it.
                self.vpp_cli.push(format!(
                    "set interface unnumbered {gre_name} use {transport_loop}"
                ));
                self.vpp_cli
                    .push(format!("set interface state {gre_name} up"));
                let routing_bridge = self.alloc_bridge();
                let transport_bridge = self.alloc_bridge();
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {loop0} {routing_bridge} bvi"
                ));
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {gre_name} {routing_bridge}"
                ));
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {transport_loop} {transport_bridge} bvi"
                ));
                let (vxlan, vxlan_delete, vxlan_dst_port) = self.add_vxlan(params, tunnel_id)?;
                self.vpp_cli.push(format!(
                    "set interface l2 bridge {vxlan} {transport_bridge}"
                ));

                // The profile name uses an underscore: the
                // pinned VPP CLI accepts only letters,
                // digits and `_` in profile names, so a
                // hyphenated `tunnel-<id>` profile (which
                // the binary API happily creates) can
                // never be named by the CLI anti-replay
                // line below (patch 118 probe). The name
                // is renamed across the API add/set/del
                // lines and the CLI line together; a
                // displaced old plan's `tunnel-<id>`
                // profile is deleted by the API
                // retraction of its add line.
                let profile = format!("tunnel_{tunnel_id}");
                self.vpp_api.push(format!("ikev2 profile add {profile}"));
                self.vpp_api.push(format!(
                    "ikev2 profile set {profile} tunnel-interface {gre_name}"
                ));
                self.vpp_api.push(format!(
                    "ikev2 profile set {profile} gateway interface {transport_loop} address {}",
                    strip_prefix(&internal_remote)
                ));
                let certificate_mode = ikev2.get("certificate").is_some();
                if let Some(psk) = ikev2
                    .get("psk")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    self.vpp_api
                        .push(format!("ikev2 profile set {profile} auth shared-key {psk}"));
                } else if certificate_mode {
                    let remote_id = ikev2
                        .get("remote-device-id")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| {
                            EdgeError::Invalid(format!(
                                "add-tunnel {tunnel_id}: ikev2 certificate without a remote-device-id"
                            ))
                        })?;
                    // The device's own pair (ED-02a.1,
                    // P6-13b): the local key the
                    // get-device-certificate job generated
                    // on this device is loaded into VPP
                    // (ikev2_set_local_key names the key
                    // file; the key itself never rides
                    // the plan). Without a local device
                    // id the file cannot be named, so
                    // the translation fails by name
                    // instead of rendering a profile
                    // that can never authenticate.
                    let local_id = ikev2
                        .get("local-device-id")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| {
                            EdgeError::Invalid(format!(
                                "add-tunnel {tunnel_id}: ikev2 certificate without a local-device-id"
                            ))
                        })?;
                    self.vpp_api.push(format!("ikev2 set local-key {local_id}"));
                    self.notes.push(format!(
                        "add-tunnel {tunnel_id}: the ikev2 local key for {local_id} is loaded from {IKEV2_CERT_DIR}/local_key_{local_id}.pem (generated on-device by get-device-certificate; the key never rides the plan)"
                    ));
                    self.vpp_api.push(format!(
                        "ikev2 profile set {profile} auth certificate {remote_id}"
                    ));
                    // The certificate itself rides the
                    // plan as a host file (ED-10): the
                    // applier writes it under the
                    // original's file-name rule before
                    // the profile above is applied (the
                    // auth call names this very path),
                    // and removes it when the tunnel
                    // leaves the plan.
                    let pem = ikev2_certificate_pem(ikev2, tunnel_id)?;
                    let path = format!("{IKEV2_CERT_DIR}/remote_certificate_{remote_id}.pem");
                    self.notes.push(format!(
                        "add-tunnel {tunnel_id}: the ikev2 remote certificate for {remote_id} is carried in the plan and provisioned by the applier at {path}"
                    ));
                    self.host_files.push(HostFile {
                        path,
                        mode: 0o644,
                        content: pem,
                    });
                } else {
                    return Err(EdgeError::Invalid(format!(
                        "add-tunnel {tunnel_id}: ikev2 without a psk or a certificate"
                    )));
                }
                self.vpp_api
                    .push(format!("ikev2 profile set {profile} replay-check on"));
                // The anti-replay window has no binary-API
                // setter upstream (CLI only), so it rides
                // as a vpp_cli line; the applier defers this
                // line until after the profile's binary-API
                // creation (see realtarget). 512 is the
                // power of two nearest the original's 448 —
                // upstream windows must be powers of two
                // (ED-03 finding, design 11.8).
                self.vpp_cli.push(format!(
                    "ikev2 profile set {profile} anti-replay-window 512"
                ));
                self.notes.push(format!(
                    "add-tunnel {tunnel_id}: ikev2 anti-replay window set to 512 via the VPP CLI after the profile is created (the original's 448 is not a power of two; upstream windows must be)"
                ));
                // The modelled identification types
                // (`local/remote-device-id-type`, the
                // peer model's idType/remoteIdType) ride
                // the line in the pinned CLI's position;
                // the pre-F39 rendering dropped them and
                // the executor inferred the type from the
                // value. Certificate mode is the
                // original's form (F50): BOTH ids are
                // tunnel-qualified (`<machineId>-<tunnel>`,
                // fwtranslate_add_tunnel.py) so the two
                // ends mirror each other exactly -- the
                // pre-F50 rendering qualified only the
                // remote id, so a VPP peer presenting its
                // bare local id could never match this
                // profile's qualified remote expectation.
                // The type defaults to fqdn, the
                // original's default when syncgen's
                // certificate shape carries no type keys;
                // VPP matches ids exactly and verifies
                // the signature against the pinned
                // certificate file, never against the
                // certificate subject, so the CN-only
                // certificate needs no SAN here.
                for (side, id_key, type_key) in [
                    ("local", "local-device-id", "local-device-id-type"),
                    ("remote", "remote-device-id", "remote-device-id-type"),
                ] {
                    if let Some(id) = ikev2
                        .get(id_key)
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                    {
                        let id = if certificate_mode {
                            format!("{id}-{tunnel_id}")
                        } else {
                            id.to_string()
                        };
                        let id_type = ikev2
                            .get(type_key)
                            .and_then(Value::as_str)
                            .filter(|value| !value.is_empty())
                            .or(if certificate_mode { Some("fqdn") } else { None });
                        if let Some(id_type) = id_type {
                            // Validate now, by name, rather
                            // than after the profile exists.
                            crate::vppgen::ikev2_id_data_typed(Some(id_type), &id).map_err(
                                |err| EdgeError::Invalid(format!("add-tunnel {tunnel_id}: {err}")),
                            )?;
                            self.vpp_api.push(format!(
                                "ikev2 profile set {profile} id {side} {id_type} {id}"
                            ));
                        } else {
                            self.vpp_api
                                .push(format!("ikev2 profile set {profile} id {side} {id}"));
                        }
                    }
                }
                for (side, key) in [("local", "local-ts"), ("remote", "remote-ts")] {
                    if let Some(ts) = ikev2.get(key).filter(|value| value.is_object()) {
                        let mut line =
                            format!("ikev2 profile set {profile} traffic-selector {side}");
                        if let Some(number) = ts
                            .get("protocol")
                            .and_then(Value::as_str)
                            .and_then(proto_number)
                        {
                            line.push_str(&format!(" proto {number}"));
                        }
                        match (
                            ts.get("start-addr").and_then(Value::as_str),
                            ts.get("end-addr").and_then(Value::as_str),
                        ) {
                            (Some(start), Some(end)) => {
                                line.push_str(&format!(" addr {start}-{end}"))
                            }
                            (Some(start), None) => line.push_str(&format!(" addr {start}-{start}")),
                            _ => {}
                        }
                        match (port_field(ts, "start-port"), port_field(ts, "end-port")) {
                            (Some(first), Some(last)) => {
                                line.push_str(&format!(" port {first}-{last}"))
                            }
                            (Some(first), None) => line.push_str(&format!(" port {first}-{first}")),
                            _ => {}
                        }
                        self.vpp_api.push(line);
                    }
                }
                if ikev2.get("role").and_then(Value::as_str) == Some("initiator") {
                    for kind in ["ike", "esp"] {
                        if let Some(spec) = ikev2.get(kind).filter(|value| value.is_object()) {
                            let proposal = vpp_ikev2_proposal(spec, kind, tunnel_id)?;
                            self.vpp_api
                                .push(format!("ikev2 profile set {profile} {proposal}"));
                        }
                    }
                    let mut lifetime = format!("ikev2 profile set {profile} lifetime");
                    let mut has_lifetime = false;
                    if let Some(value) = ikev2.get("ike_lifetime").and_then(u64_value) {
                        lifetime.push_str(&format!(" ike {value}"));
                        has_lifetime = true;
                    }
                    if let Some(value) = ikev2.get("lifetime").and_then(u64_value) {
                        lifetime.push_str(&format!(" child {value}"));
                        has_lifetime = true;
                    }
                    if let Some(value) = ikev2.get("pfs").and_then(bool_value) {
                        lifetime.push_str(&format!(" pfs {value}"));
                        has_lifetime = true;
                    }
                    if has_lifetime {
                        self.vpp_api.push(lifetime);
                    }
                    self.vpp_api.push(format!("ikev2 initiate {profile}"));
                }
                self.tunnels.push(Tunnel {
                    id: tunnel_id,
                    ml_labels: ml_labels.clone(),
                    loop0,
                    loop1: Some(transport_loop),
                    gre: Some(gre_name),
                    vxlan,
                    sa_ids: None,
                    loop0_addr: addr.to_string(),
                    routing_host: host.clone(),
                    bgp_remote_asn,
                    ikev2_profile: Some(profile),
                    kernel_sa: None,
                    vxlan_delete: Some(vxlan_delete),
                    gre_delete: Some(gre_delete),
                    vxlan_dst_port: Some(vxlan_dst_port),
                });
            }
            other => {
                return Err(EdgeError::Invalid(format!(
                    "add-tunnel {tunnel_id}: unknown encryption-mode {other}"
                )));
            }
        }

        // Routing over the tunnel runs on the routing
        // loopback's Linux pair, as on the original edge.
        self.tunnel_routing_hook(tunnel_id, lb, addr, routing, &host)?;
        if let Some(mss) = lb.get("tcp-mss-clamp").and_then(u64_value) {
            // The original agent's form (fwtranslate_add_tunnel):
            // clamp on the routing loopback, both families, TX.
            // Without it a LAN host's default-MSS segments exceed
            // the tunnel MTU and blackhole at the WAN MTU with
            // no PTB (F25, tranche 6).
            let loop0 = self
                .tunnels
                .last()
                .map(|tunnel| tunnel.loop0.clone())
                .unwrap_or_default();
            self.vpp_cli.push(format!(
                "set interface tcp-mss-clamp {loop0} ip4 tx ip4-mss {mss} ip6 tx ip6-mss {mss}"
            ));
        }
        Ok(())
    }

    /// Routing over a tunnel runs on the tunnel's routing
    /// interface: the loopback's Linux pair on VPP data
    /// planes, the native device on kernel ones.
    fn tunnel_routing_hook(
        &mut self,
        tunnel_id: u64,
        lb: &Value,
        addr: &str,
        routing: &str,
        host: &str,
    ) -> Result<(), EdgeError> {
        match routing {
            "ospf" => {
                let context = format!("add-tunnel {tunnel_id}");
                let area = match lb.get("ospf-area") {
                    None | Some(Value::Null) => "0.0.0.0".to_string(),
                    Some(value) => area_value(value, &context)?,
                };
                let cost = u64_field(lb, "ospf-cost", &context)?;
                if self.plane == ControlPlane::ZebraRs {
                    self.zebra_ospf_add_iface(
                        &area,
                        ZebraOspfIface {
                            if_name: host.to_string(),
                            network_type: Some("point-to-point".to_string()),
                            cost,
                        },
                    );
                } else {
                    let mut lines = vec![" ip ospf network point-to-point".to_string()];
                    if let Some(cost) = cost {
                        lines.push(format!(" ip ospf cost {cost}"));
                    }
                    self.frr_interfaces.push((host.to_string(), lines));
                    self.frr_ospf.push(format!(" network {addr} area {area}"));
                }
            }
            "bgp" => {
                self.notes.push(format!(
                    "add-tunnel {tunnel_id}: the BGP neighbor for this tunnel is added by add-routing-bgp when it is part of the set"
                ));
            }
            other => {
                self.notes.push(format!(
                    "add-tunnel {tunnel_id}: routing mode {other} not handled; loopback left unrouted"
                ));
            }
        }
        Ok(())
    }

    /// `add-tunnel` on a kernel-family data plane: the
    /// stack collapses onto native devices — a VXLAN
    /// device carrying the routing address directly
    /// (unencrypted), or a GRE device protected by static
    /// xfrm SAs (PSK). The routing hookup is shared with
    /// the VPP path; only the underlay differs. IKEv2 is
    /// daemon-driven instead: the GRE device is plain
    /// and the IKE parameters render as strongSwan
    /// (swanctl) configuration in the plan's host files
    /// (ED-10, design 12.5).
    #[allow(clippy::too_many_arguments)]
    fn add_tunnel_kernel(
        &mut self,
        params: &Value,
        tunnel_id: u64,
        mode: &str,
        lb: &Value,
        addr: &str,
        routing: &str,
        bgp_remote_asn: Option<u64>,
        mtu: u64,
    ) -> Result<(), EdgeError> {
        let ml_labels = ml_labels_of(lb);
        if !ml_labels.is_empty() && !matches!(self.dataplane, DataPlane::Kernel | DataPlane::Cradle)
        {
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: multilink labels {} have no kernel data-plane equivalent; not generated",
                ml_labels.join(",")
            ));
        }
        let src = str_field(params, "src")?;
        let dst = str_field(params, "dst")?;
        match mode {
            "none" => {
                let port = port_field(params, "dstPort")
                    .or(self.vxlan_port)
                    .unwrap_or(4789);
                let dev = format!("fwvx{tunnel_id}");
                self.host_commands.push(format!(
                    "ip link add {dev} type vxlan id {tunnel_id} local {src} remote {dst} dstport {port}"
                ));
                self.host_commands
                    .push(format!("ip address add {addr} dev {dev}"));
                self.host_commands
                    .push(format!("ip link set dev {dev} mtu {mtu}"));
                self.host_commands.push(format!("ip link set dev {dev} up"));
                self.notes.push(format!(
                    "add-tunnel {tunnel_id}: kernel data plane: the routing address rides the VXLAN device directly (no loopback/GRE pair as in VPP)"
                ));
                if self.dataplane == DataPlane::Cradle {
                    self.notes.push(format!(
                        "add-tunnel {tunnel_id}: cradle data plane: the tunnel is carried by the kernel VXLAN device {dev}; cradle's eBPF pipeline does not forward it (the device is not an eBPF port) and cradle has no routed-tunnel form — measured fail-open in tranche 35 (F77: tunnel traffic egressed in plaintext, decapsulated inner ARP not delivered), so this form does not carry tunnel traffic on cradle (phase5-dataplane-comparison.md)"
                    ));
                }
                self.tunnels.push(Tunnel {
                    id: tunnel_id,
                    ml_labels: ml_labels.clone(),
                    loop0: dev.clone(),
                    loop1: None,
                    gre: None,
                    vxlan: dev.clone(),
                    sa_ids: None,
                    loop0_addr: addr.to_string(),
                    routing_host: dev.clone(),
                    bgp_remote_asn,
                    ikev2_profile: None,
                    kernel_sa: None,
                    vxlan_delete: None,
                    gre_delete: None,
                    vxlan_dst_port: None,
                });
                if matches!(self.dataplane, DataPlane::Kernel | DataPlane::Cradle)
                    && !ml_labels.is_empty()
                {
                    // The route-steering target's link
                    // record (ED-07/ED-08): the tunnel device is
                    // the steering nexthop, the peer the
                    // probe target — the same content the
                    // VPP form programs, in the same line.
                    let via = tunnel_peer(addr).unwrap_or_else(|| "?".to_string());
                    self.vpp_api.push(format!(
                        "multilink link add tunnel-{tunnel_id} labels {} via {via} if {dev}",
                        ml_labels.join(",")
                    ));
                }
                self.tunnel_routing_hook(tunnel_id, lb, addr, routing, &dev)?;
            }
            "psk" => {
                let ipsec = params
                    .get("ipsec")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-tunnel {tunnel_id}: psk mode without ipsec parameters"
                        ))
                    })?;
                let local_sa = ipsec
                    .get("local-sa")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-tunnel {tunnel_id}: ipsec without local-sa"
                        ))
                    })?;
                let remote_sa = ipsec
                    .get("remote-sa")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-tunnel {tunnel_id}: ipsec without remote-sa"
                        ))
                    })?;
                // The outbound state uses the remote SA, the
                // inbound state the local SA — the kernel
                // form of VPP's `ipsec tunnel protect
                // sa-in/sa-out`.
                self.host_commands
                    .push(xfrm_state_command(remote_sa, src, dst)?);
                self.host_commands
                    .push(xfrm_state_command(local_sa, dst, src)?);
                self.host_commands.push(format!(
                    "ip xfrm policy add src {src} dst {dst} proto gre dir out tmpl src {src} dst {dst} proto esp mode tunnel"
                ));
                self.host_commands.push(format!(
                    "ip xfrm policy add src {dst} dst {src} proto gre dir in tmpl src {dst} dst {src} proto esp mode tunnel"
                ));
                let dev = format!("fwg{tunnel_id}");
                self.host_commands.push(format!(
                    "ip tunnel add {dev} mode gre local {src} remote {dst} ttl 255"
                ));
                self.host_commands
                    .push(format!("ip address add {addr} dev {dev}"));
                self.host_commands
                    .push(format!("ip link set dev {dev} mtu {mtu}"));
                self.host_commands.push(format!("ip link set dev {dev} up"));
                let local_spi = local_sa.get("spi").and_then(u64_value).unwrap_or(0);
                let remote_spi = remote_sa.get("spi").and_then(u64_value).unwrap_or(0);
                self.notes.push(format!(
                    "add-tunnel {tunnel_id}: kernel data plane: GRE protected by static xfrm SAs; the VPP transport loopback/VXLAN segment collapses into the GRE link"
                ));
                if self.dataplane == DataPlane::Cradle {
                    self.notes.push(format!(
                        "add-tunnel {tunnel_id}: cradle data plane: ESP would be processed by the kernel xfrm stack — cradle has no ESP form (phase5-dataplane-comparison.md); the GRE device is kernel-carried, not eBPF-forwarded, and the tunnel form measured fail-open on cradle in tranche 35 (F77/F78 family: plaintext egress), so this form does not carry tunnel traffic on cradle"
                    ));
                }
                self.tunnels.push(Tunnel {
                    id: tunnel_id,
                    ml_labels: ml_labels.clone(),
                    loop0: dev.clone(),
                    loop1: None,
                    gre: Some(dev.clone()),
                    vxlan: dev.clone(),
                    sa_ids: None,
                    loop0_addr: addr.to_string(),
                    routing_host: dev.clone(),
                    bgp_remote_asn,
                    ikev2_profile: None,
                    kernel_sa: Some((src.to_string(), dst.to_string(), local_spi, remote_spi)),
                    vxlan_delete: None,
                    gre_delete: None,
                    vxlan_dst_port: None,
                });
                if matches!(self.dataplane, DataPlane::Kernel | DataPlane::Cradle)
                    && !ml_labels.is_empty()
                {
                    let via = tunnel_peer(addr).unwrap_or_else(|| "?".to_string());
                    self.vpp_api.push(format!(
                        "multilink link add tunnel-{tunnel_id} labels {} via {via} if {dev}",
                        ml_labels.join(",")
                    ));
                }
                self.tunnel_routing_hook(tunnel_id, lb, addr, routing, &dev)?;
            }
            "ikev2" => {
                // The GRE device is the psk form's, minus
                // the static xfrm states/policies: the
                // daemon (strongSwan's charon, driven by
                // the swanctl configuration rendered by
                // `add_swanctl_tunnel`) negotiates the SAs
                // and installs its own xfrm state for the
                // GRE traffic between the endpoints.
                let dev = format!("fwg{tunnel_id}");
                self.host_commands.push(format!(
                    "ip tunnel add {dev} mode gre local {src} remote {dst} ttl 255"
                ));
                self.host_commands
                    .push(format!("ip address add {addr} dev {dev}"));
                self.host_commands
                    .push(format!("ip link set dev {dev} mtu {mtu}"));
                self.host_commands.push(format!("ip link set dev {dev} up"));
                self.add_swanctl_tunnel(params, tunnel_id, src, dst)?;
                self.notes.push(format!(
                    "add-tunnel {tunnel_id}: kernel data plane: GRE protected by strongSwan IKEv2 — the swanctl configuration rides the plan's host files (ED-10, design 12.5); no static xfrm state is generated"
                ));
                if self.dataplane == DataPlane::Cradle {
                    self.notes.push(format!(
                        "add-tunnel {tunnel_id}: cradle data plane: ESP would be processed by the kernel xfrm stack under strongSwan — cradle has no ESP form (phase5-dataplane-comparison.md); the GRE device is kernel-carried, not eBPF-forwarded, and IKEv2 measured fail-open on cradle in tranche 35 (F78: IKE never egressed the WAN, plaintext egressed), so this form does not establish on cradle"
                    ));
                }
                self.tunnels.push(Tunnel {
                    id: tunnel_id,
                    ml_labels: ml_labels.clone(),
                    loop0: dev.clone(),
                    loop1: None,
                    gre: Some(dev.clone()),
                    vxlan: dev.clone(),
                    sa_ids: None,
                    loop0_addr: addr.to_string(),
                    routing_host: dev.clone(),
                    bgp_remote_asn,
                    // The strongSwan connection name keeps
                    // the hyphenated `tunnel-<id>` form:
                    // the underscore rename (patch 118) is
                    // a VPP CLI charset constraint, and
                    // strongSwan accepts hyphens, so the
                    // kernel name does not move (renaming
                    // it would orphan charon's loaded
                    // connection on upgrade for no gain).
                    ikev2_profile: Some(format!("tunnel-{tunnel_id}")),
                    kernel_sa: None,
                    vxlan_delete: None,
                    gre_delete: None,
                    vxlan_dst_port: None,
                });
                if matches!(self.dataplane, DataPlane::Kernel | DataPlane::Cradle)
                    && !ml_labels.is_empty()
                {
                    let via = tunnel_peer(addr).unwrap_or_else(|| "?".to_string());
                    self.vpp_api.push(format!(
                        "multilink link add tunnel-{tunnel_id} labels {} via {via} if {dev}",
                        ml_labels.join(",")
                    ));
                }
                self.tunnel_routing_hook(tunnel_id, lb, addr, routing, &dev)?;
            }
            other => {
                return Err(EdgeError::Invalid(format!(
                    "add-tunnel {tunnel_id}: unknown encryption-mode {other}"
                )));
            }
        }
        if let Some(mss) = lb.get("tcp-mss-clamp").and_then(u64_value) {
            // Kernel-family planes need no clamp rule: the
            // tunnel device carries the tunnel MTU itself, so
            // the kernel's PMTU signalling bounds forwarded
            // segments (P6-05c/d). The value is recorded, not
            // rendered as a rule.
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: tcp-mss-clamp {mss} not rendered on kernel-family planes; the tunnel device MTU and kernel PMTU bound segments"
            ));
        }
        Ok(())
    }

    /// Renders one kernel-family IKEv2 tunnel as
    /// strongSwan configuration (ED-10, design 12.5):
    /// one `connections` entry in the swanctl file
    /// `finish` assembles (plus its `secrets` entry in
    /// PSK mode), and the remote certificate as a host
    /// file in certificate mode. The parameter mapping
    /// is the VPP profile model's: proposals, lifetimes
    /// and PFS/DH map to the strongSwan concepts of the
    /// same name; what has no strongSwan form is counted
    /// in the notes, never guessed.
    fn add_swanctl_tunnel(
        &mut self,
        params: &Value,
        tunnel_id: u64,
        src: &str,
        dst: &str,
    ) -> Result<(), EdgeError> {
        let ikev2 = params
            .get("ikev2")
            .filter(|value| value.is_object())
            .ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "add-tunnel {tunnel_id}: ikev2 mode without ikev2 parameters"
                ))
            })?;
        let name = format!("tunnel-{tunnel_id}");
        let psk = ikev2
            .get("psk")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let certificate_mode = ikev2.get("certificate").is_some();
        let local_id = ikev2
            .get("local-device-id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let remote_id = ikev2
            .get("remote-device-id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());

        // Authentication first: it decides the local /
        // remote auth methods, the secrets entry (PSK)
        // and the certificate host file (certificate).
        let (local_auth, remote_auth, remote_cert_file, local_cert_file) = if let Some(psk) = psk {
            self.swanctl_secrets.push(format!(
                "    ike-{name} {{\n        id = {}\n        secret = \"{}\"\n    }}\n",
                remote_id.unwrap_or(dst),
                swanctl_escape(psk),
            ));
            ("psk", "psk", None, None)
        } else if certificate_mode {
            let remote_id = remote_id.ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "add-tunnel {tunnel_id}: ikev2 certificate without a remote-device-id"
                ))
            })?;
            let pem = ikev2_certificate_pem(ikev2, tunnel_id)?;
            let file_name = format!("remote_certificate_{remote_id}.pem");
            let path = format!("{SWANCTL_X509_DIR}/{file_name}");
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: the ikev2 remote certificate for {remote_id} is carried in the plan and provisioned by the applier at {path}"
            ));
            self.host_files.push(HostFile {
                path,
                mode: 0o644,
                content: pem,
            });
            // The device's own pair (ED-02a.1,
            // P6-13b): local.certs names the
            // certificate the get-device-certificate
            // job generated on this device and
            // mirrored into strongSwan's x509
            // directory; charon loads the matching
            // key from its private directory. Neither
            // file rides the plan (the key must not,
            // and the certificate is already on the
            // device). Without a local device id the
            // files cannot be named.
            let local_id = local_id.ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "add-tunnel {tunnel_id}: ikev2 certificate without a local-device-id"
                ))
            })?;
            let local_file_name = format!("local_certificate_{local_id}.pem");
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: the ikev2 local certificate {local_file_name} and its key are provisioned on-device by get-device-certificate under {SWANCTL_X509_DIR} and {SWANCTL_PRIVATE_DIR}; neither rides the plan"
            ));
            ("pubkey", "pubkey", Some(file_name), Some(local_file_name))
        } else {
            return Err(EdgeError::Invalid(format!(
                "add-tunnel {tunnel_id}: ikev2 without a psk or a certificate"
            )));
        };

        let mut block = String::new();
        block.push_str(&format!("    {name} {{\n"));
        block.push_str(&format!("        local_addrs = {src}\n"));
        block.push_str(&format!("        remote_addrs = {dst}\n"));
        block.push_str("        version = 2\n");
        let ike_spec = ikev2.get("ike").filter(|value| value.is_object());
        let esp_spec = ikev2.get("esp").filter(|value| value.is_object());
        if let Some(spec) = ike_spec {
            let proposal = swanctl_proposal(spec, tunnel_id, "ike")?;
            block.push_str(&format!("        proposals = {proposal}\n"));
        }
        // The backend's 0 is its unset sentinel (the PFS
        // gate drops the lifetimes to 0); strongSwan's
        // own 0s would be pathological, so 0 renders as
        // absent and the daemon default governs.
        if let Some(value) = ikev2
            .get("ike_lifetime")
            .and_then(u64_value)
            .filter(|value| *value > 0)
        {
            block.push_str(&format!("        rekey_time = {value}s\n"));
        }
        block.push_str("        local {\n");
        block.push_str(&format!("            auth = {local_auth}\n"));
        if let Some(file_name) = &local_cert_file {
            block.push_str(&format!("            certs = {file_name}\n"));
            // No local.id in certificate mode: the
            // local-device-id is the machine id (the
            // certificate CN and file-name rule), and
            // charon takes the identity from the
            // certificate subject when id is absent,
            // presenting IDi = CN=<machineId> (proven
            // live, tranche 19). Rendering the bare
            // machine id as an FQDN identity would
            // demand a matching SAN the original's
            // openssl form does not create.
        } else if let Some(local_id) = local_id {
            block.push_str(&format!("            id = {local_id}\n"));
        }
        block.push_str("        }\n");
        block.push_str("        remote {\n");
        block.push_str(&format!("            auth = {remote_auth}\n"));
        if let Some(remote_id) = remote_id {
            if remote_cert_file.is_some() {
                // Certificate mode (F50): the peer
                // presents its certificate subject,
                // CN=<machineId> -- the original's
                // openssl form creates no SAN, so the
                // bare machine id renders as an FQDN
                // identity the pinned certificate does
                // not contain and charon finds no peer
                // config / no trusted key (tranche 19,
                // AUTH_FAILED even kernel-to-kernel;
                // CN= on both sides established with
                // ESP on the wire). The DN form names
                // exactly the identity in the pinned
                // certificate. The VPP form's
                // tunnel-qualified spelling must not
                // appear here either.
                block.push_str(&format!("            id = CN={remote_id}\n"));
            } else {
                // PSK mode: the modelled identity as
                // before, unchanged.
                block.push_str(&format!("            id = {remote_id}\n"));
            }
        }
        if let Some(file_name) = &remote_cert_file {
            block.push_str(&format!("            certs = {file_name}\n"));
        }
        block.push_str("        }\n");

        // The child SA: GRE between the endpoints is the
        // default traffic selector (the static form's
        // xfrm policies select exactly that); a modelled
        // selector replaces it.
        block.push_str("        children {\n");
        block.push_str(&format!("            {name} {{\n"));
        let local_ts = swanctl_traffic_selector(
            ikev2.get("local-ts"),
            &format!("{src}/32[gre]"),
            tunnel_id,
            "local",
            &mut self.notes,
        );
        let remote_ts = swanctl_traffic_selector(
            ikev2.get("remote-ts"),
            &format!("{dst}/32[gre]"),
            tunnel_id,
            "remote",
            &mut self.notes,
        );
        block.push_str(&format!("                local_ts = {local_ts}\n"));
        block.push_str(&format!("                remote_ts = {remote_ts}\n"));
        let pfs = ikev2.get("pfs").and_then(bool_value);
        if let Some(spec) = esp_spec {
            let mut pfs_dh: Option<String> = None;
            if pfs == Some(true) {
                // PFS is a separate boolean in the model
                // (the ESP transform set carries no DH on
                // its own); strongSwan expresses it as
                // the DH group inside the ESP proposal —
                // the esp spec's group first, the ike
                // spec's as the fallback.
                let dh_field = spec
                    .get("dh-group")
                    .or_else(|| spec.get("dh"))
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        ike_spec.and_then(|ike| {
                            ike.get("dh-group")
                                .or_else(|| ike.get("dh"))
                                .and_then(Value::as_str)
                                .filter(|value| !value.is_empty())
                        })
                    });
                match dh_field {
                    Some(raw) => match swanctl_dh_group(raw, tunnel_id)? {
                        Some(token) => pfs_dh = Some(token),
                        None => self.notes.push(format!(
                            "add-tunnel {tunnel_id}: pfs is requested but the DH group is `none`; PFS is not rendered (counted degradation, ED-10)"
                        )),
                    },
                    None => self.notes.push(format!(
                        "add-tunnel {tunnel_id}: pfs is requested but neither the esp nor the ike proposal carries a DH group; PFS is not rendered (counted degradation, ED-10)"
                    )),
                }
            }
            let proposal = swanctl_proposal(spec, tunnel_id, "esp")?;
            let proposal = match pfs_dh {
                Some(token) => format!("{proposal}-{token}"),
                None => proposal,
            };
            block.push_str(&format!("                esp_proposals = {proposal}\n"));
        } else if pfs == Some(true) {
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: pfs is requested but the request carries no esp proposal to attach a DH group to; PFS is not rendered (counted degradation, ED-10)"
            ));
        }
        if let Some(value) = ikev2
            .get("lifetime")
            .and_then(u64_value)
            .filter(|value| *value > 0)
        {
            block.push_str(&format!("                rekey_time = {value}s\n"));
        }
        // The original enables the replay check on every
        // profile with window 448; strongSwan takes the
        // window per child, and the power-of-two choice
        // of the VPP form (design 11.8) is kept.
        block.push_str("                replay_window = 512\n");
        if ikev2.get("role").and_then(Value::as_str) == Some("initiator") {
            block.push_str("                start_action = start\n");
        }
        block.push_str("            }\n");
        block.push_str("        }\n");
        block.push_str("    }\n");
        if ike_spec.is_none() && esp_spec.is_none() {
            // The responder-side shape: the backend sends
            // no proposals or lifetimes for it, so the
            // daemon's defaults govern — stated, not
            // silently assumed.
            self.notes.push(format!(
                "add-tunnel {tunnel_id}: the request carries no ike/esp proposals for this tunnel; the strongSwan default proposals apply"
            ));
        }
        self.swanctl_connections.push(block);
        Ok(())
    }

    fn alloc_bridge(&mut self) -> u64 {
        let id = self.bridge_seq;
        self.bridge_seq += 1;
        id
    }

    fn remove_tunnel(&mut self, params: &Value) -> Result<(), EdgeError> {
        let tunnel_id = params
            .get("tunnel-id")
            .and_then(u64_value)
            .ok_or_else(|| EdgeError::Invalid("remove-tunnel without a tunnel-id".into()))?;
        let Some(pos) = self
            .tunnels
            .iter()
            .position(|tunnel| tunnel.id == tunnel_id)
        else {
            // Removals normally arrive as standalone jobs, not
            // in a sync set with the matching add. The applier
            // derives the teardown from the previously applied
            // plan in that case.
            self.notes.push(format!(
                "remove-tunnel {tunnel_id}: tunnel not built in this set; teardown is derived from the previous plan by the applier"
            ));
            return Ok(());
        };
        let tunnel = self.tunnels.remove(pos);
        if !self.dataplane.uses_vpp() {
            self.host_commands
                .push(format!("ip link del {}", tunnel.loop0));
            if let Some((src, dst, local_spi, remote_spi)) = &tunnel.kernel_sa {
                self.host_commands.push(format!(
                    "ip xfrm state delete src {src} dst {dst} proto esp spi {remote_spi}"
                ));
                self.host_commands.push(format!(
                    "ip xfrm state delete src {dst} dst {src} proto esp spi {local_spi}"
                ));
                self.host_commands.push(format!(
                    "ip xfrm policy delete src {src} dst {dst} proto gre dir out"
                ));
                self.host_commands.push(format!(
                    "ip xfrm policy delete src {dst} dst {src} proto gre dir in"
                ));
            }
            return Ok(());
        }
        if !tunnel.ml_labels.is_empty() {
            self.vpp_api
                .push(format!("multilink link del tunnel-{tunnel_id}"));
        }
        // Tunnel deletion on the pinned VPP is
        // parameter-based, never name-based (patch 118
        // probe): VXLAN/GRE delete is the create form
        // plus `del` repeating the identity parameters
        // retained in the Tunnel record, and the
        // loopback delete names its interface with the
        // `intfc` keyword. The name-only forms rendered
        // before are unknown input / missing-argument
        // errors there.
        self.vpp_cli
            .push(format!("set interface state {} down", tunnel.vxlan));
        if let Some((src, dst, src_port)) = &tunnel.vxlan_delete {
            // dst_port is not part of the delete
            // identity and is omitted; src_port is, and
            // is repeated when the create rendered one.
            let mut cmd = format!("create vxlan tunnel src {src} dst {dst}");
            if let Some(port) = src_port {
                cmd.push_str(&format!(" src_port {port}"));
            }
            cmd.push_str(&format!(" vni {tunnel_id} del"));
            self.vpp_cli.push(cmd);
        }
        if let Some(gre_name) = &tunnel.gre {
            self.vpp_cli
                .push(format!("set interface state {gre_name} down"));
            if tunnel.sa_ids.is_some() {
                // PSK mode protected the GRE; unprotect
                // (the bare `protect del <if>` form — SA
                // arguments are a parse error there)
                // before the SA and GRE deletes below.
                self.vpp_cli
                    .push(format!("ipsec tunnel protect del {gre_name}"));
            }
            if let Some((src, dst)) = &tunnel.gre_delete {
                self.vpp_cli
                    .push(format!("create gre tunnel src {src} dst {dst} teb del"));
            }
        }
        if let Some((local_id, remote_id)) = tunnel.sa_ids {
            self.vpp_cli.push(format!("ipsec sa del {local_id}"));
            self.vpp_cli.push(format!("ipsec sa del {remote_id}"));
        }
        if let Some(profile) = &tunnel.ikev2_profile {
            self.vpp_api.push(format!("ikev2 profile del {profile}"));
        }
        if let Some(loop1) = &tunnel.loop1 {
            self.vpp_cli
                .push(format!("delete loopback interface intfc {loop1}"));
        }
        self.vpp_cli.push(format!("lcp delete {}", tunnel.loop0));
        self.vpp_cli
            .push(format!("delete loopback interface intfc {}", tunnel.loop0));
        Ok(())
    }

    /// `add-ospf`: the global OSPF settings (router-id,
    /// BGP redistribution, custom lines) for the
    /// `router ospf` block.
    fn add_ospf(&mut self, params: &Value) -> Result<(), EdgeError> {
        // The stored global hello/dead timers have no
        // router-level FRR/zebra form (they are
        // per-interface knobs); count them instead of
        // dropping them silently (patch 150 audit).
        for key in ["helloInterval", "deadInterval"] {
            if let Some(value) = u64_field(params, key, "add-ospf")? {
                self.notes.push(format!(
                    "add-ospf: global {key} {value} has no router-level rendering; set it per interface (ospf.{key})"
                ));
            }
        }
        if self.plane == ControlPlane::ZebraRs {
            if let Some(router_id) = params
                .get("routerId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                self.zebra_ospf_router_id = Some(router_id.to_string());
            }
            if bool_field(params, "redistributeBgp", "add-ospf")?.unwrap_or(false) {
                self.zebra_redistribute_ospf("bgp");
            }
            for line in custom_lines(params) {
                self.notes.push(format!(
                    "add-ospf: custom FRR line has no zebra-rs equivalent; skipped: {line}"
                ));
            }
            return Ok(());
        }
        if let Some(router_id) = params
            .get("routerId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            self.frr_ospf.push(format!(" ospf router-id {router_id}"));
        }
        if bool_field(params, "redistributeBgp", "add-ospf")?.unwrap_or(false) {
            self.frr_ospf.push(" redistribute bgp".to_string());
        }
        for line in custom_lines(params) {
            self.frr_ospf.push(format!(" {line}"));
        }
        Ok(())
    }

    /// `add-routing-general`: verbatim global FRR lines
    /// (the request carries only `custom`).
    fn add_routing_general(&mut self, params: &Value) {
        if self.plane == ControlPlane::ZebraRs {
            for line in custom_lines(params) {
                self.notes.push(format!(
                    "add-routing-general: verbatim FRR line has no zebra-rs equivalent; skipped: {line}"
                ));
            }
            return;
        }
        self.frr_general.extend(custom_lines(params));
    }

    /// `add-routing-filter`: one routing filter becomes
    /// prefix-lists plus a route-map, following the
    /// original agent's grouping: rules are sorted by
    /// priority, consecutive rules sharing action, next
    /// hop and custom lines form one group (one
    /// prefix-list and one route-map entry, sequences
    /// 5, 10, ...), and the `0.0.0.0/0` rule becomes the
    /// final, matchless entry. A filter without a
    /// default rule is invalid, as on the original edge.
    fn add_routing_filter(&mut self, params: &Value) -> Result<(), EdgeError> {
        if self.plane == ControlPlane::ZebraRs {
            return self.add_routing_filter_zebra(params);
        }
        let parsed = parse_filter_groups(params)?;
        let name = &parsed.name;
        let mut seq = 5u64;
        for (idx, (action, next_hop, custom, routes)) in parsed.groups.iter().enumerate() {
            let acl = format!("rm_{name}_group_{idx}");
            for route in routes {
                self.frr_prefix_lists
                    .push(format!("ip prefix-list {acl} permit {route}"));
            }
            self.route_map_entry(RouteMapEntry {
                name,
                description: &parsed.description,
                action,
                seq,
                acl: Some(&acl),
                next_hop,
                custom,
            });
            seq += 5;
        }
        let (action, next_hop, custom) = &parsed.default_rule;
        self.route_map_entry(RouteMapEntry {
            name,
            description: &parsed.description,
            action,
            seq,
            acl: None,
            next_hop,
            custom,
        });
        Ok(())
    }

    /// The zebra-rs form of `add-routing-filter`: each
    /// group becomes a prefix set plus one policy entry, and
    /// the default rule becomes the final, matchless entry —
    /// the same grouping as the FRR form. `set ip next-hop`
    /// and custom lines have no confirmed zebra-rs policy
    /// form and are noted, not rendered.
    fn add_routing_filter_zebra(&mut self, params: &Value) -> Result<(), EdgeError> {
        let parsed = parse_filter_groups(params)?;
        let name = parsed.name.clone();
        let mut entries = Vec::new();
        for (idx, (action, next_hop, custom, routes)) in parsed.groups.iter().enumerate() {
            let set_name = format!("rm_{name}_group_{idx}");
            self.zebra_prefix_sets
                .push((set_name.clone(), routes.clone()));
            if !next_hop.is_empty() {
                self.notes.push(format!(
                    "add-routing-filter {name}: set next-hop {next_hop} has no confirmed zebra-rs policy form; skipped"
                ));
            }
            for line in custom {
                self.notes.push(format!(
                    "add-routing-filter {name}: custom FRR line has no zebra-rs equivalent; skipped: {line}"
                ));
            }
            entries.push(ZebraPolicyEntry {
                action: policy_action(action),
                prefix_set: Some(set_name),
            });
        }
        let (action, next_hop, custom) = &parsed.default_rule;
        if !next_hop.is_empty() {
            self.notes.push(format!(
                "add-routing-filter {name}: set next-hop {next_hop} has no confirmed zebra-rs policy form; skipped"
            ));
        }
        for line in custom {
            self.notes.push(format!(
                "add-routing-filter {name}: custom FRR line has no zebra-rs equivalent; skipped: {line}"
            ));
        }
        entries.push(ZebraPolicyEntry {
            action: policy_action(action),
            prefix_set: None,
        });
        self.zebra_policies.push((name, entries));
        Ok(())
    }

    /// Appends one route-map entry (header, description,
    /// optional prefix-list match, optional next hop,
    /// custom lines) to the plan's route-map blocks.
    fn route_map_entry(&mut self, entry: RouteMapEntry<'_>) {
        let frr_action = if entry.action == "allow" {
            "permit"
        } else {
            "deny"
        };
        self.frr_route_maps.push(format!(
            "route-map {} {frr_action} {}",
            entry.name, entry.seq
        ));
        if !entry.description.is_empty() {
            self.frr_route_maps
                .push(format!(" description {}", entry.description));
        }
        if let Some(acl) = entry.acl {
            self.frr_route_maps
                .push(format!(" match ip address prefix-list {acl}"));
        }
        if !entry.next_hop.is_empty() {
            self.frr_route_maps
                .push(format!(" set ip next-hop {}", entry.next_hop));
        }
        for line in entry.custom {
            self.frr_route_maps.push(format!(" {line}"));
        }
        self.frr_route_maps.push("!".to_string());
    }

    /// Parses the BGP neighbors of an `add-routing-bgp`
    /// request: the configured neighbors, then the
    /// neighbors of `routing: bgp` tunnels built earlier
    /// in the same set, as the original agent appended
    /// its configured tunnels.
    fn parse_bgp_neighbors(&self, params: &Value) -> Result<Vec<BgpNeighbor>, EdgeError> {
        let mut neighbors: Vec<BgpNeighbor> = Vec::new();
        if let Some(list) = params.get("neighbors").and_then(Value::as_array) {
            for neighbor in list {
                let ip = str_field(neighbor, "ip")?.to_string();
                let context = format!("add-routing-bgp neighbor {ip}");
                // A zero timer/multi-hop is the producer's
                // unset form (syncgen emits 0 for absent),
                // not a value to render.
                let timer = |key: &str| -> Result<Option<u64>, EdgeError> {
                    let own = u64_field(neighbor, key, &context)?;
                    let value = match own {
                        Some(value) if value > 0 => Some(value),
                        _ => u64_field(params, key, "add-routing-bgp")?.filter(|value| *value > 0),
                    };
                    Ok(value)
                };
                neighbors.push(BgpNeighbor {
                    remote_asn: u64_field(neighbor, "remoteAsn", &context)?
                        .or(u64_field(neighbor, "remoteASN", &context)?)
                        .filter(|asn| *asn > 0)
                        .ok_or_else(|| {
                            EdgeError::Invalid(format!(
                                "{context}: field remoteAsn is missing or zero"
                            ))
                        })?,
                    secret: neighbor
                        .get("password")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string),
                    keepalive: timer("keepaliveInterval")?,
                    hold: timer("holdInterval")?,
                    multi_hop: u64_field(neighbor, "multiHop", &context)?
                        .filter(|value| *value > 0)
                        .unwrap_or(1),
                    ip,
                    inbound_filter: neighbor
                        .get("inboundFilter")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    outbound_filter: neighbor
                        .get("outboundFilter")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    send_community: send_community_value(neighbor, &context)?,
                    custom: custom_lines(neighbor),
                });
            }
        }
        for tunnel in &self.tunnels {
            if let Some(remote_asn) = tunnel.bgp_remote_asn {
                let (value, _) = parse_ipv4_cidr(&tunnel.loop0_addr)?;
                neighbors.push(BgpNeighbor {
                    ip: format_ipv4(value ^ 1),
                    remote_asn,
                    secret: None,
                    keepalive: None,
                    hold: None,
                    multi_hop: 1,
                    inbound_filter: String::new(),
                    outbound_filter: String::new(),
                    send_community: None,
                    custom: Vec::new(),
                });
            }
        }

        Ok(neighbors)
    }

    /// `add-routing-bgp`: the `router bgp` block,
    /// following the original agent's vtysh sequence:
    /// global knobs, neighbor definitions, then the IPv4
    /// unicast address-family with the redistribution
    /// skeleton, per-neighbor activation/filters and
    /// networks. Neighbors of `routing: bgp` tunnels
    /// built in the same set are appended automatically,
    /// as the original agent appended its configured
    /// tunnels.
    fn add_routing_bgp(&mut self, params: &Value) -> Result<(), EdgeError> {
        if self.plane == ControlPlane::ZebraRs {
            return self.add_routing_bgp_zebra(params);
        }
        let asn = u64_field(params, "localAsn", "add-routing-bgp")?
            .or(u64_field(params, "localASN", "add-routing-bgp")?)
            .filter(|asn| *asn > 0)
            .ok_or_else(|| {
                EdgeError::Invalid("add-routing-bgp: field localAsn is missing or zero".into())
            })?;
        if let Some(existing) = self.frr_bgp_asn {
            if existing != asn {
                return Err(EdgeError::Invalid(format!(
                    "add-routing-bgp with two different ASNs ({existing} and {asn})"
                )));
            }
        }
        self.frr_bgp_asn = Some(asn);
        if !self.bgp_skeleton_done {
            self.bgp_skeleton_done = true;
            // The route-map the kernel redistribution in
            // the address-family below points at. Its ACL
            // accumulates prefixes at runtime; only the
            // skeleton is configuration. The ACL body is
            // an explicit deny-any (tranche 17, P6-11d):
            // a match against an access-list that does
            // not exist makes bgpd log "Access List ...
            // does not exist yet, default will be
            // NO_MATCH" on every apply, while a deny-any
            // body evaluates to the same NO_MATCH with
            // the list present in `show access-list`.
            self.frr_route_maps.push(format!(
                "access-list {FRR_NAME_PREFIX}-redist-bgp-acl deny any"
            ));
            self.frr_route_maps.push("!".to_string());
            self.frr_route_maps.push(format!(
                "route-map {FRR_NAME_PREFIX}-redist-bgp-rm permit 1"
            ));
            self.frr_route_maps.push(format!(
                " match ip address {FRR_NAME_PREFIX}-redist-bgp-acl"
            ));
            self.frr_route_maps.push("!".to_string());
        }
        self.frr_bgp
            .push(" bgp disable-ebgp-connected-route-check".to_string());
        self.frr_bgp
            .push(" no bgp ebgp-requires-policy".to_string());
        if let Some(router_id) = params
            .get("routerId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            self.frr_bgp.push(format!(" bgp router-id {router_id}"));
        }
        if bool_field(params, "bestPathMultipathRelax", "add-routing-bgp")?.unwrap_or(false) {
            self.frr_bgp
                .push(" bgp bestpath as-path multipath-relax".to_string());
        }

        let neighbors = self.parse_bgp_neighbors(params)?;

        for neighbor in &neighbors {
            let ip = &neighbor.ip;
            self.frr_bgp
                .push(format!(" neighbor {ip} remote-as {}", neighbor.remote_asn));
            self.frr_bgp
                .push(format!(" neighbor {ip} disable-connected-check"));
            self.frr_bgp.push(format!(
                " neighbor {ip} ebgp-multihop {}",
                neighbor.multi_hop
            ));
            if let Some(secret) = &neighbor.secret {
                self.frr_bgp
                    .push(format!(" neighbor {ip} password {secret}"));
            }
            if let (Some(keepalive), Some(hold)) = (neighbor.keepalive, neighbor.hold) {
                self.frr_bgp
                    .push(format!(" neighbor {ip} timers {keepalive} {hold}"));
            }
            for line in &neighbor.custom {
                self.frr_bgp.push(format!(" {line}"));
            }
        }

        self.frr_bgp
            .push(" address-family ipv4 unicast".to_string());
        self.frr_bgp.push(format!(
            "  redistribute kernel route-map {FRR_NAME_PREFIX}-redist-bgp-rm"
        ));
        // The LAN NAT route-map itself is emitted by the
        // NAT slice in `finish` when the set carries LAN
        // NAT rules (F27); the original agent always
        // redistributes static routes through it.
        self.frr_bgp.push(format!(
            "  redistribute static route-map {FRR_NAME_PREFIX}-redist-lan-nat-rm"
        ));
        if bool_field(params, "redistributeOspf", "add-routing-bgp")?.unwrap_or(false) {
            self.frr_bgp.push("  redistribute ospf".to_string());
        }
        for neighbor in &neighbors {
            let ip = &neighbor.ip;
            self.frr_bgp.push(format!("  neighbor {ip} activate"));
            if !neighbor.inbound_filter.is_empty() {
                self.frr_bgp.push(format!(
                    "  neighbor {ip} route-map {} in",
                    neighbor.inbound_filter
                ));
            }
            if !neighbor.outbound_filter.is_empty() {
                self.frr_bgp.push(format!(
                    "  neighbor {ip} route-map {} out",
                    neighbor.outbound_filter
                ));
            }
            match &neighbor.send_community {
                Some(kind) if kind != "all" => {
                    self.frr_bgp
                        .push(format!("  no neighbor {ip} send-community all"));
                    self.frr_bgp
                        .push(format!("  neighbor {ip} send-community {kind}"));
                }
                Some(_) => {
                    self.frr_bgp
                        .push(format!("  neighbor {ip} send-community all"));
                }
                None => {
                    self.frr_bgp
                        .push(format!("  no neighbor {ip} send-community all"));
                }
            }
        }
        for ipv4 in bgp_networks(params)? {
            self.frr_bgp.push(format!("  network {ipv4}"));
        }
        self.frr_bgp.push(" exit-address-family".to_string());
        for line in custom_lines(params) {
            self.frr_bgp.push(format!(" {line}"));
        }
        Ok(())
    }

    /// The zebra-rs form of `add-routing-bgp`: the BGP
    /// section of the YAML document. Differences from the
    /// FRR form, all noted in the plan: connected and
    /// static redistribution is direct (no route-map
    /// indirection; the zebra-rs model has no `kernel`
    /// redistribute source — measured unknown-key
    /// rejection on 26.12.1 and 26.12.4, finding F63 —
    /// so `connected` is the closest form and kernel
    /// routes from other sources are not redistributed,
    /// a recorded limitation),
    /// and send-community, keepalive timers, custom lines
    /// and multipath-relax have no confirmed zebra-rs leaf
    /// yet (the hold timer maps to `timers.hold-time`).
    fn add_routing_bgp_zebra(&mut self, params: &Value) -> Result<(), EdgeError> {
        let asn = u64_field(params, "localAsn", "add-routing-bgp")?
            .or(u64_field(params, "localASN", "add-routing-bgp")?)
            .filter(|asn| *asn > 0)
            .ok_or_else(|| {
                EdgeError::Invalid("add-routing-bgp: field localAsn is missing or zero".into())
            })?;
        if let Some(existing) = &self.zebra_bgp {
            if existing.asn != asn {
                return Err(EdgeError::Invalid(format!(
                    "add-routing-bgp with two different ASNs ({} and {asn})",
                    existing.asn
                )));
            }
        }
        let router_id = params
            .get("routerId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if bool_field(params, "bestPathMultipathRelax", "add-routing-bgp")?.unwrap_or(false) {
            self.notes.push(
                "add-routing-bgp: bgp bestpath as-path multipath-relax has no confirmed zebra-rs leaf; skipped"
                    .to_string(),
            );
        }
        for line in custom_lines(params) {
            self.notes.push(format!(
                "add-routing-bgp: custom FRR line has no zebra-rs equivalent; skipped: {line}"
            ));
        }
        let neighbors = self.parse_bgp_neighbors(params)?;
        for neighbor in &neighbors {
            if neighbor.send_community.is_some() {
                self.notes.push(format!(
                    "add-routing-bgp: neighbor {} send-community has no confirmed zebra-rs leaf; skipped",
                    neighbor.ip
                ));
            }
            if neighbor.keepalive.is_some() {
                self.notes.push(format!(
                    "add-routing-bgp: neighbor {} keepalive timer has no confirmed zebra-rs leaf; skipped",
                    neighbor.ip
                ));
            }
            for line in &neighbor.custom {
                self.notes.push(format!(
                    "add-routing-bgp: neighbor {} custom FRR line has no zebra-rs equivalent; skipped: {line}",
                    neighbor.ip
                ));
            }
        }
        let networks = bgp_networks(params)?;
        let redistribute_ospf =
            bool_field(params, "redistributeOspf", "add-routing-bgp")?.unwrap_or(false);
        self.notes.push(
            "add-routing-bgp: zebra-rs redistributes connected and static routes directly (its model has no kernel redistribute source, so kernel routes are not redistributed as in the FRR form); the FRR route-map indirection is not reproduced"
                .to_string(),
        );
        match &mut self.zebra_bgp {
            Some(bgp) => {
                if router_id.is_some() {
                    bgp.router_id = router_id;
                }
                bgp.neighbors.extend(neighbors);
                bgp.networks.extend(networks);
                bgp.redistribute_ospf |= redistribute_ospf;
            }
            None => {
                self.zebra_bgp = Some(ZebraBgp {
                    asn,
                    router_id,
                    neighbors,
                    networks,
                    redistribute_ospf,
                });
            }
        }
        Ok(())
    }

    /// Resolves a dev_id to its VPP interface name,
    /// failing like `add-interface` does when the applier
    /// did not resolve it.
    fn vpp_name_for(
        &self,
        names: &HashMap<String, String>,
        dev_id: &str,
        context: &str,
    ) -> Result<String, EdgeError> {
        names.get(dev_id).cloned().ok_or_else(|| {
            EdgeError::Invalid(format!(
                "{context}: no VPP interface name resolved for dev_id {dev_id}"
            ))
        })
    }

    /// The static IPv4 address of an interface in the
    /// set (NAT rules are keyed to it).
    fn iface_addr(&self, dev_id: &str, context: &str) -> Result<String, EdgeError> {
        self.ifaces
            .iter()
            .find(|iface| iface.dev_id == dev_id)
            .and_then(|iface| iface.addr.clone())
            .ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "{context}: interface {dev_id} has no static address in this set"
                ))
            })
    }

    /// Emits the NAT44 output-interface lines once, for
    /// each VPP WAN interface (the port-forward /
    /// nat1to1 path). The output registration alone enables both
    /// arcs -- `ip4-output` postrouting in2out and
    /// `ip4-unicast` out2in -- on the pinned VPP
    /// (probe-measured, F87); the WAN feature-out
    /// registration patch 232 also rendered does not
    /// enable postrouting, and the two registrations are
    /// mutually exclusive: rendering both made every
    /// WAN NAT apply fail with -81 `VALUE_EXIST` on the
    /// second registration and left the feature-only
    /// state behind (tranche 40). No LAN inside feature
    /// either: input-side in2out is bypassed when
    /// multilink steering imposes its DPO, so general
    /// translation runs at output on the egress WAN, as
    /// nft postrouting does on the kernel/cradle planes.
    ///
    /// Asymmetry kept deliberately (F87 audit): this
    /// path renders for a `wanNatEnabled=false` WAN
    /// too, where the general-NAT rendering in `finish`
    /// renders only for NAT-enabled WANs -- a
    /// port-forward / nat1to1 rule needs the out2in arc
    /// on its WAN regardless of the general WAN NAT
    /// toggle (pinned by test, recorded as a
    /// reservation). Kernel-owned WANs are excluded,
    /// aligning this path with `finish`: VPP has no
    /// such interface, so the line could only fail
    /// name resolution at apply; general NAT for a
    /// kernel-owned WAN is already noted as not
    /// generated there.
    fn nat_feature(&mut self, names: &HashMap<String, String>) -> Result<(), EdgeError> {
        if self.nat_feature_done {
            return Ok(());
        }
        self.nat_feature_done = true;
        let ifaces = self.ifaces.clone();
        for iface in &ifaces {
            if iface.iface_type == "WAN" && !iface.kernel_owned {
                let vpp_name = self.vpp_name_for(names, &iface.dev_id, "nat44 feature")?;
                self.vpp_api
                    .push(format!("nat44 output-interface {vpp_name}"));
            }
        }
        Ok(())
    }

    /// `add-firewall-policy`: ACL plugin operations plus
    /// NAT44 mappings, following the original agent:
    /// outbound rules attach as ingress ACLs on LAN
    /// interfaces (the rule's own interfaces when listed,
    /// otherwise every LAN interface) and the chain ends
    /// with a default-allow ACL; inbound rules attach as
    /// ingress ACLs on their WAN interface, end with a
    /// deny-all entry, and the portForward / nat1to1
    /// groups additionally create NAT44 static mappings
    /// keyed to the WAN interface's address.
    ///
    /// Rules classified by application (trafficId /
    /// trafficTags) belong to the application-identification
    /// machinery and are noted, not translated.
    fn add_firewall_policy(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        if !self.dataplane.uses_vpp() {
            return self.add_firewall_policy_kernel(params, names);
        }
        if let Some(rules) = params
            .get("outbound")
            .and_then(|outbound| outbound.get("rules"))
            .and_then(Value::as_array)
        {
            // F85: one ACL chain per LAN interface.
            // acl_interface_set_acl_list replaces the
            // whole input list, so applying each rule's
            // ACL and then a default-allow ACL left only
            // the default-allow applied and every deny
            // unenforced (tranche 39). All entries for an
            // interface go into a single ACL, in rule
            // order, ending with the default permit.
            let mut chains: Vec<(String, String, Vec<String>)> = Vec::new();
            for rule in rules {
                let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
                let classification = rule.get("classification").cloned().unwrap_or(Value::Null);
                validate_firewall_classification(id, &classification)?;
                if has_app_classification(&classification) {
                    self.notes.push(format!(
                        "add-firewall-policy rule {id}: application-classified rules are not expanded into the ACL plan — the identification machinery classifies and marks this traffic for QoS (ED-11, design 12.6), but expanding trafficId/trafficTags references into rules is not implemented"
                    ));
                    continue;
                }
                let permit = match rule.get("action").and_then(|action| action.get("permit")) {
                    None | Some(Value::Null) => false,
                    Some(value) => bool_value(value).ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: action.permit is not a boolean"
                        ))
                    })?,
                };
                let src = classification.get("source").cloned().unwrap_or(Value::Null);
                let dst = classification
                    .get("destination")
                    .cloned()
                    .unwrap_or(Value::Null);
                let entries: Vec<String> = acl_protocols(&dst)
                    .into_iter()
                    .map(|proto| acl_entry("{tag}", permit, &src, &dst, proto))
                    .collect();
                let listed: Vec<String> = match rule
                    .get("action")
                    .and_then(|action| action.get("interfaces"))
                {
                    None | Some(Value::Null) => Vec::new(),
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|item| {
                            item.as_str()
                                .filter(|name| !name.is_empty())
                                .map(str::to_string)
                                .ok_or_else(|| {
                                    EdgeError::Invalid(format!(
                                        "add-firewall-policy rule {id}: action.interfaces carries a non-string entry"
                                    ))
                                })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    Some(_) => {
                        return Err(EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: action.interfaces is not an array"
                        )));
                    }
                };
                let targets: Vec<String> = if listed.is_empty() {
                    self.ifaces
                        .iter()
                        .filter(|iface| iface.iface_type == "LAN")
                        .map(|iface| iface.dev_id.clone())
                        .collect()
                } else {
                    listed
                };
                for dev_id in &targets {
                    let vpp_name = self.vpp_name_for(names, dev_id, "add-firewall-policy")?;
                    match chains.iter_mut().find(|(dev, _, _)| dev == dev_id) {
                        Some((_, _, chain)) => chain.extend(entries.iter().cloned()),
                        None => chains.push((dev_id.clone(), vpp_name, entries.clone())),
                    }
                }
            }
            for (dev_id, vpp_name, entries) in &chains {
                let tag = fw_chain_tag("out", dev_id);
                for entry in entries {
                    self.vpp_api.push(entry.replace("{tag}", &tag));
                }
                self.vpp_api.push(format!(
                    "acl {tag} permit src any sport any dst any proto any dport any"
                ));
                self.vpp_api
                    .push(format!("acl-apply {vpp_name} input {tag}"));
            }
        }

        if let Some(inbound) = params.get("inbound").and_then(Value::as_object) {
            // F85, inbound side: one ACL chain per WAN
            // interface, deny-all once at the tail.
            // Per-rule ACLs each ending in deny-all
            // cannot compose through the replacing
            // acl_interface_set_acl_list: only the last
            // applied ACL survived, so earlier inbound
            // rules were unenforced too.
            let mut chains: Vec<(String, String, Vec<String>)> = Vec::new();
            let mut groups: Vec<&String> = inbound.keys().collect();
            groups.sort();
            for group in groups {
                let rules = inbound[group]
                    .get("rules")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for rule in &rules {
                    self.inbound_rule(group, rule, names, &mut chains)?;
                }
            }
            for (dev_id, vpp_name, entries) in &chains {
                let tag = fw_chain_tag("in", dev_id);
                for entry in entries {
                    self.vpp_api.push(entry.replace("{tag}", &tag));
                }
                self.vpp_api.push(format!(
                    "acl {tag} deny src any sport any dst any proto any dport any"
                ));
                self.vpp_api
                    .push(format!("acl-apply {vpp_name} input {tag}"));
            }
        }
        Ok(())
    }

    /// `add-firewall-policy` on a kernel-family data
    /// plane: nftables filter and NAT rules. The VPP ACL
    /// model (per-interface input ACLs, deny-all at the
    /// end inbound, default-allow outbound) maps to one
    /// forward chain and one input chain: outbound rules
    /// match on the LAN interfaces, inbound rules on the
    /// WAN interfaces, and each WAN interface ends with a
    /// drop for otherwise-unmatched inbound traffic.
    /// Application-classified rules are not expanded
    /// here (the identification machinery classifies
    /// and marks the traffic for QoS — ED-11 — but does
    /// not expand rule references; noted, as on the VPP
    /// path).
    fn add_firewall_policy_kernel(
        &mut self,
        params: &Value,
        _names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        if self.dataplane == DataPlane::Cradle {
            // The fallback is disclosed, with the rule
            // count: on cradle the policy renders into
            // the host nftables table but cradle eBPF
            // forwarding bypasses netfilter, so it is
            // not enforced (F76; ED-08, design 12.4).
            let mut rules = params
                .get("outbound")
                .and_then(|outbound| outbound.get("rules"))
                .and_then(Value::as_array)
                .map_or(0, |rules| rules.len());
            if let Some(inbound) = params.get("inbound").and_then(Value::as_object) {
                for group in inbound.values() {
                    rules += group
                        .get("rules")
                        .and_then(Value::as_array)
                        .map_or(0, |rules| rules.len());
                }
            }
            self.notes.push(format!(
                "add-firewall-policy: cradle data plane: the policy's {rules} rule(s) render into the host nftables table and routed IPv4 punts to the kernel stack to traverse it (F76 bridge: tranche 35 deny traffic passed cradle eBPF untouched; tranche 36 proved the punt shape and found the fwd-VRF IN=fwd iifname sub-mechanism, corrected here by conntrack ingress tags); product code is live-unproven until re-verification, so deny/inbound shapes remain fail-closed refused and this note is not an enforcement claim; cradle's policy stage is not used (Kubernetes-oriented; flexiWAN equivalence unverified — phase5-dataplane-comparison.md)"
            ));
        }
        let mut wan_names: Vec<String> = Vec::new();
        if let Some(rules) = params
            .get("outbound")
            .and_then(|outbound| outbound.get("rules"))
            .and_then(Value::as_array)
        {
            for rule in rules {
                let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
                let classification = rule.get("classification").cloned().unwrap_or(Value::Null);
                validate_firewall_classification(id, &classification)?;
                if has_app_classification(&classification) {
                    self.notes.push(format!(
                        "add-firewall-policy rule {id}: application-classified rules are not expanded into the ACL plan — the identification machinery classifies and marks this traffic for QoS (ED-11, design 12.6), but expanding trafficId/trafficTags references into rules is not implemented"
                    ));
                    continue;
                }
                let permit = match rule.get("action").and_then(|action| action.get("permit")) {
                    None | Some(Value::Null) => false,
                    Some(value) => bool_value(value).ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: action.permit is not a boolean"
                        ))
                    })?,
                };
                let src = classification.get("source").cloned().unwrap_or(Value::Null);
                let dst = classification
                    .get("destination")
                    .cloned()
                    .unwrap_or(Value::Null);
                let listed: Vec<String> = match rule
                    .get("action")
                    .and_then(|action| action.get("interfaces"))
                {
                    None | Some(Value::Null) => Vec::new(),
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|item| {
                            item.as_str()
                                .filter(|name| !name.is_empty())
                                .map(str::to_string)
                                .ok_or_else(|| {
                                    EdgeError::Invalid(format!(
                                        "add-firewall-policy rule {id}: action.interfaces carries a non-string entry"
                                    ))
                                })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    Some(_) => {
                        return Err(EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: action.interfaces is not an array"
                        )));
                    }
                };
                let targets: Vec<String> = if listed.is_empty() {
                    self.ifaces
                        .iter()
                        .filter(|iface| iface.iface_type == "LAN")
                        .map(|iface| iface.dev_id.clone())
                        .collect()
                } else {
                    listed
                };
                for proto in acl_protocols(&dst) {
                    let matches = nft_matches(&src, &dst, proto);
                    for dev_id in &targets {
                        let name = self.host_name_for(dev_id)?;
                        self.ensure_nft_filter();
                        let ingress = self.nft_ingress_match(&name);
                        self.host_commands.push(format!(
                            "nft add rule ip reflexion forward {ingress}{matches} {}",
                            if permit { "accept" } else { "drop" }
                        ));
                    }
                }
            }
        }
        if let Some(inbound) = params.get("inbound").and_then(Value::as_object) {
            let mut groups: Vec<&String> = inbound.keys().collect();
            groups.sort();
            for group in groups {
                let rules = inbound[group]
                    .get("rules")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for rule in &rules {
                    self.inbound_rule_kernel(group, rule, _names, &mut wan_names)?;
                }
            }
        }
        // The original ends every inbound ACL with a
        // deny-all entry: traffic arriving on a WAN
        // interface that no rule matched is dropped,
        // forwarded or edge-bound alike.
        if !wan_names.is_empty() {
            self.ensure_nft_filter();
            for name in &wan_names.clone() {
                let ingress = self.nft_ingress_match(name);
                self.host_commands
                    .push(format!("nft add rule ip reflexion forward {ingress} drop"));
                self.host_commands
                    .push(format!("nft add rule ip reflexion input {ingress} drop"));
            }
        }
        Ok(())
    }

    /// One inbound firewall rule on a kernel-family data
    /// plane (edge access, port forwarding or 1:1 NAT).
    fn inbound_rule_kernel(
        &mut self,
        group: &str,
        rule: &Value,
        _names: &HashMap<String, String>,
        wan_names: &mut Vec<String>,
    ) -> Result<(), EdgeError> {
        let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
        if !matches!(group, "edgeAccess" | "portForward" | "nat1to1") {
            return Err(EdgeError::Invalid(format!(
                "add-firewall-policy rule {id}: inbound group is not edgeAccess, portForward or nat1to1"
            )));
        }
        let classification = rule.get("classification").cloned().unwrap_or(Value::Null);
        validate_firewall_classification(id, &classification)?;
        if has_app_classification(&classification) {
            // Unlike outbound (noted, not expanded),
            // skipping an inbound rule would fail open
            // past the deny-all tail, so refuse by name.
            return Err(EdgeError::Invalid(format!(
                "add-firewall-policy rule {id}: application-classified inbound rules are not expanded into the ACL plan (ED-11)"
            )));
        }
        let src = classification.get("source").cloned().unwrap_or(Value::Null);
        let dst = classification
            .get("destination")
            .cloned()
            .unwrap_or(Value::Null);
        let ip_proto_port = dst.get("ipProtoPort").cloned().unwrap_or(Value::Null);
        let dev_id = ip_proto_port
            .get("interface")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let action = rule.get("action").cloned().unwrap_or(Value::Null);
        let targets: Vec<String> = match dev_id {
            Some(dev_id) => vec![dev_id.to_string()],
            None => self
                .ifaces
                .iter()
                .filter(|iface| iface.iface_type == "WAN")
                .map(|iface| iface.dev_id.clone())
                .collect(),
        };
        let mut resolved: Vec<String> = Vec::new();
        for target in &targets {
            let name = self.host_name_for(target)?;
            if !resolved.contains(&name) {
                resolved.push(name);
            }
        }
        for name in &resolved {
            if !wan_names.contains(name) {
                wan_names.push(name.clone());
            }
        }
        match group {
            "portForward" => {
                let dev_id = dev_id.ok_or_else(|| {
                    EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: portForward without an interface"
                    ))
                })?;
                let ext_ip = self.iface_addr(dev_id, "add-firewall-policy")?;
                let internal_ip = str_field(&action, "internalIP")?;
                if internal_ip.parse::<std::net::IpAddr>().is_err() {
                    return Err(EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: {group} internalIP is not an IP address"
                    )));
                }
                let internal_start = action
                    .get("internalPortStart")
                    .and_then(u64_value)
                    .filter(|port| (1..=65535).contains(port))
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: portForward without a parseable internalPortStart"
                        ))
                    })?;
                let ports = ip_proto_port
                    .get("ports")
                    .and_then(Value::as_str)
                    .and_then(port_range)
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: portForward without ports"
                        ))
                    })?;
                // Absent/empty protocols default to
                // tcp+udp; a present list was already
                // validated, and port forwarding carries
                // tcp/udp only -- icmp has no ports and
                // must not render or vanish silently.
                let protocols = match ip_proto_port.get("protocols") {
                    None | Some(Value::Null) => {
                        vec!["tcp".to_string(), "udp".to_string()]
                    }
                    Some(Value::Array(items)) if items.is_empty() => {
                        vec!["tcp".to_string(), "udp".to_string()]
                    }
                    Some(Value::Array(items)) => {
                        let mut protocols = Vec::new();
                        for item in items {
                            let name = item
                                .as_str()
                                .map(|name| name.trim().to_ascii_lowercase())
                                .filter(|name| matches!(name.as_str(), "tcp" | "udp"))
                                .ok_or_else(|| {
                                    EdgeError::Invalid(format!(
                                        "add-firewall-policy rule {id}: portForward protocols must be tcp or udp"
                                    ))
                                })?;
                            protocols.push(name);
                        }
                        protocols
                    }
                    Some(_) => unreachable!("validated classification"),
                };
                if internal_start + u64::from(ports.1 - ports.0) > 65535 {
                    return Err(EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: portForward internal port range exceeds 65535"
                    )));
                }
                let wan = &resolved[0];
                for protocol in &protocols {
                    if proto_number(protocol).is_none() {
                        continue;
                    }
                    for port in ports.0..=ports.1 {
                        let internal_port = internal_start + u64::from(port - ports.0);
                        self.ensure_nft_nat();
                        self.host_commands.push(format!(
                            "nft add rule ip reflexion prerouting iifname \"{wan}\" ip daddr {ext_ip} {protocol} dport {port} dnat to {internal_ip}:{internal_port}"
                        ));
                        self.ensure_nft_filter();
                        let ingress = self.nft_ingress_match(wan);
                        self.host_commands.push(format!(
                            "nft add rule ip reflexion forward {ingress} ip daddr {internal_ip} {protocol} dport {internal_port} accept"
                        ));
                    }
                }
            }
            "nat1to1" => {
                let dev_id = dev_id.ok_or_else(|| {
                    EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: nat1to1 without an interface"
                    ))
                })?;
                let ext_ip = self.iface_addr(dev_id, "add-firewall-policy")?;
                let internal_ip = str_field(&action, "internalIP")?;
                if internal_ip.parse::<std::net::IpAddr>().is_err() {
                    return Err(EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: {group} internalIP is not an IP address"
                    )));
                }
                let wan = &resolved[0];
                self.ensure_nft_nat();
                self.host_commands.push(format!(
                    "nft add rule ip reflexion prerouting iifname \"{wan}\" ip daddr {ext_ip} dnat to {internal_ip}"
                ));
                self.host_commands.push(format!(
                    "nft add rule ip reflexion postrouting oifname \"{wan}\" ip saddr {internal_ip} snat to {ext_ip}"
                ));
                self.ensure_nft_filter();
                let ingress = self.nft_ingress_match(wan);
                self.host_commands.push(format!(
                    "nft add rule ip reflexion forward {ingress} ip daddr {internal_ip} accept"
                ));
                self.host_commands.push(format!(
                    "nft add rule ip reflexion forward oifname \"{wan}\" ip saddr {internal_ip} accept"
                ));
            }
            _ => {
                let permit = match action.get("permit") {
                    None | Some(Value::Null) => false,
                    Some(value) => bool_value(value).ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: action.permit is not a boolean"
                        ))
                    })?,
                };
                for proto in acl_protocols(&dst) {
                    let matches = nft_matches(&src, &dst, proto);
                    for name in &resolved.clone() {
                        self.ensure_nft_filter();
                        let ingress = self.nft_ingress_match(name);
                        let verdict = if permit { "accept" } else { "drop" };
                        self.host_commands.push(format!(
                            "nft add rule ip reflexion forward {ingress}{matches} {verdict}"
                        ));
                        self.host_commands.push(format!(
                            "nft add rule ip reflexion input {ingress}{matches} {verdict}"
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// One inbound firewall rule (edge access, port
    /// forwarding or 1:1 NAT).
    fn inbound_rule(
        &mut self,
        group: &str,
        rule: &Value,
        names: &HashMap<String, String>,
        chains: &mut Vec<(String, String, Vec<String>)>,
    ) -> Result<(), EdgeError> {
        let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
        if !matches!(group, "edgeAccess" | "portForward" | "nat1to1") {
            return Err(EdgeError::Invalid(format!(
                "add-firewall-policy rule {id}: inbound group is not edgeAccess, portForward or nat1to1"
            )));
        }
        let classification = rule.get("classification").cloned().unwrap_or(Value::Null);
        validate_firewall_classification(id, &classification)?;
        if has_app_classification(&classification) {
            // Unlike outbound (noted, not expanded),
            // skipping an inbound rule would fail open
            // past the deny-all tail, so refuse by name.
            return Err(EdgeError::Invalid(format!(
                "add-firewall-policy rule {id}: application-classified inbound rules are not expanded into the ACL plan (ED-11)"
            )));
        }
        let src = classification.get("source").cloned().unwrap_or(Value::Null);
        let dst = classification
            .get("destination")
            .cloned()
            .unwrap_or(Value::Null);
        let ip_proto_port = dst.get("ipProtoPort").cloned().unwrap_or(Value::Null);
        let dev_id = ip_proto_port
            .get("interface")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let action = rule.get("action").cloned().unwrap_or(Value::Null);
        // Entries are collected with a {tag}
        // placeholder; the per-interface chain tag is
        // substituted when the chain renders (F85).
        let tag = "{tag}";
        let mut entries: Vec<String> = Vec::new();

        // The WAN interfaces the rule attaches to: the
        // named one, or every WAN interface in the set.
        let targets: Vec<String> = match dev_id {
            Some(dev_id) => vec![dev_id.to_string()],
            None => self
                .ifaces
                .iter()
                .filter(|iface| iface.iface_type == "WAN")
                .map(|iface| iface.dev_id.clone())
                .collect(),
        };

        match group {
            "portForward" => {
                let dev_id = dev_id.ok_or_else(|| {
                    EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: portForward without an interface"
                    ))
                })?;
                let ext_ip = self.iface_addr(dev_id, "add-firewall-policy")?;
                let internal_ip = str_field(&action, "internalIP")?;
                if internal_ip.parse::<std::net::IpAddr>().is_err() {
                    return Err(EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: {group} internalIP is not an IP address"
                    )));
                }
                let internal_start = action
                    .get("internalPortStart")
                    .and_then(u64_value)
                    .filter(|port| (1..=65535).contains(port))
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: portForward without a parseable internalPortStart"
                        ))
                    })?;
                let ports = ip_proto_port
                    .get("ports")
                    .and_then(Value::as_str)
                    .and_then(port_range)
                    .ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: portForward without ports"
                        ))
                    })?;
                // Absent/empty protocols default to
                // tcp+udp; a present list was already
                // validated, and port forwarding carries
                // tcp/udp only -- icmp has no ports and
                // must not render or vanish silently.
                let protocols = match ip_proto_port.get("protocols") {
                    None | Some(Value::Null) => {
                        vec!["tcp".to_string(), "udp".to_string()]
                    }
                    Some(Value::Array(items)) if items.is_empty() => {
                        vec!["tcp".to_string(), "udp".to_string()]
                    }
                    Some(Value::Array(items)) => {
                        let mut protocols = Vec::new();
                        for item in items {
                            let name = item
                                .as_str()
                                .map(|name| name.trim().to_ascii_lowercase())
                                .filter(|name| matches!(name.as_str(), "tcp" | "udp"))
                                .ok_or_else(|| {
                                    EdgeError::Invalid(format!(
                                        "add-firewall-policy rule {id}: portForward protocols must be tcp or udp"
                                    ))
                                })?;
                            protocols.push(name);
                        }
                        protocols
                    }
                    Some(_) => unreachable!("validated classification"),
                };
                if internal_start + u64::from(ports.1 - ports.0) > 65535 {
                    return Err(EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: portForward internal port range exceeds 65535"
                    )));
                }
                for protocol in &protocols {
                    let Some(number) = proto_number(protocol) else {
                        continue;
                    };
                    for port in ports.0..=ports.1 {
                        let internal_port = internal_start + u64::from(port - ports.0);
                        self.vpp_api.push(format!(
                            "nat44 static-mapping proto {number} external {ext_ip}:{port} local {internal_ip}:{internal_port}"
                        ));
                    }
                    entries.push(acl_entry(tag, true, &src, &dst, Some(number)));
                }
                self.nat_feature(names)?;
            }
            "nat1to1" => {
                let dev_id = dev_id.ok_or_else(|| {
                    EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: nat1to1 without an interface"
                    ))
                })?;
                let ext_ip = self.iface_addr(dev_id, "add-firewall-policy")?;
                let internal_ip = str_field(&action, "internalIP")?;
                if internal_ip.parse::<std::net::IpAddr>().is_err() {
                    return Err(EdgeError::Invalid(format!(
                        "add-firewall-policy rule {id}: {group} internalIP is not an IP address"
                    )));
                }
                if !self.nat1_external_addrs.contains(&ext_ip) {
                    self.nat1_external_addrs.push(ext_ip.clone());
                }
                self.vpp_api.push(format!(
                    "nat44 static-mapping local {internal_ip} external {ext_ip}"
                ));
                entries.push(format!(
                    "acl {tag} permit src any sport any dst {ext_ip}/32 proto any dport any"
                ));
                self.nat_feature(names)?;
            }
            _ => {
                let permit = match action.get("permit") {
                    None | Some(Value::Null) => false,
                    Some(value) => bool_value(value).ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-firewall-policy rule {id}: action.permit is not a boolean"
                        ))
                    })?,
                };
                for proto in acl_protocols(&dst) {
                    entries.push(acl_entry(tag, permit, &src, &dst, proto));
                }
                if permit {
                    // Original parity (tranche 42
                    // edgeAccess face): the original
                    // agent pairs an edgeAccess permit
                    // with a NAT44 identity mapping per
                    // interface/protocol/port
                    // (fwtranslate_add_firewall_policy.py),
                    // so traffic the ACL admits to the
                    // edge itself survives the NAT44
                    // out2in feature instead of dropping
                    // as untranslated. Reflexion rendered
                    // only the ACL and relied on the
                    // general WAN-address identity; the
                    // pinned-VPP probe proved the ACL
                    // itself matches (proto any + dport),
                    // so this is the parity gap, not a
                    // proven live mechanism: tranche 43
                    // re-verifies. Protocols absent/empty
                    // default to tcp+udp as in the
                    // original; icmp has no ports and
                    // gets no identity line. Deny rules
                    // render no identity.
                    if let Some(ports) = ip_proto_port
                        .get("ports")
                        .and_then(Value::as_str)
                        .and_then(port_range)
                    {
                        let protocols: Vec<&str> = match ip_proto_port.get("protocols") {
                            Some(Value::Array(items)) if !items.is_empty() => items
                                .iter()
                                .filter_map(Value::as_str)
                                .filter_map(|name| {
                                    match name.trim().to_ascii_lowercase().as_str() {
                                        "tcp" => Some("tcp"),
                                        "udp" => Some("udp"),
                                        _ => None,
                                    }
                                })
                                .collect(),
                            _ => vec!["tcp", "udp"],
                        };
                        if !protocols.is_empty() {
                            for target in &targets {
                                let vpp_name =
                                    self.vpp_name_for(names, target, "add-firewall-policy")?;
                                for protocol in &protocols {
                                    for port in ports.0..=ports.1 {
                                        let line = format!(
                                            "nat44 identity-mapping {vpp_name} {protocol} {port}"
                                        );
                                        if !self.vpp_api.contains(&line) {
                                            self.vpp_api.push(line);
                                        }
                                    }
                                }
                            }
                            self.nat_feature(names)?;
                        }
                    }
                }
            }
        }
        // The deny-all tail and the single acl-apply
        // render with the chain in the caller (F85).
        for target in &targets {
            let vpp_name = self.vpp_name_for(names, target, "add-firewall-policy")?;
            match chains.iter_mut().find(|(dev, _, _)| dev == target) {
                Some((_, _, chain)) => chain.extend(entries.iter().cloned()),
                None => chains.push((target.clone(), vpp_name, entries.clone())),
            }
        }
        Ok(())
    }

    /// Ensures the plan's nftables table exists (once).
    fn ensure_nft_table(&mut self) {
        if !self.nft_table_done {
            self.nft_table_done = true;
            self.host_commands
                .push("nft add table ip reflexion".to_string());
        }
    }

    /// Ensures the nftables NAT chains exist (once).
    fn ensure_nft_nat(&mut self) {
        self.ensure_nft_table();
        if !self.nft_nat_done {
            self.nft_nat_done = true;
            self.host_commands.push(
                "nft add chain ip reflexion prerouting { type nat hook prerouting priority -100 ; }"
                    .to_string(),
            );
            self.host_commands.push(
                "nft add chain ip reflexion postrouting { type nat hook postrouting priority 100 ; }"
                    .to_string(),
            );
        }
    }

    /// Ensures the nftables filter chains exist (once),
    /// with the established-traffic accepts the original
    /// ACLs' statefulness implies.
    fn ensure_nft_filter(&mut self) {
        self.ensure_nft_table();
        if !self.nft_filter_done {
            self.nft_filter_done = true;
            self.host_commands.push(
                "nft add chain ip reflexion forward { type filter hook forward priority 0 ; }"
                    .to_string(),
            );
            self.host_commands.push(
                "nft add chain ip reflexion input { type filter hook input priority 0 ; }"
                    .to_string(),
            );
            self.host_commands.push(
                "nft add rule ip reflexion forward ct state established,related accept".to_string(),
            );
            self.host_commands.push(
                "nft add rule ip reflexion input ct state established,related accept".to_string(),
            );
        }
    }

    /// `add-lan-nat-policy`: the 1:1 prefix translations
    /// of the LAN NAT policy, in the original's saved
    /// shape on every data plane (F30). One rule is a
    /// source pair `{interface, match, action}` — the
    /// ingress (LAN) interface, the inside prefix and
    /// the mapped prefix — plus an optional destination
    /// pair `{match, action}`: an additional DNAT on
    /// the forward path (the original agent's
    /// `fwtranslate_add_lan_nat_policy`: the forward
    /// match is source AND destination, the return
    /// match is the mapped prefix with its source
    /// pinned to the destination action when a
    /// destination pair exists, wildcard otherwise).
    /// The return/inbound translation is always derived
    /// from the source pair; it is never stored. The
    /// kernel-workaround shape tranche 8 had to store
    /// for the old kernel renderer (source interface =
    /// the WAN egress, destination = the exact inverse
    /// of the source pair) is migrated on read by
    /// `lan_nat_entries`, so one saved rule serves the
    /// VPP, kernel and cradle planes alike.
    ///
    /// On VPP planes a dedicated loopback
    /// (169.254.0.1/32, the original's address) anchors
    /// the translations; the match/action pairs
    /// themselves are API-level (match ACLs bound to
    /// NAT actions on that loopback) and are emitted as
    /// `lan-nat` lines.
    ///
    /// The mapped (source action) prefixes are also
    /// advertised, as the original agent advertises them
    /// (F27: the plan note claimed this for a long time
    /// with no implementation behind it, and return
    /// traffic died for want of a route): a VPP FIB
    /// receive route per prefix
    /// (`ip route add <prefix> via rx-ip4 <loopback>`,
    /// the CLI form of the original's `ip_route_add_del`
    /// INTERFACE_RX path — probe-verified on the pinned
    /// VPP: the packet re-enters ip4-input on the
    /// loopback, the return match fires, and no static
    /// neighbor or glean adjacency is involved), plus,
    /// on the FRR plane, a static route with the prefix
    /// in the `flexiwan-redist-lan-nat-acl` access-list,
    /// so the routing protocols redistribute it (the
    /// route-map and the OSPF/BGP redistribution lines
    /// are rendered in `finish` / `add_routing_bgp`).
    /// The static points at a dedicated host dummy
    /// device (`ip route <prefix> fw-lannat0`), not at
    /// the original's `Null0` (F33): the original had
    /// no linux-cp, so its kernel blackhole never
    /// reached the VPP FIB, but here linux-cp syncs a
    /// blackhole route in as a FIB drop path that
    /// overrides the receive route (tranche 9 P6-06b:
    /// both directions 100% loss). A route whose
    /// device has no linux-cp pair gives linux-cp
    /// nothing to sync through, so the FRR RIB carries
    /// the prefix for redistribution while the VPP
    /// receive route stays the only FIB path; the
    /// dummy is created by host commands, which run
    /// before the FRR section, and retracted after the
    /// FRR negation. Only the source action prefixes
    /// are advertised, exactly as the original collects
    /// its SNAT prefixes; the destination half needs no
    /// route (its match is translated before lookup).
    /// zebra-rs has no equivalent static form in this
    /// rendering, so on that plane the VPP route stands
    /// alone and the missing advertisement is noted,
    /// never silent.
    ///
    /// Inbound initiation to a mapped address also has
    /// to survive the WAN's NAT44 out2in feature, which
    /// drops it as untranslated before the FIB lookup
    /// ever reaches the receive route (F33, the F24
    /// shape): `finish` emits an address-only NAT44
    /// identity mapping per mapped address whenever a
    /// WAN carries the out feature, paired with a
    /// per-address /32 rx-ip4 route on this loopback
    /// so the identity's own nat-low local receive
    /// entry cannot capture the return traffic (F91).
    fn add_lan_nat_policy(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let rules = params
            .get("nat44-1to1")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                EdgeError::Invalid("add-lan-nat-policy without nat44-1to1 rules".into())
            })?;
        if rules.is_empty() {
            return Ok(());
        }
        let entries = self.lan_nat_entries(rules)?;
        if !self.dataplane.uses_vpp() {
            return self.add_lan_nat_policy_kernel(&entries);
        }
        if !self.lan_nat_loopback_done {
            self.lan_nat_loopback_done = true;
            let idx = self.loop_seq;
            self.loop_seq += 1;
            let name = format!("loop{idx}");
            self.vpp_cli
                .push(format!("create loopback interface instance {idx}"));
            self.vpp_cli
                .push(format!("set interface ip address {name} 169.254.0.1/32"));
            self.vpp_cli.push(format!("set interface state {name} up"));
            self.lan_nat_loopback_name = Some(name);
            if self.plane == ControlPlane::ZebraRs {
                self.notes.push(
                    "add-lan-nat-policy: the mapped prefixes are routed into the VPP FIB via the LAN NAT loopback, but zebra-rs has no dummy-device static form in this rendering, so they are not advertised to routing peers on this plane"
                        .to_string(),
                );
            }
        }
        let loopback = self
            .lan_nat_loopback_name
            .clone()
            .expect("the loopback was just created or already existed");
        for entry in &entries {
            let dev_id = entry.interface.as_deref().ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "add-lan-nat-policy: rule {} -> {} carries no LAN interface and none could be inferred uniquely; re-save it in the canonical shape (source.interface = the LAN devId, no inverse destination pair) for the VPP data plane",
                    entry.src_match, entry.src_action
                ))
            })?;
            let vpp_name = self.vpp_name_for(names, dev_id, "add-lan-nat-policy")?;
            self.vpp_api.push(format!(
                "lan-nat 1to1 src match {} action {} interface {vpp_name}",
                entry.src_match, entry.src_action
            ));
            if !self
                .lan_nat_prefixes
                .iter()
                .any(|seen| seen == &entry.src_action)
            {
                self.lan_nat_prefixes.push(entry.src_action.clone());
                self.vpp_cli.push(format!(
                    "ip route add {} via rx-ip4 {loopback}",
                    entry.src_action
                ));
                if self.plane == ControlPlane::Frr {
                    if !self.lan_nat_dummy_done {
                        self.lan_nat_dummy_done = true;
                        self.host_commands
                            .push(format!("ip link add {LAN_NAT_DUMMY} type dummy"));
                        self.host_commands
                            .push(format!("ip link set dev {LAN_NAT_DUMMY} up"));
                    }
                    self.frr_routes.push(StaticRoute {
                        prefix: entry.src_action.clone(),
                        via: String::new(),
                        host: Some(LAN_NAT_DUMMY.to_string()),
                        tunnel_ref: None,
                        remove: false,
                        metric: 0,
                        dev_id: None,
                        monitor_id: None,
                        monitored: false,
                    });
                }
            }
            if let Some((dst_match, dst_action)) = &entry.dst {
                self.vpp_api.push(format!(
                    "lan-nat 1to1 dst match {dst_match} action {dst_action}"
                ));
            }
        }
        Ok(())
    }

    /// Normalises `nat44-1to1` rules to the canonical
    /// shape (F30; see `add_lan_nat_policy`). The
    /// original shape passes through: source
    /// `{interface, match, action}` with an optional
    /// destination `{match, action}` (absent, null or
    /// an empty object all mean no destination pair —
    /// the original backend omits it, tranche 8's
    /// driver stored `{}` because syncgen then required
    /// the key). The kernel-workaround shape is
    /// recognised and migrated: a destination pair that
    /// is the exact inverse of the source pair while
    /// the source interface is not a known LAN
    /// interface (the tranche-8 driver stored the WAN
    /// egress there), or a destination-less rule whose
    /// source interface is a known WAN interface (the
    /// SNAT-only form of the same workaround). The
    /// migrated rule drops the inverse destination
    /// (the return translation is derived) and takes
    /// the set's single LAN interface as its ingress
    /// when there is exactly one; with zero or several
    /// LAN interfaces the ingress stays unknown (the
    /// kernel-family rendering does not need it, the
    /// VPP rendering refuses by name) and the migration
    /// is noted either way, never silent. A rule whose
    /// source interface is a known LAN interface is
    /// always read in the original semantics, even
    /// when its destination pair is the source pair's
    /// inverse, so no VPP-plane meaning changes. A
    /// missing source interface likewise infers the
    /// single LAN interface. An incomplete source pair
    /// or half a destination pair is an error, as on
    /// the original agent (which indexes both).
    fn lan_nat_entries(&mut self, rules: &[Value]) -> Result<Vec<LanNatEntry>, EdgeError> {
        let single_lan = {
            let lans: Vec<&str> = self
                .ifaces
                .iter()
                .filter(|iface| iface.iface_type == "LAN")
                .map(|iface| iface.dev_id.as_str())
                .collect();
            match lans.as_slice() {
                [only] => Some((*only).to_string()),
                _ => None,
            }
        };
        let mut entries = Vec::new();
        for rule in rules {
            let source = rule.get("source").ok_or_else(|| {
                EdgeError::Invalid("add-lan-nat-policy: rule without a source half".into())
            })?;
            let src_match = str_field(source, "match")
                .map_err(|_| {
                    EdgeError::Invalid(
                        "add-lan-nat-policy: source half without a match prefix".into(),
                    )
                })?
                .to_string();
            let src_action = str_field(source, "action")
                .map_err(|_| {
                    EdgeError::Invalid(
                        "add-lan-nat-policy: source half without an action prefix".into(),
                    )
                })?
                .to_string();
            let mut interface = source
                .get("interface")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            let dst = match rule.get("destination") {
                None | Some(Value::Null) => None,
                Some(destination) => {
                    let dst_match = destination
                        .get("match")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty());
                    let dst_action = destination
                        .get("action")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty());
                    match (dst_match, dst_action) {
                        (None, None) => None,
                        (Some(m), Some(a)) => Some((m.to_string(), a.to_string())),
                        _ => {
                            return Err(EdgeError::Invalid(
                                "add-lan-nat-policy: rule with only half a destination pair".into(),
                            ))
                        }
                    }
                }
            };
            let iface_type = interface.as_deref().and_then(|dev_id| {
                self.ifaces
                    .iter()
                    .find(|iface| iface.dev_id == dev_id)
                    .map(|iface| iface.iface_type.as_str())
            });
            let inverse_destination = dst.as_ref().is_some_and(|(dst_match, dst_action)| {
                lan_nat_prefix_eq(dst_match, &src_action)
                    && lan_nat_prefix_eq(dst_action, &src_match)
            });
            let kernel_workaround = iface_type != Some("LAN")
                && (inverse_destination || (dst.is_none() && iface_type == Some("WAN")));
            let dst = if kernel_workaround {
                self.notes.push(format!(
                    "add-lan-nat-policy: rule {src_match} -> {src_action} is stored in the pre-F30 kernel-workaround shape (source.interface is the egress, destination is the inverse pair); it is migrated on read to the canonical shape{} — re-save it with source.interface set to the LAN devId and no inverse destination pair",
                    match &single_lan {
                        Some(lan) => format!(", ingress inferred as the set's single LAN interface {lan}"),
                        None => ", with no LAN interface inferred (the set does not carry exactly one)".to_string(),
                    }
                ));
                interface = single_lan.clone();
                None
            } else {
                if interface.is_none() {
                    if let Some(lan) = &single_lan {
                        self.notes.push(format!(
                            "add-lan-nat-policy: rule {src_match} -> {src_action} carries no source.interface; the set's single LAN interface {lan} is inferred as its ingress"
                        ));
                        interface = Some(lan.clone());
                    }
                }
                dst
            };
            entries.push(LanNatEntry {
                interface,
                src_match,
                src_action,
                dst,
            });
        }
        Ok(entries)
    }

    /// `add-lan-nat-policy` on a kernel-family data
    /// plane (kernel, and cradle by the disclosed
    /// nftables fallback): the canonical rule rendered
    /// as nftables NAT, deriving the return translation
    /// from the source pair exactly as the VPP plugin's
    /// return match does (F30 — the old rendering used
    /// `source.interface` as the postrouting `oifname`,
    /// so a canonical rule's SNAT was bound to the LAN
    /// egress and never matched, and inbound initiation
    /// needed the stored inverse destination pair).
    ///
    /// Per rule: postrouting SNAT of the inside prefix
    /// to the mapped prefix (no `oifname`: the VPP
    /// match is on LAN ingress, whatever the egress;
    /// the rule precedes the general masquerade, which
    /// `finish` appends after the policy rules), and
    /// prerouting DNAT of the mapped prefix back to the
    /// inside prefix, which is what makes
    /// inbound-initiated traffic work. With a
    /// destination pair the forward match also requires
    /// the destination: prerouting DNAT on the ingress
    /// interface (`iifname`, available in prerouting)
    /// from the destination match to its action, the
    /// SNAT then keyed on the translated destination,
    /// and the return pair pinned to the destination
    /// action as its source, mirroring the plugin's
    /// return match and return action.
    fn add_lan_nat_policy_kernel(&mut self, entries: &[LanNatEntry]) -> Result<(), EdgeError> {
        if self.dataplane == DataPlane::Cradle {
            self.notes.push(format!(
                "add-lan-nat-policy: cradle data plane: the {} 1:1 rule(s) render into the host nftables table and routed IPv4 punts to the kernel stack to traverse it (F76 bridge: tranche 35 no translation either direction; tranche 36 proved LAN-NAT both ways under the punt); product code is live-unproven until re-verification, so LAN-NAT shapes remain fail-closed refused and this note is not a translation claim; cradle's NAT is not used (immature for router use — phase5-dataplane-comparison.md)",
                entries.len()
            ));
        }
        for entry in entries {
            self.ensure_nft_nat();
            match &entry.dst {
                None => {
                    self.host_commands.push(format!(
                        "nft add rule ip reflexion postrouting ip saddr {} snat to {}",
                        entry.src_match, entry.src_action
                    ));
                    self.host_commands.push(format!(
                        "nft add rule ip reflexion prerouting ip daddr {} dnat to {}",
                        entry.src_action, entry.src_match
                    ));
                }
                Some((dst_match, dst_action)) => {
                    let dev_id = entry.interface.as_deref().ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-lan-nat-policy: rule {} -> {} carries a destination pair but no ingress interface; the kernel-family forward DNAT binds to it by iifname",
                            entry.src_match, entry.src_action
                        ))
                    })?;
                    let name = self.host_name_for(dev_id)?;
                    self.host_commands.push(format!(
                        "nft add rule ip reflexion prerouting iifname \"{name}\" ip saddr {} ip daddr {dst_match} dnat to {dst_action}",
                        entry.src_match
                    ));
                    self.host_commands.push(format!(
                        "nft add rule ip reflexion postrouting ip saddr {} ip daddr {dst_action} snat to {}",
                        entry.src_match, entry.src_action
                    ));
                    self.host_commands.push(format!(
                        "nft add rule ip reflexion prerouting ip saddr {dst_action} ip daddr {} dnat to {}",
                        entry.src_action, entry.src_match
                    ));
                    self.host_commands.push(format!(
                        "nft add rule ip reflexion postrouting ip saddr {dst_action} ip daddr {} snat to {dst_match}",
                        entry.src_match
                    ));
                }
            }
        }
        Ok(())
    }

    /// `add-application`: the set's application
    /// identifications (ED-11, design 12.6). The verb
    /// replaces the stored set wholesale — that is the
    /// wire update path: the backend re-sends the
    /// organisation's full list on every change, and
    /// the original's router API simulates a remove of
    /// the stored set in front of every add (an
    /// identification's rules change without any
    /// re-creation verb). The identifications are only
    /// collected here; the classification rendering is
    /// deferred to `finish`, where the QoS state the
    /// DSCP derivation reads (traffic map, queue
    /// rewrites) is complete regardless of verb order.
    fn add_application(&mut self, params: &Value) -> Result<(), EdgeError> {
        let apps = params
            .get("applications")
            .and_then(Value::as_array)
            .ok_or_else(|| EdgeError::Invalid("add-application without applications".into()))?;
        let mut parsed = Vec::new();
        let mut fqdn_rules = 0usize;
        for app in apps {
            let id = str_field(app, "id")?;
            let service_class = app
                .get("serviceClass")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let importance = app
                .get("importance")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut rules = Vec::new();
            for rule in app
                .get("rules")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                match parse_app_rule(&rule)? {
                    Some(rule) => rules.push(rule),
                    None => fqdn_rules += 1,
                }
            }
            parsed.push(AppIdent {
                id: id.to_string(),
                service_class,
                importance,
                rules,
            });
        }
        if fqdn_rules > 0 {
            self.notes.push(format!(
                "add-application: {fqdn_rules} FQDN rule(s) are not rendered — reflexion has no FQDN resolver subsystem (the original resolves them agent-side and feeds the resolved addresses back as IP rules); IP rules are unaffected"
            ));
        }
        self.applications = parsed;
        Ok(())
    }

    /// The DSCP an application's traffic is marked
    /// with (ED-11): derived through the QoS tables
    /// exactly as the egress map derives its slots —
    /// (service class, importance) → the traffic map's
    /// queue (the default queue when the map has no
    /// entry) → that queue's DSCP rewrite (CS0 when the
    /// queue carries none). `None` when the class or
    /// importance name is outside the known vocabulary:
    /// the backend's schema leaves `serviceClass` a
    /// free string, and an unknown name is a counted
    /// degradation at the render site, never a guess.
    fn app_dscp(&self, app: &AppIdent) -> Option<u8> {
        crate::vppgen::qos_service_class_id(&app.service_class).ok()?;
        crate::vppgen::qos_importance_id(&app.importance).ok()?;
        let queue = self
            .qos_traffic_map
            .get(&(app.service_class.clone(), app.importance.clone()))
            .map(String::as_str)
            .unwrap_or("bestEffortQueue");
        match self.qos_queue_dscp.get(queue) {
            Some(tag) => Some(crate::vppgen::qos_dscp_value(tag).unwrap_or(0)),
            None => Some(0),
        }
    }

    /// Renders the set's application identification
    /// (ED-11, design 12.6) and settles the deferred
    /// QoS degradation notes (patches 47/60) whose
    /// counted pieces this classification feeds.
    /// Called at the top of `finish`, with the whole
    /// request set known.
    fn render_application_identification(&mut self) {
        if self.dataplane.uses_vpp() {
            self.render_appid_vpp();
        } else {
            self.render_appid_kernel();
        }
    }

    /// The VPP form (design 12.6): `appid` plan lines
    /// for the real target's section-level convergence
    /// — the applications with their derived DSCP, one
    /// rule line per (rule, protocol) in destination
    /// and source form, and an attach line per LAN/WAN
    /// interface.
    fn render_appid_vpp(&mut self) {
        // Collected first (the derivation reads the
        // translator state), applied after.
        let mut lines: Vec<String> = Vec::new();
        let mut unmarkable = 0usize;
        for app in &self.applications {
            let Some(dscp) = self.app_dscp(app) else {
                unmarkable += app.rules.len();
                continue;
            };
            if app.rules.is_empty() {
                continue;
            }
            lines.push(format!(
                "appid app {} class {} importance {} dscp {}",
                app.id, app.service_class, app.importance, dscp
            ));
            for rule in &app.rules {
                for form in ["dst", "src"] {
                    lines.extend(appid_rule_lines(&app.id, rule, form));
                }
            }
        }
        let rendered = !lines.is_empty();
        if rendered {
            for iface in &self.ifaces {
                if iface.kernel_owned {
                    continue;
                }
                if iface.iface_type == "LAN" || iface.iface_type == "WAN" {
                    lines.push(format!("appid attach {}", iface.resolved_name));
                }
            }
            // The original attaches classification on
            // every interface, tunnel interfaces
            // included (where decapsulated inner
            // traffic is visible); reflexion attaches
            // on the LAN/WAN interfaces only, so inner
            // traffic arriving encapsulated on a WAN is
            // not classified. Counted, not silent.
            if !self.tunnels.is_empty() {
                self.notes.push(format!(
                    "add-application: classification is not attached on {} tunnel interface(s) — it attaches on the LAN/WAN interfaces, where outbound inner traffic is visible before encapsulation; inbound tunnelled traffic is classified only after decapsulation on the original, which reflexion does not render (ED-11, design 12.6)",
                    self.tunnels.len()
                ));
            }
        }
        self.vpp_api.extend(lines);
        if unmarkable > 0 {
            self.notes.push(format!(
                "add-application: {unmarkable} rule(s) are not rendered — their application's serviceClass/importance is outside the known vocabulary, so no DSCP can be derived for them (the backend's schema leaves serviceClass a free string)"
            ));
        }
        // The deferred patch-47 QoS note: the outbound
        // scheduling parameters stay unapplied (no
        // upstream egress scheduler); the classification
        // policer's attach is settled by whether this
        // set rendered classification for it to feed on.
        // On the ED-18a hybrid plane (step 3) scheduling
        // rows bound to an af-packet WAN interface were
        // rendered as a tc HTB tree and are not counted
        // here at all; only rows bound to a
        // non-af-packet interface (or shadowed by an
        // earlier policy's tree) remain in the count,
        // and the note says exactly that instead of
        // claiming the whole policy degraded.
        if self.qos_vpp_scheduling_dropped > 0 || self.qos_vpp_attach_pending > 0 {
            let attach_clause = if rendered {
                format!(
                    "the {} classification-policer attachment(s) are applied in per-(service class, importance) form through the upstream classify plugin (ED-11, design 12.6) — per-importance threshold policers at the policy's percents replace the fork's single shared 2R3C classification policer, whose colour accounting across importances is not reproduced",
                    self.qos_vpp_attach_pending
                )
            } else {
                format!(
                    "{} classification-policer attachment(s) are not applied — the attach belongs to the fork's classifier-ACL chain, which has no upstream namesake, and this set renders no application classification for it (ED-11, design 12.6)",
                    self.qos_vpp_attach_pending
                )
            };
            if self.dataplane == DataPlane::VppDpdkAfPacketWan {
                if self.qos_vpp_scheduling_dropped > 0 {
                    self.notes.push(format!(
                        "add-qos-policy: QoS scheduling is applied as tc HTB trees on the af-packet WAN interfaces (ED-18a), but {} outbound scheduling parameter(s) (limit-percent/weight) bound to non-af-packet interfaces are not applied — upstream VPP has no egress scheduler, policers enforce caps only — and {attach_clause}",
                        self.qos_vpp_scheduling_dropped
                    ));
                } else if !rendered && self.qos_vpp_attach_pending > 0 {
                    // Scheduling applied; only the
                    // classification attach is missing.
                    // No scheduling-degradation claim.
                    self.notes.push(format!(
                        "add-qos-policy: QoS classification, DSCP marking, inbound policing and tc HTB egress scheduling on the af-packet WAN interfaces are programmed (ED-18a), but {attach_clause}"
                    ));
                }
            } else {
                self.notes.push(format!(
                    "add-qos-policy: QoS is applied in degraded form on the VPP data plane (design 11.8): classification, DSCP marking and inbound policing are programmed, but {} outbound scheduling parameter(s) (limit-percent/weight) are not applied — upstream VPP has no egress scheduler, policers enforce caps only — and {attach_clause}",
                    self.qos_vpp_scheduling_dropped
                ));
            }
        }
    }

    /// The kernel-family form (design 12.6): nftables
    /// rules in a dedicated `classify` chain of the
    /// managed table (forward hook, priority -10 —
    /// ahead of the filter chain, so marking lands
    /// before the firewall's verdicts and before the
    /// egress tc tree that keys on DSCP), plus the
    /// per-importance colour ladder on each QoS policy
    /// interface. Cradle renders the same host form
    /// (its verb wiring is hybrid, design 12.4).
    fn render_appid_kernel(&mut self) {
        // Collected first (the derivation reads the
        // translator state), applied after.
        let mut rule_lines: Vec<String> = Vec::new();
        let mut unmarkable = 0usize;
        let mut port_skipped = 0usize;
        for app in &self.applications {
            let Some(dscp) = self.app_dscp(app) else {
                unmarkable += app.rules.len();
                continue;
            };
            let importance_id = crate::vppgen::qos_importance_id(&app.importance)
                .expect("derivable DSCP implies a known importance");
            for rule in &app.rules {
                let (lines, skipped) = appid_nft_lines(rule, dscp, importance_id);
                port_skipped += skipped;
                rule_lines.extend(lines);
            }
        }
        let rendered = !rule_lines.is_empty();
        if rendered {
            self.ensure_nft_classify();
            self.host_commands.extend(rule_lines);
        }
        let mut ladder: Vec<String> = Vec::new();
        if port_skipped > 0 {
            self.notes.push(format!(
                "add-application: {port_skipped} rule rendering(s) are not generated on the {} data plane — their ports ride a protocol other than TCP/UDP, which nftables cannot port-match; the rules are not widened to match without the ports",
                self.dataplane.as_str()
            ));
        }
        if rendered {
            // The colour ladder (design 12.6): one
            // shared pair of rate counters per policy
            // interface over its classified traffic,
            // then the importance-keyed drops — the
            // kernel form of the original's
            // classification policer, now with its
            // consumer (this classification).
            for (ifname, rx_kbps, _high, medium, low) in self.qos_kernel_policies.clone() {
                // F76 sub-mechanism: on cradle the
                // classify hook also sees IN=fwd, so the
                // ladder keys on the conntrack ingress
                // tag, not the physical iifname (the
                // tranche-36 reverse-policer shape).
                let ingress = self.nft_ingress_match(&ifname);
                let low_rate = rx_kbps * 125 * low / 100;
                let medium_rate = rx_kbps * 125 * medium / 100;
                ladder.push(format!(
                    "nft add rule ip reflexion classify {ingress} meta mark & 0x100 == 0x100 limit rate over {low_rate} bytes/second burst {} bytes meta mark set meta mark | 0x200",
                    crate::vppgen::policer_burst_size(low_rate)
                ));
                ladder.push(format!(
                    "nft add rule ip reflexion classify {ingress} meta mark & 0x100 == 0x100 limit rate over {medium_rate} bytes/second burst {} bytes meta mark set meta mark | 0x400",
                    crate::vppgen::policer_burst_size(medium_rate)
                ));
                ladder.push(format!(
                    "nft add rule ip reflexion classify {ingress} meta mark & 0x303 == 0x300 drop"
                ));
                ladder.push(format!(
                    "nft add rule ip reflexion classify {ingress} meta mark & 0x503 == 0x501 drop"
                ));
            }
            self.host_commands.extend(ladder);
        }
        if unmarkable > 0 {
            self.notes.push(format!(
                "add-application: {unmarkable} rule(s) are not rendered — their application's serviceClass/importance is outside the known vocabulary, so no DSCP can be derived for them (the backend's schema leaves serviceClass a free string)"
            ));
        }
        // The deferred patch-60 notes. The traffic map
        // is consumed by the derivation whenever the
        // set carries applications; with none, its
        // entries still have no consumer.
        if self.qos_map_kernel_entries > 0 && self.applications.is_empty() {
            self.notes.push(format!(
                "add-qos-traffic-map: {} traffic-map entries are not generated on the {} data plane — the (service class, importance) keys are traffic-identification metadata whose only consumer is application classification (ED-11, design 12.6), and this set carries no application identification; classification on this data plane keys on the packet's DSCP (design 12.3)",
                self.qos_map_kernel_entries,
                self.dataplane.as_str()
            ));
        }
        if self.qos_kernel_classification_dropped > 0 && !rendered {
            self.notes.push(format!(
                "add-qos-policy: QoS is applied on the {} data plane as tc HTB trees, DSCP classification/marking and ingress policing (design 12.3), but {} classification policer(s) (the per-importance high/medium/low thresholds) are not applied — the thresholds act on classified traffic and this set renders no application classification for them (ED-11, design 12.6); the applied ingress policing is the interface cap at the full RX rate",
                self.dataplane.as_str(),
                self.qos_kernel_classification_dropped
            ));
        }
    }

    /// Ensures the nftables classification chain
    /// The ingress match for a forward/input/classify
    /// nft rule naming `name`: the physical `iifname`
    /// on the kernel plane, and on cradle a conntrack
    /// ingress tag (F76 sub-mechanism, tranche 36:
    /// under the fwd VRF those hooks see IN=fwd, so a
    /// physical-iifname rule never matches — the deny
    /// rule's counter stayed 0 while traffic passed;
    /// prerouting still sees the physical name, as the
    /// LAN-NAT DNAT leg proved, so the tag is set
    /// there at mangle priority, after conntrack
    /// creation and before NAT). The tag survives the
    /// classify chain's meta-mark overwrite because it
    /// lives in the conntrack mark, not the packet
    /// mark. Each direction re-tags on ingress, so a
    /// rule matches the direction it names; replies
    /// ride the established accept. Prerouting and
    /// postrouting rules keep iifname/oifname: those
    /// hooks measured physical names in tranche 36.
    fn nft_ingress_match(&mut self, name: &str) -> String {
        if self.dataplane != DataPlane::Cradle {
            return format!("iifname \"{name}\"");
        }
        if let Some((_, tag)) = self
            .nft_ingress_tags
            .iter()
            .find(|(tagged, _)| tagged == name)
        {
            return format!("ct mark {tag}");
        }
        self.ensure_nft_table();
        if !self.nft_ingress_done {
            self.nft_ingress_done = true;
            self.host_commands.push(
                "nft add chain ip reflexion ingress { type filter hook prerouting priority -150 ; }"
                    .to_string(),
            );
        }
        let tag = 0xf000_0000u32 | (self.nft_ingress_tags.len() as u32 + 1);
        self.nft_ingress_tags.push((name.to_string(), tag));
        self.host_commands.push(format!(
            "nft add rule ip reflexion ingress iifname \"{name}\" ct mark set {tag}"
        ));
        format!("ct mark {tag}")
    }

    /// exists (once): a filter chain on the forward
    /// hook at priority -10, ahead of the filter
    /// chains (priority 0), holding only
    /// classification, marking and ladder rules — no
    /// policy verdicts, so unclassified traffic falls
    /// through to the filter chain unchanged.
    fn ensure_nft_classify(&mut self) {
        self.ensure_nft_table();
        if !self.nft_classify_done {
            self.nft_classify_done = true;
            self.host_commands.push(
                "nft add chain ip reflexion classify { type filter hook forward priority -10 ; }"
                    .to_string(),
            );
        }
    }

    /// `add-qos-traffic-map`: the (service class,
    /// importance) → queue table the classifier consults.
    /// Pure data; emitted in a fixed order.
    fn add_qos_traffic_map(&mut self, params: &Value) {
        let Some(map) = params.as_object() else {
            return;
        };
        let mut classes: Vec<&String> = map.keys().collect();
        classes.sort();
        for class in classes {
            for importance in ["low", "medium", "high"] {
                if let Some(queue) = map[class]
                    .get(importance)
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    self.qos_traffic_map
                        .insert((class.clone(), importance.to_string()), queue.to_string());
                    self.vpp_api
                        .push(format!("qos traffic-map {class} {importance} {queue}"));
                }
            }
        }
    }

    /// `add-qos-policy`: per policy and WAN interface,
    /// the inbound policer thresholds and the outbound
    /// scheduling queues. The plan carries the policer
    /// rates' basis with it: `rx-kbps` is the
    /// interface's configured RX bandwidth (the
    /// management config's `bandwidthMbps`, converted
    /// to kbps; the original's 100 Mbps default when
    /// the interface carries none), from which the
    /// applier derives the policer rates exactly as
    /// the original derives them from its stored
    /// interface params. The outbound scheduling has
    /// no upstream counterpart (design 11.8): the
    /// lines still carry it, the applier applies the
    /// queues' DSCP rewrites and drops the scheduling
    /// parameters; the drop is counted here and noted
    /// in `finish` (where ED-11 settles the
    /// classification-policer attach counted alongside
    /// it) — never silent.
    ///
    /// On the ED-18a hybrid plane (step 3, design
    /// section 3.4) a policy bound to an af-packet WAN
    /// interface — a `dev_id` the target resolved to a
    /// listed physical netdev — additionally renders
    /// patch 60's HTB tree as host commands on that
    /// physical name, keyed on the DSCP the VPP qos
    /// egress map writes: no tc `pedit` assertion (a
    /// second assertion would mask a broken VPP
    /// marking path) and no tc ingress qdisc (inbound
    /// policing stays in VPP, decision D3). Those
    /// scheduling rows are applied, so they are not
    /// counted as dropped; rows bound to a
    /// non-af-packet interface keep the counted
    /// degradation above. One HTB root exists per
    /// physical interface, as on the kernel planes:
    /// the first policy to name it owns its tree and a
    /// later policy's rows for it are counted, not
    /// merged. An unknown DSCP tag on a rendered
    /// interface is a translation error, as on the
    /// kernel planes, so a bad tag fails before any
    /// partial application instead of half-rendering
    /// a tree.
    fn add_qos_policy(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let policies = params
            .get("policies")
            .and_then(Value::as_array)
            .ok_or_else(|| EdgeError::Invalid("add-qos-policy without policies".into()))?;
        for policy in policies {
            let name = str_field(policy, "name")?;
            let interfaces = policy
                .get("interfaces")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let policer = policy
                .get("inbound")
                .and_then(|inbound| inbound.get("policerBandwidthLimitPercent"));
            let percent = |key: &str, default: u64| {
                qos_u64(policer.and_then(|values| values.get(key))).unwrap_or(default)
            };
            let scheduling = policy
                .get("outbound")
                .and_then(|outbound| outbound.get("scheduling"));
            for dev_id in interfaces.iter().filter_map(Value::as_str) {
                let vpp_name = self.vpp_name_for(names, dev_id, "add-qos-policy")?;
                // ED-18a step 3: the physical netdev
                // this policy's HTB tree renders on,
                // when the interface is a listed
                // af-packet WAN. `None` on every other
                // plane and for every non-af-packet
                // interface, which keeps patch 47's
                // counted degradation.
                let physical = if self.dataplane == DataPlane::VppDpdkAfPacketWan {
                    self.af_packet_physical.get(dev_id).cloned()
                } else {
                    None
                };
                let tree_owner = physical
                    .as_ref()
                    .and_then(|physical| self.qos_tc_owner.get(physical).cloned());
                let render_htb = physical.is_some() && tree_owner.is_none();
                // The configured queues, in the fixed
                // order. On a rendered interface every
                // DSCP tag is validated before any line
                // is emitted for this interface (the
                // kernel planes' discipline).
                let mut configured: Vec<QueueCfg> = Vec::new();
                let mut queue_lines: Vec<String> = Vec::new();
                for (prio, (queue, minor)) in QOS_QUEUE_CLASSES.iter().enumerate() {
                    let Some(settings) = scheduling.and_then(|queues| queues.get(queue)) else {
                        continue;
                    };
                    let dscp_tag = settings
                        .get("dscpRewrite")
                        .and_then(Value::as_str)
                        .unwrap_or("CS0");
                    self.qos_queue_dscp
                        .insert(queue.to_string(), dscp_tag.to_string());
                    let (limit, weight) = if *queue == "realtimeQueue" {
                        let limit = qos_u64(settings.get("bandwidthLimitPercent")).unwrap_or(0);
                        queue_lines.push(format!(
                            "qos policy {name} interface {vpp_name} outbound-queue {queue} limit-percent {limit} dscp-rewrite {dscp_tag}"
                        ));
                        (Some(limit), None)
                    } else {
                        let weight = qos_u64(settings.get("weight")).unwrap_or(0);
                        queue_lines.push(format!(
                            "qos policy {name} interface {vpp_name} outbound-queue {queue} weight {weight} dscp-rewrite {dscp_tag}"
                        ));
                        (None, Some(weight))
                    };
                    if render_htb {
                        let dscp = crate::vppgen::qos_dscp_value(dscp_tag).map_err(|err| {
                            EdgeError::Invalid(format!("add-qos-policy policy {name}: {err}"))
                        })?;
                        configured.push(QueueCfg {
                            queue,
                            minor: *minor,
                            prio: prio as u32,
                            dscp,
                            limit,
                            weight,
                        });
                    }
                }
                // The original's default when the
                // interface config carries no bandwidth:
                // 100 Mbps (12_500_000 B/s). The TX
                // figure rates the HTB tree on a
                // rendered interface; its defaulting is
                // disclosed the same way.
                let rx_kbps = match self.iface_rx_mbps.get(dev_id) {
                    Some(mbps) => mbps * 1000,
                    None => {
                        if render_htb && !self.iface_tx_mbps.contains_key(dev_id) {
                            self.notes.push(format!(
                                "add-qos-policy: interface {vpp_name} carries no bandwidthMbps; the original's 100 Mbps default rates its inbound policers and its HTB tree"
                            ));
                        } else {
                            self.notes.push(format!(
                                "add-qos-policy: interface {vpp_name} carries no bandwidthMbps; the original's 100 Mbps default rates its inbound policers"
                            ));
                        }
                        100_000
                    }
                };
                let tx_kbps = match self.iface_tx_mbps.get(dev_id) {
                    Some(mbps) => mbps * 1000,
                    None => {
                        if render_htb && self.iface_rx_mbps.contains_key(dev_id) {
                            self.notes.push(format!(
                                "add-qos-policy: interface {vpp_name} carries no bandwidthMbps (tx); the original's 100 Mbps default rates its HTB tree"
                            ));
                        }
                        100_000
                    }
                };
                self.vpp_api.push(format!(
                    "qos policy {name} interface {vpp_name} inbound-policer high {} medium {} low {} rx-kbps {rx_kbps}",
                    percent("high", 100),
                    percent("medium", 80),
                    percent("low", 65)
                ));
                // The classification policer's attach
                // is settled in `finish` (ED-11 decides
                // whether this set's application
                // identification gives it the upstream
                // classify-plugin form); counted here,
                // noted there.
                self.qos_vpp_attach_pending += 1;
                let queue_count = queue_lines.len();
                self.vpp_api.extend(queue_lines);
                if render_htb {
                    let physical = physical.expect("rendering implies a physical netdev");
                    if !configured.is_empty() {
                        self.render_qos_htb(name, &physical, tx_kbps, &configured, false);
                        self.qos_tc_owner.insert(physical, name.to_string());
                    }
                } else {
                    if let (Some(physical), Some(owner)) = (&physical, &tree_owner) {
                        self.notes.push(format!(
                            "add-qos-policy: policy {name} interface {physical}: not rendered — the interface already carries policy {owner}'s tc tree (one HTB root per interface)"
                        ));
                    }
                    self.qos_vpp_scheduling_dropped += queue_count;
                }
            }
        }
        Ok(())
    }

    /// `add-qos-traffic-map` on a kernel-family data
    /// plane: the map is collected into the translator
    /// state (its consumer is the application
    /// identification derivation, ED-11 — the DSCP an
    /// application's traffic is marked with comes from
    /// its (service class, importance) entry), and the
    /// entries are counted for the deferred note
    /// `finish` emits when the set carries no
    /// application identification to consume them.
    /// Kernel classification of forwarded traffic keys
    /// on the packet's DSCP (design 12.3).
    fn add_qos_traffic_map_kernel(&mut self, params: &Value) {
        let Some(map) = params.as_object() else {
            return;
        };
        for (class, by_importance) in map {
            for importance in ["low", "medium", "high"] {
                if let Some(queue) = by_importance
                    .get(importance)
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    self.qos_traffic_map
                        .insert((class.clone(), importance.to_string()), queue.to_string());
                    self.qos_map_kernel_entries += 1;
                }
            }
        }
    }

    /// `add-qos-policy` on a kernel-family data plane
    /// (ED-07, design 12.3): the policy is rendered as
    /// host `tc` commands — an egress HTB tree per WAN
    /// interface (the designated equivalent of the
    /// original's HQoS hierarchy for the non-VPP+DPDK
    /// planes), DSCP classification filters with pedit
    /// marking, and an ingress policer capping the
    /// interface at its RX bandwidth. The
    /// classification policer's per-importance
    /// thresholds are recorded for the ED-11 colour
    /// ladder (design 12.6) and counted for the
    /// deferred note `finish` emits when the set
    /// renders no application classification for them.
    /// Unknown DSCP tags are a translation error (the
    /// VPP form raises them at the applier instead; the
    /// tag table is the original's,
    /// `vppgen::qos_dscp_value`).
    fn add_qos_policy_kernel(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let policies = params
            .get("policies")
            .and_then(Value::as_array)
            .ok_or_else(|| EdgeError::Invalid("add-qos-policy without policies".into()))?;
        if self.dataplane == DataPlane::Cradle && !policies.is_empty() {
            // F79 (tranche 35): the HTB caps are effective
            // on cradle, but DSCP marking does not reach
            // the wire and the reverse policer does not
            // distinguish -- disclosed-acceptance frame
            // (maintainer decision 2026-12-27), not parity.
            self.notes.push(
                "add-qos-policy: cradle data plane: tc HTB caps are effective (F79, tranche 35); under the F76 routed-IPv4 punt DSCP marking reached the wire in tranche 36, but the reverse (inbound) policer still did not distinguish classes — the classify ladder now keys on the conntrack ingress tag instead of the fwd-VRF-blind iifname, live-unproven until re-verification; a disclosed limitation, not kernel parity"
                    .to_string(),
            );
        }
        for policy in policies {
            let name = str_field(policy, "name")?;
            let interfaces = policy
                .get("interfaces")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let scheduling = policy
                .get("outbound")
                .and_then(|outbound| outbound.get("scheduling"));
            for dev_id in interfaces.iter().filter_map(Value::as_str) {
                let ifname = self.vpp_name_for(names, dev_id, "add-qos-policy")?;
                // One HTB root exists per interface: the
                // first policy to name the interface owns
                // its tree; a later policy's rendering
                // for the same interface is counted, not
                // merged (the backend assigns one QoS
                // policy per device; nothing in the
                // policy model composes two).
                if let Some(owner) = self.qos_tc_owner.get(&ifname) {
                    self.notes.push(format!(
                        "add-qos-policy: policy {name} interface {ifname}: not rendered — the interface already carries policy {owner}'s tc tree (one HTB root per interface)"
                    ));
                    continue;
                }
                // The bandwidth bases, with the
                // original's 100 Mbps default when the
                // interface carries no `bandwidthMbps`
                // (the same defaulting the VPP form
                // discloses for its policers).
                let mut defaulted: Vec<&str> = Vec::new();
                let rx_kbps = match self.iface_rx_mbps.get(dev_id) {
                    Some(mbps) => mbps * 1000,
                    None => {
                        defaulted.push("rx");
                        100_000
                    }
                };
                let tx_kbps = match self.iface_tx_mbps.get(dev_id) {
                    Some(mbps) => mbps * 1000,
                    None => {
                        defaulted.push("tx");
                        100_000
                    }
                };
                if !defaulted.is_empty() {
                    self.notes.push(format!(
                        "add-qos-policy: interface {ifname} carries no bandwidthMbps ({}); the original's 100 Mbps default rates its HTB tree and its ingress policer",
                        defaulted.join("/")
                    ));
                }
                // The configured queues, in the fixed
                // order, with every DSCP tag validated
                // before any line is emitted for this
                // interface (a bad tag fails the whole
                // translation rather than leaving a
                // half-rendered tree).
                let mut configured: Vec<QueueCfg> = Vec::new();
                for (prio, (queue, minor)) in QOS_QUEUE_CLASSES.iter().enumerate() {
                    let Some(settings) = scheduling.and_then(|queues| queues.get(queue)) else {
                        continue;
                    };
                    let dscp_tag = settings
                        .get("dscpRewrite")
                        .and_then(Value::as_str)
                        .unwrap_or("CS0");
                    let dscp = crate::vppgen::qos_dscp_value(dscp_tag).map_err(|err| {
                        EdgeError::Invalid(format!("add-qos-policy policy {name}: {err}"))
                    })?;
                    self.qos_queue_dscp
                        .insert(queue.to_string(), dscp_tag.to_string());
                    let (limit, weight) = if *queue == "realtimeQueue" {
                        (
                            Some(qos_u64(settings.get("bandwidthLimitPercent")).unwrap_or(0)),
                            None,
                        )
                    } else {
                        (None, Some(qos_u64(settings.get("weight")).unwrap_or(0)))
                    };
                    configured.push(QueueCfg {
                        queue,
                        minor: *minor,
                        prio: prio as u32,
                        dscp,
                        limit,
                        weight,
                    });
                }
                if !configured.is_empty() {
                    self.render_qos_htb(name, &ifname, tx_kbps, &configured, true);
                }
                // Ingress: the interface policer — the
                // aggregate cap at the full RX rate,
                // conforming traffic passes, the rest
                // drops, with the original's burst rule
                // (100 ms at the rate, floored at
                // 128*2048 bytes; the same helper the
                // VPP form's policer configs use).
                let burst = crate::vppgen::policer_burst_size(rx_kbps * 125);
                self.host_commands
                    .push(format!("tc qdisc add dev {ifname} handle ffff: ingress"));
                self.host_commands.push(format!(
                    "tc filter add dev {ifname} parent ffff: protocol ip prio 1 u32 match u32 0 0 action police rate {rx_kbps}kbit burst {burst} conform-exceed drop"
                ));
                // The classification policer (the
                // per-importance high/medium/low
                // thresholds): its kernel form is the
                // ED-11 colour ladder in the nftables
                // classification chain (design 12.6),
                // rendered in `finish` when the set's
                // application identification gives it
                // classified traffic. The thresholds and
                // the interface's RX basis are recorded
                // here; the policer is also counted, for
                // the deferred note `finish` emits when
                // no classification renders.
                let policer = policy
                    .get("inbound")
                    .and_then(|inbound| inbound.get("policerBandwidthLimitPercent"));
                let percent = |key: &str, default: u64| {
                    qos_u64(policer.and_then(|values| values.get(key))).unwrap_or(default)
                };
                self.qos_kernel_policies.push((
                    ifname.clone(),
                    rx_kbps,
                    percent("high", 100),
                    percent("medium", 80),
                    percent("low", 65),
                ));
                self.qos_kernel_classification_dropped += 1;
                self.qos_tc_owner.insert(ifname, name.to_string());
            }
        }
        Ok(())
    }

    /// Renders one interface's egress HTB tree and its
    /// classification filters into `host_commands`
    /// (see `add_qos_policy_kernel` for the
    /// kernel-family form and `add_qos_policy` for
    /// the ED-18a hybrid form). `assert_dscp` adds
    /// the tc `pedit` DSCP assertion to each filter:
    /// the kernel planes mark in tc, so they assert;
    /// the hybrid plane's marking is VPP's qos egress
    /// map (patch 47), so it must not — a second
    /// assertion would mask a broken VPP marking path
    /// and silently repair traffic that should land
    /// in the default class visibly (design 3.4).
    /// The hierarchy is port → queues: the policy model
    /// carries scheduling per (policy, WAN interface)
    /// only, so the HQoS subport/pipe levels — runtime
    /// structure of the original's scheduler, not
    /// policy content — have nothing to render
    /// (design 12.3).
    fn render_qos_htb(
        &mut self,
        policy_name: &str,
        ifname: &str,
        tx_kbps: u64,
        configured: &[QueueCfg],
        assert_dscp: bool,
    ) {
        // Rates. The realtime queue's limit-percent is
        // both its guarantee and its cap (rate == ceil)
        // and it is served first (prio 0): in the
        // original's scheduler the realtime traffic
        // class's rate is the limit percent of the pipe
        // rate and the class is strict-priority. A
        // limit of 0 is the translator's absent-field
        // default and expresses no reservation: the
        // class is rendered uncapped and the choice is
        // noted (the original's own no-limit value is
        // 100 — its revert path uses it).
        // The data queues share the port rate by their
        // WRR weights (rate = the weight's share, ceil
        // = the port rate, so a queue can borrow idle
        // capacity); weights that are all zero express
        // nothing, so the configured data queues split
        // the rate equally. A zero rate is floored at
        // 1 kbit: HTB has no zero-rate class, and the
        // floor is the smallest expressible share.
        let total_weight: u64 = configured.iter().filter_map(|q| q.weight).sum();
        let data_count = configured.iter().filter(|q| q.weight.is_some()).count() as u64;
        let mut classes: Vec<(u32, u64, u64, u32)> = Vec::new();
        for q in configured {
            let (rate, ceil) = match (q.limit, q.weight) {
                (Some(limit), _) if limit > 0 => {
                    let rate = (tx_kbps * limit / 100).max(1);
                    (rate, rate)
                }
                (Some(_), _) => (tx_kbps, tx_kbps),
                (None, Some(weight)) if total_weight > 0 => {
                    ((tx_kbps * weight / total_weight).max(1), tx_kbps)
                }
                (None, Some(_)) => ((tx_kbps / data_count.max(1)).max(1), tx_kbps),
                (None, None) => unreachable!("a queue carries a limit or a weight"),
            };
            classes.push((q.minor, rate, ceil, q.prio));
        }
        if configured.iter().any(|q| q.limit == Some(0)) {
            self.notes.push(format!(
                "add-qos-policy: policy {policy_name} interface {ifname}: realtimeQueue carries no bandwidthLimitPercent; rendered uncapped at the port rate (the original's no-limit value is 100 percent)"
            ));
        }
        // Unclassified traffic lands in the best-effort
        // class when the policy configures one (the
        // original uses bestEffortQueue as the default
        // queue), else in the last configured queue in
        // the fixed order.
        let default_minor = configured
            .iter()
            .find(|q| q.queue == "bestEffortQueue")
            .or_else(|| configured.last())
            .map(|q| q.minor)
            .expect("at least one queue is configured");
        self.host_commands.push(format!(
            "tc qdisc add dev {ifname} root handle 1: htb default {default_minor}"
        ));
        self.host_commands.push(format!(
            "tc class add dev {ifname} parent 1: classid 1:1 htb rate {tx_kbps}kbit ceil {tx_kbps}kbit"
        ));
        for (minor, rate, ceil, prio) in &classes {
            self.host_commands.push(format!(
                "tc class add dev {ifname} parent 1:1 classid 1:{minor} htb rate {rate}kbit ceil {ceil}kbit prio {prio}"
            ));
        }
        // Classification and marking: a packet's DSCP
        // selects its queue — the queue's rewrite value
        // is its classification key, which makes the
        // tree a self-consistent DiffServ edge — and,
        // where `assert_dscp` holds, the pedit action
        // asserts that DSCP on egress (the model's
        // marking element), ECN bits retained. The
        // pedit form is the tc-pedit(8) DSCP example,
        // `set <dscp << 2> retain 0xfc`: `retain` names
        // the dsfield bits the set value writes (the
        // DSCP bits), not the bits preserved. The
        // earlier `set <codepoint> retain 0x3` wrote
        // only the ECN bits, with `codepoint & 0x3`,
        // and left the IP header checksum stale, so
        // classified TCP blackholed on a bad checksum
        // (F35, tranche 9 P6-07c: tos 0xb8 -> 0xba,
        // checksum off by exactly the +2 ECN delta).
        // The chained `csum ip4h` recalculates the
        // header checksum after the edit, so the
        // assertion stays correct even if a future
        // classification form lets it change bits. A DSCP
        // shared by several queues
        // classifies into the first of them in the
        // fixed order; the shadowed queues are counted
        // in a note, not silently unreachable.
        let mut seen_dscp: Vec<u8> = Vec::new();
        let mut shadowed: Vec<&str> = Vec::new();
        let mut filter_prio = 0u32;
        for q in configured {
            if seen_dscp.contains(&q.dscp) {
                shadowed.push(q.queue);
                continue;
            }
            seen_dscp.push(q.dscp);
            filter_prio += 1;
            if assert_dscp {
                self.host_commands.push(format!(
                    "tc filter add dev {ifname} parent 1: protocol ip prio {filter_prio} u32 match ip dsfield {dsfield} 0xfc flowid 1:{} action pedit ex munge ip dsfield set {dsfield} retain 0xfc pipe action csum ip4h",
                    q.minor,
                    dsfield = q.dscp << 2
                ));
            } else {
                self.host_commands.push(format!(
                    "tc filter add dev {ifname} parent 1: protocol ip prio {filter_prio} u32 match ip dsfield {} 0xfc flowid 1:{}",
                    q.dscp << 2, q.minor
                ));
            }
        }
        if !shadowed.is_empty() {
            self.notes.push(format!(
                "add-qos-policy: policy {policy_name} interface {ifname}: {} queue(s) ({}) share a DSCP value with an earlier queue; classification reaches the first queue only",
                shadowed.len(),
                shadowed.join(", ")
            ));
        }
    }

    /// `add-multilink-policy`: each rule becomes a
    /// classification ACL plus an ABF-style policy over
    /// path labels, in the plan's API section. (The
    /// original programs its VPP fork's fwabf plugin;
    /// the lines here carry the same content for the
    /// applier.) Prefix-classified rules translate
    /// directly; application-classified rules are not
    /// expanded (the identification machinery
    /// classifies and marks the traffic for QoS —
    /// ED-11 — but does not expand rule references) and
    /// are noted.
    ///
    /// The policy line carries the rule's group
    /// structure (design section 5.2, syntax fixed by
    /// the D1 patch):
    /// `multilink policy rule <id> priority <p> acl
    /// <tag> fallback <f> order <o> attach <a>
    /// override-default-route <b> class <class> groups
    /// <gorder>:<label,label>;<gorder>:<...> requirements
    /// <token>` with `-` for a rule with no groups and
    /// `-` for no quality-requirement override (ML-03;
    /// see [`ml_requirement_override`]). Prefix-classified
    /// rules always take the `default` class profile
    /// (the original assigns them traffic class
    /// `default` too); the override merges over it.
    fn add_multilink_policy(&mut self, params: &Value) -> Result<(), EdgeError> {
        let rules = params
            .get("rules")
            .and_then(Value::as_array)
            .ok_or_else(|| EdgeError::Invalid("add-multilink-policy without rules".into()))?;
        for rule in rules {
            let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
            // Validated for every rule, even one that is
            // then noted away: a malformed override is a
            // conversion error, never silently ignored.
            let requirement_override = ml_requirement_override(rule, id)?;
            let classification = rule.get("classification").cloned().unwrap_or(Value::Null);
            let Some(prefix) = classification.get("prefix") else {
                self.notes.push(format!(
                    "add-multilink-policy rule {id}: application-classified rules are not expanded into the ABF plan — the identification machinery classifies and marks this traffic for QoS (ED-11, design 12.6), but expanding trafficId/trafficTags references into rules is not implemented"
                ));
                continue;
            };
            if !self.dataplane.uses_vpp() {
                // The kernel-family forms are route-level
                // steering (ED-07 kernel, ED-08 cradle):
                // the return direction is the peer site's
                // decision, so a wan-rx rule has no
                // route-level expression — a counted
                // degradation, never a silent drop.
                let plane = self.dataplane.as_str();
                if rule
                    .get("apply-on-wan-rx")
                    .and_then(bool_value)
                    .unwrap_or(false)
                {
                    self.notes.push(format!(
                        "add-multilink-policy rule {id}: wan-rx attach is not expressible at route level on the {plane} data plane; the rule is not generated (counted degradation)"
                    ));
                    continue;
                }
                // Load balancing at route level is ECMP:
                // flows are distributed by hash, not
                // packets — the semantic difference from
                // the VPP form's per-packet selection is
                // disclosed wherever the policy is
                // rendered (ED-07/ED-08).
                let action_peek = rule.get("action").cloned().unwrap_or(Value::Null);
                let groups_peek = ml_groups(&action_peek);
                if ml_order_token(action_peek.get("order").and_then(Value::as_str))
                    == "load-balancing"
                    || groups_peek
                        .iter()
                        .any(|(order, _)| *order == "load-balancing")
                {
                    self.notes.push(format!(
                        "add-multilink-policy rule {id}: load-balancing renders as ECMP multipath on the {plane} data plane (flows are distributed by hash, not packets, unlike the VPP form's per-packet selection){}",
                    if self.dataplane == DataPlane::Cradle {
                        "; on cradle, IPv4 distribution over the F76 kernel punt did not disperse in tranche 36 (single egress) and is not claimed — priority/swap steering is the proved shape"
                    } else {
                        ""
                    }
                    ));
                }
            }
            let tag = format!("ml-{id}");
            let dst = serde_json::json!({"ipProtoPort": prefix});
            for proto in acl_protocols(&dst) {
                self.vpp_api
                    .push(acl_entry(&tag, true, &Value::Null, &dst, proto));
            }
            let action = rule.get("action").cloned().unwrap_or(Value::Null);
            let groups = ml_groups(&action);
            let groups_rendered = if groups.is_empty() {
                "-".to_string()
            } else {
                groups
                    .iter()
                    .map(|(order, labels)| format!("{order}:{}", labels.join(",")))
                    .collect::<Vec<_>>()
                    .join(";")
            };
            let fallback = action
                .get("fallback")
                .and_then(Value::as_str)
                .unwrap_or("by-destination");
            let order = ml_order_token(action.get("order").and_then(Value::as_str));
            let priority = rule.get("priority").and_then(u64_value).unwrap_or(0);
            let attach = if rule
                .get("apply-on-wan-rx")
                .and_then(bool_value)
                .unwrap_or(false)
            {
                "wan-rx"
            } else {
                "lan-rx"
            };
            let override_route = rule
                .get("override-default-route")
                .and_then(bool_value)
                .unwrap_or(false);
            let requirements = requirement_override
                .map(|over| over.to_token())
                .unwrap_or_else(|| "-".to_string());
            self.vpp_api.push(format!(
                "multilink policy rule {id} priority {priority} acl {tag} fallback {fallback} order {order} attach {attach} override-default-route {override_route} class default groups {groups_rendered} requirements {requirements}"
            ));
        }
        Ok(())
    }

    /// `remove-multilink-policy`: the mirror of
    /// `add_multilink_policy`. The request carries the
    /// same params as the add (the original replays the
    /// stored policy params when a policy is removed),
    /// and each prefix-classified rule becomes a policy
    /// del line in the plan's API section:
    /// `multilink policy del rule <id> acl <tag>`.
    fn remove_multilink_policy(&mut self, params: &Value) -> Result<(), EdgeError> {
        let rules = params
            .get("rules")
            .and_then(Value::as_array)
            .ok_or_else(|| EdgeError::Invalid("remove-multilink-policy without rules".into()))?;
        for rule in rules {
            let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
            let classification = rule.get("classification").cloned().unwrap_or(Value::Null);
            if classification.get("prefix").is_none() {
                self.notes.push(format!(
                    "remove-multilink-policy rule {id}: application-classified rules are not expanded into the ABF plan — the identification machinery classifies and marks this traffic for QoS (ED-11, design 12.6), but expanding trafficId/trafficTags references into rules is not implemented"
                ));
                continue;
            }
            self.vpp_api
                .push(format!("multilink policy del rule {id} acl ml-{id}"));
        }
        Ok(())
    }

    /// `add-vxlan-config`: the org-wide default VXLAN
    /// UDP port, used for tunnels whose request does
    /// not carry explicit ports.
    fn add_vxlan_config(&mut self, params: &Value) -> Result<(), EdgeError> {
        let port = port_field(params, "port")
            .ok_or_else(|| EdgeError::Invalid("add-vxlan-config without a port".into()))?;
        self.vxlan_port = Some(port);
        self.notes.push(format!(
            "add-vxlan-config: default VXLAN UDP port {port} applies to tunnels translated after this request"
        ));
        Ok(())
    }

    /// `add-switch`: one LAN bridge — a bridge domain
    /// with a BVI loopback carrying the bridge address
    /// (mirrored to Linux like the tunnel loopbacks).
    /// Member interfaces are those whose address equals
    /// the bridge address; members already translated
    /// are joined here (an address programmed on the
    /// port itself is removed first, since it lives on
    /// the BVI), members translated later join in
    /// `add-interface`.
    fn add_switch(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let addr = str_field(params, "addr")?;
        // F73: the members' shared addr6, when the
        // request carries it. Absent/null/empty is the
        // pre-F73 shape; a present value must be a valid
        // IPv6 CIDR and is held canonicalised, so the
        // bridge identity compares equal across stored
        // spellings. Anything else fails by name — a
        // present-but-unparseable boundary field must
        // never fall back silently.
        let addr6 = match params.get("addr6") {
            None => None,
            Some(raw) if raw.is_null() => None,
            Some(raw) => {
                let Some(text) = raw.as_str() else {
                    return Err(EdgeError::Invalid(format!(
                        "add-switch {addr}: addr6 must be an IPv6 CIDR string"
                    )));
                };
                if text.is_empty() {
                    None
                } else {
                    Some(canonical_ipv6_cidr(text).ok_or_else(|| {
                        EdgeError::Invalid(format!(
                            "add-switch {addr}: addr6 {text} is not a valid IPv6 CIDR"
                        ))
                    })?)
                }
            }
        };
        if let Some(existing) = self.switches.iter().find(|switch| switch.addr == addr) {
            if existing.addr6 != addr6 {
                return Err(EdgeError::Invalid(format!(
                    "add-switch {addr}: bridge already built in this set with addr6 {},                      this request carries {} (F73)",
                    existing.addr6.as_deref().unwrap_or("none"),
                    addr6.as_deref().unwrap_or("none")
                )));
            }
            self.notes.push(format!(
                "add-switch {addr}: bridge already built in this set"
            ));
            return Ok(());
        }
        if self.dataplane == DataPlane::Cradle && self.plane == ControlPlane::ZebraRs {
            // Cradle's native form of the bridge is the
            // zebra-rs bridge domain (ED-08, design 12.4).
            return self.add_switch_cradle(addr, addr6);
        }
        let bridge = self.alloc_bridge();
        let host = self.alloc_host();
        let idx = self.loop_seq;
        self.loop_seq += 1;
        let name = format!("loop{idx}");
        self.vpp_cli
            .push(format!("create loopback interface instance {idx}"));
        self.vpp_cli
            .push(format!("set interface ip address {name} {addr}"));
        if let Some(addr6) = &addr6 {
            // F73: the bridge's IPv6 address on the BVI,
            // beside the IPv4 one; without it the
            // members' addr6 was dropped at the ports.
            self.vpp_cli
                .push(format!("set interface ip address {name} {addr6}"));
        }
        self.vpp_cli
            .push(format!("set interface mtu packet 1500 {name}"));
        self.vpp_cli
            .push(format!("set interface l2 learn {name} disable"));
        self.vpp_cli.push(format!("set interface state {name} up"));
        self.vpp_cli
            .push(format!("lcp create {name} host-if {host}"));
        self.vpp_cli
            .push(format!("set interface l2 bridge {name} {bridge} bvi"));
        let mut joined = Vec::new();
        let members: Vec<Iface> = self
            .ifaces
            .iter()
            .filter(|iface| iface.addr_cidr.as_deref() == Some(addr))
            .cloned()
            .collect();
        for member in &members {
            let vpp_name = self.vpp_name_for(names, &member.dev_id, "add-switch")?;
            if member.addr_programmed {
                self.vpp_cli
                    .push(format!("set interface ip address del {vpp_name} {addr}"));
            }
            if member.addr6_programmed {
                // F73: the member's addr6 moves to the
                // BVI with its IPv4 address. When the
                // bridge carries no matching addr6 the
                // address still leaves the port (an L2
                // member holds no L3 address) — named,
                // never silent.
                if let Some(member_addr6) = &member.addr6_cidr {
                    self.vpp_cli.push(format!(
                        "set interface ip address del {vpp_name} {member_addr6}"
                    ));
                    if addr6.as_deref() != canonical_ipv6_cidr(member_addr6).as_deref() {
                        self.notes.push(format!(
                            "add-interface {}: addr6 {member_addr6} is not programmed — the interface is a switch member and the bridge carries no matching IPv6 address (F73)",
                            member.dev_id
                        ));
                    }
                }
            }
            self.vpp_cli
                .push(format!("set interface l2 bridge {vpp_name} {bridge}"));
            joined.push(member.dev_id.clone());
        }
        for iface in &mut self.ifaces {
            if iface.addr_cidr.as_deref() == Some(addr) {
                iface.addr_programmed = false;
                iface.addr6_programmed = false;
                iface.switch_member = true;
            }
        }
        self.switches.push(Switch {
            addr: addr.to_string(),
            addr6,
            bridge,
            joined,
        });
        Ok(())
    }

    /// `add-switch` on the cradle data plane (ED-08,
    /// design 12.4): the bridge domain is cradle-native —
    /// it is declared in the zebra-rs document (the
    /// `bridge:` list composed in `finish`) and the
    /// member ports are enslaved there (their `interface:`
    /// entries carry the `bridge:` leaf, a staged bind in
    /// zebra-rs), so the domain's forwarding runs in the
    /// eBPF engine, whose ports these already are. The
    /// bridge device and its address are host commands:
    /// zebra-rs drops `interface` addresses for a device
    /// created in the same commit (its YANG documents the
    /// limitation), so the address cannot ride the
    /// document alone; the host creates the device first and
    /// zebra-rs's bridge create (NLM_F_CREATE |
    /// NLM_F_REPLACE) adopts it. Since F74 the SVI
    /// addresses are *also* rendered into the document
    /// (in `finish`): tranche 31 showed ND answering from
    /// the host-command address while SVI unicast/ARP
    /// traffic was consumed by cradle's L2 stage before
    /// kernel local delivery, and the SVI address was
    /// absent from zebra-rs's own view — the datapath
    /// derived no local entry for it. The pinned
    /// zebra-rs 26.12.4 accepts `ipv4/address` and
    /// `ipv6/address` on the bridge interface entry and
    /// reads them back exactly (local probe, config
    /// acceptance only; datapath delivery is live-
    /// unproven until the next tranche). The host
    /// commands stay until that live proof exists: they
    /// create the device the document adopts and carry
    /// the address if the document form is dropped for
    /// a same-commit-created device, so the two owners
    /// converge on the same address instead of either
    /// being load-bearing alone. Unify on the document
    /// (and drop the host address commands) only after
    /// a live tranche proves SVI echo/ARP with the
    /// document address alone. Extending the domain
    /// over EVPN is not rendered: no flexiWAN verb
    /// carries a VNI or a fabric peer, so there is
    /// nothing to map it from.
    fn add_switch_cradle(&mut self, addr: &str, addr6: Option<String>) -> Result<(), EdgeError> {
        let bridge = self.alloc_bridge();
        let name = format!("br{bridge}");
        self.host_commands
            .push(format!("ip link add {name} type bridge"));
        self.host_commands
            .push(format!("ip address add {addr} dev {name}"));
        if let Some(addr6) = &addr6 {
            // F73: the bridge's IPv6 address beside the
            // IPv4 one, before the device is raised;
            // without it the members' addr6 was dropped
            // at the ports and cold ND on the LAN had no
            // bridge address to answer from.
            self.host_commands
                .push(format!("ip address add {addr6} dev {name}"));
        }
        self.host_commands
            .push(format!("ip link set dev {name} up"));
        // Members translated before the switch: their
        // addresses move to the bridge (they are not
        // programmed on the port), as in the VPP form.
        let mut joined = Vec::new();
        for iface in &mut self.ifaces {
            if iface.addr_cidr.as_deref() == Some(addr) {
                iface.addr_programmed = false;
                iface.addr6_programmed = false;
                iface.switch_member = true;
                joined.push(iface.dev_id.clone());
            }
        }
        self.notes.push(format!(
            "add-switch {addr}: cradle data plane: bridge domain {name} is declared in the zebra-rs config and its member ports are enslaved there with cradle eBPF explicitly disabled on the members (F84: member L2/transit runs through the punt into kernel-bridge forwarding; a member that also attaches cradle_tc blackholes IPv4); the bridge device and its address are host commands and the SVI addresses are also rendered into the zebra-rs document (F74: absent from zebra-rs's view, the SVI had no datapath local entry and SVI unicast/ARP never reached kernel local delivery; the document form is config-acceptance-probed against the pinned zebra-rs, datapath delivery live-unproven, so both owners stay until a live tranche proves the document address alone)"
        ));
        self.switches.push(Switch {
            addr: addr.to_string(),
            addr6,
            bridge,
            joined,
        });
        Ok(())
    }

    /// `add-vrrp-group`: one VRRP virtual router on one
    /// interface, via VPP's native VRRP plugin (the
    /// original's mechanism). Interface tracking has no
    /// plugin equivalent and is noted for the applier's
    /// monitor.
    fn add_vrrp_group(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "devId")?;
        let vpp_name = self.vpp_name_for(names, dev_id, "add-vrrp-group")?;
        let vr_id = params
            .get("virtualRouterId")
            .and_then(u64_value)
            .ok_or_else(|| EdgeError::Invalid("add-vrrp-group without a virtualRouterId".into()))?;
        let virtual_ip = str_field(params, "virtualIp")?;
        let priority = params.get("priority").and_then(u64_value).unwrap_or(100);
        let interval = params.get("interval").and_then(u64_value).unwrap_or(100);
        let preempt = params
            .get("preemption")
            .and_then(bool_value)
            .unwrap_or(true);
        let accept = params
            .get("acceptMode")
            .and_then(bool_value)
            .unwrap_or(false);
        self.vpp_api.push(format!(
            "vrrp vr add interface {vpp_name} vr-id {vr_id} priority {priority} interval {interval} virtual-ip {virtual_ip} preempt {preempt} accept {accept}"
        ));
        if let Some(track) = params.get("trackInterfaces").and_then(Value::as_array) {
            if !track.is_empty() {
                self.notes.push(format!(
                    "add-vrrp-group {vr_id}: tracking {} interface(s) is done by the applier's monitor",
                    track.len()
                ));
            }
        }
        Ok(())
    }

    /// `add-dhcp-config`: one subnet stanza for the
    /// host DHCP server (ISC dhcpd syntax, as on the
    /// original edge), in the plan's host-config
    /// section. The subnet is the interface's network;
    /// static assignments become host stanzas.
    fn add_dhcp_config(&mut self, params: &Value) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "interface")?;
        let iface = self
            .ifaces
            .iter()
            .find(|iface| iface.dev_id == dev_id)
            .ok_or_else(|| {
                EdgeError::Invalid(format!("add-dhcp-config for unknown interface {dev_id}"))
            })?;
        let cidr = iface.addr_cidr.clone().ok_or_else(|| {
            EdgeError::Invalid(format!(
                "add-dhcp-config: interface {dev_id} has no address in this set"
            ))
        })?;
        let host_name = iface.host_name.clone();
        let (value, prefix) = parse_ipv4_cidr(&cidr)?;
        let mask: u32 = if prefix == 0 {
            0
        } else {
            u32::MAX << (32 - prefix)
        };
        let range_start = str_field(params, "range_start")?;
        let range_end = str_field(params, "range_end")?;
        self.host_config
            .push(format!("# dhcp server for {host_name} ({dev_id})"));
        self.host_config.push(format!(
            "subnet {} netmask {} {{",
            format_ipv4(value & mask),
            format_ipv4(mask)
        ));
        self.host_config
            .push(format!(" range {range_start} {range_end};"));
        let dns: Vec<String> = match params.get("dns") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            Some(Value::String(single)) if !single.is_empty() => vec![single.clone()],
            _ => Vec::new(),
        };
        if !dns.is_empty() {
            self.host_config
                .push(format!(" option domain-name-servers {};", dns.join(", ")));
        }
        if let Some(options) = params.get("options").and_then(Value::as_array) {
            for option in options {
                if let (Some(name), Some(value)) = (
                    option.get("option").and_then(Value::as_str),
                    option.get("value").and_then(Value::as_str),
                ) {
                    self.host_config.push(format!(" option {name} {value};"));
                }
            }
        }
        if let Some(lease) = params.get("defaultLeaseTime").and_then(u64_value) {
            self.host_config
                .push(format!(" default-lease-time {lease};"));
        }
        if let Some(lease) = params.get("maxLeaseTime").and_then(u64_value) {
            self.host_config.push(format!(" max-lease-time {lease};"));
        }
        self.host_config.push("}".to_string());
        if let Some(assignments) = params.get("mac_assign").and_then(Value::as_array) {
            for assignment in assignments {
                if let (Some(host), Some(mac), Some(ipv4)) = (
                    assignment.get("host").and_then(Value::as_str),
                    assignment.get("mac").and_then(Value::as_str),
                    assignment.get("ipv4").and_then(Value::as_str),
                ) {
                    self.host_config.push(format!("host {host} {{"));
                    self.host_config.push(format!(" hardware ethernet {mac};"));
                    self.host_config.push(format!(" fixed-address {ipv4};"));
                    self.host_config.push("}".to_string());
                }
            }
        }
        Ok(())
    }

    /// `add-link-monitor` (ED-15): a link-monitor
    /// definition, stored as plan configuration for the
    /// agent's link-monitor runtime. Faithful to the
    /// original's translator, the verb generates no
    /// commands — there it returns an empty command
    /// list ("just to have in DB"), the definition
    /// being input to the WAN monitor thread; here the
    /// plan section is that store, persisted with the
    /// applied state by the sync engine and read back
    /// by [`crate::linkmonitor`]. A repeated add for
    /// the same id replaces the stored definition (the
    /// original keys the request `add-link-monitor-<id>`
    /// in its system configuration; `modify-link-monitor`
    /// folds into the same upsert).
    fn add_link_monitor(&mut self, params: &Value) -> Result<(), EdgeError> {
        let id = str_field(params, "id")?.to_string();
        let icmp = params.get("icmp");
        let http = params.get("http");
        let (kind, branch, targets_key) = match (icmp, http) {
            (Some(branch), None) => (LinkMonitorKind::Icmp, branch, "servers"),
            (None, Some(branch)) => (LinkMonitorKind::Http, branch, "urls"),
            _ => {
                return Err(EdgeError::Invalid(format!(
                    "add-link-monitor {id}: exactly one of the icmp / http branches is required"
                )))
            }
        };
        if !branch.is_object() {
            return Err(EdgeError::Invalid(format!(
                "add-link-monitor {id}: the {} branch is not an object",
                if kind == LinkMonitorKind::Icmp {
                    "icmp"
                } else {
                    "http"
                }
            )));
        }
        let mut targets = Vec::new();
        if let Some(list) = branch.get(targets_key) {
            let Some(items) = list.as_array() else {
                return Err(EdgeError::Invalid(format!(
                    "add-link-monitor {id}: {targets_key} is not an array"
                )));
            };
            for item in items {
                let Some(target) = item.as_str().filter(|target| !target.is_empty()) else {
                    return Err(EdgeError::Invalid(format!(
                        "add-link-monitor {id}: {targets_key} entries must be non-empty strings"
                    )));
                };
                targets.push(target.to_string());
            }
        }
        // The numeric fields ride the original agent's
        // own fallbacks when absent (the WAN monitor's
        // defaults), so a sparse definition still means
        // what it meant there.
        let number = |key: &str, default: u64| -> Result<u64, EdgeError> {
            match branch.get(key) {
                None => Ok(default),
                Some(value) => u64_value(value).ok_or_else(|| {
                    EdgeError::Invalid(format!(
                        "add-link-monitor {id}: {key} is not a non-negative integer"
                    ))
                }),
            }
        };
        let timeout_ms = number("timeout", LINK_MONITOR_DEFAULT_TIMEOUT_MS)?;
        let attempts = number("attempts", LINK_MONITOR_DEFAULT_ATTEMPTS)?;
        let threshold = number("threshold", LINK_MONITOR_DEFAULT_THRESHOLD)?;
        if attempts == 0 || threshold == 0 {
            return Err(EdgeError::Invalid(format!(
                "add-link-monitor {id}: attempts and threshold must be at least 1"
            )));
        }
        if targets.is_empty() {
            self.notes.push(format!(
                "add-link-monitor {id}: the definition carries no probe targets; links attached to it are not probed"
            ));
        }
        let definition = LinkMonitorDef {
            id: id.clone(),
            kind,
            targets,
            timeout_ms,
            attempts,
            threshold,
        };
        match self
            .link_monitors
            .iter_mut()
            .find(|existing| existing.id == id)
        {
            Some(existing) => *existing = definition,
            None => self.link_monitors.push(definition),
        }
        Ok(())
    }

    /// `remove-link-monitor` (ED-15): drops the
    /// definition from the set (the runtime retracts
    /// its probing with the plan change). A remove for
    /// an id the set does not carry is noted, not an
    /// error — in a full set the add verbs alone define
    /// what exists.
    fn remove_link_monitor(&mut self, params: &Value) -> Result<(), EdgeError> {
        let id = str_field(params, "id")?;
        let before = self.link_monitors.len();
        self.link_monitors.retain(|existing| existing.id != id);
        if self.link_monitors.len() == before {
            self.notes.push(format!(
                "remove-link-monitor {id}: no such link monitor in this set"
            ));
        }
        Ok(())
    }

    /// `add-healing-policy` (ED-17): a healing policy,
    /// stored as plan configuration for the agent's
    /// healing engine ([`crate::healing`]). The verb
    /// generates no dataplane lines — healing is
    /// opt-in automation the runtime consumes, never
    /// part of the applied configuration itself. The
    /// carriage is reflexion-designed (the original's
    /// healing is always-on backend automation with no
    /// device-side policy resource; design 12.9), so
    /// the shape is kept small and strict: a policy
    /// must name its target and, for a tunnel, at
    /// least one quality ceiling; `restart-tunnel`
    /// is accepted for tunnel targets only, a link
    /// having no safe executor (the link monitor
    /// observes and reports, ED-15).
    fn add_healing_policy(&mut self, params: &Value) -> Result<(), EdgeError> {
        let id = str_field(params, "id")?.to_string();
        let invalid = |msg: String| EdgeError::Invalid(format!("add-healing-policy {id}: {msg}"));
        let target = match params.get("target").and_then(Value::as_str) {
            Some("tunnel") => HealingTargetKind::Tunnel,
            Some("link") => HealingTargetKind::Link,
            _ => return Err(invalid("target must be \"tunnel\" or \"link\"".to_string())),
        };
        let tunnel_id = match target {
            HealingTargetKind::Tunnel => {
                // Tunnel ids ride the wire as strings
                // or numbers (the add-tunnel verb's own
                // field is carried either way); the
                // quality key spells it as the multilink
                // state does, via Display.
                let tunnel_id = match params.get("tunnel-id") {
                    Some(Value::String(text)) if !text.is_empty() => text.clone(),
                    Some(Value::Number(number)) => number.to_string(),
                    _ => return Err(invalid("a tunnel policy requires tunnel-id".to_string())),
                };
                Some(tunnel_id)
            }
            HealingTargetKind::Link => None,
        };
        let dev_id = match target {
            HealingTargetKind::Link => Some(
                str_field(params, "dev_id")
                    .map_err(|_| invalid("a link policy requires dev_id".to_string()))?
                    .to_string(),
            ),
            HealingTargetKind::Tunnel => None,
        };
        let ceiling = |key: &str| -> Result<Option<f64>, EdgeError> {
            match params.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => value
                    .as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(Some)
                    .ok_or_else(|| invalid(format!("{key} is not a non-negative number"))),
            }
        };
        let max_loss_pct = ceiling("max-loss-pct")?;
        let max_rtt_ms = ceiling("max-rtt-ms")?;
        if target == HealingTargetKind::Tunnel && max_loss_pct.is_none() && max_rtt_ms.is_none() {
            return Err(invalid(
                "a tunnel policy requires at least one of max-loss-pct / max-rtt-ms".to_string(),
            ));
        }
        let action = match params.get("action").and_then(Value::as_str) {
            None | Some("report") => HealingAction::Report,
            Some("restart-tunnel") => HealingAction::RestartTunnel,
            Some(other) => {
                return Err(invalid(format!(
                    "unknown action {other} (report | restart-tunnel)"
                )))
            }
        };
        if action == HealingAction::RestartTunnel && target != HealingTargetKind::Tunnel {
            return Err(invalid(
                "restart-tunnel applies to tunnel targets only; a link policy can only report"
                    .to_string(),
            ));
        }
        let count = |key: &str, default: u64| -> Result<u64, EdgeError> {
            match params.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(value) => u64_value(value)
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| invalid(format!("{key} is not a positive integer"))),
            }
        };
        let policy = HealingPolicy {
            id: id.clone(),
            target,
            tunnel_id,
            dev_id,
            max_loss_pct,
            max_rtt_ms,
            sustain_cycles: count("sustain-cycles", HEALING_DEFAULT_SUSTAIN_CYCLES)?,
            action,
            cooldown_secs: count("cooldown-secs", HEALING_DEFAULT_COOLDOWN_SECS)?,
            max_attempts: count("max-attempts", HEALING_DEFAULT_MAX_ATTEMPTS)?,
        };
        match self
            .healing_policies
            .iter_mut()
            .find(|existing| existing.id == id)
        {
            Some(existing) => *existing = policy,
            None => self.healing_policies.push(policy),
        }
        Ok(())
    }

    /// `remove-healing-policy` (ED-17): drops the
    /// policy from the set (the engine stands down
    /// with the plan change). A remove for an id the
    /// set does not carry is noted, not an error.
    fn remove_healing_policy(&mut self, params: &Value) -> Result<(), EdgeError> {
        let id = str_field(params, "id")?;
        let before = self.healing_policies.len();
        self.healing_policies.retain(|existing| existing.id != id);
        if self.healing_policies.len() == before {
            self.notes.push(format!(
                "remove-healing-policy {id}: no such healing policy in this set"
            ));
        }
        Ok(())
    }

    /// Records a link-monitoring attachment (ED-15)
    /// from a `monitorInternet` setting, for the
    /// interface (or default route) identified by
    /// `dev_id`, reported under `ifname`. The semantics
    /// are the original WAN monitor's: only an absent
    /// or null setting disables monitoring; a string
    /// names the link-monitor definition to probe with;
    /// any other value (the management model's boolean
    /// `true` included) enables monitoring with the
    /// built-in defaults — the original looks the value
    /// up as a monitor id, finds nothing for a boolean,
    /// and falls back to its defaults the same way.
    fn note_monitor_attachment(&mut self, params: &Value, dev_id: &str, ifname: &str) {
        let Some(setting) = params.get("monitorInternet") else {
            return;
        };
        if setting.is_null() {
            return;
        }
        let monitor_id = match setting.as_str() {
            Some(id) if !id.is_empty() => Some(id.to_string()),
            _ => None,
        };
        let link = MonitoredLink {
            dev_id: dev_id.to_string(),
            ifname: ifname.to_string(),
            monitor_id,
        };
        match self
            .monitored_links
            .iter_mut()
            .find(|existing| existing.dev_id == dev_id)
        {
            Some(existing) => *existing = link,
            None => self.monitored_links.push(link),
        }
    }

    /// The static-default-route form of the link
    /// monitoring attachment (ED-15): the original's
    /// WAN monitor also watches static default routes
    /// (the tunnel egress case), resolving the route's
    /// own `monitorInternet`. A route that names a
    /// device attaches under that device (its setting
    /// is the more specific one and replaces the
    /// interface's own attachment); a route without a
    /// device is keyed by its tunnel in the original,
    /// and no reporting key exists for it here, so it
    /// is noted instead.
    fn note_route_monitor(&mut self, params: &Value, addr: &str, remove: bool) {
        if remove || addr != "0.0.0.0/0" {
            return;
        }
        match params.get("monitorInternet") {
            None | Some(Value::Null) => return,
            _ => {}
        }
        let dev_id = params
            .get("dev_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        match dev_id {
            Some(dev_id) => {
                let ifname = self
                    .ifaces
                    .iter()
                    .find(|iface| iface.dev_id == dev_id)
                    .map(|iface| iface.resolved_name.clone())
                    .unwrap_or_else(|| dev_id.to_string());
                self.note_monitor_attachment(params, dev_id, &ifname);
            }
            None => {
                self.notes.push(
                    "add-route 0.0.0.0/0: monitorInternet names a link monitor, but the route names no device to report state under; not monitored"
                        .to_string(),
                );
            }
        }
    }

    /// `add-lte`: in the original the verb is modem
    /// control end to end (validate the modem and the
    /// SIM, apply the slot configuration, connect to the
    /// provider). Under the kernel-delegation policy
    /// (AG-08) the agent still grows no modem tooling of
    /// its own; with the NetworkManager channel (AG-11)
    /// the verb's fork-model parameters (`apn`, `enable`,
    /// `pin`, `user`, `password`, `auth`, `metric`)
    /// become the same GSM connection the interface
    /// configuration renders — the two describe one
    /// bearer, and the verb upserts over it. A verb
    /// without an APN carries no bearer configuration and
    /// keeps the AG-08 policy answer.
    fn add_lte(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let has_apn = params
            .get("apn")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .is_some();
        if !has_apn {
            self.notes.push(format!(
                "add-lte {dev_id}: modem control is delegated to the kernel by design; no modem configuration is performed (the device is configured as a plain kernel interface by add-interface)"
            ));
            return Ok(());
        }
        // The kernel name: the interface table first (the
        // add-interface of the same set resolved it), then
        // the name resolution the set was translated with.
        let name = self
            .ifaces
            .iter()
            .find(|iface| iface.dev_id == dev_id)
            .map(|iface| iface.resolved_name.clone())
            .or_else(|| names.get(dev_id).cloned())
            .ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "add-lte {dev_id}: no interface name resolved for dev_id {dev_id}"
                ))
            })?;
        if self.nm_gsm_connection(dev_id, &name, params, params.get("metric"))? {
            self.notes.push(format!(
                "add-lte {dev_id}: bearer brought up through NetworkManager (AG-11)"
            ));
            if let Some(iface) = self.ifaces.iter_mut().find(|iface| iface.dev_id == dev_id) {
                iface.nm_managed = true;
            }
        } else {
            self.notes.push(format!(
                "add-lte {dev_id}: configuration is disabled; no NetworkManager connection is desired (AG-11)"
            ));
        }
        Ok(())
    }

    /// `remove-lte`: drops the desired GSM connection
    /// for the device from the plan; the applier's
    /// record retracts the created connection (AG-11).
    /// A device with no connection in this set is a
    /// no-op — the record convergence still removes a
    /// previously created one when the full set omits it.
    fn remove_lte(&mut self, params: &Value) {
        let dev_id = params.get("dev_id").and_then(Value::as_str).unwrap_or("");
        let before = self.nm_connections.len();
        self.nm_connections
            .retain(|conn| !(conn.dev_id == dev_id && conn.kind == crate::nm::NmKind::Gsm));
        if self.nm_connections.len() == before {
            self.notes.push(format!(
                "remove-lte {dev_id}: no NetworkManager connection in this set; teardown is derived from the previous plan by the applier"
            ));
        }
    }

    /// Whether this set carries any consumer of the
    /// cradle forwarding VRF (finding F71): a port or
    /// switch that joins it, or routing state rendered
    /// in its per-VRF form (static routes, OSPF, BGP,
    /// the default-route candidates the merge places
    /// under `static/vrf[fwd]`). This single predicate
    /// drives both halves of the document — the
    /// top-level declaration in `system_config` and the
    /// nested references in `routing_yaml` — because
    /// the two drifting apart is the defect: patch 204
    /// gated the declaration on ports/switches alone
    /// while `zebra_yaml` rendered the references
    /// unconditionally on the cradle plane, so an empty
    /// shape referenced a VRF it never declared (and a
    /// routing-only shape would have referenced one
    /// with no declaration either). An empty shape now
    /// renders neither half, so the declarative
    /// document withdraws the VRF whole; a routing-only
    /// shape renders both. `default_routes` is a
    /// `finish` local (operator defaults are drained
    /// out of `zebra_static` into it), so it rides in
    /// as an argument.
    fn forwarding_vrf_needed(
        &self,
        default_routes: &[crate::defaultroute::DefaultRouteCandidate],
    ) -> bool {
        self.dataplane == DataPlane::Cradle
            && (!self.ifaces.is_empty()
                || !self.switches.is_empty()
                || !self.zebra_static.is_empty()
                || self.has_zebra_ospf()
                || self.zebra_bgp.is_some()
                || !default_routes.is_empty())
    }

    /// Whether any OSPF state is accumulated for the
    /// zebra-rs document.
    fn has_zebra_ospf(&self) -> bool {
        self.zebra_ospf_router_id.is_some()
            || !self.zebra_ospf_redistribute.is_empty()
            || !self.zebra_ospf_areas.is_empty()
    }

    /// Composes the zebra-rs YAML document from the
    /// accumulated routing state, in the shape `vtyctl
    /// apply` accepts (prefix sets and policies first, then
    /// the router sections).
    fn zebra_yaml(
        &mut self,
        default_routes: &[crate::defaultroute::DefaultRouteCandidate],
    ) -> Vec<String> {
        // F66: on the cradle plane forwarding lives in
        // the `fwd` VRF so candidates never compete
        // with the management default in the default
        // VRF (admin distance made them unselected).
        // F71: the per-VRF form renders only when the
        // set carries a forwarding-VRF consumer, the
        // same predicate that gates the top-level
        // declaration, so references and declaration
        // always travel together.
        let vrf_form = self.forwarding_vrf_needed(default_routes);
        let vrf = crate::defaultroute::FORWARDING_VRF;
        let mut out: Vec<String> = Vec::new();
        if !self.zebra_prefix_sets.is_empty() {
            out.push("prefix-set:".to_string());
            for (name, prefixes) in &self.zebra_prefix_sets {
                out.push(format!("- name: {name}"));
                out.push("  prefixes:".to_string());
                for prefix in prefixes {
                    out.push(format!("  - prefix: {prefix}"));
                }
            }
        }
        if !self.zebra_policies.is_empty() {
            out.push("policy:".to_string());
            for (name, entries) in &self.zebra_policies {
                out.push(format!("- name: {name}"));
                out.push("  entry:".to_string());
                for (idx, entry) in entries.iter().enumerate() {
                    out.push(format!("  - number: {}", (idx + 1) * 10));
                    out.push(format!("    action: {}", entry.action));
                    if let Some(set) = &entry.prefix_set {
                        out.push("    match:".to_string());
                        out.push(format!("      prefix-set: {set}"));
                    }
                }
            }
        }
        let has_ospf = self.has_zebra_ospf();
        if self.zebra_static.is_empty() && !has_ospf && self.zebra_bgp.is_none() && !vrf_form {
            return out;
        }
        out.push("router:".to_string());
        if vrf_form || !self.zebra_static.is_empty() {
            // Per family (the zebra-rs model keys statics
            // under `router/static/{ipv4,ipv6}/route`):
            // an IPv6 prefix under the ipv4 list is not a
            // route zebra-rs can install. Routes sharing
            // a prefix group into one entry with several
            // nexthops -- the list is keyed by prefix, so
            // two gateway6 defaults (or operator ECMP
            // statics) as separate entries would collide.
            out.push("  static:".to_string());
            let pad = if vrf_form { "  " } else { "" };
            if vrf_form {
                out.push("    vrf:".to_string());
                out.push(format!("    - name: {vrf}"));
            }
            for (family, v6) in [("ipv4", false), ("ipv6", true)] {
                let routes: Vec<&StaticRoute> = self
                    .zebra_static
                    .iter()
                    .filter(|route| route.prefix.contains(':') == v6)
                    .collect();
                if routes.is_empty() {
                    continue;
                }
                out.push(format!("{pad}    {family}:"));
                out.push(format!("{pad}      route:"));
                let mut prefixes: Vec<&str> = Vec::new();
                for route in &routes {
                    if !prefixes.contains(&route.prefix.as_str()) {
                        prefixes.push(route.prefix.as_str());
                    }
                }
                for prefix in prefixes {
                    out.push(format!("{pad}      - prefix: {prefix}"));
                    out.push(format!("{pad}        nexthop:"));
                    for route in routes.iter().filter(|route| route.prefix == prefix) {
                        out.push(format!("{pad}        - address: {}", route.via));
                        // No interface leaf: the pinned
                        // zebra-rs static model rejects it
                        // (`unknown key interface`, F60
                        // probe); zebra resolves the
                        // egress from its FIB. The saved
                        // metric rides the nexthop (the
                        // model's per-nexthop metric,
                        // measured to install as the
                        // kernel route metric).
                        if route.metric != 0 {
                            out.push(format!("{pad}          metric: {}", route.metric));
                        }
                    }
                }
            }
        }
        if has_ospf {
            out.push("  ospf:".to_string());
            let pad = if vrf_form { "  " } else { "" };
            if vrf_form {
                out.push("    vrf:".to_string());
                out.push(format!("    - name: {vrf}"));
            }
            if let Some(router_id) = &self.zebra_ospf_router_id {
                out.push(format!("{pad}    router-id: {router_id}"));
            }
            if !self.zebra_ospf_redistribute.is_empty() {
                let mut protos: Vec<&String> = Vec::new();
                for proto in &self.zebra_ospf_redistribute {
                    // Per-VRF OSPF redistribute accepts
                    // connected/bgp only (F66 probe).
                    if vrf_form && proto != "connected" && proto != "bgp" {
                        self.notes.push(format!(
                            "ospf redistribute {proto}: no per-VRF form in zebra-rs; dropped on the cradle plane (F66)"
                        ));
                    } else {
                        protos.push(proto);
                    }
                }
                if !protos.is_empty() {
                    out.push(format!("{pad}    redistribute:"));
                    for proto in protos {
                        out.push(format!("{pad}      {proto}: {{}}"));
                    }
                }
            }
            if !self.zebra_ospf_areas.is_empty() {
                out.push(format!("{pad}    area:"));
                for (area, ifaces) in &self.zebra_ospf_areas {
                    out.push(format!("{pad}    - area-id: {area}"));
                    out.push(format!("{pad}      interface:"));
                    for iface in ifaces {
                        out.push(format!("{pad}      - if-name: {}", iface.if_name));
                        out.push(format!("{pad}        enabled: true"));
                        if let Some(network_type) = &iface.network_type {
                            out.push(format!("{pad}        network-type: {network_type}"));
                        }
                        if let Some(cost) = iface.cost {
                            if vrf_form {
                                self.notes.push(format!(
                                    "ospf interface {} cost {cost}: no per-VRF form in zebra-rs; dropped on the cradle plane (F66)",
                                    iface.if_name
                                ));
                            } else {
                                out.push(format!("        cost: {cost}"));
                            }
                        }
                    }
                }
            }
        }
        if let Some(bgp) = &self.zebra_bgp {
            if vrf_form {
                self.notes.push(
                    "bgp: per-VRF form on the cradle plane has no RD/RT configured; originated/redistributed export may drop and received-route installation is unverified (F66)".to_string(),
                );
            }
            out.push("  bgp:".to_string());
            out.push("    global:".to_string());
            out.push(format!("      as: {}", bgp.asn));
            if let Some(router_id) = &bgp.router_id {
                out.push(format!("      router-id: {router_id}"));
            }
            let pad = if vrf_form { "  " } else { "" };
            if vrf_form {
                out.push("    vrf:".to_string());
                out.push(format!("    - name: {vrf}"));
            }
            if !bgp.neighbors.is_empty() {
                out.push(format!("{pad}    neighbor:"));
                for neighbor in &bgp.neighbors {
                    out.push(format!("{pad}    - remote-address: {}", neighbor.ip));
                    out.push(format!("{pad}      afi-safi:"));
                    out.push(format!("{pad}      - name: ipv4"));
                    out.push(format!("{pad}        enabled: true"));
                    if !neighbor.inbound_filter.is_empty() || !neighbor.outbound_filter.is_empty() {
                        out.push(format!("{pad}        policy:"));
                        if !neighbor.inbound_filter.is_empty() {
                            out.push(format!("{pad}          in: {}", neighbor.inbound_filter));
                        }
                        if !neighbor.outbound_filter.is_empty() {
                            out.push(format!("{pad}          out: {}", neighbor.outbound_filter));
                        }
                    }
                    if !vrf_form {
                        out.push("      enabled: true".to_string());
                    }
                    out.push(format!("{pad}      remote-as: {}", neighbor.remote_asn));
                    out.push(format!("{pad}      disable-connected-check: {{}}"));
                    if neighbor.multi_hop > 1 {
                        out.push(format!("{pad}      ebgp-multihop: {}", neighbor.multi_hop));
                    }
                    if let Some(secret) = &neighbor.secret {
                        out.push(format!(
                            "{pad}      password: {}",
                            serde_json::to_string(secret).unwrap_or_default()
                        ));
                    }
                    if let Some(hold) = neighbor.hold {
                        out.push(format!("{pad}      timers:"));
                        out.push(format!("{pad}        hold-time: {hold}"));
                    }
                }
            }
            out.push(format!("{pad}    afi-safi:"));
            if vrf_form {
                out.push("        ipv4:".to_string());
            } else {
                out.push("    - name: ipv4".to_string());
            }
            if !bgp.networks.is_empty() {
                out.push(format!("{pad}      network:"));
                for prefix in &bgp.networks {
                    out.push(format!("{pad}      - prefix: {prefix}"));
                }
            }
            out.push(format!("{pad}      redistribute:"));
            // F63: the zebra-rs redistribute model
            // has no `kernel` source (connected /
            // static / isis / ospf only, measured on
            // 26.12.1 and 26.12.4); connected is the
            // closest form, with the semantic
            // difference noted at translation time.
            out.push(format!("{pad}        connected: {{}}"));
            out.push(format!("{pad}        static: {{}}"));
            if bgp.redistribute_ospf {
                out.push(format!("{pad}        ospf: {{}}"));
            }
        }
        out
    }

    /// Resolves every static route's interface binding
    /// against the resulting set. Interface and tunnel
    /// verbs may arrive after the route verb, so this runs
    /// in `finish`:
    ///
    /// - a tunnel-device reference (`fwvx<N>` / `fwg<N>`)
    ///   resolves to that tunnel's routing host, and is
    ///   refused as an unknown dev_id when the set carries
    ///   no such tunnel (F15);
    /// - an unbound gateway inside a connected subnet is
    ///   pinned to that subnet's host interface (F5);
    /// - a gateway explicitly bound to an interface whose
    ///   connected subnet does not contain it, while
    ///   another connected subnet of the set does, is
    ///   rebound to that subnet's host: the management
    ///   workflow binds a tunnel route to the physical WAN
    ///   (the only interface it offers), and the resulting
    ///   `ip route <prefix> <tunnel-peer> <wan>` never
    ///   installs because the nexthop is not on the WAN
    ///   subnet (F15). The rebind is noted, never silent.
    ///
    /// Gateways outside every connected subnet keep their
    /// explicit binding (an on-link intent) or stay
    /// unbound for the real target's management-route
    /// preflight (it refuses a resolution leaving via the
    /// management interface). Bindings only ever name
    /// interfaces and tunnels of the resulting set, so a
    /// rebind can never resolve via management.
    fn bind_static_routes(&mut self) -> Result<(), EdgeError> {
        let mut connected: Vec<(String, String)> = Vec::new();
        for iface in &self.ifaces {
            if let Some(cidr) = &iface.addr_cidr {
                connected.push((cidr.clone(), iface.host_name.clone()));
            }
            if let Some(cidr) = &iface.addr6_cidr {
                connected.push((cidr.clone(), iface.host_name.clone()));
            }
        }
        for tunnel in &self.tunnels {
            connected.push((tunnel.loop0_addr.clone(), tunnel.routing_host.clone()));
        }
        let mut notes = Vec::new();
        for route in self
            .frr_routes
            .iter_mut()
            .chain(self.zebra_static.iter_mut())
        {
            if let Some(dev_ref) = route.tunnel_ref.take() {
                let number = tunnel_ref_number(&dev_ref).unwrap_or_default();
                let Some(tunnel) = self.tunnels.iter().find(|tunnel| tunnel.id == number) else {
                    return Err(EdgeError::Invalid(format!("unknown dev_id {dev_ref}")));
                };
                if tunnel.routing_host != dev_ref {
                    notes.push(format!(
                        "add-route {}: tunnel device {dev_ref} resolves to {} on this data plane",
                        route.prefix, tunnel.routing_host
                    ));
                }
                route.host = Some(tunnel.routing_host.clone());
            }
            if route.via.is_empty() {
                continue;
            }
            let Ok(via) = route.via.parse::<std::net::IpAddr>() else {
                continue;
            };
            let Some((_, connected_host)) =
                connected.iter().find(|(cidr, _)| cidr_contains(cidr, via))
            else {
                continue;
            };
            match &route.host {
                None => route.host = Some(connected_host.clone()),
                Some(host) if host != connected_host => {
                    // The explicit binding stands only when
                    // the gateway is also on that interface's
                    // connected subnet (overlapping subnets:
                    // the operator's choice wins).
                    let on_explicit = connected
                        .iter()
                        .any(|(cidr, name)| name == host && cidr_contains(cidr, via));
                    if !on_explicit {
                        notes.push(format!(
                            "add-route {}: gateway {} is not on the connected subnet of {host}; binding to {connected_host} instead",
                            route.prefix, route.via
                        ));
                        route.host = Some(connected_host.clone());
                    }
                }
                Some(_) => {}
            }
        }
        self.notes.extend(notes);
        Ok(())
    }

    /// F57 silent-drop audit: a multilink rule whose
    /// classification family has no link of that family
    /// behind any of its labels can never steer — every
    /// plane falls back (the VPP policy6 counters showed
    /// matched == fallback with applied 0 in tranche 23,
    /// and the kernel form installed no `ip -6` rule at
    /// all, both under an apply that returned success).
    /// Since F57 stage 2 a WAN interface carrying
    /// `gateway6` renders its IPv6 link (`{dev_id}#v6`)
    /// beside the IPv4 one, and this audit reads it
    /// like any other link line: a rule with a v6 link
    /// behind its labels is steerable and not noted.
    /// An `addr6` interface without `gateway6` still
    /// renders only its IPv4 link (the original shape),
    /// and what must not happen then is silence. The
    /// audit reads the plan's own API
    /// lines (link adds, the `ml-<rule>` ACLs, policy
    /// rules), so it covers every link producer
    /// (interface, tunnel) on every plane and does not
    /// depend on request order in the set. A `via ?`
    /// link is IPv4: downstream it programs as 0.0.0.0.
    fn note_unsteerable_multilink_rules(&mut self) {
        // Label name -> (has an IPv4 link, has an IPv6 link).
        let mut link_families: HashMap<String, (bool, bool)> = HashMap::new();
        // ACL tag -> destination token of its first entry.
        let mut acl_dst: HashMap<String, String> = HashMap::new();
        for line in &self.vpp_api {
            let toks: Vec<&str> = line.split_whitespace().collect();
            match toks.as_slice() {
                ["multilink", "link", "add", _key, "labels", labels, "via", via, "if", _name] => {
                    let v6 = via.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_ipv6());
                    for label in labels.split(',').filter(|label| !label.is_empty()) {
                        let entry = link_families.entry(label.to_string()).or_default();
                        if v6 {
                            entry.1 = true;
                        } else {
                            entry.0 = true;
                        }
                    }
                }
                ["acl", tag, _permit, "src", _src, "sport", _sport, "dst", dst, ..] => {
                    acl_dst
                        .entry(tag.to_string())
                        .or_insert_with(|| dst.to_string());
                }
                _ => {}
            }
        }
        let mut notes = Vec::new();
        for line in &self.vpp_api {
            let toks: Vec<&str> = line.split_whitespace().collect();
            let ["multilink", "policy", "rule", id, ..] = toks.as_slice() else {
                continue;
            };
            let field = |key: &str| {
                toks.windows(2)
                    .find(|pair| pair[0] == key)
                    .map(|pair| pair[1])
            };
            let (Some(tag), Some(groups)) = (field("acl"), field("groups")) else {
                continue;
            };
            let Some(dst) = acl_dst.get(tag) else {
                continue;
            };
            let labels: Vec<&str> = groups
                .split(';')
                .filter_map(|group| group.split_once(':').map(|(_, names)| names))
                .flat_map(|names| names.split(','))
                .filter(|label| !label.is_empty())
                .collect();
            // `dst any` classifies both families.
            let families: &[bool] = if dst == "any" {
                &[false, true]
            } else if dst.contains(':') {
                &[true]
            } else {
                &[false]
            };
            for &v6 in families {
                let steerable = labels.iter().any(|label| {
                    link_families
                        .get(*label)
                        .is_some_and(|(has_v4, has_v6)| if v6 { *has_v6 } else { *has_v4 })
                });
                if steerable {
                    continue;
                }
                let family = if v6 { "IPv6" } else { "IPv4" };
                let fallback = if field("fallback") == Some("drop") {
                    "matched traffic is dropped by the rule's fallback"
                } else {
                    "matched traffic falls back to plain destination routing"
                };
                notes.push(format!(
                    "add-multilink-policy rule {id}: no {family} multilink link behind labels [{}] in this configuration set, so the rule cannot steer {family} traffic to {dst}; {fallback} (F57)",
                    labels.join(",")
                ));
            }
        }
        self.notes.extend(notes);
    }

    /// Derives the default-route candidate set (F60)
    /// from the bound static routes and the interface
    /// table, removing operator default routes from the
    /// routing-daemon lists: defaults compete as
    /// candidates by metric on every plane, so an
    /// operator `::/0` no longer suppresses the
    /// gateway6 candidates (the tranche-24 posture) and
    /// a WAN gateway finally derives the IPv4 default
    /// the original's netplan rendering always made.
    /// Returns the candidates and the kernel forwarding
    /// ingress interfaces.
    fn derive_default_routes(
        &mut self,
    ) -> Result<(Vec<crate::defaultroute::DefaultRouteCandidate>, Vec<String>), EdgeError> {
        use crate::defaultroute::{
            default_family, DefaultRouteCandidate, DefaultRouteFamily, DefaultRouteOrigin,
        };
        let mut candidates: Vec<DefaultRouteCandidate> = Vec::new();
        let mut push = |candidate: DefaultRouteCandidate, notes: &mut Vec<String>| {
            if let Some(existing) = candidates
                .iter_mut()
                .find(|seen| seen.key() == candidate.key())
            {
                if existing.metric != candidate.metric
                    || existing.monitored != candidate.monitored
                    || existing.monitor_id != candidate.monitor_id
                {
                    notes.push(format!(
                        "default-route candidate {} is configured twice with different metric/monitor settings; keeping metric {}",
                        candidate.key(),
                        existing.metric.min(candidate.metric)
                    ));
                    existing.metric = existing.metric.min(candidate.metric);
                    existing.monitored |= candidate.monitored;
                    if existing.monitor_id.is_none() {
                        existing.monitor_id = candidate.monitor_id;
                    }
                }
                return;
            }
            candidates.push(candidate);
        };
        let mut notes: Vec<String> = Vec::new();
        // Operator default routes, bound by
        // `bind_static_routes` above.
        let mut operator: Vec<StaticRoute> = Vec::new();
        for routes in [&mut self.frr_routes, &mut self.zebra_static] {
            let mut kept = Vec::new();
            for route in routes.drain(..) {
                if default_family(&route.prefix).is_some() {
                    if !route.remove {
                        operator.push(route);
                    }
                } else {
                    kept.push(route);
                }
            }
            *routes = kept;
        }
        for route in operator {
            let family = default_family(&route.prefix).expect("checked above");
            let (interface, host_interface, dev_id) = match &route.host {
                Some(host) => {
                    if let Some(iface) = self.ifaces.iter().find(|iface| &iface.host_name == host) {
                        (
                            iface.resolved_name.clone(),
                            Some(iface.host_name.clone()),
                            route.dev_id.clone().unwrap_or_else(|| iface.dev_id.clone()),
                        )
                    } else if let Some(tunnel) = self
                        .tunnels
                        .iter()
                        .find(|tunnel| &tunnel.routing_host == host)
                    {
                        let interface = if self.dataplane.uses_vpp() {
                            tunnel.loop0.clone()
                        } else {
                            tunnel.routing_host.clone()
                        };
                        (
                            interface,
                            Some(tunnel.routing_host.clone()),
                            route
                                .dev_id
                                .clone()
                                .unwrap_or_else(|| tunnel.routing_host.clone()),
                        )
                    } else {
                        (
                            host.clone(),
                            Some(host.clone()),
                            route.dev_id.clone().unwrap_or_default(),
                        )
                    }
                }
                None => (
                    String::new(),
                    None,
                    route.dev_id.clone().unwrap_or_default(),
                ),
            };
            push(
                DefaultRouteCandidate {
                    family,
                    origin: DefaultRouteOrigin::Operator,
                    dev_id,
                    nexthop: if !route.via.is_empty() {
                        Some(route.via.clone())
                    } else if family == DefaultRouteFamily::Ipv4 {
                        // Tunnel-bound default without a
                        // via: the peer end of the routing
                        // loopback /31 is the nexthop.
                        self.tunnels
                            .iter()
                            .find(|tunnel| {
                                tunnel.loop0 == interface || tunnel.routing_host == interface
                            })
                            .and_then(|tunnel| {
                                tunnel
                                    .loop0_addr
                                    .split('/')
                                    .next()
                                    .and_then(|addr| addr.parse::<std::net::Ipv4Addr>().ok())
                                    .map(|addr| {
                                        std::net::Ipv4Addr::from(u32::from(addr) ^ 1).to_string()
                                    })
                            })
                    } else {
                        None
                    },
                    interface,
                    host_interface,
                    metric: route.metric,
                    monitor_id: route.monitor_id.clone(),
                    monitored: route.monitored,
                },
                &mut notes,
            );
        }
        // WAN interface candidates.
        for iface in &self.ifaces {
            if iface.iface_type != "WAN" || iface.edge_loopback {
                continue;
            }
            if iface.switch_member {
                if iface.gateway.is_some() || iface.gateway6.is_some() || iface.dhcp {
                    // F73: with the bridge carrying the
                    // members' addr6 the disclosure names
                    // it; the candidate still does not
                    // render for a member.
                    let bridge_addr6 = iface.addr_cidr.as_deref().and_then(|addr| {
                        self.switches
                            .iter()
                            .find(|switch| switch.addr == addr)
                            .and_then(|switch| switch.addr6.clone())
                    });
                    notes.push(match bridge_addr6 {
                        Some(addr6) => format!(
                            "add-interface {}: WAN gateway on a switch member renders no default-route candidate — the bridge carries the address and addr6 {addr6} on the BVI (F60/F73)",
                            iface.dev_id
                        ),
                        None => format!(
                            "add-interface {}: WAN gateway on a switch member renders no default-route candidate — the bridge rendering carries the address on the BVI (F60)",
                            iface.dev_id
                        ),
                    });
                }
                continue;
            }
            let monitor = self
                .monitored_links
                .iter()
                .find(|link| link.dev_id == iface.dev_id);
            let monitored = monitor.is_some();
            let monitor_id = monitor.and_then(|link| link.monitor_id.clone());
            let derives_candidate = iface.dhcp
                || iface.gateway.is_some()
                || iface.gateway6.is_some()
                || iface.addr6_cidr.is_some();
            let metric = match iface.metric {
                Some(metric) => metric,
                None => {
                    if derives_candidate {
                        notes.push(format!(
                            "add-interface {}: no WAN metric in the set; default-route candidates use metric 100 (the backend auto-assigns 100 steps)",
                            iface.dev_id
                        ));
                    }
                    100
                }
            };
            let host_interface = Some(iface.host_name.clone());
            let wan_candidate = |family, origin, nexthop| DefaultRouteCandidate {
                family,
                origin,
                dev_id: iface.dev_id.clone(),
                nexthop,
                interface: iface.resolved_name.clone(),
                host_interface: host_interface.clone(),
                metric,
                monitor_id: monitor_id.clone(),
                monitored,
            };
            if iface.dhcp {
                if iface.gateway.is_some() {
                    notes.push(format!(
                        "add-interface {}: DHCP WAN also carries a static gateway; the learned DHCP gateway is the default-route candidate and the static value is ignored",
                        iface.dev_id
                    ));
                }
                let origin = if iface.nm_managed {
                    DefaultRouteOrigin::NetworkManager
                } else {
                    DefaultRouteOrigin::Dhcp
                };
                push(
                    wan_candidate(DefaultRouteFamily::Ipv4, origin, None),
                    &mut notes,
                );
            } else if let Some(gateway) = &iface.gateway {
                push(
                    wan_candidate(
                        DefaultRouteFamily::Ipv4,
                        DefaultRouteOrigin::StaticWan,
                        Some(gateway.clone()),
                    ),
                    &mut notes,
                );
            }
            if let Some(gateway6) = &iface.gateway6 {
                push(
                    wan_candidate(
                        DefaultRouteFamily::Ipv6,
                        DefaultRouteOrigin::StaticWan,
                        Some(gateway6.clone()),
                    ),
                    &mut notes,
                );
            } else if iface.addr6_cidr.is_some() || iface.dhcp {
                // RA/DHCPv6 learning is designated only
                // where the WAN carries IPv6 addressing
                // intent; a gateway6 WAN never also takes
                // its RA default as a candidate.
                let origin = if iface.nm_managed {
                    DefaultRouteOrigin::NetworkManager
                } else {
                    DefaultRouteOrigin::Ra
                };
                push(
                    wan_candidate(DefaultRouteFamily::Ipv6, origin, None),
                    &mut notes,
                );
            }
        }
        candidates.sort_by_key(|candidate| (candidate.family, candidate.metric, candidate.key()));
        let has_wan = self
            .ifaces
            .iter()
            .any(|iface| iface.iface_type == "WAN" && !iface.edge_loopback);
        if has_wan
            && !candidates
                .iter()
                .any(|candidate| candidate.family == DefaultRouteFamily::Ipv4)
        {
            notes.push(
                "no IPv4 default-route candidate in this set (no WAN gateway, DHCP WAN or operator 0.0.0.0/0); plain DIA fallback has no IPv4 default"
                    .to_string(),
            );
        }
        let wants_v6 = self.ifaces.iter().any(|iface| {
            iface.iface_type == "WAN" && (iface.addr6_cidr.is_some() || iface.gateway6.is_some())
        });
        if wants_v6
            && !candidates
                .iter()
                .any(|candidate| candidate.family == DefaultRouteFamily::Ipv6)
        {
            notes.push(
                "no IPv6 default-route candidate in this set (no gateway6, RA-designated WAN or operator ::/0); plain DIA fallback has no IPv6 default"
                    .to_string(),
            );
        }
        self.notes.extend(notes);
        let forwarding_interfaces = if self.dataplane == DataPlane::Kernel {
            let mut ingress: Vec<String> = Vec::new();
            for iface in &self.ifaces {
                if iface.iface_type.eq_ignore_ascii_case("LAN") && !iface.edge_loopback {
                    ingress.push(iface.resolved_name.clone());
                }
            }
            for tunnel in &self.tunnels {
                ingress.push(tunnel.routing_host.clone());
            }
            ingress.sort();
            ingress.dedup();
            ingress
        } else {
            Vec::new()
        };
        // Tunnel-default recursion preflight (F60): a
        // default candidate egressing a tunnel must not
        // capture the tunnel's own outer endpoint. The
        // endpoint needs a covering connected subnet or
        // a non-default static route; otherwise the
        // outer packet recurses into the tunnel.
        for tunnel in &self.tunnels {
            let tunnel_default = candidates.iter().any(|candidate| {
                candidate.origin == DefaultRouteOrigin::Operator
                    && (candidate.interface == tunnel.loop0
                        || candidate.interface == tunnel.routing_host)
            });
            if !tunnel_default {
                continue;
            }
            let endpoint = tunnel
                .gre_delete
                .as_ref()
                .map(|(_, dst)| dst.clone())
                .or_else(|| tunnel.vxlan_delete.as_ref().map(|(_, dst, _)| dst.clone()))
                .or_else(|| tunnel.kernel_sa.as_ref().map(|(_, dst, _, _)| dst.clone()));
            let Some(endpoint) = endpoint else { continue };
            let Ok(endpoint_addr) = endpoint.parse::<std::net::IpAddr>() else {
                continue;
            };
            let connected = self.ifaces.iter().any(|iface| {
                [&iface.addr_cidr, &iface.addr6_cidr]
                    .into_iter()
                    .flatten()
                    .any(|cidr| cidr_contains(cidr, endpoint_addr))
            });
            let covered = self
                .frr_routes
                .iter()
                .chain(self.zebra_static.iter())
                .any(|route| {
                    !route.remove
                        && default_family(&route.prefix).is_none()
                        && cidr_contains(&route.prefix, endpoint_addr)
                });
            if !connected && !covered {
                return Err(EdgeError::Invalid(format!(
                    "add-route default via tunnel {}: outer endpoint {endpoint} has no covering connected subnet or non-default static route; the tunnel default would recurse — add a host route for {endpoint} via the WAN gateway",
                    tunnel.routing_host
                )));
            }
        }
        Ok((candidates, forwarding_interfaces))
    }

    fn finish(mut self) -> Result<EdgePlan, EdgeError> {
        self.bind_static_routes()?;
        let (default_routes, forwarding_interfaces) = self.derive_default_routes()?;
        self.note_unsteerable_multilink_rules();
        // Application identification (ED-11) renders
        // here, with the set's QoS state complete (the
        // DSCP derivation reads the traffic map and the
        // queues' rewrites regardless of verb order);
        // the same step settles the deferred QoS
        // degradation notes of patches 47/60.
        self.render_application_identification();
        // Local interfaces' routing announcements (AG-05)
        // are decided now, with the set's routing state
        // complete: OSPF announces into area 0.0.0.0, as the
        // original's create does; a BGP announcement needs
        // a BGP configuration in the same set to attach to
        // (the original announces against its live daemon
        // unconditionally — here, with none, the skip is
        // noted instead).
        let announce = std::mem::take(&mut self.local_announce);
        for item in announce {
            if item.ospf {
                if self.plane == ControlPlane::ZebraRs {
                    self.zebra_ospf_add_iface(
                        "0.0.0.0",
                        ZebraOspfIface {
                            if_name: item.host_name.clone(),
                            network_type: None,
                            cost: None,
                        },
                    );
                } else {
                    self.frr_ospf
                        .push(format!(" network {} area 0.0.0.0", item.addr_cidr));
                }
            }
            if item.bgp {
                let skipped = format!(
                    "local interface {}: BGP announcement of {} skipped — no BGP configuration in this set",
                    item.host_name, item.addr_cidr
                );
                if self.plane == ControlPlane::ZebraRs {
                    match &mut self.zebra_bgp {
                        Some(bgp) => bgp.networks.push(item.addr_cidr.clone()),
                        None => self.notes.push(skipped),
                    }
                } else if self.frr_bgp_asn.is_some() {
                    self.frr_bgp.push(format!("  network {}", item.addr_cidr));
                } else {
                    self.notes.push(skipped);
                }
            }
        }
        let mut vpp_cli = std::mem::take(&mut self.vpp_cli);
        let mut vpp_api = std::mem::take(&mut self.vpp_api);
        let host_config = std::mem::take(&mut self.host_config);
        let mut host_commands = std::mem::take(&mut self.host_commands);
        let mut notes = std::mem::take(&mut self.notes);
        // Link monitors (ED-15): an attachment naming a
        // definition the set does not carry falls back
        // to the built-in defaults at runtime — the
        // original's WAN monitor behaves the same way
        // (it logs the miss and uses its defaults) — and
        // the fallback is disclosed here.
        let link_monitors = std::mem::take(&mut self.link_monitors);
        let monitored_links = std::mem::take(&mut self.monitored_links);
        let healing_policies = std::mem::take(&mut self.healing_policies);
        let nm_connections = std::mem::take(&mut self.nm_connections);
        // Statistics counter sources (F7): every physical
        // interface keyed by devId and every tunnel keyed
        // by tunnel number, naming the device that
        // carries its counters on this data plane. Edge
        // loopbacks are skipped — the original's stats
        // likewise excluded loopback interfaces, and a
        // logical interface's counters would double-count
        // the physical path under it.
        let mut stat_interfaces: Vec<StatInterface> = Vec::new();
        // The typed physical-interface records (ED-18a
        // step 2), derived beside the statistics sources
        // from the same table and with the same Edge
        // Loopback exclusion.
        let mut physical_interfaces: Vec<PlanInterface> = Vec::new();
        for iface in &self.ifaces {
            if iface.edge_loopback {
                continue;
            }
            stat_interfaces.push(StatInterface {
                key: iface.dev_id.clone(),
                tunnel: false,
                device: iface.resolved_name.clone(),
                kernel: iface.kernel_owned || !self.dataplane.uses_vpp(),
            });
            physical_interfaces.push(PlanInterface {
                dev_id: iface.dev_id.clone(),
                iface_type: iface.iface_type.clone(),
                resolved_name: iface.resolved_name.clone(),
                kernel_owned: iface.kernel_owned,
            });
        }
        for tunnel in &self.tunnels {
            stat_interfaces.push(StatInterface {
                key: tunnel.id.to_string(),
                tunnel: true,
                device: tunnel.vxlan.clone(),
                kernel: !self.dataplane.uses_vpp(),
            });
        }
        for link in &monitored_links {
            if let Some(id) = &link.monitor_id {
                if !link_monitors.iter().any(|def| &def.id == id) {
                    notes.push(format!(
                        "add-interface {}: monitorInternet names link monitor {id}, which this set does not carry; the built-in monitoring defaults apply",
                        link.dev_id
                    ));
                }
            }
        }
        // The strongSwan configuration file (ED-10) is
        // assembled here, once the set's IKEv2 tunnels
        // are all known: one include file holding every
        // connection and secret, provisioned ahead of
        // the per-tunnel certificate files.
        let mut host_files = std::mem::take(&mut self.host_files);
        if !self.swanctl_connections.is_empty() {
            let mut content = String::new();
            content.push_str(
                "# Managed by reflexion-agent: the kernel-family IKEv2\n\
                 # tunnels of the applied configuration, in swanctl.conf\n\
                 # syntax. The applier rewrites this file when the plan\n\
                 # changes it and removes it with the last tunnel.\n",
            );
            content.push_str("connections {\n");
            for block in &self.swanctl_connections {
                content.push_str(block);
            }
            content.push_str("}\n");
            if !self.swanctl_secrets.is_empty() {
                content.push_str("secrets {\n");
                for block in &self.swanctl_secrets {
                    content.push_str(block);
                }
                content.push_str("}\n");
            }
            host_files.insert(
                0,
                HostFile {
                    path: SWANCTL_CONF_PATH.to_string(),
                    mode: 0o600,
                    content,
                },
            );
        }
        let mut system_config = Vec::new();
        let mut cradle_punt = crate::cradlepunt::CradlePunt::default();
        if !self.dataplane.uses_vpp() {
            // Kernel-family data planes forward without
            // VPP: interface addressing moves to host `ip`
            // commands against the resolved interface
            // names, and the constructs with no kernel
            // equivalent are counted in the notes, never
            // dropped silently. Local interfaces'
            // device-creation lines lead: a device must
            // exist before it is addressed.
            let mut ip_cmds = std::mem::take(&mut self.local_creates);
            // Routed forwarding (F3): the kernel forwards
            // only when told to, and nothing told it — a
            // LAN/WAN set, tunnels or static routes all
            // silently black-holed transit traffic while
            // the edge itself answered. The plan carries
            // the sysctl intent; the real target records
            // the prior value and restores it on
            // retraction (the agent owns the runtime
            // value while the plan requires it, Ansible
            // owns the persistent baseline — it does not
            // fight an operator value it did not set).
            // IPv6 forwarding follows the same rule when
            // the set carries IPv6 addressing or routes.
            let has_lan = self.ifaces.iter().any(|iface| iface.iface_type == "LAN");
            let has_wan = self.ifaces.iter().any(|iface| iface.iface_type == "WAN");
            let routed = (has_lan && has_wan)
                || !self.tunnels.is_empty()
                || !self.frr_routes.is_empty()
                || !self.zebra_static.is_empty();
            let has_v4 = self.ifaces.iter().any(|iface| iface.addr_cidr.is_some())
                || !self.tunnels.is_empty()
                || self
                    .frr_routes
                    .iter()
                    .chain(self.zebra_static.iter())
                    .any(|route| !route.prefix.contains(':'));
            let has_v6 = self.ifaces.iter().any(|iface| iface.addr6_cidr.is_some())
                || self
                    .frr_routes
                    .iter()
                    .chain(self.zebra_static.iter())
                    .any(|route| route.prefix.contains(':'));
            let mut sysctl_cmds: Vec<String> = Vec::new();
            if routed && has_v4 {
                sysctl_cmds.push("sysctl -w net.ipv4.ip_forward=1".to_string());
            }
            if routed && has_v6 {
                sysctl_cmds.push("sysctl -w net.ipv6.conf.all.forwarding=1".to_string());
            }
            sysctl_cmds.extend(ip_cmds);
            ip_cmds = sysctl_cmds;
            for iface in &self.ifaces {
                if iface.kernel_owned || iface.edge_loopback {
                    // Addressed and raised by their own
                    // host commands already.
                    continue;
                }
                if iface.addr_programmed {
                    if let Some(cidr) = &iface.addr_cidr {
                        ip_cmds.push(format!("ip address add {cidr} dev {}", iface.resolved_name));
                    }
                }
                // F3: addr6 was parsed and stored but
                // never programmed on kernel-family
                // planes (only the IPv4 line rendered).
                // F67: it renders independently of the
                // IPv4 side, so a DHCP WAN keeps its
                // static IPv6 address.
                if iface.addr6_programmed {
                    if let Some(cidr) = &iface.addr6_cidr {
                        ip_cmds.push(format!("ip address add {cidr} dev {}", iface.resolved_name));
                    }
                } else if let Some(cidr) = &iface.addr6_cidr {
                    // A switch member's addresses live on
                    // the bridge. When the bridge carries
                    // the same addr6 (F73) it is
                    // programmed there and there is
                    // nothing to disclose; otherwise
                    // disclose instead of dropping
                    // silently. The kernel plane renders
                    // no bridge at all (the per-switch
                    // note below names that residue), so
                    // its disclosure says so.
                    let carried = self.dataplane == DataPlane::Cradle
                        && self.plane == ControlPlane::ZebraRs
                        && iface.addr_cidr.as_deref().is_some_and(|addr| {
                            self.switches.iter().any(|switch| {
                                switch.addr == addr
                                    && switch.addr6.as_deref()
                                        == canonical_ipv6_cidr(cidr).as_deref()
                            })
                        });
                    if iface.addr_cidr.is_some() && !carried {
                        notes.push(if self.dataplane == DataPlane::Kernel {
                            format!(
                                "add-interface {}: addr6 {cidr} is not programmed — the interface is a switch member and the kernel data plane renders no bridge to carry it (F73 parity residue)",
                                iface.dev_id
                            )
                        } else {
                            format!(
                                "add-interface {}: addr6 {cidr} is not programmed — the interface is a switch member and the bridge rendering carries no IPv6 address",
                                iface.dev_id
                            )
                        });
                    }
                }
                // F47: the saved MTU on the kernel device
                // itself — the kernel-family form of the
                // VPP interface + linux-cp pair rendering.
                ip_cmds.push(format!(
                    "ip link set dev {} mtu {}",
                    iface.resolved_name, iface.mtu
                ));
                ip_cmds.push(format!("ip link set dev {} up", iface.resolved_name));
            }
            if self.dataplane == DataPlane::Kernel {
                // F73 parity residue, named: the kernel
                // plane renders no switch bridge at all
                // (the VPP bridge-domain lines are counted
                // below, not generated), so a bridge
                // group's addresses — IPv4 and the F73
                // addr6 alike — have nowhere to land on
                // this plane. Implementing the kernel
                // bridge (br<N> + enslavement + addresses)
                // is a separate residue, not this patch.
                for switch in &self.switches {
                    notes.push(match &switch.addr6 {
                        Some(addr6) => format!(
                            "add-switch {}: kernel data plane: the switch bridge is not rendered on this data plane, so the bridge address and addr6 {addr6} are not programmed (F73 parity residue)",
                            switch.addr
                        ),
                        None => format!(
                            "add-switch {}: kernel data plane: the switch bridge is not rendered on this data plane, so the bridge address is not programmed (F73 parity residue)",
                            switch.addr
                        ),
                    });
                }
            }
            // On the kernel-family data planes the
            // multilink lines are not VPP operations:
            // they are the route-steering target's input
            // (ED-07 kernel, ED-08 cradle) and stay in
            // the plan's API section, where that target
            // parses them exactly as the VPP multilink
            // target parses them on VPP planes. Only the
            // remaining VPP-shaped lines are counted as
            // not generated.
            let (kept_api, dropped_api) =
                if matches!(self.dataplane, DataPlane::Kernel | DataPlane::Cradle) {
                    let mut kept = Vec::new();
                    let mut dropped = 0usize;
                    for line in std::mem::take(&mut vpp_api) {
                        if is_multilink_plan_line(&line) {
                            kept.push(line);
                        } else {
                            dropped += 1;
                        }
                    }
                    (kept, dropped)
                } else {
                    (Vec::new(), vpp_api.len())
                };
            if !vpp_cli.is_empty() || dropped_api > 0 {
                notes.push(format!(
                    "dataplane {}: {} VPP CLI lines and {} VPP API operations not generated (some constructs have no equivalent on this data plane)",
                    self.dataplane.as_str(),
                    vpp_cli.len(),
                    dropped_api
                ));
            }
            vpp_cli = Vec::new();
            vpp_api = kept_api;
            ip_cmds.extend(host_commands);
            host_commands = ip_cmds;
            // General outbound NAT (F4): a WAN interface
            // NATs LAN traffic unless `wanNatEnabled` is
            // false — the original edge's default, which
            // its backend never overrides. Nothing
            // generated it on kernel-family planes, so
            // LAN sources left untranslated. The rule is
            // scoped to each LAN subnet and bound to the
            // WAN interface by name; it lands after the
            // firewall/LAN-NAT rules already in the plan,
            // so the specific 1:1/port-forward translations
            // keep precedence in the postrouting chain.
            // The real target refuses a masquerade bound
            // to the management interface.
            let lan_subnets: Vec<String> = self
                .ifaces
                .iter()
                .filter(|iface| iface.iface_type == "LAN" && !iface.edge_loopback)
                .filter_map(|iface| iface.addr_cidr.as_deref().and_then(subnet_of))
                .collect();
            let mut masquerade_rules: Vec<String> = Vec::new();
            for iface in &self.ifaces {
                if iface.iface_type != "WAN" || !iface.wan_nat_enabled {
                    continue;
                }
                if lan_subnets.is_empty() {
                    notes.push(format!(
                        "add-interface {}: WAN NAT is enabled but the set carries no LAN subnet to translate; no masquerade generated",
                        iface.dev_id
                    ));
                    continue;
                }
                for subnet in &lan_subnets {
                    if let Some(pool) = iface.wan_nat_addresses.first() {
                        masquerade_rules.push(format!(
                            "nft add rule ip reflexion postrouting oifname \"{}\" ip saddr {subnet} snat to {pool}",
                            iface.resolved_name
                        ));
                    } else {
                        masquerade_rules.push(format!(
                            "nft add rule ip reflexion postrouting oifname \"{}\" ip saddr {subnet} masquerade",
                            iface.resolved_name
                        ));
                    }
                }
                if iface.wan_nat_addresses.len() > 1 {
                    notes.push(format!(
                        "add-interface {}: {} wanNatAddresses pool addresses are not generated on this data plane (the first is the SNAT source; a pool range is not rendered)",
                        iface.dev_id,
                        iface.wan_nat_addresses.len() - 1
                    ));
                }
            }
            if !masquerade_rules.is_empty() {
                if self.dataplane == DataPlane::Cradle {
                    notes.push(format!(
                        "WAN NAT: cradle data plane: the {} masquerade rule(s) render into the host nftables table and routed IPv4 punts to the kernel stack to traverse it (F76 bridge: tranche 35 LAN source left untranslated; tranche 36 proved masquerade translation under the punt); product code is live-unproven until re-verification, so masquerade alone remains disclosed-and-watched by maintainer decision 2026-12-27 and this note is not yet a working-translation claim; cradle's NAT is not used (immature for router use — phase5-dataplane-comparison.md)",
                        masquerade_rules.len()
                    ));
                }
                if !self.nft_nat_done {
                    self.nft_nat_done = true;
                    if !self.nft_table_done {
                        self.nft_table_done = true;
                        host_commands.push("nft add table ip reflexion".to_string());
                    }
                    host_commands.push(
                        "nft add chain ip reflexion prerouting { type nat hook prerouting priority -100 ; }"
                            .to_string(),
                    );
                    host_commands.push(
                        "nft add chain ip reflexion postrouting { type nat hook postrouting priority 100 ; }"
                            .to_string(),
                    );
                }
                host_commands.extend(masquerade_rules);
            }
        } else {
            // VPP planes, general outbound NAT (F4): the
            // same WAN-NAT default the original edge
            // applies at add-interface -- the NAT44
            // output registration (postrouting in2out
            // plus the out2in arc, F86/F87) on each
            // NAT-enabled WAN, and the WAN interface
            // address in the NAT pool. The feature-out
            // registration is not rendered beside it: it
            // does not enable postrouting, and the two
            // registrations are mutually exclusive in
            // VPP, so rendering both failed every WAN
            // NAT apply with -81 (F87, tranche 40).
            // Previously the NAT lines only appeared when
            // a port-forward/1:1 rule existed and the
            // pool address never did, so general LAN->WAN
            // translation had no programming at all.
            // Lines already emitted by the firewall path
            // are not duplicated.
            let nat_wans: Vec<&Iface> = self
                .ifaces
                .iter()
                .filter(|iface| {
                    iface.iface_type == "WAN" && iface.wan_nat_enabled && !iface.kernel_owned
                })
                .collect();
            for iface in &self.ifaces {
                if iface.iface_type == "WAN" && iface.wan_nat_enabled && iface.kernel_owned {
                    notes.push(format!(
                        "add-interface {}: WAN NAT is enabled on a kernel-owned interface; general outbound NAT for it is not generated on a VPP data plane (the LAN side forwards in VPP, the WAN side in the kernel)",
                        iface.dev_id
                    ));
                }
            }
            if !nat_wans.is_empty() {
                for iface in &self.ifaces {
                    if iface.kernel_owned || iface.edge_loopback {
                        continue;
                    }
                    if iface.iface_type == "WAN" && iface.wan_nat_enabled {
                        let line = format!("nat44 output-interface {}", iface.resolved_name);
                        if !vpp_api.contains(&line) {
                            vpp_api.push(line);
                        }
                    }
                }
                for iface in &nat_wans {
                    let line = format!("nat44 interface address {}", iface.resolved_name);
                    if !vpp_api.contains(&line) {
                        vpp_api.push(line);
                    }
                    if !iface.wan_nat_addresses.is_empty() {
                        notes.push(format!(
                            "add-interface {}: {} wanNatAddresses pool address(es) are not generated (the interface address is the NAT pool; an address-range rendering is not implemented)",
                            iface.dev_id,
                            iface.wan_nat_addresses.len()
                        ));
                    }
                }
            }
            // Tunnel endpoint identity mappings (F24):
            // inbound VXLAN arrives at the WAN address
            // on the tunnel's local UDP port, where the
            // NAT44 out2in feature drops it as
            // untranslated (`nat44-ed-out2in-slowpath
            // no translation`) before VXLAN decap —
            // tranche 5's P6-05b failure, reproduced on
            // the extracted pinned VPP. The original
            // agent programs a NAT44 identity mapping
            // for the org VXLAN port on every WAN
            // interface (`add-vxlan-config`); do the
            // same for the org port and for every
            // tunnel's effective local port, on every
            // WAN carrying the output registration (general
            // WAN NAT above, or the firewall
            // port-forward/1:1 path). All tunnel modes
            // ride the VXLAN underlay on VPP planes
            // (PSK/IKEv2 GRE+IPsec is inside it), so
            // the VXLAN port is the only endpoint
            // traffic the WAN sees. Kernel planes need
            // nothing: masquerade is postrouting-only
            // and local delivery is never intercepted.
            let mut identity_ports: Vec<u64> = Vec::new();
            if let Some(port) = self.vxlan_port {
                identity_ports.push(port);
            }
            for tunnel in &self.tunnels {
                if let Some(port) = tunnel.vxlan_dst_port {
                    if !identity_ports.contains(&port) {
                        identity_ports.push(port);
                    }
                }
            }
            identity_ports.sort_unstable();
            if !identity_ports.is_empty() {
                for iface in &self.ifaces {
                    if iface.iface_type != "WAN"
                        || iface.kernel_owned
                        || !(iface.wan_nat_enabled || self.nat_feature_done)
                    {
                        continue;
                    }
                    for port in &identity_ports {
                        let line =
                            format!("nat44 identity-mapping {} udp {port}", iface.resolved_name);
                        if !vpp_api.contains(&line) {
                            vpp_api.push(line);
                        }
                    }
                }
            }
            // LAN NAT mapped-address identity mappings
            // (F33): inbound initiation to a mapped
            // address arrives on a NAT WAN, where the
            // NAT44 out2in feature drops it as
            // untranslated (`nat44-ed-out2in-slowpath
            // no translation`) before the FIB lookup
            // reaches the LAN NAT loopback receive route
            // — tranche 9's P6-06b failure once the
            // blackhole route was removed by hand, the
            // F24 shape. The original needed none: its
            // 1:1 actions were NAT44's own, so out2in
            // knew the mappings; reflexion's plugin is
            // separate, so an address-only identity
            // mapping per mapped address is the bridge.
            // The identity alone is not enough (F91,
            // tranche 45 KVM lab, mechanism re-probed
            // on the extracted pinned 27.02 with pg
            // injection): adding it makes NAT44 install
            // a nat-low /32 local receive entry for the
            // mapped address on the NAT interface,
            // which beats the mapped prefix's rx-ip4
            // receive route, so return traffic is
            // local-delivered (ICMP port-unreachable
            // from the WAN address) and never reaches
            // the loopback return match. Each identity
            // therefore pairs with a per-address /32
            // rx-ip4 route on the LAN NAT loopback:
            // the CLI source contributes and forwards
            // to the loopback while the nat-low entry
            // stays added-only (probe: identity only
            // local-delivers, /32 rx route only drops
            // `no translation` in out2in, both together
            // translate dst back and egress the LAN,
            // outbound mapped source intact). A mapped
            // /32 prefix already carries that exact rx
            // route from `add_lan_nat_policy`, so the
            // pair line deduplicates against it. The
            // mapping is address-only, not per
            // interface, so one line per address covers
            // every NAT WAN; with no WAN carrying the
            // output registration there is no out2in
            // to bypass and neither line is emitted. A
            // mapped prefix wider than
            // LAN_NAT_IDENTITY_MAX addresses is refused
            // by name rather than silently leaving
            // inbound initiation broken.
            let nat_out = self.ifaces.iter().any(|iface| {
                iface.iface_type == "WAN"
                    && !iface.kernel_owned
                    && (iface.wan_nat_enabled || self.nat_feature_done)
            });
            if nat_out {
                for prefix in &self.lan_nat_prefixes {
                    for addr in lan_nat_identity_addresses(prefix)? {
                        if self.nat1_external_addrs.contains(&addr) {
                            // F90 tranche 42: one
                            // address-only mapping per
                            // external address in VPP;
                            // the nat1to1 static mapping
                            // claims every port, so the
                            // identity is suppressed (see
                            // the WAN-address identity
                            // below).
                            notes.push(format!(
                                "nat1to1 external {addr}: the LAN NAT identity mapping is suppressed; the 1:1 mapping claims every port of the address (F90)"
                            ));
                            continue;
                        }
                        let line = format!("nat44 identity-mapping address {addr}");
                        if !vpp_api.contains(&line) {
                            vpp_api.push(line);
                        }
                        // F91: pair the identity with
                        // the /32 rx-ip4 route that
                        // outranks its nat-low local
                        // receive entry (see above).
                        // Suppressed identities (nat1to1
                        // claims the address) get no pair
                        // line either: the static mapping
                        // translates before lookup.
                        if let Some(loopback) = &self.lan_nat_loopback_name {
                            let route = format!("ip route add {addr}/32 via rx-ip4 {loopback}");
                            if !vpp_cli.contains(&route) {
                                vpp_cli.push(route);
                            }
                        }
                    }
                }
            }
            // Local-control delivery to the WAN address
            // itself (F46): the NAT44 out2in feature runs
            // before ip4-lookup, so control-plane unicast
            // addressed to the WAN interface's own address
            // (the NAT pool address) is treated as a
            // translation candidate, not local delivery.
            // Tranche 16: BGP SYN-ACK and OSPF DBD from
            // the peer dropped in VPP (`nat44-ed-out2in-
            // slowpath no translation`, DBD additionally
            // answered with ICMP time-exceeded because
            // out2in forwards a protocol it cannot
            // translate as transit and decrements its
            // TTL), so BGP stuck in Connect and OSPF in
            // ExStart while multicast hello and NAT-
            // session ICMP passed. Two halves, both
            // probe-verified on the extracted pinned VPP:
            //
            // - TCP/UDP/ICMP: an address-only identity
            //   mapping for the WAN address (the F33
            //   shape). NAT44 arbitrates session first,
            //   static mapping next, identity last, so
            //   LAN session replies and port-forwards
            //   still translate and only unmatched
            //   local-destined traffic reaches the local
            //   stack (FRR on the linux-cp tap, IKE/BFD
            //   listeners). Inbound-initiated traffic to
            //   a LAN address still drops: the identity
            //   covers the WAN address only.
            // - Protocols NAT44 cannot translate (OSPF
            //   proto 89, GRE, ESP): identity mappings do
            //   not cover them (probe: DBD still drops,
            //   TTL 64 no-translation, TTL 1 time-
            //   exceeded), so the plugin's
            //   reflexion-local-control node, ordered
            //   before nat-pre-out2in, diverts a packet
            //   addressed to a local /32 straight to
            //   ip4-lookup, and likewise any local-
            //   destined packet at TTL 1 (F48: NAT44
            //   out2in applies its transit TTL check
            //   before session/static/identity
            //   arbitration, so the peer's BGP OPEN --
            //   IP_TTL 1 on bgpd's connected socket,
            //   default TTL on the handshake -- died
            //   with ICMP time-exceeded and never
            //   reached the identity mapping; the
            //   pinned-VPP probe shows session replies
            //   and static forwards at TTL 1 dying the
            //   same way, so the diversion takes no
            //   delivery away from NAT44). It keys off
            //   the FIB receive entry, so it also
            //   covers a DHCP-learned
            //   WAN address; the identity half needs the
            //   static address at render time, and a
            //   DHCP WAN gets a note instead of silence.
            //
            // IKE worked in tranche 15 without either
            // half because every tunnel mode rides the
            // VXLAN underlay, whose port already carries
            // the F24 identity mapping; no IKE packet is
            // addressed to the WAN address on the wire.
            // Kernel planes need nothing: masquerade is
            // postrouting-only and local delivery is
            // never intercepted.
            for iface in &self.ifaces {
                if iface.iface_type != "WAN"
                    || iface.kernel_owned
                    || !(iface.wan_nat_enabled || self.nat_feature_done)
                {
                    continue;
                }
                let line = format!("local-control {}", iface.resolved_name);
                if !vpp_api.contains(&line) {
                    vpp_api.push(line);
                }
                match &iface.addr {
                    Some(addr) if self.nat1_external_addrs.contains(addr) => {
                        // F90 tranche 42: VPP keeps
                        // exactly one address-only
                        // mapping per external address.
                        // The F46 WAN identity and the
                        // nat1to1 static mapping claim
                        // the same address; probed on
                        // the pinned VPP, identity first
                        // makes the static add accepted
                        // but never appear, so inbound
                        // local-delivered and refused
                        // with wanNat on while wanNat
                        // off (no identity) worked. The
                        // 1:1 rule claims every port,
                        // so the identity is suppressed;
                        // a transition retracts the old
                        // identity before the static
                        // mapping applies, and local
                        // delivery / edgeAccess to that
                        // address is then claimed by
                        // the 1:1 mapping (other-WAN
                        // semantics undecided).
                        notes.push(format!(
                            "nat1to1 external {addr} on {}: the WAN identity mapping is suppressed; the 1:1 mapping claims every port of the address (F90)",
                            iface.resolved_name
                        ));
                    }
                    Some(addr) => {
                        let line = format!("nat44 identity-mapping address {addr}");
                        if !vpp_api.contains(&line) {
                            vpp_api.push(line);
                        }
                    }
                    None => notes.push(format!(
                        "add-interface {}: WAN NAT is enabled but the interface has no static IPv4 address in this set (DHCP); the WAN-address NAT44 identity mapping for local control-plane delivery (BGP/IKE/BFD, F46) is not generated, only the local-control bypass for protocols NAT44 cannot translate (OSPF) and for TTL-1 local-destined packets (BGP OPEN, F48)",
                        iface.dev_id
                    )),
                }
            }
        }
        if self.dataplane == DataPlane::Cradle {
            if self.plane == ControlPlane::ZebraRs {
                // The shape zebra-rs documents and its BDD
                // fixtures use: the engine is enabled at
                // the system level, then per port.
                system_config.push("system:".to_string());
                system_config.push("  ebpf:".to_string());
                system_config.push("    enabled: true".to_string());
                // F66 forwarding VRF; management stays
                // in the default VRF (never listed).
                // Rendered only when the set carries a
                // forwarding-VRF consumer (F71): a port
                // or switch joining it, or routing state
                // in per-VRF form. An empty cradle shape
                // (tranche 29's cand-off retract)
                // otherwise keeps the fwd VRF, its table
                // and unreachable default alive with no
                // members, a retract residue; a
                // routing-only shape needs the declaration
                // its nested references name. The zebra
                // document is declarative, so omitting
                // the section withdraws it. The same
                // predicate gates the references in
                // `zebra_yaml`, so the two halves cannot
                // drift apart again.
                if self.forwarding_vrf_needed(&default_routes) {
                    system_config.push("vrf:".to_string());
                    system_config.push(format!("- name: {}", crate::defaultroute::FORWARDING_VRF));
                }
                // Bridge membership of the switch domains
                // (ED-08): dev_id -> bridge-domain id,
                // rendered as the port entries' `bridge:`
                // leaf and the `bridge:` list below.
                let membership: std::collections::HashMap<&str, u64> = self
                    .switches
                    .iter()
                    .flat_map(|switch| {
                        switch
                            .joined
                            .iter()
                            .map(move |dev_id| (dev_id.as_str(), switch.bridge))
                    })
                    .collect();
                let mut ports: Vec<(&str, &str)> = self
                    .ifaces
                    .iter()
                    .map(|iface| (iface.dev_id.as_str(), iface.resolved_name.as_str()))
                    .collect();
                ports.sort_by(|a, b| a.1.cmp(b.1));
                ports.dedup_by(|a, b| a.1 == b.1);
                if !ports.is_empty() || !self.switches.is_empty() {
                    system_config.push("interface:".to_string());
                    for (dev_id, name) in ports {
                        system_config.push(format!("- if-name: {name}"));
                        // F84: a bridge member is enslaved
                        // to the kernel bridge and must not
                        // also be a cradle eBPF port. The
                        // document previously rendered both
                        // the bridge leaf and ebpf enabled,
                        // and which one zebra-rs honoured
                        // depended on transition history:
                        // entering the bridge from an
                        // unassigned (link DOWN) state
                        // attached cradle_tc/cradle_egress/
                        // XDP to the member and member L2 /
                        // transit IPv4 blackholed, while
                        // entering from an assigned state
                        // attached nothing and traffic
                        // passed (tranche 39; tranche 34
                        // proved member L2 runs through the
                        // punt into kernel-bridge flooding).
                        // Render enabled: false explicitly
                        // so a previously attached member
                        // converges off regardless of
                        // history; the punt still attaches
                        // ahead of the kernel bridge.
                        let member = membership.get(dev_id);
                        if let Some(bridge) = member {
                            system_config.push(format!("  bridge: br{bridge}"));
                        } else {
                            system_config
                                .push(format!("  vrf: {}", crate::defaultroute::FORWARDING_VRF));
                        }
                        system_config.push("  ebpf:".to_string());
                        system_config.push(format!(
                            "    enabled: {}",
                            if member.is_some() { "false" } else { "true" }
                        ));
                    }
                    // Bridge SVIs carry the VRF binding
                    // for their members (F66 probe shape)
                    // and, since F74, their addresses in
                    // the document: without them zebra-rs
                    // derived no local entry for the SVI
                    // and cradle's L2 stage consumed SVI
                    // unicast/ARP before kernel local
                    // delivery (tranche 31: ND answered,
                    // echo 0/5 both families). The shape
                    // is the pinned zebra-rs 26.12.4
                    // probe's accepted/read-back-exact
                    // form; datapath delivery is live-
                    // unproven. The host address commands
                    // stay as the second owner until then
                    // (see `add_switch_cradle`).
                    for switch in &self.switches {
                        system_config.push(format!("- if-name: br{}", switch.bridge));
                        system_config
                            .push(format!("  vrf: {}", crate::defaultroute::FORWARDING_VRF));
                        system_config.push("  ebpf:".to_string());
                        system_config.push("    enabled: true".to_string());
                        system_config.push("  ipv4:".to_string());
                        system_config.push("    address:".to_string());
                        system_config.push(format!("    - address: {}", switch.addr));
                        if let Some(addr6) = &switch.addr6 {
                            system_config.push("  ipv6:".to_string());
                            system_config.push("    address:".to_string());
                            system_config.push(format!("    - address: {addr6}"));
                        }
                    }
                }
                if !self.switches.is_empty() {
                    system_config.push("bridge:".to_string());
                    for switch in &self.switches {
                        system_config.push(format!("- name: br{}", switch.bridge));
                    }
                }
                // F68/F74: cradle's eBPF datapath has
                // no multicast/ND/local punt. Its TC L3
                // stage FIB-looks-up every IP packet, so
                // a neighbor solicitation to a
                // solicited-node multicast address
                // matches the forwarding ::/0 and is
                // forwarded toward the WAN nexthop
                // instead of reaching kernel ND — cold
                // IPv6 on a LAN never starts (tranche
                // 27; ARP punts only because it is
                // non-IP) — and bridge-SVI unicast/ARP
                // is consumed by the L2 stage before
                // kernel local delivery (tranche 31,
                // F74). No zebra-rs/cradle config knob
                // enables the punt (probed against the
                // pinned 26.12.4/1.1.10). The clsact
                // flower filters this replaces (patch
                // 199) never ran: tcx ingress executes
                // before clsact (tranche 29,
                // bpftool-measured), so tranche 28's
                // cold NS still missed. The plan now
                // carries the typed punt section: the
                // real target attaches reflexion_punt
                // at LinkOrder::first() on every cradle
                // port and bridge SVI (tranche 30
                // proved the punt5 core live: order,
                // cold ND, no WAN emission, unicast
                // unregressed) with the local-address
                // map for SVI/port/VLAN unicast. The
                // map's plan-static half is every
                // address this set programs (ports,
                // SVIs, subnet broadcasts — a routed
                // directed broadcast arrives unicast-
                // MAC, so the L2-broadcast predicate
                // alone would miss it); the real target
                // folds runtime-collected addresses
                // (DHCP/RA/SLAAC) in at converge time.
                // Map/QinQ/lifecycle live proof is the
                // next tranche's; the upstream datapath
                // punt remains the proper fix.
                let mut punt_ports: Vec<String> = self
                    .ifaces
                    .iter()
                    .map(|iface| iface.resolved_name.clone())
                    .collect();
                for switch in &self.switches {
                    punt_ports.push(format!("br{}", switch.bridge));
                }
                punt_ports.sort();
                punt_ports.dedup();
                if !punt_ports.is_empty() {
                    let mut local_addresses: Vec<std::net::IpAddr> = Vec::new();
                    let mut push_addr = |text: &str| {
                        if let Ok(addr) = text.parse::<std::net::IpAddr>() {
                            local_addresses.push(addr);
                        }
                    };
                    for iface in &self.ifaces {
                        if let Some(addr) = &iface.addr {
                            push_addr(addr);
                        }
                        if let Some(addr6) = &iface.addr6_cidr {
                            push_addr(addr6.split('/').next().unwrap_or(addr6));
                        }
                        if let Some(broadcast) = iface.addr_cidr.as_deref().and_then(broadcast_of) {
                            push_addr(&broadcast);
                        }
                    }
                    for switch in &self.switches {
                        push_addr(switch.addr.split('/').next().unwrap_or(&switch.addr));
                        if let Some(addr6) = &switch.addr6 {
                            push_addr(addr6.split('/').next().unwrap_or(addr6));
                        }
                        if let Some(broadcast) = broadcast_of(&switch.addr) {
                            push_addr(&broadcast);
                        }
                    }
                    let svi_interfaces: Vec<String> = self
                        .switches
                        .iter()
                        .map(|switch| format!("br{}", switch.bridge))
                        .collect();
                    // F76: routed (non-bridge-member)
                    // ports punt their IPv4 whole to the
                    // kernel stack, so the nftables/tc
                    // hybrid rendering is traversed
                    // instead of bypassed by cradle eBPF
                    // forwarding (tranche 35 fail-open;
                    // tranche 36 proved the punt shape).
                    // Bridge members stay off this list:
                    // member L2 and SVI transit are the
                    // F74 local_macs shape.
                    let routed_interfaces: Vec<String> = self
                        .ifaces
                        .iter()
                        .filter(|iface| !membership.contains_key(iface.dev_id.as_str()))
                        .map(|iface| iface.resolved_name.clone())
                        .collect();
                    cradle_punt = crate::cradlepunt::CradlePunt {
                        interfaces: punt_ports,
                        local_addresses,
                        svi_interfaces,
                        local_macs: Vec::new(),
                        routed_interfaces,
                        routed_macs: Vec::new(),
                    }
                    .normalised();
                    notes.push(
                        "dataplane cradle: multicast/ND/RA/MLD, ARP, broadcast, link-local and local-address unicast are punted to the kernel stack by the reflexion_punt tcx program ahead of cradle_tc, and so is every IPv4 frame addressed to a routed port (F76: cradle eBPF forwarding bypassed the host nftables/tc hybrid rendering — tranche 35 untranslated egress and deny passed; tranche 36 proved the routed-IPv4 punt shape live with a probe harness, and this plan carries it as product code, live-unproven until re-verification, so the fail-closed guard for deny/LAN-NAT/tunnel/IKEv2 stays; IPv6 routed transit stays on cradle; load-balancing distribution over punted IPv4 did not disperse in tranche 36 and is not claimed) (F68/F74: the cradle datapath FIB-forwards solicited-node multicast toward the default route, consumes SVI unicast, and has no punt knob; the clsact flower form never ran because tcx precedes clsact); the punt5 core is tranche-30 live-proved and cold ND tranche-32 live-proved, bridge transit addressed to the SVI MAC punts by SVI MAC (cradle L2/L3 dispatch is per-port exclusive, tranche-32) and is live-unproven until the next tranche, VRRP virtual-MAC transit is not covered, and the upstream datapath punt remains the proper fix"
                            .to_string(),
                    );
                }
            } else {
                notes.push(
                    "dataplane cradle: requires the zebra-rs control plane; eBPF system config not generated"
                        .to_string(),
                );
            }
        }
        if self.dataplane == DataPlane::VppAfXdp {
            notes.push(
                "dataplane vpp-af-xdp: VPP attaches to the NICs via AF_XDP (host setup); the plan is identical to vpp-dpdk"
                    .to_string(),
            );
        }
        if self.dataplane == DataPlane::VppDpdkAfPacketWan {
            // ED-18a step 3: the HTB tree renders on
            // each af-packet WAN interface a QoS policy
            // binds. Say what the variant does in every
            // plan — and, when no physical mapping was
            // supplied for a bound interface, its rows
            // were counted as dropped by the QoS
            // translation and the apply-time pre-flight
            // refuses the list/configuration
            // disagreement, so scheduling is never
            // silently absent on this variant.
            notes.push(
                "dataplane vpp-dpdk-afpacket-wan: WAN ports attach via kernel-owned af-packet host interfaces (host setup); tc HTB egress scheduling renders on the physical WAN netdevs for QoS policies bound to them (ED-18a), keyed on the DSCP VPP marks"
                    .to_string(),
            );
        }
        if self.plane == ControlPlane::ZebraRs {
            let routing_yaml = self.zebra_yaml(&default_routes);
            return Ok(EdgePlan {
                plane: self.plane,
                dataplane: self.dataplane,
                system_config,
                routing_yaml,
                vpp_cli,
                frr_config: Vec::new(),
                vpp_api,
                host_config,
                host_commands,
                host_files,
                link_monitors,
                monitored_links,
                healing_policies,
                stat_interfaces,
                nm_connections,
                physical_interfaces,
                default_routes: default_routes.clone(),
                forwarding_interfaces: forwarding_interfaces.clone(),
                cradle_punt,
                notes,
            });
        }
        let mut frr_config = Vec::new();
        if !self.frr_prefix_lists.is_empty() {
            frr_config.extend(self.frr_prefix_lists.iter().cloned());
            frr_config.push("!".to_string());
        }
        frr_config.extend(self.frr_route_maps.iter().cloned());
        if !self.lan_nat_prefixes.is_empty() {
            // The LAN NAT redistribution skeleton (F27),
            // the original's frr_setup_config shape: the
            // ACL accumulates the mapped prefixes, the
            // route-map matches it, and the OSPF block
            // below (and the BGP address-family, rendered
            // in add_routing_bgp) redistribute the dummy-device
            // statics through it (F33).
            for prefix in &self.lan_nat_prefixes {
                frr_config.push(format!(
                    "access-list {FRR_NAME_PREFIX}-redist-lan-nat-acl permit {prefix}"
                ));
            }
            frr_config.push("!".to_string());
            frr_config.push(format!(
                "route-map {FRR_NAME_PREFIX}-redist-lan-nat-rm permit 1"
            ));
            frr_config.push(format!(
                " match ip address {FRR_NAME_PREFIX}-redist-lan-nat-acl"
            ));
            frr_config.push("!".to_string());
        } else if self.frr_bgp_asn.is_some() {
            // G3 (tranche 16): the BGP address-family
            // always redistributes statics through this
            // route-map, but its body only rendered with
            // LAN NAT rules, leaving a dangling reference
            // the live FRR happened to accept. Render the
            // skeleton whenever BGP is configured, with
            // an explicit deny-any ACL body (tranche 17,
            // P6-11d): a match against a nonexistent
            // access-list logs a bgpd NO_MATCH warning on
            // every apply, while deny-any evaluates to
            // the same no-redistribution result with the
            // list present. When LAN NAT prefixes exist
            // the permit entries above are the body and
            // no deny-any is rendered, so entry order
            // never shadows a permit.
            frr_config.push(format!(
                "access-list {FRR_NAME_PREFIX}-redist-lan-nat-acl deny any"
            ));
            frr_config.push("!".to_string());
            frr_config.push(format!(
                "route-map {FRR_NAME_PREFIX}-redist-lan-nat-rm permit 1"
            ));
            frr_config.push(format!(
                " match ip address {FRR_NAME_PREFIX}-redist-lan-nat-acl"
            ));
            frr_config.push("!".to_string());
        }
        for (name, lines) in &self.frr_interfaces {
            frr_config.push(format!("interface {name}"));
            frr_config.extend(lines.iter().cloned());
            frr_config.push("!".to_string());
        }
        if !self.frr_interfaces.is_empty()
            || self.redistribute_static
            || !self.frr_ospf.is_empty()
            || !self.lan_nat_prefixes.is_empty()
        {
            frr_config.push("router ospf".to_string());
            if self.redistribute_static {
                // The plain form already redistributes
                // every static, the LAN NAT dummy-device routes
                // included; a second route-map form would
                // replace it in FRR and narrow the
                // add-route redistribution (F27).
                frr_config.push(" redistribute static".to_string());
            } else if !self.lan_nat_prefixes.is_empty() {
                frr_config.push(format!(
                    " redistribute static route-map {FRR_NAME_PREFIX}-redist-lan-nat-rm"
                ));
            }
            frr_config.extend(self.frr_ospf.iter().cloned());
            frr_config.push("!".to_string());
        }
        if let Some(asn) = self.frr_bgp_asn {
            frr_config.push(format!("router bgp {asn}"));
            frr_config.extend(self.frr_bgp.iter().cloned());
            frr_config.push("!".to_string());
        }
        for route in &self.frr_routes {
            // FRR statics have no metric field (probed:
            // the trailing number is distance 1..=255).
            // A saved metric therefore renders as the
            // distance rank of its metric within the
            // same prefix, preserving selection order
            // and ECMP among equal metrics; a lone route
            // keeps distance 1 (no suffix).
            let mut metrics: Vec<u32> = self
                .frr_routes
                .iter()
                .filter(|seen| seen.prefix == route.prefix)
                .map(|seen| seen.metric)
                .collect();
            metrics.sort_unstable();
            metrics.dedup();
            let distance = metrics
                .iter()
                .position(|metric| *metric == route.metric)
                .map(|rank| rank + 1)
                .unwrap_or(1);
            // FRR's static syntax is per family: `ip
            // route` for IPv4, `ipv6 route` for IPv6 (a
            // v6 prefix on the `ip route` form is not a
            // command staticd accepts).
            let mut line = format!(
                "{}{} route {}",
                if route.remove { "no " } else { "" },
                if route.prefix.contains(':') {
                    "ipv6"
                } else {
                    "ip"
                },
                route.prefix
            );
            if !route.via.is_empty() {
                line.push_str(&format!(" {}", route.via));
            }
            if let Some(host) = &route.host {
                line.push_str(&format!(" {host}"));
            }
            if metrics.len() > 1 {
                line.push_str(&format!(" {}", distance.min(255)));
            }
            frr_config.push(line);
        }
        if !self.frr_routes.is_empty() {
            frr_config.push("!".to_string());
        }
        if !self.frr_general.is_empty() {
            frr_config.extend(self.frr_general.iter().cloned());
            frr_config.push("!".to_string());
        }
        Ok(EdgePlan {
            plane: self.plane,
            dataplane: self.dataplane,
            system_config,
            routing_yaml: Vec::new(),
            vpp_cli,
            frr_config,
            vpp_api,
            host_config,
            host_commands,
            host_files,
            link_monitors,
            monitored_links,
            healing_policies,
            stat_interfaces,
            nm_connections,
            physical_interfaces,
            default_routes,
            forwarding_interfaces,
            cradle_punt,
            notes,
        })
    }
}
/// Extracts the remote peer's certificate PEM from an
/// ikev2 parameter object (ED-10): the backend carries
/// it as one string or as a list of string fragments
/// (the original's wire form, which the fork backend
/// joins before sending — both shapes occur), and the
/// plan carries the joined text with a trailing newline
/// guaranteed.
fn ikev2_certificate_pem(ikev2: &Value, tunnel_id: u64) -> Result<String, EdgeError> {
    let cert = ikev2.get("certificate").ok_or_else(|| {
        EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 without a certificate"
        ))
    })?;
    let mut pem = match cert {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let mut joined = String::new();
            for item in items {
                let Some(fragment) = item.as_str() else {
                    return Err(EdgeError::Invalid(format!(
                        "add-tunnel {tunnel_id}: ikev2 certificate fragments must be strings"
                    )));
                };
                joined.push_str(fragment);
            }
            joined
        }
        _ => {
            return Err(EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 certificate is neither a string nor a list of strings"
        )))
        }
    };
    if !pem.contains("-----BEGIN CERTIFICATE-----") {
        // The backend emits an empty certificate while
        // the peer's pair is not provisioned yet;
        // rendering it would install an empty file
        // and fail inside the daemon. Fail here, by
        // name, so the apply says what is missing.
        return Err(EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 remote certificate is empty (the peer device certificate is not provisioned yet)"
        )));
    }
    if !pem.ends_with('\n') {
        pem.push('\n');
    }
    Ok(pem)
}

/// Escapes a value for a double-quoted swanctl string
/// (the PSK in a `secrets` entry).
fn swanctl_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The strongSwan encryption token for one ike/esp
/// proposal spec (ED-10), and whether it is an AEAD
/// cipher (whose proposal carries no separate integrity
/// component). The model's key size comes from the
/// spec's `key-size` field or the `-<bits>` suffix of
/// `crypto-alg`, defaulting to 128 — the VPP table's
/// spellings are the input vocabulary; what strongSwan
/// cannot name is an error, not a guess.
fn swanctl_encryption(
    spec: &Value,
    tunnel_id: u64,
    kind: &str,
) -> Result<(String, bool), EdgeError> {
    let name = spec
        .get("crypto-alg")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            EdgeError::Invalid(format!(
                "add-tunnel {tunnel_id}: ikev2 {kind} proposal without a crypto-alg"
            ))
        })?;
    let (base, suffix_bits) = ["aes-cbc", "aes-ctr", "aes-gcm-16"]
        .iter()
        .find_map(|base| {
            if name == *base {
                Some((*base, None))
            } else {
                name.strip_prefix(base)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .and_then(|bits| bits.parse::<u64>().ok())
                    .map(|bits| (*base, Some(bits)))
            }
        })
        .unwrap_or((name, None));
    let bits = spec.get("key-size").and_then(u64_value).or(suffix_bits);
    let checked_bits = |bits: Option<u64>| -> Result<u64, EdgeError> {
        let bits = bits.unwrap_or(128);
        if matches!(bits, 128 | 192 | 256) {
            Ok(bits)
        } else {
            Err(EdgeError::Invalid(format!(
                "add-tunnel {tunnel_id}: ikev2 key size {bits} has no strongSwan mapping"
            )))
        }
    };
    match base {
        "aes-cbc" => Ok((format!("aes{}", checked_bits(bits)?), false)),
        "aes-ctr" => Ok((format!("aes{}ctr", checked_bits(bits)?), false)),
        "aes-gcm-16" => Ok((format!("aes{}gcm16", checked_bits(bits)?), true)),
        "3des" => Ok(("3des".to_string(), false)),
        "des" => Ok(("des".to_string(), false)),
        "null" => Ok(("null".to_string(), false)),
        other => Err(EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 crypto-alg {other} has no strongSwan mapping"
        ))),
    }
}

/// The integrity algorithm named by one IKEv2 proposal
/// spec. The canonical field is `integ-alg` — the
/// original backend's and agent's spelling for the
/// ike/esp specs (the static-IPsec SA objects are the
/// ones spelled `integr-alg`/`integr-key`). The agent
/// used to read only `integr-alg` here, so every
/// backend-generated IKEv2 tunnel failed apply with a
/// missing integrity algorithm (Phase 6 tranche 11,
/// finding F40). The legacy spelling stays accepted so
/// saved documents written against the old reader keep
/// applying; syncgen emits the canonical form.
fn ikev2_integ_alg(spec: &Value) -> Option<&str> {
    spec.get("integ-alg")
        .or_else(|| spec.get("integr-alg"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

/// Renders one VPP IKEv2 proposal setting in the
/// pinned VPP's CLI syntax (F39 probe):
/// `ike-crypto-alg <alg> <key-size> [ike-integ-alg
/// <alg>] ike-dh <group>` / `esp-crypto-alg <alg>
/// <key-size> [esp-integ-alg <alg>]`. The key size is
/// explicit and derived, in order, from the spec's
/// `key-size` field (number or numeric string — the
/// stored peer model carries strings), the size in the
/// cipher name (`aes-cbc-256`, `aes256`,
/// `aes-gcm-16-256`), or the transform table's default;
/// the pre-F39 rendering dropped it, so a modelled
/// AES-256 proposed AES-128 on the VPP plane while the
/// kernel plane proposed AES-256. The cipher name is
/// normalised to the pinned CLI's spelling (the
/// size-suffixed and compact forms are not CLI cipher
/// names). Validation is at render time — an
/// unusable proposal fails translation by name,
/// before any profile exists to leave behind (the
/// tranche-11 residue, F39).
fn vpp_ikev2_proposal(spec: &Value, kind: &str, tunnel_id: u64) -> Result<String, EdgeError> {
    let ike = kind == "ike";
    let name = spec
        .get("crypto-alg")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            EdgeError::Invalid(format!(
                "add-tunnel {tunnel_id}: ikev2 {kind} proposal without a crypto-alg"
            ))
        })?;
    // Normalise `aes256` / `aes-cbc-256` /
    // `aes-gcm-16-256` to the CLI cipher name plus the
    // size the name carried.
    let (crypto, name_bits) = if let Some(bits) = name
        .strip_prefix("aes")
        .and_then(|rest| rest.parse::<u32>().ok())
        .filter(|bits| matches!(bits, 128 | 192 | 256))
    {
        ("aes-cbc".to_string(), Some(bits))
    } else if let Some((base, bits)) =
        ["aes-cbc", "aes-ctr", "aes-gcm-16"]
            .iter()
            .find_map(|base| {
                name.strip_prefix(base)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .and_then(|bits| bits.parse::<u32>().ok())
                    .map(|bits| (*base, bits))
            })
    {
        (base.to_string(), Some(bits))
    } else {
        (name.to_string(), None)
    };
    let field_bits = spec.get("key-size").and_then(|value| {
        value
            .as_u64()
            .or_else(|| value.as_str().and_then(|text| text.parse::<u64>().ok()))
    });
    let key_size = field_bits
        .filter(|bits| *bits != 0)
        .map(|bits| bits as u32)
        .or(name_bits);
    let integ = ikev2_integ_alg(spec);
    let dh = if ike {
        spec.get("dh-group")
            .or_else(|| spec.get("dh"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    } else {
        None
    };
    let (_, bits, _, _) = crate::vppgen::ikev2_validate_proposal(ike, &crypto, key_size, integ, dh)
        .map_err(|err| EdgeError::Invalid(format!("add-tunnel {tunnel_id}: {err}")))?;
    let mut line = format!("{kind}-crypto-alg {crypto} {bits}");
    if let Some(value) = integ.filter(|value| *value != "none") {
        line.push_str(&format!(" {kind}-integ-alg {value}"));
    }
    if ike {
        // Validated present above.
        line.push_str(&format!(" ike-dh {}", dh.unwrap_or_default()));
    }
    Ok(line)
}

/// The strongSwan integrity token for one proposal
/// spec: `None` for an AEAD cipher (the integrity is
/// the cipher's own) and an error where the model
/// demands an integrity algorithm strongSwan cannot
/// name (the truncated variants the VPP table carries
/// for its own wire format, the GMAC family).
fn swanctl_integrity(
    spec: &Value,
    aead: bool,
    tunnel_id: u64,
    kind: &str,
) -> Result<Option<String>, EdgeError> {
    let name = ikev2_integ_alg(spec);
    match name {
        None | Some("none") if aead => Ok(None),
        None => Err(EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 {kind} proposal without an integ-alg for a non-AEAD cipher"
        ))),
        Some("none") => Err(EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 {kind} proposal with integ-alg `none` for a non-AEAD cipher has no strongSwan mapping"
        ))),
        Some("sha1-96") => Ok(Some("sha1".to_string())),
        Some("md5-96") => Ok(Some("md5".to_string())),
        Some("hmac-sha2-256-128") => Ok(Some("sha256".to_string())),
        Some("hmac-sha2-384-192") => Ok(Some("sha384".to_string())),
        Some("hmac-sha2-512-256") => Ok(Some("sha512".to_string())),
        Some("aes-xcbc-96") => Ok(Some("aesxcbc".to_string())),
        Some("cmac-96") => Ok(Some("aescmac".to_string())),
        Some(other) => Err(EdgeError::Invalid(format!(
            "add-tunnel {tunnel_id}: ikev2 integ-alg {other} has no strongSwan mapping"
        ))),
    }
}

/// The strongSwan DH-group token for a model group
/// name (both the dashed backend spellings and the
/// undashed translator spellings occur): `Ok(None)` for
/// `none`, an error for a group strongSwan cannot name.
fn swanctl_dh_group(name: &str, tunnel_id: u64) -> Result<Option<String>, EdgeError> {
    let token = match name {
        "none" => return Ok(None),
        "modp-768" | "modp768" => "modp768",
        "modp-1024" | "modp1024" => "modp1024",
        "modp-1536" | "modp1536" => "modp1536",
        "modp-2048" | "modp2048" => "modp2048",
        "modp-3072" | "modp3072" => "modp3072",
        "modp-4096" | "modp4096" => "modp4096",
        "modp-6144" | "modp6144" => "modp6144",
        "modp-8192" | "modp8192" => "modp8192",
        "ecp-192" | "ecp192" => "ecp192",
        "ecp-256" | "ecp256" => "ecp256",
        "ecp-384" | "ecp384" => "ecp384",
        "ecp-521" | "ecp521" => "ecp521",
        "modp-1024-160" | "modp1024s160" => "modp1024s160",
        "modp-2048-224" | "modp2048s224" => "modp2048s224",
        "modp-2048-256" | "modp2048s256" => "modp2048s256",
        other => {
            return Err(EdgeError::Invalid(format!(
                "add-tunnel {tunnel_id}: ikev2 dh-group {other} has no strongSwan mapping"
            )))
        }
    };
    Ok(Some(token.to_string()))
}

/// Assembles one strongSwan proposal string from an
/// ike/esp spec: `<enc>[-<integ>][-<dh>]`. The IKE
/// proposal must carry a DH group (an IKE proposal
/// without one cannot be negotiated); the ESP
/// proposal's DH group is PFS and is attached by the
/// caller, which owns the model's separate `pfs` flag.
fn swanctl_proposal(spec: &Value, tunnel_id: u64, kind: &str) -> Result<String, EdgeError> {
    let (encryption, aead) = swanctl_encryption(spec, tunnel_id, kind)?;
    let mut parts = vec![encryption];
    if let Some(integrity) = swanctl_integrity(spec, aead, tunnel_id, kind)? {
        parts.push(integrity);
    }
    if kind == "ike" {
        let dh = spec
            .get("dh-group")
            .or_else(|| spec.get("dh"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                EdgeError::Invalid(format!(
                    "add-tunnel {tunnel_id}: ikev2 ike proposal without a dh-group"
                ))
            })?;
        let token = swanctl_dh_group(dh, tunnel_id)?.ok_or_else(|| {
            EdgeError::Invalid(format!(
                "add-tunnel {tunnel_id}: ikev2 ike proposal with dh-group `none` has no strongSwan mapping"
            ))
        })?;
        parts.push(token);
    }
    Ok(parts.join("-"))
}

/// Renders one swanctl traffic selector from the
/// model's TS object (the original always sets one,
/// defaulting to the whole IPv4 space). The kernel
/// backend accepts a single port only, so a modelled
/// port range — and a port with no protocol to attach
/// to — is counted in the notes and not rendered.
fn swanctl_traffic_selector(
    ts: Option<&Value>,
    fallback: &str,
    tunnel_id: u64,
    side: &str,
    notes: &mut Vec<String>,
) -> String {
    let Some(ts) = ts.filter(|value| value.is_object()) else {
        return fallback.to_string();
    };
    let start = ts
        .get("start-addr")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0.0");
    let end = ts
        .get("end-addr")
        .and_then(Value::as_str)
        .unwrap_or("255.255.255.255");
    let mut selector = if start == "0.0.0.0" && end == "255.255.255.255" {
        "0.0.0.0/0".to_string()
    } else if start == end {
        match start.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(_)) => format!("{start}/32"),
            Ok(std::net::IpAddr::V6(_)) => format!("{start}/128"),
            Err(_) => format!("{start}-{end}"),
        }
    } else {
        format!("{start}-{end}")
    };
    let protocol = match ts.get("protocol") {
        Some(Value::String(text)) if !text.is_empty() && text != "any" => Some(text.to_lowercase()),
        Some(Value::Number(number)) if number.as_u64() != Some(0) => Some(number.to_string()),
        _ => None,
    };
    // The stored peer model carries the TS ports as
    // strings (the original's schema), and syncgen
    // passes them through verbatim; reading only JSON
    // numbers silently widened every selector to the
    // full port range (F40 audit, same class).
    let first_port = port_field(ts, "start-port").unwrap_or(0);
    let last_port = port_field(ts, "end-port").unwrap_or(65535);
    let mut bracket_done = false;
    if first_port != 0 || last_port != 65535 {
        if first_port == last_port {
            match &protocol {
                Some(protocol) => {
                    selector.push_str(&format!("[{protocol}/{first_port}]"));
                    bracket_done = true;
                }
                None => notes.push(format!(
                    "add-tunnel {tunnel_id}: the {side} traffic selector's port {first_port} has no protocol to attach to in swanctl syntax; the port is not rendered (counted degradation, ED-10)"
                )),
            }
        } else {
            notes.push(format!(
                "add-tunnel {tunnel_id}: the {side} traffic selector's port range {first_port}-{last_port} is not rendered — the kernel backend accepts single ports only (counted degradation, ED-10)"
            ));
        }
    }
    if let Some(protocol) = &protocol {
        if !bracket_done {
            selector.push_str(&format!("[{protocol}]"));
        }
    }
    selector
}

/// Builds one `ipsec sa add` command from a backend SA
/// object (`local-sa` / `remote-sa`).
fn ipsec_sa_command(sa: &Value, id: u64) -> Result<String, EdgeError> {
    let spi = sa
        .get("spi")
        .and_then(u64_value)
        .ok_or_else(|| EdgeError::Invalid("ipsec SA without a spi".into()))?;
    let crypto_alg = str_field(sa, "crypto-alg")?;
    let crypto_key = str_field(sa, "crypto-key")?;
    // The backend SA object's field names are
    // `integr-alg` / `integr-key`; the pinned VPP CLI
    // tokens are `integ-alg` / `integ-key` (the
    // `integr-` forms are unexpected arguments, patch
    // 118 probe). Only the CLI token changes.
    let integr_alg = str_field(sa, "integr-alg")?;
    let integr_key = str_field(sa, "integr-key")?;
    Ok(format!(
        "ipsec sa add {id} spi {spi} esp crypto-alg {crypto_alg} crypto-key {crypto_key} integ-alg {integr_alg} integ-key {integr_key}"
    ))
}

/// Builds one `ip xfrm state add` command from a backend
/// SA object, translating the VPP algorithm names to
/// their xfrm forms. The state protects traffic from
/// `src` to `dst` in tunnel mode; AES-GCM states carry
/// their integrity in the cipher and take no auth part.
fn xfrm_state_command(sa: &Value, src: &str, dst: &str) -> Result<String, EdgeError> {
    let spi = sa
        .get("spi")
        .and_then(u64_value)
        .ok_or_else(|| EdgeError::Invalid("ipsec SA without a spi".into()))?;
    let crypto_alg = str_field(sa, "crypto-alg")?;
    let crypto_key = str_field(sa, "crypto-key")?;
    let enc = match crypto_alg {
        "aes-cbc-128" | "aes-cbc-192" | "aes-cbc-256" => "cbc(aes)",
        "aes-gcm-128" | "aes-gcm-192" | "aes-gcm-256" => "rfc4106(gcm(aes))",
        other => {
            return Err(EdgeError::Invalid(format!(
                "ipsec crypto-alg {other} has no xfrm mapping"
            )))
        }
    };
    let mut cmd = format!(
        "ip xfrm state add src {src} dst {dst} proto esp spi {spi} mode tunnel enc '{enc}' 0x{crypto_key}"
    );
    if !enc.starts_with("rfc4106") {
        let integr_alg = str_field(sa, "integr-alg")?;
        let integr_key = str_field(sa, "integr-key")?;
        let auth = match integr_alg {
            "sha1-96" => Some("hmac(sha1)"),
            "sha-256-128" => Some("hmac(sha256)"),
            "sha-384-192" => Some("hmac(sha384)"),
            "sha-512-256" => Some("hmac(sha512)"),
            "none" => None,
            other => {
                return Err(EdgeError::Invalid(format!(
                    "ipsec integr-alg {other} has no xfrm mapping"
                )))
            }
        };
        if let Some(auth) = auth {
            cmd.push_str(&format!(" auth '{auth}' 0x{integr_key}"));
        }
    }
    Ok(cmd)
}

/// Parses an IPv4 CIDR (`10.100.0.7/31`) into (address,
/// prefix length).
fn parse_ipv4_cidr(addr: &str) -> Result<(u32, u8), EdgeError> {
    let (ip, prefix) = addr
        .split_once('/')
        .ok_or_else(|| EdgeError::Invalid(format!("address {addr} has no prefix length")))?;
    let mut value: u32 = 0;
    for part in ip.split('.') {
        let octet: u32 = part
            .parse()
            .map_err(|_| EdgeError::Invalid(format!("address {addr} is not IPv4")))?;
        if octet > 255 {
            return Err(EdgeError::Invalid(format!("address {addr} is not IPv4")));
        }
        value = (value << 8) | octet;
    }
    let prefix: u8 = prefix
        .parse()
        .map_err(|_| EdgeError::Invalid(format!("address {addr} has a bad prefix length")))?;
    Ok((value, prefix))
}

/// Formats a bare IPv4 address (no prefix length).
fn format_ipv4(value: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (value >> 24) & 0xff,
        (value >> 16) & 0xff,
        (value >> 8) & 0xff,
        value & 0xff
    )
}

fn format_ipv4_cidr(value: u32, prefix: u8) -> String {
    format!("{}/{prefix}", format_ipv4(value))
}

/// Normalises one application rule (ED-11) the way
/// the original's `convert_match_to_acl_param` does:
/// an absent IP is the any-prefix, `ports` parses as
/// a range, the protocol set comes from `protocols`
/// (a name list) or the singular `protocol`, ports
/// without protocols expand to TCP+UDP, and no
/// protocol at all matches any. Returns `None` for an
/// FQDN rule (the caller counts it: reflexion has no
/// resolver to turn the name into the IP rules the
/// original's resolver thread would have fed back).
/// Malformed shapes are translation errors — the
/// backend validates the same fields (IPv4 with mask,
/// port range, protocol enum), so anything else is
/// out of contract, never guessed at.
fn parse_app_rule(rule: &Value) -> Result<Option<AppRule>, EdgeError> {
    if rule
        .get("fqdn")
        .and_then(Value::as_str)
        .is_some_and(|fqdn| !fqdn.is_empty())
    {
        return Ok(None);
    }
    let ip = rule
        .get("ip")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("0.0.0.0/0")
        .to_string();
    // Validate the prefix shape now (both renderers
    // rely on it): an IPv4 address and a length ≤ 32.
    let (addr, plen) = ip.split_once('/').ok_or_else(|| {
        EdgeError::Invalid(format!("application rule ip `{ip}` has no prefix length"))
    })?;
    let plen_ok = plen.parse::<u32>().is_ok_and(|plen| plen <= 32);
    if addr.parse::<std::net::Ipv4Addr>().is_err() || !plen_ok {
        return Err(EdgeError::Invalid(format!(
            "application rule ip `{ip}` is not an IPv4 prefix"
        )));
    }
    let ports = match rule.get("ports").and_then(Value::as_str) {
        Some(text) if !text.trim().is_empty() => Some(port_range(text).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "application rule ports `{text}` is not a port range"
            ))
        })?),
        _ => None,
    };
    let mut protos: Vec<u8> = Vec::new();
    if let Some(list) = rule.get("protocols").and_then(Value::as_array) {
        for proto in list {
            let number = match proto {
                Value::String(name) => proto_number(name),
                Value::Number(number) => number.as_u64().and_then(|n| u16::try_from(n).ok()),
                _ => None,
            }
            .ok_or_else(|| {
                EdgeError::Invalid(format!("application rule protocol `{proto}` is not known"))
            })?;
            protos.push(number as u8);
        }
    } else if let Some(name) = rule
        .get("protocol")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        let number = proto_number(name).ok_or_else(|| {
            EdgeError::Invalid(format!("application rule protocol `{name}` is not known"))
        })?;
        protos.push(number as u8);
    }
    if protos.is_empty() && ports.is_some() {
        protos = vec![6, 17];
    }
    Ok(Some(AppRule { ip, ports, protos }))
}

/// The `appid rule` plan lines of one application
/// rule in one form (`dst` / `src`): one line per
/// protocol in the rule's set (a protocol-less rule
/// yields a single `proto any` line).
fn appid_rule_lines(id: &str, rule: &AppRule, form: &str) -> Vec<String> {
    let ports = match rule.ports {
        Some((first, last)) => format!("{first}-{last}"),
        None => "any".to_string(),
    };
    if rule.protos.is_empty() {
        return vec![format!(
            "appid rule {id} {form} {} proto any ports {ports}",
            rule.ip
        )];
    }
    rule.protos
        .iter()
        .map(|proto| {
            format!(
                "appid rule {id} {form} {} proto {proto} ports {ports}",
                rule.ip
            )
        })
        .collect()
}

/// The nftables classification lines of one
/// application rule (ED-11, kernel-family planes):
/// the destination form (the application's addresses
/// as destination, its ports as destination ports)
/// and the mirrored source form, each setting the
/// derived DSCP and the packet mark the colour
/// ladder reads (`0x100` = classified, low bits =
/// the importance id). Returns the lines and the
/// number of (protocol, form) renderings skipped
/// because the rule's ports ride a protocol nft
/// cannot port-match (anything but TCP/UDP — the
/// match would have to widen to render, so it is
/// counted instead, never widened).
fn appid_nft_lines(rule: &AppRule, dscp: u8, importance_id: u8) -> (Vec<String>, usize) {
    let mark = 0x100 | importance_id as u32;
    let mut lines = Vec::new();
    let mut skipped = 0usize;
    let protos: Vec<Option<u8>> = if rule.protos.is_empty() {
        vec![None]
    } else {
        rule.protos.iter().map(|proto| Some(*proto)).collect()
    };
    for proto in protos {
        for dst_form in [true, false] {
            let addr_field = if dst_form { "daddr" } else { "saddr" };
            let port_field = if dst_form { "dport" } else { "sport" };
            let mut matches = format!("ip {addr_field} {}", rule.ip);
            match proto {
                Some(6) => matches.push_str(" tcp"),
                Some(17) => matches.push_str(" udp"),
                Some(1) => matches.push_str(" ip protocol icmp"),
                Some(other) => matches.push_str(&format!(" ip protocol {other}")),
                None => {}
            }
            if let Some((first, last)) = rule.ports {
                match proto {
                    Some(6) | Some(17) => {
                        if first == last {
                            matches.push_str(&format!(" {port_field} {first}"));
                        } else {
                            matches.push_str(&format!(" {port_field} {first}-{last}"));
                        }
                    }
                    _ => {
                        skipped += 1;
                        continue;
                    }
                }
            }
            lines.push(format!(
                "nft add rule ip reflexion classify {matches} ip dscp set {dscp} meta mark set {mark}"
            ));
        }
    }
    (lines, skipped)
}

/// Parses a port range string (`80`, `8000-8010`) into
/// an inclusive (first, last) pair.
fn port_range(ports: &str) -> Option<(u16, u16)> {
    let ports = ports.trim();
    if ports.is_empty() {
        return None;
    }
    match ports.split_once('-') {
        Some((first, last)) => Some((first.trim().parse().ok()?, last.trim().parse().ok()?)),
        None => {
            let port: u16 = ports.parse().ok()?;
            Some((port, port))
        }
    }
}

/// IP protocol numbers for the protocol names the
/// backend sends in firewall classifications.
fn proto_number(name: &str) -> Option<u16> {
    match name.to_lowercase().as_str() {
        "icmp" => Some(1),
        "tcp" => Some(6),
        "udp" => Some(17),
        _ => None,
    }
}

/// The protocols a firewall destination classification
/// expands to: one ACL entry per protocol, or a single
/// protocol-less entry when unrestricted.
/// Whether a plan API-section line is multilink
/// content: a `multilink ...` line, or a classification
/// ACL definition line for an `ml-*` tag. On the kernel
/// data plane these lines are the steering target's
/// input and survive `finish` (ED-07); everywhere else
/// in the plan machinery they belong to the multilink
/// targets, never to the generic VPP API dispatch (the
/// real target's `is_multilink_owned` applies the same
/// test).
fn is_multilink_plan_line(line: &str) -> bool {
    line.starts_with("multilink ") || line.starts_with("acl ml-")
}

/// Canonical multilink order token for the plan lines:
/// the request spells load balancing both `load-balance`
/// and `load-balancing`; the plan always uses
/// `load-balancing`. Unknown values fall back to
/// `priority`, the original's default.
/// A multilink rule's per-policy quality-requirement
/// override (ML-03, patch 69): the reflexion extension
/// field `qualityRequirements` on the rule — the fork's
/// multilink policy model carries no per-policy numeric
/// thresholds (its rule schema has classification and
/// action only, and the device job the fork backend
/// builds carries exactly those), so this surface is
/// reflexion's own, not wiring of an ignored original
/// field. The object is a partial profile merged over
/// the rule's class profile: `rttMs` / `lossPct` /
/// `jitterMs` each replace that ceiling when present
/// (a JSON `null` makes the metric non-binding for
/// this rule), absent fields inherit, and `metric`
/// (`loss` / `delay` / `jitter`) replaces the
/// best-effort ranking metric. An absent, `null` or
/// empty `qualityRequirements` is no override.
/// Unknown keys, wrong types and out-of-range ceilings
/// are conversion errors — never silently ignored.
fn ml_requirement_override(
    rule: &Value,
    id: &str,
) -> Result<Option<RequirementOverride>, EdgeError> {
    let Some(raw) = rule.get("qualityRequirements") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let invalid = |why: String| {
        EdgeError::Invalid(format!(
            "add-multilink-policy rule {id}: qualityRequirements {why}"
        ))
    };
    let object = raw
        .as_object()
        .ok_or_else(|| invalid("must be an object".into()))?;
    let mut over = RequirementOverride::default();
    for (key, value) in object {
        fn ceiling(slot: &mut Option<Option<f64>>, key: &str, value: &Value) -> Result<(), String> {
            if value.is_null() {
                *slot = Some(None);
                return Ok(());
            }
            let number = value
                .as_f64()
                .ok_or_else(|| format!("{key} must be a number or null"))?;
            *slot = Some(Some(number));
            Ok(())
        }
        let result = match key.as_str() {
            "rttMs" => ceiling(&mut over.max_delay_ms, key, value),
            "lossPct" => ceiling(&mut over.max_loss_pct, key, value),
            "jitterMs" => ceiling(&mut over.max_jitter_ms, key, value),
            "metric" => match value.as_str() {
                Some("loss") => {
                    over.metric = Some(Metric::Loss);
                    Ok(())
                }
                Some("delay") => {
                    over.metric = Some(Metric::Delay);
                    Ok(())
                }
                Some("jitter") => {
                    over.metric = Some(Metric::Jitter);
                    Ok(())
                }
                _ => Err("metric must be \"loss\", \"delay\" or \"jitter\"".into()),
            },
            other => Err(format!("has unknown key '{other}'")),
        };
        result.map_err(invalid)?;
    }
    over.validate().map_err(invalid)?;
    Ok(if over.is_empty() { None } else { Some(over) })
}

fn ml_order_token(raw: Option<&str>) -> &'static str {
    match raw {
        Some("load-balance") | Some("load-balancing") => "load-balancing",
        Some("link-quality") => "link-quality",
        _ => "priority",
    }
}

/// The group structure of a multilink rule's
/// `action.links`: a list of `{order, pathlabels}`
/// groups, each with its own order. The legacy flat form
/// (a bare list of label names, or `{label}` objects) is
/// kept: consecutive flat labels become one group with
/// the policy-level order. Groups with no labels are
/// dropped.
fn ml_groups(action: &Value) -> Vec<(&'static str, Vec<String>)> {
    let policy_order = ml_order_token(action.get("order").and_then(Value::as_str));
    let mut groups: Vec<(&'static str, Vec<String>)> = Vec::new();
    let mut flat: Vec<String> = Vec::new();
    if let Some(items) = action.get("links").and_then(Value::as_array) {
        for item in items {
            let flat_label = item.as_str().map(str::to_string).or_else(|| {
                item.get("label")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
            if let Some(name) = flat_label {
                if !name.is_empty() {
                    flat.push(name);
                }
                continue;
            }
            if !flat.is_empty() {
                groups.push((policy_order, std::mem::take(&mut flat)));
            }
            let order = ml_order_token(item.get("order").and_then(Value::as_str));
            let labels: Vec<String> = item
                .get("pathlabels")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .filter(|label| !label.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if !labels.is_empty() {
                groups.push((order, labels));
            }
        }
    }
    if !flat.is_empty() {
        groups.push((policy_order, flat));
    }
    groups
}

/// The `gateway6` of an `add-interface` request (F57
/// stage 2, consuming the stage-1 syncgen boundary):
/// absent, `null` or empty is `None` (existing sets are
/// unchanged); a present value must be a bare IPv6
/// literal beside a non-empty IPv6 `addr6` CIDR on a WAN
/// interface (empty type infers WAN, as in stage 1) and
/// is returned canonicalised. Anything else fails by
/// interface name -- a present-but-unparseable boundary
/// field must never fall back silently (the backend
/// pairing validation is the first gate; this is the
/// agent-side belt for a hand-built or stale set).
/// The canonical form of an IPv6 CIDR, or `None` when
/// the text is not one. The bridge addr6 identity
/// (finding F73) compares and renders through this, so
/// two spellings of one address are one bridge
/// address — the same canonicalisation syncgen
/// applies at the boundary.
fn canonical_ipv6_cidr(text: &str) -> Option<String> {
    let (addr, prefix) = text.split_once('/')?;
    let addr: std::net::Ipv6Addr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if prefix > 128 {
        return None;
    }
    Some(format!("{addr}/{prefix}"))
}

fn gateway6_of(params: &Value, dev_id: &str) -> Result<Option<String>, EdgeError> {
    let Some(raw) = params.get("gateway6") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(text) = raw.as_str() else {
        return Err(EdgeError::Invalid(format!(
            "add-interface {dev_id}: gateway6 must be a bare IPv6 address string"
        )));
    };
    if text.is_empty() {
        return Ok(None);
    }
    let gateway6: std::net::Ipv6Addr = text.parse().map_err(|_| {
        EdgeError::Invalid(format!(
            "add-interface {dev_id}: gateway6 {text} is not a bare IPv6 address"
        ))
    })?;
    let addr6_ok = params
        .get("addr6")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .is_some_and(|cidr| {
            cidr.split_once('/').is_some_and(|(addr, prefix)| {
                addr.parse::<std::net::Ipv6Addr>().is_ok()
                    && prefix.parse::<u8>().is_ok_and(|bits| bits <= 128)
            })
        });
    if !addr6_ok {
        return Err(EdgeError::Invalid(format!(
            "add-interface {dev_id}: gateway6 {gateway6} requires a valid IPv6 addr6 CIDR"
        )));
    }
    let iface_type = params.get("type").and_then(Value::as_str).unwrap_or("");
    if !iface_type.is_empty() && iface_type != "WAN" {
        return Err(EdgeError::Invalid(format!(
            "add-interface {dev_id}: gateway6 is only valid on a WAN interface (type {iface_type})"
        )));
    }
    Ok(Some(gateway6.to_string()))
}

/// The shared WAN metric of an `add-interface` request
/// (F60): absent/null/empty is `None` (the candidate
/// derivation defaults it, noted); a present value must
/// be a non-negative integer below the link-monitor
/// watermark in any producer form (number, integral
/// float, numeric string — the F37 forms).
fn interface_metric(params: &Value, dev_id: &str) -> Result<Option<u32>, EdgeError> {
    let Some(raw) = params.get("metric") else {
        return Ok(None);
    };
    if raw.is_null() || raw.as_str().is_some_and(|text| text.trim().is_empty()) {
        return Ok(None);
    }
    let value = u64_value(raw).ok_or_else(|| {
        EdgeError::Invalid(format!(
            "add-interface {dev_id}: metric {raw} is not a non-negative integer"
        ))
    })?;
    crate::defaultroute::validate_metric(value, &format!("add-interface {dev_id}"))
        .map(Some)
        .map_err(EdgeError::Invalid)
}

/// The metric of an `add-route` request (F60): absent
/// reads as 0, the operator-route default that normally
/// wins against WAN candidates; a present value is
/// validated like an interface metric.
fn route_metric(params: &Value, addr: &str) -> Result<u32, EdgeError> {
    let Some(raw) = params.get("metric") else {
        return Ok(0);
    };
    if raw.is_null() || raw.as_str().is_some_and(|text| text.trim().is_empty()) {
        return Ok(0);
    }
    let value = u64_value(raw).ok_or_else(|| {
        EdgeError::Invalid(format!(
            "add-route {addr}: metric {raw} is not a non-negative integer"
        ))
    })?;
    crate::defaultroute::validate_metric(value, &format!("add-route {addr}"))
        .map_err(EdgeError::Invalid)
}

/// The `monitorInternet` attachment of a request:
/// `(monitored, monitor_id)` — absent/null is
/// unmonitored, an empty or non-string value attaches
/// the built-in defaults, a non-empty string names a
/// definition. The same reading `note_monitor_attachment`
/// applies to interfaces.
fn monitor_attachment(params: &Value) -> (bool, Option<String>) {
    match params.get("monitorInternet") {
        None | Some(Value::Null) => (false, None),
        Some(Value::String(id)) if !id.is_empty() => (true, Some(id.clone())),
        Some(_) => (true, None),
    }
}

/// The path labels an interface or a tunnel loopback
/// object carries (`multilink.labels`), in request order.
fn ml_labels_of(obj: &Value) -> Vec<String> {
    obj.get("multilink")
        .and_then(|ml| ml.get("labels"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|label| !label.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The tunnel peer of a routing loopback address: the
/// original computes it as the address XOR 0.0.0.1.
/// The ML-02 extension applies the same pairing to
/// IPv6 loopbacks (the low bit of the 128-bit address
/// flips — the peer of a /127 pair). `None` when the
/// address is not an IP CIDR of either family.
/// Whether `cidr` (address/prefix) contains `addr`.
fn cidr_contains(cidr: &str, addr: std::net::IpAddr) -> bool {
    let Some((network, prefix)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(network), Ok(prefix)) = (network.parse::<std::net::IpAddr>(), prefix.parse::<u32>())
    else {
        return false;
    };
    match (network, addr) {
        (std::net::IpAddr::V4(network), std::net::IpAddr::V4(addr)) => {
            prefix <= 32
                && (prefix == 0
                    || (u32::from(network) >> (32 - prefix)) == (u32::from(addr) >> (32 - prefix)))
        }
        (std::net::IpAddr::V6(network), std::net::IpAddr::V6(addr)) => {
            prefix <= 128
                && (prefix == 0
                    || (u128::from(network) >> (128 - prefix))
                        == (u128::from(addr) >> (128 - prefix)))
        }
        _ => false,
    }
}

/// The network prefix of an IPv4 CIDR (`192.168.1.1/24`
/// -> `192.168.1.0/24`), for NAT source matching.
fn subnet_of(cidr: &str) -> Option<String> {
    let (addr, prefix) = cidr.split_once('/')?;
    let addr: std::net::Ipv4Addr = addr.parse().ok()?;
    let prefix: u32 = prefix.parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    let network = std::net::Ipv4Addr::from(u32::from(addr) & mask);
    Some(format!("{network}/{prefix}"))
}

/// The subnet-directed broadcast address of an IPv4
/// CIDR (`192.168.50.1/24` -> `192.168.50.255`), for the
/// cradle multicast/broadcast punt filters (F68). A /31
/// or /32 has no broadcast address distinct from the
/// host itself, so it renders none.
fn broadcast_of(cidr: &str) -> Option<String> {
    let (addr, prefix) = cidr.split_once('/')?;
    let addr: std::net::Ipv4Addr = addr.parse().ok()?;
    let prefix: u32 = prefix.parse().ok()?;
    if prefix >= 31 {
        return None;
    }
    let host_mask = u32::MAX >> prefix;
    Some(std::net::Ipv4Addr::from(u32::from(addr) | host_mask).to_string())
}

fn tunnel_peer(addr: &str) -> Option<String> {
    match strip_prefix(addr).parse::<std::net::IpAddr>().ok()? {
        std::net::IpAddr::V4(ip) => Some(std::net::Ipv4Addr::from(u32::from(ip) ^ 1).to_string()),
        std::net::IpAddr::V6(ip) => Some(std::net::Ipv6Addr::from(u128::from(ip) ^ 1).to_string()),
    }
}

/// Whether a classification value is an empty form
/// (`""`, `[]`, `{}`), which the producer treats as
/// absent. Only empty forms may default; a present
/// non-empty value must parse or fail by name (F82).
fn empty_class_form(value: &Value) -> bool {
    value.is_null()
        || value.as_str() == Some("")
        || value.as_array().map(Vec::is_empty) == Some(true)
        || value.as_object().map(serde_json::Map::is_empty) == Some(true)
}

/// Validate one firewall classification on the wire
/// (F82 audit, both data planes, both directions):
/// the wrapper shape is `source.ipPort` /
/// `destination.ipProtoPort` with trafficId/trafficTags
/// beside them, and every present non-empty field
/// must be in the exact form the renderers read.
/// Before this, an unparseable field fell back to
/// `any` / every-WAN / tcp+udp, silently widening
/// the rule; the flattened inbound destination
/// syncgen used to emit (F82) is exactly the shape
/// this rejects by name. Errors name the rule and
/// field, never the value.
fn validate_firewall_classification(id: &str, classification: &Value) -> Result<(), EdgeError> {
    let fail = |field: &str| {
        EdgeError::Invalid(format!(
            "add-firewall-policy rule {id}: classification.{field} is not in a form the agent can read"
        ))
    };
    if empty_class_form(classification) {
        return Ok(());
    }
    let Some(classification) = classification.as_object() else {
        return Err(fail("(root)"));
    };
    for key in classification.keys() {
        if !["source", "destination"].contains(&key.as_str()) {
            return Err(fail(key));
        }
    }
    for (side, allowed) in [
        ("source", &["trafficId", "trafficTags", "ipPort"][..]),
        (
            "destination",
            &["trafficId", "trafficTags", "ipProtoPort"][..],
        ),
    ] {
        let Some(side_value) = classification.get(side).filter(|v| !empty_class_form(v)) else {
            continue;
        };
        let Some(side_object) = side_value.as_object() else {
            return Err(fail(side));
        };
        for key in side_object.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(fail(&format!("{side}.{key}")));
            }
        }
        if let Some(traffic_id) = side_object
            .get("trafficId")
            .filter(|v| !empty_class_form(v))
        {
            if !traffic_id.is_string() {
                return Err(fail(&format!("{side}.trafficId")));
            }
        }
        if let Some(tags) = side_object
            .get("trafficTags")
            .filter(|v| !empty_class_form(v))
        {
            let Some(tags) = tags.as_object() else {
                return Err(fail(&format!("{side}.trafficTags")));
            };
            for (key, value) in tags {
                if !["category", "serviceClass", "importance"].contains(&key.as_str())
                    || !(value.is_string() || empty_class_form(value))
                {
                    return Err(fail(&format!("{side}.trafficTags.{key}")));
                }
            }
        }
        let inner_key = if side == "source" {
            "ipPort"
        } else {
            "ipProtoPort"
        };
        if let Some(inner) = side_object.get(inner_key).filter(|v| !empty_class_form(v)) {
            let Some(inner) = inner.as_object() else {
                return Err(fail(&format!("{side}.{inner_key}")));
            };
            let inner_allowed: &[&str] = if side == "source" {
                &["ip", "ports"]
            } else {
                &["ip", "ports", "protocols", "interface"]
            };
            for (key, value) in inner {
                if empty_class_form(value) {
                    continue;
                }
                let ok = inner_allowed.contains(&key.as_str())
                    && match key.as_str() {
                        "ip" | "interface" => value.is_string(),
                        "ports" => value
                            .as_str()
                            .and_then(port_range)
                            .is_some_and(|(first, last)| first <= last),
                        "protocols" => value.as_array().is_some_and(|items| {
                            items.iter().all(|item| {
                                item.as_str()
                                    .is_some_and(|name| proto_number(name).is_some())
                            })
                        }),
                        _ => false,
                    };
                if !ok {
                    return Err(fail(&format!("{side}.{inner_key}.{key}")));
                }
            }
        }
    }
    Ok(())
}

fn acl_protocols(dst: &Value) -> Vec<Option<u16>> {
    let protocols = dst
        .get("ipProtoPort")
        .and_then(|value| value.get("protocols"))
        .and_then(Value::as_array);
    match protocols {
        Some(list) if !list.is_empty() => {
            let mapped: Vec<Option<u16>> = list
                .iter()
                .filter_map(Value::as_str)
                .filter_map(proto_number)
                .map(Some)
                .collect();
            if mapped.is_empty() {
                vec![None]
            } else {
                mapped
            }
        }
        _ => vec![None],
    }
}

/// Whether a firewall classification selects traffic by
/// application (trafficId / trafficTags) rather than by
/// addresses and ports.
fn has_app_classification(classification: &Value) -> bool {
    for side in ["source", "destination"] {
        if let Some(side) = classification.get(side) {
            for key in ["trafficId", "trafficTags"] {
                if side.get(key).is_some_and(|value| !empty_class_form(value)) {
                    return true;
                }
            }
        }
    }
    false
}

/// Renders one ACL entry for the plan's API section.
/// Absent match fields render as `any`. Entries sharing
/// a tag form one ACL, in emission order.
/// The single ACL chain tag for one interface's
/// firewall entries (F85): direction plus the dev_id
/// with non-alphanumerics folded to `-`, so the tag is
/// stable across applies and unique per interface.
fn fw_chain_tag(direction: &str, dev_id: &str) -> String {
    let folded: String = dev_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("fw-{direction}-{folded}")
}

fn acl_entry(tag: &str, permit: bool, src: &Value, dst: &Value, proto: Option<u16>) -> String {
    let ip_port = src.get("ipPort");
    let src_ip = ip_port
        .and_then(|value| value.get("ip"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("any");
    let sport = ip_port
        .and_then(|value| value.get("ports"))
        .and_then(Value::as_str)
        .and_then(port_range)
        .map(|(first, last)| format!("{first}-{last}"))
        .unwrap_or_else(|| "any".to_string());
    let ip_proto_port = dst.get("ipProtoPort");
    let dst_ip = ip_proto_port
        .and_then(|value| value.get("ip"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("any");
    let dport = ip_proto_port
        .and_then(|value| value.get("ports"))
        .and_then(Value::as_str)
        .and_then(port_range)
        .map(|(first, last)| format!("{first}-{last}"))
        .unwrap_or_else(|| "any".to_string());
    format!(
        "acl {tag} {} src {src_ip} sport {sport} dst {dst_ip} proto {} dport {dport}",
        if permit { "permit" } else { "deny" },
        proto
            .map(|number| number.to_string())
            .unwrap_or_else(|| "any".to_string())
    )
}

/// Renders the nftables match expressions for one
/// firewall classification, mirroring `acl_entry`'s
/// field extraction. The result carries a leading
/// space, and is empty when nothing constrains the
/// match. Ports are rendered only for TCP/UDP.
fn nft_matches(src: &Value, dst: &Value, proto: Option<u16>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let ip_port = src.get("ipPort");
    if let Some(ip) = ip_port
        .and_then(|value| value.get("ip"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        parts.push(format!("ip saddr {ip}"));
    }
    let ip_proto_port = dst.get("ipProtoPort");
    if let Some(ip) = ip_proto_port
        .and_then(|value| value.get("ip"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        parts.push(format!("ip daddr {ip}"));
    }
    if let Some(number) = proto {
        let name = match number {
            1 => "icmp",
            6 => "tcp",
            17 => "udp",
            _ => "",
        };
        if !name.is_empty() {
            parts.push(name.to_string());
            if name == "tcp" || name == "udp" {
                if let Some((first, last)) = ip_port
                    .and_then(|value| value.get("ports"))
                    .and_then(Value::as_str)
                    .and_then(port_range)
                {
                    parts.push(if first == last {
                        format!("sport {first}")
                    } else {
                        format!("sport {first}-{last}")
                    });
                }
                if let Some((first, last)) = ip_proto_port
                    .and_then(|value| value.get("ports"))
                    .and_then(Value::as_str)
                    .and_then(port_range)
                {
                    parts.push(if first == last {
                        format!("dport {first}")
                    } else {
                        format!("dport {first}-{last}")
                    });
                }
            }
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {}", parts.join(" "))
    }
}

/// The `custom` field of a routing request: raw FRR CLI
/// lines, already split into an array by the backend.
/// A routing filter parsed and grouped the way the
/// original agent groups it (see `add_routing_filter`):
/// groups of (action, next hop, custom lines, routes), plus
/// the default rule as (action, next hop, custom lines).
struct FilterGroups {
    name: String,
    description: String,
    groups: Vec<(String, String, Vec<String>, Vec<String>)>,
    default_rule: (String, String, Vec<String>),
}

/// Parses an `add-routing-filter` request into its groups.
/// A filter without a default (0.0.0.0/0) rule is invalid,
/// as on the original edge.
fn parse_filter_groups(params: &Value) -> Result<FilterGroups, EdgeError> {
    let name = str_field(params, "name")?;
    let description = params
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let rules = params
        .get("rules")
        .and_then(Value::as_array)
        .ok_or_else(|| EdgeError::Invalid(format!("add-routing-filter {name} without rules")))?;
    struct Rule {
        route: String,
        action: String,
        next_hop: String,
        priority: u64,
        custom: Vec<String>,
    }
    let mut parsed = Vec::new();
    for rule in rules {
        parsed.push(Rule {
            route: str_field(rule, "route")?.to_string(),
            action: rule
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("deny")
                .to_string(),
            next_hop: rule
                .get("nextHop")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            priority: rule.get("priority").and_then(u64_value).unwrap_or(0),
            custom: custom_lines(rule),
        });
    }
    parsed.sort_by_key(|rule| rule.priority);
    let Some(default_pos) = parsed.iter().position(|rule| rule.route == "0.0.0.0/0") else {
        return Err(EdgeError::Invalid(format!(
            "routing filter {name} has no default (0.0.0.0/0) rule"
        )));
    };
    let default_rule = parsed.remove(default_pos);
    let mut groups: Vec<(String, String, Vec<String>, Vec<String>)> = Vec::new();
    for rule in parsed {
        let can_group = matches!(
            groups.last(),
            Some((action, next_hop, custom, _))
                if *action == rule.action
                    && *next_hop == rule.next_hop
                    && *custom == rule.custom
        );
        if can_group {
            groups.last_mut().unwrap().3.push(rule.route);
        } else {
            groups.push((rule.action, rule.next_hop, rule.custom, vec![rule.route]));
        }
    }
    Ok(FilterGroups {
        name: name.to_string(),
        description,
        groups,
        default_rule: (
            default_rule.action,
            default_rule.next_hop,
            default_rule.custom,
        ),
    })
}

/// The routing daemons' spelling of an OSPF network type:
/// the backend's camelCase (`pointToPoint`) in kebab-case
/// (`point-to-point`).
fn kebab_network_type(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_uppercase() {
            if !out.is_empty() {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else if ch == '_' {
            out.push('-');
        } else {
            out.push(ch);
        }
    }
    out
}

/// The policy action spelling shared by FRR route-maps and
/// zebra-rs policies: the backend's `allow` is `permit`.
fn policy_action(action: &str) -> String {
    if action == "allow" {
        "permit".to_string()
    } else {
        "deny".to_string()
    }
}

/// The `custom` lines of a routing request in every
/// producer form: syncgen's array of strings, the
/// stored newline-joined string, and the stored array
/// of `{command}` objects.
fn custom_lines(params: &Value) -> Vec<String> {
    match params.get("custom") {
        Some(Value::String(text)) => text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(line) => Some(line.clone()),
                _ => item
                    .get("command")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The networks of an `add-routing-bgp` request:
/// syncgen's `{ipv4}` objects or bare CIDR strings.
fn bgp_networks(params: &Value) -> Result<Vec<String>, EdgeError> {
    let mut networks = Vec::new();
    if let Some(list) = params.get("networks").and_then(Value::as_array) {
        for network in list {
            match network {
                Value::String(cidr) if !cidr.is_empty() => networks.push(cidr.clone()),
                _ => networks.push(str_field(network, "ipv4")?.to_string()),
            }
        }
    }
    Ok(networks)
}

/// Drops the `/prefix` from a CIDR string, for the commands
/// that take bare addresses (GRE endpoints).
fn strip_prefix(addr: &str) -> &str {
    addr.split('/').next().unwrap_or(addr)
}

/// One Edge Loopback address parameter (ED-16),
/// normalised to CIDR form: a bare IP — the management
/// form of the feature (the operator "enters an IP";
/// the fork's device field validates a plain IPv4
/// address) — becomes a host prefix (`/32`, `/128`),
/// and a CIDR value passes through after validation.
/// A malformed address or prefix length is a
/// conversion error, never a guessed rendering.
/// Absent or empty parameters stay absent.
fn loopback_addr(params: &Value, key: &str, dev_id: &str) -> Result<Option<String>, EdgeError> {
    let raw = match params.get(key).and_then(Value::as_str) {
        Some(raw) if !raw.is_empty() => raw,
        _ => return Ok(None),
    };
    let invalid = || {
        EdgeError::Invalid(format!(
            "add-interface {dev_id}: invalid {key} address {raw}"
        ))
    };
    let ip: std::net::IpAddr = strip_prefix(raw).parse().map_err(|_| invalid())?;
    if let Some((_, plen)) = raw.split_once('/') {
        let plen: u32 = plen.parse().map_err(|_| invalid())?;
        let max = if ip.is_ipv4() { 32 } else { 128 };
        if plen > max {
            return Err(invalid());
        }
        Ok(Some(raw.to_string()))
    } else {
        let host = if ip.is_ipv4() { 32 } else { 128 };
        Ok(Some(format!("{raw}/{host}")))
    }
}

/// A boolean in any producer form crossing the
/// syncgen/agent boundary (patch 150 audit): a JSON
/// bool, the string spellings stored documents carry
/// (`true`/`yes`/`on`/`1`, `false`/`no`/`off`/`0`), or
/// the numbers 1/0. Anything else is unparseable, not
/// a silent default (the F37/G2 class).
fn bool_value(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" | "" => Some(false),
            _ => None,
        },
        Value::Number(number) => match number.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// One optional boolean field: absent/null stays
/// absent, a present value must parse in a producer
/// form or fail naming the field and its context.
fn bool_field(params: &Value, key: &str, context: &str) -> Result<Option<bool>, EdgeError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => bool_value(value).map(Some).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "{context}: field {key} value {value} is not a boolean"
            ))
        }),
    }
}

/// An unsigned integer in any producer form: a JSON
/// integer, an integral float (`10.0`, the F37 form),
/// or a numeric string (`"10"`, the TS-port form).
fn u64_value(value: &Value) -> Option<u64> {
    if let Some(number) = value.as_u64() {
        return Some(number);
    }
    if let Some(number) = value.as_f64() {
        if number.is_finite() && number >= 0.0 && number.fract() == 0.0 {
            return Some(number as u64);
        }
        return None;
    }
    value.as_str().and_then(|text| {
        let text = text.trim();
        text.parse::<u64>().ok().or_else(|| {
            text.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.0 && n.fract() == 0.0)
                .map(|n| n as u64)
        })
    })
}

/// One optional unsigned-integer field, with the same
/// absent/present discipline as [`bool_field`].
fn u64_field(params: &Value, key: &str, context: &str) -> Result<Option<u64>, EdgeError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => u64_value(value).map(Some).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "{context}: field {key} value {value} is not a non-negative integer"
            ))
        }),
    }
}

/// The MTU an interface request carries (F47): the
/// saved interface's `mtu`, which syncgen passes
/// through when present. Absent means 1500 — the
/// backend's device view defaults the stored field
/// the same way, so the plan and the saved document
/// agree — and a present value that does not parse,
/// or falls outside the range either stack accepts,
/// fails naming the field instead of silently keeping
/// the dataplane default (9000 on VPP, which is how
/// tranche 17's OSPF DBD came to advertise an MTU the
/// peer rejected).
fn interface_mtu(params: &Value, context: &str) -> Result<u64, EdgeError> {
    let mtu = u64_field(params, "mtu", context)?.unwrap_or(1500);
    if !(68..=65535).contains(&mtu) {
        return Err(EdgeError::Invalid(format!(
            "{context}: field mtu value {mtu} is outside the accepted range 68..=65535"
        )));
    }
    Ok(mtu)
}

/// An OSPF area in any producer form (the stored
/// schema allows a numeric string, an integer, or an
/// IPv4 string): normalised to the text the routing
/// daemons take, or an error naming the field.
fn area_value(value: &Value, context: &str) -> Result<String, EdgeError> {
    let invalid = || {
        EdgeError::Invalid(format!(
            "{context}: field area value {value} is not an OSPF area (integer or IPv4 form)"
        ))
    };
    match value {
        Value::String(text) => {
            let text = text.trim();
            if text.parse::<std::net::Ipv4Addr>().is_ok() || text.parse::<u32>().is_ok() {
                Ok(text.to_string())
            } else {
                Err(invalid())
            }
        }
        _ => u64_value(value)
            .and_then(|n| u32::try_from(n).ok())
            .map(|n| n.to_string())
            .ok_or_else(invalid),
    }
}

/// One interface's OSPF designation, merged from the
/// `routing` entry and the `ospf` object an
/// `add-interface` request carries (G1).
struct IfaceOspf {
    area: String,
    cost: Option<u64>,
    priority: Option<u64>,
    network_type: Option<String>,
    hello_interval: Option<u64>,
    dead_interval: Option<u64>,
    /// An authentication key was designated; no
    /// rendering exists yet, so the caller notes it
    /// instead of dropping it silently. The key value
    /// itself is never copied into a note.
    auth_key_present: bool,
    /// Designated keys with no rendering, named for a
    /// counted note.
    unrendered_keys: Vec<String>,
}

/// Parses an `add-interface` request's routing
/// designation (G1, patch 150). Every producer form
/// is accepted: the device document's string
/// (`routing: "OSPF,BGP"`), the list of names
/// (`["OSPF"]`), syncgen's list of objects
/// (`[{"protocol":"ospf","area":..,"cost":..}]`), and
/// the `ospf: {enabled, area, cost}` object syncgen
/// passes through — including when `routing` names
/// other protocols beside it, which the old syncgen
/// fold dropped. An unknown protocol, or a present
/// field that does not parse, fails naming it; an
/// explicit `ospf.enabled: false` wins over a routing
/// entry and is reported through `disabled_note`.
fn interface_ospf(
    params: &Value,
    dev_id: &str,
) -> Result<(Option<IfaceOspf>, Option<String>), EdgeError> {
    let context = format!("add-interface {dev_id}");
    let mut entry: Option<Value> = None;
    let mut named = false;
    let mut protocols: Vec<(String, Option<Value>)> = Vec::new();
    let push_names = |text: &str, protocols: &mut Vec<(String, Option<Value>)>| {
        for name in text.split(',') {
            let name = name.trim().to_ascii_lowercase();
            if !name.is_empty() {
                protocols.push((name, None));
            }
        }
    };
    match params.get("routing") {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => push_names(text, &mut protocols),
        Some(Value::Array(items)) => {
            for item in items {
                match item {
                    Value::String(text) => push_names(text, &mut protocols),
                    Value::Object(_) => {
                        let protocol =
                            item.get("protocol")
                                .and_then(Value::as_str)
                                .ok_or_else(|| {
                                    EdgeError::Invalid(format!(
                                        "{context}: routing entry {item} carries no protocol name"
                                    ))
                                })?;
                        protocols.push((protocol.trim().to_ascii_lowercase(), Some(item.clone())));
                    }
                    other => {
                        return Err(EdgeError::Invalid(format!(
                            "{context}: routing entry {other} is neither a protocol name nor an object"
                        )));
                    }
                }
            }
        }
        Some(other) => {
            return Err(EdgeError::Invalid(format!(
                "{context}: field routing value {other} is neither a string nor an array"
            )));
        }
    }
    for (protocol, object) in protocols {
        match protocol.as_str() {
            "ospf" => {
                named = true;
                if entry.is_none() {
                    entry = object;
                }
            }
            // BGP networks ride `add-routing-bgp`
            // (syncgen generates them from this same
            // designation); static/none designate no
            // dynamic protocol on the interface.
            "bgp" | "static" | "none" => {}
            other => {
                return Err(EdgeError::Invalid(format!(
                    "{context}: routing protocol {other} has no interface rendering (ospf, bgp, static, none)"
                )));
            }
        }
    }
    let ospf_obj = match params.get("ospf") {
        None | Some(Value::Null) => None,
        Some(object @ Value::Object(_)) => Some(object.clone()),
        Some(other) => {
            // The local-interface boolean form does not
            // belong on a physical interface; a bool
            // here is a designation without settings.
            match bool_value(other) {
                Some(true) => {
                    named = true;
                    None
                }
                Some(false) => {
                    return Ok((
                        None,
                        named.then(|| {
                            format!(
                                "{context}: ospf is disabled while routing names it; not rendered"
                            )
                        }),
                    ));
                }
                None => {
                    return Err(EdgeError::Invalid(format!(
                        "{context}: field ospf value {other} is neither an object nor a boolean"
                    )));
                }
            }
        }
    };
    if let Some(object) = &ospf_obj {
        if bool_field(object, "enabled", &context)? == Some(false) {
            return Ok((
                None,
                named.then(|| {
                    format!(
                        "{context}: ospf.enabled is false while routing names ospf; not rendered"
                    )
                }),
            ));
        }
        if bool_field(object, "enabled", &context)? == Some(true) {
            named = true;
        }
    }
    if !named {
        return Ok((None, None));
    }
    // Merge: the routing entry first, the ospf object
    // overriding field by field (syncgen derives both
    // from the same stored object, so they agree; a
    // hand-written set gets the object's values).
    let mut merged = entry.unwrap_or_else(|| Value::Object(Default::default()));
    let mut unrendered_keys = Vec::new();
    let mut auth_key_present = false;
    if let Some(object) = &ospf_obj {
        if let (Some(dst), Some(src)) = (merged.as_object_mut(), object.as_object()) {
            for (key, value) in src {
                if key != "enabled" && !value.is_null() {
                    dst.insert(key.clone(), value.clone());
                }
            }
        }
    }
    const KNOWN: &[&str] = &[
        "protocol",
        "area",
        "cost",
        "priority",
        "networkType",
        "helloInterval",
        "deadInterval",
        "key",
        "keyId",
    ];
    if let Some(object) = merged.as_object() {
        for (key, value) in object {
            if value.is_null() || (value.as_str() == Some("")) {
                continue;
            }
            if key == "key" || key == "keyId" {
                auth_key_present = true;
            } else if !KNOWN.contains(&key.as_str()) {
                unrendered_keys.push(key.clone());
            }
        }
    }
    let area = match merged.get("area") {
        None | Some(Value::Null) => "0.0.0.0".to_string(),
        Some(value) => area_value(value, &context)?,
    };
    let bounded = |key: &str, max: u64| -> Result<Option<u64>, EdgeError> {
        match u64_field(&merged, key, &context)? {
            Some(value) if value == 0 || value > max => Err(EdgeError::Invalid(format!(
                "{context}: field {key} value {value} is outside 1..={max}"
            ))),
            other => Ok(other),
        }
    };
    let priority = match u64_field(&merged, "priority", &context)? {
        Some(value) if value > 255 => {
            return Err(EdgeError::Invalid(format!(
                "{context}: field priority value {value} is outside 0..=255"
            )));
        }
        other => other,
    };
    let network_type = match merged.get("networkType") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if !text.is_empty() => Some(kebab_network_type(text)),
        Some(other) => {
            return Err(EdgeError::Invalid(format!(
                "{context}: field networkType value {other} is not a string"
            )));
        }
    };
    Ok((
        Some(IfaceOspf {
            area,
            cost: bounded("cost", 65535)?,
            priority,
            network_type,
            hello_interval: bounded("helloInterval", 65535)?,
            dead_interval: bounded("deadInterval", 65535)?,
            auth_key_present,
            unrendered_keys,
        }),
        None,
    ))
}

/// A BGP neighbor's `sendCommunity` designation (G2):
/// the stored/original form is a kind string (`all`,
/// `both`, `extended`, `large`, `standard`, or empty),
/// while syncgen emitted a JSON bool until patch 150
/// and a stored `true` still arrives in that form.
/// Both are accepted — `true` means `all`, the only
/// kind a bool can name — and anything else fails
/// naming the field instead of silently rendering
/// `no neighbor ... send-community all`.
fn send_community_value(neighbor: &Value, context: &str) -> Result<Option<String>, EdgeError> {
    match neighbor.get("sendCommunity") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(kind)) => {
            let kind = kind.trim().to_ascii_lowercase();
            match kind.as_str() {
                "" | "false" | "no" | "0" => Ok(None),
                "true" | "yes" | "1" => Ok(Some("all".to_string())),
                "all" | "both" | "extended" | "large" | "standard" => Ok(Some(kind)),
                _ => Err(EdgeError::Invalid(format!(
                    "{context}: field sendCommunity value {kind:?} is not a community kind (all, both, extended, large, standard)"
                ))),
            }
        }
        Some(value) => match bool_value(value) {
            Some(true) => Ok(Some("all".to_string())),
            Some(false) => Ok(None),
            None => Err(EdgeError::Invalid(format!(
                "{context}: field sendCommunity value {value} is neither a community kind nor a boolean"
            ))),
        },
    }
}

/// The internal transport loopback addresses of a PSK
/// tunnel: the routing loopback's address shifted by
/// 0.1.0.0 (10.100.0.7 → 10.101.0.7, the original edge's
/// `build_tunnel_second_loopback_ip`), and its /31 partner.
fn internal_loopback_addrs(addr: &str) -> Result<(String, String), EdgeError> {
    let (value, prefix) = parse_ipv4_cidr(addr)?;
    let internal = value.wrapping_add(0x0001_0000);
    Ok((
        format_ipv4_cidr(internal, prefix),
        format_ipv4_cidr(internal ^ 1, prefix),
    ))
}

/// The internal loopback's MAC: the backend derives the
/// routing loopback's MAC from the tunnel address's last
/// two octets (`02:00:27:fd:<l>:<h>`); the internal one
/// uses `fe` in place of `fd`.
fn internal_loopback_mac(addr: &str) -> Result<String, EdgeError> {
    let (value, _) = parse_ipv4_cidr(addr)?;
    Ok(format!(
        "02:00:27:fe:{:02x}:{:02x}",
        (value >> 8) & 0xff,
        value & 0xff
    ))
}

/// A QoS numeric field as `u64` (F37): the backend's
/// `convert_qos` emits percents and weights as JSON
/// floats (`20.0`), which `Value::as_u64` rejects, so
/// every configured value silently fell back to the
/// defaults (tranche 10: the kernel colour ladder ran
/// at the 65/80 defaults instead of the policy's
/// 20/50, and HTB classes rendered at full rate).
/// Accept integral floats (and round fractional ones)
/// alongside integers.
fn qos_u64(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|number| number.is_finite() && *number >= 0.0)
            .map(|number| number.round() as u64)
    })
}

fn str_field<'a>(params: &'a Value, key: &str) -> Result<&'a str, EdgeError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| EdgeError::Invalid(format!("missing or empty field {key}")))
}

/// Whether two LAN-NAT prefix strings name the same
/// prefix, tolerating a missing `/32` on a host form
/// (the F30 inverse-destination detection compares a
/// stored pair written by hand or by a driver against
/// the source pair). Unparseable strings compare by
/// exact text only.
fn lan_nat_prefix_eq(a: &str, b: &str) -> bool {
    fn parse(text: &str) -> Option<(std::net::Ipv4Addr, u8)> {
        let (addr, len) = match text.split_once('/') {
            Some((addr, len)) => (addr, len.parse().ok()?),
            None => (text, 32),
        };
        Some((addr.parse().ok()?, len))
    }
    match (parse(a), parse(b)) {
        (Some(left), Some(right)) => left == right,
        _ => a == b,
    }
}

/// Every address of a LAN NAT mapped prefix, for the
/// per-address NAT44 identity mappings `finish` emits
/// (F33). The network and broadcast addresses are
/// included: the plugin translates by prefix offset,
/// so they are mapped addresses like any other, and
/// an identity mapping for one nobody sends to is
/// inert. A prefix wider than
/// [`LAN_NAT_IDENTITY_MAX`] addresses, or one that
/// does not parse as IPv4, is an error naming it —
/// the identity mapping is what lets inbound
/// initiation past NAT44 out2in, so degrading
/// silently would leave it dropped.
fn lan_nat_identity_addresses(prefix: &str) -> Result<Vec<String>, EdgeError> {
    let (addr, len) = match prefix.split_once('/') {
        Some((addr, len)) => (addr, len.parse::<u8>().ok()),
        None => (prefix, Some(32)),
    };
    let (Ok(addr), Some(len)) = (addr.parse::<std::net::Ipv4Addr>(), len) else {
        return Err(EdgeError::Invalid(format!(
            "add-lan-nat-policy: mapped prefix {prefix} is not an IPv4 prefix; its NAT44 identity mappings cannot be rendered"
        )));
    };
    if !(24..=32).contains(&len) {
        return Err(EdgeError::Invalid(format!(
            "add-lan-nat-policy: mapped prefix {prefix} spans more than {LAN_NAT_IDENTITY_MAX} addresses; NAT44 identity mappings are per address, so split it into prefixes of /24 or narrower for inbound initiation to pass NAT44 out2in"
        )));
    }
    let count = 1u32 << (32 - len);
    let base = u32::from(addr) & (!0u32 << (32 - len));
    Ok((0..count)
        .map(|offset| std::net::Ipv4Addr::from(base + offset).to_string())
        .collect())
}

/// A port field in either wire form: the fork backend
/// stores ports as strings (`vxlanPort`, tunnel
/// `srcPort`/`dstPort`), while hand-written request sets
/// carry numbers. Both must translate (F1).
fn port_field(params: &Value, key: &str) -> Option<u64> {
    params.get(key).and_then(u64_value)
}

/// Translates one sync request set into an [`EdgePlan`].
///
/// `names` maps each `dev_id` (PCI address) to the VPP
/// interface name the applier resolved on this machine.
pub fn translate(
    requests: &[Value],
    names: &HashMap<String, String>,
) -> Result<EdgePlan, EdgeError> {
    translate_with_plane(requests, names, ControlPlane::Frr)
}

/// Translates one sync request set into an [`EdgePlan`]
/// for the given control plane.
pub fn translate_with_plane(
    requests: &[Value],
    names: &HashMap<String, String>,
    plane: ControlPlane,
) -> Result<EdgePlan, EdgeError> {
    translate_with_options(requests, names, plane, DataPlane::VppDpdk)
}

/// Translates one sync request set into an [`EdgePlan`]
/// for the given control and data planes.
pub fn translate_with_options(
    requests: &[Value],
    names: &HashMap<String, String>,
    plane: ControlPlane,
    dataplane: DataPlane,
) -> Result<EdgePlan, EdgeError> {
    translate_with_physical_names(requests, names, &HashMap::new(), plane, dataplane)
}

/// Translates one sync request set into an [`EdgePlan`]
/// for the given control and data planes, with the
/// ED-18a af-packet WAN interfaces' physical kernel
/// netdev names by `dev_id` (design section 3.4: the
/// translator needs the `dev_id` -> physical-name
/// mapping to render the HTB tree on the physical
/// netdev, from the same inventory/name-book machinery
/// the name resolution uses). Only listed af-packet
/// WAN interfaces belong in `physical_names`; a QoS
/// policy bound to a `dev_id` absent from it keeps
/// patch 47's counted degradation, and the real
/// target's pre-flight refuses the underlying
/// list/configuration disagreement before applying.
/// Ignored on every data plane but
/// `VppDpdkAfPacketWan`.
/// The fail-closed shape scan for the cradle data plane
/// (F76-F78, maintainer decision 2026-12-27): shapes
/// tranche 35 measured fail-open on cradle -- firewall
/// deny (including the inbound deny-all tail), LAN-NAT
/// 1:1 and port-forward, tunnels and IKEv2 -- are named
/// here so the apply is refused instead of silently
/// forwarding plaintext or untranslated traffic. The
/// scan judges the *desired* request set only:
/// `remove-*` verbs, empty rule sets and retraction to
/// an empty shape pass, so teardown and plane switches
/// away from cradle never wedge; other data planes are
/// unaffected. Masquerade alone (including the
/// `wanNatEnabled` default) is deliberately absent: it
/// stays disclosed-and-watched until the bridge-punt
/// probe, and only refuses when it coexists with a
/// shape named here. Outbound permit-only firewall
/// rules also pass (the original's outbound default is
/// allow; the plan note discloses non-enforcement).
fn cradle_fail_closed_shapes(requests: &[Value]) -> Vec<String> {
    let mut shapes = Vec::new();
    for request in requests {
        let verb = request.get("message").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match verb {
            "add-tunnel" | "modify-tunnel" => {
                let mode = params
                    .get("encryption-mode")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let id = params
                    .get("tunnel-id")
                    .map(|value| match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_else(|| "?".to_string());
                if mode == "ikev2" {
                    shapes.push(format!(
                        "IKEv2 tunnel {id} (encryption-mode ikev2, PSK and certificate forms; F78)"
                    ));
                } else {
                    shapes.push(format!("tunnel {id} (encryption-mode {mode}; F77)"));
                }
            }
            "add-lan-nat-policy" => {
                if let Some(rules) = params.get("nat44-1to1").and_then(Value::as_array) {
                    if !rules.is_empty() {
                        shapes.push(format!("LAN-NAT 1:1 policy ({} rule(s); F76)", rules.len()));
                    }
                }
            }
            "add-firewall-policy" => {
                if let Some(rules) = params
                    .get("outbound")
                    .and_then(|outbound| outbound.get("rules"))
                    .and_then(Value::as_array)
                {
                    for rule in rules {
                        let permit = rule
                            .get("action")
                            .and_then(|action| action.get("permit"))
                            .and_then(bool_value);
                        if permit != Some(true) {
                            let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
                            shapes.push(format!("firewall deny rule {id} (outbound; F76)"));
                        }
                    }
                }
                if let Some(inbound) = params.get("inbound").and_then(Value::as_object) {
                    let mut groups: Vec<&String> = inbound.keys().collect();
                    groups.sort();
                    for group in groups {
                        let rules = inbound[group]
                            .get("rules")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        for rule in &rules {
                            let id = rule.get("id").and_then(Value::as_str).unwrap_or("?");
                            match group.as_str() {
                                "portForward" => shapes.push(format!(
                                    "LAN-NAT port-forward rule {id} (F76)"
                                )),
                                "nat1to1" => {
                                    shapes.push(format!("LAN-NAT 1:1 rule {id} (F76)"))
                                }
                                _ => shapes.push(format!(
                                    "firewall inbound rule {id} (group {group}, inbound deny-all; F76)"
                                )),
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    shapes
}

pub fn translate_with_physical_names(
    requests: &[Value],
    names: &HashMap<String, String>,
    physical_names: &HashMap<String, String>,
    plane: ControlPlane,
    dataplane: DataPlane,
) -> Result<EdgePlan, EdgeError> {
    if dataplane == DataPlane::Cradle {
        let shapes = cradle_fail_closed_shapes(requests);
        if !shapes.is_empty() {
            return Err(EdgeError::Invalid(format!(
                "cradle data plane: fail-closed refusal (F76-F78, maintainer decision 2026-12-27): {} -- measured fail-open on cradle in tranche 35 (plaintext/untranslated egress, deny traffic passed, IKE never egressed); remove the shape or select another data plane. Masquerade alone remains disclosed-and-watched and does not refuse",
                shapes.join("; ")
            )));
        }
    }
    let mut translator = Translator::with_options(plane, dataplane);
    translator.af_packet_physical = physical_names.clone();
    // Pre-pass: the configured per-interface RX
    // bandwidth (`bandwidthMbps` in the add-interface
    // params, part of the management config) feeds the
    // QoS policer rates; collect it before the main
    // pass so the verb order in the set does not
    // matter (the original reads it from its stored
    // device config, which is order-free the same way).
    // The TX figure feeds the kernel-family HTB tree
    // rates (ED-07) and is collected alongside.
    for request in requests {
        if request.get("message").and_then(Value::as_str) == Some("add-interface") {
            let params = request.get("params").cloned().unwrap_or(Value::Null);
            let Ok(dev_id) = str_field(&params, "dev_id") else {
                continue;
            };
            let bandwidth = params.get("bandwidthMbps");
            if let Some(rx) = bandwidth
                .and_then(|bandwidth| bandwidth.get("rx"))
                .and_then(u64_value)
            {
                translator.iface_rx_mbps.insert(dev_id.to_string(), rx);
            }
            if let Some(tx) = bandwidth
                .and_then(|bandwidth| bandwidth.get("tx"))
                .and_then(u64_value)
            {
                translator.iface_tx_mbps.insert(dev_id.to_string(), tx);
            }
        }
    }
    for request in requests {
        let verb = request
            .get("message")
            .and_then(Value::as_str)
            .ok_or_else(|| EdgeError::Invalid("request without a message verb".into()))?;
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match verb {
            "add-interface" => translator.add_interface(&params, names)?,
            "remove-interface" => translator.remove_interface(&params, names)?,
            "add-local-interface" => translator.add_local_interface(&params)?,
            "remove-local-interface" => translator.remove_local_interface(&params)?,
            "add-local-span" => translator.local_span(&params, names, false)?,
            "remove-local-span" => translator.local_span(&params, names, true)?,
            "add-ospf-interface" => translator.add_ospf_interface(&params)?,
            "add-route" => translator.add_route(&params, false)?,
            "remove-route" => translator.add_route(&params, true)?,
            "add-tunnel" | "modify-tunnel" => translator.add_tunnel(&params)?,
            "remove-tunnel" => translator.remove_tunnel(&params)?,
            "add-ospf" => translator.add_ospf(&params)?,
            "add-routing-general" => translator.add_routing_general(&params),
            "add-routing-filter" => translator.add_routing_filter(&params)?,
            "add-routing-bgp" | "modify-routing-bgp" => translator.add_routing_bgp(&params)?,
            "remove-ospf" | "remove-routing-bgp" | "remove-routing-filter" => {
                translator.notes.push(format!(
                    "{verb}: teardown is derived from the previous plan by the applier"
                ))
            }
            "add-firewall-policy" => translator.add_firewall_policy(&params, names)?,
            "add-lan-nat-policy" => translator.add_lan_nat_policy(&params, names)?,
            "remove-firewall-policy" | "remove-lan-nat-policy" => translator.notes.push(format!(
                "{verb}: teardown is derived from the previous plan by the applier"
            )),
            "add-qos-traffic-map" => {
                if translator.dataplane.uses_vpp() {
                    translator.add_qos_traffic_map(&params)
                } else {
                    translator.add_qos_traffic_map_kernel(&params)
                }
            }
            "add-qos-policy" => {
                if translator.dataplane.uses_vpp() {
                    translator.add_qos_policy(&params, names)?
                } else {
                    translator.add_qos_policy_kernel(&params, names)?
                }
            }
            "add-application" => translator.add_application(&params)?,
            "remove-application" => {
                translator.applications.clear();
                translator.notes.push(
                    "remove-application: teardown is derived from the previous plan by the applier"
                        .into(),
                )
            }
            "add-multilink-policy" => translator.add_multilink_policy(&params)?,
            "remove-qos-policy" | "remove-qos-traffic-map" => translator.notes.push(format!(
                "{verb}: teardown is derived from the previous plan by the applier"
            )),
            "remove-multilink-policy" => translator.remove_multilink_policy(&params)?,
            "add-vxlan-config" => translator.add_vxlan_config(&params)?,
            "add-switch" => translator.add_switch(&params, names)?,
            "add-vrrp-group" => translator.add_vrrp_group(&params, names)?,
            "add-dhcp-config" => translator.add_dhcp_config(&params)?,
            "add-lte" => translator.add_lte(&params, names)?,
            "remove-lte" => translator.remove_lte(&params),
            "add-link-monitor" | "modify-link-monitor" => translator.add_link_monitor(&params)?,
            "remove-link-monitor" => translator.remove_link_monitor(&params)?,
            "add-healing-policy" | "modify-healing-policy" => {
                translator.add_healing_policy(&params)?
            }
            "remove-healing-policy" => translator.remove_healing_policy(&params)?,
            "remove-switch" | "remove-vrrp-group" | "remove-dhcp-config" => translator.notes.push(
                format!("{verb}: teardown is derived from the previous plan by the applier"),
            ),
            "start-router" => translator
                .notes
                .push("start-router: activation is performed by the applier".into()),
            "stop-router" => translator
                .notes
                .push("stop-router: deactivation is performed by the applier".into()),
            other => return Err(EdgeError::Unsupported(other.to_string())),
        }
    }
    translator.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names() -> HashMap<String, String> {
        HashMap::from([
            (
                "pci:0000:00:08.0".to_string(),
                "GigabitEthernet0/8/0".to_string(),
            ),
            (
                "pci:0000:00:09.0".to_string(),
                "GigabitEthernet0/9/0".to_string(),
            ),
        ])
    }

    #[test]
    fn translates_a_small_sync_set() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-ospf-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "area": "0.0.0.0", "cost": 10,
                "priority": 1, "networkType": "broadcast"
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.20.0.0/16", "via": "203.0.113.1", "redistributeViaOSPF": true
            }}),
            json!({"entity": "agent", "message": "start-router", "params": {}}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "set interface ip address GigabitEthernet0/8/0 203.0.113.2/30",
                "set interface mtu packet 1500 GigabitEthernet0/8/0",
                "set interface state GigabitEthernet0/8/0 up",
                "lcp create GigabitEthernet0/8/0 host-if vpp0",
                "set interface ip address GigabitEthernet0/9/0 192.168.1.1/24",
                "set interface mtu packet 1500 GigabitEthernet0/9/0",
                "set interface state GigabitEthernet0/9/0 up",
                "lcp create GigabitEthernet0/9/0 host-if vpp1",
            ]
        );
        assert_eq!(
            plan.frr_config,
            vec![
                "interface vpp1",
                " ip ospf area 0.0.0.0",
                " ip ospf cost 10",
                " ip ospf priority 1",
                " ip ospf network broadcast",
                "!",
                "router ospf",
                " redistribute static",
                "!",
                "ip route 10.20.0.0/16 203.0.113.1 vpp0",
                "!",
            ]
        );
        // start-router, plus the plain-DIA fallback
        // disclosure: the WAN carries no gateway, so
        // no IPv4 default-route candidate derives (F60).
        assert_eq!(plan.notes.len(), 2);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("no IPv4 default-route candidate")),
            "{:?}",
            plan.notes
        );
        assert!(plan.default_routes.is_empty());
    }

    #[test]
    fn dhcp_interfaces_get_no_address_command() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "yes", "addr": "", "addr6": ""
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "set interface mtu packet 1500 GigabitEthernet0/8/0",
                "set interface state GigabitEthernet0/8/0 up",
                "lcp create GigabitEthernet0/8/0 host-if vpp0",
            ]
        );
        assert!(plan.notes[0].contains("DHCP"));
    }

    #[test]
    fn interface_mtu_reaches_the_vpp_interface_and_kernel_device() {
        // F47: the saved MTU was consumed by nobody, so
        // the VPP interface and its linux-cp tap kept
        // VPP's 9000 default against a saved 1500 and
        // OSPF DBD advertised an MTU the peer rejected.
        // Every producer form renders; absent defaults
        // to 1500 (the backend device view's default);
        // a present unparseable or out-of-range value
        // fails naming the field.
        for (mtu, rendered) in [
            (json!(1492), 1492),
            (json!("9000"), 9000),
            (json!(1500.0), 1500),
        ] {
            let requests = vec![
                json!({"entity": "agent", "message": "add-interface", "params": {
                    "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                    "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "", "mtu": mtu
                }}),
            ];
            let plan = translate(&requests, &names()).unwrap();
            let mtu_line = format!("set interface mtu packet {rendered} GigabitEthernet0/8/0");
            let mtu_pos = plan.vpp_cli.iter().position(|line| line == &mtu_line);
            let lcp_pos = plan
                .vpp_cli
                .iter()
                .position(|line| line == "lcp create GigabitEthernet0/8/0 host-if vpp0");
            assert!(
                mtu_pos.is_some() && mtu_pos < lcp_pos,
                "MTU renders before the pair is created: {:?}",
                plan.vpp_cli
            );
            // Kernel-family form: the device itself.
            let plan =
                translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                    .unwrap();
            assert!(
                plan.host_commands.contains(&format!(
                    "ip link set dev GigabitEthernet0/8/0 mtu {rendered}"
                )),
                "{:?}",
                plan.host_commands
            );
        }
        for mtu in [json!("jumbo"), json!(0), json!(65536), json!(-1)] {
            let requests = vec![
                json!({"entity": "agent", "message": "add-interface", "params": {
                    "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                    "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "", "mtu": mtu
                }}),
            ];
            let err = translate(&requests, &names()).unwrap_err();
            assert!(
                format!("{err:?}").contains("mtu"),
                "present-but-invalid mtu fails by name: {err:?}"
            );
        }
    }

    #[test]
    fn redist_acl_bodies_exist_without_lan_nat() {
        // P6-11d (tranche 17): both redistribution
        // route-maps matched access-lists with no body,
        // so bgpd logged NO_MATCH warnings on every
        // apply. The skeleton ACLs are explicit deny-any
        // bodies; with LAN NAT prefixes the permit
        // entries are the body and no deny-any shadows
        // them.
        let requests = vec![
            json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                "localAsn": 65001, "neighbors": []
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        for line in [
            "access-list flexiwan-redist-bgp-acl deny any",
            "access-list flexiwan-redist-lan-nat-acl deny any",
        ] {
            assert!(
                plan.frr_config.contains(&line.to_string()),
                "{line} in {:?}",
                plan.frr_config
            );
        }
    }

    #[test]
    fn unknown_verbs_fail_the_translation() {
        let requests = vec![json!({"entity": "agent", "message": "add-telepathy", "params": {}})];
        let err = translate(&requests, &names()).unwrap_err();
        assert_eq!(err, EdgeError::Unsupported("add-telepathy".to_string()));
    }

    fn psk_tunnel() -> Value {
        json!({"entity": "agent", "message": "add-tunnel", "params": {
            "tunnel-id": 3, "encryption-mode": "psk",
            "dev_id": "pci:0000:00:08.0",
            "src": "203.0.113.2", "dst": "198.51.100.2",
            "srcPort": 4789, "dstPort": 4789,
            "ipsec": {
                "local-sa": {"spi": 1020, "crypto-alg": "aes-cbc-128",
                    "crypto-key": "1020aa794f574265564551694d653768",
                    "integr-alg": "sha1-96",
                    "integr-key": "1020ff4b55523947594d6d3547666b45764e6a58"},
                "remote-sa": {"spi": 2010, "crypto-alg": "aes-cbc-128",
                    "crypto-key": "2010aa794f574265564551694d653768",
                    "integr-alg": "sha1-96",
                    "integr-key": "2010ff4b55523947594d6d3547666b45764e6a58"}
            },
            "loopback-iface": {"addr": "10.100.0.7/31", "mac": "02:00:27:fd:00:07",
                "mtu": 1420, "routing": "ospf", "ospf-cost": 10}
        }})
    }

    #[test]
    fn translates_a_psk_tunnel() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            psk_tunnel(),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "set interface ip address GigabitEthernet0/8/0 203.0.113.2/30",
                "set interface mtu packet 1500 GigabitEthernet0/8/0",
                "set interface state GigabitEthernet0/8/0 up",
                "lcp create GigabitEthernet0/8/0 host-if vpp0",
                "create loopback interface instance 0",
                "set interface ip address loop0 10.100.0.7/31",
                "set interface mac address loop0 02:00:27:fd:00:07",
                "set interface mtu packet 1420 loop0",
                "set interface l2 learn loop0 disable",
                "set interface state loop0 up",
                "lcp create loop0 host-if vpp1",
                "create loopback interface instance 1",
                "set interface ip address loop1 10.101.0.7/31",
                "set interface mac address loop1 02:00:27:fe:00:07",
                "set interface mtu packet 9000 loop1",
                "set interface l2 learn loop1 disable",
                "set interface state loop1 up",
                "ipsec sa add 100 spi 1020 esp crypto-alg aes-cbc-128 crypto-key 1020aa794f574265564551694d653768 integ-alg sha1-96 integ-key 1020ff4b55523947594d6d3547666b45764e6a58",
                "ipsec sa add 101 spi 2010 esp crypto-alg aes-cbc-128 crypto-key 2010aa794f574265564551694d653768 integ-alg sha1-96 integ-key 2010ff4b55523947594d6d3547666b45764e6a58",
                "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb",
                // F45: IP4 enabled on the protected GRE
                // (unnumbered, borrowing loop1) or a
                // tunnel-mode peer's decrypted inner GRE
                // drops at ip4-not-enabled.
                "set interface unnumbered gre0 use loop1",
                "ipsec tunnel protect add gre0 sa-in 100 sa-out 101",
                "set interface state gre0 up",
                "set interface l2 bridge loop0 1 bvi",
                "set interface l2 bridge gre0 1",
                "set interface l2 bridge loop1 2 bvi",
                "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 4789 dst_port 4789 vni 3",
                "set interface state vxlan_tunnel0 up",
                "set interface l2 bridge vxlan_tunnel0 2",
            ]
        );
        assert_eq!(
            plan.frr_config,
            vec![
                "interface vpp1",
                " ip ospf network point-to-point",
                " ip ospf cost 10",
                "!",
                "router ospf",
                " network 10.100.0.7/31 area 0.0.0.0",
                "!",
            ]
        );
    }

    #[test]
    fn translates_an_unencrypted_tunnel() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1450, "tcp-mss-clamp": 1410, "routing": "ospf"}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "create loopback interface instance 0",
                "set interface ip address loop0 10.100.0.2/31",
                "set interface mac address loop0 02:00:27:fd:00:02",
                "set interface mtu packet 1450 loop0",
                "set interface l2 learn loop0 disable",
                "set interface state loop0 up",
                "lcp create loop0 host-if vpp0",
                "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 vni 1",
                "set interface state vxlan_tunnel0 up",
                "set interface l2 bridge loop0 1 bvi",
                "set interface l2 bridge vxlan_tunnel0 1",
                // F25: the original agent's MSS clamp form on
                // the routing loopback.
                "set interface tcp-mss-clamp loop0 ip4 tx ip4-mss 1410 ip6 tx ip6-mss 1410",
            ]
        );
    }

    #[test]
    fn stat_interfaces_name_counter_sources_per_plane() {
        // F7: the plan records which device carries each
        // reported interface/tunnel counter, keyed the
        // original's way (devId / tunnel number).
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf"}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.stat_interfaces,
            vec![
                StatInterface {
                    key: "pci:0000:00:08.0".to_string(),
                    tunnel: false,
                    device: "GigabitEthernet0/8/0".to_string(),
                    kernel: false,
                },
                StatInterface {
                    key: "1".to_string(),
                    tunnel: true,
                    device: "vxlan_tunnel0".to_string(),
                    kernel: false,
                },
            ]
        );
        // Kernel plane: same keys, kernel devices.
        let kernel_names = HashMap::from([("pci:0000:00:08.0".to_string(), "enp0s8".to_string())]);
        let plan = translate_with_options(
            &requests,
            &kernel_names,
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert_eq!(
            plan.stat_interfaces,
            vec![
                StatInterface {
                    key: "pci:0000:00:08.0".to_string(),
                    tunnel: false,
                    device: "enp0s8".to_string(),
                    kernel: true,
                },
                StatInterface {
                    key: "1".to_string(),
                    tunnel: true,
                    device: "fwvx1".to_string(),
                    kernel: true,
                },
            ]
        );
    }

    #[test]
    fn translates_an_ikev2_tunnel() {
        let mut tunnel = psk_tunnel();
        tunnel["params"]["encryption-mode"] = json!("ikev2");
        tunnel["params"].as_object_mut().unwrap().remove("ipsec");
        tunnel["params"]["ikev2"] = json!({
            "psk": "shared-secret", "role": "initiator",
            "local-device-id": "edge-a", "remote-device-id": "edge-b",
            "ike": {"crypto-alg": "aes-cbc-128", "integ-alg": "sha1-96", "dh-group": "modp2048"},
            "esp": {"crypto-alg": "aes-cbc-128", "integ-alg": "sha1-96"},
            "pfs": true, "lifetime": 3600, "ike_lifetime": 86400
        });
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            tunnel,
        ];
        let plan = translate(&requests, &names()).unwrap();
        // The dataplane mirrors PSK mode minus the static
        // SAs and their tunnel protection.
        assert!(plan
            .vpp_cli
            .contains(&"create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb".to_string()));
        // F45: the protected GRE borrows the transport
        // loopback's address so IP4 is enabled on it for a
        // tunnel-mode peer's decrypted inner GRE packet.
        assert!(plan
            .vpp_cli
            .contains(&"set interface unnumbered gre0 use loop1".to_string()));
        assert!(!plan.vpp_cli.iter().any(|line| line.starts_with("ipsec")));
        assert_eq!(
            plan.vpp_api,
            vec![
                "ikev2 profile add tunnel_3",
                "ikev2 profile set tunnel_3 tunnel-interface gre0",
                "ikev2 profile set tunnel_3 gateway interface loop1 address 10.101.0.6",
                "ikev2 profile set tunnel_3 auth shared-key shared-secret",
                "ikev2 profile set tunnel_3 replay-check on",
                "ikev2 profile set tunnel_3 id local edge-a",
                "ikev2 profile set tunnel_3 id remote edge-b",
                "ikev2 profile set tunnel_3 ike-crypto-alg aes-cbc 128 ike-integ-alg sha1-96 ike-dh modp2048",
                "ikev2 profile set tunnel_3 esp-crypto-alg aes-cbc 128 esp-integ-alg sha1-96",
                "ikev2 profile set tunnel_3 lifetime ike 86400 child 3600 pfs true",
                "ikev2 initiate tunnel_3",
                // General WAN NAT (F4) rides every set with
                // a NAT-enabled WAN interface.
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 interface address GigabitEthernet0/8/0",
                // F24: the VXLAN endpoint bypass, or
                // NAT44 out2in drops inbound tunnel
                // traffic before decap.
                "nat44 identity-mapping GigabitEthernet0/8/0 udp 4789",
                "local-control GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
        // The anti-replay window rides as a vpp_cli line
        // (no binary-API setter upstream); the applier
        // defers it until after the profile above exists.
        assert!(plan
            .vpp_cli
            .contains(&"ikev2 profile set tunnel_3 anti-replay-window 512".to_string()));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("anti-replay window set to 512")));
    }

    #[test]
    fn vpp_ikev2_proposals_carry_key_size_and_id_types() {
        // The tranche-11 peer shape (F39): bare cipher
        // name, key size in its own field, modelled
        // id types. The rendering is the pinned CLI
        // syntax with the size explicit — the pre-F39
        // line dropped the size (AES-128 proposed for
        // a modelled AES-256) and the id types.
        let mut tunnel = psk_tunnel();
        tunnel["params"]["encryption-mode"] = json!("ikev2");
        tunnel["params"].as_object_mut().unwrap().remove("ipsec");
        tunnel["params"]["ikev2"] = json!({
            "psk": "shared-secret", "role": "initiator",
            "local-device-id-type": "ip4-addr", "local-device-id": "10.10.1.1",
            "remote-device-id-type": "ip4-addr", "remote-device-id": "10.10.1.2",
            "ike": {"crypto-alg": "aes-cbc", "integ-alg": "hmac-sha2-256-128",
                    "dh-group": "modp-2048", "key-size": 256},
            "esp": {"crypto-alg": "aes256", "integ-alg": "hmac-sha2-256-128",
                    "key-size": "256"}
        });
        let plan = translate(&[tunnel], &names()).unwrap();
        for line in [
            "ikev2 profile set tunnel_3 id local ip4-addr 10.10.1.1",
            "ikev2 profile set tunnel_3 id remote ip4-addr 10.10.1.2",
            "ikev2 profile set tunnel_3 ike-crypto-alg aes-cbc 256 ike-integ-alg hmac-sha2-256-128 ike-dh modp-2048",
            "ikev2 profile set tunnel_3 esp-crypto-alg aes-cbc 256 esp-integ-alg hmac-sha2-256-128",
        ] {
            assert!(plan.vpp_api.contains(&line.to_string()), "{line}: {:?}", plan.vpp_api);
        }
        // Apply notes never carry the PSK.
        assert!(
            plan.notes
                .iter()
                .all(|note| !note.contains("shared-secret")),
            "{:?}",
            plan.notes
        );

        // AEAD renders without an integrity token; a
        // non-AEAD IKE proposal without one fails
        // translation by name, before any profile
        // exists (the tranche-11 residue shape).
        let mut tunnel = psk_tunnel();
        tunnel["params"]["encryption-mode"] = json!("ikev2");
        tunnel["params"].as_object_mut().unwrap().remove("ipsec");
        tunnel["params"]["ikev2"] = json!({
            "psk": "shared-secret", "role": "initiator",
            "ike": {"crypto-alg": "aes-gcm-16-256", "dh-group": "ecp-256"},
            "esp": {"crypto-alg": "aes-gcm-16", "key-size": 128}
        });
        let plan = translate(&[tunnel], &names()).unwrap();
        assert!(plan.vpp_api.contains(
            &"ikev2 profile set tunnel_3 ike-crypto-alg aes-gcm-16 256 ike-dh ecp-256".to_string()
        ));
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_3 esp-crypto-alg aes-gcm-16 128".to_string()));

        let mut tunnel = psk_tunnel();
        tunnel["params"]["encryption-mode"] = json!("ikev2");
        tunnel["params"].as_object_mut().unwrap().remove("ipsec");
        tunnel["params"]["ikev2"] = json!({
            "psk": "shared-secret", "role": "initiator",
            "ike": {"crypto-alg": "aes-cbc", "dh-group": "modp-2048", "key-size": 256}
        });
        let err = translate(&[tunnel], &names()).unwrap_err();
        assert!(format!("{err}").contains("without an integ-alg"), "{err}");
        assert!(!format!("{err}").contains("shared-secret"), "{err}");
    }

    fn ikev2_kernel_tunnel(ikev2: Value) -> Value {
        let mut tunnel = psk_tunnel();
        tunnel["params"]["encryption-mode"] = json!("ikev2");
        tunnel["params"].as_object_mut().unwrap().remove("ipsec");
        tunnel["params"]["ikev2"] = ikev2;
        tunnel
    }

    #[test]
    fn kernel_dataplane_renders_an_ikev2_tunnel_as_swanctl() {
        let tunnel = ikev2_kernel_tunnel(json!({
            "psk": "shared-secret", "role": "initiator",
            "local-device-id": "edge-a", "remote-device-id": "edge-b",
            "ike": {"crypto-alg": "aes-cbc-128", "integ-alg": "sha1-96", "dh-group": "modp2048"},
            "esp": {"crypto-alg": "aes-cbc-128", "integ-alg": "sha1-96"},
            "pfs": true, "lifetime": 3600, "ike_lifetime": 86400
        }));
        let plan = translate_with_options(
            &[tunnel],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        // The GRE device is the psk form's, but no static
        // xfrm state is generated: the daemon negotiates.
        assert!(plan.host_commands.contains(
            &"ip tunnel add fwg3 mode gre local 203.0.113.2 remote 198.51.100.2 ttl 255"
                .to_string()
        ));
        assert!(!plan.host_commands.iter().any(|line| line.contains("xfrm")));
        // The whole IKEv2 parameter set lands in the one
        // swanctl host file (0600: it carries the PSK).
        // PFS is the esp proposal's DH group, taken from
        // the ike proposal when the esp spec has none.
        assert_eq!(plan.host_files.len(), 1);
        let conf = &plan.host_files[0];
        assert_eq!(conf.path, SWANCTL_CONF_PATH);
        assert_eq!(conf.mode, 0o600);
        assert_eq!(
            conf.content,
            "# Managed by reflexion-agent: the kernel-family IKEv2\n\
             # tunnels of the applied configuration, in swanctl.conf\n\
             # syntax. The applier rewrites this file when the plan\n\
             # changes it and removes it with the last tunnel.\n\
             connections {\n\
             \x20   tunnel-3 {\n\
             \x20       local_addrs = 203.0.113.2\n\
             \x20       remote_addrs = 198.51.100.2\n\
             \x20       version = 2\n\
             \x20       proposals = aes128-sha1-modp2048\n\
             \x20       rekey_time = 86400s\n\
             \x20       local {\n\
             \x20           auth = psk\n\
             \x20           id = edge-a\n\
             \x20       }\n\
             \x20       remote {\n\
             \x20           auth = psk\n\
             \x20           id = edge-b\n\
             \x20       }\n\
             \x20       children {\n\
             \x20           tunnel-3 {\n\
             \x20               local_ts = 203.0.113.2/32[gre]\n\
             \x20               remote_ts = 198.51.100.2/32[gre]\n\
             \x20               esp_proposals = aes128-sha1-modp2048\n\
             \x20               rekey_time = 3600s\n\
             \x20               replay_window = 512\n\
             \x20               start_action = start\n\
             \x20           }\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             secrets {\n\
             \x20   ike-tunnel-3 {\n\
             \x20       id = edge-b\n\
             \x20       secret = \"shared-secret\"\n\
             \x20   }\n\
             }\n"
        );
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("GRE protected by strongSwan IKEv2")));
    }

    #[test]
    fn ikev2_certificate_tunnel_renders_as_swanctl_and_cradle_refuses() {
        // The responder-side shape: certificate only, no
        // proposals or lifetimes in the request.
        let tunnel = ikev2_kernel_tunnel(json!({
            "role": "responder",
            "local-device-id": "edge-a",
            "remote-device-id": "edge-b",
            "certificate": [
                "-----BEGIN CERTIFICATE-----\n",
                "QUJD\n",
                "-----END CERTIFICATE-----\n"
            ]
        }));
        // F78: cradle refuses the IKEv2 shape by name;
        // the kernel plane renders the swanctl form.
        let err = translate_with_options(
            std::slice::from_ref(&tunnel),
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("IKEv2 tunnel"), "{err}");
        assert!(err.contains("F78"), "{err}");
        let plan =
            translate_with_options(&[tunnel], &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        // The remote certificate rides the plan as a
        // host file under strongSwan's certificate
        // directory, fragments joined.
        assert_eq!(plan.host_files.len(), 2);
        let cert = &plan.host_files[1];
        assert_eq!(cert.path, "/etc/swanctl/x509/remote_certificate_edge-b.pem");
        assert_eq!(cert.mode, 0o644);
        assert_eq!(
            cert.content,
            "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
        );
        let conf = &plan.host_files[0];
        assert_eq!(conf.path, SWANCTL_CONF_PATH);
        assert!(conf.content.contains("auth = pubkey"), "{}", conf.content);
        // F50: strongSwan remote id is the DN form
        // CN=<machineId> -- the identity the peer
        // presents from its CN-only certificate (no
        // SAN) -- never the bare FQDN spelling (no
        // peer config / no trusted key, tranche 19)
        // and never the VPP form's tunnel-qualified
        // spelling.
        assert!(conf.content.contains("id = CN=edge-b"), "{}", conf.content);
        assert!(!conf.content.contains("id = edge-b\n"), "{}", conf.content);
        assert!(!conf.content.contains("edge-b-3"), "{}", conf.content);
        // The local certificate is named, the local
        // identity is not rendered (charon takes it
        // from the certificate subject).
        assert!(
            conf.content
                .contains("certs = local_certificate_edge-a.pem"),
            "{}",
            conf.content
        );
        assert!(!conf.content.contains("id = edge-a"), "{}", conf.content);
        assert!(!conf.content.contains("CN=edge-a"), "{}", conf.content);
        assert!(
            conf.content
                .contains("certs = remote_certificate_edge-b.pem"),
            "{}",
            conf.content
        );
        // No PSK, no secrets section; no proposals in
        // the request, no start action for a responder.
        assert!(!conf.content.contains("secrets {"), "{}", conf.content);
        assert!(!conf.content.contains("esp_proposals"), "{}", conf.content);
        assert!(!conf.content.contains("start_action"), "{}", conf.content);
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("the strongSwan default proposals apply")));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("GRE protected by strongSwan IKEv2")));
    }

    #[test]
    fn kernel_ikev2_degradations_are_counted_in_the_notes() {
        // PFS requested, an esp proposal present, but no
        // DH group anywhere (and no ike proposal at all):
        // the ESP proposal renders without a DH group and
        // the drop is counted, not silently assumed.
        let tunnel = ikev2_kernel_tunnel(json!({
            "psk": "shared-secret", "role": "initiator",
            "remote-device-id": "edge-b",
            "esp": {"crypto-alg": "aes-cbc", "integ-alg": "sha1-96", "key-size": 256},
            "pfs": true,
            "local-ts": {"start-addr": "10.0.0.0", "end-addr": "10.0.0.255",
                "protocol": "tcp", "start-port": 8000, "end-port": 8010}
        }));
        let plan = translate_with_options(
            &[tunnel],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        let conf = &plan.host_files[0];
        // The key size comes from the spec's key-size
        // field when the algorithm name carries none.
        assert!(
            conf.content.contains("esp_proposals = aes256-sha1"),
            "{}",
            conf.content
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note
                    .contains("pfs is requested but neither the esp nor the ike proposal"))
        );
        // The port range cannot be expressed for the
        // kernel backend; the selector keeps its
        // protocol and the drop is counted.
        assert!(
            conf.content.contains("local_ts = 10.0.0.0-10.0.0.255[tcp]"),
            "{}",
            conf.content
        );
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("port range 8000-8010 is not rendered")));
    }

    #[test]
    fn kernel_ikev2_accepts_the_syncgen_peer_shape() {
        // F40: the exact document backend syncgen emits
        // for a peer IKEv2 tunnel (the original backend's
        // shape): `integ-alg` in the ike/esp specs, TS
        // ports as strings, id types alongside the ids.
        // The agent used to read `integr-alg` and numeric
        // ports only, so this failed apply outright (and
        // would have widened the selectors silently).
        let tunnel = ikev2_kernel_tunnel(json!({
            "role": "initiator", "mode": "psk", "psk": "shared-secret",
            "local-device-id-type": "fqdn", "local-device-id": "edge-a",
            "remote-device-id-type": "fqdn", "remote-device-id": "edge-b",
            "lifetime": 3600, "ike_lifetime": 28800, "pfs": true,
            "ike": {"crypto-alg": "aes-cbc", "integ-alg": "hmac-sha2-256-128",
                    "dh-group": "modp-2048", "key-size": 256},
            "esp": {"crypto-alg": "aes-cbc", "integ-alg": "hmac-sha2-256-128",
                    "dh-group": "", "key-size": 256},
            "local-ts": {"protocol": "tcp", "start-port": "8443", "end-port": "8443",
                         "start-addr": "10.0.0.0", "end-addr": "10.0.0.0"},
            "remote-ts": {"protocol": "any", "start-port": "0", "end-port": "65535",
                          "start-addr": "0.0.0.0", "end-addr": "255.255.255.255"}
        }));
        let plan = translate_with_options(
            &[tunnel],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        let conf = &plan.host_files[0];
        assert!(
            conf.content.contains("proposals = aes256-sha256-modp2048"),
            "{}",
            conf.content
        );
        // PFS falls back to the ike DH group (the esp
        // spec's is empty in the peer shape).
        assert!(
            conf.content
                .contains("esp_proposals = aes256-sha256-modp2048"),
            "{}",
            conf.content
        );
        assert!(
            conf.content.contains("local_ts = 10.0.0.0/32[tcp/8443]"),
            "{}",
            conf.content
        );
        assert!(
            conf.content.contains("remote_ts = 0.0.0.0/0"),
            "{}",
            conf.content
        );
        // The legacy `integr-alg` spelling (saved
        // documents written against the old reader)
        // still applies.
        let tunnel = ikev2_kernel_tunnel(json!({
            "psk": "shared-secret", "role": "initiator",
            "remote-device-id": "edge-b",
            "ike": {"crypto-alg": "aes-cbc-128", "integr-alg": "sha1-96",
                    "dh-group": "modp2048"},
            "esp": {"crypto-alg": "aes-cbc-128", "integr-alg": "sha1-96"}
        }));
        let plan = translate_with_options(
            &[tunnel],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.host_files[0]
                .content
                .contains("proposals = aes128-sha1-modp2048"),
            "{}",
            plan.host_files[0].content
        );
    }

    #[test]
    fn kernel_ikev2_unmappable_parameters_fail_the_translation() {
        // An algorithm strongSwan cannot name is an
        // error, not a guessed mapping.
        let tunnel = ikev2_kernel_tunnel(json!({
            "psk": "shared-secret", "role": "initiator",
            "ike": {"crypto-alg": "rc5", "integ-alg": "sha1-96", "dh-group": "modp2048"}
        }));
        let err = translate_with_options(
            &[tunnel],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap_err();
        assert!(
            format!("{err}").contains("crypto-alg rc5 has no strongSwan mapping"),
            "{err}"
        );
        // Certificate mode without a remote device id
        // cannot name the certificate file.
        let tunnel = ikev2_kernel_tunnel(json!({
            "role": "responder",
            "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
        }));
        let err = translate_with_options(
            &[tunnel],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap_err();
        assert!(
            format!("{err}").contains("ikev2 certificate without a remote-device-id"),
            "{err}"
        );
        // Certificate mode without a local device id
        // cannot name the local pair (both planes).
        for plane in [DataPlane::Kernel, DataPlane::VppAfXdp] {
            let tunnel = ikev2_kernel_tunnel(json!({
                "role": "responder",
                "remote-device-id": "edge-b",
                "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
            }));
            let err =
                translate_with_options(&[tunnel], &names(), ControlPlane::Frr, plane).unwrap_err();
            assert!(
                format!("{err}").contains("ikev2 certificate without a local-device-id"),
                "{plane:?}: {err}"
            );
        }
        // An empty remote certificate (peer not
        // provisioned yet) fails by name, never an
        // empty host file.
        let tunnel = ikev2_kernel_tunnel(json!({
            "role": "initiator",
            "local-device-id": "edge-a",
            "remote-device-id": "edge-b",
            "certificate": ""
        }));
        let err = translate_with_options(&[tunnel], &names(), ControlPlane::Frr, DataPlane::Kernel)
            .unwrap_err();
        assert!(
            format!("{err}").contains("remote certificate is empty"),
            "{err}"
        );
    }

    #[test]
    fn vpp_ikev2_certificate_rides_the_plan_as_a_host_file() {
        // The request shape is plane-independent; the
        // helper's name only reflects where it was first
        // used.
        let tunnel = ikev2_kernel_tunnel(json!({
            "role": "initiator",
            "local-device-id": "edge-a",
            "remote-device-id": "edge-b",
            "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----"
        }));
        let plan = translate(&[tunnel], &names()).unwrap();
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_3 auth certificate edge-b".to_string()));
        // The local key load names the device, never
        // key material.
        assert!(plan
            .vpp_api
            .contains(&"ikev2 set local-key edge-a".to_string()));
        // F50: both ids tunnel-qualified fqdn, the
        // original's form, so the peer's mirror
        // rendering (local edge-b-3, remote edge-a-3)
        // matches this profile exactly. The pre-F50
        // local id was bare and could never match a
        // peer's qualified remote expectation.
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_3 id local fqdn edge-a-3".to_string()));
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_3 id remote fqdn edge-b-3".to_string()));
        assert!(!plan
            .vpp_api
            .iter()
            .any(|line| line.contains("id local edge-a") || line.contains("CN=")));
        assert!(!plan.vpp_api.iter().any(|line| line.contains("PRIVATE KEY")));
        assert_eq!(plan.host_files.len(), 1);
        let cert = &plan.host_files[0];
        assert_eq!(
            cert.path,
            "/var/lib/reflexion-agent/ikev2/remote_certificate_edge-b.pem"
        );
        assert_eq!(cert.mode, 0o644);
        // The trailing newline is guaranteed.
        assert_eq!(
            cert.content,
            "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
        );
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("carried in the plan and provisioned by the applier")));
        // Certificate mode without a remote device id
        // fails on the VPP plane too (the file cannot be
        // named).
        let tunnel = ikev2_kernel_tunnel(json!({
            "role": "responder",
            "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
        }));
        let err = translate(&[tunnel], &names()).unwrap_err();
        assert!(
            format!("{err}").contains("ikev2 certificate without a remote-device-id"),
            "{err}"
        );
    }

    #[test]
    fn translated_psk_and_ikev2_transport_loopbacks_stay_out_of_the_attach_set() {
        use crate::multilink::{attach_set, update_inventory, IfKind};

        let wan = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
        }});
        let mut ikev2_tunnel = psk_tunnel();
        ikev2_tunnel["params"]["encryption-mode"] = json!("ikev2");
        ikev2_tunnel["params"]
            .as_object_mut()
            .unwrap()
            .remove("ipsec");
        ikev2_tunnel["params"]["ikev2"] = json!({
            "psk": "shared-secret", "role": "initiator",
            "local-device-id": "edge-a", "remote-device-id": "edge-b",
            "ike": {"crypto-alg": "aes-cbc-128", "integ-alg": "sha1-96", "dh-group": "modp2048"},
            "esp": {"crypto-alg": "aes-cbc-128", "integ-alg": "sha1-96"},
            "pfs": true, "lifetime": 3600, "ike_lifetime": 86400
        });
        // PSK and IKEv2 emit the same two-bridge shape:
        // loop0 is the routing loopback, loop1 the
        // internal transport loopback.
        for tunnel in [psk_tunnel(), ikev2_tunnel] {
            let requests = vec![wan.clone(), tunnel];
            let plan = translate(&requests, &names()).unwrap();
            let mut inventory = HashMap::new();
            update_inventory(&plan, &mut inventory);
            assert_eq!(inventory.get("loop0"), Some(&IfKind::TunnelLoopback));
            assert_eq!(inventory.get("loop1"), Some(&IfKind::PeerTunnel));
            let set = attach_set(&inventory, false);
            assert!(set.contains(&"loop0".to_string()));
            assert!(!set.contains(&"loop1".to_string()));
        }
    }

    #[test]
    fn removes_a_tunnel_built_in_the_same_set() {
        let requests = vec![
            psk_tunnel(),
            json!({"entity": "agent", "message": "remove-tunnel", "params": {"tunnel-id": 3}}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        // Parameter deletes (patch 118): the VXLAN
        // delete repeats src/dst/src_port/vni and omits
        // dst_port (not identity), the GRE is
        // unprotected before its `teb del`, and the
        // loopback deletes carry `intfc`.
        let tail = &plan.vpp_cli[plan.vpp_cli.len() - 10..];
        assert_eq!(
            tail,
            [
                "set interface state vxlan_tunnel0 down",
                "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 4789 vni 3 del",
                "set interface state gre0 down",
                "ipsec tunnel protect del gre0",
                "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb del",
                "ipsec sa del 100",
                "ipsec sa del 101",
                "delete loopback interface intfc loop1",
                "lcp delete loop0",
                "delete loopback interface intfc loop0",
            ]
        );
        assert_eq!(
            plan.vpp_cli.last().unwrap(),
            "delete loopback interface intfc loop0"
        );
    }

    #[test]
    fn removes_an_unencrypted_tunnel_with_parameter_delete() {
        // Non-default ports: src_port is part of the
        // delete identity and is repeated, dst_port is
        // not and is omitted (patch 118 probe). No GRE,
        // no protection, no SAs in this mode.
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 5, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "srcPort": 1234, "dstPort": 5678,
                "loopback-iface": {"addr": "10.100.0.10/31", "mac": "02:00:27:fd:00:0a",
                    "mtu": 1500, "routing": "ospf"}
            }}),
            json!({"entity": "agent", "message": "remove-tunnel", "params": {"tunnel-id": 5}}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan.vpp_cli.contains(
            &"create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 1234 dst_port 5678 vni 5"
                .to_string()
        ));
        let tail = &plan.vpp_cli[plan.vpp_cli.len() - 4..];
        assert_eq!(
            tail,
            [
                "set interface state vxlan_tunnel0 down",
                "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 1234 vni 5 del",
                "lcp delete loop0",
                "delete loopback interface intfc loop0",
            ]
        );
        assert!(!plan
            .vpp_cli
            .iter()
            .any(|line| line.contains("protect") || line.contains("gre tunnel")));
    }

    #[test]
    fn translates_global_ospf_and_general_lines() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-ospf", "params": {
                "routerId": "1.1.1.1", "redistributeBgp": true,
                "custom": ["log-adjacency-changes"]
            }}),
            json!({"entity": "agent", "message": "add-routing-general", "params": {
                "custom": ["frr defaults traditional"]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.frr_config,
            vec![
                "router ospf",
                " ospf router-id 1.1.1.1",
                " redistribute bgp",
                " log-adjacency-changes",
                "!",
                "frr defaults traditional",
                "!",
            ]
        );
    }

    #[test]
    fn translates_a_small_sync_set_for_zebrars() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-ospf-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "area": "0.0.0.0", "cost": 10,
                "priority": 1, "networkType": "broadcast"
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.20.0.0/16", "via": "203.0.113.1", "redistributeViaOSPF": true
            }}),
            json!({"entity": "agent", "message": "start-router", "params": {}}),
        ];
        let plan = translate_with_plane(&requests, &names(), ControlPlane::ZebraRs).unwrap();
        assert_eq!(plan.plane, ControlPlane::ZebraRs);
        assert!(plan.frr_config.is_empty());
        // The dataplane sections are plane-independent.
        assert_eq!(plan.vpp_cli.len(), 8);
        assert_eq!(
            plan.routing_yaml,
            vec![
                "router:",
                "  static:",
                "    ipv4:",
                "      route:",
                "      - prefix: 10.20.0.0/16",
                "        nexthop:",
                "        - address: 203.0.113.1",
                "  ospf:",
                "    redistribute:",
                "      static: {}",
                "    area:",
                "    - area-id: 0.0.0.0",
                "      interface:",
                "      - if-name: vpp1",
                "        enabled: true",
                "        network-type: broadcast",
                "        cost: 10",
            ]
        );
        // start-router, the unmapped OSPF priority,
        // and the no-IPv4-candidate disclosure (F60).
        assert_eq!(plan.notes.len(), 3);
    }

    #[test]
    fn translates_a_routing_filter_for_zebrars() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-routing-filter", "params": {
                "name": "test", "description": "Test filter",
                "rules": [
                    {"route": "5.5.5.5/24", "action": "allow", "nextHop": "", "priority": 3},
                    {"route": "0.0.0.0/0", "action": "allow", "nextHop": "", "priority": 0},
                    {"route": "5.5.5.5/32", "action": "deny", "nextHop": "", "priority": 2},
                    {"route": "8.8.8.8/24", "action": "allow", "nextHop": "", "priority": 1}
                ]
            }}),
        ];
        let plan = translate_with_plane(&requests, &names(), ControlPlane::ZebraRs).unwrap();
        assert_eq!(
            plan.routing_yaml,
            vec![
                "prefix-set:",
                "- name: rm_test_group_0",
                "  prefixes:",
                "  - prefix: 8.8.8.8/24",
                "- name: rm_test_group_1",
                "  prefixes:",
                "  - prefix: 5.5.5.5/32",
                "- name: rm_test_group_2",
                "  prefixes:",
                "  - prefix: 5.5.5.5/24",
                "policy:",
                "- name: test",
                "  entry:",
                "  - number: 10",
                "    action: permit",
                "    match:",
                "      prefix-set: rm_test_group_0",
                "  - number: 20",
                "    action: deny",
                "    match:",
                "      prefix-set: rm_test_group_1",
                "  - number: 30",
                "    action: permit",
                "    match:",
                "      prefix-set: rm_test_group_2",
                "  - number: 40",
                "    action: permit",
            ]
        );
    }

    #[test]
    fn translates_bgp_with_a_tunnel_neighbor_for_zebrars() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 5, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.9/31", "mac": "02:00:27:fd:00:09",
                    "mtu": 1500, "routing": "bgp", "bgp-remote-asn": 65002}
            }}),
            json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                "routerId": "2.2.2.2", "localAsn": 65001,
                "redistributeOspf": true, "bestPathMultipathRelax": true,
                "networks": [{"ipv4": "192.168.0.0/24"}],
                "neighbors": [{
                    "ip": "203.0.113.1", "remoteAsn": 64496,
                    "inboundFilter": "test", "outboundFilter": "",
                    "holdInterval": 90, "keepaliveInterval": 30,
                    "multiHop": 2, "sendCommunity": "standard", "custom": []
                }]
            }}),
        ];
        let plan = translate_with_plane(&requests, &names(), ControlPlane::ZebraRs).unwrap();
        assert_eq!(
            plan.routing_yaml,
            vec![
                "router:",
                "  bgp:",
                "    global:",
                "      as: 65001",
                "      router-id: 2.2.2.2",
                "    neighbor:",
                "    - remote-address: 203.0.113.1",
                "      afi-safi:",
                "      - name: ipv4",
                "        enabled: true",
                "        policy:",
                "          in: test",
                "      enabled: true",
                "      remote-as: 64496",
                "      disable-connected-check: {}",
                "      ebgp-multihop: 2",
                "      timers:",
                "        hold-time: 90",
                "    - remote-address: 10.100.0.8",
                "      afi-safi:",
                "      - name: ipv4",
                "        enabled: true",
                "      enabled: true",
                "      remote-as: 65002",
                "      disable-connected-check: {}",
                "    afi-safi:",
                "    - name: ipv4",
                "      network:",
                "      - prefix: 192.168.0.0/24",
                "      redistribute:",
                "        connected: {}",
                "        static: {}",
                "        ospf: {}",
            ]
        );
        // The unmapped knobs are noted, not dropped silently.
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("multipath-relax")));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("send-community")));
        assert!(plan.notes.iter().any(|note| note.contains("keepalive")));
        // F63: no `kernel` redistribute source exists
        // in the zebra-rs model; the semantic
        // difference is noted, not silent.
        assert!(!plan
            .routing_yaml
            .iter()
            .any(|line| line.trim() == "kernel: {}"));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("no kernel redistribute source")));
    }

    #[test]
    fn translates_a_routing_filter() {
        // The worked example from the original agent's
        // routing-filter translation, with the rules
        // deliberately shuffled to exercise the priority
        // sort.
        let requests = vec![
            json!({"entity": "agent", "message": "add-routing-filter", "params": {
                "name": "test", "description": "Test filter",
                "rules": [
                    {"route": "5.5.5.5/24", "action": "allow", "nextHop": "", "priority": 3},
                    {"route": "0.0.0.0/0", "action": "allow", "nextHop": "", "priority": 0},
                    {"route": "5.5.5.5/32", "action": "deny", "nextHop": "", "priority": 2},
                    {"route": "8.8.8.8/24", "action": "allow", "nextHop": "", "priority": 1}
                ]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.frr_config,
            vec![
                "ip prefix-list rm_test_group_0 permit 8.8.8.8/24",
                "ip prefix-list rm_test_group_1 permit 5.5.5.5/32",
                "ip prefix-list rm_test_group_2 permit 5.5.5.5/24",
                "!",
                "route-map test permit 5",
                " description Test filter",
                " match ip address prefix-list rm_test_group_0",
                "!",
                "route-map test deny 10",
                " description Test filter",
                " match ip address prefix-list rm_test_group_1",
                "!",
                "route-map test permit 15",
                " description Test filter",
                " match ip address prefix-list rm_test_group_2",
                "!",
                "route-map test permit 20",
                " description Test filter",
                "!",
            ]
        );
    }

    #[test]
    fn translates_bgp_with_a_tunnel_neighbor() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 5, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.9/31", "mac": "02:00:27:fd:00:09",
                    "mtu": 1500, "routing": "bgp", "bgp-remote-asn": 65002}
            }}),
            json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                "routerId": "2.2.2.2", "localAsn": 65001,
                "redistributeOspf": true, "bestPathMultipathRelax": true,
                "networks": [{"ipv4": "192.168.0.0/24"}],
                "neighbors": [{
                    "ip": "203.0.113.1", "remoteAsn": 64496,
                    "inboundFilter": "test", "outboundFilter": "",
                    "holdInterval": 90, "keepaliveInterval": 30,
                    "multiHop": 2, "sendCommunity": "standard", "custom": []
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.frr_config,
            vec![
                "access-list flexiwan-redist-bgp-acl deny any",
                "!",
                "route-map flexiwan-redist-bgp-rm permit 1",
                " match ip address flexiwan-redist-bgp-acl",
                "!",
                // G3: the LAN NAT redistribution skeleton
                // renders even without LAN NAT rules, so
                // the address-family reference below is
                // never dangling; P6-11d: its ACL body is
                // an explicit deny-any, as is the bgp one
                // above, so no match points at a
                // nonexistent access-list.
                "access-list flexiwan-redist-lan-nat-acl deny any",
                "!",
                "route-map flexiwan-redist-lan-nat-rm permit 1",
                " match ip address flexiwan-redist-lan-nat-acl",
                "!",
                "router bgp 65001",
                " bgp disable-ebgp-connected-route-check",
                " no bgp ebgp-requires-policy",
                " bgp router-id 2.2.2.2",
                " bgp bestpath as-path multipath-relax",
                " neighbor 203.0.113.1 remote-as 64496",
                " neighbor 203.0.113.1 disable-connected-check",
                " neighbor 203.0.113.1 ebgp-multihop 2",
                " neighbor 203.0.113.1 timers 30 90",
                " neighbor 10.100.0.8 remote-as 65002",
                " neighbor 10.100.0.8 disable-connected-check",
                " neighbor 10.100.0.8 ebgp-multihop 1",
                " address-family ipv4 unicast",
                "  redistribute kernel route-map flexiwan-redist-bgp-rm",
                "  redistribute static route-map flexiwan-redist-lan-nat-rm",
                "  redistribute ospf",
                "  neighbor 203.0.113.1 activate",
                "  neighbor 203.0.113.1 route-map test in",
                "  no neighbor 203.0.113.1 send-community all",
                "  neighbor 203.0.113.1 send-community standard",
                "  neighbor 10.100.0.8 activate",
                "  no neighbor 10.100.0.8 send-community all",
                "  network 192.168.0.0/24",
                " exit-address-family",
                "!",
            ]
        );
    }

    /// G1 (tranche 16): a physical interface's OSPF
    /// designation renders on both FRR data planes and
    /// the zebra-rs plane, in syncgen's exact shape
    /// (routing objects plus the ospf passthrough).
    #[test]
    fn physical_interface_ospf_designation_renders() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "10.10.1.1/30", "addr6": "",
                "routing": [{"protocol": "ospf", "area": "0.0.0.0", "cost": 10}],
                "ospf": {"enabled": true, "area": "0.0.0.0", "cost": 10}
            }}),
            json!({"entity": "agent", "message": "add-ospf", "params": {
                "routerId": "10.10.1.1", "custom": [], "redistributeBgp": false
            }}),
        ];
        // Kernel plane: the real interface name.
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(
            plan.frr_config
                .contains(&" network 10.10.1.1/30 area 0.0.0.0".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(
            plan.frr_config
                .contains(&"interface GigabitEthernet0/8/0".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(
            plan.frr_config.contains(&" ip ospf cost 10".to_string()),
            "{:?}",
            plan.frr_config
        );
        // AF-XDP plane: the linux-cp pair name.
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::VppAfXdp)
                .unwrap();
        assert!(
            plan.frr_config
                .contains(&" network 10.10.1.1/30 area 0.0.0.0".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(
            plan.frr_config.contains(&"interface vpp0".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(
            plan.frr_config.contains(&" ip ospf cost 10".to_string()),
            "{:?}",
            plan.frr_config
        );
        // zebra-rs plane: the area interface entry.
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        let yaml = plan.routing_yaml.join("\n");
        assert!(yaml.contains("GigabitEthernet0/8/0"), "{yaml}");
        assert!(yaml.contains("cost: 10"), "{yaml}");
    }

    /// G1 forms: the document string, integer area,
    /// string/float cost, DHCP (area in the interface
    /// block), explicit disable, and named failures for
    /// unknown protocols and unparseable fields.
    #[test]
    fn interface_ospf_designation_forms_and_errors() {
        let iface = |params: Value| {
            vec![json!({"entity": "agent", "message": "add-interface", "params": params})]
        };
        let base = json!({
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "no", "addr": "10.10.1.1/30", "addr6": ""
        });
        let mut params = base.clone();
        params["routing"] = json!("OSPF,BGP");
        params["ospf"] = json!({"area": 5, "cost": "20"});
        let plan = translate_with_options(
            &iface(params),
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&" network 10.10.1.1/30 area 5".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(plan.frr_config.contains(&" ip ospf cost 20".to_string()));
        // DHCP: no network line, the area enables OSPF
        // on the interface itself.
        let mut params = base.clone();
        params["dhcp"] = json!("yes");
        params["addr"] = json!("");
        params["routing"] = json!([{"protocol": "ospf", "area": "0.0.0.1", "cost": 10.0}]);
        let plan = translate_with_options(
            &iface(params),
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&" ip ospf area 0.0.0.1".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(plan.frr_config.contains(&" ip ospf cost 10".to_string()));
        assert!(
            !plan
                .frr_config
                .iter()
                .any(|line| line.contains("network 10.")),
            "{:?}",
            plan.frr_config
        );
        // Explicit disable wins over the routing entry,
        // with a note.
        let mut params = base.clone();
        params["routing"] = json!([{"protocol": "ospf"}]);
        params["ospf"] = json!({"enabled": false});
        let plan = translate_with_options(
            &iface(params),
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            !plan.frr_config.iter().any(|line| line.contains("ospf")),
            "{:?}",
            plan.frr_config
        );
        assert!(plan.notes.iter().any(|note| note.contains("is false")));
        // Unknown protocol and unparseable cost fail by
        // name, never a silent default.
        let mut params = base.clone();
        params["routing"] = json!("RIP");
        let err = translate_with_options(
            &iface(params),
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap_err();
        assert!(err.to_string().contains("rip"), "{err}");
        let mut params = base;
        params["routing"] = json!([{"protocol": "ospf", "cost": "fast"}]);
        let err = translate_with_options(
            &iface(params),
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap_err();
        assert!(err.to_string().contains("cost"), "{err}");
    }

    /// G2 (tranche 16): sendCommunity in the producer
    /// bool form and the stored kind form both render;
    /// an unknown kind fails by name. Zero timers and
    /// multi-hop (the producer's unset form) render
    /// nothing, and string ASNs/timers parse.
    #[test]
    fn bgp_send_community_forms_render() {
        let bgp = |neighbor: Value| {
            vec![
                json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                    "routerId": "2.2.2.2", "localAsn": "65001",
                    "networks": ["192.168.50.0/24"],
                    "neighbors": [neighbor]
                }}),
            ]
        };
        let neighbor = |send: Value| {
            json!({
                "ip": "10.10.1.2", "remoteAsn": "65002",
                "holdInterval": 0, "keepaliveInterval": 0,
                "multiHop": 0, "sendCommunity": send, "custom": []
            })
        };
        for (send, expected) in [
            (json!(true), "  neighbor 10.10.1.2 send-community all"),
            (json!("both"), "  neighbor 10.10.1.2 send-community both"),
            (json!(""), "  no neighbor 10.10.1.2 send-community all"),
            (json!(false), "  no neighbor 10.10.1.2 send-community all"),
        ] {
            let plan = translate(&bgp(neighbor(send)), &names()).unwrap();
            assert!(
                plan.frr_config.contains(&expected.to_string()),
                "{expected} in {:?}",
                plan.frr_config
            );
            assert!(
                plan.frr_config
                    .contains(&" neighbor 10.10.1.2 ebgp-multihop 1".to_string()),
                "{:?}",
                plan.frr_config
            );
            assert!(
                !plan.frr_config.iter().any(|line| line.contains("timers")),
                "{:?}",
                plan.frr_config
            );
            assert!(
                plan.frr_config
                    .contains(&"  network 192.168.50.0/24".to_string()),
                "{:?}",
                plan.frr_config
            );
            // G3 skeleton present without LAN NAT.
            assert!(
                plan.frr_config
                    .contains(&"route-map flexiwan-redist-lan-nat-rm permit 1".to_string()),
                "{:?}",
                plan.frr_config
            );
        }
        let err = translate(&bgp(neighbor(json!("everything"))), &names()).unwrap_err();
        assert!(err.to_string().contains("sendCommunity"), "{err}");
    }

    fn lan_interface() -> Value {
        json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
            "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
        }})
    }

    fn wan_interface() -> Value {
        json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
        }})
    }

    #[test]
    fn translates_an_outbound_firewall_rule() {
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "outbound": {"rules": [{
                    "id": "r1", "priority": 0,
                    "classification": {
                        "source": {"ipPort": {"ip": "192.168.1.0/24"}},
                        "destination": {"ipProtoPort": {
                            "ip": "203.0.113.0/24", "ports": "80", "protocols": ["tcp"]
                        }}
                    },
                    "action": {"permit": false}
                }]}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                // F85: one chain ACL per interface,
                // default permit as its tail, one apply.
                "acl fw-out-pci-0000-00-09-0 deny src 192.168.1.0/24 sport any dst 203.0.113.0/24 proto 6 dport 80-80",
                "acl fw-out-pci-0000-00-09-0 permit src any sport any dst any proto any dport any",
                "acl-apply GigabitEthernet0/9/0 input fw-out-pci-0000-00-09-0",
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 interface address GigabitEthernet0/8/0",
                "local-control GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
    }

    #[test]
    fn outbound_rules_share_one_chain_acl_per_interface() {
        // F85: two outbound rules plus the default
        // permit are one ACL applied once; a second
        // acl-apply would replace the input list and
        // unenforce the first (tranche 39).
        let rule = |id: &str, port: &str| {
            json!({
                "id": id, "priority": 0,
                "classification": {"destination": {"ipProtoPort": {
                    "ports": port, "protocols": ["tcp"]}}},
                "action": {"permit": false}
            })
        };
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "outbound": {"rules": [rule("r1", "80"), rule("r2", "443")]}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        let applies: Vec<&String> = plan
            .vpp_api
            .iter()
            .filter(|line| line.starts_with("acl-apply"))
            .collect();
        assert_eq!(applies.len(), 1, "{:?}", plan.vpp_api);
        let chain: Vec<&String> = plan
            .vpp_api
            .iter()
            .filter(|line| line.starts_with("acl fw-out-"))
            .collect();
        assert_eq!(chain.len(), 3, "{:?}", plan.vpp_api);
        assert!(chain[0].contains("deny") && chain[0].contains("dport 80-80"));
        assert!(chain[1].contains("deny") && chain[1].contains("dport 443-443"));
        assert!(chain[2].contains("permit src any"));
    }

    #[test]
    fn translates_port_forwarding() {
        let requests = vec![
            wan_interface(),
            lan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "inbound": {"portForward": {"rules": [{
                    "id": "pf1", "priority": 0,
                    "classification": {
                        "destination": {"ipProtoPort": {
                            "interface": "pci:0000:00:08.0",
                            "ports": "8080-8081", "protocols": ["tcp"]
                        }}
                    },
                    "action": {"internalIP": "192.168.1.10", "internalPortStart": 80}
                }]}}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "nat44 static-mapping proto 6 external 203.0.113.2:8080 local 192.168.1.10:80",
                "nat44 static-mapping proto 6 external 203.0.113.2:8081 local 192.168.1.10:81",
                "nat44 output-interface GigabitEthernet0/8/0",
                "acl fw-in-pci-0000-00-08-0 permit src any sport any dst any proto 6 dport 8080-8081",
                "acl fw-in-pci-0000-00-08-0 deny src any sport any dst any proto any dport any",
                "acl-apply GigabitEthernet0/8/0 input fw-in-pci-0000-00-08-0",
                "nat44 interface address GigabitEthernet0/8/0",
                "local-control GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
    }

    #[test]
    fn nat44_output_registration_plan_shapes() {
        // F87: every WAN NAT shape renders the output
        // registration only -- never the mutually
        // exclusive feature-out line patch 232 rendered
        // beside it (the second registration answered
        // -81 and left the feature-only state, tranche
        // 40). Shapes: wanNat DIA alone, multilink +
        // wanNat, multiple WANs, wanNat off + pf (the
        // nat_feature asymmetry: a port-forward needs
        // the out2in arc regardless of the general WAN
        // NAT toggle), wanNat off alone (no NAT44 lines
        // at all), and a kernel-owned WAN beside a pf
        // (no VPP line for an interface VPP does not
        // have, aligning nat_feature with finish).
        let nat_lines = |plan: &EdgePlan| -> Vec<String> {
            plan.vpp_api
                .iter()
                .filter(|line| line.starts_with("nat44"))
                .cloned()
                .collect()
        };
        let no_feature = |plan: &EdgePlan| {
            assert!(
                !plan
                    .vpp_api
                    .iter()
                    .any(|line| line.contains("interface feature")),
                "{:?}",
                plan.vpp_api
            );
        };

        // wanNat DIA alone (absent wanNatEnabled means
        // enabled, the original's default).
        let plan = translate(&[lan_interface(), wan_interface()], &names()).unwrap();
        no_feature(&plan);
        assert_eq!(
            nat_lines(&plan),
            vec![
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 interface address GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );

        // Multiple WANs, and multilink + wanNat over
        // the same pair.
        let two_wan_names = HashMap::from([
            (
                "pci:0000:00:08.0".to_string(),
                "GigabitEthernet0/8/0".to_string(),
            ),
            (
                "pci:0000:00:09.0".to_string(),
                "GigabitEthernet0/9/0".to_string(),
            ),
            (
                "pci:0000:00:0a.0".to_string(),
                "GigabitEthernet0/a/0".to_string(),
            ),
        ]);
        let wan = |dev_id: &str, addr: &str, gateway: &str, label: &str| {
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": addr, "addr6": "",
                "gateway": gateway, "multilink": {"labels": [label]}
            }})
        };
        let pair = vec![
            lan_interface(),
            wan("pci:0000:00:08.0", "203.0.113.2/30", "203.0.113.1", "dia-a"),
            wan(
                "pci:0000:00:0a.0",
                "198.51.100.2/30",
                "198.51.100.1",
                "dia-b",
            ),
        ];
        let plan = translate(&pair, &two_wan_names).unwrap();
        no_feature(&plan);
        assert_eq!(
            nat_lines(&plan),
            vec![
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 output-interface GigabitEthernet0/a/0",
                "nat44 interface address GigabitEthernet0/8/0",
                "nat44 interface address GigabitEthernet0/a/0",
                "nat44 identity-mapping address 203.0.113.2",
                "nat44 identity-mapping address 198.51.100.2",
            ]
        );
        let mut ml = pair.clone();
        ml.push(json!({"entity": "agent", "message": "add-multilink-policy", "params": {
            "id": "mlp1",
            "rules": [{
                "id": "mlr1", "priority": 10,
                "classification": {"prefix": {"ip": "192.168.60.0/24", "ports": "", "protocols": []}},
                "apply-on-wan-rx": false, "override-default-route": false,
                "action": {"links": [{"pathlabels": ["dia-a", "dia-b"], "order": "priority"}],
                           "fallback": "by-destination", "order": "priority"}
            }]
        }}));
        let plan = translate(&ml, &two_wan_names).unwrap();
        no_feature(&plan);
        assert!(
            plan.vpp_api
                .iter()
                .any(|line| line.starts_with("multilink policy rule mlr1")),
            "{:?}",
            plan.vpp_api
        );
        assert_eq!(
            nat_lines(&plan)
                .iter()
                .filter(|line| line.starts_with("nat44 output-interface"))
                .count(),
            2,
            "{:?}",
            plan.vpp_api
        );

        // wanNat off + port-forward: the output
        // registration and static mapping render (the
        // out2in arc), the pool address does not.
        let mut wan_off = wan_interface();
        wan_off["params"]["wanNatEnabled"] = json!(false);
        let pf = json!({"entity": "agent", "message": "add-firewall-policy", "params": {
            "id": "p1",
            "inbound": {"portForward": {"rules": [{
                "id": "pf1", "priority": 0,
                "classification": {"destination": {"ipProtoPort": {
                    "interface": "pci:0000:00:08.0",
                    "ports": "8080", "protocols": ["tcp"]
                }}},
                "action": {"internalIP": "192.168.1.10", "internalPortStart": 80}
            }]}}
        }});
        let plan = translate(&[wan_off.clone(), lan_interface(), pf.clone()], &names()).unwrap();
        no_feature(&plan);
        assert_eq!(
            nat_lines(&plan),
            vec![
                "nat44 static-mapping proto 6 external 203.0.113.2:8080 local 192.168.1.10:80",
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );

        // wanNat off alone: no NAT44 lines, no
        // local-control either.
        let plan = translate(&[lan_interface(), wan_off], &names()).unwrap();
        assert!(nat_lines(&plan).is_empty(), "{:?}", plan.vpp_api);
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("local-control")),
            "{:?}",
            plan.vpp_api
        );

        // Kernel-owned WAN beside a port-forward on
        // the VPP WAN: no output line names the kernel
        // device.
        let mut names_lte = names();
        names_lte.insert("usb:1-2".to_string(), "wwan0".to_string());
        let lte = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "usb:1-2", "deviceType": "lte", "type": "WAN",
            "dhcp": "no", "addr": "10.10.0.2/24", "addr6": ""
        }});
        let plan = translate(&[wan_interface(), lan_interface(), lte, pf], &names_lte).unwrap();
        no_feature(&plan);
        assert!(
            !plan.vpp_api.iter().any(|line| line.contains("wwan0")),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.vpp_api
                .contains(&"nat44 output-interface GigabitEthernet0/8/0".to_string()),
            "{:?}",
            plan.vpp_api
        );
    }

    #[test]
    fn inbound_firewall_shape_is_validated_by_name() {
        // F82: the flattened destination syncgen used
        // to emit (`destination.interface` beside
        // `destination.ports`) is rejected by name on
        // both planes instead of widening to every WAN
        // or failing as a missing interface; the nested
        // producer shape renders for nat1to1 and
        // edgeAccess as well as portForward.
        let flattened = vec![
            wan_interface(),
            lan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "inbound": {"portForward": {"rules": [{
                    "id": "pf1", "priority": 0,
                    "classification": {"destination": {
                        "interface": "pci:0000:00:08.0",
                        "ports": "8080", "protocols": ["tcp"]
                    }},
                    "action": {"internalIP": "192.168.1.10", "internalPortStart": 80}
                }]}}
            }}),
        ];
        for (plane, dataplane) in [
            (ControlPlane::Frr, DataPlane::VppAfXdp),
            (ControlPlane::Frr, DataPlane::Kernel),
        ] {
            let err = translate_with_options(&flattened, &names(), plane, dataplane)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("classification.destination.interface"),
                "{dataplane:?}: {err}"
            );
        }
        // Present-but-unparseable sibling fields fail by
        // name; absent protocols still default tcp+udp.
        for (classification, needle) in [
            (
                json!({"destination": {"ipProtoPort": {
                    "interface": "pci:0000:00:08.0", "ports": "http"}}}),
                "destination.ipProtoPort.ports",
            ),
            (
                json!({"destination": {"ipProtoPort": {
                    "interface": "pci:0000:00:08.0", "ports": "8080",
                    "protocols": ["sctp"]}}}),
                "destination.ipProtoPort.protocols",
            ),
            (
                json!({"destination": {"ipProtoPort": {
                    "interface": "pci:0000:00:08.0", "ports": "8080",
                    "protocols": ["icmp"]}}}),
                "portForward protocols must be tcp or udp",
            ),
            (
                json!({"destination": {"trafficId": "tid-1"}}),
                "application-classified inbound",
            ),
        ] {
            let requests = vec![
                wan_interface(),
                lan_interface(),
                json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                    "id": "p1",
                    "inbound": {"portForward": {"rules": [{
                        "id": "pf1", "priority": 0,
                        "classification": classification,
                        "action": {"internalIP": "192.168.1.10",
                                   "internalPortStart": 80}
                    }]}}
                }}),
            ];
            let err = translate(&requests, &names()).unwrap_err().to_string();
            assert!(err.contains(needle), "{err} lacks {needle}");
        }
        // Unknown inbound group fails by name instead of
        // falling into the edgeAccess rendering.
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "inbound": {"sideways": {"rules": [{
                    "id": "x1", "classification": {},
                    "action": {"permit": true}
                }]}}
            }}),
        ];
        let err = translate(&requests, &names()).unwrap_err().to_string();
        assert!(err.contains("inbound group"), "{err}");
        // Nested nat1to1 + edgeAccess render on both
        // planes, edgeAccess keeping its ip/port match.
        let requests = vec![
            wan_interface(),
            lan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "inbound": {
                    "nat1to1": {"rules": [{
                        "id": "nat1", "priority": 0,
                        "classification": {"destination": {"ipProtoPort": {
                            "interface": "pci:0000:00:08.0"}}},
                        "action": {"internalIP": "192.168.1.11"}
                    }]},
                    "edgeAccess": {"rules": [{
                        "id": "edge1", "priority": 1,
                        "classification": {
                            "source": {"ipPort": {"ip": "198.51.100.0/24"}},
                            "destination": {"ipProtoPort": {
                                "ip": "203.0.113.2", "ports": "443",
                                "protocols": ["tcp"],
                                "interface": "pci:0000:00:08.0"}}
                        },
                        "action": {"permit": true}
                    }]}
                }
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            plan.vpp_api.contains(
                &"nat44 static-mapping local 192.168.1.11 external 203.0.113.2".to_string()
            ),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.vpp_api.iter().any(|line| line.contains(
                "acl fw-in-pci-0000-00-08-0 permit src 198.51.100.0/24 sport any dst 203.0.113.2 proto 6 dport 443-443"
            )),
            "{:?}",
            plan.vpp_api
        );
        let kernel =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(
            kernel.host_commands.iter().any(|line| line
                .contains("ip saddr 198.51.100.0/24 ip daddr 203.0.113.2 tcp dport 443 accept")),
            "{:?}",
            kernel.host_commands
        );
        assert!(
            kernel
                .host_commands
                .iter()
                .any(|line| line.contains("dnat to 192.168.1.11")),
            "{:?}",
            kernel.host_commands
        );
    }

    #[test]
    fn nat1to1_suppresses_wan_identity_and_edge_access_renders_identity() {
        // F90 tranche 42: nat1to1 with wanNat on
        // refused inbound because the F46 WAN
        // identity mapping and the address-only
        // static mapping claim the same external
        // address and VPP keeps only the first
        // (pinned-VPP probe). The identity is
        // suppressed beside a nat1to1 external;
        // port-forward (proto/port static) coexists
        // with the identity. An edgeAccess permit
        // renders the original's per-interface/
        // protocol/port identity mapping; a deny
        // renders none.
        let policy = |inbound: Value| {
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1", "inbound": inbound
            }})
        };
        let nat1 = policy(json!({"nat1to1": {"rules": [{
            "id": "nat1", "priority": 0,
            "classification": {"destination": {"ipProtoPort": {
                "interface": "pci:0000:00:08.0"}}},
            "action": {"internalIP": "192.168.1.11"}
        }]}}));
        let plan = translate(&[wan_interface(), lan_interface(), nat1], &names()).unwrap();
        assert!(
            plan.vpp_api.contains(
                &"nat44 static-mapping local 192.168.1.11 external 203.0.113.2".to_string()
            ),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            !plan
                .vpp_api
                .contains(&"nat44 identity-mapping address 203.0.113.2".to_string()),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("identity mapping is suppressed")),
            "{:?}",
            plan.notes
        );
        // Port-forward coexists with the identity.
        let pf = policy(json!({"portForward": {"rules": [{
            "id": "pf1", "priority": 0,
            "classification": {"destination": {"ipProtoPort": {
                "interface": "pci:0000:00:08.0", "ports": "15201",
                "protocols": ["tcp"]}}},
            "action": {"internalIP": "192.168.1.11", "internalPortStart": 5201}
        }]}}));
        let plan = translate(&[wan_interface(), lan_interface(), pf], &names()).unwrap();
        assert!(
            plan.vpp_api
                .contains(&"nat44 identity-mapping address 203.0.113.2".to_string()),
            "{:?}",
            plan.vpp_api
        );
        // edgeAccess permit, protocols absent:
        // tcp+udp identity per port in the range,
        // output registration ensured.
        let edge = policy(json!({"edgeAccess": {"rules": [{
            "id": "edge1", "priority": 0,
            "classification": {"destination": {"ipProtoPort": {
                "interface": "pci:0000:00:08.0", "ports": "5201-5202"}}},
            "action": {"permit": true}
        }]}}));
        let plan = translate(&[wan_interface(), lan_interface(), edge], &names()).unwrap();
        for line in [
            "nat44 identity-mapping GigabitEthernet0/8/0 tcp 5201",
            "nat44 identity-mapping GigabitEthernet0/8/0 tcp 5202",
            "nat44 identity-mapping GigabitEthernet0/8/0 udp 5201",
            "nat44 identity-mapping GigabitEthernet0/8/0 udp 5202",
            "nat44 output-interface GigabitEthernet0/8/0",
        ] {
            assert!(
                plan.vpp_api.contains(&line.to_string()),
                "{line}: {:?}",
                plan.vpp_api
            );
        }
        // edgeAccess deny: no identity.
        let edge_deny = policy(json!({"edgeAccess": {"rules": [{
            "id": "edge2", "priority": 0,
            "classification": {"destination": {"ipProtoPort": {
                "interface": "pci:0000:00:08.0", "ports": "5202",
                "protocols": ["tcp"]}}},
            "action": {"permit": false}
        }]}}));
        let plan = translate(&[wan_interface(), lan_interface(), edge_deny], &names()).unwrap();
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("nat44 identity-mapping GigabitEthernet")),
            "{:?}",
            plan.vpp_api
        );
    }

    #[test]
    fn translates_lan_nat() {
        let requests = vec![
            lan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "10.0.0.0/24", "action": "100.64.0.0/24"
                    },
                    "destination": {"match": "100.64.1.0/24", "action": "10.0.1.0/24"}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "lan-nat 1to1 src match 10.0.0.0/24 action 100.64.0.0/24 interface GigabitEthernet0/9/0",
                "lan-nat 1to1 dst match 100.64.1.0/24 action 10.0.1.0/24",
            ]
        );
        let tail = &plan.vpp_cli[plan.vpp_cli.len() - 4..];
        assert_eq!(
            tail,
            [
                "create loopback interface instance 0",
                "set interface ip address loop0 169.254.0.1/32",
                "set interface state loop0 up",
                // F27: the mapped prefix routed into the
                // VPP FIB as a receive route on the LAN
                // NAT loopback (the original's
                // INTERFACE_RX path). The destination
                // action prefix gets no route.
                "ip route add 100.64.0.0/24 via rx-ip4 loop0",
            ]
        );
        // F27/F33: the FRR advertisement — a static
        // route via the dedicated dummy device (never
        // Null0: linux-cp would sync the blackhole
        // into the VPP FIB as a drop overriding the
        // receive route), redistribution ACL and
        // route-map, OSPF redistribution through the
        // route-map. The dummy is a host device with
        // no linux-cp pair, created before the FRR
        // section runs. No NAT WAN in this set, so no
        // identity mappings either.
        assert_eq!(
            plan.frr_config,
            vec![
                "access-list flexiwan-redist-lan-nat-acl permit 100.64.0.0/24",
                "!",
                "route-map flexiwan-redist-lan-nat-rm permit 1",
                " match ip address flexiwan-redist-lan-nat-acl",
                "!",
                "router ospf",
                " redistribute static route-map flexiwan-redist-lan-nat-rm",
                "!",
                "ip route 100.64.0.0/24 fw-lannat0",
                "!",
            ]
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("advertised as static routes by the applier")),
            "{:?}",
            plan.notes
        );
        assert_eq!(
            plan.host_commands,
            vec![
                "ip link add fw-lannat0 type dummy",
                "ip link set dev fw-lannat0 up",
            ]
        );
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("nat44 identity-mapping")),
            "{:?}",
            plan.vpp_api
        );
    }

    #[test]
    fn lan_nat_mapped_addresses_get_identity_mappings_on_nat_wans() {
        // F33: with a NAT WAN (out2in feature present),
        // every mapped address gets an address-only
        // identity mapping so inbound initiation passes
        // out2in to the receive route; without NAT on
        // the WAN none is emitted; a mapped prefix
        // wider than /24 is refused by name.
        let policy = |action: &str| {
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "192.168.50.10/32", "action": action
                    }
                }]
            }})
        };
        let requests = vec![lan_interface(), wan_interface(), policy("10.10.1.10/32")];
        let plan = translate(&requests, &names()).unwrap();
        let identity: Vec<&String> = plan
            .vpp_api
            .iter()
            .filter(|line| line.starts_with("nat44 identity-mapping"))
            .collect();
        assert_eq!(
            identity,
            vec![
                "nat44 identity-mapping address 10.10.1.10",
                // F46: the WAN address itself.
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
        assert!(plan
            .frr_config
            .contains(&"ip route 10.10.1.10/32 fw-lannat0".to_string()));
        // F91: the mapped /32 already carries its rx
        // route; the identity pair line deduplicates
        // against it instead of doubling it.
        assert_eq!(
            plan.vpp_cli
                .iter()
                .filter(|line| line.as_str() == "ip route add 10.10.1.10/32 via rx-ip4 loop0")
                .count(),
            1,
            "{:?}",
            plan.vpp_cli
        );

        // A /30 expands to its four addresses.
        let requests = vec![lan_interface(), wan_interface(), policy("10.10.1.8/30")];
        let plan = translate(&requests, &names()).unwrap();
        let identity: Vec<&String> = plan
            .vpp_api
            .iter()
            .filter(|line| line.starts_with("nat44 identity-mapping address"))
            .collect();
        assert_eq!(
            identity,
            vec![
                "nat44 identity-mapping address 10.10.1.8",
                "nat44 identity-mapping address 10.10.1.9",
                "nat44 identity-mapping address 10.10.1.10",
                "nat44 identity-mapping address 10.10.1.11",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
        // F91: every identity pairs with a /32 rx-ip4
        // route on the LAN NAT loopback, outranking
        // the identity's nat-low local receive entry;
        // the WAN-address identity (F46) gets none --
        // local delivery is its purpose.
        let rx32: Vec<&String> = plan
            .vpp_cli
            .iter()
            .filter(|line| line.contains("/32 via rx-ip4"))
            .collect();
        assert_eq!(
            rx32,
            vec![
                "ip route add 10.10.1.8/32 via rx-ip4 loop0",
                "ip route add 10.10.1.9/32 via rx-ip4 loop0",
                "ip route add 10.10.1.10/32 via rx-ip4 loop0",
                "ip route add 10.10.1.11/32 via rx-ip4 loop0",
            ]
        );

        // No NAT on the WAN: no out2in, no identity.
        let mut no_nat_wan = wan_interface();
        no_nat_wan["params"]["wanNatEnabled"] = json!(false);
        let requests = vec![lan_interface(), no_nat_wan, policy("10.10.1.10/32")];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("nat44 identity-mapping")),
            "{:?}",
            plan.vpp_api
        );
        // F91: no identity, no paired /32 rx route
        // beyond the mapped prefix's own receive
        // route (here the /32 prefix route itself).
        assert_eq!(
            plan.vpp_cli
                .iter()
                .filter(|line| line.contains("via rx-ip4"))
                .count(),
            1,
            "{:?}",
            plan.vpp_cli
        );

        // Wider than /24 with a NAT WAN: refused, named.
        let requests = vec![lan_interface(), wan_interface(), policy("10.10.0.0/16")];
        let err = translate(&requests, &names()).unwrap_err();
        assert!(err.to_string().contains("10.10.0.0/16"), "{err}");
    }

    #[test]
    fn lan_nat_advertisement_deduplicates_and_notes_zebra() {
        // Two rules sharing one mapped prefix, then a
        // second policy message repeating it: one route
        // and one advertisement (F27).
        let rule = json!({
            "source": {
                "interface": "pci:0000:00:09.0",
                "match": "10.0.0.0/24", "action": "100.64.0.0/24"
            }
        });
        let requests = vec![
            lan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [rule.clone(), rule.clone()]
            }}),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [rule]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        let count = |lines: &[String], needle: &str| {
            lines.iter().filter(|line| line.contains(needle)).count()
        };
        assert_eq!(count(&plan.vpp_cli, "ip route add 100.64.0.0/24"), 1);
        assert_eq!(
            count(&plan.frr_config, "ip route 100.64.0.0/24 fw-lannat0"),
            1
        );
        assert_eq!(count(&plan.frr_config, "access-list"), 1);
        assert_eq!(count(&plan.vpp_cli, "create loopback"), 1);
        assert_eq!(count(&plan.host_commands, "ip link add fw-lannat0"), 1);

        // zebra-rs: the VPP receive route stands, the
        // missing peer advertisement is noted, and no
        // FRR form leaks into the plan.
        let plan = translate_with_plane(&requests, &names(), ControlPlane::ZebraRs).unwrap();
        assert_eq!(count(&plan.vpp_cli, "ip route add 100.64.0.0/24"), 1);
        assert!(plan.frr_config.is_empty(), "{:?}", plan.frr_config);
        assert_eq!(count(&plan.host_commands, "fw-lannat0"), 0);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("not advertised to routing peers")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn translates_qos_policy_and_traffic_map() {
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-traffic-map", "params": {
                "telephony": {"low": "bestEffortQueue", "medium": "standardSelectQueue", "high": "realtimeQueue"},
                "default": {"low": "bestEffortQueue", "medium": "standardSelectQueue", "high": "primeSelectQueue"}
            }}),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "inbound": {"policerBandwidthLimitPercent": {"high": 90, "medium": 70, "low": 50}},
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30.0, "dscpRewrite": "CS0"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "qos traffic-map default low bestEffortQueue",
                "qos traffic-map default medium standardSelectQueue",
                "qos traffic-map default high primeSelectQueue",
                "qos traffic-map telephony low bestEffortQueue",
                "qos traffic-map telephony medium standardSelectQueue",
                "qos traffic-map telephony high realtimeQueue",
                "qos policy gold interface GigabitEthernet0/8/0 inbound-policer high 90 medium 70 low 50 rx-kbps 100000",
                "qos policy gold interface GigabitEthernet0/8/0 outbound-queue realtimeQueue limit-percent 30 dscp-rewrite CS0",
                "qos policy gold interface GigabitEthernet0/8/0 outbound-queue bestEffortQueue weight 10 dscp-rewrite CS0",
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 interface address GigabitEthernet0/8/0",
                "local-control GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
        // The degradation is disclosed, with counts:
        // 2 scheduling parameters dropped, 1
        // classification-policer attachment dropped,
        // and the un-configured bandwidth defaulted.
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("2 outbound scheduling parameter(s)")
                    && note.contains("1 classification-policer attachment(s)")),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("carries no bandwidthMbps")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn translates_qos_policy_with_configured_bandwidth() {
        // With `bandwidthMbps` in the interface params,
        // the policer rates' basis is the configured
        // RX bandwidth (200 Mbps -> 200_000 kbps), and
        // no defaulting note is emitted. The interface
        // request deliberately comes after the policy
        // request: the bandwidth pre-pass is
        // order-free.
        let requests = vec![
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "inbound": {"policerBandwidthLimitPercent": {"high": 90, "medium": 70, "low": 50}},
                    "outbound": {"scheduling": {}}
                }]
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
                "bandwidthMbps": {"tx": 300, "rx": 200}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            plan.vpp_api.contains(
                &"qos policy gold interface GigabitEthernet0/8/0 inbound-policer high 90 medium 70 low 50 rx-kbps 200000"
                    .to_string()
            ),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("carries no bandwidthMbps")),
            "{:?}",
            plan.notes
        );
    }

    /// The tc lines of a plan, in order (the kernel
    /// rendering's subsequence of `host_commands`).
    fn tc_lines(plan: &EdgePlan) -> Vec<String> {
        plan.host_commands
            .iter()
            .filter(|line| line.starts_with("tc "))
            .cloned()
            .collect()
    }

    #[test]
    fn translates_qos_policy_to_tc_on_the_kernel_plane() {
        // ED-07 (design 12.3): on the kernel plane the
        // QoS policy renders as an HTB tree + DSCP
        // filters + an ingress policer, from the
        // configured bandwidths (tx 300 / rx 200 Mbps).
        // The weights are the backend default policy's
        // 40/30/20/10.
        let names = HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
                "bandwidthMbps": {"tx": 300, "rx": 200}
            }}),
            json!({"entity": "agent", "message": "add-qos-traffic-map", "params": {
                "telephony": {"low": "bestEffortQueue", "medium": "standardSelectQueue", "high": "realtimeQueue"},
                "default": {"low": "bestEffortQueue", "medium": "standardSelectQueue", "high": "primeSelectQueue"}
            }}),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "inbound": {"policerBandwidthLimitPercent": {"high": 90, "medium": 70, "low": 50}},
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "EF"},
                        "controlSignalingQueue": {"weight": 40, "dscpRewrite": "CS6"},
                        "primeSelectQueue": {"weight": 30, "dscpRewrite": "AF41"},
                        "standardSelectQueue": {"weight": 20, "dscpRewrite": "AF21"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        assert!(plan.vpp_api.is_empty(), "{:?}", plan.vpp_api);
        assert_eq!(
            tc_lines(&plan),
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14",
                "tc class add dev eth1 parent 1: classid 1:1 htb rate 300000kbit ceil 300000kbit",
                "tc class add dev eth1 parent 1:1 classid 1:10 htb rate 90000kbit ceil 90000kbit prio 0",
                "tc class add dev eth1 parent 1:1 classid 1:11 htb rate 120000kbit ceil 300000kbit prio 1",
                "tc class add dev eth1 parent 1:1 classid 1:12 htb rate 90000kbit ceil 300000kbit prio 2",
                "tc class add dev eth1 parent 1:1 classid 1:13 htb rate 60000kbit ceil 300000kbit prio 3",
                "tc class add dev eth1 parent 1:1 classid 1:14 htb rate 30000kbit ceil 300000kbit prio 4",
                "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 184 0xfc flowid 1:10 action pedit ex munge ip dsfield set 184 retain 0xfc pipe action csum ip4h",
                "tc filter add dev eth1 parent 1: protocol ip prio 2 u32 match ip dsfield 192 0xfc flowid 1:11 action pedit ex munge ip dsfield set 192 retain 0xfc pipe action csum ip4h",
                "tc filter add dev eth1 parent 1: protocol ip prio 3 u32 match ip dsfield 136 0xfc flowid 1:12 action pedit ex munge ip dsfield set 136 retain 0xfc pipe action csum ip4h",
                "tc filter add dev eth1 parent 1: protocol ip prio 4 u32 match ip dsfield 72 0xfc flowid 1:13 action pedit ex munge ip dsfield set 72 retain 0xfc pipe action csum ip4h",
                "tc filter add dev eth1 parent 1: protocol ip prio 5 u32 match ip dsfield 0 0xfc flowid 1:14 action pedit ex munge ip dsfield set 0 retain 0xfc pipe action csum ip4h",
                "tc qdisc add dev eth1 handle ffff: ingress",
                "tc filter add dev eth1 parent ffff: protocol ip prio 1 u32 match u32 0 0 action police rate 200000kbit burst 2500000 conform-exceed drop",
            ]
        );
        // The two counted degradations, and no
        // bandwidth defaulting (both figures were
        // configured).
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("6 traffic-map entries are not generated")),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("1 classification policer(s)")),
            "{:?}",
            plan.notes
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("carries no bandwidthMbps")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn translates_qos_policy_to_tc_with_defaults_and_shadowing() {
        // No bandwidthMbps (the 100 Mbps default rates
        // both directions, disclosed), a realtime queue
        // without a limit (rendered uncapped, noted),
        // and two queues sharing DSCP CS0 (the second
        // is shadowed for classification, noted; its
        // class still exists and is the HTB default).
        let names = HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"dscpRewrite": "CS0"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        assert_eq!(
            tc_lines(&plan),
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14",
                "tc class add dev eth1 parent 1: classid 1:1 htb rate 100000kbit ceil 100000kbit",
                "tc class add dev eth1 parent 1:1 classid 1:10 htb rate 100000kbit ceil 100000kbit prio 0",
                "tc class add dev eth1 parent 1:1 classid 1:14 htb rate 100000kbit ceil 100000kbit prio 4",
                "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 0 0xfc flowid 1:10 action pedit ex munge ip dsfield set 0 retain 0xfc pipe action csum ip4h",
                "tc qdisc add dev eth1 handle ffff: ingress",
                "tc filter add dev eth1 parent ffff: protocol ip prio 1 u32 match u32 0 0 action police rate 100000kbit burst 1250000 conform-exceed drop",
            ]
        );
        for needle in [
            "carries no bandwidthMbps (rx/tx)",
            "realtimeQueue carries no bandwidthLimitPercent",
            "1 queue(s) (bestEffortQueue) share a DSCP value",
            "1 classification policer(s)",
        ] {
            assert!(
                plan.notes.iter().any(|note| note.contains(needle)),
                "{needle} missing in {:?}",
                plan.notes
            );
        }
    }

    #[test]
    fn qos_tc_pedit_assertion_preserves_ecn_and_checksum() {
        // F35 (tranche 9 P6-07c): the rendered pedit
        // was `set <codepoint> retain 0x3`. In
        // tc-pedit(8) semantics `retain` names the
        // dsfield bits the set value writes, so that
        // form rewrote only the ECN bits (EF 46 and
        // AF11 10 both installed val 0x02 / mask
        // 0xfffcffff) and left the IP header checksum
        // stale by exactly the ECN delta (wire tos
        // 0xb8 -> 0xba, bad cksum 0x4e83 -> 0x4e81),
        // blackholing classified TCP. Simulate the
        // rendered action over every dsfield value
        // the filter matches: the assertion must be
        // the identity (DSCP already the queue's,
        // ECN untouched), and the chained csum action
        // must recalculate the header checksum.
        let names = HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "EF"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "AF11"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        let filters: Vec<String> = tc_lines(&plan)
            .into_iter()
            .filter(|line| line.contains("action pedit"))
            .collect();
        assert_eq!(filters.len(), 2, "{filters:?}");
        for line in &filters {
            assert!(
                line.ends_with("pipe action csum ip4h"),
                "pedit without checksum recalculation: {line}"
            );
            let field = |key: &str| -> u32 {
                let toks: Vec<&str> = line.split_whitespace().collect();
                let pos = toks
                    .windows(2)
                    .position(|pair| pair[0] == key)
                    .unwrap_or_else(|| panic!("{key} missing in {line}"));
                let raw = toks[pos + 1];
                match raw.strip_prefix("0x") {
                    Some(hex) => u32::from_str_radix(hex, 16).unwrap(),
                    None => raw.parse().unwrap(),
                }
            };
            // `match ip dsfield <v> 0xfc` is the first
            // dsfield; the pedit `set <v> retain <m>`
            // pair follows it.
            let matched = field("dsfield");
            let set = field("set");
            let retain = field("retain");
            assert_eq!(set, matched, "set value is not the matched dsfield: {line}");
            assert_eq!(retain, 0xfc, "retain does not name the DSCP bits: {line}");
            for tos in 0..=255u32 {
                if tos & 0xfc != matched {
                    continue;
                }
                // pedit writes the retain bits from the
                // set value and preserves the rest.
                let edited = (tos & !retain) | (set & retain);
                assert_eq!(edited, tos, "assertion edits dsfield {tos:#x}: {line}");
            }
        }
    }

    #[test]
    fn qos_policy_kernel_rejects_an_unknown_dscp_tag() {
        let names = HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "BOGUS"}
                    }}
                }]
            }}),
        ];
        let err = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap_err();
        assert!(
            err.to_string().contains("unknown DSCP tag `BOGUS`"),
            "{err}"
        );
    }

    #[test]
    fn qos_policy_cradle_renders_tc_and_the_first_policy_owns_the_tree() {
        // Cradle planes get the same tc rendering as
        // kernel planes (the tree lives on the host
        // interfaces), and a second policy naming the
        // same interface is counted, not merged.
        let names = HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [
                    {"name": "gold", "interfaces": ["pci:0000:00:08.0"],
                     "outbound": {"scheduling": {
                         "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                     }}},
                    {"name": "silver", "interfaces": ["pci:0000:00:08.0"],
                     "outbound": {"scheduling": {
                         "realtimeQueue": {"bandwidthLimitPercent": 50, "dscpRewrite": "EF"}
                     }}}
                ]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap();
        assert!(!plan.system_config.is_empty());
        let lines = tc_lines(&plan);
        assert!(
            lines
                .iter()
                .any(|line| line == "tc qdisc add dev eth1 root handle 1: htb default 14"),
            "{lines:?}"
        );
        // Silver's realtime class was not rendered.
        assert!(!lines.iter().any(|line| line.contains("1:10")), "{lines:?}");
        assert!(
            plan.notes.iter().any(|note| note
                .contains("policy silver interface eth1: not rendered")
                && note.contains("policy gold")),
            "{:?}",
            plan.notes
        );
    }

    /// The ED-18a hybrid names: the WAN resolves to
    /// its af-packet VPP name, and the physical map
    /// carries the listed netdev the HTB tree renders
    /// on.
    fn af_packet_names() -> (HashMap<String, String>, HashMap<String, String>) {
        (
            HashMap::from([
                ("pci:0000:00:08.0".to_string(), "host-eth1".to_string()),
                (
                    "pci:0000:00:09.0".to_string(),
                    "GigabitEthernet0/9/0".to_string(),
                ),
            ]),
            HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())]),
        )
    }

    fn af_packet_qos_requests() -> Vec<Value> {
        vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
                "bandwidthMbps": {"tx": 300, "rx": 200}
            }}),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "inbound": {"policerBandwidthLimitPercent": {"high": 90, "medium": 70, "low": 50}},
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "EF"},
                        "controlSignalingQueue": {"weight": 40, "dscpRewrite": "CS6"},
                        "primeSelectQueue": {"weight": 30, "dscpRewrite": "AF41"},
                        "standardSelectQueue": {"weight": 20, "dscpRewrite": "AF21"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ]
    }

    #[test]
    fn qos_policy_af_packet_wan_renders_htb_on_the_physical_netdev() {
        // ED-18a step 3 (design 3.4): patch 60's HTB
        // mapping on the physical netdev name — root
        // 1:1 at the TX rate, leaves 1:10-1:14 in the
        // fixed queue order, realtime rate=ceil=
        // TX x limit%, data queues rate=TX x
        // weight/sum with ceil=TX, DSCP-keyed u32
        // filters, bestEffort the default class — with
        // no tc pedit assertion (VPP's egress map
        // marks) and no tc ingress qdisc (inbound
        // policing stays in VPP, D3). The scheduling
        // rows are applied, so no scheduling-dropped
        // note is emitted for them.
        let (names, physical) = af_packet_names();
        let requests = af_packet_qos_requests();
        let plan = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert_eq!(
            tc_lines(&plan),
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14",
                "tc class add dev eth1 parent 1: classid 1:1 htb rate 300000kbit ceil 300000kbit",
                "tc class add dev eth1 parent 1:1 classid 1:10 htb rate 90000kbit ceil 90000kbit prio 0",
                "tc class add dev eth1 parent 1:1 classid 1:11 htb rate 120000kbit ceil 300000kbit prio 1",
                "tc class add dev eth1 parent 1:1 classid 1:12 htb rate 90000kbit ceil 300000kbit prio 2",
                "tc class add dev eth1 parent 1:1 classid 1:13 htb rate 60000kbit ceil 300000kbit prio 3",
                "tc class add dev eth1 parent 1:1 classid 1:14 htb rate 30000kbit ceil 300000kbit prio 4",
                "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 184 0xfc flowid 1:10",
                "tc filter add dev eth1 parent 1: protocol ip prio 2 u32 match ip dsfield 192 0xfc flowid 1:11",
                "tc filter add dev eth1 parent 1: protocol ip prio 3 u32 match ip dsfield 136 0xfc flowid 1:12",
                "tc filter add dev eth1 parent 1: protocol ip prio 4 u32 match ip dsfield 72 0xfc flowid 1:13",
                "tc filter add dev eth1 parent 1: protocol ip prio 5 u32 match ip dsfield 0 0xfc flowid 1:14",
            ]
        );
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line.contains("pedit") || line.contains("ingress")),
            "{:?}",
            plan.host_commands
        );
        // Note suppression: no scheduling row of this
        // policy is counted as dropped. The
        // classification-policer attach (no application
        // identification in this set) is still counted
        // and disclosed, without a scheduling claim.
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("outbound scheduling parameter(s)")),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes.iter().any(|note| note
                .contains("1 classification-policer attachment(s) are not applied")
                && note.contains("tc HTB egress scheduling")),
            "{:?}",
            plan.notes
        );
        // Regression: the VPP side is byte-identical to
        // vpp-dpdk's for the same set (classification,
        // marking and inbound policing unchanged), and
        // vpp-dpdk renders no tc and keeps patch 47's
        // counted note with the full row count.
        let dpdk = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::VppDpdk)
            .unwrap();
        assert_eq!(plan.vpp_api, dpdk.vpp_api);
        assert_eq!(plan.vpp_cli, dpdk.vpp_cli);
        assert!(tc_lines(&dpdk).is_empty(), "{:?}", dpdk.host_commands);
        assert!(
            dpdk.notes
                .iter()
                .any(|note| note.contains("5 outbound scheduling parameter(s)")),
            "{:?}",
            dpdk.notes
        );
    }

    #[test]
    fn qos_policy_af_packet_wan_counts_rows_bound_elsewhere() {
        // Note suppression is scoped: rows bound to a
        // non-af-packet interface (here the LAN) keep
        // the counted degradation, with the exact count,
        // while the af-packet WAN rows render.
        let (names, physical) = af_packet_names();
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
                "bandwidthMbps": {"tx": 100, "rx": 100}
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold",
                    "interfaces": ["pci:0000:00:08.0", "pci:0000:00:09.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "EF"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert!(
            tc_lines(&plan).iter().all(|line| line.contains("dev eth1")),
            "{:?}",
            tc_lines(&plan)
        );
        assert_eq!(tc_lines(&plan).len(), 6);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("2 outbound scheduling parameter(s)")
                    && note.contains("non-af-packet interfaces")),
            "{:?}",
            plan.notes
        );
        // Without the physical mapping (the target
        // could not prove the netdev) nothing renders
        // and every row is counted: the pre-flight
        // then refuses the apply, so the unscheduled
        // outcome is never silently applied.
        let unmapped = translate_with_options(
            &requests,
            &names,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert!(tc_lines(&unmapped).is_empty());
        assert!(
            unmapped
                .notes
                .iter()
                .any(|note| note.contains("4 outbound scheduling parameter(s)")),
            "{:?}",
            unmapped.notes
        );
    }

    #[test]
    fn qos_policy_af_packet_wan_queue_shapes_and_defaults() {
        let (names, physical) = af_packet_names();
        // Realtime only: the realtime class is the HTB
        // default (no bestEffort configured).
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 25, "dscpRewrite": "EF"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert_eq!(
            tc_lines(&plan),
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 10",
                "tc class add dev eth1 parent 1: classid 1:1 htb rate 100000kbit ceil 100000kbit",
                "tc class add dev eth1 parent 1:1 classid 1:10 htb rate 25000kbit ceil 25000kbit prio 0",
                "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 184 0xfc flowid 1:10",
            ]
        );
        // The bandwidth defaulting discloses the HTB
        // basis too.
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("rates its inbound policers and its HTB tree")),
            "{:?}",
            plan.notes
        );
        // Data queues with all-zero weights split the
        // port rate equally (patch 60's rule).
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "primeSelectQueue": {"weight": 0, "dscpRewrite": "AF41"},
                        "bestEffortQueue": {"weight": 0, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert!(
            tc_lines(&plan).contains(
                &"tc class add dev eth1 parent 1:1 classid 1:12 htb rate 50000kbit ceil 100000kbit prio 2"
                    .to_string()
            ),
            "{:?}",
            tc_lines(&plan)
        );
        assert!(
            tc_lines(&plan).contains(
                &"tc class add dev eth1 parent 1:1 classid 1:14 htb rate 50000kbit ceil 100000kbit prio 4"
                    .to_string()
            ),
            "{:?}",
            tc_lines(&plan)
        );
        // Defaults and DSCP shadowing, as on the kernel
        // plane: uncapped realtime noted, the shadowed
        // queue counted, its class still the default.
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"dscpRewrite": "CS0"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
        ];
        let plan = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert_eq!(
            tc_lines(&plan),
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14",
                "tc class add dev eth1 parent 1: classid 1:1 htb rate 100000kbit ceil 100000kbit",
                "tc class add dev eth1 parent 1:1 classid 1:10 htb rate 100000kbit ceil 100000kbit prio 0",
                "tc class add dev eth1 parent 1:1 classid 1:14 htb rate 100000kbit ceil 100000kbit prio 4",
                "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 0 0xfc flowid 1:10",
            ]
        );
        for needle in [
            "realtimeQueue carries no bandwidthLimitPercent",
            "1 queue(s) (bestEffortQueue) share a DSCP value",
        ] {
            assert!(
                plan.notes.iter().any(|note| note.contains(needle)),
                "{needle} missing in {:?}",
                plan.notes
            );
        }
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("outbound scheduling parameter(s)")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn qos_policy_af_packet_wan_first_policy_owns_the_tree_and_bad_tags_fail() {
        let (names, physical) = af_packet_names();
        // A second policy for the same physical
        // interface is counted, not merged (one HTB
        // root per interface).
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [
                    {"name": "gold", "interfaces": ["pci:0000:00:08.0"],
                     "outbound": {"scheduling": {
                         "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                     }}},
                    {"name": "silver", "interfaces": ["pci:0000:00:08.0"],
                     "outbound": {"scheduling": {
                         "realtimeQueue": {"bandwidthLimitPercent": 50, "dscpRewrite": "EF"}
                     }}}
                ]
            }}),
        ];
        let plan = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert!(
            !tc_lines(&plan).iter().any(|line| line.contains("1:10")),
            "{:?}",
            tc_lines(&plan)
        );
        assert!(
            plan.notes.iter().any(|note| note
                .contains("policy silver interface eth1: not rendered")
                && note.contains("policy gold")),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("1 outbound scheduling parameter(s)")),
            "{:?}",
            plan.notes
        );
        // An unknown DSCP tag on a rendered interface
        // fails the translation (hard failure before
        // partial application), as on the kernel
        // planes.
        let requests = vec![
            wan_interface(),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "outbound": {"scheduling": {
                        "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "BOGUS"}
                    }}
                }]
            }}),
        ];
        let err = translate_with_physical_names(
            &requests,
            &names,
            &physical,
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("unknown DSCP tag `BOGUS`"),
            "{err}"
        );
    }

    #[test]
    fn multilink_policy_renders_for_steering_on_the_kernel_plane() {
        // ED-07 as built (patch 61): on the kernel plane
        // the multilink lines stay in the plan's API
        // section as the route-steering target's input —
        // they are not counted as ungenerated VPP
        // operations, and no tc state is rendered for
        // them (steering is rules/tables, not qdiscs).
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp1",
                "rules": [{
                    "id": "mlr1", "priority": 10,
                    "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": true,
                    "action": {"links": ["label-a", "label-b"], "fallback": "by-destination", "order": "priority"}
                }]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "acl ml-mlr1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
                "multilink policy rule mlr1 priority 10 acl ml-mlr1 fallback by-destination order priority attach lan-rx override-default-route true class default groups priority:label-a,label-b requirements -",
            ]
        );
        assert!(tc_lines(&plan).is_empty(), "{:?}", plan.host_commands);
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("VPP API operations not generated")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn multilink_policy_with_an_ipv6_prefix_renders_on_both_planes() {
        // ML-02 (patch 68): a rule classifying an IPv6
        // prefix renders verbatim into the plan's API
        // section on the VPP and kernel planes alike —
        // it is not noted away and never rewritten as an
        // IPv4 rule.
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp6",
                "rules": [{
                    "id": "mlr6", "priority": 10,
                    "classification": {"prefix": {"ip": "2001:db8:1::/48", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": true,
                    "action": {"links": ["label-a"], "fallback": "drop", "order": "priority"}
                }]
            }}),
        ];
        for plane in [DataPlane::VppDpdk, DataPlane::Kernel] {
            let plan =
                translate_with_options(&requests, &names(), ControlPlane::Frr, plane).unwrap();
            assert_eq!(
                plan.vpp_api,
                vec![
                    "acl ml-mlr6 permit src any sport any dst 2001:db8:1::/48 proto any dport any",
                    "multilink policy rule mlr6 priority 10 acl ml-mlr6 fallback drop order priority attach lan-rx override-default-route true class default groups priority:label-a requirements -",
                ],
                "{plane:?}"
            );
            assert!(
                !plan
                    .notes
                    .iter()
                    .any(|note| note.contains("mlr6") && note.contains("not generated")),
                "{plane:?}: {:?}",
                plan.notes
            );
        }
        // The pairing rule extends to IPv6 loopbacks:
        // the peer of a /127 pair flips the low bit.
        assert_eq!(
            tunnel_peer("2001:db8::10/127").as_deref(),
            Some("2001:db8::11")
        );
        assert_eq!(tunnel_peer("192.0.2.4/32").as_deref(), Some("192.0.2.5"));
    }

    #[test]
    fn ipv6_multilink_rule_without_a_v6_link_is_noted_by_name() {
        // F57 (tranche 23): the saved interface shape
        // carries addr6 but a single (IPv4) gateway, so
        // each DIA interface renders only its IPv4 link
        // and an IPv6 rule's labels resolve to no IPv6
        // link on any plane — policy6 fell back for
        // every packet and the kernel form installed no
        // `ip -6` rule, both silently under apply 200.
        // Until a v6 next-hop source is decided, the
        // plan must name the unsteerable rule instead.
        let wan = |dev_id: &str, addr: &str, addr6: &str, gateway: &str, label: &str| {
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": addr, "addr6": addr6,
                "gateway": gateway,
                "multilink": {"labels": [label]}
            }})
        };
        let policy = |id: &str, ip: &str, fallback: &str| {
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp6",
                "rules": [{
                    "id": id, "priority": 10,
                    "classification": {"prefix": {"ip": ip, "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": false,
                    "action": {"links": [{"pathlabels": ["dia-a", "dia-b"], "order": "priority"}],
                               "fallback": fallback, "order": "priority"}
                }]
            }})
        };
        let requests = vec![
            wan(
                "pci:0000:00:08.0",
                "203.0.113.2/24",
                "2001:db8:a::2/64",
                "203.0.113.1",
                "dia-a",
            ),
            wan(
                "pci:0000:00:09.0",
                "198.51.100.2/24",
                "2001:db8:b::2/64",
                "198.51.100.1",
                "dia-b",
            ),
            policy("mlr6", "fd00:60::/64", "by-destination"),
            policy("mlr4", "192.168.60.0/24", "by-destination"),
        ];
        for plane in [DataPlane::VppDpdk, DataPlane::Kernel, DataPlane::Cradle] {
            let plan =
                translate_with_options(&requests, &names(), ControlPlane::Frr, plane).unwrap();
            // Only the IPv4 links render (the F57 shape);
            // the IPv4 rule steers, the IPv6 rule is
            // named in the notes exactly once.
            assert!(
                plan.vpp_api
                    .iter()
                    .filter(|line| line.starts_with("multilink link add"))
                    .all(|line| !line.contains("via 2001:")),
                "{plane:?}: {:?}",
                plan.vpp_api
            );
            let f57: Vec<&String> = plan
                .notes
                .iter()
                .filter(|note| note.contains("(F57)"))
                .collect();
            assert_eq!(f57.len(), 1, "{plane:?}: {:?}", plan.notes);
            assert!(
                f57[0].contains("rule mlr6")
                    && f57[0].contains("no IPv6 multilink link")
                    && f57[0].contains("dia-a,dia-b")
                    && f57[0].contains("fd00:60::/64")
                    && f57[0].contains("plain destination routing"),
                "{plane:?}: {}",
                f57[0]
            );
        }
        // A v6 link behind a label (here a tunnel peer)
        // silences the audit for that rule, and a
        // fallback-drop rule says drop, not plain routing.
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "2001:db8::10/127", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf",
                    "multilink": {"labels": ["dia-a"]}}
            }}),
            policy("mlr6", "fd00:60::/64", "drop"),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            !plan.notes.iter().any(|note| note.contains("(F57)")),
            "{:?}",
            plan.notes
        );
        // The same rule without the tunnel names the drop.
        let plan = translate(&requests[1..], &names()).unwrap();
        assert!(
            plan.notes.iter().any(|note| note.contains("rule mlr6")
                && note.contains("dropped by the rule's fallback")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn gateway6_renders_the_v6_link_and_default_on_every_plane() {
        // F57 stage 2, cross-boundary fixture in the
        // stage-1 syncgen shape exactly: dual-stack WAN
        // (gateway + gateway6, addr6 CIDR, DIA labels)
        // and a link-local gateway6 on the second WAN.
        let wan =
            |dev_id: &str, addr: &str, addr6: &str, gateway: &str, gateway6: &str, label: &str| {
                json!({"entity": "agent", "message": "add-interface", "params": {
                    "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                    "dhcp": "no", "addr": addr, "addr6": addr6,
                    "gateway": gateway, "gateway6": gateway6,
                    "multilink": {"labels": [label]}
                }})
            };
        let policy = |id: &str, ip: &str| {
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp6",
                "rules": [{
                    "id": id, "priority": 10,
                    "classification": {"prefix": {"ip": ip, "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": false,
                    "action": {"links": [{"pathlabels": ["dia-a", "dia-b"], "order": "priority"}],
                               "fallback": "by-destination", "order": "priority"}
                }]
            }})
        };
        let requests = vec![
            wan(
                "pci:0000:00:08.0",
                "192.168.1.78/24",
                "2001:db8:1::2/64",
                "192.168.1.1",
                "2001:db8:1::1",
                "dia-a",
            ),
            wan(
                "pci:0000:00:09.0",
                "198.51.100.2/24",
                "2001:db8:2::2/64",
                "198.51.100.1",
                "fe80::1",
                "dia-b",
            ),
            policy("mlr6", "fd00:60::/64"),
            policy("mlr4", "192.168.60.0/24"),
        ];
        for plane in [
            DataPlane::VppDpdk,
            DataPlane::VppAfXdp,
            DataPlane::VppDpdkAfPacketWan,
            DataPlane::Kernel,
            DataPlane::Cradle,
        ] {
            let plan =
                translate_with_options(&requests, &names(), ControlPlane::Frr, plane).unwrap();
            let links: Vec<&String> = plan
                .vpp_api
                .iter()
                .filter(|line| line.starts_with("multilink link add"))
                .collect();
            assert_eq!(
                links,
                vec![
                    "multilink link add pci:0000:00:08.0 labels dia-a via 192.168.1.1 if GigabitEthernet0/8/0",
                    "multilink link add pci:0000:00:08.0#v6 labels dia-a via 2001:db8:1::1 if GigabitEthernet0/8/0",
                    "multilink link add pci:0000:00:09.0 labels dia-b via 198.51.100.1 if GigabitEthernet0/9/0",
                    "multilink link add pci:0000:00:09.0#v6 labels dia-b via fe80::1 if GigabitEthernet0/9/0",
                ],
                "{plane:?}"
            );
            // The v6 link behind the labels silences the
            // patch-178 audit for the IPv6 rule.
            assert!(
                !plan.notes.iter().any(|note| note.contains("(F57)")),
                "{plane:?}: {:?}",
                plan.notes
            );
            // The derived defaults are candidates now
            // (F60), not FRR statics: both families, both
            // WANs, bound to the forwarding interface
            // (VPP name on VPP planes, resolved name on
            // kernel-family planes) with the host name
            // beside it, and no default route in the
            // routing-daemon configuration at all.
            assert!(
                !plan
                    .frr_config
                    .iter()
                    .any(|line| line.contains("route ::/0") || line.contains("route 0.0.0.0/0")),
                "{plane:?}: {:?}",
                plan.frr_config
            );
            let candidates: Vec<String> = plan
                .default_routes
                .iter()
                .map(|candidate| {
                    format!(
                        "{} {} via {} if {} host {} metric {}",
                        candidate.family.token(),
                        candidate.origin.token(),
                        candidate.nexthop.as_deref().unwrap_or("-"),
                        candidate.interface,
                        candidate.host_interface.as_deref().unwrap_or("-"),
                        candidate.metric
                    )
                })
                .collect();
            let host_if = |vpp: &'static str, kernel: &'static str| -> &'static str {
                if plane.uses_vpp() {
                    vpp
                } else {
                    kernel
                }
            };
            assert_eq!(
                candidates,
                vec![
                    format!(
                        "ipv4 static-wan via 192.168.1.1 if GigabitEthernet0/8/0 host {} metric 100",
                        host_if("vpp0", "GigabitEthernet0/8/0")
                    ),
                    format!(
                        "ipv4 static-wan via 198.51.100.1 if GigabitEthernet0/9/0 host {} metric 100",
                        host_if("vpp1", "GigabitEthernet0/9/0")
                    ),
                    format!(
                        "ipv6 static-wan via 2001:db8:1::1 if GigabitEthernet0/8/0 host {} metric 100",
                        host_if("vpp0", "GigabitEthernet0/8/0")
                    ),
                    format!(
                        "ipv6 static-wan via fe80::1 if GigabitEthernet0/9/0 host {} metric 100",
                        host_if("vpp1", "GigabitEthernet0/9/0")
                    ),
                ],
                "{plane:?}"
            );
        }
        // Cradle/zebra-rs: the plan document carries no
        // default entry; the candidates merge into it at
        // apply time (cradleml), so the translator output
        // stays candidate-free.
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap();
        let yaml = plan.routing_yaml.join("\n");
        assert!(!yaml.contains("- prefix: ::/0"), "{yaml}");
        assert_eq!(plan.default_routes.len(), 4);
        // An operator ::/0 no longer suppresses the
        // gateway6 candidates (F60): it joins the
        // candidate set at its own metric (absent = 0,
        // so it wins) and the WAN candidates remain as
        // backups.
        let mut with_operator = requests.clone();
        with_operator.push(
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "::/0", "via": "2001:db8:1::254", "dev_id": "pci:0000:00:08.0"
            }}),
        );
        let plan = translate(&with_operator, &names()).unwrap();
        assert!(
            !plan
                .frr_config
                .iter()
                .any(|line| line.contains("route ::/0")),
            "{:?}",
            plan.frr_config
        );
        let v6: Vec<(&str, u32)> = plan
            .default_routes
            .iter()
            .filter(|candidate| candidate.family.is_ipv6())
            .map(|candidate| {
                (
                    candidate.nexthop.as_deref().unwrap_or("-"),
                    candidate.metric,
                )
            })
            .collect();
        assert_eq!(
            v6,
            vec![
                ("2001:db8:1::254", 0),
                ("2001:db8:1::1", 100),
                ("fe80::1", 100)
            ]
        );
        // v6-only WAN (no IPv4 gateway/address/DHCP):
        // only the #v6 link renders, and removing the
        // interface in the same set deletes exactly it.
        let v6_only = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr6": "2001:db8:1::2/64", "gateway6": "fe80::1",
                "multilink": {"labels": ["dia-a"]}
            }}),
            json!({"entity": "agent", "message": "remove-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "addr6": "2001:db8:1::2/64"
            }}),
        ];
        let plan = translate(&v6_only, &names()).unwrap();
        assert!(
            plan.vpp_api.contains(
                &"multilink link add pci:0000:00:08.0#v6 labels dia-a via fe80::1 if GigabitEthernet0/8/0"
                    .to_string()
            ),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("multilink link add pci:0000:00:08.0 labels")),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.vpp_api
                .contains(&"multilink link del pci:0000:00:08.0#v6".to_string()),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            !plan
                .vpp_api
                .contains(&"multilink link del pci:0000:00:08.0".to_string()),
            "{:?}",
            plan.vpp_api
        );
        // Unpaired / malformed gateway6 fails by name.
        for params in [
            json!({"dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                   "gateway6": "2001:db8:1::1"}),
            json!({"dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                   "addr6": "2001:db8:1::2/64", "gateway6": "2001:db8:1::1/64"}),
            json!({"dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "LAN",
                   "addr6": "2001:db8:1::2/64", "gateway6": "2001:db8:1::1"}),
            json!({"dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                   "addr6": "2001:db8:1::2/64", "gateway6": 42}),
        ] {
            let requests =
                vec![json!({"entity": "agent", "message": "add-interface", "params": params})];
            let err = translate(&requests, &names()).unwrap_err();
            assert!(err.to_string().contains("gateway6"), "{err}");
            assert!(err.to_string().contains("pci:0000:00:08.0"), "{err}");
        }
    }

    #[test]
    fn multilink_quality_requirements_override_renders_and_validates() {
        // ML-03 (patch 69): the reflexion extension field
        // `qualityRequirements` renders into the policy
        // line's requirements token on both plane kinds;
        // absent/null/empty is `-` (no override).
        let rule = |extra: serde_json::Value| {
            let mut rule = json!({
                "id": "mlr1", "priority": 10,
                "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                "apply-on-wan-rx": false, "override-default-route": true,
                "action": {"links": [{"pathlabels": ["label-a", "label-b"], "order": "link-quality"}],
                           "fallback": "by-destination", "order": "priority"}
            });
            if extra != json!("absent") {
                rule["qualityRequirements"] = extra;
            }
            vec![
                json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                    "id": "mlp1", "rules": [rule]
                }}),
            ]
        };
        for plane in [DataPlane::VppDpdk, DataPlane::Kernel] {
            let plan = translate_with_options(
                &rule(json!({"rttMs": 120, "lossPct": null, "metric": "delay"})),
                &names(),
                ControlPlane::Frr,
                plane,
            )
            .unwrap();
            assert!(
                plan.vpp_api.iter().any(|line| line.ends_with(
                    "groups link-quality:label-a,label-b requirements rtt=120,loss=none,metric=delay"
                )),
                "{plane:?}: {:?}",
                plan.vpp_api
            );
            for absent in [json!("absent"), json!(null), json!({})] {
                let plan =
                    translate_with_options(&rule(absent), &names(), ControlPlane::Frr, plane)
                        .unwrap();
                assert!(
                    plan.vpp_api
                        .iter()
                        .any(|line| line.ends_with("requirements -")),
                    "{plane:?}: {:?}",
                    plan.vpp_api
                );
            }
        }
        // Malformed overrides are conversion errors,
        // never silently ignored.
        for bad in [
            json!({"lossPct": 101}),
            json!({"rttMs": -5}),
            json!({"metric": "score"}),
            json!({"bandwidthMbps": 100}),
            json!("strict"),
        ] {
            let err = translate(&rule(bad.clone()), &names()).unwrap_err();
            assert!(
                format!("{err}").contains("qualityRequirements"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn multilink_wan_rx_rule_degrades_with_a_note_on_the_kernel_plane() {
        // ED-07 decision point 3: wan-rx is not
        // expressible at route level; the rule is
        // counted in a note, never silently dropped and
        // never rendered.
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp1",
                "rules": [{
                    "id": "mlr9", "priority": 10,
                    "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": true, "override-default-route": false,
                    "action": {"links": ["label-a"], "fallback": "drop", "order": "priority"}
                }]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan.vpp_api.is_empty(), "{:?}", plan.vpp_api);
        assert!(
            plan.notes
                .iter()
                .any(|note| note
                    .contains("rule mlr9: wan-rx attach is not expressible at route level")),
            "{:?}",
            plan.notes
        );
        // The same rule on a VPP plane renders normally.
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(plan.vpp_api.len(), 2);
    }

    #[test]
    fn multilink_load_balancing_discloses_ecmp_on_the_kernel_plane() {
        // ED-07 decision point 2: the ECMP semantic
        // difference is disclosed in the plan notes
        // wherever a load-balancing policy renders on
        // the kernel plane.
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp1",
                "rules": [{
                    "id": "mlr5", "priority": 10,
                    "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": false,
                    "action": {"links": ["label-a", "label-b"], "fallback": "by-destination", "order": "load-balancing"}
                }]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert_eq!(plan.vpp_api.len(), 2);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("rule mlr5: load-balancing renders as ECMP multipath")),
            "{:?}",
            plan.notes
        );
        // No such note on the VPP form, whose selection
        // is per-packet. The only note is the F57 audit:
        // this partial set carries no link behind the
        // labels at all.
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(plan.notes.len(), 1, "{:?}", plan.notes);
        assert!(
            plan.notes[0].contains("rule mlr5: no IPv4 multilink link"),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn multilink_policy_renders_for_steering_on_the_cradle_plane() {
        // ED-08: cradle steering rides zebra-rs static
        // routes merged into the document by the sync
        // engine's target, so the translator renders
        // the same steering-input lines as the kernel
        // plane (the eBPF pipeline consults the RIB the
        // tee feeds, not kernel policy rules).
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp1",
                "rules": [{
                    "id": "mlr1", "priority": 10,
                    "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": true,
                    "action": {"links": ["label-a", "label-b"], "fallback": "by-destination", "order": "load-balancing"}
                }, {
                    "id": "mlr2", "priority": 20,
                    "classification": {"prefix": {"ip": "10.60.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": true, "override-default-route": false,
                    "action": {"links": ["label-a"], "fallback": "drop", "order": "priority"}
                }]
            }}),
        ];
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap();
        assert!(
            plan.vpp_api
                .iter()
                .any(|line| line.starts_with("multilink policy rule mlr1 ")),
            "{:?}",
            plan.vpp_api
        );
        // wan-rx is a counted degradation, and
        // load-balancing discloses its ECMP semantics.
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("multilink policy rule mlr2 ")),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.notes.iter().any(|note| note.contains(
                "rule mlr2: wan-rx attach is not expressible at route level on the cradle data plane"
            )),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes.iter().any(|note| note.contains(
                "rule mlr1: load-balancing renders as ECMP multipath on the cradle data plane"
            )),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn switch_renders_as_a_native_bridge_domain_on_the_cradle_plane() {
        // ED-08: on cradle the switch is the zebra-rs
        // bridge domain — the `bridge:` list and the
        // member ports' `bridge:` leaves ride the system
        // config (forwarding in the eBPF engine), the
        // bridge device and its address are host
        // commands, and no member keeps the bridge
        // address on the port itself.
        let names = HashMap::from([
            ("pci:0000:00:08.0".to_string(), "eth0".to_string()),
            ("pci:0000:00:09.0".to_string(), "eth1".to_string()),
            ("pci:0000:00:0a.0".to_string(), "eth2".to_string()),
        ]);
        let lan = |dev_id: &str| {
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": ""
            }})
        };
        let requests = vec![
            lan("pci:0000:00:09.0"),
            lan("pci:0000:00:0a.0"),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-switch", "params": {"addr": "192.168.2.1/24"}}),
        ];
        let plan =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap();
        // The zebra document: bridge list + enslaved
        // member ports; the WAN port is not a member.
        let doc = plan.system_config.join("\n");
        assert!(doc.contains("bridge:\n- name: br1"), "{doc}");
        assert!(
            doc.contains("- if-name: eth1\n  bridge: br1\n  ebpf:\n    enabled: false"),
            "{doc}"
        );
        assert!(
            doc.contains("- if-name: eth2\n  bridge: br1\n  ebpf:\n    enabled: false"),
            "{doc}"
        );
        assert!(
            doc.contains("- if-name: eth0\n  vrf: fwd\n  ebpf:"),
            "{doc}"
        );
        // F74: the SVI entry carries its IPv4 address
        // in the document (the pinned zebra-rs probe
        // shape), beside the host commands below.
        assert!(
            doc.contains(
                "- if-name: br1\n  vrf: fwd\n  ebpf:\n    enabled: true\n  ipv4:\n    address:\n    - address: 192.168.2.1/24"
            ),
            "{doc}"
        );
        assert!(!doc.contains("ipv6:"), "{doc}");
        // The bridge device and its address are host
        // commands, in creation order.
        let bridge_lines: Vec<&String> = plan
            .host_commands
            .iter()
            .filter(|line| line.contains("br1"))
            .collect();
        assert_eq!(
            bridge_lines,
            [
                "ip link add br1 type bridge",
                "ip address add 192.168.2.1/24 dev br1",
                "ip link set dev br1 up",
            ]
        );
        // F68/F74: no flower/clsact host commands; the
        // typed punt section names every port and the
        // SVI, with the SVI address in the local set.
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line.contains("flower") || line.contains("clsact")),
            "{:?}",
            plan.host_commands
        );
        assert_eq!(plan.cradle_punt.interfaces, ["br1", "eth0", "eth1", "eth2"]);
        assert_eq!(plan.cradle_punt.svi_interfaces, ["br1"]);
        assert!(plan.cradle_punt.local_macs.is_empty());
        // F76: only the routed WAN port is in the
        // routed-IPv4 punt set; bridge members eth1/eth2
        // stay on cradle's L2 stage.
        assert_eq!(plan.cradle_punt.routed_interfaces, ["eth0"]);
        assert!(
            plan.cradle_punt
                .local_addresses
                .contains(&"192.168.2.1".parse().unwrap()),
            "{:?}",
            plan.cradle_punt
        );
        // The bridge address is not programmed on a
        // member port; the WAN address still is.
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line == "ip address add 192.168.2.1/24 dev eth1"),
            "{:?}",
            plan.host_commands
        );
        assert!(
            plan.host_commands
                .iter()
                .any(|line| line == "ip address add 203.0.113.2/30 dev eth0"),
            "{:?}",
            plan.host_commands
        );
        // No VPP bridge-domain construction survives.
        assert!(plan.vpp_cli.is_empty(), "{:?}", plan.vpp_cli);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("bridge domain br1 is declared in the zebra-rs config")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn switch_addr6_renders_on_the_cradle_bridge_in_both_orders() {
        // F73: the members' shared addr6 crosses in
        // add-switch and lands on br1 between the IPv4
        // address and the link-up, whichever side of the
        // switch the members translate on; no member
        // port carries it, and no disclosure note fires
        // for an address that did render.
        let names = HashMap::from([
            ("pci:0000:00:09.0".to_string(), "eth1".to_string()),
            ("pci:0000:00:0a.0".to_string(), "eth2".to_string()),
        ]);
        let lan = |dev_id: &str| {
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
            }})
        };
        let switch = json!({"entity": "agent", "message": "add-switch", "params": {
            "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
        }});
        for requests in [
            vec![
                lan("pci:0000:00:09.0"),
                lan("pci:0000:00:0a.0"),
                switch.clone(),
            ],
            vec![
                switch.clone(),
                lan("pci:0000:00:09.0"),
                lan("pci:0000:00:0a.0"),
            ],
        ] {
            let plan =
                translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                    .unwrap();
            let bridge_lines: Vec<&String> = plan
                .host_commands
                .iter()
                .filter(|line| {
                    line.contains("br1")
                        && (line.contains("type bridge")
                            || line.contains("ip address add")
                            || line.contains("link set dev br1 up"))
                })
                .collect();
            assert_eq!(
                bridge_lines,
                [
                    "ip link add br1 type bridge",
                    "ip address add 192.168.2.1/24 dev br1",
                    "ip address add fd00:2::1/64 dev br1",
                    "ip link set dev br1 up",
                ]
            );
            // F74: both SVI addresses ride the document
            // in the pinned probe's shape, whichever
            // order the members translated in.
            let doc = plan.system_config.join("\n");
            assert!(
                doc.contains(
                    "- if-name: br1\n  vrf: fwd\n  ebpf:\n    enabled: true\n  ipv4:\n    address:\n    - address: 192.168.2.1/24\n  ipv6:\n    address:\n    - address: fd00:2::1/64"
                ),
                "{doc}"
            );
            assert!(
                plan.notes
                    .iter()
                    .any(|note| note.contains("F74") && note.contains("live-unproven")),
                "{:?}",
                plan.notes
            );
            // No member port carries either address.
            for dev in ["eth1", "eth2"] {
                assert!(
                    !plan.host_commands.iter().any(|line| {
                        line.contains("ip address add") && line.ends_with(&format!("dev {dev}"))
                    }),
                    "{:?}",
                    plan.host_commands
                );
            }
            assert!(
                !plan
                    .notes
                    .iter()
                    .any(|note| note.contains("addr6 fd00:2::1/64 is not programmed")),
                "{:?}",
                plan.notes
            );
            // Retraction derives the matching delete.
            assert_eq!(
                crate::realtarget::invert_host_command("ip address add fd00:2::1/64 dev br1")
                    .unwrap(),
                Some(vec![
                    "ip".to_string(),
                    "address".to_string(),
                    "del".to_string(),
                    "fd00:2::1/64".to_string(),
                    "dev".to_string(),
                    "br1".to_string(),
                ])
            );
        }
    }

    #[test]
    fn switch_addr6_renders_on_the_vpp_bvi_in_both_orders() {
        // F73: the BVI loopback carries addr6 beside
        // the IPv4 address; a member translated first
        // has its addr6 deleted from the port, a member
        // after the switch never programs it, and no
        // silent-drop note fires either way.
        let lan = |dev_id: &str| {
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
            }})
        };
        let switch = json!({"entity": "agent", "message": "add-switch", "params": {
            "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
        }});
        // Members first: programmed, then deleted.
        let plan = translate(
            &[
                lan("pci:0000:00:09.0"),
                lan("pci:0000:00:08.0"),
                switch.clone(),
            ],
            &names(),
        )
        .unwrap();
        let bvi = plan
            .vpp_cli
            .iter()
            .position(|line| line == "set interface ip address loop0 192.168.2.1/24")
            .expect("BVI IPv4");
        assert_eq!(
            plan.vpp_cli[bvi + 1],
            "set interface ip address loop0 fd00:2::1/64"
        );
        for name in ["GigabitEthernet0/9/0", "GigabitEthernet0/8/0"] {
            assert!(
                plan.vpp_cli
                    .contains(&format!("set interface ip address del {name} fd00:2::1/64")),
                "{:?}",
                plan.vpp_cli
            );
        }
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("is not programmed")),
            "{:?}",
            plan.notes
        );
        // Switch first: members never program addr6.
        let plan = translate(
            &[switch, lan("pci:0000:00:09.0"), lan("pci:0000:00:08.0")],
            &names(),
        )
        .unwrap();
        assert!(
            plan.vpp_cli
                .contains(&"set interface ip address loop0 fd00:2::1/64".to_string()),
            "{:?}",
            plan.vpp_cli
        );
        for name in ["GigabitEthernet0/9/0", "GigabitEthernet0/8/0"] {
            assert!(
                !plan
                    .vpp_cli
                    .contains(&format!("set interface ip address {name} fd00:2::1/64")),
                "{:?}",
                plan.vpp_cli
            );
        }
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("is not programmed")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn switch_addr6_mismatch_and_duplicate_disagreement_fail_by_name() {
        // A member addr6 the bridge does not carry is
        // named, not silently dropped (both orders);
        // a duplicate add-switch disagreeing on addr6
        // is an error; an unparseable addr6 is an error.
        let lan = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
            "dhcp": "no", "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
        }});
        let bare_switch = json!({"entity": "agent", "message": "add-switch", "params": {
            "addr": "192.168.2.1/24"
        }});
        for requests in [
            vec![lan.clone(), bare_switch.clone()],
            vec![bare_switch.clone(), lan.clone()],
        ] {
            let plan = translate(&requests, &names()).unwrap();
            assert!(
                plan.notes.iter().any(|note| {
                    note.contains("addr6 fd00:2::1/64 is not programmed")
                        && note.contains("pci:0000:00:09.0")
                }),
                "{:?}",
                plan.notes
            );
        }
        let err = translate(
            &[
                bare_switch,
                json!({"entity": "agent", "message": "add-switch", "params": {
                    "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
                }}),
            ],
            &names(),
        )
        .unwrap_err();
        assert!(format!("{err:?}").contains("addr6"), "{err:?}");
        let err = translate(
            &[
                json!({"entity": "agent", "message": "add-switch", "params": {
                    "addr": "192.168.2.1/24", "addr6": "192.168.2.1/24"
                }}),
            ],
            &names(),
        )
        .unwrap_err();
        assert!(
            format!("{err:?}").contains("not a valid IPv6 CIDR"),
            "{err:?}"
        );
    }

    #[test]
    fn kernel_plane_names_the_unrendered_switch_bridge() {
        // F73 parity residue: the kernel plane renders
        // no bridge, so the group addresses have nowhere
        // to land — named in the notes, addr6 included,
        // instead of the counted-VPP-lines line alone.
        let names = HashMap::from([("pci:0000:00:09.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-switch", "params": {
                "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": "fd00:2::1/64"
            }}),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        assert!(
            plan.notes.iter().any(|note| {
                note.contains("add-switch 192.168.2.1/24: kernel data plane")
                    && note.contains("addr6 fd00:2::1/64")
                    && note.contains("parity residue")
            }),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes.iter().any(|note| {
                note.contains("addr6 fd00:2::1/64 is not programmed")
                    && note.contains("kernel data plane renders no bridge")
            }),
            "{:?}",
            plan.notes
        );
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line.contains("fd00:2::1/64")),
            "{:?}",
            plan.host_commands
        );
    }

    #[test]
    fn cradle_punts_multicast_and_broadcast_to_the_kernel_stack() {
        // F68/F74: cradle's datapath FIB-forwards
        // solicited-node multicast toward the default
        // route, so cold ND never reaches kernel ND,
        // and SVI unicast is consumed before local
        // delivery. The plan carries the typed punt
        // section (every cradle port; local addresses
        // including subnet broadcasts for the routed
        // directed-broadcast form) and no flower/clsact
        // host commands — tcx precedes clsact, so the
        // flower form never ran. The kernel plane
        // carries no punt (its stack already receives
        // this traffic).
        let names = HashMap::from([
            ("pci:0000:00:08.0".to_string(), "eth0".to_string()),
            ("pci:0000:00:09.0".to_string(), "eth1".to_string()),
        ]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.50.1/24", "addr6": "fd00:50::1/64"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "10.10.1.1/30", "addr6": "fd00:a::1/64",
                "gateway": "10.10.1.2", "gateway6": "fd00:a::2"
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap();
        assert_eq!(plan.cradle_punt.interfaces, ["eth0", "eth1"]);
        // F76: both routed ports punt their IPv4 to
        // the kernel stack; no bridge member here.
        assert_eq!(plan.cradle_punt.routed_interfaces, ["eth0", "eth1"]);
        assert!(plan.cradle_punt.routed_macs.is_empty());
        for addr in [
            "192.168.50.1",
            "fd00:50::1",
            "192.168.50.255",
            "10.10.1.1",
            "fd00:a::1",
            // A /30 WAN still has a subnet broadcast.
            "10.10.1.3",
        ] {
            assert!(
                plan.cradle_punt
                    .local_addresses
                    .contains(&addr.parse().unwrap()),
                "{addr}: {:?}",
                plan.cradle_punt
            );
        }
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line.contains("flower") || line.contains("clsact")),
            "{:?}",
            plan.host_commands
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("reflexion_punt tcx") && note.contains("live-unproven")),
            "{:?}",
            plan.notes
        );
        let kernel =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Kernel)
                .unwrap();
        assert!(kernel.cradle_punt.is_empty(), "{:?}", kernel.cradle_punt);
    }

    #[test]
    fn switch_member_translated_after_the_switch_joins_the_cradle_bridge() {
        // The late-join direction: the switch is declared
        // first, the member interfaces follow — they join
        // the domain and do not take the bridge address.
        let names = HashMap::from([("pci:0000:00:09.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-switch", "params": {"addr": "192.168.2.1/24"}}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": ""
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap();
        let doc = plan.system_config.join("\n");
        assert!(
            doc.contains("- if-name: eth1\n  bridge: br1\n  ebpf:\n    enabled: false"),
            "{doc}"
        );
        assert!(doc.contains("bridge:\n- name: br1"), "{doc}");
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line == "ip address add 192.168.2.1/24 dev eth1"),
            "{:?}",
            plan.host_commands
        );
        assert!(
            plan.host_commands
                .iter()
                .any(|line| line == "ip address add 192.168.2.1/24 dev br1"),
            "{:?}",
            plan.host_commands
        );
    }

    #[test]
    fn switch_on_the_cradle_plane_with_frr_keeps_the_counted_vpp_form() {
        // Cradle requires the zebra-rs control plane: with
        // FRR there is no zebra document to declare the
        // domain in, so the switch keeps the legacy
        // treatment (its VPP lines are counted, not
        // generated) and no bridge is created by host
        // commands either.
        let names = HashMap::from([("pci:0000:00:09.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-switch", "params": {"addr": "192.168.2.1/24"}}),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Cradle)
            .unwrap();
        assert!(plan.system_config.is_empty(), "{:?}", plan.system_config);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("requires the zebra-rs control plane")),
            "{:?}",
            plan.notes
        );
        assert!(
            !plan
                .host_commands
                .iter()
                .any(|line| line.contains("type bridge")),
            "{:?}",
            plan.host_commands
        );
    }

    #[test]
    fn unencrypted_tunnel_on_cradle_is_refused_fail_closed() {
        // F77: cradle has no routed-tunnel form and the
        // kernel VXLAN hybrid measured fail-open in
        // tranche 35, so the shape is refused by name.
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf"}
            }}),
        ];
        let err = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("fail-closed refusal"), "{err}");
        assert!(
            err.contains("tunnel 1 (encryption-mode none; F77)"),
            "{err}"
        );
        // The kernel plane carries no cradle disclosure.
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("cradle data plane")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn psk_tunnel_on_cradle_is_refused_fail_closed() {
        // F77/F78 family: the PSK tunnel shape is
        // refused on cradle by name; the kernel plane
        // still renders the xfrm form.
        let requests = vec![psk_tunnel()];
        let err = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("tunnel 3 (encryption-mode psk; F77)"), "{err}");
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(
            plan.host_commands
                .iter()
                .any(|line| line.starts_with("ip xfrm state add")),
            "{:?}",
            plan.host_commands
        );
    }

    #[test]
    fn firewall_deny_on_cradle_is_refused_fail_closed() {
        // ED-08/F76: the firewall policy renders into
        // the host nftables table on cradle but is not
        // enforced for eBPF-forwarded traffic — the
        // disclosure says so, with the rule count.
        let names = HashMap::from([
            ("pci:0000:00:08.0".to_string(), "eth0".to_string()),
            ("pci:0000:00:09.0".to_string(), "eth1".to_string()),
        ]);
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "outbound": {"rules": [{
                    "id": "r1", "priority": 0,
                    "classification": {
                        "source": {"ipPort": {"ip": "192.168.1.0/24"}},
                        "destination": {"ipProtoPort": {
                            "ip": "203.0.113.0/24", "ports": "80", "protocols": ["tcp"]
                        }}
                    },
                    "action": {"permit": false}
                }]}
            }}),
        ];
        let err =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap_err()
                .to_string();
        assert!(
            err.contains("firewall deny rule r1 (outbound; F76)"),
            "{err}"
        );
        // The kernel plane carries no cradle disclosure.
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("cradle data plane")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn cradle_nft_forward_rules_key_on_conntrack_ingress_tags() {
        // F76 sub-mechanism (tranche 36): under the fwd
        // VRF the forward hook sees IN=fwd, so a
        // physical-iifname rule never matches. Cradle
        // forward rules key on a conntrack ingress tag
        // set at prerouting (physical iifname there);
        // the kernel plane keeps iifname. Permit-only
        // outbound is the guard-passing shape that
        // renders today; deny rendering shares the path
        // and stays refused until re-verification.
        let names = HashMap::from([
            ("pci:0000:00:08.0".to_string(), "eth0".to_string()),
            ("pci:0000:00:09.0".to_string(), "eth1".to_string()),
        ]);
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "outbound": {"rules": [{
                    "id": "r1", "priority": 0,
                    "classification": {
                        "source": {"ipPort": {"ip": "192.168.1.0/24"}},
                        "destination": {"ipProtoPort": {
                            "ip": "203.0.113.0/24", "ports": "80", "protocols": ["tcp"]
                        }}
                    },
                    "action": {"permit": true}
                }]}
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap();
        let cmds = &plan.host_commands;
        assert!(
            cmds.contains(
                &"nft add chain ip reflexion ingress { type filter hook prerouting priority -150 ; }"
                    .to_string()
            ),
            "{cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|line| line.contains("ingress iifname \"eth1\" ct mark set 4026531841")),
            "{cmds:?}"
        );
        assert!(
            cmds.iter().any(|line| line
                .starts_with("nft add rule ip reflexion forward ct mark 4026531841")
                && line.ends_with("accept")),
            "{cmds:?}"
        );
        assert!(
            !cmds
                .iter()
                .any(|line| line.contains("forward iifname") || line.contains("input iifname")),
            "{cmds:?}"
        );
        // Kernel plane: physical iifname, no tag chain.
        let kernel =
            translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(
            kernel
                .host_commands
                .iter()
                .any(|line| line.contains("forward iifname")),
            "{:?}",
            kernel.host_commands
        );
        assert!(
            !kernel
                .host_commands
                .iter()
                .any(|line| line.contains("ct mark")),
            "{:?}",
            kernel.host_commands
        );
    }

    #[test]
    fn lan_nat_policy_on_cradle_is_refused_fail_closed() {
        // ED-08/F76: cradle's NAT is not used; the 1:1
        // rules render into the host nftables table but
        // are not enforced for eBPF-forwarded traffic,
        // disclosed with the rule count.
        let names = HashMap::from([("pci:0000:00:09.0".to_string(), "eth1".to_string())]);
        let requests = vec![
            lan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "10.0.0.0/24", "action": "100.64.0.0/24"
                    },
                    "destination": {"match": "100.64.1.0/24", "action": "10.0.1.0/24"}
                }]
            }}),
        ];
        let err =
            translate_with_options(&requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
                .unwrap_err()
                .to_string();
        assert!(err.contains("LAN-NAT 1:1 policy (1 rule(s); F76)"), "{err}");
        // The kernel plane still renders the same shape.
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        assert!(
            plan.host_commands
                .iter()
                .any(|line| line.contains("snat to 100.64.0.0/24")),
            "{:?}",
            plan.host_commands
        );
    }

    #[test]
    fn cradle_fail_closed_guard_matrix() {
        // F76-F78 guard (maintainer decision
        // 2026-12-27): every fail-open shape refuses by
        // name on cradle, alone and combined with the
        // masquerade DIA shape; masquerade alone,
        // permit-only firewall, empty shapes, remove
        // verbs and the proven DIA/IPv6/multilink/bridge
        // surfaces pass; other planes are unaffected.
        let names = HashMap::from([
            ("pci:0000:00:08.0".to_string(), "eth0".to_string()),
            ("pci:0000:00:09.0".to_string(), "eth1".to_string()),
        ]);
        let dia = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "fd00:a::1/64",
                "gateway": "203.0.113.1", "gateway6": "fd00:a::2"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": "fd00:50::1/64"
            }}),
        ];
        let cradle = |requests: &[Value]| {
            translate_with_options(requests, &names, ControlPlane::ZebraRs, DataPlane::Cradle)
        };
        // Masquerade alone (wanNatEnabled default) passes
        // with the disclosed-and-watched note.
        let plan = cradle(&dia).unwrap();
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("disclosed-and-watched")),
            "{:?}",
            plan.notes
        );
        // Bridge and multilink proven surfaces pass.
        let mut bridge = dia.clone();
        bridge.push(json!({"entity": "agent", "message": "add-switch",
                   "params": {"addr": "192.168.1.1/24"}}));
        cradle(&bridge).unwrap();
        let mut ml = dia.clone();
        ml.push(json!({"entity": "agent", "message": "add-multilink-policy", "params": {
            "id": "mlp1", "rules": [{
                "id": "mlr1", "priority": 10,
                "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                "apply-on-wan-rx": false, "override-default-route": true,
                "action": {"links": ["label-a"], "fallback": "by-destination", "order": "priority"}
            }]
        }}));
        cradle(&ml).unwrap();
        // Permit-only outbound firewall passes, disclosed.
        let mut permit = dia.clone();
        permit.push(
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1", "outbound": {"rules": [{
                    "id": "r1", "classification": {},
                    "action": {"permit": true}
                }]}
            }}),
        );
        let plan = cradle(&permit).unwrap();
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("not an enforcement claim")),
            "{:?}",
            plan.notes
        );
        // Empty shapes and remove verbs pass (retraction).
        for empty in [
            json!({"entity": "agent", "message": "add-lan-nat-policy",
                   "params": {"nat44-1to1": []}}),
            json!({"entity": "agent", "message": "add-firewall-policy",
                   "params": {"id": "p1", "outbound": {"rules": []}, "inbound": {}}}),
            json!({"entity": "agent", "message": "remove-tunnel",
                   "params": {"tunnel-id": 1}}),
            json!({"entity": "agent", "message": "remove-firewall-policy",
                   "params": {"id": "p1"}}),
            json!({"entity": "agent", "message": "remove-lan-nat-policy",
                   "params": {"id": "p1"}}),
        ] {
            let mut set = dia.clone();
            set.push(empty);
            cradle(&set).unwrap();
        }
        cradle(&[]).unwrap();
        // Each fail-open shape refuses by name, alone and
        // combined with the masquerade DIA shape; the
        // kernel plane accepts the same set.
        let shapes: Vec<(Value, &str)> = vec![
            (
                json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                    "id": "p1", "outbound": {"rules": [{
                        "id": "deny1", "classification": {},
                        "action": {"permit": false}
                    }]}
                }}),
                "firewall deny rule deny1",
            ),
            (
                json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                    "id": "p1", "inbound": {"edgeAccess": {"rules": [{
                        "id": "in1", "classification": {},
                        "action": {"permit": true}
                    }]}}
                }}),
                "firewall inbound rule in1",
            ),
            (
                json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                    "id": "p1", "inbound": {"portForward": {"rules": [{
                        "id": "pf1", "classification": {}, "action": {}
                    }]}}
                }}),
                "LAN-NAT port-forward rule pf1",
            ),
            (
                json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                    "id": "p1", "inbound": {"nat1to1": {"rules": [{
                        "id": "nat1", "classification": {}, "action": {}
                    }]}}
                }}),
                "LAN-NAT 1:1 rule nat1",
            ),
            (
                json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                    "nat44-1to1": [{"source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "192.168.1.10/32", "action": "203.0.113.10/32"
                    }}]
                }}),
                "LAN-NAT 1:1 policy (1 rule(s); F76)",
            ),
            (
                json!({"entity": "agent", "message": "add-tunnel", "params": {
                    "tunnel-id": 7, "encryption-mode": "none",
                    "src": "203.0.113.2", "dst": "198.51.100.2",
                    "loopback-iface": {"addr": "10.100.0.2/31",
                        "mac": "02:00:27:fd:00:02", "mtu": 1500, "routing": "ospf"}
                }}),
                "tunnel 7 (encryption-mode none; F77)",
            ),
            (
                json!({"entity": "agent", "message": "modify-tunnel", "params": {
                    "tunnel-id": 8, "encryption-mode": "ikev2",
                    "src": "203.0.113.2", "dst": "198.51.100.2",
                    "ikev2": {"psk": "not-a-real-secret"},
                    "loopback-iface": {"addr": "10.100.0.4/31",
                        "mac": "02:00:27:fd:00:04", "mtu": 1500, "routing": "ospf"}
                }}),
                "IKEv2 tunnel 8",
            ),
        ];
        for (shape, needle) in shapes {
            let mut set = dia.clone();
            set.push(shape);
            let err = cradle(&set).unwrap_err().to_string();
            assert!(err.contains("fail-closed refusal"), "{err}");
            assert!(err.contains(needle), "{err} lacks {needle}");
            assert!(
                !err.contains("not-a-real-secret"),
                "guard error must not carry secrets: {err}"
            );
        }
        // Combined shapes are all named in one refusal.
        let mut set = dia.clone();
        set.push(
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1", "outbound": {"rules": [{
                    "id": "deny1", "classification": {}, "action": {"permit": "false"}
                }]}
            }}),
        );
        set.push(
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 9, "encryption-mode": "psk",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.6/31",
                    "mac": "02:00:27:fd:00:06", "mtu": 1500, "routing": "ospf"}
            }}),
        );
        let err = cradle(&set).unwrap_err().to_string();
        assert!(err.contains("firewall deny rule deny1"), "{err}");
        assert!(err.contains("tunnel 9 (encryption-mode psk; F77)"), "{err}");
    }

    #[test]
    fn multilink_tunnel_link_renders_on_the_kernel_plane() {
        // The kernel form of the tunnel link line: the
        // steering target's link record names the
        // kernel tunnel device and the peer (the probe
        // target), the same content as the VPP line.
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf",
                    "multilink": {"labels": ["to-hq"]}}
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert_eq!(
            plan.vpp_api,
            vec!["multilink link add tunnel-1 labels to-hq via 10.100.0.3 if fwvx1",]
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("no kernel data-plane equivalent")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn translates_a_multilink_rule() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp1",
                "rules": [{
                    "id": "mlr1", "priority": 10,
                    "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": false, "override-default-route": true,
                    "action": {"links": ["label-a", "label-b"], "fallback": "by-destination", "order": "priority"}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "acl ml-mlr1 permit src any sport any dst 10.50.0.0/16 proto any dport any",
                "multilink policy rule mlr1 priority 10 acl ml-mlr1 fallback by-destination order priority attach lan-rx override-default-route true class default groups priority:label-a,label-b requirements -",
            ]
        );
    }

    #[test]
    fn translates_a_multilink_rule_with_groups() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-multilink-policy", "params": {
                "id": "mlp2",
                "rules": [{
                    "id": "mlr2", "priority": 5,
                    "classification": {"prefix": {"ip": "10.60.0.0/16", "ports": "", "protocols": []}},
                    "apply-on-wan-rx": true, "override-default-route": false,
                    "action": {"links": [
                        {"pathlabels": ["green", "blue"], "order": "load-balance"},
                        {"pathlabels": ["blue"], "order": "priority"},
                        {"pathlabels": ["backup"], "order": "link-quality"}
                    ], "fallback": "drop", "order": "load-balance"}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "acl ml-mlr2 permit src any sport any dst 10.60.0.0/16 proto any dport any",
                "multilink policy rule mlr2 priority 5 acl ml-mlr2 fallback drop order load-balancing attach wan-rx override-default-route false class default groups load-balancing:green,blue;priority:blue;link-quality:backup requirements -",
            ]
        );
    }

    #[test]
    fn removes_a_multilink_policy() {
        let requests = vec![
            json!({"entity": "agent", "message": "remove-multilink-policy", "params": {
                "id": "mlp2",
                "rules": [{
                    "id": "mlr2", "priority": 5,
                    "classification": {"prefix": {"ip": "10.60.0.0/16", "ports": "", "protocols": []}},
                    "action": {"links": [{"pathlabels": ["green"], "order": "priority"}],
                        "fallback": "by-destination", "order": "priority"}
                }, {
                    "id": "mlr3", "priority": 6,
                    "classification": {"application": {"name": "zoom"}},
                    "action": {"links": [], "fallback": "by-destination", "order": "priority"}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec!["multilink policy del rule mlr2 acl ml-mlr2"]
        );
        assert_eq!(
            plan.notes,
            vec![
                "remove-multilink-policy rule mlr3: application-classified rules are not expanded into the ABF plan — the identification machinery classifies and marks this traffic for QoS (ED-11, design 12.6), but expanding trafficId/trafficTags references into rules is not implemented"
            ]
        );
    }

    #[test]
    fn translates_multilink_link_lines_for_interfaces() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/24", "addr6": "",
                "gateway": "203.0.113.1",
                "multilink": {"labels": ["isp-a", "isp-b"]}
            }}),
            json!({"entity": "agent", "message": "remove-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "addr": "203.0.113.2/24", "addr6": ""
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "multilink link add pci:0000:00:08.0 labels isp-a,isp-b via 203.0.113.1 if GigabitEthernet0/8/0",
                "multilink link del pci:0000:00:08.0",
            ]
        );
    }

    #[test]
    fn translates_multilink_link_lines_for_tunnels() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf",
                    "multilink": {"labels": ["to-hq"]}}
            }}),
            json!({"entity": "agent", "message": "remove-tunnel", "params": {"tunnel-id": 1}}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api,
            vec![
                "multilink link add tunnel-1 labels to-hq via 10.100.0.3 if loop0",
                "multilink link del tunnel-1",
            ]
        );
    }

    #[test]
    fn translates_a_switch_bridge() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.2.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-switch", "params": {"addr": "192.168.2.1/24"}}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "set interface ip address GigabitEthernet0/9/0 192.168.2.1/24",
                "set interface mtu packet 1500 GigabitEthernet0/9/0",
                "set interface state GigabitEthernet0/9/0 up",
                "lcp create GigabitEthernet0/9/0 host-if vpp0",
                "set interface ip address GigabitEthernet0/8/0 192.168.2.1/24",
                "set interface mtu packet 1500 GigabitEthernet0/8/0",
                "set interface state GigabitEthernet0/8/0 up",
                "lcp create GigabitEthernet0/8/0 host-if vpp1",
                "create loopback interface instance 0",
                "set interface ip address loop0 192.168.2.1/24",
                "set interface mtu packet 1500 loop0",
                "set interface l2 learn loop0 disable",
                "set interface state loop0 up",
                "lcp create loop0 host-if vpp2",
                "set interface l2 bridge loop0 1 bvi",
                "set interface ip address del GigabitEthernet0/9/0 192.168.2.1/24",
                "set interface l2 bridge GigabitEthernet0/9/0 1",
                "set interface ip address del GigabitEthernet0/8/0 192.168.2.1/24",
                "set interface l2 bridge GigabitEthernet0/8/0 1",
            ]
        );
    }

    #[test]
    fn translates_dhcp_and_vrrp() {
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-dhcp-config", "params": {
                "interface": "pci:0000:00:09.0",
                "range_start": "192.168.1.100", "range_end": "192.168.1.200",
                "dns": ["192.168.1.1", "8.8.8.8"],
                "options": [{"option": "domain-name", "value": "\"example.local\""}],
                "mac_assign": [{"host": "printer", "mac": "aa:bb:cc:dd:ee:ff", "ipv4": "192.168.1.50"}],
                "defaultLeaseTime": 3600
            }}),
            json!({"entity": "agent", "message": "add-vrrp-group", "params": {
                "devId": "pci:0000:00:08.0", "virtualRouterId": 51,
                "virtualIp": "203.0.113.1", "priority": 110, "interval": 100,
                "preemption": true, "acceptMode": false
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.host_config,
            vec![
                "# dhcp server for vpp0 (pci:0000:00:09.0)",
                "subnet 192.168.1.0 netmask 255.255.255.0 {",
                " range 192.168.1.100 192.168.1.200;",
                " option domain-name-servers 192.168.1.1, 8.8.8.8;",
                " option domain-name \"example.local\";",
                " default-lease-time 3600;",
                "}",
                "host printer {",
                " hardware ethernet aa:bb:cc:dd:ee:ff;",
                " fixed-address 192.168.1.50;",
                "}",
            ]
        );
        assert_eq!(
            plan.vpp_api,
            vec![
                "vrrp vr add interface GigabitEthernet0/8/0 vr-id 51 priority 110 interval 100 virtual-ip 203.0.113.1 preempt true accept false",
                "nat44 output-interface GigabitEthernet0/8/0",
                "nat44 interface address GigabitEthernet0/8/0",
                "local-control GigabitEthernet0/8/0",
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
    }

    #[test]
    fn translates_an_lte_interface_as_kernel_owned() {
        // AG-08: an LTE device is configured as a plain
        // kernel interface — host `ip` commands on every
        // data plane, nothing in the VPP sections.
        let names = HashMap::from([("usb:1-2".to_string(), "wwan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "usb:1-2", "deviceType": "lte", "type": "WAN",
                "dhcp": "no", "addr": "10.10.0.2/24", "addr6": "fd00::2/64"
            }}),
        ];
        let plan = translate(&requests, &names).unwrap();
        assert_eq!(
            plan.host_commands,
            vec![
                "ip address add 10.10.0.2/24 dev wwan0",
                "ip address add fd00::2/64 dev wwan0",
                "ip link set dev wwan0 mtu 1500",
                "ip link set dev wwan0 up",
            ]
        );
        assert!(plan.vpp_cli.is_empty());
        assert!(plan.vpp_api.is_empty());
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("deviceType lte is kernel-owned")
                && note.contains("delegated to the kernel by design")));
        assert!(!plan.notes.iter().any(|note| note.contains("later slice")));
    }

    #[test]
    fn translates_a_wifi_interface_on_the_kernel_plane_without_duplication() {
        // On a kernel-family data plane the finish pass
        // addresses registered interfaces from the table;
        // a kernel-owned interface must not be addressed
        // twice (its lines are emitted by the add itself).
        let names = HashMap::from([("pci:0000:00:0a.0".to_string(), "wlan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:0a.0", "deviceType": "wifi", "type": "LAN",
                "dhcp": "no", "addr": "192.168.9.1/24", "addr6": ""
            }}),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        let lines: Vec<&String> = plan
            .host_commands
            .iter()
            .filter(|line| line.contains("wlan0"))
            .collect();
        assert_eq!(
            lines,
            vec![
                &"ip address add 192.168.9.1/24 dev wlan0".to_string(),
                &"ip link set dev wlan0 mtu 1500".to_string(),
                &"ip link set dev wlan0 up".to_string(),
            ]
        );
    }

    #[test]
    fn translates_a_dhcp_lte_interface_as_link_up_only() {
        let names = HashMap::from([("usb:1-2".to_string(), "wwan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "usb:1-2", "deviceType": "lte", "type": "WAN",
                "dhcp": "yes", "addr": "", "addr6": ""
            }}),
        ];
        let plan = translate(&requests, &names).unwrap();
        assert_eq!(
            plan.host_commands,
            vec!["ip link set dev wwan0 mtu 1500", "ip link set dev wwan0 up"]
        );
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("DHCP interface; IPv4 address is acquired on wwan0 itself")));
    }

    #[test]
    fn removes_a_kernel_owned_interface_in_the_same_set() {
        let names = HashMap::from([("usb:1-2".to_string(), "wwan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "usb:1-2", "deviceType": "lte", "type": "WAN",
                "dhcp": "no", "addr": "10.10.0.2/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "remove-interface", "params": {
                "dev_id": "usb:1-2", "addr": "10.10.0.2/24", "addr6": ""
            }}),
        ];
        let plan = translate(&requests, &names).unwrap();
        assert_eq!(
            plan.host_commands,
            vec![
                "ip address add 10.10.0.2/24 dev wwan0",
                "ip link set dev wwan0 mtu 1500",
                "ip link set dev wwan0 up",
                "ip address del 10.10.0.2/24 dev wwan0",
                "ip link set dev wwan0 down",
            ]
        );
        assert!(plan.vpp_cli.is_empty());
    }

    #[test]
    fn translates_a_wifi_configuration_to_an_nm_ap_connection() {
        // AG-11: a fork-model WiFi configuration
        // designates NetworkManager bring-up — one AP
        // connection owning radio and addressing, no host
        // `ip` commands for the device.
        let names = HashMap::from([("pci:0000:00:0a.0".to_string(), "wlan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:0a.0", "deviceType": "wifi", "type": "LAN",
                "dhcp": "no", "addr": "192.168.9.1/24", "addr6": "",
                "configuration": {
                    "5GHz": {"enable": true, "ssid": "site-lan", "password": "correct horse",
                             "operationMode": "ac", "channel": "36", "bandwidth": "20",
                             "securityMode": "wpa2-psk", "hideSsid": false,
                             "encryption": "aes-ccmp", "region": "JP"},
                    "2.4GHz": {"enable": false}
                }
            }}),
        ];
        let plan = translate(&requests, &names).unwrap();
        assert!(plan.host_commands.is_empty(), "{:?}", plan.host_commands);
        assert_eq!(plan.nm_connections.len(), 1);
        let conn = &plan.nm_connections[0];
        assert_eq!(conn.name, "reflexion-pci-0000-00-0a-0-wifi");
        assert_eq!(conn.ifname, "wlan0");
        let props: Vec<(&str, &str, bool)> = conn
            .properties
            .iter()
            .map(|p| (p.key.as_str(), p.value.as_str(), p.secret))
            .collect();
        assert!(props.contains(&("802-11-wireless.mode", "ap", false)));
        assert!(props.contains(&("802-11-wireless.ssid", "site-lan", false)));
        assert!(props.contains(&("802-11-wireless.band", "a", false)));
        assert!(props.contains(&("802-11-wireless.channel", "36", false)));
        assert!(props.contains(&("802-11-wireless-security.key-mgmt", "wpa-psk", false)));
        assert!(props.contains(&("802-11-wireless-security.proto", "rsn", false)));
        assert!(props.contains(&("802-11-wireless-security.psk", "correct horse", true)));
        assert!(props.contains(&("ipv4.method", "manual", false)));
        assert!(props.contains(&("ipv4.addresses", "192.168.9.1/24", false)));
        assert!(props.contains(&("ipv6.method", "disabled", false)));
        // Counted degradations are noted, never silent,
        // and the secret is in no note.
        assert!(plan.notes.iter().any(|note| note.contains("region JP")));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("operationMode ac")));
        assert!(!plan.notes.iter().any(|note| note.contains("correct horse")));
    }

    #[test]
    fn wifi_dual_band_and_short_password_are_refused() {
        let names = HashMap::from([("pci:0000:00:0a.0".to_string(), "wlan0".to_string())]);
        let dual = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:0a.0", "deviceType": "wifi", "type": "LAN",
                "dhcp": "no", "addr": "192.168.9.1/24", "addr6": "",
                "configuration": {
                    "5GHz": {"enable": true, "ssid": "a", "securityMode": "open"},
                    "2.4GHz": {"enable": true, "ssid": "b", "securityMode": "open"}
                }
            }}),
        ];
        let err = translate(&dual, &names).unwrap_err();
        assert!(format!("{err}").contains("both bands"), "{err}");
        let short = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:0a.0", "deviceType": "wifi", "type": "LAN",
                "dhcp": "no", "addr": "192.168.9.1/24", "addr6": "",
                "configuration": {
                    "2.4GHz": {"enable": true, "ssid": "a", "password": "short",
                               "securityMode": "wpa2-psk", "channel": "6"}
                }
            }}),
        ];
        let err = translate(&short, &names).unwrap_err();
        assert!(format!("{err}").contains("shorter than 8"), "{err}");
        assert!(!format!("{err}").contains("short\""), "{err}");
    }

    #[test]
    fn disabled_wifi_configuration_desires_no_connection() {
        let names = HashMap::from([("pci:0000:00:0a.0".to_string(), "wlan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:0a.0", "deviceType": "wifi", "type": "LAN",
                "dhcp": "no", "addr": "192.168.9.1/24", "addr6": "",
                "configuration": {"5GHz": {"enable": false}, "2.4GHz": {"enable": false}}
            }}),
        ];
        let plan = translate(&requests, &names).unwrap();
        assert!(plan.nm_connections.is_empty());
        assert!(plan.host_commands.is_empty(), "{:?}", plan.host_commands);
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("configuration is disabled")));
    }

    #[test]
    fn translates_an_lte_configuration_and_add_lte_to_a_gsm_connection() {
        // AG-11: the interface configuration and the
        // add-lte verb describe one bearer; the verb
        // upserts over the interface form.
        let names = HashMap::from([("usb:1-2".to_string(), "wwan0".to_string())]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "usb:1-2", "deviceType": "lte", "type": "WAN",
                "dhcp": "yes", "addr": "", "addr6": "", "metric": 50,
                "configuration": {"enable": true, "apn": "internet.example",
                                  "auth": "CHAP", "user": "u1",
                                  "password": "p1-secret", "pin": "1234"}
            }}),
            json!({"entity": "agent", "message": "add-lte", "params": {
                "dev_id": "usb:1-2", "enable": true, "apn": "internet.example",
                "auth": "CHAP", "user": "u1", "password": "p1-secret",
                "pin": "1234", "metric": "50"
            }}),
        ];
        let plan = translate(&requests, &names).unwrap();
        assert!(plan.host_commands.is_empty(), "{:?}", plan.host_commands);
        assert_eq!(plan.nm_connections.len(), 1);
        let conn = &plan.nm_connections[0];
        assert_eq!(conn.name, "reflexion-usb-1-2-gsm");
        let props: Vec<(&str, &str, bool)> = conn
            .properties
            .iter()
            .map(|p| (p.key.as_str(), p.value.as_str(), p.secret))
            .collect();
        assert!(props.contains(&("gsm.apn", "internet.example", false)));
        assert!(props.contains(&("gsm.username", "u1", false)));
        assert!(props.contains(&("gsm.password", "p1-secret", true)));
        assert!(props.contains(&("gsm.pin", "1234", true)));
        assert!(props.contains(&("ppp.refuse-chap", "no", false)));
        assert!(props.contains(&("ppp.refuse-pap", "yes", false)));
        assert!(props.contains(&("ipv4.method", "auto", false)));
        assert!(props.contains(&("ipv4.route-metric", "50", false)));
        assert!(!plan.notes.iter().any(|note| note.contains("p1-secret")));
    }

    #[test]
    fn remove_lte_and_remove_interface_drop_the_nm_connection() {
        let names = HashMap::from([("usb:1-2".to_string(), "wwan0".to_string())]);
        let add = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "usb:1-2", "deviceType": "lte", "type": "WAN",
            "dhcp": "yes", "addr": "", "addr6": "",
            "configuration": {"enable": true, "apn": "internet.example"}
        }});
        let plan = translate(
            &[
                add.clone(),
                json!({"entity": "agent", "message": "remove-lte", "params": {
                    "dev_id": "usb:1-2"
                }}),
            ],
            &names,
        )
        .unwrap();
        assert!(plan.nm_connections.is_empty());
        let plan = translate(
            &[
                add,
                json!({"entity": "agent", "message": "remove-interface", "params": {
                    "dev_id": "usb:1-2", "addr": "", "addr6": ""
                }}),
            ],
            &names,
        )
        .unwrap();
        assert!(plan.nm_connections.is_empty());
        assert!(plan.host_commands.is_empty(), "{:?}", plan.host_commands);
    }

    #[test]
    fn answers_add_lte_with_the_kernel_delegation_policy() {
        // AG-08: the verb is answered with the policy
        // itself — not a fake success, not a promise of
        // modem configuration by the applier.
        let requests = vec![json!({"entity": "agent", "message": "add-lte", "params": {
            "dev_id": "usb:1-2", "primarySlot": 1, "metric": 10
        }})];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.notes,
            vec![
                "add-lte usb:1-2: modem control is delegated to the kernel by design; no modem configuration is performed (the device is configured as a plain kernel interface by add-interface)"
            ]
        );
        assert!(plan.host_commands.is_empty());
        assert!(plan.vpp_cli.is_empty());
    }

    #[test]
    fn keeps_the_standing_note_for_other_linux_owned_types() {
        // AG-08 covers LTE/WiFi only; the other non-DPDK
        // types keep the standing note.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "vlan.100", "deviceType": "vlan", "type": "LAN",
                "dhcp": "no", "addr": "192.168.100.1/24", "addr6": ""
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            plan.notes
                .iter()
                .any(|note| note
                    .contains("deviceType vlan is Linux-owned; deferred to a later slice"))
        );
        assert!(plan.host_commands.is_empty());
    }

    #[test]
    fn kernel_dataplane_addresses_interfaces_on_the_host() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.20.0.0/16", "via": "203.0.113.1"
            }}),
        ];
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        assert_eq!(plan.dataplane, DataPlane::Kernel);
        assert!(plan.vpp_cli.is_empty());
        assert!(plan.vpp_api.is_empty());
        // The interface address is applied on the host
        // interface itself, under its resolved name.
        assert!(plan
            .host_commands
            .contains(&"ip address add 203.0.113.2/30 dev GigabitEthernet0/8/0".to_string()));
        assert!(plan
            .host_commands
            .contains(&"ip link set dev GigabitEthernet0/8/0 up".to_string()));
        assert!(plan.host_config.is_empty());
        // The VPP lines that were not generated are
        // reported, not silently dropped.
        assert!(plan
            .notes
            .iter()
            .any(|note| note.starts_with("dataplane kernel:")));
        // Routing configuration is unaffected.
        assert!(plan
            .routing_yaml
            .iter()
            .any(|line| line.contains("10.20.0.0/16")));
        assert!(plan.system_config.is_empty());
    }

    #[test]
    fn cradle_dataplane_enables_the_ebpf_engine() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
        ];
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap();
        assert_eq!(plan.dataplane, DataPlane::Cradle);
        assert_eq!(
            plan.system_config,
            vec![
                "system:",
                "  ebpf:",
                "    enabled: true",
                "vrf:",
                "- name: fwd",
                "interface:",
                "- if-name: GigabitEthernet0/8/0",
                "  vrf: fwd",
                "  ebpf:",
                "    enabled: true",
            ]
        );
        assert!(plan.vpp_cli.is_empty());
    }

    #[test]
    fn empty_cradle_shape_renders_no_forwarding_vrf() {
        // Tranche 29: cand-off retracted every port
        // but the fwd VRF (table 1, unreachable
        // default) stayed, because the vrf section
        // rendered unconditionally. An empty shape
        // must not declare it.
        let plan = translate_with_options(&[], &names(), ControlPlane::ZebraRs, DataPlane::Cradle)
            .unwrap();
        assert!(
            !plan.system_config.iter().any(|line| line.trim() == "vrf:"),
            "{:?}",
            plan.system_config
        );
        // F71: the routing half must not reference the
        // undeclared VRF either — patch 204 gated only
        // the declaration, so the empty shape still
        // rendered `router/static/vrf[name=fwd]` and
        // the retract apply asserted a VRF it had just
        // withdrawn.
        assert!(
            !plan.routing_yaml.iter().any(|line| line.trim() == "vrf:"),
            "{:?}",
            plan.routing_yaml
        );
        assert!(plan.routing_yaml.is_empty(), "{:?}", plan.routing_yaml);
    }

    #[test]
    fn routing_only_cradle_shape_declares_and_references_the_forwarding_vrf() {
        // F71: routing state with no port or switch is
        // still a forwarding-VRF consumer: the nested
        // references render, so the top-level
        // declaration must render with them (the old
        // port/switch gate left them naming an
        // undeclared VRF). A static route, an operator
        // default (drained into the candidates, so the
        // predicate must read those too) and BGP each
        // carry the shape alone.
        for requests in [
            vec![
                json!({"entity": "agent", "message": "add-route", "params": {
                    "addr": "10.20.0.0/16", "via": "203.0.113.1"
                }}),
            ],
            vec![
                json!({"entity": "agent", "message": "add-route", "params": {
                    "addr": "0.0.0.0/0", "via": "203.0.113.1"
                }}),
            ],
            vec![
                json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                    "localAsn": 65001, "neighbors": []
                }}),
            ],
        ] {
            let plan = translate_with_options(
                &requests,
                &names(),
                ControlPlane::ZebraRs,
                DataPlane::Cradle,
            )
            .unwrap();
            assert!(
                crate::defaultroute::declares_forwarding_vrf(
                    plan.system_config.iter().map(String::as_str)
                ),
                "declaration missing: {:?}",
                plan.system_config
            );
            assert!(
                crate::defaultroute::has_nested_vrf_reference(&plan.routing_yaml),
                "nested reference missing: {:?}",
                plan.routing_yaml
            );
        }
    }

    #[test]
    fn cradle_dataplane_requires_the_zebrars_plane() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Cradle)
                .unwrap();
        assert!(plan.system_config.is_empty());
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("requires the zebra-rs control plane")));
    }

    #[test]
    fn af_xdp_dataplane_translates_like_dpdk() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
        ];
        let dpdk =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::VppDpdk)
                .unwrap();
        let xdp =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::VppAfXdp)
                .unwrap();
        assert_eq!(dpdk.vpp_cli, xdp.vpp_cli);
        assert!(!xdp.vpp_cli.is_empty());
        assert!(xdp
            .notes
            .iter()
            .any(|note| note.starts_with("dataplane vpp-af-xdp:")));
    }

    #[test]
    fn dataplane_spellings_round_trip_and_classify() {
        for (spelling, plane, uses_vpp) in [
            ("kernel", DataPlane::Kernel, false),
            ("cradle", DataPlane::Cradle, false),
            ("vpp-af-xdp", DataPlane::VppAfXdp, true),
            ("vpp-dpdk", DataPlane::VppDpdk, true),
            ("vpp-dpdk-afpacket-wan", DataPlane::VppDpdkAfPacketWan, true),
        ] {
            assert_eq!(DataPlane::parse(spelling), Some(plane), "{spelling}");
            assert_eq!(plane.as_str(), spelling);
            assert_eq!(plane.uses_vpp(), uses_vpp, "{spelling}");
        }
        assert_eq!(DataPlane::parse("vpp-dpdk-af-packet-wan"), None);
        assert_eq!(DataPlane::parse("afpacket-wan"), None);
        assert_eq!(DataPlane::default(), DataPlane::VppDpdk);
    }

    #[test]
    fn af_packet_wan_dataplane_translates_like_dpdk_without_qos() {
        // ED-18a step 3: without a QoS policy the plan
        // body is vpp-dpdk's; the note states the HTB
        // rendering the variant performs for policies
        // bound to the af-packet WAN interfaces.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
        ];
        let dpdk =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::VppDpdk)
                .unwrap();
        let hybrid = translate_with_options(
            &requests,
            &names(),
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
        )
        .unwrap();
        assert_eq!(hybrid.dataplane, DataPlane::VppDpdkAfPacketWan);
        assert_eq!(dpdk.vpp_cli, hybrid.vpp_cli);
        assert_eq!(dpdk.host_commands, hybrid.host_commands);
        assert!(hybrid
            .notes
            .iter()
            .any(|note| note.starts_with("dataplane vpp-dpdk-afpacket-wan:")
                && note.contains("tc HTB egress scheduling renders")));
        // ED-18a step 2: the plan carries the typed
        // physical-interface records the real target's
        // pre-flight cross-checks the WAN list against.
        assert_eq!(
            hybrid.physical_interfaces,
            vec![PlanInterface {
                dev_id: "pci:0000:00:08.0".to_string(),
                iface_type: "WAN".to_string(),
                resolved_name: names()["pci:0000:00:08.0"].clone(),
                kernel_owned: false,
            }]
        );
    }

    #[test]
    fn vxlan_config_supplies_the_default_tunnel_port() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-vxlan-config", "params": {"port": 4790}}),
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 2, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf"}
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan.vpp_cli.contains(
            &"create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 dst_port 4790 vni 2".to_string()
        ));
    }

    #[test]
    fn tunnel_endpoint_identity_mappings_ride_nat_wans() {
        // F24: inbound VXLAN to the WAN address is
        // dropped by NAT44 out2in (`no translation`)
        // before decap unless an identity mapping
        // covers the tunnel's local UDP port — the
        // original programs one for the org VXLAN port
        // on every WAN. Org port and per-tunnel
        // dstPort both appear, deduplicated, on NAT
        // WANs only.
        let wan = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
        }});
        let tunnel = |id: u64, dst_port: Option<u64>| {
            let mut params = json!({
                "tunnel-id": id, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf"}
            });
            if let Some(port) = dst_port {
                params["dstPort"] = json!(port);
            }
            json!({"entity": "agent", "message": "add-tunnel", "params": params})
        };
        let requests = vec![
            json!({"entity": "agent", "message": "add-vxlan-config", "params": {"port": 4790}}),
            wan.clone(),
            tunnel(1, None),
            tunnel(2, Some(4791)),
        ];
        let plan = translate(&requests, &names()).unwrap();
        let identity: Vec<&String> = plan
            .vpp_api
            .iter()
            .filter(|line| line.starts_with("nat44 identity-mapping"))
            .collect();
        assert_eq!(
            identity,
            vec![
                "nat44 identity-mapping GigabitEthernet0/8/0 udp 4790",
                "nat44 identity-mapping GigabitEthernet0/8/0 udp 4791",
                // F46: the WAN address itself.
                "nat44 identity-mapping address 203.0.113.2",
            ]
        );
        // No NAT on the WAN: no out2in feature, no
        // identity mapping needed or emitted.
        let mut no_nat_wan = wan;
        no_nat_wan["params"]["wanNatEnabled"] = json!(false);
        let requests = vec![no_nat_wan, tunnel(1, None)];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("nat44 identity-mapping")),
            "{:?}",
            plan.vpp_api
        );
    }

    #[test]
    fn nat_wan_gets_local_control_delivery_lines() {
        // F46: a NAT WAN carries both halves of local
        // control-plane delivery -- the local-control
        // bypass for protocols NAT44 cannot translate
        // (OSPF) and the WAN-address identity mapping
        // for TCP/UDP/ICMP (BGP/IKE/BFD). Without NAT
        // neither is emitted; a DHCP WAN (no static
        // address at render time) gets the bypass and
        // a named note instead of the identity; the
        // kernel plane needs neither.
        let plan = translate(&[lan_interface(), wan_interface()], &names()).unwrap();
        assert!(
            plan.vpp_api
                .contains(&"local-control GigabitEthernet0/8/0".to_string()),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.vpp_api
                .contains(&"nat44 identity-mapping address 203.0.113.2".to_string()),
            "{:?}",
            plan.vpp_api
        );

        let mut no_nat_wan = wan_interface();
        no_nat_wan["params"]["wanNatEnabled"] = json!(false);
        let plan = translate(&[lan_interface(), no_nat_wan], &names()).unwrap();
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("local-control")
                    || line.starts_with("nat44 identity-mapping")),
            "{:?}",
            plan.vpp_api
        );

        let dhcp_wan = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "yes", "addr": "", "addr6": ""
        }});
        let plan = translate(&[lan_interface(), dhcp_wan], &names()).unwrap();
        assert!(
            plan.vpp_api
                .contains(&"local-control GigabitEthernet0/8/0".to_string()),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("nat44 identity-mapping address")),
            "{:?}",
            plan.vpp_api
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("F46") && note.contains("DHCP")),
            "{:?}",
            plan.notes
        );

        let plan = translate_with_options(
            &[lan_interface(), wan_interface()],
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            !plan
                .vpp_api
                .iter()
                .any(|line| line.starts_with("local-control")),
            "{:?}",
            plan.vpp_api
        );
    }

    #[test]
    fn kernel_dataplane_builds_a_psk_tunnel_with_xfrm() {
        let plan = translate_with_options(
            &[psk_tunnel()],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan.vpp_cli.is_empty());
        let cmds = &plan.host_commands;
        // Outbound state from the remote SA, inbound from
        // the local SA.
        assert!(cmds.contains(&"ip xfrm state add src 203.0.113.2 dst 198.51.100.2 proto esp spi 2010 mode tunnel enc 'cbc(aes)' 0x2010aa794f574265564551694d653768 auth 'hmac(sha1)' 0x2010ff4b55523947594d6d3547666b45764e6a58".to_string()));
        assert!(cmds.contains(&"ip xfrm state add src 198.51.100.2 dst 203.0.113.2 proto esp spi 1020 mode tunnel enc 'cbc(aes)' 0x1020aa794f574265564551694d653768 auth 'hmac(sha1)' 0x1020ff4b55523947594d6d3547666b45764e6a58".to_string()));
        assert!(cmds.contains(&"ip xfrm policy add src 203.0.113.2 dst 198.51.100.2 proto gre dir out tmpl src 203.0.113.2 dst 198.51.100.2 proto esp mode tunnel".to_string()));
        assert!(cmds.contains(
            &"ip tunnel add fwg3 mode gre local 203.0.113.2 remote 198.51.100.2 ttl 255"
                .to_string()
        ));
        assert!(cmds.contains(&"ip address add 10.100.0.7/31 dev fwg3".to_string()));
        // OSPF runs on the GRE device.
        assert!(plan
            .routing_yaml
            .iter()
            .any(|line| line.contains("if-name: fwg3")));
    }

    #[test]
    fn kernel_dataplane_builds_an_unencrypted_tunnel_on_vxlan() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "203.0.113.2", "dst": "198.51.100.2",
                "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                    "mtu": 1500, "routing": "ospf"}
            }}),
        ];
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan.host_commands.contains(
            &"ip link add fwvx1 type vxlan id 1 local 203.0.113.2 remote 198.51.100.2 dstport 4789"
                .to_string()
        ));
        assert!(plan
            .host_commands
            .contains(&"ip address add 10.100.0.2/31 dev fwvx1".to_string()));
    }

    #[test]
    fn kernel_dataplane_removes_a_tunnel() {
        let requests = vec![
            psk_tunnel(),
            json!({"entity": "agent", "message": "remove-tunnel", "params": {"tunnel-id": 3}}),
        ];
        let plan = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan.host_commands.contains(&"ip link del fwg3".to_string()));
        assert!(plan.host_commands.contains(
            &"ip xfrm state delete src 203.0.113.2 dst 198.51.100.2 proto esp spi 2010".to_string()
        ));
        assert!(plan.host_commands.contains(
            &"ip xfrm policy delete src 198.51.100.2 dst 203.0.113.2 proto gre dir in".to_string()
        ));
    }

    #[test]
    fn kernel_dataplane_translates_lan_nat_to_nftables() {
        let requests = vec![
            lan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "10.0.0.0/24", "action": "100.64.0.0/24"
                    },
                    "destination": {"match": "100.64.1.0/24", "action": "10.0.1.0/24"}
                }]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan.vpp_api.is_empty());
        let cmds = &plan.host_commands;
        assert!(cmds.contains(&"nft add table ip reflexion".to_string()));
        // F30: the canonical rule (source.interface is
        // the LAN ingress, destination is the forward
        // DNAT pair) renders the forward DNAT on the
        // ingress interface, the SNAT keyed on the
        // translated destination, and the derived return
        // pair pinned to the destination action. No
        // postrouting oifname anywhere: the old rendering
        // bound the SNAT to the LAN egress, where it
        // never matched.
        assert!(cmds.contains(&"nft add rule ip reflexion prerouting iifname \"GigabitEthernet0/9/0\" ip saddr 10.0.0.0/24 ip daddr 100.64.1.0/24 dnat to 10.0.1.0/24".to_string()), "{cmds:?}");
        assert!(cmds.contains(&"nft add rule ip reflexion postrouting ip saddr 10.0.0.0/24 ip daddr 10.0.1.0/24 snat to 100.64.0.0/24".to_string()), "{cmds:?}");
        assert!(cmds.contains(&"nft add rule ip reflexion prerouting ip saddr 10.0.1.0/24 ip daddr 100.64.0.0/24 dnat to 10.0.0.0/24".to_string()), "{cmds:?}");
        assert!(cmds.contains(&"nft add rule ip reflexion postrouting ip saddr 10.0.1.0/24 ip daddr 10.0.0.0/24 snat to 100.64.1.0/24".to_string()), "{cmds:?}");
        assert!(
            !cmds.iter().any(|line| line.contains("oifname")),
            "{cmds:?}"
        );
    }

    #[test]
    fn lan_nat_canonical_shape_renders_on_every_plane() {
        // F30: one saved rule — the original shape,
        // source pair only, destination absent — serves
        // the kernel plane (SNAT without an egress bind
        // plus the derived inbound DNAT, the pair whose
        // absence broke inbound initiation in tranche 8)
        // and the VPP plane (unchanged lines and F27
        // advertisement) alike.
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "192.168.50.10/32", "action": "10.10.1.10/32"
                    }
                }]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan.host_commands.contains(
            &"nft add rule ip reflexion postrouting ip saddr 192.168.50.10/32 snat to 10.10.1.10/32"
                .to_string()
        ), "{:?}", plan.host_commands);
        assert!(plan.host_commands.contains(
            &"nft add rule ip reflexion prerouting ip daddr 10.10.1.10/32 dnat to 192.168.50.10/32"
                .to_string()
        ), "{:?}", plan.host_commands);
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("kernel-workaround")),
            "{:?}",
            plan.notes
        );
        // Cradle: refused fail-closed (F76); the saved
        // shape itself stays plane-shared.
        let err = translate_with_options(
            &requests,
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("LAN-NAT 1:1 policy (1 rule(s); F76)"), "{err}");
        // VPP: the plugin line and the F27 advertisement,
        // no destination line.
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api
                .iter()
                .filter(|line| line.starts_with("lan-nat"))
                .collect::<Vec<_>>(),
            vec![
                &"lan-nat 1to1 src match 192.168.50.10/32 action 10.10.1.10/32 interface GigabitEthernet0/9/0"
                    .to_string(),
            ]
        );
        assert!(plan
            .vpp_cli
            .contains(&"ip route add 10.10.1.10/32 via rx-ip4 loop0".to_string()));
        assert!(plan
            .frr_config
            .contains(&"ip route 10.10.1.10/32 fw-lannat0".to_string()));
    }

    #[test]
    fn lan_nat_kernel_workaround_shape_migrates_on_read() {
        // F30 migration: the tranche-8 stored shape
        // (source.interface = the WAN egress, destination
        // = the exact inverse pair) renders exactly as
        // the canonical rule on the kernel plane and on
        // VPP (ingress inferred as the set's single LAN
        // interface), with the migration noted.
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:08.0",
                        "match": "192.168.50.10/32", "action": "10.10.1.10/32"
                    },
                    "destination": {"match": "10.10.1.10/32", "action": "192.168.50.10/32"}
                }]
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan.host_commands.contains(
            &"nft add rule ip reflexion postrouting ip saddr 192.168.50.10/32 snat to 10.10.1.10/32"
                .to_string()
        ), "{:?}", plan.host_commands);
        assert!(plan.host_commands.contains(
            &"nft add rule ip reflexion prerouting ip daddr 10.10.1.10/32 dnat to 192.168.50.10/32"
                .to_string()
        ), "{:?}", plan.host_commands);
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("kernel-workaround shape")),
            "{:?}",
            plan.notes
        );
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api
                .iter()
                .filter(|line| line.starts_with("lan-nat"))
                .collect::<Vec<_>>(),
            vec![
                &"lan-nat 1to1 src match 192.168.50.10/32 action 10.10.1.10/32 interface GigabitEthernet0/9/0"
                    .to_string(),
            ]
        );
        assert!(plan
            .vpp_cli
            .contains(&"ip route add 10.10.1.10/32 via rx-ip4 loop0".to_string()));
        // The SNAT-only workaround form (WAN interface,
        // destination absent) migrates the same way.
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:08.0",
                        "match": "192.168.50.10/32", "action": "10.10.1.10/32"
                    },
                    "destination": {}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api
                .iter()
                .filter(|line| line.starts_with("lan-nat"))
                .collect::<Vec<_>>(),
            vec![
                &"lan-nat 1to1 src match 192.168.50.10/32 action 10.10.1.10/32 interface GigabitEthernet0/9/0"
                    .to_string(),
            ]
        );
        // A known LAN interface keeps the original
        // semantics even with an inverse destination
        // pair: no migration, the destination line
        // stands on VPP.
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-lan-nat-policy", "params": {
                "nat44-1to1": [{
                    "source": {
                        "interface": "pci:0000:00:09.0",
                        "match": "192.168.50.10/32", "action": "10.10.1.10/32"
                    },
                    "destination": {"match": "10.10.1.10/32", "action": "192.168.50.10/32"}
                }]
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_api
                .iter()
                .filter(|line| line.starts_with("lan-nat"))
                .collect::<Vec<_>>(),
            vec![
                &"lan-nat 1to1 src match 192.168.50.10/32 action 10.10.1.10/32 interface GigabitEthernet0/9/0"
                    .to_string(),
                &"lan-nat 1to1 dst match 10.10.1.10/32 action 192.168.50.10/32".to_string(),
            ]
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("kernel-workaround")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn kernel_dataplane_translates_firewall_rules_to_nftables() {
        let requests = vec![
            lan_interface(),
            wan_interface(),
            json!({"entity": "agent", "message": "add-firewall-policy", "params": {
                "id": "p1",
                "outbound": {"rules": [{
                    "id": "r1", "priority": 0,
                    "classification": {
                        "source": {"ipPort": {"ip": "192.168.1.0/24"}},
                        "destination": {"ipProtoPort": {
                            "ip": "203.0.113.0/24", "ports": "80", "protocols": ["tcp"]
                        }}
                    },
                    "action": {"permit": false}
                }]},
                "inbound": {"portForward": {"rules": [{
                    "id": "pf1", "priority": 0,
                    "classification": {
                        "destination": {"ipProtoPort": {
                            "interface": "pci:0000:00:08.0",
                            "ports": "8080", "protocols": ["tcp"]
                        }}
                    },
                    "action": {"internalIP": "192.168.1.10", "internalPortStart": 80}
                }]}}
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan.vpp_api.is_empty());
        let cmds = &plan.host_commands;
        assert!(cmds.contains(&"nft add rule ip reflexion forward iifname \"GigabitEthernet0/9/0\" ip saddr 192.168.1.0/24 ip daddr 203.0.113.0/24 tcp dport 80 drop".to_string()));
        assert!(cmds.contains(&"nft add rule ip reflexion prerouting iifname \"GigabitEthernet0/8/0\" ip daddr 203.0.113.2 tcp dport 8080 dnat to 192.168.1.10:80".to_string()));
        assert!(cmds.contains(&"nft add rule ip reflexion forward iifname \"GigabitEthernet0/8/0\" ip daddr 192.168.1.10 tcp dport 80 accept".to_string()));
        // The inbound side ends with the deny-all drop.
        assert!(cmds.contains(
            &"nft add rule ip reflexion forward iifname \"GigabitEthernet0/8/0\" drop".to_string()
        ));
        assert!(cmds.contains(
            &"nft add rule ip reflexion input iifname \"GigabitEthernet0/8/0\" drop".to_string()
        ));
    }

    #[test]
    fn kernel_dataplane_forwards_addr6_and_masquerades() {
        // F3+F4, the tranche-1 P6-03c/P6-04c shape: a
        // LAN/WAN set with IPv6 addressing must program
        // addr6 on the host interfaces, enable IPv4 and
        // IPv6 forwarding, and masquerade the LAN subnet
        // out of the WAN interface.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "2001:db8:1::2/64"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.50.1/24", "addr6": "fd00:50::1/64"
            }}),
        ];
        for dataplane in [DataPlane::Kernel, DataPlane::Cradle] {
            let plan =
                translate_with_options(&requests, &names(), ControlPlane::ZebraRs, dataplane)
                    .unwrap();
            let cmds = &plan.host_commands;
            assert!(
                cmds.contains(&"sysctl -w net.ipv4.ip_forward=1".to_string()),
                "{dataplane:?}: {cmds:?}"
            );
            assert!(
                cmds.contains(&"sysctl -w net.ipv6.conf.all.forwarding=1".to_string()),
                "{dataplane:?}: {cmds:?}"
            );
            assert!(
                cmds.contains(&"ip address add fd00:50::1/64 dev GigabitEthernet0/9/0".to_string())
            );
            assert!(cmds
                .contains(&"ip address add 2001:db8:1::2/64 dev GigabitEthernet0/8/0".to_string()));
            assert!(cmds.contains(&"nft add table ip reflexion".to_string()));
            assert!(cmds.contains(
                &"nft add rule ip reflexion postrouting oifname \"GigabitEthernet0/8/0\" ip saddr 192.168.50.0/24 masquerade"
                    .to_string()
            ));
            if dataplane == DataPlane::Cradle {
                // Parity of rendering, disclosed fallback
                // of enforcement (ED-08).
                assert!(plan
                    .notes
                    .iter()
                    .any(|note| note.contains("cradle data plane: the 1 masquerade rule(s)")));
            }
        }
    }

    #[test]
    fn wan_nat_opt_out_and_pool_addresses() {
        // `wanNatEnabled: false` suppresses the general
        // NAT on both plane families; a pool address
        // becomes the SNAT source on the kernel plane.
        let mut wan = wan_interface();
        wan["params"]["wanNatEnabled"] = json!(false);
        let requests = vec![wan, lan_interface()];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(!plan
            .host_commands
            .iter()
            .any(|line| line.contains("masquerade")));
        let plan = translate(&requests, &names()).unwrap();
        assert!(!plan
            .vpp_api
            .iter()
            .any(|line| line.starts_with("nat44 interface")));

        let mut wan = wan_interface();
        wan["params"]["wanNatAddresses"] = json!(["203.0.113.9", "203.0.113.10"]);
        let requests = vec![wan, lan_interface()];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan.host_commands.contains(
            &"nft add rule ip reflexion postrouting oifname \"GigabitEthernet0/8/0\" ip saddr 192.168.1.0/24 snat to 203.0.113.9"
                .to_string()
        ));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("1 wanNatAddresses pool addresses are not generated")));
    }

    #[test]
    fn kernel_addr6_only_interface_is_programmed() {
        // An interface carrying only addr6 still counts
        // as addressed (F3): the address and the link-up
        // render, and IPv6 forwarding follows.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "", "addr6": "2001:db8:1::2/64"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "", "addr6": "fd00:50::1/64"
            }}),
        ];
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan
            .host_commands
            .contains(&"ip address add fd00:50::1/64 dev GigabitEthernet0/9/0".to_string()));
        assert!(plan
            .host_commands
            .contains(&"sysctl -w net.ipv6.conf.all.forwarding=1".to_string()));
        assert!(!plan
            .host_commands
            .contains(&"sysctl -w net.ipv4.ip_forward=1".to_string()));
    }

    #[test]
    fn static_route_gateways_bind_to_connected_interfaces_and_tunnels() {
        // F5: a gateway inside the resulting set's
        // connected subnet is pinned to that host
        // interface, even when the route verb arrives
        // before the tunnel verb — an unresolved
        // dataplane nexthop must not fall back to the
        // management default route.
        let requests = vec![
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.50.0.0/16", "via": "10.100.0.6"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            psk_tunnel(),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 10.50.0.0/16 10.100.0.6 vpp1".to_string()),
            "{:?}",
            plan.frr_config
        );
        // Kernel plane: the tunnel device itself is the
        // binding.
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 10.50.0.0/16 10.100.0.6 fwg3".to_string()),
            "{:?}",
            plan.frr_config
        );
        // A gateway in no connected subnet stays unbound
        // for the real target's management preflight.
        let requests = vec![
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.60.0.0/16", "via": "192.0.2.1"
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan
            .frr_config
            .contains(&"ip route 10.60.0.0/16 192.0.2.1".to_string()));
    }

    /// The tranche-2 kernel set in sync order: the WAN
    /// interface, the static route, then the VXLAN tunnel
    /// (fwvx1, 10.100.0.4/31) — the route verb precedes
    /// the tunnel verb.
    fn kernel_vxlan_route_set(dev_id: &str) -> Vec<Value> {
        vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "10.10.1.1/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "192.168.60.0/24", "via": "10.100.0.5", "dev_id": dev_id
            }}),
            json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 1, "encryption-mode": "none",
                "src": "10.10.1.1", "dst": "10.10.1.2",
                "loopback-iface": {"addr": "10.100.0.4/31", "mac": "02:00:27:fd:00:04",
                    "mtu": 1450, "routing": "static"}
            }}),
        ]
    }

    fn kernel_names() -> HashMap<String, String> {
        HashMap::from([("pci:0000:00:08.0".to_string(), "p6-wan-a".to_string())])
    }

    #[test]
    fn tunnel_device_route_reference_resolves_to_the_tunnel() {
        // F15: `ifname: fwvx1` (the tunnel device the
        // management workflow names) was refused as an
        // unknown dev_id, because only physical interfaces
        // were in the route-binding table and the tunnel
        // verb had not run yet. It now resolves in finish
        // to the tunnel's routing host.
        let plan = translate_with_options(
            &kernel_vxlan_route_set("fwvx1"),
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 192.168.60.0/24 10.100.0.5 fwvx1".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(!plan.frr_config.iter().any(|line| line.contains("p6-wan-a")));
        // GRE form: fwg3 names the PSK tunnel's GRE device.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "192.168.60.0/24", "via": "10.100.0.6", "dev_id": "fwg3"
            }}),
            psk_tunnel(),
        ];
        let plan = translate_with_options(
            &requests,
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 192.168.60.0/24 10.100.0.6 fwg3".to_string()),
            "{:?}",
            plan.frr_config
        );
        // VPP plane: the same reference resolves to the
        // tunnel loopback's Linux pair (the WAN took vpp0),
        // never to a kernel device that does not exist
        // there.
        let plan = translate(&kernel_vxlan_route_set("fwvx1"), &names()).unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 192.168.60.0/24 10.100.0.5 vpp1".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("fwvx1 resolves to vpp1")));
        // zebra-rs rendering carries the nexthop
        // address only: the pinned model has no
        // interface leaf on a static nexthop (F60
        // probe), so no interface line renders.
        let plan = translate_with_options(
            &kernel_vxlan_route_set("fwvx1"),
            &kernel_names(),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.routing_yaml
                .iter()
                .any(|line| line.trim() == "- address: 10.100.0.5"),
            "{:?}",
            plan.routing_yaml
        );
        assert!(
            !plan
                .routing_yaml
                .iter()
                .any(|line| line.trim().starts_with("interface:")),
            "{:?}",
            plan.routing_yaml
        );
    }

    #[test]
    fn tunnel_gateway_bound_to_the_wan_rebinds_to_the_tunnel() {
        // F15 as observed live: the management workflow
        // bound the tunnel route to the physical WAN,
        // rendering `ip route 192.168.60.0/24 10.100.0.5
        // p6-wan-a`, which never installs (the nexthop is
        // not on the WAN subnet). The gateway lies in the
        // tunnel's connected /31, so the binding is
        // corrected to the tunnel device and noted.
        let plan = translate_with_options(
            &kernel_vxlan_route_set("pci:0000:00:08.0"),
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 192.168.60.0/24 10.100.0.5 fwvx1".to_string()),
            "{:?}",
            plan.frr_config
        );
        assert!(!plan
            .frr_config
            .iter()
            .any(|line| line.contains("10.100.0.5 p6-wan-a")));
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("binding to fwvx1 instead")),
            "{:?}",
            plan.notes
        );
        // GRE+xfrm form: same correction to fwg3.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "192.168.60.0/24", "via": "10.100.0.6",
                "dev_id": "pci:0000:00:08.0"
            }}),
            psk_tunnel(),
        ];
        let plan = translate_with_options(
            &requests,
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&"ip route 192.168.60.0/24 10.100.0.6 fwg3".to_string()),
            "{:?}",
            plan.frr_config
        );
    }

    #[test]
    fn unknown_route_interfaces_are_still_refused() {
        // A tunnel reference naming no tunnel of the set,
        // a malformed reference, and an unknown physical
        // dev_id all stay hard refusals (F15 accepts the
        // tunnel form, not arbitrary names).
        for dev_id in ["fwvx99", "fwg99", "fwvx", "fwg", "pci:0000:00:ff.0"] {
            let err = translate_with_options(
                &kernel_vxlan_route_set(dev_id),
                &kernel_names(),
                ControlPlane::Frr,
                DataPlane::Kernel,
            )
            .unwrap_err();
            assert_eq!(
                err,
                EdgeError::Invalid(format!("unknown dev_id {dev_id}")),
                "{dev_id}"
            );
        }
        // fwvx1 with no tunnel in the set at all.
        let requests = vec![
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "192.168.60.0/24", "via": "10.100.0.5", "dev_id": "fwvx1"
            }}),
        ];
        assert_eq!(
            translate_with_options(
                &requests,
                &kernel_names(),
                ControlPlane::Frr,
                DataPlane::Kernel
            )
            .unwrap_err(),
            EdgeError::Invalid("unknown dev_id fwvx1".to_string())
        );
    }

    #[test]
    fn route_binding_never_resolves_via_management() {
        // F5 regression beside F15: a gateway in no
        // connected subnet keeps its explicit binding (an
        // on-link intent) or stays unbound for the real
        // target's management preflight — the translator
        // never invents a binding outside the resulting
        // set, so it cannot resolve via management.
        let mut requests = kernel_vxlan_route_set("pci:0000:00:08.0");
        requests[1]["params"]["via"] = json!("192.0.2.1");
        let plan = translate_with_options(
            &requests,
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan
            .frr_config
            .contains(&"ip route 192.168.60.0/24 192.0.2.1 p6-wan-a".to_string()));
        let mut requests = kernel_vxlan_route_set("");
        requests[1]["params"]["via"] = json!("192.0.2.1");
        let plan = translate_with_options(
            &requests,
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan
            .frr_config
            .contains(&"ip route 192.168.60.0/24 192.0.2.1".to_string()));
        // Overlapping subnets: the gateway is on both the
        // WAN's connected subnet and the tunnel's, so the
        // operator's explicit WAN binding stands.
        let mut requests = kernel_vxlan_route_set("pci:0000:00:08.0");
        requests[0]["params"]["addr"] = json!("10.100.0.4/30");
        let plan = translate_with_options(
            &requests,
            &kernel_names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan
            .frr_config
            .contains(&"ip route 192.168.60.0/24 10.100.0.5 p6-wan-a".to_string()));
        assert!(!plan.notes.iter().any(|note| note.contains("instead")));
    }

    #[test]
    fn routes_need_a_gateway_or_an_interface() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.0.0.0/8"
            }}),
        ];
        assert!(matches!(
            translate(&requests, &names()),
            Err(EdgeError::Invalid(_))
        ));
    }

    // -- local interfaces and spans (AG-05, the configure tree) ----

    fn local_iface_request() -> Value {
        json!({"entity": "agent", "message": "add-local-interface", "params": {
            "dev_id": "app_ntop0", "addr": "10.72.25.25/24",
            "host_if_name": "vpp-vpn1", "type": "lan", "tap_id": 3,
            "tap": false, "no_vppsb": false, "features": true,
            "ospf": true, "bgp": true,
        }})
    }

    #[test]
    fn local_interface_renders_a_tapv2_create_and_announces() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                "localAsn": 65000, "networks": []
            }}),
            local_iface_request(),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"create tap id 3 host-if-name vpp-vpn1".to_string()));
        assert!(plan
            .vpp_cli
            .contains(&"set interface ip address tap3 10.72.25.25/24".to_string()));
        assert!(plan
            .vpp_cli
            .contains(&"set interface state tap3 up".to_string()));
        // OSPF announces into area 0.0.0.0; BGP into the
        // set's router bgp block.
        assert!(plan
            .frr_config
            .contains(&" network 10.72.25.25/24 area 0.0.0.0".to_string()));
        assert!(plan
            .frr_config
            .contains(&"  network 10.72.25.25/24".to_string()));
        // The tun flavour's substitution is disclosed.
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("no tun device type")));
    }

    #[test]
    fn local_interface_bgp_announcement_without_bgp_is_noted() {
        let requests = vec![local_iface_request()];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("BGP announcement of 10.72.25.25/24 skipped")));
        assert!(plan
            .frr_config
            .contains(&" network 10.72.25.25/24 area 0.0.0.0".to_string()));
    }

    #[test]
    fn local_interface_none_addr_creates_without_addressing() {
        let mut request = local_iface_request();
        request["params"]["addr"] = json!("NONE");
        let plan = translate(&[request], &names()).unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"create tap id 3 host-if-name vpp-vpn1".to_string()));
        assert!(!plan.vpp_cli.iter().any(|line| line.contains("ip address")));
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("no address to announce to OSPF")));
    }

    #[test]
    fn local_interface_rejects_an_overlong_host_name() {
        let mut request = local_iface_request();
        request["params"]["host_if_name"] = json!("0123456789abcdef");
        assert!(matches!(
            translate(&[request], &names()),
            Err(EdgeError::Invalid(_))
        ));
    }

    #[test]
    fn local_interface_remove_renders_teardown_in_set_and_standalone() {
        // In-set: add then remove renders create + teardown.
        let remove = json!({"entity": "agent", "message": "remove-local-interface", "params": {
            "dev_id": "app_ntop0", "addr": "10.72.25.25/24",
            "host_if_name": "vpp-vpn1", "tap_id": 3,
        }});
        let plan = translate(&[local_iface_request(), remove.clone()], &names()).unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"set interface ip address del tap3 10.72.25.25/24".to_string()));
        assert!(plan.vpp_cli.contains(&"delete tap tap3".to_string()));
        // The announcement went with the add.
        assert!(!plan
            .frr_config
            .iter()
            .any(|line| line.contains("10.72.25.25/24")));
        // Standalone (the configure delete converge): the
        // self-describing request renders the teardown alone.
        let plan = translate(&[remove], &names()).unwrap();
        assert!(plan.vpp_cli.contains(&"delete tap tap3".to_string()));
    }

    #[test]
    fn local_interface_on_the_kernel_dataplane_creates_a_tun_device() {
        let plan = translate_with_options(
            &[local_iface_request()],
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        // Creation leads the generated address commands.
        assert_eq!(
            plan.host_commands.first().map(String::as_str),
            Some("ip tuntap add name vpp-vpn1 mode tun")
        );
        assert!(plan
            .host_commands
            .contains(&"ip address add 10.72.25.25/24 dev vpp-vpn1".to_string()));
        assert!(plan
            .host_commands
            .contains(&"ip link set dev vpp-vpn1 up".to_string()));
    }

    #[test]
    fn local_span_renders_and_resolves_its_source() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-local-span", "params": {
                "src_dev_id": "pci:0000:00:08.0", "dest_vpp_if_name": "tap3"
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"set interface span GigabitEthernet0/8/0 destination tap3".to_string()));
        let remove = vec![
            json!({"entity": "agent", "message": "remove-local-span", "params": {
                "src_dev_id": "pci:0000:00:08.0"
            }}),
        ];
        let plan = translate(&remove, &names()).unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"set interface span GigabitEthernet0/8/0 disable".to_string()));
        // A span on a local interface resolves to the
        // local device's own name (tap3), not a name-map
        // placeholder for its dev_id.
        let requests = vec![
            local_iface_request(),
            json!({"entity": "agent", "message": "add-local-span", "params": {
                "src_dev_id": "app_ntop0", "dest_vpp_if_name": "tap9"
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"set interface span tap3 destination tap9".to_string()));
        // On a kernel data plane the verb is noted, not
        // generated.
        let plan =
            translate_with_options(&requests, &names(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("SPAN mirroring is a VPP feature")));
    }

    #[test]
    fn local_interface_announces_on_the_zebra_plane() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-routing-bgp", "params": {
                "localAsn": 65000, "networks": []
            }}),
            local_iface_request(),
        ];
        let plan = translate_with_plane(&requests, &names(), ControlPlane::ZebraRs).unwrap();
        let yaml = plan.routing_yaml.join("\n");
        assert!(yaml.contains("10.72.25.25/24"), "{yaml}");
        assert!(yaml.contains("vpp-vpn1"), "{yaml}");
    }

    // -- application identification (ED-11) --------------------

    fn app_request(applications: serde_json::Value) -> Value {
        json!({"entity": "agent", "message": "add-application", "params": {
            "applications": applications
        }})
    }

    #[test]
    fn application_identification_renders_on_vpp_with_derived_dscp() {
        // The full loop on a VPP plane: the app's
        // (low-latency, high) pair derives its DSCP
        // through the traffic map (primeSelectQueue)
        // and the queue's rewrite (AF41 = 34); the
        // classification renders as appid lines with
        // both rule forms and an attach per LAN/WAN
        // interface; the patch-47 QoS note reports the
        // classification-policer attach as applied in
        // per-importance form.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-qos-traffic-map", "params": {
                "low-latency": {"high": "primeSelectQueue"},
                "default": {"low": "bestEffortQueue"}
            }}),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "inbound": {"policerBandwidthLimitPercent": {"high": 90, "medium": 70, "low": 50}},
                    "outbound": {"scheduling": {
                        "primeSelectQueue": {"weight": 20, "dscpRewrite": "AF41"},
                        "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                    }}
                }]
            }}),
            app_request(json!([{
                "id": "dns", "name": "DNS", "category": "network",
                "serviceClass": "low-latency", "importance": "high",
                "rules": [{"ip": "8.8.8.8/32", "ports": "53", "protocol": ""}]
            }])),
        ];
        let plan = translate(&requests, &names()).unwrap();
        let appid: Vec<&String> = plan
            .vpp_api
            .iter()
            .filter(|line| line.starts_with("appid"))
            .collect();
        assert_eq!(
            appid,
            vec![
                "appid app dns class low-latency importance high dscp 34",
                "appid rule dns dst 8.8.8.8/32 proto 6 ports 53-53",
                "appid rule dns dst 8.8.8.8/32 proto 17 ports 53-53",
                "appid rule dns src 8.8.8.8/32 proto 6 ports 53-53",
                "appid rule dns src 8.8.8.8/32 proto 17 ports 53-53",
                "appid attach GigabitEthernet0/8/0",
                "appid attach GigabitEthernet0/9/0",
            ]
        );
        assert!(
            plan.notes.iter().any(|note| note
                .contains("classification-policer attachment(s) are applied in per-(service class, importance) form")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn application_identification_replaces_and_removes() {
        // The update path: a second add-application in
        // the same set replaces the first wholesale
        // (the original's simulated remove-then-add),
        // and a remove leaves nothing to render.
        let first = app_request(json!([{
            "id": "old", "serviceClass": "default", "importance": "low",
            "rules": [{"ip": "1.1.1.1/32", "ports": "", "protocol": ""}]
        }]));
        let second = app_request(json!([{
            "id": "new", "serviceClass": "default", "importance": "low",
            "rules": [{"ip": "2.2.2.2/32", "ports": "", "protocol": ""}]
        }]));
        let plan = translate(&[first, second], &names()).unwrap();
        assert!(plan
            .vpp_api
            .iter()
            .any(|line| line == "appid app new class default importance low dscp 0"));
        assert!(!plan
            .vpp_api
            .iter()
            .any(|line| line.contains("appid app old")));
        let remove = json!({"entity": "agent", "message": "remove-application", "params": {}});
        let plan = translate(
            &[
                app_request(json!([{
                    "id": "new", "serviceClass": "default", "importance": "low",
                    "rules": [{"ip": "2.2.2.2/32", "ports": "", "protocol": ""}]
                }])),
                remove,
            ],
            &names(),
        )
        .unwrap();
        assert!(!plan.vpp_api.iter().any(|line| line.starts_with("appid")));
    }

    #[test]
    fn application_identification_counts_fqdn_and_unknown_classes() {
        let plan = translate(
            &[app_request(json!([
                {
                    "id": "web", "serviceClass": "high-throughput", "importance": "medium",
                    "rules": [
                        {"ip": "93.184.216.0/24", "ports": "443", "protocol": "tcp"},
                        {"fqdn": "example.com", "ports": "443", "protocol": "tcp"}
                    ]
                },
                {
                    "id": "mystery", "serviceClass": "carrier-pigeon", "importance": "low",
                    "rules": [{"ip": "10.0.0.0/8", "ports": "", "protocol": ""}]
                }
            ]))],
            &names(),
        )
        .unwrap();
        // The known app renders (default DSCP: no
        // traffic map in the set); the FQDN rule and
        // the unknown-class app are counted, not
        // guessed.
        assert!(plan
            .vpp_api
            .iter()
            .any(|line| line == "appid app web class high-throughput importance medium dscp 0"));
        assert!(plan
            .vpp_api
            .iter()
            .any(|line| line == "appid rule web dst 93.184.216.0/24 proto 6 ports 443-443"));
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("1 FQDN rule(s) are not rendered")),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("1 rule(s) are not rendered")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn application_identification_renders_on_kernel_with_ladder() {
        // The kernel loop: nftables classification
        // rules mark with the derived DSCP (telephony/
        // low -> bestEffortQueue -> CS1 = 8) and the
        // importance mark; the QoS policy's thresholds
        // render as the colour ladder over the WAN
        // interface; neither patch-60 counted note
        // survives (the traffic map and the thresholds
        // both have their consumer).
        let names = HashMap::from([
            ("pci:0000:00:08.0".to_string(), "eth1".to_string()),
            ("pci:0000:00:09.0".to_string(), "eth2".to_string()),
        ]);
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
                "bandwidthMbps": {"tx": 300, "rx": 200}
            }}),
            json!({"entity": "agent", "message": "add-qos-traffic-map", "params": {
                "telephony": {"low": "bestEffortQueue"}
            }}),
            json!({"entity": "agent", "message": "add-qos-policy", "params": {
                "policies": [{
                    "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                    "inbound": {"policerBandwidthLimitPercent": {"high": 90.0, "medium": 70.0, "low": 50.0}},
                    "outbound": {"scheduling": {
                        "bestEffortQueue": {"weight": 10.0, "dscpRewrite": "CS1"}
                    }}
                }]
            }}),
            app_request(json!([{
                "id": "voice", "serviceClass": "telephony", "importance": "low",
                "rules": [{"ip": "10.9.0.0/16", "ports": "", "protocol": ""}]
            }])),
        ];
        let plan = translate_with_options(&requests, &names, ControlPlane::Frr, DataPlane::Kernel)
            .unwrap();
        let nft: Vec<&String> = plan
            .host_commands
            .iter()
            .filter(|line| line.contains("classify"))
            .collect();
        assert_eq!(
            nft,
            vec![
                "nft add chain ip reflexion classify { type filter hook forward priority -10 ; }",
                "nft add rule ip reflexion classify ip daddr 10.9.0.0/16 ip dscp set 8 meta mark set 256",
                "nft add rule ip reflexion classify ip saddr 10.9.0.0/16 ip dscp set 8 meta mark set 256",
                "nft add rule ip reflexion classify iifname \"eth1\" meta mark & 0x100 == 0x100 limit rate over 12500000 bytes/second burst 1250000 bytes meta mark set meta mark | 0x200",
                "nft add rule ip reflexion classify iifname \"eth1\" meta mark & 0x100 == 0x100 limit rate over 17500000 bytes/second burst 1750000 bytes meta mark set meta mark | 0x400",
                "nft add rule ip reflexion classify iifname \"eth1\" meta mark & 0x303 == 0x300 drop",
                "nft add rule ip reflexion classify iifname \"eth1\" meta mark & 0x503 == 0x501 drop",
            ]
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("traffic-map entries are not generated")),
            "{:?}",
            plan.notes
        );
        assert!(
            !plan
                .notes
                .iter()
                .any(|note| note.contains("classification policer(s)")),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn application_identification_renders_on_cradle_as_nft() {
        // Cradle takes the same host form (design
        // 12.4's hybrid wiring): the classification
        // chain and rules are host commands, and no
        // VPP-shaped line survives.
        let plan = translate_with_options(
            &[app_request(json!([{
                "id": "dns", "serviceClass": "low-latency", "importance": "high",
                "rules": [{"ip": "8.8.8.8/32", "ports": "53", "protocol": "udp"}]
            }]))],
            &names(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
        )
        .unwrap();
        assert!(plan.host_commands.iter().any(|line| line
            == "nft add rule ip reflexion classify ip daddr 8.8.8.8/32 udp dport 53 ip dscp set 0 meta mark set 258"));
        assert!(plan.host_commands.iter().any(|line| line
            == "nft add rule ip reflexion classify ip saddr 8.8.8.8/32 udp sport 53 ip dscp set 0 meta mark set 258"));
        assert!(plan.vpp_api.is_empty());
    }

    #[test]
    fn application_rules_reject_bad_shapes() {
        for rule in [
            json!({"ip": "not-an-ip/24"}),
            json!({"ip": "10.0.0.0/33"}),
            json!({"ip": "10.0.0.0/24", "ports": "http"}),
            json!({"ip": "10.0.0.0/24", "protocol": "sctp"}),
        ] {
            let err = translate(
                &[app_request(json!([{
                    "id": "bad", "serviceClass": "default", "importance": "low",
                    "rules": [rule]
                }]))],
                &names(),
            )
            .unwrap_err();
            assert!(matches!(err, EdgeError::Invalid(_)), "{err:?}");
        }
    }

    // -- link monitors (ED-15) --------------------------------

    fn link_monitor_request(params: Value) -> Value {
        json!({"entity": "agent", "message": "add-link-monitor", "params": params})
    }

    fn monitored_wan_interface(monitor: Option<Value>) -> Value {
        let mut params = json!({
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
            "gateway": "203.0.113.1", "metric": 100
        });
        if let Some(value) = monitor {
            params["monitorInternet"] = value;
        }
        json!({"entity": "agent", "message": "add-interface", "params": params})
    }

    #[test]
    fn link_monitor_definitions_are_carried_in_the_plan() {
        let plan = translate(
            &[
                link_monitor_request(json!({
                    "id": "mon-1",
                    "icmp": {"servers": ["8.8.8.8", "1.1.1.1"], "timeout": 1000,
                             "attempts": 20, "threshold": 12}
                })),
                link_monitor_request(json!({
                    "id": "web-1",
                    "http": {"urls": ["https://example.com/health"]}
                })),
            ],
            &names(),
        )
        .unwrap();
        assert_eq!(plan.link_monitors.len(), 2);
        let icmp = &plan.link_monitors[0];
        assert_eq!(icmp.kind, LinkMonitorKind::Icmp);
        assert_eq!(icmp.targets, vec!["8.8.8.8", "1.1.1.1"]);
        assert_eq!(icmp.timeout_ms, 1000);
        assert_eq!(icmp.attempts, 20);
        assert_eq!(icmp.threshold, 12);
        // The http branch rides the agent-side fallbacks
        // for its absent numeric fields.
        let http = &plan.link_monitors[1];
        assert_eq!(http.kind, LinkMonitorKind::Http);
        assert_eq!(http.targets, vec!["https://example.com/health"]);
        assert_eq!(http.timeout_ms, LINK_MONITOR_DEFAULT_TIMEOUT_MS);
        assert_eq!(http.attempts, LINK_MONITOR_DEFAULT_ATTEMPTS);
        assert_eq!(http.threshold, LINK_MONITOR_DEFAULT_THRESHOLD);
        // Definitions program nothing by themselves.
        assert!(plan.vpp_cli.is_empty() && plan.host_commands.is_empty());
    }

    #[test]
    fn link_monitor_rejects_bad_shapes() {
        for params in [
            json!({"icmp": {"servers": ["8.8.8.8"]}}),  // no id
            json!({"id": "x"}),                         // no branch
            json!({"id": "x", "icmp": {}, "http": {}}), // both branches
            json!({"id": "x", "icmp": {"servers": "8.8.8.8"}}),
            json!({"id": "x", "icmp": {"servers": [42]}}),
            json!({"id": "x", "icmp": {"attempts": 0}}),
            json!({"id": "x", "icmp": {"threshold": 0}}),
            json!({"id": "x", "icmp": {"timeout": -5}}),
        ] {
            let err = translate(&[link_monitor_request(params)], &names()).unwrap_err();
            assert!(matches!(err, EdgeError::Invalid(_)), "{err:?}");
        }
    }

    #[test]
    fn link_monitor_add_replaces_and_remove_drops() {
        let plan = translate(
            &[
                link_monitor_request(json!({
                    "id": "mon-1", "icmp": {"servers": ["8.8.8.8"], "attempts": 20}
                })),
                link_monitor_request(json!({
                    "id": "mon-1", "icmp": {"servers": ["9.9.9.9"], "attempts": 5}
                })),
            ],
            &names(),
        )
        .unwrap();
        assert_eq!(plan.link_monitors.len(), 1);
        assert_eq!(plan.link_monitors[0].targets, vec!["9.9.9.9"]);
        assert_eq!(plan.link_monitors[0].attempts, 5);

        let plan = translate(
            &[
                link_monitor_request(json!({
                    "id": "mon-1", "icmp": {"servers": ["8.8.8.8"]}
                })),
                json!({"entity": "agent", "message": "remove-link-monitor",
                       "params": {"id": "mon-1"}}),
            ],
            &names(),
        )
        .unwrap();
        assert!(plan.link_monitors.is_empty());
    }

    fn healing_policy_request(params: Value) -> Value {
        json!({"entity": "agent", "message": "add-healing-policy", "params": params})
    }

    #[test]
    fn healing_policies_are_carried_in_the_plan() {
        let plan = translate(
            &[
                healing_policy_request(json!({
                    "id": "tunnel-health", "target": "tunnel", "tunnel-id": 7,
                    "max-loss-pct": 20.0, "max-rtt-ms": 300,
                    "action": "restart-tunnel", "sustain-cycles": 4,
                    "cooldown-secs": 600, "max-attempts": 2
                })),
                healing_policy_request(json!({
                    "id": "wan-watch", "target": "link", "dev_id": "pci:0000:00:08.0"
                })),
            ],
            &names(),
        )
        .unwrap();
        assert_eq!(plan.healing_policies.len(), 2);
        let tunnel = &plan.healing_policies[0];
        assert_eq!(tunnel.target, HealingTargetKind::Tunnel);
        assert_eq!(tunnel.tunnel_id.as_deref(), Some("7"));
        assert_eq!(tunnel.max_loss_pct, Some(20.0));
        assert_eq!(tunnel.max_rtt_ms, Some(300.0));
        assert_eq!(tunnel.action, HealingAction::RestartTunnel);
        assert_eq!(tunnel.sustain_cycles, 4);
        assert_eq!(tunnel.cooldown_secs, 600);
        assert_eq!(tunnel.max_attempts, 2);
        // The link policy rides the defaults: report
        // only, 3 / 900 / 3.
        let link = &plan.healing_policies[1];
        assert_eq!(link.target, HealingTargetKind::Link);
        assert_eq!(link.dev_id.as_deref(), Some("pci:0000:00:08.0"));
        assert_eq!(link.action, HealingAction::Report);
        assert_eq!(link.sustain_cycles, HEALING_DEFAULT_SUSTAIN_CYCLES);
        assert_eq!(link.cooldown_secs, HEALING_DEFAULT_COOLDOWN_SECS);
        assert_eq!(link.max_attempts, HEALING_DEFAULT_MAX_ATTEMPTS);
        // Policies program nothing by themselves.
        assert!(plan.vpp_cli.is_empty() && plan.host_commands.is_empty());
    }

    #[test]
    fn healing_policy_rejects_bad_shapes() {
        for params in [
            json!({"target": "tunnel", "tunnel-id": 7, "max-loss-pct": 20.0}), // no id
            json!({"id": "x"}),                                                // no target
            json!({"id": "x", "target": "device"}),                            // bad target
            json!({"id": "x", "target": "tunnel", "max-loss-pct": 20.0}),      // no tunnel-id
            json!({"id": "x", "target": "tunnel", "tunnel-id": 7}),            // no ceiling
            json!({"id": "x", "target": "tunnel", "tunnel-id": 7,
                   "max-loss-pct": -1.0}), // negative ceiling
            json!({"id": "x", "target": "link"}),                              // no dev_id
            json!({"id": "x", "target": "link", "dev_id": "pci:1",
                   "action": "restart-tunnel"}), // link restart
            json!({"id": "x", "target": "tunnel", "tunnel-id": 7,
                   "max-rtt-ms": 100, "action": "explode"}), // bad action
            json!({"id": "x", "target": "tunnel", "tunnel-id": 7,
                   "max-rtt-ms": 100, "sustain-cycles": 0}), // zero sustain
        ] {
            let err = translate(&[healing_policy_request(params)], &names()).unwrap_err();
            assert!(matches!(err, EdgeError::Invalid(_)), "{err:?}");
        }
    }

    #[test]
    fn healing_policy_add_replaces_and_remove_drops() {
        let plan = translate(
            &[
                healing_policy_request(json!({
                    "id": "p", "target": "tunnel", "tunnel-id": 7, "max-loss-pct": 20.0
                })),
                healing_policy_request(json!({
                    "id": "p", "target": "tunnel", "tunnel-id": 7, "max-loss-pct": 5.0
                })),
            ],
            &names(),
        )
        .unwrap();
        assert_eq!(plan.healing_policies.len(), 1);
        assert_eq!(plan.healing_policies[0].max_loss_pct, Some(5.0));

        let plan = translate(
            &[
                healing_policy_request(json!({
                    "id": "p", "target": "tunnel", "tunnel-id": 7, "max-loss-pct": 20.0
                })),
                json!({"entity": "agent", "message": "remove-healing-policy",
                       "params": {"id": "p"}}),
            ],
            &names(),
        )
        .unwrap();
        assert!(plan.healing_policies.is_empty());
    }

    #[test]
    fn wan_interfaces_attach_to_link_monitors() {
        // A string names the definition.
        let plan = translate(
            &[
                link_monitor_request(json!({
                    "id": "mon-1", "icmp": {"servers": ["8.8.8.8"]}
                })),
                monitored_wan_interface(Some(json!("mon-1"))),
            ],
            &names(),
        )
        .unwrap();
        assert_eq!(plan.monitored_links.len(), 1);
        assert_eq!(plan.monitored_links[0].dev_id, "pci:0000:00:08.0");
        assert_eq!(plan.monitored_links[0].ifname, "GigabitEthernet0/8/0");
        assert_eq!(plan.monitored_links[0].monitor_id.as_deref(), Some("mon-1"));

        // The management boolean enables the defaults.
        let plan = translate(&[monitored_wan_interface(Some(json!(true)))], &names()).unwrap();
        assert_eq!(plan.monitored_links.len(), 1);
        assert_eq!(plan.monitored_links[0].monitor_id, None);

        // Absent or null disables monitoring.
        let plan = translate(&[monitored_wan_interface(None)], &names()).unwrap();
        assert!(plan.monitored_links.is_empty());
        let plan = translate(&[monitored_wan_interface(Some(Value::Null))], &names()).unwrap();
        assert!(plan.monitored_links.is_empty());

        // A LAN interface never attaches.
        let mut lan = monitored_wan_interface(Some(json!(true)));
        lan["params"]["type"] = json!("LAN");
        let plan = translate(&[lan], &names()).unwrap();
        assert!(plan.monitored_links.is_empty());

        // An unknown id is disclosed in the notes (the
        // runtime falls back to the defaults).
        let plan = translate(&[monitored_wan_interface(Some(json!("ghost")))], &names()).unwrap();
        assert_eq!(plan.monitored_links.len(), 1);
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("ghost") && note.contains("built-in monitoring defaults")));
    }

    #[test]
    fn static_default_routes_attach_to_link_monitors() {
        let plan = translate(
            &[
                monitored_wan_interface(None),
                json!({"entity": "agent", "message": "add-route", "params": {
                    "addr": "0.0.0.0/0", "via": "203.0.113.1",
                    "dev_id": "pci:0000:00:08.0", "monitorInternet": "mon-1"
                }}),
            ],
            &names(),
        )
        .unwrap();
        assert_eq!(plan.monitored_links.len(), 1);
        assert_eq!(plan.monitored_links[0].monitor_id.as_deref(), Some("mon-1"));

        // A default route without a device is noted,
        // not attached.
        let plan = translate(
            &[
                json!({"entity": "agent", "message": "add-route", "params": {
                    "addr": "0.0.0.0/0", "via": "203.0.113.1", "monitorInternet": true
                }}),
            ],
            &names(),
        )
        .unwrap();
        assert!(plan.monitored_links.is_empty());
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("names no device to report state under")));

        // Non-default routes never attach.
        let plan = translate(
            &[
                json!({"entity": "agent", "message": "add-route", "params": {
                    "addr": "10.0.0.0/8", "via": "203.0.113.1", "monitorInternet": true
                }}),
            ],
            &names(),
        )
        .unwrap();
        assert!(plan.monitored_links.is_empty());
    }

    // -- Edge Loopback (ED-16) ----------------------------

    fn loopback_request(params: serde_json::Value) -> Value {
        json!({"entity": "agent", "message": "add-interface", "params": params})
    }

    #[test]
    fn edge_loopback_renders_a_reserved_instance_on_vpp() {
        // The management form: a bare IP (the fork's
        // device field validates a plain IPv4 address)
        // becomes a host prefix on the reserved instance
        // 16290 + 0, exposed to Linux through linux-cp.
        let plan = translate(
            &[loopback_request(json!({
                "dev_id": "loopback:0", "addr": "10.100.0.1"
            }))],
            &names(),
        )
        .unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "create loopback interface instance 16290",
                "set interface ip address loop16290 10.100.0.1/32",
                "set interface mtu packet 1500 loop16290",
                "set interface state loop16290 up",
                "lcp create loop16290 host-if vpp0",
            ]
        );
        assert!(plan.host_commands.is_empty());
        assert!(plan.notes.is_empty());
    }

    #[test]
    fn edge_loopback_indexes_and_cidr_forms() {
        // The top of the original's range, an explicit
        // CIDR kept verbatim, and an IPv6 loopback.
        let plan = translate(
            &[
                loopback_request(json!({
                    "dev_id": "loopback:9", "addr": "10.100.0.9/24"
                })),
                loopback_request(json!({
                    "dev_id": "loopback:1", "addr6": "fd00::1", "addr": "10.100.0.2"
                })),
            ],
            &names(),
        )
        .unwrap();
        assert!(plan
            .vpp_cli
            .contains(&"create loopback interface instance 16299".to_string()));
        assert!(plan
            .vpp_cli
            .contains(&"set interface ip address loop16299 10.100.0.9/24".to_string()));
        assert!(plan
            .vpp_cli
            .contains(&"set interface ip address loop16291 fd00::1/128".to_string()));
    }

    #[test]
    fn edge_loopback_rejects_out_of_range_and_malformed() {
        for params in [
            json!({"dev_id": "loopback:10", "addr": "10.100.0.1"}),
            json!({"dev_id": "loopback:x", "addr": "10.100.0.1"}),
            json!({"dev_id": "loopback:0"}),
            json!({"dev_id": "loopback:0", "addr": "not-an-ip"}),
            json!({"dev_id": "loopback:0", "addr": "10.100.0.1/33"}),
        ] {
            let result = translate(&[loopback_request(params)], &names());
            assert!(result.is_err(), "{result:?}");
        }
    }

    #[test]
    fn edge_loopback_renders_a_dummy_on_kernel_planes() {
        for dataplane in [DataPlane::Kernel, DataPlane::Cradle] {
            let plan = translate_with_options(
                &[loopback_request(json!({
                    "dev_id": "loopback:0", "addr": "10.100.0.1"
                }))],
                &names(),
                ControlPlane::Frr,
                dataplane,
            )
            .unwrap();
            assert!(plan.vpp_cli.is_empty(), "{dataplane:?}");
            assert_eq!(
                plan.host_commands,
                vec![
                    "ip link add loop16290 type dummy",
                    "ip address add 10.100.0.1/32 dev loop16290",
                    "ip link set dev loop16290 mtu 1500",
                    "ip link set dev loop16290 up",
                ],
                "{dataplane:?}"
            );
        }
    }

    #[test]
    fn edge_loopback_advertises_over_ospf_on_frr() {
        // The device document's string form of `routing`,
        // with the area from the interface's ospf block:
        // the original's ospf_network_add equivalent — a
        // network statement for the loopback's address in
        // the router ospf block.
        let plan = translate(
            &[
                loopback_request(json!({
                    "dev_id": "loopback:0", "addr": "10.100.0.1",
                    "routing": "OSPF", "ospf": {"area": "0.0.0.1"}
                })),
                json!({"entity": "agent", "message": "start-router", "params": {}}),
            ],
            &names(),
        )
        .unwrap();
        assert!(
            plan.frr_config
                .contains(&" network 10.100.0.1/32 area 0.0.0.1".to_string()),
            "{:?}",
            plan.frr_config
        );
        // The agent job list form advertises the same
        // way, into the default area.
        let plan = translate(
            &[loopback_request(json!({
                "dev_id": "loopback:0", "addr": "10.100.0.1",
                "routing": ["OSPF"]
            }))],
            &names(),
        )
        .unwrap();
        assert!(plan
            .frr_config
            .contains(&" network 10.100.0.1/32 area 0.0.0.0".to_string()));
        // Without `routing`, nothing is advertised.
        let plan = translate(
            &[loopback_request(json!({
                "dev_id": "loopback:0", "addr": "10.100.0.1"
            }))],
            &names(),
        )
        .unwrap();
        assert!(!plan
            .frr_config
            .iter()
            .any(|line| line.contains("10.100.0.1")));
    }

    #[test]
    fn edge_loopback_advertises_on_the_zebra_plane() {
        // The zebra-rs equivalent of the network
        // statement: the loopback's host name joins the
        // area's interface list, activated.
        let plan = translate_with_plane(
            &[loopback_request(json!({
                "dev_id": "loopback:0", "addr": "10.100.0.1",
                "routing": "OSPF"
            }))],
            &names(),
            ControlPlane::ZebraRs,
        )
        .unwrap();
        let yaml = plan.routing_yaml.join("\n");
        assert!(yaml.contains("- area-id: 0.0.0.0"), "{yaml}");
        assert!(yaml.contains("- if-name: vpp0"), "{yaml}");
        assert!(yaml.contains("enabled: true"), "{yaml}");
    }

    #[test]
    fn edge_loopback_remove_is_symmetric_per_plane() {
        // In-set remove on a VPP plane deletes the
        // instance (the remove-tunnel form).
        let plan = translate(
            &[
                loopback_request(json!({
                    "dev_id": "loopback:0", "addr": "10.100.0.1"
                })),
                json!({"entity": "agent", "message": "remove-interface", "params": {
                    "dev_id": "loopback:0"
                }}),
            ],
            &names(),
        )
        .unwrap();
        assert!(plan.vpp_cli.contains(&"lcp delete loop16290".to_string()));
        assert!(plan
            .vpp_cli
            .contains(&"delete loopback interface intfc loop16290".to_string()));
        // On a kernel-family plane the dummy device goes.
        let plan = translate_with_options(
            &[
                loopback_request(json!({
                    "dev_id": "loopback:0", "addr": "10.100.0.1"
                })),
                json!({"entity": "agent", "message": "remove-interface", "params": {
                    "dev_id": "loopback:0"
                }}),
            ],
            &names(),
            ControlPlane::Frr,
            DataPlane::Kernel,
        )
        .unwrap();
        assert!(plan
            .host_commands
            .contains(&"ip link del loop16290".to_string()));
    }

    #[test]
    fn dhcp_suppresses_only_the_ipv4_address() {
        // F67: DHCP is an IPv4 lease; the static addr6
        // (and its gateway6 candidate) must survive the
        // static-to-DHCP switch on every plane form.
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "yes", "addr": "10.10.1.1/30", "addr6": "fd00:a::1/64",
                "gateway6": "fd00:a::2"
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert!(
            plan.vpp_cli
                .iter()
                .any(|line| line == "set interface ip address GigabitEthernet0/8/0 fd00:a::1/64"),
            "{:?}",
            plan.vpp_cli
        );
        assert!(
            !plan
                .vpp_cli
                .iter()
                .any(|line| line.contains("10.10.1.1/30")),
            "{:?}",
            plan.vpp_cli
        );
    }
}
