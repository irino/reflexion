// SPDX-License-Identifier: AGPL-3.0-or-later
//! The zebra-rs-restart re-application watchdog
//! (finding F72), the zebra-rs counterpart of the VPP
//! watchdog in [`crate::watchdog`].
//!
//! Mechanism (tranche 30): zebra-rs restarted under a
//! running agent and its whole running state — the
//! applied document, the forwarding VRF, the bridge
//! and the tcx attachments — evaporated with it. The
//! agent had no detection and no re-application path:
//! the saved plan still described the document, the
//! runtime re-convergence early-returns on an
//! unchanged document (that early return stays — it
//! is the overlay convergence's discipline, not a
//! restart detector), and nothing re-applied until an
//! unrelated sync landed. Forwarding stayed down in
//! the meantime, silently.
//!
//! Shape, mirroring the VPP watchdog's discipline:
//!
//! - Process supervision stays systemd's job: the
//!   watchdog never starts or stops zebra-rs, and a
//!   systemd restart chain (zebra-rs restart also
//!   restarting the agent) is deliberately not
//!   adopted — an agent restart by itself re-applies
//!   nothing either, and coupling the units would
//!   trade a detection problem for a supervision one.
//!   Instead the watchdog probes `vtyctl show "show
//!   running-config yaml"` through the existing
//!   [`CommandRunner`] seam and, on detecting a
//!   restart, re-applies the saved plan as a full sync
//!   through the sync engine (the single writer; the
//!   restore half is shared with the VPP watchdog,
//!   `crate::watchdog::restore_saved_plan`). No new
//!   writer is created.
//! - Detection has two triggers, as on the VPP side.
//!   The primary one is the probe itself: failing and
//!   later succeeding again is a restart. The second
//!   covers a restart so fast the probe never stays
//!   down across a poll, and a zebra-rs that booted
//!   empty before the agent started: the saved plan's
//!   document (its `system_config` + `routing_yaml`
//!   top-level lines, judged by the same
//!   `crate::cradleml::verify_readback` the apply
//!   path uses) is expected in the running config; if
//!   it was present and is gone, or is already gone on
//!   the first tick, zebra-rs's state is gone.
//! - The expectation is re-derived from the applied
//!   state every tick, so plan changes are followed.
//!   No saved plan, an empty request set, a plan for
//!   other planes, or an empty document all mean no
//!   expectation — and no expectation never fires:
//!   there is nothing to restore, and an empty plan's
//!   declarative `{}` must not be re-applied by a
//!   watchdog loop.
//! - Loop protection is the VPP watchdog's: one
//!   restore episode gets at most [`MAX_ATTEMPTS`]
//!   attempts with exponential backoff; after that the
//!   watchdog stalls (logging the give-up) and only a
//!   fresh down→up transition re-arms it. A restore is
//!   the engine's full sync of the *current* saved
//!   request set, so a restore triggered by a stale
//!   observation converges to the current plan, never
//!   to a superseded one.
//! - Secret discipline: the running config can carry
//!   a BGP password, so the probe's output body never
//!   reaches the log. A failed probe is classified
//!   into a fixed reason string (could not start,
//!   non-zero exit, error reply) and only that is
//!   logged.
//!
//! Reservation: that a restarted zebra-rs answers
//! `show running-config yaml` with an empty (or
//! marker-less) document is inferred from tranche
//! 30's simultaneous loss of document, VRF, bridge
//! and tcx state; the empty running-config itself was
//! not captured. Tranche 31's capture (restart
//! zebra-rs, record the probe answer before and
//! after) is what confirms it; until then the
//! down→up trigger — which does not depend on the
//! inference — is the load-bearing half, and the
//! marker trigger is the fast-restart cover.
//!
//! The state machine ([`ZebraWatchdog`]) is pure —
//! probe outcomes in, actions and log lines out —
//! and the production driver
//! ([`spawn_zebra_watchdog`]) is a thin thread over
//! it. It runs only on the `--target real` daemon
//! path with the zebra-rs control plane (any data
//! plane: the document exists on kernel and VPP
//! planes too, not only cradle); the file target has
//! no daemon to restore and the FRR plane's daemon
//! is a different one.

use crate::applier::{AppliedState, Applier};
use crate::edge::{ControlPlane, DataPlane};
use crate::realtarget::{CmdOutput, CommandRunner, SystemRunner};
use crate::sync::SyncEngine;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The watchdog's poll interval, the VPP watchdog's.
pub const POLL: Duration = Duration::from_secs(2);

/// Restore attempts per episode before the watchdog
/// stalls until the next down→up transition.
pub const MAX_ATTEMPTS: u32 = 5;

/// Backoff between restore attempts, in ticks
/// (attempt `n` waits `BACKOFF_TICKS[n-1]` ticks after
/// failing): roughly 6 s, 10 s, 20 s, 40 s at [`POLL`].
const BACKOFF_TICKS: [u64; 4] = [3, 5, 10, 20];

/// Whether the zebra-rs watchdog spawns at all: the
/// real target on the zebra-rs control plane. Not
/// cradle-limited — the zebra-rs document (and its
/// loss on restart) exists on every data plane the
/// zebra-rs control plane serves.
pub fn should_spawn(real_target: bool, plane: ControlPlane) -> bool {
    real_target && plane == ControlPlane::ZebraRs
}

/// One probe of zebra-rs through `vtyctl show`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// zebra-rs answered; `present` says whether the
    /// expected document's top-level lines are in the
    /// running config (always true when there is no
    /// expectation to check against).
    Up { present: bool },
    /// zebra-rs did not answer. The payload is a fixed
    /// classification string, never probe output: the
    /// running config can carry secrets.
    Down(String),
}

/// What the driver must do after a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing this tick.
    None,
    /// Run one restore attempt now and report its
    /// outcome back through
    /// [`ZebraWatchdog::on_restore`].
    Restore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Healthy,
    Down,
    Restoring,
    Stalled,
}

/// The zebra-rs watchdog state machine. Pure: the
/// driver feeds one [`ProbeOutcome`] per tick (with
/// whether the current saved plan implies a document
/// expectation) and drains
/// [`ZebraWatchdog::take_log`] for the journal lines.
pub struct ZebraWatchdog {
    state: State,
    tick: u64,
    attempts: u32,
    next_attempt_tick: u64,
    document_present: bool,
    log: Vec<String>,
}

impl Default for ZebraWatchdog {
    fn default() -> Self {
        ZebraWatchdog::new()
    }
}

impl ZebraWatchdog {
    /// A watchdog in the healthy state, with no probe
    /// observed yet.
    pub fn new() -> Self {
        ZebraWatchdog {
            state: State::Healthy,
            tick: 0,
            attempts: 0,
            next_attempt_tick: 0,
            document_present: false,
            log: Vec::new(),
        }
    }

    /// Drains the journal lines accumulated since the
    /// last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Feeds one tick. `expected` is whether the
    /// *current* saved plan implies a document in
    /// zebra-rs (re-derived per tick; see
    /// [`expected_document`]). With no expectation the
    /// watchdog never restores.
    pub fn on_tick(&mut self, outcome: &ProbeOutcome, expected: bool) -> Action {
        self.tick += 1;
        match self.state {
            State::Healthy => match outcome {
                ProbeOutcome::Down(why) => {
                    self.state = State::Down;
                    self.log.push(format!(
                        "zebra-rs watchdog: zebra-rs stopped answering ({why}); \
                         watching for its return"
                    ));
                    Action::None
                }
                ProbeOutcome::Up { present } => {
                    let present = *present && expected;
                    let empty_boot =
                        expected && !present && (self.document_present || self.tick == 1);
                    self.document_present = present;
                    if empty_boot {
                        self.log.push(
                            "zebra-rs watchdog: zebra-rs is up but the applied \
                             plan's document is gone (empty boot or a restart \
                             the probe poll missed); restoring the saved plan"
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
                ProbeOutcome::Up { present } => {
                    self.document_present = *present && expected;
                    if !expected {
                        // Nothing saved to restore: the
                        // return is noted, not acted on.
                        self.state = State::Healthy;
                        self.log.push(
                            "zebra-rs watchdog: zebra-rs is answering again; \
                             no saved document to restore"
                                .to_string(),
                        );
                        return Action::None;
                    }
                    self.log.push(
                        "zebra-rs watchdog: zebra-rs is answering again; \
                         restoring the saved plan"
                            .to_string(),
                    );
                    self.begin_restore()
                }
            },
            State::Restoring => {
                match outcome {
                    ProbeOutcome::Down(why) => {
                        // zebra-rs died again mid-episode:
                        // the next return starts the next
                        // attempt on the same budget (the
                        // VPP watchdog's discipline).
                        self.state = State::Down;
                        self.log.push(format!(
                            "zebra-rs watchdog: zebra-rs went down again during \
                             a restore episode ({why})"
                        ));
                        return Action::None;
                    }
                    ProbeOutcome::Up { present } => {
                        self.document_present = *present && expected;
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
                        "zebra-rs watchdog: zebra-rs went down again ({why}); \
                         restore attempts re-armed"
                    ));
                    Action::None
                }
                ProbeOutcome::Up { present } => {
                    self.document_present = *present && expected;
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
                    "zebra-rs watchdog: saved plan restored (full sync)".to_string()
                } else {
                    "zebra-rs watchdog: no saved plan to restore".to_string()
                });
                self.state = State::Healthy;
                self.attempts = 0;
            }
            Err(why) => {
                if self.attempts >= MAX_ATTEMPTS {
                    self.state = State::Stalled;
                    self.log.push(format!(
                        "zebra-rs watchdog: restore failed ({why}); giving up \
                         after {MAX_ATTEMPTS} attempts — will retry on the \
                         next zebra-rs restart"
                    ));
                } else {
                    let wait = BACKOFF_TICKS[(self.attempts - 1) as usize];
                    self.next_attempt_tick = self.tick + wait;
                    self.log.push(format!(
                        "zebra-rs watchdog: restore attempt {} failed ({why}); \
                         retrying in {}s",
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

/// The document the saved plan expects in zebra-rs:
/// its `system_config` + `routing_yaml` lines, judged
/// against the running config by their top-level
/// lines. The candidate/steering merge lines are not
/// part of the saved plan, but they add no top-level
/// line the plan does not already carry, so the
/// marker check is unaffected by their absence here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedDocument {
    lines: Vec<String>,
}

/// Derives the document expectation from the applied
/// state, re-read per tick so plan changes are
/// followed. No expectation (`None`) when there is
/// no saved plan, its request set is empty (the
/// restore would be a no-op), the plan belongs to
/// other planes than the engine's (its document is
/// exactly what a plane switch withdraws; the next
/// sync forces the full replacement), or the
/// document carries no top-level line (an empty plan
/// has nothing in zebra-rs to lose).
pub fn expected_document(
    state: Option<&AppliedState>,
    plane: ControlPlane,
    dataplane: DataPlane,
) -> Option<ExpectedDocument> {
    let state = state?;
    if state.requests.is_empty() || state.plan.plane != plane || state.plan.dataplane != dataplane {
        return None;
    }
    let lines: Vec<String> = state
        .plan
        .system_config
        .iter()
        .chain(state.plan.routing_yaml.iter())
        .cloned()
        .collect();
    if !lines
        .iter()
        .any(|line| !line.trim().is_empty() && !line.starts_with([' ', '\t']))
    {
        return None;
    }
    Some(ExpectedDocument { lines })
}

/// Classifies one `vtyctl show "show running-config
/// yaml"` outcome. A probe that could not start, a
/// non-zero exit, and an `error reply:` answer (the
/// rejection shape zebra-rs also uses on apply,
/// finding F63) are all Down; the reason is a fixed
/// classification string, never the output body —
/// the running config can carry a BGP password, and
/// an error reply can echo a document line. A
/// successful answer is Up, with `present` judged by
/// the apply path's own readback verification
/// against the expected document.
pub fn classify_probe(
    result: &Result<CmdOutput, String>,
    expected: Option<&ExpectedDocument>,
) -> ProbeOutcome {
    let output = match result {
        Ok(output) => output,
        Err(_) => return ProbeOutcome::Down("vtyctl could not be started".to_string()),
    };
    if !output.success {
        return ProbeOutcome::Down("vtyctl show exited non-zero".to_string());
    }
    if output
        .stdout
        .lines()
        .chain(output.stderr.lines())
        .any(|line| line.trim_start().starts_with("error reply:"))
    {
        return ProbeOutcome::Down("zebra-rs answered with an error reply".to_string());
    }
    let present = match expected {
        Some(document) => {
            let doc: Vec<&str> = document.lines.iter().map(String::as_str).collect();
            crate::cradleml::verify_readback(&doc, &output.stdout).is_ok()
        }
        None => true,
    };
    ProbeOutcome::Up { present }
}

// ----------------------------------------------------------------
// The production driver.
// ----------------------------------------------------------------

/// The probe seam (a fake stands in for `vtyctl` in
/// tests of the driver loop's glue).
pub trait ZebraProbe: Send {
    /// One running-config probe, classified against
    /// the current expectation.
    fn probe(&mut self, expected: Option<&ExpectedDocument>) -> ProbeOutcome;
}

/// The production probe: `vtyctl show` through the
/// existing [`CommandRunner`] seam.
pub struct VtyctlProbe {
    runner: Box<dyn CommandRunner>,
    vtyctl: PathBuf,
}

impl VtyctlProbe {
    /// A probe over `runner`, invoking `vtyctl`.
    pub fn new(runner: Box<dyn CommandRunner>, vtyctl: PathBuf) -> Self {
        VtyctlProbe { runner, vtyctl }
    }
}

impl ZebraProbe for VtyctlProbe {
    fn probe(&mut self, expected: Option<&ExpectedDocument>) -> ProbeOutcome {
        let vtyctl = self.vtyctl.display().to_string();
        let result = self
            .runner
            .run(&[&vtyctl, "show", "show running-config yaml"], None);
        classify_probe(&result, expected)
    }
}

/// The restore seam: the current expectation plus
/// one full-sync restore of the saved request set.
pub trait ZebraRestorer: Send {
    /// What the current saved plan expects in
    /// zebra-rs (re-read per tick).
    fn expectation(&mut self) -> Option<ExpectedDocument>;
    /// One restore attempt. `Ok(true)` = a plan was
    /// restored, `Ok(false)` = there is no saved plan
    /// (a successful no-op).
    fn restore(&mut self) -> Result<bool, String>;
}

/// The production restorer: the shared sync engine
/// plus a state reader for the expectation. The
/// engine's own applier and this reader read the
/// same `applied.json`; restores go through the
/// engine (the restore half shared with the VPP
/// watchdog), so the applied state stays the
/// engine's to save.
pub struct EngineZebraRestorer {
    engine: Arc<SyncEngine>,
    applier: Applier,
}

impl EngineZebraRestorer {
    /// A restorer over the daemon's shared `engine`,
    /// reading the applied state from `state_dir`.
    pub fn new(engine: Arc<SyncEngine>, state_dir: &std::path::Path) -> Result<Self, String> {
        let applier = Applier::new(state_dir).map_err(|err| err.to_string())?;
        Ok(EngineZebraRestorer { engine, applier })
    }
}

impl ZebraRestorer for EngineZebraRestorer {
    fn expectation(&mut self) -> Option<ExpectedDocument> {
        let state = self.applier.applied_state().ok().flatten();
        expected_document(state.as_ref(), self.engine.plane(), self.engine.dataplane())
    }

    fn restore(&mut self) -> Result<bool, String> {
        crate::watchdog::restore_saved_plan(&self.engine, &self.applier)
    }
}

/// Runs the watchdog loop over the given seams until
/// the process ends (the daemon's lifetime). Split
/// out of [`spawn_zebra_watchdog`] so the glue is
/// testable with fakes and a bounded tick count.
fn run_watchdog<P: ZebraProbe, R: ZebraRestorer>(
    probe: &mut P,
    restorer: &mut R,
    ticks: Option<u64>,
    poll: Duration,
) {
    let mut watchdog = ZebraWatchdog::new();
    let mut elapsed = 0u64;
    loop {
        let expectation = restorer.expectation();
        let outcome = probe.probe(expectation.as_ref());
        if watchdog.on_tick(&outcome, expectation.is_some()) == Action::Restore {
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
        std::thread::sleep(poll);
    }
}

/// Spawns the production zebra-rs watchdog thread:
/// probes through `vtyctl` every [`POLL`] and
/// restores through the shared sync `engine`, reading
/// the applied state from `state_dir`. The thread
/// runs for the daemon's lifetime. The caller gates
/// on [`should_spawn`].
pub fn spawn_zebra_watchdog(
    engine: Arc<SyncEngine>,
    state_dir: PathBuf,
    vtyctl: PathBuf,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut restorer = match EngineZebraRestorer::new(engine, &state_dir) {
            Ok(restorer) => restorer,
            Err(err) => {
                eprintln!("zebra-rs watchdog: cannot open state dir: {err}");
                return;
            }
        };
        let mut probe = VtyctlProbe::new(Box::new(SystemRunner), vtyctl);
        run_watchdog(&mut probe, &mut restorer, None, POLL);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edge::EdgePlan;
    use std::collections::VecDeque;

    fn up(present: bool) -> ProbeOutcome {
        ProbeOutcome::Up { present }
    }

    fn down() -> ProbeOutcome {
        ProbeOutcome::Down("vtyctl show exited non-zero".to_string())
    }

    #[test]
    fn steady_present_never_restores() {
        let mut watchdog = ZebraWatchdog::new();
        for _ in 0..10 {
            assert_eq!(watchdog.on_tick(&up(true), true), Action::None);
        }
        assert!(watchdog.take_log().is_empty());
    }

    #[test]
    fn down_then_up_restores_once() {
        let mut watchdog = ZebraWatchdog::new();
        assert_eq!(watchdog.on_tick(&up(true), true), Action::None);
        assert_eq!(watchdog.on_tick(&down(), true), Action::None);
        assert_eq!(watchdog.on_tick(&down(), true), Action::None);
        // The return restores whether or not the
        // document marker is already back: a restart
        // took the VRF/bridge/tcx state with it even
        // when zebra-rs reloads some document itself.
        assert_eq!(watchdog.on_tick(&up(true), true), Action::Restore);
        watchdog.on_restore(&Ok(true));
        assert_eq!(watchdog.on_tick(&up(true), true), Action::None);
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("stopped answering"), "{log}");
        assert!(log.contains("answering again"), "{log}");
        assert!(log.contains("restored"), "{log}");
    }

    #[test]
    fn absent_document_on_first_tick_restores() {
        // zebra-rs booted empty before the agent (or
        // restarted while it was down): the saved
        // document is already gone on the first probe.
        let mut watchdog = ZebraWatchdog::new();
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn vanished_document_is_caught_without_a_down() {
        // A restart so fast the probe never stayed down
        // across a poll: present, then gone.
        let mut watchdog = ZebraWatchdog::new();
        assert_eq!(watchdog.on_tick(&up(true), true), Action::None);
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn absent_without_ever_present_does_not_loop() {
        // The expectation appears after the first tick
        // (a plan saved while the watchdog ran) and the
        // marker never reads present — a readback-form
        // mismatch must not spin restores; only a
        // present→absent transition or a down→up
        // re-arms the marker trigger.
        let mut watchdog = ZebraWatchdog::new();
        assert_eq!(watchdog.on_tick(&up(true), false), Action::None);
        for _ in 0..10 {
            assert_eq!(watchdog.on_tick(&up(false), true), Action::None);
        }
        // After a successful restore the same holds:
        // still-absent does not re-fire.
        assert_eq!(watchdog.on_tick(&down(), true), Action::None);
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        watchdog.on_restore(&Ok(true));
        for _ in 0..10 {
            assert_eq!(watchdog.on_tick(&up(false), true), Action::None);
        }
    }

    #[test]
    fn no_expectation_never_restores() {
        // Empty plan / no saved plan / other planes:
        // down→up is noted, never acted on.
        let mut watchdog = ZebraWatchdog::new();
        assert_eq!(watchdog.on_tick(&down(), false), Action::None);
        assert_eq!(watchdog.on_tick(&up(false), false), Action::None);
        assert_eq!(watchdog.on_tick(&up(false), false), Action::None);
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("no saved document to restore"), "{log}");
    }

    #[test]
    fn failed_restores_back_off_and_stall() {
        let mut watchdog = ZebraWatchdog::new();
        watchdog.on_tick(&down(), true);
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        // Attempt 1 fails: the next attempt is
        // scheduled BACKOFF_TICKS[0] ticks later, not
        // immediately.
        watchdog.on_restore(&Err("vtyctl apply rejected".to_string()));
        for _ in 0..BACKOFF_TICKS[0] - 1 {
            assert_eq!(watchdog.on_tick(&up(false), true), Action::None);
        }
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        // Attempts 2..5 fail on their schedules; after
        // the 5th the watchdog stalls.
        for attempt in 2..=MAX_ATTEMPTS {
            watchdog.on_restore(&Err("still bad".to_string()));
            if attempt == MAX_ATTEMPTS {
                break;
            }
            let wait = BACKOFF_TICKS[(attempt - 1) as usize];
            for _ in 0..wait - 1 {
                assert_eq!(watchdog.on_tick(&up(false), true), Action::None);
            }
            assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        }
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("giving up after 5 attempts"), "{log}");
        // Stalled: staying up (even absent) changes
        // nothing...
        for _ in 0..20 {
            assert_eq!(watchdog.on_tick(&up(false), true), Action::None);
        }
        // ...but a fresh crash re-arms with a new
        // budget.
        assert_eq!(watchdog.on_tick(&down(), true), Action::None);
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        watchdog.on_restore(&Ok(true));
    }

    #[test]
    fn restore_no_op_is_healthy_and_quiet() {
        // The saved request set turned out empty: the
        // restore is a successful no-op, not a failure
        // episode.
        let mut watchdog = ZebraWatchdog::new();
        assert_eq!(watchdog.on_tick(&up(false), true), Action::Restore);
        watchdog.on_restore(&Ok(false));
        assert_eq!(watchdog.on_tick(&up(true), true), Action::None);
        let log = watchdog.take_log().join("\n");
        assert!(log.contains("no saved plan to restore"), "{log}");
    }

    fn saved_state(plan: EdgePlan, requests: Vec<serde_json::Value>) -> AppliedState {
        AppliedState {
            requests,
            plan,
            failed: false,
            multilink: Default::default(),
        }
    }

    fn zebra_plan() -> EdgePlan {
        EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Cradle,
            system_config: vec![
                "system:".to_string(),
                "  ebpf:".to_string(),
                "    enabled: true".to_string(),
                "vrf:".to_string(),
                "- name: fwd".to_string(),
            ],
            routing_yaml: vec!["router:".to_string(), "  static:".to_string()],
            ..Default::default()
        }
    }

    #[test]
    fn expectation_follows_the_saved_plan_only() {
        let request = vec![serde_json::json!({"entity": "agent"})];
        let state = saved_state(zebra_plan(), request.clone());
        let document = expected_document(Some(&state), ControlPlane::ZebraRs, DataPlane::Cradle)
            .expect("a saved cradle document is expected");
        assert!(document.lines.contains(&"vrf:".to_string()));
        // No saved plan, empty requests, plane or
        // dataplane mismatch, and an empty document all
        // mean no expectation.
        assert!(expected_document(None, ControlPlane::ZebraRs, DataPlane::Cradle).is_none());
        let empty_requests = saved_state(zebra_plan(), Vec::new());
        assert!(expected_document(
            Some(&empty_requests),
            ControlPlane::ZebraRs,
            DataPlane::Cradle
        )
        .is_none());
        assert!(expected_document(Some(&state), ControlPlane::Frr, DataPlane::Cradle).is_none());
        assert!(
            expected_document(Some(&state), ControlPlane::ZebraRs, DataPlane::Kernel).is_none()
        );
        let empty_document = saved_state(
            EdgePlan {
                plane: ControlPlane::ZebraRs,
                dataplane: DataPlane::Cradle,
                ..Default::default()
            },
            request,
        );
        assert!(expected_document(
            Some(&empty_document),
            ControlPlane::ZebraRs,
            DataPlane::Cradle
        )
        .is_none());
    }

    #[test]
    fn probe_classification_never_carries_the_body() {
        // The running config can carry a BGP password;
        // no classification — and therefore no log
        // line — may contain probe output.
        let secret = "bgp-password-hunter2";
        let expected = ExpectedDocument {
            lines: vec!["router:".to_string()],
        };
        for (result, want_down) in [
            (Err(format!("cannot run vtyctl: {secret}")), true),
            (
                Ok(CmdOutput {
                    stdout: format!("password: {secret}\n"),
                    stderr: String::new(),
                    success: false,
                }),
                true,
            ),
            (
                Ok(CmdOutput::ok(format!(
                    "error reply: unknown key password {secret}\n"
                ))),
                true,
            ),
            (Ok(CmdOutput::ok("router:\n  static:\n")), false),
            (Ok(CmdOutput::ok("")), false),
        ] {
            let outcome = classify_probe(&result, Some(&expected));
            match (&outcome, want_down) {
                (ProbeOutcome::Down(why), true) => {
                    assert!(!why.contains(secret), "{why}");
                }
                (ProbeOutcome::Up { .. }, false) => {}
                other => panic!("unexpected classification: {other:?}"),
            }
            // And through the state machine into the log.
            let mut watchdog = ZebraWatchdog::new();
            watchdog.on_tick(&outcome, true);
            let log = watchdog.take_log().join("\n");
            assert!(!log.contains(secret), "{log}");
        }
        // Present is the readback verification: the
        // document's top-level lines in the answer.
        assert_eq!(
            classify_probe(&Ok(CmdOutput::ok("router:\n")), Some(&expected)),
            up(true)
        );
        assert_eq!(
            classify_probe(&Ok(CmdOutput::ok("")), Some(&expected)),
            up(false)
        );
        // No expectation: an answering zebra-rs is up,
        // present by definition.
        assert_eq!(classify_probe(&Ok(CmdOutput::ok("")), None), up(true));
    }

    #[test]
    fn spawn_gate_is_real_target_and_zebrars_plane() {
        assert!(should_spawn(true, ControlPlane::ZebraRs));
        assert!(!should_spawn(false, ControlPlane::ZebraRs));
        assert!(!should_spawn(true, ControlPlane::Frr));
        assert!(!should_spawn(false, ControlPlane::Frr));
    }

    // -- driver glue with fakes ----------------------------

    #[derive(Default)]
    struct FakeProbe {
        script: VecDeque<ProbeOutcome>,
        last: Option<ProbeOutcome>,
    }

    impl ZebraProbe for FakeProbe {
        fn probe(&mut self, _expected: Option<&ExpectedDocument>) -> ProbeOutcome {
            match self.script.pop_front() {
                Some(outcome) => {
                    self.last = Some(outcome.clone());
                    outcome
                }
                None => self.last.clone().unwrap_or_else(down),
            }
        }
    }

    #[derive(Default)]
    struct FakeRestorer {
        expectation: Option<ExpectedDocument>,
        results: VecDeque<Result<bool, String>>,
        calls: usize,
    }

    impl ZebraRestorer for FakeRestorer {
        fn expectation(&mut self) -> Option<ExpectedDocument> {
            self.expectation.clone()
        }

        fn restore(&mut self) -> Result<bool, String> {
            self.calls += 1;
            self.results.pop_front().unwrap_or(Ok(true))
        }
    }

    #[test]
    fn driver_restores_through_the_seams() {
        let mut probe = FakeProbe {
            script: VecDeque::from(vec![up(true), down(), up(false), up(true)]),
            last: None,
        };
        let mut restorer = FakeRestorer {
            expectation: Some(ExpectedDocument {
                lines: vec!["router:".to_string()],
            }),
            results: VecDeque::from(vec![Ok(true)]),
            calls: 0,
        };
        run_watchdog(&mut probe, &mut restorer, Some(4), Duration::ZERO);
        assert_eq!(restorer.calls, 1);
    }

    #[test]
    fn driver_never_restores_without_an_expectation() {
        let mut probe = FakeProbe {
            script: VecDeque::from(vec![down(), up(false), up(false)]),
            last: None,
        };
        let mut restorer = FakeRestorer::default();
        run_watchdog(&mut probe, &mut restorer, Some(3), Duration::ZERO);
        assert_eq!(restorer.calls, 0);
    }

    #[test]
    fn restore_reapplies_an_identical_document_through_the_engine() {
        // The restart state: the saved document file is
        // unchanged, so the runtime re-convergence
        // would early-return; the watchdog's full-sync
        // restore must still execute `vtyctl apply`
        // against zebra-rs.
        use crate::realtarget::{FakeRunner, FakeVppApiOps, RealTarget, TargetConfig};
        use std::sync::Mutex;

        #[derive(Clone, Default)]
        struct SharedRunner(Arc<Mutex<FakeRunner>>);

        impl CommandRunner for SharedRunner {
            fn run(&mut self, argv: &[&str], stdin: Option<&str>) -> Result<CmdOutput, String> {
                self.0.lock().expect("runner lock").run(argv, stdin)
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new().respond("show running-config", CmdOutput::ok("router:\n  static:\n")),
        )));
        let cfg = TargetConfig {
            state_dir: dir.path().to_path_buf(),
            host_config_path: dir.path().join("dhcpd.conf"),
            ..TargetConfig::default()
        };
        let target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let engine = Arc::new(
            SyncEngine::with_options_and_target(
                dir.path(),
                ControlPlane::ZebraRs,
                DataPlane::Kernel,
                Box::new(target),
            )
            .unwrap(),
        );
        // The saved state: one static route, already
        // applied, document identical to what the
        // restore re-renders.
        let requests = vec![serde_json::json!({
            "entity": "agent", "message": "add-route",
            "params": {"addr": "10.20.0.0/16", "via": "203.0.113.1"}
        })];
        let plan = EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Kernel,
            routing_yaml: vec![
                "router:".to_string(),
                "  static:".to_string(),
                "    ipv4:".to_string(),
                "      route:".to_string(),
                "      - prefix: 10.20.0.0/16".to_string(),
                "        nexthop:".to_string(),
                "        - address: 203.0.113.1".to_string(),
            ],
            ..Default::default()
        };
        Applier::new(dir.path())
            .unwrap()
            .save_applied(&saved_state(plan, requests))
            .unwrap();
        let mut restorer = EngineZebraRestorer::new(engine, dir.path()).unwrap();
        assert!(restorer.expectation().is_some());
        assert_eq!(restorer.restore(), Ok(true));
        let calls = runner
            .0
            .lock()
            .expect("runner lock")
            .calls_matching("vtyctl apply");
        assert_eq!(calls, 1, "the identical document is still applied");
    }
}
