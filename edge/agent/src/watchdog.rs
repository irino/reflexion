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

use crate::applier::Applier;
use crate::edge::EdgePlan;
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

    /// Feeds one tick. `markers` are the agent-created
    /// interface markers the *current* saved plan
    /// implies (empty when there is no saved plan or it
    /// creates none); they are re-derived per tick so
    /// plan changes are followed.
    pub fn on_tick(&mut self, outcome: &ProbeOutcome, markers: &[String]) -> Action {
        self.tick += 1;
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
                ProbeOutcome::Up(_) => Action::None,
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
        if line.starts_with("create gre tunnel") {
            markers.push("gre".to_string());
        } else if line.starts_with("create vxlan tunnel") {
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
    /// The markers the current saved plan implies
    /// (re-read per tick, so plan changes are followed).
    fn markers(&mut self) -> Vec<String>;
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

impl PlanRestorer for EngineRestorer {
    fn markers(&mut self) -> Vec<String> {
        match self.applier.applied_state() {
            Ok(Some(state)) => plan_markers(&state.plan),
            _ => Vec::new(),
        }
    }

    fn restore(&mut self) -> Result<bool, String> {
        let state = self
            .applier
            .applied_state()
            .map_err(|err| err.to_string())?;
        let Some(state) = state else {
            return Ok(false);
        };
        if state.requests.is_empty() {
            return Ok(false);
        }
        self.engine.sync(&state.requests, true)?;
        Ok(true)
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
        let markers = restorer.markers();
        if watchdog.on_tick(&outcome, &markers) == Action::Restore {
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

    fn markers() -> Vec<String> {
        vec!["gre".to_string(), "loop1".to_string()]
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
        assert_eq!(watchdog.on_tick(&up(&["local0"]), &[]), Action::None);
        assert_eq!(watchdog.on_tick(&up(&["local0"]), &[]), Action::None);
        let mut watchdog = Watchdog::new();
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "GigabitEthernet0/8/0"]), &markers()),
            Action::Restore // first tick, plan expects markers, none present
        );
        watchdog.on_restore(&Ok(false));
        // Nothing was saved after all (the restore said
        // so): stay healthy and quiet.
        assert_eq!(
            watchdog.on_tick(&up(&["local0", "GigabitEthernet0/8/0"]), &[]),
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
        markers: Vec<String>,
        results: VecDeque<Result<bool, String>>,
        calls: usize,
    }

    impl PlanRestorer for FakeRestorer {
        fn markers(&mut self) -> Vec<String> {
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
}
