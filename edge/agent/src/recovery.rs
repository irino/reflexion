// SPDX-License-Identifier: AGPL-3.0-or-later
//! The connection-recovery watchdog (AG-10): when the
//! management connection is lost shortly after a
//! configuration change, roll the device back to the
//! configuration it had before that change, so a bad push
//! cannot strand the device away from its backend.
//!
//! The original's design (traced in
//! `reference/flexiagent-src/fwwatchdog.py` and
//! `fwrecover_connection.py`): the connection loop reports
//! every connect attempt's outcome to the watchdog
//! (`fwagent.py` calls `update_connection_status` after
//! each attempt). A persisted failure counter ignores the
//! first failure; from the second, if recovery is idle, a
//! ladder of recoveries starts. Each rung gets two further
//! failed attempts before it is marked failed and the next
//! rung runs; a successful connection stops the active rung
//! as recovered. The rungs are, in order: stop the router
//! (only when the configuration changed within
//! `watchdog.connection.router_cfg_window` — default 240 s,
//! 0 disables the whole recovery — and VPP runs), apply
//! the recovery netplan (a minimal known-good netplan
//! regenerated on every successful connection), reset
//! autosense to factory defaults, and reboot. State —
//! the machine's state, the active rung, the failure
//! counters — is persisted in the agent's database, so an
//! episode survives a daemon restart.
//!
//! The reflexion mapping keeps the discipline and the
//! trigger, and replaces the ladder's substance with the
//! one recovery this architecture has: the previous
//! applied configuration. The sync engine snapshots the
//! prior applied state on every successful configuration
//! change (see [`crate::sync`]); the watchdog's single
//! rung re-converges to that snapshot through the engine
//! — the watchdog is a trigger, never a second writer.
//! The window heuristic carries over unchanged: a rollback
//! is only attempted when the last configuration change is
//! inside `router_cfg_window`, because only then is a
//! configuration change the plausible cause; window 0 is
//! the user's disable, and — as in the original, whose
//! remaining rungs all assume the configuration may be
//! touched — nothing else is tried instead. The state
//! machine below is pure (connection outcomes and the
//! clock in, actions out) and its record is persisted in
//! `recovery.json` in the state directory on every
//! transition, so an armed episode survives an agent
//! restart, including one the bad configuration causes.
//!
//! Conscious deviations from the original, each forced by
//! the architecture or recorded against it:
//!
//! - The netplan / autosense / reboot rungs have no
//!   equivalent: this agent owns no netplan files (the
//!   host configuration is the sync engine's plans, not
//!   netplan), has no autosense subsystem, and does not
//!   reboot the host (process supervision is systemd's).
//!   When the rollback rung cannot start (stale change,
//!   no snapshot) or fails its two trials, the machine
//!   lands in FAILED — the state the original lands in
//!   when its applicable rungs are exhausted.
//! - The original vetoes recovery when its WAN monitor
//!   reports the internet reachable (the outage is then
//!   presumably the management side's). This agent has no
//!   WAN-monitor internet probe to consult — the quality
//!   monitor (ML-07) measures multilink link quality, not
//!   internet reachability — so recovery proceeds on
//!   reconnect failures alone.
//! - The original reports a connect attempt to the
//!   watchdog only when it drew no response at all; an
//!   active rejection does not count. Here every failed
//!   channel connection attempt counts (the WebSocket
//!   handshake's failure modes do not separate cleanly).
//! - The original's RECOVERED state has no active rung
//!   left to feed, and its update path dereferences that
//!   absence (the dispatcher swallows the exception, so
//!   nothing happens). Here RECOVERED arms like IDLE: a
//!   fresh failure sequence can start a new episode.
//! - `configure agent connection recovery stop` in the
//!   original restores the netplan files the recovery
//!   displaced, without touching the daemon's state
//!   machine. Here the CLI stop disarms the persisted
//!   record and, when a rollback is in effect, re-applies
//!   the displaced request set through the sync engine
//!   (see [`crate::cli`]) — the same "leave recovery mode,
//!   put back what recovery displaced" semantics over
//!   this agent's configuration store.

use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The state-dir file holding the watchdog's persisted
/// record.
pub const RECOVERY_FILE: &str = "recovery.json";

/// The original's default `router_cfg_window`
/// (`fwglobals.DEFAULT_WATCHDOG_ROUTER_CFG_WINDOW`).
pub const DEFAULT_ROUTER_CFG_WINDOW: Duration = Duration::from_secs(240);

/// The daemon configuration's `agent.watchdog.connection`
/// settings (AG-10), as [`crate::daemonconf`] applies
/// them. The defaults are the original's compiled-in
/// ones: the watchdog is on, with a 240-second
/// configuration-change window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionWatchdogSettings {
    /// `watchdog.connection.enabled` (default true).
    pub enabled: bool,
    /// `watchdog.connection.router_cfg_window`: how
    /// recent the last configuration change must be for
    /// a rollback to be attempted. Zero disables the
    /// recovery (the original's user opt-out).
    pub router_cfg_window: Duration,
}

impl Default for ConnectionWatchdogSettings {
    fn default() -> Self {
        ConnectionWatchdogSettings {
            enabled: true,
            router_cfg_window: DEFAULT_ROUTER_CFG_WINDOW,
        }
    }
}

/// The recovery state machine's states, named as the
/// original's `FwRecoveryState` — the name is what
/// `show --watchdog connection` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum RecoveryState {
    /// No episode in progress, none owed.
    #[default]
    Idle,
    /// A rollback has been fired and is being judged by
    /// the reconnect outcomes.
    InProgress,
    /// The rollback could not start or did not restore
    /// the connection; the watchdog will not try again
    /// until a connection succeeds.
    Failed,
    /// A rollback restored the connection; the device is
    /// running on the rolled-back configuration until a
    /// new configuration application supersedes it.
    Recovered,
}

impl RecoveryState {
    /// The original's state name (`FwRecoveryState`).
    pub fn as_str(&self) -> &'static str {
        match self {
            RecoveryState::Idle => "IDLE",
            RecoveryState::InProgress => "IN_PROGRESS",
            RecoveryState::Failed => "FAILED",
            RecoveryState::Recovered => "RECOVERED",
        }
    }
}

/// What the watchdog's driver must do after feeding an
/// outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    /// Nothing to do.
    None,
    /// Re-converge to the previous applied configuration
    /// through the sync engine
    /// ([`crate::sync::SyncEngine::rollback_to_previous`]).
    RollbackToPrevious,
}

/// The connection-recovery watchdog: settings plus the
/// persisted episode record. The record half is
/// serialised to [`RECOVERY_FILE`] wholesale; the
/// settings ride along in memory only (they come from
/// the daemon configuration, not the record).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RecoveryWatchdog {
    /// The applied `watchdog.connection` settings.
    #[serde(skip)]
    pub settings: ConnectionWatchdogSettings,
    /// The state machine's state.
    #[serde(default)]
    state: RecoveryState,
    /// Consecutive failed connect attempts (the
    /// original persists the same counter). Reset by a
    /// successful connection and by an operator stop.
    #[serde(default)]
    reconnect_failures: u32,
    /// Failed connect attempts since the rollback was
    /// fired; the original gives each recovery rung two
    /// trials before marking it failed.
    #[serde(default)]
    rollback_failures: u32,
    /// When the applied configuration last changed
    /// (unix seconds), recorded on every successful
    /// configuration application — the signature polling
    /// of the original, fed by the sync engine's hook
    /// instead of a timer thread.
    #[serde(default)]
    config_changed_at: Option<u64>,
    /// When the current episode's rollback was fired
    /// (unix seconds).
    #[serde(default)]
    recovery_started_at: Option<u64>,
    /// Whether the device is currently running on a
    /// configuration this watchdog rolled back to.
    #[serde(default)]
    rolled_back: bool,
    /// The request set the rollback displaced (the
    /// applied set at rollback time), retained so an
    /// operator stop can put it back, as the original's
    /// stop restores the netplan files recovery silenced.
    #[serde(default)]
    displaced_requests: Option<Vec<Value>>,
}

impl RecoveryWatchdog {
    /// A fresh watchdog (no record on disk) under
    /// `settings`.
    pub fn new(settings: ConnectionWatchdogSettings) -> Self {
        RecoveryWatchdog {
            settings,
            state: RecoveryState::default(),
            reconnect_failures: 0,
            rollback_failures: 0,
            config_changed_at: None,
            recovery_started_at: None,
            rolled_back: false,
            displaced_requests: None,
        }
    }

    fn path(state_dir: &Path) -> PathBuf {
        state_dir.join(RECOVERY_FILE)
    }

    fn staging_path(state_dir: &Path) -> PathBuf {
        state_dir.join("recovery-staging.json")
    }

    /// Loads the persisted record from `state_dir`,
    /// falling back to a fresh record when the file is
    /// missing or unreadable: the record is an episode
    /// cache, not configuration, and a corrupt one must
    /// not break the channel — the next transition
    /// rewrites it.
    pub fn load(state_dir: &Path, settings: ConnectionWatchdogSettings) -> Self {
        let mut watchdog = RecoveryWatchdog::new(settings);
        if let Ok(text) = fs::read_to_string(Self::path(state_dir)) {
            if let Ok(mut parsed) = serde_json::from_str::<RecoveryWatchdog>(&text) {
                parsed.settings = watchdog.settings.clone();
                watchdog = parsed;
            }
        }
        watchdog
    }

    /// Persists the record with the state directory's
    /// stage + fsync + rename discipline.
    pub fn save(&self, state_dir: &Path) -> Result<(), String> {
        let staging = Self::staging_path(state_dir);
        let write = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&staging)?;
            file.write_all(serde_json::to_string(self)?.as_bytes())?;
            file.sync_all()?;
            fs::rename(&staging, Self::path(state_dir))
        })();
        write.map_err(|err| format!("cannot persist {RECOVERY_FILE}: {err}"))
    }

    /// The state machine's state.
    pub fn state(&self) -> RecoveryState {
        self.state
    }

    /// Consecutive failed connect attempts so far.
    pub fn reconnect_failures(&self) -> u32 {
        self.reconnect_failures
    }

    /// When the applied configuration last changed
    /// (unix seconds), if ever.
    pub fn config_changed_at(&self) -> Option<u64> {
        self.config_changed_at
    }

    /// When the current episode's rollback was fired
    /// (unix seconds), if one is in progress or was
    /// fired and not yet superseded.
    pub fn recovery_started_at(&self) -> Option<u64> {
        self.recovery_started_at
    }

    /// Whether the device is running on a rolled-back
    /// configuration.
    pub fn rolled_back(&self) -> bool {
        self.rolled_back
    }

    /// The request set the rollback displaced, if a
    /// rollback is in effect.
    pub fn displaced_requests(&self) -> Option<&[Value]> {
        self.displaced_requests.as_deref()
    }

    /// Records a successful configuration application
    /// that changed the applied set. The device is then
    /// on backend-issued configuration, so a rollback in
    /// effect is superseded: its displaced set is
    /// dropped and a RECOVERED state settles to IDLE.
    pub fn note_config_changed(&mut self, now: SystemTime) {
        self.config_changed_at = Some(unix_secs(now));
        if self.rolled_back {
            self.rolled_back = false;
            self.displaced_requests = None;
        }
        if self.state == RecoveryState::Recovered {
            self.state = RecoveryState::Idle;
        }
    }

    /// Feeds a successful connection: the failure
    /// counters reset, an episode in progress is judged
    /// recovered, and the machine settles to RECOVERED
    /// while a rollback is in effect, IDLE otherwise —
    /// including from FAILED, as in the original.
    pub fn on_connected(&mut self) {
        self.reconnect_failures = 0;
        self.rollback_failures = 0;
        self.state = if self.rolled_back {
            RecoveryState::Recovered
        } else {
            RecoveryState::Idle
        };
    }

    /// Feeds a failed connect attempt. `has_rollback_target`
    /// is whether a previous applied configuration exists
    /// to roll back to. Returns the action the driver
    /// must perform (the rollback itself is the caller's,
    /// through the sync engine).
    pub fn on_connect_failed(
        &mut self,
        now: SystemTime,
        has_rollback_target: bool,
    ) -> RecoveryAction {
        self.reconnect_failures += 1;
        match self.state {
            RecoveryState::Failed => RecoveryAction::None,
            RecoveryState::InProgress => {
                self.rollback_failures += 1;
                if self.rollback_failures >= 2 {
                    self.state = RecoveryState::Failed;
                }
                RecoveryAction::None
            }
            RecoveryState::Idle | RecoveryState::Recovered => {
                // Ignore the first failure — give the
                // reconnect loop one more chance, as the
                // original does.
                if self.reconnect_failures < 2 {
                    return RecoveryAction::None;
                }
                if self.settings.router_cfg_window.is_zero() {
                    // '0' means 'disabled by user'. The
                    // original marks the configuration
                    // recovery disabled and stops the whole
                    // process (its other rungs would desync
                    // the configuration from the backend);
                    // its reported state for the episode is
                    // FAILED.
                    self.state = RecoveryState::Failed;
                    return RecoveryAction::None;
                }
                let recent = self.config_changed_at.is_some_and(|changed| {
                    unix_secs(now).saturating_sub(changed)
                        <= self.settings.router_cfg_window.as_secs()
                });
                if !recent || !has_rollback_target {
                    // A configuration change is not the
                    // plausible cause (or there is nothing
                    // to roll back to): the ladder's only
                    // rung cannot start, which is the
                    // original's exhausted-ladder outcome.
                    self.state = RecoveryState::Failed;
                    return RecoveryAction::None;
                }
                self.state = RecoveryState::InProgress;
                self.recovery_started_at = Some(unix_secs(now));
                self.rollback_failures = 0;
                RecoveryAction::RollbackToPrevious
            }
        }
    }

    /// Records that the rollback was applied: the device
    /// now runs on the previous configuration, and
    /// `displaced` — the request set it replaced — is
    /// retained for an operator stop.
    pub fn note_rollback_applied(&mut self, displaced: Vec<Value>) {
        self.rolled_back = true;
        self.displaced_requests = Some(displaced);
    }

    /// Ends the recovery episode (the operator's
    /// `configure agent connection recovery stop`):
    /// disarms the machine and clears the counters.
    /// Returns the state the machine was in. The
    /// rolled-back record is *not* cleared here — the
    /// caller clears it with [`Self::clear_rolled_back`]
    /// once the displaced configuration has been put
    /// back (or decides to leave recovery in effect).
    pub fn stop(&mut self) -> RecoveryState {
        let prior = self.state;
        self.state = RecoveryState::Idle;
        self.reconnect_failures = 0;
        self.rollback_failures = 0;
        self.recovery_started_at = None;
        prior
    }

    /// Clears the rolled-back record (the device is no
    /// longer treated as running on a recovery
    /// configuration; the displaced set is dropped).
    pub fn clear_rolled_back(&mut self) {
        self.rolled_back = false;
        self.displaced_requests = None;
    }
}

/// Seconds since the unix epoch (saturating at 0 for
/// pre-epoch clocks, which do not occur in practice).
fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(window_secs: u64) -> ConnectionWatchdogSettings {
        ConnectionWatchdogSettings {
            enabled: true,
            router_cfg_window: Duration::from_secs(window_secs),
        }
    }

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// A watchdog whose configuration changed at t=1000.
    fn armed(window_secs: u64) -> RecoveryWatchdog {
        let mut watchdog = RecoveryWatchdog::new(settings(window_secs));
        watchdog.note_config_changed(at(1000));
        watchdog
    }

    #[test]
    fn first_failure_is_ignored_second_fires_the_rollback() {
        let mut watchdog = armed(240);
        assert_eq!(
            watchdog.on_connect_failed(at(1100), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Idle);
        assert_eq!(
            watchdog.on_connect_failed(at(1160), true),
            RecoveryAction::RollbackToPrevious
        );
        assert_eq!(watchdog.state(), RecoveryState::InProgress);
        assert_eq!(watchdog.recovery_started_at(), Some(1160));
    }

    #[test]
    fn reconnect_after_rollback_recovers() {
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), true);
        assert_eq!(
            watchdog.on_connect_failed(at(1160), true),
            RecoveryAction::RollbackToPrevious
        );
        watchdog.note_rollback_applied(vec![json!({ "message": "add-interface" })]);
        watchdog.on_connected();
        assert_eq!(watchdog.state(), RecoveryState::Recovered);
        assert_eq!(watchdog.reconnect_failures(), 0);
        assert!(watchdog.rolled_back());
    }

    #[test]
    fn two_trials_then_the_episode_fails() {
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), true);
        watchdog.on_connect_failed(at(1160), true);
        // The rollback was fired; two further failures
        // exhaust its trials.
        assert_eq!(
            watchdog.on_connect_failed(at(1300), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::InProgress);
        assert_eq!(
            watchdog.on_connect_failed(at(1400), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Failed);
        // FAILED is terminal until a connection succeeds.
        assert_eq!(
            watchdog.on_connect_failed(at(1500), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Failed);
        watchdog.on_connected();
        assert_eq!(watchdog.state(), RecoveryState::Idle);
    }

    #[test]
    fn stale_configuration_change_does_not_roll_back() {
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), true);
        // The change is 300 s old at the second failure:
        // outside the 240 s window.
        assert_eq!(
            watchdog.on_connect_failed(at(1300), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Failed);
    }

    #[test]
    fn no_configuration_change_does_not_roll_back() {
        let mut watchdog = RecoveryWatchdog::new(settings(240));
        watchdog.on_connect_failed(at(1100), true);
        assert_eq!(
            watchdog.on_connect_failed(at(1160), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Failed);
    }

    #[test]
    fn no_rollback_target_does_not_roll_back() {
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), false);
        assert_eq!(
            watchdog.on_connect_failed(at(1160), false),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Failed);
    }

    #[test]
    fn zero_window_disables_the_recovery() {
        let mut watchdog = armed(0);
        watchdog.on_connect_failed(at(1100), true);
        assert_eq!(
            watchdog.on_connect_failed(at(1160), true),
            RecoveryAction::None
        );
        assert_eq!(watchdog.state(), RecoveryState::Failed);
    }

    #[test]
    fn configuration_push_supersedes_a_rollback() {
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), true);
        watchdog.on_connect_failed(at(1160), true);
        watchdog.note_rollback_applied(vec![json!({ "message": "add-interface" })]);
        watchdog.on_connected();
        assert_eq!(watchdog.state(), RecoveryState::Recovered);
        watchdog.note_config_changed(at(2000));
        assert_eq!(watchdog.state(), RecoveryState::Idle);
        assert!(!watchdog.rolled_back());
        assert!(watchdog.displaced_requests().is_none());
        assert_eq!(watchdog.config_changed_at(), Some(2000));
    }

    #[test]
    fn stop_disarms_and_reports_the_prior_state() {
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), true);
        watchdog.on_connect_failed(at(1160), true);
        assert_eq!(watchdog.stop(), RecoveryState::InProgress);
        assert_eq!(watchdog.state(), RecoveryState::Idle);
        assert_eq!(watchdog.reconnect_failures(), 0);
        // After a stop, a fresh failure sequence starts
        // from the first-failure grace again.
        assert_eq!(
            watchdog.on_connect_failed(at(1200), true),
            RecoveryAction::None
        );
    }

    #[test]
    fn record_roundtrips_through_the_state_dir() {
        let dir = tempfile::tempdir().unwrap();
        let mut watchdog = armed(240);
        watchdog.on_connect_failed(at(1100), true);
        watchdog.on_connect_failed(at(1160), true);
        watchdog.note_rollback_applied(vec![json!({ "message": "add-interface" })]);
        watchdog.save(dir.path()).unwrap();
        // The settings are not persisted; the loading
        // side's settings win.
        let loaded = RecoveryWatchdog::load(dir.path(), settings(600));
        assert_eq!(loaded.settings.router_cfg_window, Duration::from_secs(600));
        assert_eq!(loaded.state(), RecoveryState::InProgress);
        assert_eq!(loaded.reconnect_failures(), 2);
        assert_eq!(loaded.config_changed_at(), Some(1000));
        assert_eq!(loaded.recovery_started_at(), Some(1160));
        assert!(loaded.rolled_back());
        assert_eq!(
            loaded.displaced_requests(),
            Some([json!({ "message": "add-interface" })].as_slice())
        );
    }

    #[test]
    fn missing_or_corrupt_record_loads_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = RecoveryWatchdog::load(dir.path(), settings(240));
        assert_eq!(loaded.state(), RecoveryState::Idle);
        std::fs::write(dir.path().join(RECOVERY_FILE), "{ not json").unwrap();
        let loaded = RecoveryWatchdog::load(dir.path(), settings(240));
        assert_eq!(loaded.state(), RecoveryState::Idle);
    }
}
