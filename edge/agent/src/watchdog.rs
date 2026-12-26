// SPDX-License-Identifier: AGPL-3.0-or-later
//! The VPP-restart re-application watchdog (ED-13;
//! design section 2: "when the agent detects an abnormal
//! VPP termination it re-applies its saved plan" — the
//! original's watchdog + `_restore_vpp` equivalent).
//!
//! Shape, following the original where the architecture
//! allows and diverging where it does not:
//!
//! - The original ticked a thread that checked the VPP
//!   *process* (`pidof vpp_main`) and, on death, stopped
//!   VPP itself, cleaned its derived-state DBs and
//!   injected a `start-router` request. Here, process
//!   supervision belongs to systemd (design section 2),
//!   so the watchdog never starts or stops VPP: it
//!   watches the **VPP API socket** and, on detecting a
//!   restart, re-applies the saved plan as a full sync
//!   through the sync engine (which owns the real
//!   target; its target mutex serialises the restore
//!   against channel-driven syncs).
//! - Detection has two triggers. The primary one is the
//!   socket itself: a probe (a `sw_interface_dump` over
//!   a dedicated binary-API connection) that fails and
//!   later succeeds again is a restart. The second
//!   covers a restart so fast the socket never stays
//!   down across a poll, and a VPP that booted empty
//!   before the agent started (the device-reboot case):
//!   the applied plan's agent-created interfaces
//!   (GRE / VXLAN tunnels, loopbacks beyond `loop0` —
//!   objects VPP never creates at startup) are expected
//!   in the dump; if a saved plan implies them and none
//!   is present, VPP's state is gone.
//! - The af-packet variant (ED-18a step 4, design
//!   section 5): a saved plan on
//!   `vpp-dpdk-afpacket-wan` expects its af-packet
//!   interfaces in VPP by name. VPP returning without
//!   them — the startup exec did not run, the plugin
//!   is not loaded — is the named
//!   `af-packet-unverified` error state, never a
//!   silent partial restore: no restore is attempted
//!   while an expected interface is absent, the state
//!   is logged by name with the missing interfaces
//!   and the remedy, and the restore runs when they
//!   return (or, when the interfaces are present but
//!   the restore's pre-flight refuses — qdisc bypass
//!   enabled or unproven — when VPP next restarts).
//!   The bypass proof itself stays where step 2 put
//!   it: the restore is a full sync, whose pre-flight
//!   re-verifies existence and bypass-off before
//!   anything is programmed, so a restore can never
//!   partially re-apply around a missing or
//!   bypassing WAN interface.
//! - Loop protection: one restore episode gets at most
//!   [`MAX_ATTEMPTS`] attempts with exponential backoff;
//!   after that the watchdog stalls (logging the
//!   give-up) and only a fresh down→up transition
//!   re-arms it. A restore is the engine's full sync of
//!   the *current* saved request set, so a restore
//!   triggered by a stale observation converges to the
//!   current plan, never to a superseded one.
//!
//! The state machine ([`Watchdog`]) is pure — probe
//! outcomes in, actions and log lines out — and the
//! production driver ([`spawn_vpp_watchdog`]) is a thin
//! thread over it, mirroring the quality monitor's
//! shape (own connection, persisted state re-read per
//! tick, never synchronous IO in the channel-loop task).
//! It runs only on the `--target real` VPP daemon path:
//! the file target has no dataplane to restore, and
//! kernel/cradle planes have no VPP.

use crate::afpacket::PREFLIGHT_REFUSAL;
use crate::applier::Applier;
use crate::edge::{DataPlane, EdgePlan};
use crate::fwabf::{ApiTransport, FwabfTransport};
use crate::sync::SyncEngine;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The watchdog's poll interval. VPP's socket is
/// removed on shutdown and recreated on startup, so a
/// restart cannot normally hide inside one interval;
/// the marker check below covers the residue.
pub const POLL: Duration = Duration::from_secs(2);

/// Restore attempts per episode before the watchdog
/// stalls until the next down→up transition.
pub const MAX_ATTEMPTS: u32 = 5;

/// Backoff between restore attempts, in ticks
/// (attempt `n` waits `BACKOFF_TICKS[n-1]` ticks after
/// failing): roughly 6 s, 10 s, 20 s, 40 s at [`POLL`].
const BACKOFF_TICKS: [u64; 4] = [3, 5, 10, 20];

/// One probe of the VPP API socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// The socket answered a `sw_interface_dump`; the
    /// payload is the interface names.
    Up(Vec<String>),
    /// The socket did not answer (missing, refused,
    /// wedged); the payload is the failure, for the log.
    Down(String),
}

/// What the driver must do after a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing this tick.
    None,
    /// Run one restore attempt now and report its
    /// outcome back through
    /// [`Watchdog::on_restore`].
    Restore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Healthy,
    Down,
    Restoring,
    Stalled,
    /// The named ED-18a error state (design section
    /// 5): VPP is up but the saved plan's af-packet
    /// interfaces are missing, or the restore's
    /// pre-flight refused them (bypass enabled or
    /// unproven). No restore is attempted from here
    /// until the interfaces return or VPP restarts.
    AfPacketUnverified,
}

/// What the saved plan expects to find in VPP,
/// re-derived per tick so plan changes are followed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expectations {
    /// Agent-created interface markers (prefixes):
    /// GRE / VXLAN tunnels, loopbacks beyond `loop0`.
    pub markers: Vec<String>,
    /// The af-packet WAN interfaces' VPP names
    /// (exact), on the ED-18a hybrid plane only.
    pub af_packet: Vec<String>,
}

/// The watchdog state machine. Pure: the driver feeds
/// one [`ProbeOutcome`] per tick (with the interface
/// markers the saved plan currently implies) and drains
/// [`Watchdog::take_log`] for the journal lines.
pub struct Watchdog {
    state: State,
    tick: u64,
    attempts: u32,
    next_attempt_tick: u64,
    markers_present: bool,
    /// The expected af-packet interfaces absent at the
    /// last Up tick, in expectation order.
    af_missing: Vec<String>,
    /// Whether leaving
    /// [`State::AfPacketUnverified`] may happen on
    /// the interfaces' return alone. True when the
    /// state was entered for absence; false when the
    /// interfaces were present but the restore's
    /// pre-flight refused them (bypass), where only
    /// a VPP restart — the operator fixing the
    /// creation exec — re-arms the restore, so a
    /// present-but-refused interface cannot spin a
    /// restore/refusal loop.
    af_exit_on_return: bool,
    log: Vec<String>,
}

impl Default for Watchdog {
    fn default() -> Self {
        Watchdog::new()
    }
}

impl Watchdog {
    /// A watchdog in the healthy state, with no probe
    /// observed yet.
    pub fn new() -> Self {
        Watchdog {
            state: State::Healthy,
            tick: 0,
            attempts: 0,
            next_attempt_tick: 0,
            markers_present: false,
            af_missing: Vec::new(),
            af_exit_on_return: false,
            log: Vec::new(),
        }
    }

    /// Drains the journal lines accumulated since the
    /// last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Whether any of the plan-implied `markers` is
    /// present among the dumped interface `names`.
    fn any_marker(names: &[String], markers: &[String]) -> bool {
        markers.iter().any(|marker| {
            names
                .iter()
                .any(|name| name == marker || name.starts_with(marker.as_str()))
        })
    }

    /// The expected af-packet interfaces absent from
    /// the dumped `names`, in expectation order.
    fn af_missing_from(names: &[String], expected: &[String]) -> Vec<String> {
        expected
            .iter()
            .filter(|want| !names.iter().any(|name| name == *want))
            .cloned()
            .collect()
    }

    /// Enters the named `af-packet-unverified` error
    /// state for the absent interfaces `missing`
    /// (design section 5): logged by name, with the
    /// remedy, and no restore attempted — a partial
    /// restore around a missing WAN interface is the
    /// one outcome this state exists to prevent.
    fn enter_af_unverified(&mut self, missing: Vec<String>, context: &str) -> Action {
        self.state = State::AfPacketUnverified;
        self.attempts = 0;
        self.af_exit_on_return = true;
        self.log.push(format!(
            "vpp watchdog: af-packet-unverified error state: {context} \
             af-packet interface(s) {} are missing from VPP; no partial \
             restore attempted — check af_packet_plugin.so is enabled \
             and the startup exec (/etc/vpp/af-packet-wan.conf) creates \
             them with qdisc-bypass-disable; the saved plan will be \
             restored when they return",
            missing.join(", ")
        ));
        self.af_missing = missing;
        Action::None
    }

    /// Feeds one tick. `expectations` are what the
    /// *current* saved plan expects in VPP (empty when
    /// there is no saved plan); they are re-derived per
    /// tick so plan changes are followed.
    pub fn on_tick(&mut self, outcome: &ProbeOutcome, expectations: &Expectations) -> Action {
        self.tick += 1;
        let markers = &expectations.markers;
        // The af-packet absence observed this tick,
        // remembered for the restore-refusal
        // classification in `on_restore`.
        if let ProbeOutcome::Up(names) = outcome {
            self.af_missing = Self::af_missing_from(names, &expectations.af_packet);
        }
        match self.state {
            State::Healthy => match outcome {
                ProbeOutcome::Down(why) => {
                    self.state = State::Down;
                    self.log.push(format!(
                        "vpp watchdog: VPP API socket stopped answering ({why}); \
                         watching for its return"
                    ));
                    Action::None
                }
                ProbeOutcome::Up(names) => {
                    if !self.af_missing.is_empty() {
                        // VPP is up without the WAN
                        // interfaces the saved plan
                        // schedules on: the named error
                        // state, whether this is an empty
                        // boot, a restart the poll missed,
                        // or an interface deleted under a
                        // running VPP. This is also the
                        // detection a plan with no tunnel
                        // markers otherwise lacked.
                        let missing = std::mem::take(&mut self.af_missing);
                        return self
                            .enter_af_unverified(missing, "VPP is up but the applied plan's");
                    }
                    let present = Self::any_marker(names, markers);
                    let empty_boot =
                        !markers.is_empty() && !present && (self.markers_present || self.tick == 1);
                    self.markers_present = present;
                    if empty_boot {
                        self.log.push(
                            "vpp watchdog: VPP is up but the applied plan's \
                             agent-created interfaces are gone (empty boot or a \
                             restart the socket poll missed); restoring the saved plan"
                                .to_string(),
                        );
                        self.begin_restore()
                    } else {
                        Action::None
                    }
                }
            },
            State::Down => match outcome {
                ProbeOutcome::Down(_) => Action::None,
                ProbeOutcome::Up(_) => {
                    if !self.af_missing.is_empty() {
                        let missing = std::mem::take(&mut self.af_missing);
                        return self.enter_af_unverified(
                            missing,
                            "VPP API socket is answering again but the saved plan's",
                        );
                    }
                    self.log.push(
                        "vpp watchdog: VPP API socket is answering again; \
                         restoring the saved plan"
                            .to_string(),
                    );
                    self.begin_restore()
                }
            },
            State::Restoring => {
                match outcome {
                    ProbeOutcome::Down(why) => {
                        // VPP died again mid-episode: the
                        // next return starts the next
                        // attempt on the same budget.
                        self.state = State::Down;
                        self.log.push(format!(
                            "vpp watchdog: VPP went down again during a restore \
                             episode ({why})"
                        ));
                        return Action::None;
                    }
                    ProbeOutcome::Up(names) => {
                        self.markers_present = Self::any_marker(names, markers);
                        if !self.af_missing.is_empty() {
                            let missing = std::mem::take(&mut self.af_missing);
                            return self.enter_af_unverified(
                                missing,
                                "during a restore episode the saved plan's",
                            );
                        }
                    }
                }
                if self.tick >= self.next_attempt_tick {
                    Action::Restore
                } else {
                    Action::None
                }
            }
            State::Stalled => match outcome {
                ProbeOutcome::Down(why) => {
                    // A fresh crash re-arms the watchdog
                    // with a new attempt budget.
                    self.state = State::Down;
                    self.attempts = 0;
                    self.log.push(format!(
                        "vpp watchdog: VPP went down again ({why}); restore \
                         attempts re-armed"
                    ));
                    Action::None
                }
                ProbeOutcome::Up(_) => {
                    if !self.af_missing.is_empty() {
                        let missing = std::mem::take(&mut self.af_missing);
                        return self.enter_af_unverified(missing, "the saved plan's");
                    }
                    Action::None
                }
            },
            State::AfPacketUnverified => match outcome {
                ProbeOutcome::Down(why) => {
                    // A VPP restart is the operator's
                    // remedy path (fixed exec, plugin
                    // enabled): re-arm like a fresh
                    // crash, and the return is judged
                    // again from Down.
                    self.state = State::Down;
                    self.attempts = 0;
                    self.af_exit_on_return = false;
                    self.log.push(format!(
                        "vpp watchdog: VPP went down from the \
                         af-packet-unverified error state ({why}); restore \
                         re-armed for its return"
                    ));
                    Action::None
                }
                ProbeOutcome::Up(_) => {
                    if expectations.af_packet.is_empty() {
                        // The saved plan no longer expects
                        // af-packet interfaces (plane
                        // switch converged, plan removed):
                        // the error state has nothing left
                        // to guard.
                        self.state = State::Healthy;
                        self.af_exit_on_return = false;
                        self.log.push(
                            "vpp watchdog: af-packet-unverified error state \
                             cleared: the saved plan no longer expects \
                             af-packet interfaces"
                                .to_string(),
                        );
                        return Action::None;
                    }
                    if self.af_missing.is_empty() && self.af_exit_on_return {
                        self.af_exit_on_return = false;
                        self.log.push(
                            "vpp watchdog: af-packet interface(s) are back in \
                             VPP; restoring the saved plan (the restore's \
                             pre-flight re-verifies qdisc bypass before \
                             anything is programmed)"
                                .to_string(),
                        );
                        return self.begin_restore();
                    }
                    Action::None
                }
            },
        }
    }

    fn begin_restore(&mut self) -> Action {
        self.state = State::Restoring;
        self.attempts = 1;
        Action::Restore
    }

    /// Reports the outcome of the restore attempt the
    /// driver just ran.
    pub fn on_restore(&mut self, result: &Result<bool, String>) {
        match result {
            Ok(restored) => {
                self.log.push(if *restored {
                    "vpp watchdog: saved plan restored (full sync)".to_string()
                } else {
                    "vpp watchdog: no saved plan to restore".to_string()
                });
                self.state = State::Healthy;
                self.attempts = 0;
            }
            Err(why) => {
                if why.contains(PREFLIGHT_REFUSAL) {
                    // The restore's pre-flight refused
                    // the af-packet WAN state (missing
                    // interface, qdisc bypass enabled
                    // or unproven, list disagreement):
                    // the named error state, not a
                    // retryable generic failure and
                    // never a partial restore — the
                    // pre-flight runs before anything
                    // is programmed. Exit on the
                    // interfaces' return only when
                    // absence is what was observed;
                    // present-but-refused waits for a
                    // VPP restart (see
                    // `af_exit_on_return`).
                    self.state = State::AfPacketUnverified;
                    self.af_exit_on_return = !self.af_missing.is_empty();
                    self.attempts = 0;
                    self.log.push(format!(
                        "vpp watchdog: af-packet-unverified error state: the \
                         restore's af-packet pre-flight refused ({why}); no \
                         partial restore was applied — fix the af-packet WAN \
                         state (startup exec, qdisc-bypass-disable, \
                         edge_af_packet_wan_interfaces) and restart VPP, or \
                         return the missing interface(s) to VPP"
                    ));
                    return;
                }
                if self.attempts >= MAX_ATTEMPTS {
                    self.state = State::Stalled;
                    self.log.push(format!(
                        "vpp watchdog: restore failed ({why}); giving up after \
                         {MAX_ATTEMPTS} attempts — will retry on the next VPP \
                         restart"
                    ));
                } else {
                    let wait = BACKOFF_TICKS[(self.attempts - 1) as usize];
                    self.next_attempt_tick = self.tick + wait;
                    self.log.push(format!(
                        "vpp watchdog: restore attempt {} failed ({why}); retrying \
                         in {}s",
                        self.attempts,
                        wait * POLL.as_secs()
                    ));
                    self.attempts += 1;
                    self.state = State::Restoring;
                }
            }
        }
    }
}

/// The interface markers a plan implies: the
/// agent-created interface kinds VPP never creates at
/// startup. Derived from the plan's `vpp_cli` create
/// lines, which name them deterministically: GRE
/// tunnels (`gre<N>`), VXLAN tunnels
/// (`vxlan_tunnel<N>`) and loopbacks beyond the first
/// (`loop1`, `loop2`, ...; `loop0` is excluded — it is
/// also VPP's own convention). Prefixes are returned:
/// membership is a prefix test.
pub fn plan_markers(plan: &EdgePlan) -> Vec<String> {
    let mut markers = Vec::new();
    for line in &plan.vpp_cli {
        // A tunnel delete is the create form plus a
        // trailing `del` (patch 118); it implies no
        // surviving interface and must not marker one.
        if line.starts_with("create gre tunnel") && !line.ends_with(" del") {
            markers.push("gre".to_string());
        } else if line.starts_with("create vxlan tunnel") && !line.ends_with(" del") {
            markers.push("vxlan_tunnel".to_string());
        } else if let Some(instance) = line
            .strip_prefix("create loopback interface instance ")
            .and_then(|rest| rest.trim().parse::<u32>().ok())
        {
            if instance >= 1 {
                markers.push(format!("loop{instance}"));
            }
        }
    }
    markers.sort();
    markers.dedup();
    markers
}

/// The af-packet WAN interfaces a plan expects in
/// VPP, by VPP name (ED-18a step 4): on the hybrid
/// plane, every type-`WAN` DPDK-style interface's
/// resolved name — the name translation resolved
/// through the `af_packet_dump` chain when the plan
/// was applied (step 2), never an assumed spelling.
/// A kernel-owned WAN (LTE/WiFi) is not an af-packet
/// candidate and expects nothing. Any other plane
/// expects nothing: leaving the variant must never
/// be blocked by the state it is leaving.
pub fn plan_af_packet_interfaces(plan: &EdgePlan) -> Vec<String> {
    if plan.dataplane != DataPlane::VppDpdkAfPacketWan {
        return Vec::new();
    }
    let mut names: Vec<String> = plan
        .physical_interfaces
        .iter()
        .filter(|iface| iface.iface_type == "WAN" && !iface.kernel_owned)
        .map(|iface| iface.resolved_name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Everything a plan expects to find in VPP: the
/// agent-created markers plus, on the hybrid plane,
/// the af-packet WAN interfaces.
pub fn plan_expectations(plan: &EdgePlan) -> Expectations {
    Expectations {
        markers: plan_markers(plan),
        af_packet: plan_af_packet_interfaces(plan),
    }
}

// ----------------------------------------------------------------
// The production driver.
// ----------------------------------------------------------------

/// The probe seam (a fake stands in for the socket in
/// tests of the driver loop's glue).
pub trait VppProbe: Send {
    /// One `sw_interface_dump` over the probe's own
    /// connection.
    fn probe(&mut self) -> ProbeOutcome;
}

impl VppProbe for ApiTransport {
    fn probe(&mut self) -> ProbeOutcome {
        match self.interfaces() {
            Ok(interfaces) => {
                ProbeOutcome::Up(interfaces.into_iter().map(|(_, name)| name).collect())
            }
            Err(err) => ProbeOutcome::Down(err.to_string()),
        }
    }
}

/// The restore seam: re-applies the saved plan.
pub trait PlanRestorer: Send {
    /// What the current saved plan expects in VPP
    /// (re-read per tick, so plan changes are followed).
    fn expectations(&mut self) -> Expectations;
    /// One full-sync restore of the saved request set.
    /// `Ok(true)` = a plan was restored, `Ok(false)` =
    /// there is no saved plan (a successful no-op).
    fn restore(&mut self) -> Result<bool, String>;
}

/// The production restorer: the shared sync engine
/// plus a state reader for the markers. The engine's
/// own applier and this reader read the same
/// `applied.json`; restores go through the engine, so
/// the applied state stays the engine's to save.
pub struct EngineRestorer {
    engine: Arc<SyncEngine>,
    applier: Applier,
}

impl EngineRestorer {
    /// A restorer over the daemon's shared `engine`,
    /// reading the applied state from `state_dir`.
    pub fn new(engine: Arc<SyncEngine>, state_dir: &std::path::Path) -> Result<Self, String> {
        let applier = Applier::new(state_dir).map_err(|err| err.to_string())?;
        Ok(EngineRestorer { engine, applier })
    }
}

/// One full-sync restore of the saved request set
/// through the shared sync engine: `Ok(true)` = a
/// plan was restored, `Ok(false)` = there is no saved
/// plan (or its request set is empty), a successful
/// no-op. Shared by the VPP watchdog's
/// [`EngineRestorer`] and the zebra-rs watchdog
/// (finding F72): both restore through the engine —
/// the single writer — never through a second apply
/// path of their own. The full sync is what makes
/// the restore re-apply even a document identical to
/// the saved one: the runtime re-convergence entry
/// (`converge_runtime`) early-returns on an unchanged
/// document, which is exactly the state a daemon
/// restart leaves behind (the saved document file is
/// unchanged; the daemon's running state is gone).
pub(crate) fn restore_saved_plan(engine: &SyncEngine, applier: &Applier) -> Result<bool, String> {
    let state = applier.applied_state().map_err(|err| err.to_string())?;
    let Some(state) = state else {
        return Ok(false);
    };
    if state.requests.is_empty() {
        return Ok(false);
    }
    engine.sync(&state.requests, true)?;
    Ok(true)
}

impl PlanRestorer for EngineRestorer {
    fn expectations(&mut self) -> Expectations {
        match self.applier.applied_state() {
            Ok(Some(state)) => {
                let mut expectations = plan_expectations(&state.plan);
                if state.plan.dataplane != self.engine.dataplane() {
                    // The saved plan belongs to the
                    // plane this process is switching
                    // away from: its af-packet
                    // interfaces are exactly what the
                    // switch removes, so their absence
                    // must not hold the watchdog in the
                    // named error state — the restore
                    // converges to the engine's plane.
                    expectations.af_packet.clear();
                }
                expectations
            }
            _ => Expectations::default(),
        }
    }

    fn restore(&mut self) -> Result<bool, String> {
        restore_saved_plan(&self.engine, &self.applier)
    }
}

/// Runs the watchdog loop over the given seams until
/// the process ends (the daemon's lifetime). Split out
/// of [`spawn_vpp_watchdog`] so the glue is testable
/// with fakes and a bounded tick count.
fn run_watchdog<P: VppProbe, R: PlanRestorer>(probe: &mut P, restorer: &mut R, ticks: Option<u64>) {
    let mut watchdog = Watchdog::new();
    let mut elapsed = 0u64;
    loop {
        let outcome = probe.probe();
        let expectations = restorer.expectations();
        if watchdog.on_tick(&outcome, &expectations) == Action::Restore {
            let result = restorer.restore();
            watchdog.on_restore(&result);
        }
        for line in watchdog.take_log() {
            eprintln!("{line}");
        }
        elapsed += 1;
        if ticks.is_some_and(|limit| elapsed >= limit) {
            return;
        }
        std::thread::sleep(POLL);
    }
}

/// Spawns the production VPP watchdog thread: probes
/// the API socket at `vpp_api_socket` every [`POLL`]
/// and restores through the shared sync `engine`,
/// reading the applied state from `state_dir`. The
/// thread runs for the daemon's lifetime.
pub fn spawn_vpp_watchdog(
    engine: Arc<SyncEngine>,
    state_dir: PathBuf,
    vpp_api_socket: PathBuf,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut restorer = match EngineRestorer::new(engine, &state_dir) {
            Ok(restorer) => restorer,
            Err(err) => {
                eprintln!("vpp watchdog: cannot open state dir: {err}");
                return;
            }
        };
        let mut probe = ApiTransport::new(vpp_api_socket);
        run_watchdog(&mut probe, &mut restorer, None);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn up(names: &[&str]) -> ProbeOutcome {
        ProbeOutcome::Up(names.iter().map(|name| name.to_string()).collect())
    }

    fn down() -> ProbeOutcome {
        ProbeOutcome::Down("connect refused".to_string())
    }

    fn markers() -> Expectations {
        Expectations {
            markers: vec!["gre".to_string(), "loop1".to_string()],
            af_packet: Vec::new(),
        }
    }

    fn af_expectations() -> Expectations {
        Expectations {
            markers: Vec::new(),
            af_packet: vec!["host-eth1".to_string()],
        }
    }

    #[test]
    fn steady_healthy_never_restores() {
        let mut watchdog = Watchdog::new();
        for _ in 0..10 {
            let action = watchdog.on_tick(
                &up(&["local0", "GigabitEthernet0/8/0", "gre0", "loop1"]),
                &markers(),
            );
            assert_eq!(action, Action::None);
        }
        assert!(watchdog.take_log().is_empty());
    }

    #[test]
    fn down_then_up_restores_once() {
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "gre0", "loop1"]), &markers()),
            Action::None
        );
        assert_eq!(watchdog.on_tick(&down(), &markers()), Action::None);
        assert_eq!(watchdog.on_tick(&down(), &markers()), Action::None);
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &markers()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
        // Healthy again: no further restores while VPP
        // stays up (the restore re-created the markers).
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "gre0", "loop1"]), &markers()),
            Action::None
        );
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("stopped answering"), "{log}");
        assert!(log.contains("answering again"), "{log}");
        assert!(log.contains("restored"), "{log}");
    }

    #[test]
    fn empty_boot_on_first_tick_restores() {
        // The device rebooted: VPP (started by systemd
        // before the agent) is up but empty, and a saved
        // plan with agent-created interfaces exists.
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "GigabitEthernet0/8/0"]), &markers()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn missed_restart_is_caught_by_vanished_markers() {
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "gre0", "loop1"]), &markers()),
            Action::None
        );
        // No Down was ever observed, but every
        // agent-created interface is gone.
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "GigabitEthernet0/8/0"]), &markers()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn no_markers_no_restore() {
        // A saved plan that creates no agent interfaces
        // (or no saved plan at all) never triggers the
        // marker path; physical interfaces coming and
        // going is not a restart signal either.
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &Expectations::default()),
            Action::None
        );
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &Expectations::default()),
            Action::None
        );
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "GigabitEthernet0/8/0"]), &markers()),
            Action::Restore // first tick, plan expects markers, none present
        );
        watchdog.on_restore(&Ok(false));
        // Nothing was saved after all (the restore said
        // so): stay healthy and quiet.
        assert_eq!(
            watchdog.on_tick(
                &up(&["local0", "GigabitEthernet0/8/0"]),
                &Expectations::default()
            ),
            Action::None
        );
    }

    #[test]
    fn failed_restores_back_off_and_stall() {
        let mut watchdog = Watchdog::new();
        watchdog.on_tick(&down(), &markers());
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &markers()),
            Action::Restore
        );
        // Attempt 1 fails: the next attempt is scheduled
        // BACKOFF_TICKS[0] ticks later, not immediately.
        watchdog.on_restore(&Err("vpp rejected".to_string()));
        for _ in 0..BACKOFF_TICKS[0] - 1 {
            assert_eq!(watchdog.on_tick(&up(&["local0"]), &markers()), Action::None);
        }
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &markers()),
            Action::Restore
        );
        // Attempts 2..5 fail on their schedules; after
        // the 5th the watchdog stalls.
        for attempt in 2..=MAX_ATTEMPTS {
            watchdog.on_restore(&Err("still bad".to_string()));
            if attempt == MAX_ATTEMPTS {
                break;
            }
            let wait = BACKOFF_TICKS[(attempt - 1) as usize];
            for _ in 0..wait - 1 {
                assert_eq!(watchdog.on_tick(&up(&["local0"]), &markers()), Action::None);
            }
            assert_eq!(
                watchdog.on_tick(&up(&["local0"]), &markers()),
                Action::Restore
            );
        }
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("giving up after 5 attempts"), "{log}");
        // Stalled: staying up changes nothing...
        for _ in 0..20 {
            assert_eq!(watchdog.on_tick(&up(&["local0"]), &markers()), Action::None);
        }
        // ...but a fresh crash re-arms with a new budget.
        assert_eq!(watchdog.on_tick(&down(), &markers()), Action::None);
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &markers()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn plan_markers_come_from_create_lines() {
        let plan = EdgePlan {
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "create loopback interface instance 1".to_string(),
                "create gre tunnel src 10.0.0.1 dst 10.0.0.2 teb".to_string(),
                "create vxlan tunnel src 10.0.0.1 dst 10.0.0.2 vni 1".to_string(),
                "set interface state loop1 up".to_string(),
            ],
            ..Default::default()
        };
        assert_eq!(
            plan_markers(&plan),
            vec![
                "gre".to_string(),
                "loop1".to_string(),
                "vxlan_tunnel".to_string()
            ]
        );
        assert!(plan_markers(&EdgePlan::default()).is_empty());
        // A tunnel delete is the create form plus `del`
        // (patch 118); it implies no surviving interface.
        let plan = EdgePlan {
            vpp_cli: vec![
                "create gre tunnel src 10.0.0.1 dst 10.0.0.2 teb del".to_string(),
                "create vxlan tunnel src 10.0.0.1 dst 10.0.0.2 vni 1 del".to_string(),
            ],
            ..Default::default()
        };
        assert!(plan_markers(&plan).is_empty());
    }

    #[test]
    fn af_packet_missing_is_a_named_error_state_not_a_partial_restore() {
        // ED-18a step 4 (design section 5): VPP came
        // back without the af-packet WAN interface the
        // saved plan schedules on. No restore is
        // attempted while it is absent; the state is
        // named in the log with the interface and the
        // remedy; the restore runs when it returns.
        // The plan has no tunnel markers, so this is
        // also the empty-boot detection such a plan
        // otherwise lacked.
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "GigabitEthernet0/9/0"]), &af_expectations()),
            Action::None
        );
        // Still missing: still no restore, and the
        // named state is logged once, not per tick.
        for _ in 0..5 {
            assert_eq!(
                watchdog.on_tick(&up(&["local0"]), &af_expectations()),
                Action::None
            );
        }
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("af-packet-unverified error state"), "{log}");
        assert!(log.contains("host-eth1"), "{log}");
        assert!(log.contains("no partial restore"), "{log}");
        assert_eq!(log.matches("af-packet-unverified").count(), 1, "{log}");
        // The interface returns (exec fixed, VPP
        // restarted or the interface created): the
        // restore runs, and its pre-flight re-verifies
        // bypass before programming anything.
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::None
        );
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("are back in VPP"), "{log}");
        assert!(log.contains("restored"), "{log}");
    }

    #[test]
    fn af_packet_vanishing_under_a_running_vpp_is_named_too() {
        // Healthy, then the interface is deleted under
        // a running VPP (no socket down): the named
        // state, and a restore when it returns — the
        // deletion took the interface's programmed
        // state with it.
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::None
        );
        assert_eq!(
            watchdog.on_tick(&up(&["local0"]), &af_expectations()),
            Action::None
        );
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("af-packet-unverified error state"), "{log}");
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn af_packet_preflight_refusal_is_named_and_waits_for_a_restart() {
        // The interface is present but the restore's
        // pre-flight refuses it (qdisc bypass enabled):
        // the named error state, and presence alone
        // does not re-trigger the restore — a
        // present-but-refused interface must not spin
        // a restore/refusal loop. A VPP restart (the
        // operator's remedy) re-arms.
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::None
        );
        assert_eq!(watchdog.on_tick(&down(), &af_expectations()), Action::None);
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::Restore
        );
        watchdog.on_restore(&Err(format!(
            "full sync failed: {PREFLIGHT_REFUSAL} (nothing applied):\n- qdisc bypass is enabled on af-packet WAN interface host-eth1"
        )));
        for _ in 0..5 {
            assert_eq!(
                watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
                Action::None
            );
        }
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("af-packet-unverified error state"), "{log}");
        assert!(log.contains("qdisc bypass is enabled"), "{log}");
        assert!(log.contains("no partial restore was applied"), "{log}");
        // Restart with the exec fixed: down re-arms,
        // the return restores.
        assert_eq!(watchdog.on_tick(&down(), &af_expectations()), Action::None);
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "host-eth1"]), &af_expectations()),
            Action::Restore
        );
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn af_packet_expectations_come_from_the_hybrid_plan_only() {
        let iface = |iface_type: &str, name: &str, kernel_owned: bool| crate::edge::PlanInterface {
            dev_id: format!("pci:{name}"),
            iface_type: iface_type.to_string(),
            resolved_name: name.to_string(),
            kernel_owned,
        };
        let plan = EdgePlan {
            dataplane: DataPlane::VppDpdkAfPacketWan,
            physical_interfaces: vec![
                iface("WAN", "host-eth1", false),
                iface("LAN", "GigabitEthernet0/9/0", false),
                // A kernel-owned LTE WAN expects no
                // af-packet interface.
                iface("WAN", "wwan0", true),
            ],
            ..Default::default()
        };
        assert_eq!(
            plan_af_packet_interfaces(&plan),
            vec!["host-eth1".to_string()]
        );
        // The same interfaces on another plane expect
        // nothing: leaving the variant is never
        // blocked by the state it is leaving.
        let plan = EdgePlan {
            dataplane: DataPlane::VppDpdk,
            ..plan
        };
        assert!(plan_af_packet_interfaces(&plan).is_empty());
    }

    // -- driver glue with fakes ----------------------------

    #[derive(Default)]
    struct FakeProbe {
        script: VecDeque<ProbeOutcome>,
        last: Option<ProbeOutcome>,
    }

    impl VppProbe for FakeProbe {
        fn probe(&mut self) -> ProbeOutcome {
            match self.script.pop_front() {
                Some(outcome) => {
                    self.last = Some(outcome.clone());
                    outcome
                }
                None => self
                    .last
                    .clone()
                    .unwrap_or_else(|| ProbeOutcome::Down("no script".to_string())),
            }
        }
    }

    #[derive(Default)]
    struct FakeRestorer {
        markers: Expectations,
        results: VecDeque<Result<bool, String>>,
        calls: usize,
    }

    impl PlanRestorer for FakeRestorer {
        fn expectations(&mut self) -> Expectations {
            self.markers.clone()
        }

        fn restore(&mut self) -> Result<bool, String> {
            self.calls += 1;
            self.results.pop_front().unwrap_or(Ok(true))
        }
    }

    #[test]
    fn driver_restores_through_the_seams() {
        let mut probe = FakeProbe {
            script: VecDeque::from(vec![
                up(&["local0", "gre0", "loop1"]),
                down(),
                up(&["local0"]),
                up(&["local0", "gre0", "loop1"]),
            ]),
            last: None,
        };
        let mut restorer = FakeRestorer {
            markers: markers(),
            results: VecDeque::from(vec![Ok(true)]),
            calls: 0,
        };
        run_watchdog(&mut probe, &mut restorer, Some(4));
        assert_eq!(restorer.calls, 1);
    }

    #[test]
    fn driver_never_restores_while_the_af_packet_interface_is_missing() {
        // The named error state at the driver seam:
        // VPP returns without host-eth1, ticks pass,
        // and the restorer is never called; the
        // interface's return is what releases the
        // restore.
        let mut probe = FakeProbe {
            script: VecDeque::from(vec![
                up(&["local0", "host-eth1"]),
                down(),
                up(&["local0"]),
                up(&["local0"]),
                up(&["local0", "host-eth1"]),
                up(&["local0", "host-eth1"]),
            ]),
            last: None,
        };
        let mut restorer = FakeRestorer {
            markers: af_expectations(),
            results: VecDeque::from(vec![Ok(true)]),
            calls: 0,
        };
        run_watchdog(&mut probe, &mut restorer, Some(6));
        assert_eq!(restorer.calls, 1);
    }
}
