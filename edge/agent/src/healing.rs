// SPDX-License-Identifier: AGPL-3.0-or-later
//! The healing engine (ED-17): opt-in, policy-driven
//! automatic remediation of degraded tunnels and
//! monitored links.
//!
//! What the original's "AI Based Network Healing"
//! actually is, from the evidence (design 12.9):
//! management-backend automation with no learning or
//! baselining anywhere in the shipped code — STUN
//! public-address churn feeds a rate limiter (5
//! changes in an hour blocks the interface for an
//! hour), blocked interfaces have their tunnels set
//! *pending* (reconstruction stops) with a
//! notification carrying a human recommendation, a
//! periodic task releases the pending state once the
//! block lapses, and a separate "self-healing"
//! reconfig loop reconciles device-reported drift
//! under its own error limiter (5 errors in a minute
//! blocks for an hour and raises the `Failed
//! self-healing` notification). The "AI" is the
//! marketing name over event detection, limiters and
//! notifications.
//!
//! That mechanism cannot be replicated as-is here:
//! it lives in the management backend (reflexion's
//! backend has no STUN subsystem and no pending-
//! tunnel state machine), and its primary signal —
//! STUN-observed public-address churn — has no agent
//! counterpart (daemonconf refuses `stun` at startup:
//! there is no STUN subsystem). What reflexion's sync
//! engine already does continuously — converge the
//! device to the desired configuration — is the
//! drift-reconciliation half by construction. This
//! module is the remaining, agent-side half, designed
//! to the signals this agent actually has:
//!
//! - **Signals.** Per-tunnel quality from the ML-07
//!   quality monitor's published snapshot
//!   (`quality-state.json`, [`crate::monitor`]) and
//!   per-link state from the link monitor's published
//!   state (`link-monitor-state.json`, ED-15). A
//!   tunnel policy can only trigger while quality is
//!   being measured for its tunnel — today that is
//!   while a `link-quality` multilink policy keeps
//!   the ML-07 gate open — and the engine reports
//!   that condition as `no-signal`, never as healthy.
//!   Quality older than [`QUALITY_FRESH_SECS`] is
//!   refused, the steering loop's staleness
//!   discipline applied to a less urgent consumer.
//! - **Policy.** Nothing heals unless a policy in
//!   the applied configuration enables it
//!   (`add-healing-policy`, a reflexion-designed
//!   carriage — the original has no device-side
//!   policy resource). Policies arrive through the
//!   sync path and are read back from the persisted
//!   applied plan, like the link monitors'.
//! - **Actions.** `restart-tunnel` re-establishes a
//!   tunnel by re-converging the applied set without
//!   the tunnel's requests and then with them,
//!   through the sync engine — the only applier —
//!   via [`SyncEngine::resync`], so the manoeuvre
//!   records no configuration history (the AG-10
//!   rollback snapshot is never the tunnel-less
//!   intermediate set). `report` records the trigger
//!   and actuates nothing; it is the only action a
//!   link policy may take, a monitored link having
//!   no safe executor (the link monitor observes and
//!   reports by design, ED-15).
//! - **Guardrails.** A trigger must hold for the
//!   policy's `sustain-cycles` consecutive
//!   evaluations; after an action the policy cools
//!   down for `cooldown-secs`; after `max-attempts`
//!   actions the policy is *exhausted* and stops
//!   until the target is seen healthy again (the
//!   recovery stand-down also resets the attempt
//!   budget). Every trigger, action and outcome is
//!   recorded in `healing-state.json` and surfaced
//!   in the stats reply and `show --healing`, so an
//!   operator can audit what the automation did and
//!   why.
//!
//! Designed out, with reasons (design 12.9): the
//! original's STUN-churn suppression and
//! pending-tunnel state (no STUN subsystem, no
//! backend pending state to set); recommendation
//! generation (the fork's recommendations are text
//! for a human in a notification — the audit record
//! here carries the trigger facts instead);
//! route-metric or steering actuation from healing
//! (multilink's own machinery owns steering; a
//! second writer is forbidden).
//!
//! The decision core ([`HealingEngine`]) is pure
//! logic over signal snapshots and is unit tested
//! with scripted feeds; the production thread adds
//! the clock, the state files and the sync-engine
//! executor. Live remediation on real tunnels is
//! Phase 6 territory (ED-02).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::edge::{HealingAction, HealingPolicy, HealingTargetKind};
use crate::linkmonitor::LinkReport;
use crate::monitor::QualityEntry;
use crate::sync::SyncEngine;

/// The evaluation tick of the production thread.
pub const EVAL_TICK: Duration = Duration::from_secs(5);

/// Quality published more than this many seconds ago
/// is not a signal (the producers publish every
/// second; this tolerates a stalled producer without
/// ever acting on history).
pub const QUALITY_FRESH_SECS: u64 = 30;

/// The runtime-state file, in the agent state
/// directory.
pub const STATE_FILE: &str = "healing-state.json";

/// The audit log keeps at most this many events.
const MAX_EVENTS: usize = 100;

/// The signal view one evaluation runs over.
#[derive(Debug, Default, Clone)]
pub struct Signals {
    /// Per-tunnel quality, keyed `tunnel-<id>` (the
    /// ML-07 monitor's published snapshot).
    pub tunnels: BTreeMap<String, QualityEntry>,
    /// Per-link state, keyed by device id (the link
    /// monitor's published state).
    pub links: BTreeMap<String, LinkReport>,
}

/// One policy's trigger assessment at an evaluation.
#[derive(Debug, Clone, PartialEq)]
pub enum Assessment {
    /// The target breaches its policy now.
    Breach(String),
    /// The target is measured and within its policy.
    Healthy,
    /// No fresh signal exists for the target.
    NoSignal,
}

/// Assesses one policy against the signals at `now`
/// (unix seconds). Pure; the engine's counting and
/// guardrails build on this.
pub fn assess(policy: &HealingPolicy, signals: &Signals, now: u64) -> Assessment {
    match policy.target {
        HealingTargetKind::Tunnel => {
            let key = format!("tunnel-{}", policy.tunnel_id.as_deref().unwrap_or(""));
            let Some(entry) = signals.tunnels.get(&key) else {
                return Assessment::NoSignal;
            };
            if now.saturating_sub(entry.at_unix) > QUALITY_FRESH_SECS {
                return Assessment::NoSignal;
            }
            let mut breaches = Vec::new();
            if let Some(max) = policy.max_loss_pct {
                if entry.loss_pct > max {
                    breaches.push(format!("loss {:.1}% > {max:.1}%", entry.loss_pct));
                }
            }
            if let Some(max) = policy.max_rtt_ms {
                if entry.delay_ms > max {
                    breaches.push(format!("rtt {:.0}ms > {max:.0}ms", entry.delay_ms));
                }
            }
            if breaches.is_empty() {
                Assessment::Healthy
            } else {
                Assessment::Breach(breaches.join(", "))
            }
        }
        HealingTargetKind::Link => {
            match signals.links.get(policy.dev_id.as_deref().unwrap_or("")) {
                None => Assessment::NoSignal,
                Some(report) if report.connected => Assessment::Healthy,
                Some(_) => Assessment::Breach("link down".to_string()),
            }
        }
    }
}

/// A decision the engine reached: the executor runs
/// the actuating kind, both kinds are recorded.
#[derive(Debug, Clone, PartialEq)]
pub enum HealDecision {
    /// Re-establish the tunnel through the sync
    /// engine.
    RestartTunnel {
        /// The deciding policy.
        policy_id: String,
        /// The tunnel to re-establish.
        tunnel_id: String,
        /// The trigger facts (the breach text).
        trigger: String,
    },
    /// Record the trigger; actuate nothing.
    Report {
        /// The deciding policy.
        policy_id: String,
        /// What the policy watches (`tunnel-<id>` or
        /// the link's device id).
        target: String,
        /// The trigger facts.
        trigger: String,
    },
}

/// One policy's runtime state, persisted in the
/// state file so cooldowns and attempt budgets
/// survive restarts.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PolicyRuntime {
    /// Consecutive breaching evaluations so far.
    pub breach_cycles: u64,
    /// Actions taken since the target was last seen
    /// healthy.
    pub attempts: u64,
    /// No action before this time (unix seconds).
    pub cooldown_until: u64,
    /// The attempt budget is spent; the policy waits
    /// for a healthy sighting.
    pub exhausted: bool,
    /// The last assessment's kind (`breach`,
    /// `healthy`, `no-signal`), for reporting.
    pub last_assessment: String,
    /// When the policy last acted (unix seconds).
    pub last_action_at: Option<u64>,
}

/// One audit-log event: a trigger that fired, with
/// its outcome.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HealEvent {
    /// When the decision was taken (unix seconds).
    pub at_unix: u64,
    /// The deciding policy.
    pub policy_id: String,
    /// What the policy watches.
    pub target: String,
    /// The trigger facts.
    pub trigger: String,
    /// The action taken (`restart-tunnel` or
    /// `report`).
    pub action: String,
    /// The outcome (`ok`, or the executor's error).
    pub outcome: String,
}

/// The persisted healing state: per-policy runtimes
/// and the bounded audit log.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HealingState {
    /// Runtime state by policy id.
    #[serde(default)]
    pub policies: BTreeMap<String, PolicyRuntime>,
    /// The audit log, oldest first.
    #[serde(default)]
    pub events: Vec<HealEvent>,
}

/// The healing decision core: per-policy counting
/// and guardrails over signal snapshots. Pure logic;
/// the production thread feeds it and executes what
/// it decides.
#[derive(Debug, Default)]
pub struct HealingEngine {
    /// Runtime state by policy id.
    pub runtimes: BTreeMap<String, PolicyRuntime>,
}

impl HealingEngine {
    /// One evaluation over the applied `policies`:
    /// updates the runtimes and returns the decisions
    /// whose triggers held past every guardrail.
    /// Policies no longer in the set are forgotten
    /// (a configuration change restarts a policy's
    /// budget, as a link monitor's tracker restarts
    /// with its definition).
    pub fn evaluate(
        &mut self,
        now: u64,
        policies: &[HealingPolicy],
        signals: &Signals,
    ) -> Vec<HealDecision> {
        self.runtimes
            .retain(|id, _| policies.iter().any(|policy| &policy.id == id));
        let mut decisions = Vec::new();
        for policy in policies {
            let runtime = self.runtimes.entry(policy.id.clone()).or_default();
            match assess(policy, signals, now) {
                Assessment::Healthy => {
                    runtime.last_assessment = "healthy".to_string();
                    runtime.breach_cycles = 0;
                    if runtime.attempts > 0 || runtime.exhausted {
                        // Recovery stand-down: the
                        // target is well again, so the
                        // attempt budget refills.
                        runtime.attempts = 0;
                        runtime.exhausted = false;
                    }
                }
                Assessment::NoSignal => {
                    runtime.last_assessment = "no-signal".to_string();
                    runtime.breach_cycles = 0;
                }
                Assessment::Breach(trigger) => {
                    runtime.last_assessment = "breach".to_string();
                    runtime.breach_cycles += 1;
                    if runtime.breach_cycles < policy.sustain_cycles {
                        continue;
                    }
                    if runtime.exhausted || now < runtime.cooldown_until {
                        continue;
                    }
                    if runtime.attempts >= policy.max_attempts {
                        runtime.exhausted = true;
                        continue;
                    }
                    runtime.attempts += 1;
                    runtime.cooldown_until = now + policy.cooldown_secs;
                    runtime.last_action_at = Some(now);
                    runtime.breach_cycles = 0;
                    if runtime.attempts >= policy.max_attempts {
                        runtime.exhausted = true;
                    }
                    decisions.push(match policy.action {
                        HealingAction::RestartTunnel => HealDecision::RestartTunnel {
                            policy_id: policy.id.clone(),
                            tunnel_id: policy.tunnel_id.clone().unwrap_or_default(),
                            trigger,
                        },
                        HealingAction::Report => HealDecision::Report {
                            policy_id: policy.id.clone(),
                            target: target_label(policy),
                            trigger,
                        },
                    });
                }
            }
        }
        decisions
    }
}

/// The reporting label of a policy's target.
pub fn target_label(policy: &HealingPolicy) -> String {
    match policy.target {
        HealingTargetKind::Tunnel => {
            format!("tunnel-{}", policy.tunnel_id.as_deref().unwrap_or(""))
        }
        HealingTargetKind::Link => policy.dev_id.clone().unwrap_or_default(),
    }
}

fn state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(STATE_FILE)
}

/// Loads the persisted healing state (the default,
/// empty state when none was ever written or the
/// file cannot be parsed).
pub fn load_healing_state(state_dir: &Path) -> HealingState {
    match std::fs::read_to_string(state_path(state_dir)) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => HealingState::default(),
    }
}

/// Persists the healing state with the store's
/// stage + fsync + rename discipline.
pub fn save_healing_state(state_dir: &Path, state: &HealingState) -> Result<(), String> {
    let staging = state_dir.join(format!("{STATE_FILE}.staging"));
    let target = state_path(state_dir);
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&staging)?;
        use std::io::Write;
        file.write_all(serde_json::to_string(state).unwrap_or_default().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&staging, &target)
    })();
    write.map_err(|err| format!("cannot persist healing state: {err}"))
}

/// Appends one event to the audit log, keeping the
/// newest `MAX_EVENTS` entries.
pub fn record_event(state: &mut HealingState, event: HealEvent) {
    state.events.push(event);
    if state.events.len() > MAX_EVENTS {
        let excess = state.events.len() - MAX_EVENTS;
        state.events.drain(..excess);
    }
}

/// Re-establishes one tunnel through the sync
/// engine: the applied set is re-converged without
/// the tunnel's requests (the dataplane tears the
/// tunnel down) and then with the full set (it is
/// built again). Both passes go through
/// [`SyncEngine::resync`], so no configuration
/// history is recorded. A failed teardown restores
/// the full set before returning the error, so a
/// failed restart never leaves the tunnel removed.
pub fn restart_tunnel(engine: &SyncEngine, tunnel_id: &str) -> Result<String, String> {
    let state = engine
        .applier()
        .applied_state()
        .map_err(|err| err.to_string())?
        .ok_or("no applied configuration yet")?;
    let key = format!("tunnel:{tunnel_id}");
    let (kept, removed): (Vec<Value>, Vec<Value>) = state
        .requests
        .iter()
        .cloned()
        .partition(|request| crate::sync::entity_key(request) != key);
    if removed.is_empty() {
        return Err(format!("tunnel {tunnel_id} is not in the applied set"));
    }
    if let Err(err) = engine.resync(&kept) {
        let _ = engine.resync(&state.requests);
        return Err(format!("tunnel teardown failed: {err}"));
    }
    engine
        .resync(&state.requests)
        .map_err(|err| format!("tunnel restore failed: {err}"))?;
    Ok(format!(
        "tunnel {tunnel_id} re-established ({} request(s) re-converged)",
        removed.len()
    ))
}

// ----------------------------------------------------------------
// The production healing thread.
// ----------------------------------------------------------------

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Spawns the production healing thread: every
/// [`EVAL_TICK`] it re-reads the persisted applied
/// state (the policies are whatever the sync engine
/// last converged), the published quality and link
/// signals, evaluates the policies, executes the
/// decisions (tunnel restarts through the shared
/// sync engine) and persists the runtimes and audit
/// log. All actuation happens on this dedicated
/// thread, never inside the channel-loop task.
///
/// The daemon starts it only with the real target:
/// the file target's state describes no real tunnels
/// or links to heal. Errors are reported on stderr
/// and the next tick retries.
pub fn spawn_healing(engine: Arc<SyncEngine>, state_dir: PathBuf) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let applier = match crate::applier::Applier::new(&state_dir) {
            Ok(applier) => applier,
            Err(err) => {
                eprintln!("healing: cannot open state dir: {err}");
                return;
            }
        };
        let mut state = load_healing_state(&state_dir);
        let mut core = HealingEngine {
            runtimes: state.policies.clone(),
        };
        loop {
            let now = now_unix();
            match applier.applied_state() {
                Ok(Some(applied)) if !applied.plan.healing_policies.is_empty() => {
                    let signals = Signals {
                        tunnels: crate::monitor::load_quality_state(&state_dir),
                        links: crate::linkmonitor::load_link_state(&state_dir),
                    };
                    let decisions = core.evaluate(now, &applied.plan.healing_policies, &signals);
                    for decision in decisions {
                        let (policy_id, target, trigger, action, outcome) = match &decision {
                            HealDecision::RestartTunnel {
                                policy_id,
                                tunnel_id,
                                trigger,
                            } => {
                                let outcome = match restart_tunnel(&engine, tunnel_id) {
                                    Ok(note) => {
                                        eprintln!(
                                            "healing: policy {policy_id}: {note} \
                                             (trigger: {trigger})"
                                        );
                                        "ok".to_string()
                                    }
                                    Err(err) => {
                                        eprintln!(
                                            "healing: policy {policy_id}: restart of \
                                             tunnel {tunnel_id} failed: {err} \
                                             (trigger: {trigger})"
                                        );
                                        format!("failed: {err}")
                                    }
                                };
                                (
                                    policy_id.clone(),
                                    format!("tunnel-{tunnel_id}"),
                                    trigger.clone(),
                                    "restart-tunnel".to_string(),
                                    outcome,
                                )
                            }
                            HealDecision::Report {
                                policy_id,
                                target,
                                trigger,
                            } => {
                                eprintln!("healing: policy {policy_id}: {target}: {trigger}");
                                (
                                    policy_id.clone(),
                                    target.clone(),
                                    trigger.clone(),
                                    "report".to_string(),
                                    "recorded".to_string(),
                                )
                            }
                        };
                        record_event(
                            &mut state,
                            HealEvent {
                                at_unix: now,
                                policy_id,
                                target,
                                trigger,
                                action,
                                outcome,
                            },
                        );
                    }
                    state.policies = core.runtimes.clone();
                    if let Err(err) = save_healing_state(&state_dir, &state) {
                        eprintln!("healing: {err}");
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    eprintln!("healing: cannot read applied state: {err}");
                }
            }
            std::thread::sleep(EVAL_TICK);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edge::{HealingAction, HealingPolicy, HealingTargetKind};

    fn tunnel_policy(action: HealingAction) -> HealingPolicy {
        HealingPolicy {
            id: "p1".to_string(),
            target: HealingTargetKind::Tunnel,
            tunnel_id: Some("7".to_string()),
            dev_id: None,
            max_loss_pct: Some(20.0),
            max_rtt_ms: Some(300.0),
            sustain_cycles: 3,
            action,
            cooldown_secs: 900,
            max_attempts: 3,
        }
    }

    fn quality(loss: f64, delay: f64, at: u64) -> Signals {
        Signals {
            tunnels: BTreeMap::from([(
                "tunnel-7".to_string(),
                QualityEntry {
                    loss_pct: loss,
                    delay_ms: delay,
                    jitter_ms: 5.0,
                    at_unix: at,
                },
            )]),
            links: BTreeMap::new(),
        }
    }

    fn bad(at: u64) -> Signals {
        quality(50.0, 100.0, at)
    }

    fn good(at: u64) -> Signals {
        quality(0.0, 40.0, at)
    }

    #[test]
    fn trigger_fires_only_after_sustain_cycles() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::Report)];
        assert!(engine.evaluate(100, &policies, &bad(100)).is_empty());
        assert!(engine.evaluate(105, &policies, &bad(105)).is_empty());
        let decisions = engine.evaluate(110, &policies, &bad(110));
        assert_eq!(decisions.len(), 1);
        match &decisions[0] {
            HealDecision::Report {
                policy_id,
                target,
                trigger,
            } => {
                assert_eq!(policy_id, "p1");
                assert_eq!(target, "tunnel-7");
                assert!(trigger.contains("loss 50.0% > 20.0%"), "{trigger}");
            }
            other => panic!("expected a report decision, got {other:?}"),
        }
    }

    #[test]
    fn rtt_breach_alone_triggers() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::Report)];
        let signals = quality(0.0, 900.0, 100);
        engine.evaluate(100, &policies, &signals);
        engine.evaluate(105, &policies, &signals);
        let decisions = engine.evaluate(110, &policies, &signals);
        assert_eq!(decisions.len(), 1);
    }

    #[test]
    fn cooldown_suppresses_until_it_lapses() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::Report)];
        for t in [100, 105, 110] {
            engine.evaluate(t, &policies, &bad(t));
        }
        // Sustained breach right after the action:
        // the sustain count rebuilds but the cooldown
        // (900 s from t=110) suppresses every firing.
        for t in [200, 205, 210, 500, 505, 510] {
            assert!(
                engine.evaluate(t, &policies, &bad(t)).is_empty(),
                "fired during cooldown at {t}"
            );
        }
        // After the cooldown lapses the still-held
        // trigger fires again.
        let decisions = engine.evaluate(1015, &policies, &bad(1015));
        assert_eq!(decisions.len(), 1);
    }

    #[test]
    fn attempt_cap_exhausts_until_recovery() {
        let mut engine = HealingEngine::default();
        let mut policy = tunnel_policy(HealingAction::Report);
        policy.cooldown_secs = 10;
        policy.sustain_cycles = 1;
        let policies = vec![policy];
        // Three actions (the cap), each after its
        // cooldown.
        for t in [100, 200, 300] {
            assert_eq!(engine.evaluate(t, &policies, &bad(t)).len(), 1, "at {t}");
        }
        // Capped: no fourth action however long the
        // breach holds.
        for t in [400, 500, 600] {
            assert!(engine.evaluate(t, &policies, &bad(t)).is_empty(), "at {t}");
        }
        assert!(engine.runtimes["p1"].exhausted);
        // A healthy sighting stands the policy down
        // and refills the budget.
        engine.evaluate(700, &policies, &good(700));
        assert!(!engine.runtimes["p1"].exhausted);
        assert_eq!(engine.runtimes["p1"].attempts, 0);
        assert_eq!(engine.evaluate(800, &policies, &bad(800)).len(), 1);
    }

    #[test]
    fn healthy_evaluation_resets_the_breach_count() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::Report)];
        engine.evaluate(100, &policies, &bad(100));
        engine.evaluate(105, &policies, &bad(105));
        engine.evaluate(110, &policies, &good(110));
        // The breach count restarted, so two more
        // breaching evaluations do not fire.
        assert!(engine.evaluate(115, &policies, &bad(115)).is_empty());
        assert!(engine.evaluate(120, &policies, &bad(120)).is_empty());
    }

    #[test]
    fn stale_quality_is_no_signal_not_a_breach() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::Report)];
        // Published long before `now`: refused.
        for t in [10_000, 10_005, 10_010] {
            assert!(engine.evaluate(t, &policies, &bad(100)).is_empty());
        }
        assert_eq!(engine.runtimes["p1"].last_assessment, "no-signal");
        // No quality at all is also no-signal.
        let mut engine = HealingEngine::default();
        assert!(engine
            .evaluate(100, &policies, &Signals::default())
            .is_empty());
        assert_eq!(engine.runtimes["p1"].last_assessment, "no-signal");
    }

    #[test]
    fn restart_action_decides_a_restart() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::RestartTunnel)];
        engine.evaluate(100, &policies, &bad(100));
        engine.evaluate(105, &policies, &bad(105));
        let decisions = engine.evaluate(110, &policies, &bad(110));
        assert!(matches!(
            decisions.as_slice(),
            [HealDecision::RestartTunnel { tunnel_id, .. }] if tunnel_id == "7"
        ));
    }

    #[test]
    fn link_policy_fires_on_link_down() {
        let mut engine = HealingEngine::default();
        let policy = HealingPolicy {
            id: "l1".to_string(),
            target: HealingTargetKind::Link,
            tunnel_id: None,
            dev_id: Some("pci:0000:00:08.0".to_string()),
            max_loss_pct: None,
            max_rtt_ms: None,
            sustain_cycles: 2,
            action: HealingAction::Report,
            cooldown_secs: 60,
            max_attempts: 2,
        };
        let down = Signals {
            tunnels: BTreeMap::new(),
            links: BTreeMap::from([(
                "pci:0000:00:08.0".to_string(),
                LinkReport {
                    ifname: "wan0".to_string(),
                    rtt: 0.0,
                    drop_rate: 100.0,
                    connected: false,
                },
            )]),
        };
        let policies = vec![policy];
        assert!(engine.evaluate(100, &policies, &down).is_empty());
        let decisions = engine.evaluate(105, &policies, &down);
        assert_eq!(decisions.len(), 1);
    }

    #[test]
    fn removed_policy_is_forgotten() {
        let mut engine = HealingEngine::default();
        let policies = vec![tunnel_policy(HealingAction::Report)];
        engine.evaluate(100, &policies, &bad(100));
        assert!(engine.runtimes.contains_key("p1"));
        engine.evaluate(105, &[], &bad(105));
        assert!(engine.runtimes.is_empty());
    }

    fn tunnel_set(addr: &str) -> Vec<Value> {
        vec![
            serde_json::json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": addr, "addr6": "",
                "gateway": "203.0.113.1", "metric": 100
            }}),
            serde_json::json!({"entity": "agent", "message": "add-tunnel", "params": {
                "tunnel-id": 7, "encryption-mode": "psk",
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
            }}),
        ]
    }

    #[test]
    fn restart_reconverges_the_tunnel_and_records_no_history() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let v1 = tunnel_set("203.0.113.2/30");
        let v2 = tunnel_set("203.0.113.6/30");
        engine.sync(&v1, false).unwrap();
        engine.sync(&v2, false).unwrap();
        // The AG-10 snapshot names the pre-change set.
        let previous = engine.applier().previous_applied_state().unwrap().unwrap();
        assert_eq!(previous.requests, v1);

        let note = restart_tunnel(&engine, "7").unwrap();
        assert!(note.contains("re-established"), "{note}");
        // The applied set is the full set again, and
        // the restart recorded no history: the
        // rollback snapshot still names v1, not the
        // tunnel-less intermediate set.
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, v2);
        let previous = engine.applier().previous_applied_state().unwrap().unwrap();
        assert_eq!(previous.requests, v1);
    }

    #[test]
    fn restart_of_an_unknown_tunnel_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        engine.sync(&tunnel_set("203.0.113.2/30"), false).unwrap();
        let err = restart_tunnel(&engine, "99").unwrap_err();
        assert!(err.contains("not in the applied set"), "{err}");
    }

    #[test]
    fn state_file_round_trips_and_the_log_is_bounded() {
        let dir =
            std::env::temp_dir().join(format!("reflexion-healing-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = HealingState::default();
        for i in 0..(MAX_EVENTS + 5) {
            record_event(
                &mut state,
                HealEvent {
                    at_unix: i as u64,
                    policy_id: "p1".to_string(),
                    target: "tunnel-7".to_string(),
                    trigger: "loss".to_string(),
                    action: "report".to_string(),
                    outcome: "recorded".to_string(),
                },
            );
        }
        assert_eq!(state.events.len(), MAX_EVENTS);
        assert_eq!(state.events[0].at_unix, 5);
        save_healing_state(&dir, &state).unwrap();
        assert_eq!(load_healing_state(&dir), state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
