// SPDX-License-Identifier: AGPL-3.0-or-later
//! The link-monitor runtime (ED-15): the agent side of
//! the management plane's Link Monitors feature.
//!
//! Ground truth, measured from the fork sources (design
//! 12.7): the management side is complete — an
//! account-level `linkMonitors` collection
//! (`{name, type: icmp|http, servers, urls, timeout,
//! threshold, attempts}`) with CRUD — but nothing in
//! the fork backend ever emits the device job, and the
//! original agent's `add-link-monitor` translator is a
//! deliberate no-op ("no need execution, just to have
//! in DB"): the definition is *stored configuration*
//! for the WAN monitor thread, keyed
//! `add-link-monitor-<id>` in the agent's system
//! configuration, and a WAN interface's (or a static
//! default route's) `monitorInternet` setting names
//! the definition to use. This module is the runtime
//! that consumes the definitions reflexion's translator
//! now carries in the plan's `link_monitors` /
//! `monitored_links` sections.
//!
//! The probing model is the original's `FwWanMonitor`,
//! reduced to its state-determination core:
//!
//! - one probe per monitored link per 1-second tick,
//!   round-robin over the definition's targets, with
//!   the definition's per-probe timeout — through the
//!   ML-07 monitor's ICMP machinery
//!   ([`crate::monitor::ProbeTransport`]);
//! - a sliding window of `attempts` results *per
//!   target*, pre-filled with successes (the original
//!   is optimistic: a fresh link reads connected until
//!   probes say otherwise);
//! - per-target hysteresis with the definition's
//!   `threshold` as a count: a target flips down at
//!   `threshold` failures in its window and back up at
//!   `threshold` successes; the link is connected when
//!   *any* target is up;
//! - RTT as an EWMA with divisor 16 (the original's
//!   `APPROX_FACTOR`), seeded by the first reply.
//!
//! State is published to `link-monitor-state.json` in
//! the state directory (stage + rename, the store's
//! discipline) in the original's reporting shape —
//! `{dev_id: {ifname, rtt, drop_rate, connected}}` —
//! and read back by the channel handlers: the
//! `get-device-stats` reply carries it as
//! `wan_monitoring` (the field the fork backend's
//! stats validator defines), and `get-device-info`
//! merges the per-interface `internetAccess` boolean
//! the fork backend normalises to yes/no on the device
//! record.
//!
//! Deliberate differences from the original, all
//! recorded in design 12.7:
//!
//! - **Route-metric actuation through the single
//!   applier (F60).** The original drives WAN failover
//!   by rewriting the default route's metric
//!   (+2,000,000,000 while disconnected). Here the
//!   monitor only records its per-family verdict in
//!   the default-route runtime overlay and asks the
//!   sync engine to re-converge; the apply folds the
//!   watermark into the candidate's effective metric.
//!   The monitor thread never writes a route itself.
//! - **Source-device binding.** Probes bind to the
//!   candidate's host netdev (`SO_BINDTODEVICE`, the
//!   original's `fping -I <dev>`) when that device
//!   exists. A monitored WAN with no host netdev to
//!   bind (DPDK) is still reported, but its verdict
//!   does not actuate: an unbound probe may egress
//!   another link, so demoting on it would be a guess.
//! - **HTTP definitions are not probed.** The
//!   original's WAN monitor reads only the `icmp`
//!   branch of a stored monitor — an HTTP definition
//!   has no device-side probe path there either. Links
//!   attached to one are carried as configuration and
//!   left unreported rather than probed with an
//!   invented HTTP check.
//! - **A failed probe never touches the RTT EWMA**
//!   (the original folds a failure's 0 ms in; unified
//!   with the ML-07 monitor's recorded deviation), and
//!   `drop_rate` is the last probed target's window
//!   failure rate directly (the original's halving
//!   average is a presentation smoothing, not state).
//!
//! Everything except the production thread is pure
//! logic over the [`ProbeTransport`] seam and is unit
//! tested against a fake prober. Live probing on a
//! real WAN joins ED-02 / Phase 6.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::applier::Applier;
use crate::defaultroute::{
    learned_gateway, monitor_key, parse_kernel_routes, save_runtime_state, DefaultRouteFamily,
    RuntimeState,
};
use crate::edge::{
    EdgePlan, LinkMonitorDef, LinkMonitorKind, MonitoredLink, LINK_MONITOR_DEFAULT_ATTEMPTS,
    LINK_MONITOR_DEFAULT_TARGETS, LINK_MONITOR_DEFAULT_TARGETS6, LINK_MONITOR_DEFAULT_THRESHOLD,
    LINK_MONITOR_DEFAULT_TIMEOUT_MS,
};
use crate::monitor::{IcmpProbe, ProbeTransport};
use crate::sync::SyncEngine;

/// The probe tick (the original monitors run on their
/// thread's 1 s tick; the ML-07 monitor's too).
pub const TICK: Duration = Duration::from_secs(1);

/// The runtime-state file, in the agent state
/// directory.
pub const STATE_FILE: &str = "link-monitor-state.json";

/// Resource guards for wire-supplied parameters: the
/// original would honour an `attempts` of any size by
/// allocating the window; the window is clamped so a
/// malformed definition cannot exhaust memory, and a
/// probe timeout is clamped to a minute so one bad
/// definition cannot stall the monitor thread.
const MAX_WINDOW: u64 = 1024;
const MAX_TIMEOUT_MS: u64 = 60_000;

/// One link's published state: the original's
/// `wan_monitoring` value shape (`FwWanMonitor`
/// `get_stats`), keyed by device id in the state file
/// and in the stats reply.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinkReport {
    /// The interface name the state is reported for.
    pub ifname: String,
    /// RTT EWMA in milliseconds (0 until the first
    /// reply, the original's initial value).
    pub rtt: f64,
    /// Failure rate of the last probed target's
    /// window, in percent.
    pub drop_rate: f64,
    /// Whether any probe target is currently up.
    pub connected: bool,
}

/// A monitored link resolved to concrete probe
/// parameters: the definition it names, or the
/// built-in defaults when it names none (or one the
/// applied set does not carry — the original logs the
/// miss and uses its defaults the same way).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedMonitor {
    targets: Vec<IpAddr>,
    timeout: Duration,
    attempts: usize,
    threshold: usize,
}

/// The built-in monitoring parameters as a resolved
/// monitor (the `LINK_MONITOR_DEFAULT_*` constants).
fn defaults() -> ResolvedMonitor {
    ResolvedMonitor {
        targets: LINK_MONITOR_DEFAULT_TARGETS
            .iter()
            .chain(LINK_MONITOR_DEFAULT_TARGETS6.iter())
            .filter_map(|target| target.parse().ok())
            .collect(),
        timeout: Duration::from_millis(LINK_MONITOR_DEFAULT_TIMEOUT_MS),
        attempts: LINK_MONITOR_DEFAULT_ATTEMPTS as usize,
        threshold: LINK_MONITOR_DEFAULT_THRESHOLD as usize,
    }
}

fn resolve(defs: &[LinkMonitorDef], link: &MonitoredLink) -> Option<ResolvedMonitor> {
    let Some(id) = &link.monitor_id else {
        return Some(defaults());
    };
    let Some(def) = defs.iter().find(|def| &def.id == id) else {
        return Some(defaults());
    };
    if def.kind == LinkMonitorKind::Http {
        // No device-side probe path exists for the
        // http branch (module doc): the link is not
        // probed and not reported.
        return None;
    }
    let targets: Vec<IpAddr> = def
        .targets
        .iter()
        .filter_map(|target| target.parse().ok())
        .collect();
    if targets.is_empty() {
        return None;
    }
    let attempts = def.attempts.clamp(1, MAX_WINDOW);
    Some(ResolvedMonitor {
        targets,
        timeout: Duration::from_millis(def.timeout_ms.clamp(1, MAX_TIMEOUT_MS)),
        attempts: attempts as usize,
        threshold: (def.threshold.clamp(1, attempts)) as usize,
    })
}

/// Per-target measurement state: the sliding window
/// and the hysteresis state, as in the original's
/// `FwWanMonitorRoute.probes` entries.
#[derive(Debug)]
struct TargetTracker {
    /// One entry per probe of this target, newest
    /// last; pre-filled with successes (the original's
    /// optimistic start).
    window: VecDeque<bool>,
    /// The target's current hysteresis state.
    ok: bool,
}

impl TargetTracker {
    fn new(attempts: usize) -> Self {
        TargetTracker {
            window: std::iter::repeat_n(true, attempts).collect(),
            ok: true,
        }
    }

    /// Records one probe outcome and re-evaluates the
    /// hysteresis: down at `threshold` failures in the
    /// window while up, up at `threshold` successes
    /// while down.
    fn record(&mut self, success: bool, attempts: usize, threshold: usize) {
        self.window.push_back(success);
        while self.window.len() > attempts {
            self.window.pop_front();
        }
        let successes = self.window.iter().filter(|ok| **ok).count();
        let failures = self.window.len() - successes;
        if self.ok && failures >= threshold {
            self.ok = false;
        } else if !self.ok && successes >= threshold {
            self.ok = true;
        }
    }

    /// The window's failure rate, in percent.
    fn drop_rate(&self) -> f64 {
        if self.window.is_empty() {
            return 0.0;
        }
        let failures = self.window.iter().filter(|ok| !**ok).count();
        100.0 * failures as f64 / self.window.len() as f64
    }
}

/// Per-link tracking: the resolved configuration (a
/// change resets the windows, the original's
/// `set_monitoring_config` discipline), the per-target
/// trackers, the round-robin cursor, and the RTT EWMA.
#[derive(Debug)]
struct LinkTracker {
    config: ResolvedMonitor,
    targets: Vec<(IpAddr, TargetTracker)>,
    next: usize,
    rtt_ewma_ms: Option<f64>,
    /// The last probed target's window failure rate.
    drop_rate: f64,
}

impl LinkTracker {
    fn new(config: ResolvedMonitor) -> Self {
        let targets = config
            .targets
            .iter()
            .map(|address| (*address, TargetTracker::new(config.attempts)))
            .collect();
        LinkTracker {
            config,
            targets,
            next: 0,
            rtt_ewma_ms: None,
            drop_rate: 0.0,
        }
    }

    /// Per-family verdict: `Some(up)` when the
    /// definition carries a target of that family (up
    /// when any such target is up), `None` when it
    /// carries none — that family is never demoted on
    /// a verdict nobody measured (F60).
    fn family_up(&self, family: DefaultRouteFamily) -> Option<bool> {
        let mut seen = false;
        let mut up = false;
        for (address, tracker) in &self.targets {
            if address.is_ipv6() == family.is_ipv6() {
                seen = true;
                up |= tracker.ok;
            }
        }
        seen.then_some(up)
    }

    /// Probes the next target of each family once (so
    /// both families keep the original's 1 s cadence)
    /// and returns the link's current report. The
    /// published `connected` keeps its IPv4 meaning
    /// when IPv4 targets exist.
    fn cycle(&mut self, probe: &mut dyn ProbeTransport, ifname: &str) -> LinkReport {
        for ipv6 in [false, true] {
            let indices: Vec<usize> = self
                .targets
                .iter()
                .enumerate()
                .filter(|(_, (address, _))| address.is_ipv6() == ipv6)
                .map(|(index, _)| index)
                .collect();
            if indices.is_empty() {
                continue;
            }
            let index = indices[self.next % indices.len()];
            let (address, tracker) = &mut self.targets[index];
            let outcome = probe.probe(*address, Some(ifname), self.config.timeout);
            tracker.record(
                outcome.is_some(),
                self.config.attempts,
                self.config.threshold,
            );
            self.drop_rate = tracker.drop_rate();
            if let Some(rtt) = outcome {
                let sample_ms = rtt.as_secs_f64() * 1000.0;
                self.rtt_ewma_ms = Some(match self.rtt_ewma_ms {
                    None => sample_ms,
                    Some(prev) => prev + (sample_ms - prev) / crate::monitor::EWMA_DIVISOR,
                });
            }
        }
        self.next = self.next.wrapping_add(1);
        LinkReport {
            ifname: ifname.to_string(),
            rtt: round2(self.rtt_ewma_ms.unwrap_or(0.0)),
            drop_rate: round2(self.drop_rate),
            connected: self
                .family_up(DefaultRouteFamily::Ipv4)
                .or_else(|| self.family_up(DefaultRouteFamily::Ipv6))
                .unwrap_or(false),
        }
    }
}

/// Rounds to two decimals (the original rounds its
/// reported `drop_rate` the same way; applied to both
/// values so the published state is stable to compare
/// across cycles).
fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The link monitor: owns the probe transport and the
/// per-link trackers, and runs one probe cycle per
/// call against the applied plan's monitor sections.
pub struct LinkMonitor<P: ProbeTransport> {
    probe: P,
    trackers: HashMap<String, LinkTracker>,
    family_states: BTreeMap<String, bool>,
}

impl<P: ProbeTransport> LinkMonitor<P> {
    /// A monitor probing through `probe`.
    pub fn new(probe: P) -> Self {
        LinkMonitor {
            probe,
            trackers: HashMap::new(),
            family_states: BTreeMap::new(),
        }
    }

    /// One cycle: probe every monitored link of the
    /// plan once and return the reports to publish,
    /// keyed by device id. Links the plan no longer
    /// carries are forgotten (their state retracts
    /// with the configuration); a link whose resolved
    /// configuration changed restarts with fresh,
    /// optimistic windows.
    pub fn cycle(&mut self, plan: &EdgePlan) -> BTreeMap<String, LinkReport> {
        let mut reports = BTreeMap::new();
        let mut live: Vec<String> = Vec::new();
        for link in &plan.monitored_links {
            let Some(config) = resolve(&plan.link_monitors, link) else {
                continue;
            };
            live.push(link.dev_id.clone());
            // A changed configuration restarts the
            // tracker with fresh windows (the original's
            // reset on config change).
            if self
                .trackers
                .get(&link.dev_id)
                .is_some_and(|tracker| tracker.config != config)
            {
                self.trackers.remove(&link.dev_id);
            }
            let tracker = self
                .trackers
                .entry(link.dev_id.clone())
                .or_insert_with(|| LinkTracker::new(config));
            // Probe through the candidate's host netdev
            // when the plan carries one (bindable); the
            // reported ifname stays the resolved name.
            let probe_iface = plan
                .default_routes
                .iter()
                .find(|candidate| candidate.dev_id == link.dev_id)
                .and_then(|candidate| candidate.host_interface.as_deref())
                .unwrap_or(&link.ifname)
                .to_string();
            let report = tracker.cycle(&mut self.probe, &probe_iface);
            let mut report = report;
            report.ifname = link.ifname.clone();
            for family in [DefaultRouteFamily::Ipv4, DefaultRouteFamily::Ipv6] {
                let key = monitor_key(&link.dev_id, family);
                match tracker.family_up(family) {
                    Some(up) => {
                        self.family_states.insert(key, up);
                    }
                    None => {
                        self.family_states.remove(&key);
                    }
                }
            }
            reports.insert(link.dev_id.clone(), report);
        }
        self.trackers.retain(|dev_id, _| live.contains(dev_id));
        self.family_states.retain(|key, _| {
            live.iter()
                .any(|dev_id| key.starts_with(&format!("{dev_id}|")))
        });
        reports
    }

    /// Per-family verdicts from the last cycle, keyed
    /// by [`monitor_key`]. A family with no target in
    /// the definition is absent (never demoted).
    pub fn family_states(&self) -> &BTreeMap<String, bool> {
        &self.family_states
    }
}

// ----------------------------------------------------------------
// The published runtime state.
// ----------------------------------------------------------------

fn state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(STATE_FILE)
}

/// Loads the published link state (empty when absent
/// or unreadable — a stats poll must never fail over a
/// monitor-state file).
pub fn load_link_state(state_dir: &Path) -> BTreeMap<String, LinkReport> {
    match std::fs::read_to_string(state_path(state_dir)) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => BTreeMap::new(),
    }
}

/// Publishes the link state with the store's stage +
/// fsync + rename discipline.
pub fn save_link_state(
    state_dir: &Path,
    state: &BTreeMap<String, LinkReport>,
) -> Result<(), String> {
    let staging = state_dir.join(format!("{STATE_FILE}.staging"));
    let target = state_path(state_dir);
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&staging)?;
        use std::io::Write;
        file.write_all(serde_json::to_string(state).unwrap_or_default().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&staging, &target)
    })();
    write.map_err(|err| format!("cannot publish link-monitor state: {err}"))
}

// ----------------------------------------------------------------
// The production monitor thread.
// ----------------------------------------------------------------

/// Whether `device` is a host netdev a probe can bind
/// to (and carrier can be read from).
fn host_netdev_exists(device: &str) -> bool {
    Path::new("/sys/class/net").join(device).exists()
}

/// Reads host carrier for `device`: `Some(true/false)`
/// from `/sys/class/net/<dev>/carrier`, `None` when
/// unreadable (unobserved — never excludes).
fn read_carrier(device: &str) -> Option<bool> {
    match std::fs::read_to_string(Path::new("/sys/class/net").join(device).join("carrier")) {
        Ok(text) => match text.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        },
        Err(_) => None,
    }
}

/// One family's main-table routes as the kernel reports
/// them (`ip -json route show table main`); empty on
/// any failure (nothing observed, never desired state).
fn main_table_routes(family: DefaultRouteFamily) -> Vec<crate::defaultroute::KernelRoute> {
    // Main table plus the forwarding VRF table
    // (F66): an enslaved cradle WAN's DHCP/RA
    // defaults land in the VRF table, not main.
    let mut routes = Vec::new();
    for table in ["main", crate::defaultroute::FORWARDING_VRF] {
        let mut command = std::process::Command::new("ip");
        if family.is_ipv6() {
            command.arg("-6");
        }
        let args: Vec<&str> = if table == "main" {
            vec!["-json", "route", "show", "table", "main"]
        } else {
            vec!["-json", "route", "show", "vrf", table]
        };
        if let Ok(output) = command.args(&args).output() {
            if output.status.success() {
                routes.extend(parse_kernel_routes(
                    &String::from_utf8_lossy(&output.stdout),
                    family,
                ));
            }
        }
    }
    routes
}

/// Folds one observer tick into the runtime overlay:
/// monitor verdicts (only where the probe could bind
/// to the candidate's host netdev — an unbound verdict
/// never actuates), carrier, and learned DHCP/RA/NM
/// gateways from the main table. Pure over its inputs
/// so the actuation rules are unit-tested; the thread
/// supplies the live observations. Returns the new
/// overlay and notes for verdicts that cannot actuate.
///
/// Carrier is read from the physical netdev the
/// candidate's dev_id resolves to (finding F61): on
/// VPP planes `host_interface` is the linux-cp tap,
/// whose carrier stays up while the physical link is
/// down, so reading it there never excludes a dead
/// WAN. The probe bind and the learned-gateway
/// observation stay on the host interface — the tap
/// is where DHCP/RA routes and probe egress live.
/// Resolution goes through the carrier feed's records
/// (interface map and AF-XDP list forms, finding F65):
/// a candidate bridged by the explicit map names no
/// real PCI device, so sysfs alone falls back to the
/// tap and exclusion never actuates. Only a candidate
/// that resolves through none of them (tunnel operator
/// defaults) falls back to the host interface, with a
/// note naming both; the thread reports each distinct
/// note once.
pub fn observe_runtime(
    plan: &EdgePlan,
    family_states: &BTreeMap<String, bool>,
    main_routes: &[crate::defaultroute::KernelRoute],
    bindable: &dyn Fn(&str) -> bool,
    carrier: &dyn Fn(&str) -> Option<bool>,
    carrier_config: &crate::carrier::CarrierFeedConfig,
) -> (RuntimeState, Vec<String>) {
    let mut runtime = RuntimeState::default();
    let mut notes = Vec::new();
    for candidate in &plan.default_routes {
        let host = candidate.host_interface.as_deref();
        if candidate.monitored {
            let key = monitor_key(&candidate.dev_id, candidate.family);
            match (family_states.get(&key), host) {
                (Some(up), Some(host)) if bindable(host) => {
                    runtime.monitor.insert(key, *up);
                }
                (Some(_), _) => {
                    notes.push(format!(
                        "default-route candidate {}: link-monitor verdict does not actuate — no host netdev to bind the probe to",
                        candidate.key()
                    ));
                }
                (None, _) => {}
            }
        }
        let carrier_dev = match carrier_config
            .host_netdev_for_candidate(&candidate.dev_id, &candidate.interface)
        {
            Some(netdev) => Some(netdev),
            None => {
                if let Some(host) = host {
                    notes.push(format!(
                        "default-route candidate {}: dev_id {} resolves to no physical netdev; carrier is observed on host interface {host} instead",
                        candidate.key(),
                        candidate.dev_id
                    ));
                }
                host.map(str::to_string)
            }
        };
        if let Some(dev) = carrier_dev {
            if let Some(up) = carrier(&dev) {
                runtime.carrier.insert(candidate.key(), up);
            }
        }
        if candidate.origin.learned() {
            match learned_gateway(candidate, main_routes) {
                Some(learned) => {
                    runtime.learned.insert(candidate.key(), learned);
                }
                None => {
                    // F67: a DHCP/RA default exists but
                    // no connected route covers its
                    // nexthop yet; name the withholding
                    // instead of silently not actuating.
                    if let Some(host) = host {
                        if let Some(route) = main_routes.iter().find(|route| {
                            route.family == candidate.family
                                && route.prefix == candidate.family.prefix()
                                && route.dev == host
                                && matches!(route.protocol.as_str(), "dhcp" | "ra")
                        }) {
                            notes.push(format!(
                                "default-route candidate {}: learned gateway {} on {host} withheld — no connected route covers it yet (lease address not landed)",
                                candidate.key(),
                                route.nexthop.as_deref().unwrap_or("?")
                            ));
                        }
                    }
                }
            }
        }
    }
    (runtime, notes)
}

/// Spawns the production link-monitor / default-route
/// observer thread: every [`TICK`] it re-reads the
/// persisted applied state from `state_dir`, runs one
/// monitor cycle, publishes the reports, and folds
/// monitor verdicts, carrier and learned gateways into
/// the default-route runtime overlay. When the overlay
/// (or, on the kernel plane, the mirrored main-table
/// route set) changes, it asks the sync engine to
/// re-converge — it never writes a route itself (the
/// single-applier rule). The file target and
/// `simulate` never start it.
pub fn spawn_link_monitor(
    engine: std::sync::Arc<SyncEngine>,
    state_dir: PathBuf,
    carrier_config: crate::carrier::CarrierFeedConfig,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let applier = match Applier::new(&state_dir) {
            Ok(applier) => applier,
            Err(err) => {
                eprintln!("link monitor: cannot open state dir: {err}");
                return;
            }
        };
        let mut monitor = LinkMonitor::new(IcmpProbe::new());
        let mut published = String::new();
        let mut last_runtime: Option<RuntimeState> = None;
        let mut last_mirror = String::new();
        let mut noted: Vec<String> = Vec::new();
        loop {
            match applier.applied_state() {
                Ok(Some(state)) => {
                    let reports = monitor.cycle(&state.plan);
                    let serialized = serde_json::to_string(&reports).unwrap_or_default();
                    if serialized != published {
                        match save_link_state(&state_dir, &reports) {
                            Ok(()) => published = serialized,
                            Err(err) => eprintln!("link monitor: {err}"),
                        }
                    }
                    if !state.plan.default_routes.is_empty() {
                        let mut main_routes = main_table_routes(DefaultRouteFamily::Ipv4);
                        main_routes.extend(main_table_routes(DefaultRouteFamily::Ipv6));
                        let (runtime, notes) = observe_runtime(
                            &state.plan,
                            monitor.family_states(),
                            &main_routes,
                            &host_netdev_exists,
                            &read_carrier,
                            &carrier_config,
                        );
                        for note in &notes {
                            if !noted.contains(note) {
                                eprintln!("link monitor: {note}");
                                noted.push(note.clone());
                            }
                        }
                        // Kernel forwarding mirrors the
                        // main table's non-default routes;
                        // a change there re-converges too.
                        let mirror = if state.plan.forwarding_interfaces.is_empty() {
                            String::new()
                        } else {
                            format!("{main_routes:?}")
                        };
                        let changed =
                            last_runtime.as_ref() != Some(&runtime) || mirror != last_mirror;
                        if changed {
                            if let Err(err) = save_runtime_state(&state_dir, &runtime) {
                                eprintln!("link monitor: cannot save runtime overlay: {err}");
                            }
                            last_runtime = Some(runtime);
                            last_mirror = mirror;
                            // F61: an overlay/mirror-only
                            // change leaves the request set
                            // identical, so this must not go
                            // through resync — its empty-diff
                            // Noop never reaches the candidate
                            // convergence.
                            if let Err(err) = engine.reconverage_runtime() {
                                eprintln!("link monitor: re-convergence failed: {err}");
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    eprintln!("link monitor: cannot read applied state: {err}");
                }
            }
            std::thread::sleep(TICK);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edge::{EdgePlan, LinkMonitorDef, LinkMonitorKind, MonitoredLink};
    use std::collections::VecDeque;

    /// A probe with scripted per-address outcomes; an
    /// address with no scripted outcome left never
    /// replies.
    #[derive(Default)]
    struct FakeProbe {
        script: HashMap<IpAddr, VecDeque<Option<Duration>>>,
        calls: Vec<IpAddr>,
    }

    impl FakeProbe {
        fn scripted(mut self, address: &str, outcomes: &[Option<u64>]) -> Self {
            self.script.insert(
                address.parse().unwrap(),
                outcomes
                    .iter()
                    .map(|o| o.map(Duration::from_millis))
                    .collect(),
            );
            self
        }
    }

    impl ProbeTransport for FakeProbe {
        fn probe(
            &mut self,
            target: IpAddr,
            _scope: Option<&str>,
            _timeout: Duration,
        ) -> Option<Duration> {
            self.calls.push(target);
            self.script
                .get_mut(&target)
                .and_then(VecDeque::pop_front)
                .flatten()
        }
    }

    fn icmp_def(id: &str, targets: &[&str], attempts: u64, threshold: u64) -> LinkMonitorDef {
        LinkMonitorDef {
            id: id.to_string(),
            kind: LinkMonitorKind::Icmp,
            targets: targets.iter().map(|t| t.to_string()).collect(),
            timeout_ms: 500,
            attempts,
            threshold,
        }
    }

    fn link(dev_id: &str, monitor_id: Option<&str>) -> MonitoredLink {
        MonitoredLink {
            dev_id: dev_id.to_string(),
            ifname: "GigabitEthernet0/8/0".to_string(),
            monitor_id: monitor_id.map(str::to_string),
        }
    }

    fn plan(defs: Vec<LinkMonitorDef>, links: Vec<MonitoredLink>) -> EdgePlan {
        EdgePlan {
            link_monitors: defs,
            monitored_links: links,
            ..EdgePlan::default()
        }
    }

    #[test]
    fn fresh_link_is_optimistically_connected() {
        let mut monitor = LinkMonitor::new(FakeProbe::default());
        let plan = plan(
            vec![icmp_def("m1", &["10.0.0.1"], 3, 2)],
            vec![link("pci:1", Some("m1"))],
        );
        // No scripted replies: the first probe fails,
        // but one failure is below the threshold of 2.
        let reports = monitor.cycle(&plan);
        let report = &reports["pci:1"];
        assert!(report.connected);
        assert_eq!(report.rtt, 0.0);
        assert_eq!(report.ifname, "GigabitEthernet0/8/0");
    }

    #[test]
    fn link_goes_down_after_threshold_failures_and_recovers() {
        let probe =
            FakeProbe::default().scripted("10.0.0.1", &[None, None, Some(40), Some(40), Some(40)]);
        let mut monitor = LinkMonitor::new(probe);
        let plan = plan(
            vec![icmp_def("m1", &["10.0.0.1"], 3, 2)],
            vec![link("pci:1", Some("m1"))],
        );
        assert!(monitor.cycle(&plan)["pci:1"].connected);
        // Second failure: the window is [ok, fail, fail]
        // — 2 failures reach the threshold.
        assert!(!monitor.cycle(&plan)["pci:1"].connected);
        // One success is not enough to come back...
        assert!(!monitor.cycle(&plan)["pci:1"].connected);
        // ...the second success reaches the threshold.
        let report = monitor.cycle(&plan)["pci:1"].clone();
        assert!(report.connected);
        assert!(report.rtt > 0.0);
    }

    #[test]
    fn any_target_up_keeps_the_link_connected() {
        let probe = FakeProbe::default()
            .scripted("10.0.0.1", &[None, None, None])
            .scripted("10.0.0.2", &[Some(10), Some(10), Some(10)]);
        let mut monitor = LinkMonitor::new(probe);
        let plan = plan(
            vec![icmp_def("m1", &["10.0.0.1", "10.0.0.2"], 3, 2)],
            vec![link("pci:1", Some("m1"))],
        );
        // Round-robin: target .1 fails twice (down),
        // target .2 keeps answering — the link stays up.
        for _ in 0..4 {
            assert!(monitor.cycle(&plan)["pci:1"].connected);
        }
    }

    #[test]
    fn defaults_apply_without_a_named_definition() {
        let mut monitor = LinkMonitor::new(FakeProbe::default());
        let plan = plan(vec![], vec![link("pci:1", None)]);
        let reports = monitor.cycle(&plan);
        assert!(reports["pci:1"].connected);
        // The built-in defaults probe one target per
        // family per tick (F60).
        assert_eq!(
            monitor.probe.calls,
            vec![
                "1.1.1.1".parse::<IpAddr>().unwrap(),
                "2606:4700:4700::1111".parse::<IpAddr>().unwrap()
            ]
        );
        assert!(monitor.family_states()[&monitor_key("pci:1", DefaultRouteFamily::Ipv6)]);
    }

    #[test]
    fn unknown_monitor_id_falls_back_to_defaults() {
        let mut monitor = LinkMonitor::new(FakeProbe::default());
        let plan = plan(vec![], vec![link("pci:1", Some("missing"))]);
        monitor.cycle(&plan);
        assert_eq!(monitor.probe.calls.len(), 2);
        assert_eq!(monitor.probe.calls[0], "1.1.1.1".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn http_definitions_are_not_probed() {
        let mut monitor = LinkMonitor::new(FakeProbe::default());
        let plan = plan(
            vec![LinkMonitorDef {
                id: "web".to_string(),
                kind: LinkMonitorKind::Http,
                targets: vec!["https://example.com".to_string()],
                timeout_ms: 500,
                attempts: 3,
                threshold: 2,
            }],
            vec![link("pci:1", Some("web"))],
        );
        let reports = monitor.cycle(&plan);
        assert!(reports.is_empty());
        assert!(monitor.probe.calls.is_empty());
    }

    #[test]
    fn retracted_links_leave_the_reports() {
        let mut monitor = LinkMonitor::new(FakeProbe::default());
        let with = plan(
            vec![icmp_def("m1", &["10.0.0.1"], 3, 2)],
            vec![link("pci:1", Some("m1"))],
        );
        assert_eq!(monitor.cycle(&with).len(), 1);
        let without = plan(vec![], vec![]);
        assert!(monitor.cycle(&without).is_empty());
        // Re-adding starts optimistic again (the
        // tracker was forgotten with the retraction).
        assert!(monitor.cycle(&with)["pci:1"].connected);
    }

    #[test]
    fn configuration_change_resets_the_windows() {
        let probe = FakeProbe::default().scripted("10.0.0.1", &[None, None, None]);
        let mut monitor = LinkMonitor::new(probe);
        let strict = plan(
            vec![icmp_def("m1", &["10.0.0.1"], 3, 2)],
            vec![link("pci:1", Some("m1"))],
        );
        monitor.cycle(&strict);
        assert!(!monitor.cycle(&strict)["pci:1"].connected);
        // Same id, relaxed threshold: the tracker
        // restarts optimistic instead of carrying the
        // down state over.
        let relaxed = plan(
            vec![icmp_def("m1", &["10.0.0.1"], 5, 4)],
            vec![link("pci:1", Some("m1"))],
        );
        assert!(monitor.cycle(&relaxed)["pci:1"].connected);
    }

    #[test]
    fn state_file_round_trips() {
        let dir =
            std::env::temp_dir().join(format!("reflexion-linkmonitor-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = BTreeMap::new();
        state.insert(
            "pci:0000:00:08.0".to_string(),
            LinkReport {
                ifname: "GigabitEthernet0/8/0".to_string(),
                rtt: 12.5,
                drop_rate: 33.33,
                connected: true,
            },
        );
        save_link_state(&dir, &state).unwrap();
        assert_eq!(load_link_state(&dir), state);
        // A missing file loads as empty.
        let empty = dir.join("absent");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(load_link_state(&empty).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn observer_actuates_only_bindable_verdicts_and_learns_gateways() {
        use crate::defaultroute::{DefaultRouteCandidate, DefaultRouteOrigin};
        let candidate =
            |family, origin, nexthop: Option<&str>, host: Option<&str>| DefaultRouteCandidate {
                family,
                origin,
                dev_id: "wan1".to_string(),
                nexthop: nexthop.map(str::to_string),
                interface: "wan1-if".to_string(),
                host_interface: host.map(str::to_string),
                metric: 100,
                monitor_id: None,
                monitored: true,
            };
        let mut plan = plan(vec![], vec![]);
        plan.default_routes = vec![
            candidate(
                DefaultRouteFamily::Ipv4,
                DefaultRouteOrigin::Dhcp,
                None,
                Some("wan1-host"),
            ),
            candidate(
                DefaultRouteFamily::Ipv6,
                DefaultRouteOrigin::StaticWan,
                Some("fe80::1"),
                None,
            ),
        ];
        let mut states = BTreeMap::new();
        states.insert(monitor_key("wan1", DefaultRouteFamily::Ipv4), false);
        states.insert(monitor_key("wan1", DefaultRouteFamily::Ipv6), false);
        let main = parse_kernel_routes(
            r#"[{"dst":"default","gateway":"203.0.113.1","dev":"wan1-host","protocol":"dhcp","metric":100},{"dst":"203.0.113.0/24","dev":"wan1-host","protocol":"kernel","scope":"link"}]"#,
            DefaultRouteFamily::Ipv4,
        );
        let sys = tempfile::tempdir().unwrap();
        let config = crate::carrier::CarrierFeedConfig {
            af_xdp_interfaces: Vec::new(),
            interface_map: Vec::new(),
            sys_root: sys.path().to_path_buf(),
        };
        let (runtime, notes) = observe_runtime(
            &plan,
            &states,
            &main,
            &|host| host == "wan1-host",
            &|host| (host == "wan1-host").then_some(true),
            &config,
        );
        // Bindable IPv4 verdict actuates; unbindable
        // IPv6 verdict is noted, never recorded.
        assert!(!runtime.monitor[&monitor_key("wan1", DefaultRouteFamily::Ipv4)]);
        assert!(!runtime
            .monitor
            .contains_key(&monitor_key("wan1", DefaultRouteFamily::Ipv6)));
        // The unbindable-verdict note, plus the F61
        // carrier fallback note: dev_id "wan1" names no
        // netdev under the empty sysfs, so carrier
        // falls back to the host interface by name.
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().any(|note| note.contains("does not actuate")));
        assert!(notes
            .iter()
            .any(|note| note.contains("wan1") && note.contains("wan1-host")));
        assert_eq!(runtime.learned.len(), 1);
        assert_eq!(
            runtime.learned.values().next().unwrap().nexthop,
            "203.0.113.1"
        );
        assert_eq!(runtime.carrier.len(), 1);
        assert!(runtime.carrier.values().next().unwrap());
    }

    #[test]
    fn carrier_is_read_from_the_physical_netdev_not_the_tap() {
        // F61: on VPP planes host_interface is the
        // linux-cp tap, whose carrier stays up while
        // the physical link is down. The observer must
        // resolve the candidate's pci: dev_id through
        // sysfs and read the physical netdev's carrier;
        // the learned gateway still comes from the tap.
        use crate::defaultroute::{DefaultRouteCandidate, DefaultRouteOrigin};
        let sys = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(sys.path().join("bus/pci/devices/0000:00:08.0/net/wan-phys"))
            .unwrap();
        std::fs::create_dir_all(sys.path().join("class/net/wan-phys")).unwrap();
        let mut plan = plan(vec![], vec![]);
        plan.default_routes = vec![DefaultRouteCandidate {
            family: DefaultRouteFamily::Ipv4,
            origin: DefaultRouteOrigin::Dhcp,
            dev_id: "pci:0000:00:08.0".to_string(),
            nexthop: None,
            interface: "GigabitEthernet0/8/0".to_string(),
            host_interface: Some("vpp0".to_string()),
            metric: 100,
            monitor_id: None,
            monitored: false,
        }];
        let main = parse_kernel_routes(
            r#"[{"dst":"default","gateway":"203.0.113.1","dev":"vpp0","protocol":"dhcp","metric":100},{"dst":"203.0.113.0/24","dev":"vpp0","protocol":"kernel","scope":"link"}]"#,
            DefaultRouteFamily::Ipv4,
        );
        let (runtime, notes) = observe_runtime(
            &plan,
            &BTreeMap::new(),
            &main,
            &|_| true,
            // The tap reads up, the physical link down.
            &|dev| match dev {
                "vpp0" => Some(true),
                "wan-phys" => Some(false),
                _ => None,
            },
            &crate::carrier::CarrierFeedConfig {
                af_xdp_interfaces: Vec::new(),
                interface_map: Vec::new(),
                sys_root: sys.path().to_path_buf(),
            },
        );
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(runtime.carrier.len(), 1);
        assert!(
            !runtime.carrier.values().next().unwrap(),
            "physical carrier down must exclude the candidate (F61)"
        );
        assert_eq!(
            runtime.learned.values().next().unwrap().nexthop,
            "203.0.113.1",
            "learned gateway observation stays on the tap"
        );
    }

    #[test]
    fn carrier_resolves_through_the_interface_map_bridge() {
        // F65: the lab shape — dev_id names no real PCI
        // device and the explicit interface map bridges
        // it to the VPP name. The observer must read the
        // bridged netdev's carrier, not the tap's.
        use crate::defaultroute::{DefaultRouteCandidate, DefaultRouteOrigin};
        let sys = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(sys.path().join("class/net/p6-wan-a")).unwrap();
        let mut plan = plan(vec![], vec![]);
        plan.default_routes = [DefaultRouteFamily::Ipv4, DefaultRouteFamily::Ipv6]
            .into_iter()
            .map(|family| DefaultRouteCandidate {
                family,
                origin: DefaultRouteOrigin::StaticWan,
                dev_id: "pci:0000:00:08.00".to_string(),
                nexthop: Some("10.10.1.2".to_string()),
                interface: "p6-wan-a/0".to_string(),
                host_interface: Some("vpp0".to_string()),
                metric: 100,
                monitor_id: None,
                monitored: false,
            })
            .collect();
        let config = crate::carrier::CarrierFeedConfig {
            af_xdp_interfaces: vec!["p6-wan-a".to_string()],
            interface_map: vec![("pci:0000:00:08.00".to_string(), "p6-wan-a/0".to_string())],
            sys_root: sys.path().to_path_buf(),
        };
        let (runtime, notes) = observe_runtime(
            &plan,
            &BTreeMap::new(),
            &[],
            &|_| true,
            &|dev| match dev {
                "vpp0" => Some(true),
                "p6-wan-a" => Some(false),
                _ => None,
            },
            &config,
        );
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(runtime.carrier.len(), 2);
        assert!(
            runtime.carrier.values().all(|up| !up),
            "bridged physical carrier down must exclude both families (F65)"
        );
    }
}
