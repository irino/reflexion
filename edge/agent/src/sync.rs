// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Phase 5 sync engine: turns `sync-device` request sets
//! into dataplane changes, following the original flexiEdge
//! agent's discipline (design section 11):
//!
//! - The engine diffs the desired request set against the last
//!   applied one, entity by entity. Identical entities are
//!   ignored, changed ones are re-applied, missing ones are
//!   retracted — the "smart sync"; the dataplane keeps running.
//! - `type: "full-sync"`, a first sync, a state marked failed,
//!   or a smart sync that fails all escalate to applying the
//!   whole plan ("full sync").
//! - A failed delta first rolls back by re-applying the
//!   previous plan in full; only if that also fails does the
//!   engine escalate to the full sync of the desired set.
//!   Every full apply is a *replacement*: the target also
//!   receives the displaced plan, so state present only in
//!   the old plan is retracted rather than left behind
//!   (F5). A partial failure is recorded `failed`, forcing
//!   the next sync to retry the replacement.
//! - Every successful sync that changes the applied set
//!   snapshots the displaced state as the *previous*
//!   applied state (`applied-previous.json`): the
//!   connection-recovery watchdog's rollback target
//!   (AG-10, see [`crate::recovery`]).
//!   [`SyncEngine::rollback_to_previous`] re-converges to
//!   it without rotating the snapshot.
//!
//! What "apply" means physically is the [`PlanTarget`]'s job.
//! The target bundled here, [`FileTarget`], persists the
//! resulting plan text in the state directory — the seam the
//! VPP binary-API / vtysh target plugs into later. Interface
//! names are resolved through the target as well.

use crate::applier::{AppliedState, Applier, ApplyError};
use crate::edge::{translate_with_physical_names, ControlPlane, DataPlane, EdgePlan};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// The physical side of a sync: a dataplane that plans are
/// applied to.
pub trait PlanTarget: Send {
    /// Resolves the VPP interface name for each backend
    /// `dev_id` on this machine (design section 11.5: the
    /// names come from the dataplane side — its interface
    /// dump and the agent's own records — never from host
    /// naming conventions).
    fn interface_names(&mut self, dev_ids: &[String]) -> HashMap<String, String>;
    /// Resolves the physical kernel netdev name for
    /// each ED-18a af-packet WAN `dev_id` (design
    /// section 3.4): the listed WANs only, keyed by
    /// the requested `dev_id` spelling, so the
    /// translator can render the QoS HTB tree on the
    /// physical netdev. Targets without a physical
    /// dataplane (the file target) and every other
    /// data plane return the default empty map; a QoS
    /// policy bound to a device absent from the map
    /// keeps patch 47's counted degradation and the
    /// real target's pre-flight refuses the
    /// disagreement before applying.
    fn physical_interface_names(&mut self, _dev_ids: &[String]) -> HashMap<String, String> {
        HashMap::new()
    }
    /// Replaces whatever the target holds with `plan`.
    fn apply_full(&mut self, plan: &EdgePlan) -> Result<(), String>;
    /// Replaces `previous` with `plan`, retracting state
    /// present only in `previous`. Targets whose full apply
    /// already converges the whole state (the file target)
    /// keep the default; physical targets override it so a
    /// full sync over partial or displaced state leaves no
    /// residue (F5).
    fn apply_full_replacing(
        &mut self,
        plan: &EdgePlan,
        _previous: &EdgePlan,
    ) -> Result<(), String> {
        self.apply_full(plan)
    }
    /// Applies the `apply` lines and retracts the `retract`
    /// lines; `resulting` is the plan the target converges to
    /// (targets that track whole plans may simply adopt it).
    fn apply_delta(
        &mut self,
        apply: &EdgePlan,
        retract: &EdgePlan,
        resulting: &EdgePlan,
    ) -> Result<(), String>;
    /// Re-converges the runtime-derived state of the
    /// already-applied `plan` after an observer fact
    /// changed (finding F61): the WAN default-route
    /// candidates' effective metrics / learned gateways
    /// fold in the runtime overlay at converge time, so
    /// an overlay-only change must reach the target even
    /// though the desired request set — and therefore
    /// the plan diff — is unchanged. This is not an
    /// apply: it must not re-program the plan's other
    /// sections, and it runs under the same single
    /// writer (the sync engine's target lock) as every
    /// apply. Targets with no runtime-derived state
    /// (the file target) keep the default no-op.
    fn converge_runtime(&mut self, _plan: &EdgePlan) -> Result<(), String> {
        Ok(())
    }
    /// The multilink state this target wants persisted
    /// in the applied state after a successful apply
    /// (design 5.1). Targets without multilink state
    /// return the default (empty) state.
    fn multilink_state(&self) -> crate::multilink::MultilinkState {
        crate::multilink::MultilinkState::default()
    }
    /// The multilink ("path selection") statistics for a
    /// `get-router-stats` request, in the original
    /// agent's shape. Targets without a multilink
    /// dataplane report the empty shape.
    fn router_stats(&mut self, _reset: bool) -> Result<crate::multilink::MultilinkStats, String> {
        Ok(crate::multilink::MultilinkStats::default())
    }
    /// Cumulative interface/tunnel counters for the
    /// statistics poll (F7), keyed by
    /// [`crate::edge::StatInterface::snapshot_key`].
    /// Devices that cannot be read are simply absent —
    /// the poll reports zero deltas for them and keeps
    /// their previous baseline. Targets without a
    /// physical dataplane (the file target) report none.
    fn interface_counters(
        &mut self,
        _wanted: &[crate::edge::StatInterface],
    ) -> std::collections::BTreeMap<String, crate::stats::CounterSet> {
        std::collections::BTreeMap::new()
    }
}

/// A [`PlanTarget`] that persists the resulting plan text as
/// `plan-current.txt` in the state directory, with the store's
/// stage + fsync + rename discipline.
#[derive(Debug)]
pub struct FileTarget {
    dir: PathBuf,
}

impl FileTarget {
    /// Creates a file target rooted at `dir` (created when
    /// missing).
    pub fn new(dir: impl AsRef<std::path::Path>) -> Result<Self, ApplyError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;
        Ok(FileTarget { dir })
    }

    fn store(&self, plan: &EdgePlan) -> Result<(), String> {
        let staging = self.dir.join("plan-staging.txt");
        let current = self.dir.join("plan-current.txt");
        let write = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&staging)?;
            file.write_all(render_plan(plan).as_bytes())?;
            file.sync_all()?;
            fs::rename(&staging, &current)
        })();
        write.map_err(|err| format!("cannot persist plan: {err}"))
    }
}

impl PlanTarget for FileTarget {
    fn interface_names(&mut self, dev_ids: &[String]) -> HashMap<String, String> {
        // Placeholder convention of the file target: the
        // dev_id with `:` and `.` flattened to `-`
        // (pci:0000:00:08.0 -> pci-0000-00-08-0). The VPP
        // target replaces this with real resolution.
        dev_ids
            .iter()
            .map(|dev_id| (dev_id.clone(), dev_id.replace([':', '.'], "-")))
            .collect()
    }

    fn apply_full(&mut self, plan: &EdgePlan) -> Result<(), String> {
        self.store(plan)
    }

    fn apply_delta(
        &mut self,
        _apply: &EdgePlan,
        _retract: &EdgePlan,
        resulting: &EdgePlan,
    ) -> Result<(), String> {
        self.store(resulting)
    }
}

/// Renders a plan the way the `plan` subcommand prints it.
pub fn render_plan(plan: &EdgePlan) -> String {
    let mut out = String::new();
    let sections: [(&str, &Vec<String>); 7] = [
        ("vpp cli", &plan.vpp_cli),
        ("frr config", &plan.frr_config),
        ("zebra-rs system config", &plan.system_config),
        ("zebra-rs config", &plan.routing_yaml),
        ("vpp api", &plan.vpp_api),
        ("host config", &plan.host_config),
        ("host commands", &plan.host_commands),
    ];
    for (name, lines) in sections {
        out.push_str(&format!("# {name}\n"));
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("# host files\n");
    for file in &plan.host_files {
        out.push_str(&format!("{} mode {:04o}\n", file.path, file.mode));
        out.push_str(&file.content);
        if !file.content.ends_with('\n') {
            out.push('\n');
        }
    }
    out.push_str("# link monitors\n");
    for def in &plan.link_monitors {
        let (kind, targets_key) = match def.kind {
            crate::edge::LinkMonitorKind::Icmp => ("icmp", "servers"),
            crate::edge::LinkMonitorKind::Http => ("http", "urls"),
        };
        out.push_str(&format!(
            "link-monitor {} {kind} {targets_key} {} timeout {} attempts {} threshold {}\n",
            def.id,
            def.targets.join(","),
            def.timeout_ms,
            def.attempts,
            def.threshold
        ));
    }
    for link in &plan.monitored_links {
        out.push_str(&format!(
            "monitored-link {} if {} monitor {}\n",
            link.dev_id,
            link.ifname,
            link.monitor_id.as_deref().unwrap_or("defaults")
        ));
    }
    out.push_str("# healing policies\n");
    for policy in &plan.healing_policies {
        let (target, target_id) = match policy.target {
            crate::edge::HealingTargetKind::Tunnel => {
                ("tunnel", policy.tunnel_id.as_deref().unwrap_or(""))
            }
            crate::edge::HealingTargetKind::Link => {
                ("link", policy.dev_id.as_deref().unwrap_or(""))
            }
        };
        let action = match policy.action {
            crate::edge::HealingAction::RestartTunnel => "restart-tunnel",
            crate::edge::HealingAction::Report => "report",
        };
        out.push_str(&format!(
            "healing-policy {} {target} {} loss {} rtt {} sustain {} action {} cooldown {} attempts {}\n",
            policy.id,
            target_id,
            policy
                .max_loss_pct
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".to_string()),
            policy
                .max_rtt_ms
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".to_string()),
            policy.sustain_cycles,
            action,
            policy.cooldown_secs,
            policy.max_attempts
        ));
    }
    out.push_str("# stat interfaces\n");
    for entry in &plan.stat_interfaces {
        out.push_str(&format!(
            "stat-interface {} {} if {} source {}\n",
            entry.key,
            if entry.tunnel { "tunnel" } else { "interface" },
            entry.device,
            if entry.kernel { "kernel" } else { "vpp" }
        ));
    }
    out.push_str("# networkmanager connections\n");
    for conn in &plan.nm_connections {
        out.push_str(&format!(
            "nm-connection {} {} if {} dev {}\n",
            conn.name,
            conn.kind.nm_type(),
            conn.ifname,
            conn.dev_id
        ));
        for property in &conn.properties {
            // Secret values never render (AG-11): the
            // plan text is persisted and printed.
            out.push_str(&format!(
                "  {} {}\n",
                property.key,
                property.display_value()
            ));
        }
    }
    out.push_str("# default routes\n");
    for candidate in &plan.default_routes {
        out.push_str(&format!(
            "default-route {} {} dev {} via {} if {} host {} metric {} monitor {}\n",
            candidate.family.prefix(),
            candidate.origin.token(),
            candidate.dev_id,
            candidate.nexthop.as_deref().unwrap_or("learned"),
            candidate.interface,
            candidate.host_interface.as_deref().unwrap_or("-"),
            candidate.metric,
            if candidate.monitored {
                candidate.monitor_id.as_deref().unwrap_or("defaults")
            } else {
                "none"
            }
        ));
    }
    for iface in &plan.forwarding_interfaces {
        out.push_str(&format!("forwarding-interface {iface}\n"));
    }
    out.push_str("# cradle punt\n");
    for iface in &plan.cradle_punt.interfaces {
        out.push_str(&format!("cradle-punt attach {iface}\n"));
    }
    for addr in &plan.cradle_punt.local_addresses {
        out.push_str(&format!("cradle-punt local {addr}\n"));
    }
    for svi in &plan.cradle_punt.svi_interfaces {
        out.push_str(&format!("cradle-punt svi {svi}\n"));
    }
    for routed in &plan.cradle_punt.routed_interfaces {
        out.push_str(&format!("cradle-punt routed {routed}\n"));
    }
    out.push_str("# notes\n");
    for line in &plan.notes {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// How a sync converged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// The whole plan was applied.
    Full,
    /// Only the delta was applied.
    Smart,
    /// Nothing differed; nothing was applied.
    Noop,
}

impl SyncMode {
    /// The wire name used in sync replies.
    pub fn as_str(&self) -> &'static str {
        match self {
            SyncMode::Full => "full",
            SyncMode::Smart => "smart",
            SyncMode::Noop => "noop",
        }
    }
}

/// The outcome of a successful sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// How the sync converged.
    pub mode: SyncMode,
    /// Entities present only in the desired set.
    pub added: usize,
    /// Entities present only in the applied set.
    pub removed: usize,
    /// Entities present in both with different parameters.
    pub modified: usize,
    /// A smart sync failed and the full sync recovered it.
    pub recovered: bool,
    /// The desired plan's disclosure notes (F81): counted
    /// degradations and plane asymmetries the operator must
    /// see in the apply response, on every convergence mode
    /// including a no-op re-apply. Notes never carry secret
    /// values (the translator masks them at generation).
    pub notes: Vec<String>,
}

/// The sync engine: an [`Applier`] (state) plus a [`PlanTarget`].
pub struct SyncEngine {
    applier: Applier,
    target: Mutex<Box<dyn PlanTarget>>,
    plane: ControlPlane,
    dataplane: DataPlane,
    /// Notified after a sync successfully *changed* the
    /// applied set (the connection-recovery watchdog's
    /// configuration-change record, AG-10). Set by the
    /// daemon; absent everywhere else.
    on_config_applied: Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>>,
}

impl SyncEngine {
    /// An engine over `state_dir` with the bundled
    /// [`FileTarget`] and the FRR control plane.
    pub fn new(state_dir: impl AsRef<std::path::Path>) -> Result<Self, ApplyError> {
        Self::with_options(state_dir, ControlPlane::Frr, DataPlane::VppDpdk)
    }

    /// An engine over `state_dir` with the bundled
    /// [`FileTarget`] and the given control and data
    /// planes.
    pub fn with_options(
        state_dir: impl AsRef<std::path::Path>,
        plane: ControlPlane,
        dataplane: DataPlane,
    ) -> Result<Self, ApplyError> {
        let target = FileTarget::new(&state_dir)?;
        Self::with_options_and_target(state_dir, plane, dataplane, Box::new(target))
    }

    /// An engine over `state_dir` with a caller-provided
    /// target and the given control and data planes — the
    /// constructor the daemon's `--target real` path uses
    /// (previously `with_target` silently forced the
    /// FRR/VPP-DPDK planes regardless of the CLI selection).
    pub fn with_options_and_target(
        state_dir: impl AsRef<std::path::Path>,
        plane: ControlPlane,
        dataplane: DataPlane,
        target: Box<dyn PlanTarget>,
    ) -> Result<Self, ApplyError> {
        let applier = Applier::new(&state_dir)?;
        Ok(SyncEngine::from_parts(applier, plane, dataplane, target))
    }

    /// An engine with a caller-provided target (tests, and the
    /// real dataplane target later). The planes default to
    /// FRR / VPP-DPDK; callers that selected other planes use
    /// [`SyncEngine::with_options_and_target`].
    pub fn with_target(applier: Applier, target: Box<dyn PlanTarget>) -> Self {
        SyncEngine::from_parts(applier, ControlPlane::Frr, DataPlane::VppDpdk, target)
    }

    fn from_parts(
        applier: Applier,
        plane: ControlPlane,
        dataplane: DataPlane,
        target: Box<dyn PlanTarget>,
    ) -> Self {
        SyncEngine {
            applier,
            target: Mutex::new(target),
            plane,
            dataplane,
            on_config_applied: Mutex::new(None),
        }
    }

    /// Installs the hook notified after a sync
    /// successfully changes the applied set (see the
    /// field's documentation). The watchdog's own
    /// rollback sync does not fire it: a rollback is a
    /// recovery action, not a configuration change.
    pub fn set_config_applied_hook(&self, hook: std::sync::Arc<dyn Fn() + Send + Sync>) {
        *self.on_config_applied.lock().expect("config hook mutex") = Some(hook);
    }

    /// The control plane this engine translates for.
    pub fn plane(&self) -> ControlPlane {
        self.plane
    }

    /// The data plane this engine translates for.
    pub fn dataplane(&self) -> DataPlane {
        self.dataplane
    }

    /// The underlying state store (version bookkeeping, router
    /// state, rollback of the Phase 4 configuration record).
    pub fn applier(&self) -> &Applier {
        &self.applier
    }

    /// Synchronizes the dataplane to `desired` (a sync-device
    /// `requests` array). `full_sync` is the backend's explicit
    /// `type: "full-sync"`.
    pub fn sync(&self, desired: &[Value], full_sync: bool) -> Result<SyncReport, String> {
        self.sync_impl(desired, full_sync, true)
    }

    /// Re-converges to the previous applied configuration
    /// — the connection-recovery watchdog's rollback
    /// (AG-10). The rollback is a full sync of the
    /// snapshotted prior request set with the history
    /// recording switched off: it must neither rotate
    /// the snapshot (the pre-change state stays the
    /// rollback target until a genuine configuration
    /// application supersedes it) nor fire the
    /// configuration-applied hook.
    pub fn rollback_to_previous(&self) -> Result<SyncReport, String> {
        let previous = self
            .applier
            .previous_applied_state()
            .map_err(|err| err.to_string())?
            .ok_or_else(|| "no previous configuration snapshot to roll back to".to_string())?;
        self.sync_impl(&previous.requests, true, false)
    }

    /// Re-converges to `desired` as automation, not as
    /// a configuration change: the healing engine's
    /// tunnel restart (ED-17) removes a tunnel's
    /// requests and restores them through this entry.
    /// Like the watchdog's rollback, it records no
    /// history — the intermediate (tunnel-less) set
    /// must never become the AG-10 rollback snapshot,
    /// and the configuration-applied hook must not
    /// stamp a change the operator never made.
    pub fn resync(&self, desired: &[Value]) -> Result<SyncReport, String> {
        self.sync_impl(desired, false, false)
    }

    /// Re-converges the runtime-derived state of the
    /// applied plan after an observer fact changed
    /// (finding F61): the link-monitor / carrier /
    /// learned-gateway overlay, or the kernel main-table
    /// mirror it feeds. The desired request set does
    /// not change on an overlay tick, so routing this
    /// through [`SyncEngine::resync`] is absorbed by
    /// the empty-diff `Noop` and the candidate
    /// convergence never runs — tranche 25's carrier
    /// exclusion and monitor watermark were recorded
    /// in the overlay and never actuated. This entry
    /// instead hands the persisted applied plan to
    /// [`PlanTarget::converge_runtime`] under the
    /// target lock (the single writer), without
    /// touching the applied record, its history, or
    /// the configuration-applied hook: no configuration
    /// changed. A failed applied state, or one from
    /// other planes, escalates to the ordinary sync
    /// (which forces a full replacement) rather than
    /// converging runtime state over a plan that is
    /// not known to be installed. With nothing applied
    /// there is nothing to converge.
    pub fn reconverage_runtime(&self) -> Result<(), String> {
        let state = self
            .applier
            .applied_state()
            .map_err(|err| err.to_string())?;
        let Some(state) = state else {
            return Ok(());
        };
        if state.failed || state.plan.plane != self.plane || state.plan.dataplane != self.dataplane
        {
            self.sync_impl(&state.requests, false, false)?;
            return Ok(());
        }
        let mut target = self.target.lock().expect("sync target mutex");
        target.converge_runtime(&state.plan)
    }

    fn sync_impl(
        &self,
        desired: &[Value],
        full_sync: bool,
        record_history: bool,
    ) -> Result<SyncReport, String> {
        let state = self
            .applier
            .applied_state()
            .map_err(|err| err.to_string())?;
        let (old_requests, old_plan, old_multilink, force_full) = match &state {
            Some(state) => (
                state.requests.clone(),
                state.plan.clone(),
                state.multilink.clone(),
                state.failed,
            ),
            None => (
                Vec::new(),
                EdgePlan::default(),
                crate::multilink::MultilinkState::default(),
                true,
            ),
        };
        let diff = diff_requests(&old_requests, desired);
        let mut target = self.target.lock().expect("sync target mutex");
        // Names are resolved by the target side before
        // translation: several verbs cannot render without
        // the VPP name of the interfaces they touch.
        let dev_ids = collect_dev_ids(desired);
        let names = target.interface_names(&dev_ids);
        // ED-18a step 3: the physical netdev names the
        // HTB rendering targets, from the same target
        // evidence as the VPP names.
        let physical_names = target.physical_interface_names(&dev_ids);
        let new_plan = translate_with_physical_names(
            desired,
            &names,
            &physical_names,
            self.plane,
            self.dataplane,
        )
        .map_err(|err| err.to_string())?;
        // A control-plane or data-plane switch re-renders
        // everything; converge with a full apply rather
        // than a cross-plane delta.
        let plane_changed = state.as_ref().is_some_and(|state| {
            state.plan.plane != self.plane || state.plan.dataplane != self.dataplane
        });

        if full_sync || force_full || plane_changed {
            if let Err(err) = target.apply_full_replacing(&new_plan, &old_plan) {
                // Keep the previous state authoritative, marked
                // failed so the next sync retries a full apply.
                // With no prior state the desired set itself
                // is the record: its partial residue is what
                // the retry must retract or complete.
                let (requests, plan) = if state.is_some() {
                    (old_requests, old_plan)
                } else {
                    (desired.to_vec(), new_plan.clone())
                };
                let _ = self.applier.save_applied(&AppliedState {
                    requests,
                    plan,
                    failed: true,
                    multilink: old_multilink.clone(),
                });
                return Err(format!("full sync failed: {err}"));
            }
            self.save_with_history(
                &state,
                desired,
                &new_plan,
                &target.multilink_state(),
                record_history,
            )?;
            return Ok(SyncReport {
                mode: SyncMode::Full,
                added: diff.added,
                removed: diff.removed,
                modified: diff.modified,
                recovered: false,
                notes: new_plan.notes.clone(),
            });
        }

        let (apply, retract) = diff_plans(&old_plan, &new_plan);
        if diff.is_empty() && plan_is_empty(&apply) && plan_is_empty(&retract) {
            return Ok(SyncReport {
                mode: SyncMode::Noop,
                added: 0,
                removed: 0,
                modified: 0,
                recovered: false,
                notes: new_plan.notes.clone(),
            });
        }

        match target.apply_delta(&apply, &retract, &new_plan) {
            Ok(()) => {
                self.save_with_history(
                    &state,
                    desired,
                    &new_plan,
                    &target.multilink_state(),
                    record_history,
                )?;
                Ok(SyncReport {
                    mode: SyncMode::Smart,
                    added: diff.added,
                    removed: diff.removed,
                    modified: diff.modified,
                    recovered: false,
                    notes: new_plan.notes.clone(),
                })
            }
            Err(delta_err) => {
                // Roll back to the previous plan; escalate to a
                // full sync of the desired set when even that
                // fails (the original agent's recovery shape).
                if target.apply_full_replacing(&old_plan, &new_plan).is_ok() {
                    // The delta partially applied before it
                    // failed; even a successful rollback is
                    // recorded failed so the next sync
                    // re-runs the replacement instead of
                    // trusting possibly-residual state.
                    let _ = self.applier.save_applied(&AppliedState {
                        requests: old_requests.clone(),
                        plan: old_plan.clone(),
                        failed: true,
                        multilink: old_multilink.clone(),
                    });
                    return Err(format!(
                        "smart sync failed ({delta_err}); previous plan restored"
                    ));
                }
                match target.apply_full_replacing(&new_plan, &old_plan) {
                    Ok(()) => {
                        self.save_with_history(
                            &state,
                            desired,
                            &new_plan,
                            &target.multilink_state(),
                            record_history,
                        )?;
                        Ok(SyncReport {
                            mode: SyncMode::Full,
                            added: diff.added,
                            removed: diff.removed,
                            modified: diff.modified,
                            recovered: true,
                            notes: new_plan.notes.clone(),
                        })
                    }
                    Err(full_err) => {
                        let _ = self.applier.save_applied(&AppliedState {
                            requests: old_requests,
                            plan: old_plan,
                            failed: true,
                            multilink: old_multilink.clone(),
                        });
                        Err(format!(
                            "smart sync failed ({delta_err}); rollback and full sync \
                             also failed ({full_err})"
                        ))
                    }
                }
            }
        }
    }

    /// Applies one incremental `add-*` / `remove-*` / `modify-*`
    /// job by merging it into the applied request set and
    /// running a normal sync over the result.
    pub fn incremental(&self, job: &Value) -> Result<SyncReport, String> {
        let state = self
            .applier
            .applied_state()
            .map_err(|err| err.to_string())?
            .ok_or("no applied configuration yet; waiting for sync-device")?;
        let desired = merge_incremental(&state.requests, job);
        // A certificate redistribution modify-tunnel
        // (ED-02a.1, P6-13b) must re-converge in
        // full even when the parameters are unchanged:
        // on the device that just rotated, the plan is
        // identical but the local key/certificate files
        // changed under it, and only a full apply
        // re-runs the VPP local-key load and the
        // strongSwan mirror/load. The backend marks
        // these jobs with ikev2.remote-cert-applied
        // (the original's field).
        let cert_redistribution = job.get("message").and_then(Value::as_str)
            == Some("modify-tunnel")
            && job
                .get("params")
                .and_then(|params| params.get("ikev2"))
                .and_then(|ikev2| ikev2.get("remote-cert-applied"))
                .and_then(Value::as_bool)
                .is_some();
        self.sync(&desired, cert_redistribution)
    }

    fn save(
        &self,
        requests: &[Value],
        plan: &EdgePlan,
        multilink: &crate::multilink::MultilinkState,
    ) -> Result<(), String> {
        self.applier
            .save_applied(&AppliedState {
                requests: requests.to_vec(),
                plan: plan.clone(),
                failed: false,
                multilink: multilink.clone(),
            })
            .map_err(|err| err.to_string())
    }

    /// [`SyncEngine::save`] plus the history recording
    /// (AG-10): when a sync successfully *changed* the
    /// applied set, the displaced state becomes the
    /// previous-applied snapshot — the connection-recovery
    /// watchdog's rollback target — and the
    /// configuration-applied hook fires. Both are
    /// best-effort after the authoritative applied save
    /// above (the snapshot is written from the state the
    /// sync loaded on entry, so a failure here leaves a
    /// stale-but-valid earlier snapshot, never a corrupt
    /// one). The watchdog's rollback sync passes
    /// `record_history = false` and skips both.
    fn save_with_history(
        &self,
        prior: &Option<AppliedState>,
        requests: &[Value],
        plan: &EdgePlan,
        multilink: &crate::multilink::MultilinkState,
        record_history: bool,
    ) -> Result<(), String> {
        self.save(requests, plan, multilink)?;
        if record_history {
            if let Some(prior) = prior {
                if prior.requests != requests {
                    let _ = self.applier.save_previous_applied(prior);
                    let hook = self
                        .on_config_applied
                        .lock()
                        .expect("config hook mutex")
                        .clone();
                    if let Some(hook) = hook {
                        hook();
                    }
                }
            }
        }
        Ok(())
    }

    /// The multilink ("path selection") statistics for a
    /// `get-router-stats` request, collected through the
    /// target. Targets without a multilink dataplane
    /// report the empty shape.
    pub fn router_stats(&self, reset: bool) -> Result<crate::multilink::MultilinkStats, String> {
        let mut target = self.target.lock().expect("sync target mutex");
        target.router_stats(reset)
    }

    /// Cumulative interface/tunnel counters for the
    /// statistics poll (F7), collected through the
    /// target.
    pub fn interface_counters(
        &self,
        wanted: &[crate::edge::StatInterface],
    ) -> std::collections::BTreeMap<String, crate::stats::CounterSet> {
        let mut target = self.target.lock().expect("sync target mutex");
        target.interface_counters(wanted)
    }
}

/// Collects every `dev_id` / `devId` string appearing in the
/// request set's parameters (recursively: nested rule objects
/// reference interfaces too), in first-seen order.
pub fn collect_dev_ids(requests: &[Value]) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, inner) in map {
                    if key == "dev_id" || key == "devId" {
                        if let Some(text) = inner.as_str() {
                            if !text.is_empty() && !out.iter().any(|seen| seen == text) {
                                out.push(text.to_string());
                            }
                        }
                    }
                    walk(inner, out);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for request in requests {
        if let Some(params) = request.get("params") {
            walk(params, &mut out);
        }
    }
    out
}

/// Whether a plan carries no applicable lines (notes do not
/// count: they are never applied or retracted).
fn plan_is_empty(plan: &EdgePlan) -> bool {
    plan.vpp_cli.is_empty()
        && plan.frr_config.is_empty()
        && plan.system_config.is_empty()
        && plan.routing_yaml.is_empty()
        && plan.vpp_api.is_empty()
        && plan.host_config.is_empty()
        && plan.host_commands.is_empty()
        && plan.host_files.is_empty()
        && plan.link_monitors.is_empty()
        && plan.monitored_links.is_empty()
        && plan.healing_policies.is_empty()
        && plan.nm_connections.is_empty()
        && plan.default_routes.is_empty()
        && plan.forwarding_interfaces.is_empty()
        && plan.cradle_punt.is_empty()
}

/// The identity of the configuration entity a request speaks
/// for: two requests with the same key are two versions of one
/// entity. Keyed verbs use their natural key field; the rest
/// are one-per-device singletons keyed by their base verb
/// (`add-` / `modify-` / `remove-` stripped).
pub fn entity_key(request: &Value) -> String {
    let verb = request.get("message").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let field = |key: &str| -> String {
        match params.get(key) {
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        }
    };
    match verb {
        "add-interface" | "remove-interface" | "modify-interface" => {
            format!("interface:{}", field("dev_id"))
        }
        // The LTE bearer (AG-11) is per-device, like the
        // interface it rides on — not a singleton.
        "add-lte" | "remove-lte" => format!("lte:{}", field("dev_id")),
        "add-local-interface" | "remove-local-interface" => {
            format!("local-interface:{}", field("dev_id"))
        }
        "add-local-span" | "remove-local-span" => {
            format!("local-span:{}", field("src_dev_id"))
        }
        "add-tunnel" | "remove-tunnel" | "modify-tunnel" => {
            format!("tunnel:{}", field("tunnel-id"))
        }
        // Several default routes may share one prefix
        // (operator ECMP / metric competition, F60), so
        // a route entity keys by prefix, gateway and
        // device; a metric change is a modification of
        // the same entity.
        "add-route" | "remove-route" => format!(
            "route:{}|{}|{}",
            field("addr"),
            field("via"),
            field("dev_id")
        ),
        "add-ospf-interface" => format!("ospf-interface:{}", field("dev_id")),
        "add-vrrp-group" | "remove-vrrp-group" => {
            format!("vrrp:{}:{}", field("devId"), field("virtualRouterId"))
        }
        "add-switch" | "remove-switch" => format!("switch:{}", field("addr")),
        // The original keys the stored request
        // `add-link-monitor-<id>` in its system
        // configuration (ED-15).
        "add-link-monitor" | "remove-link-monitor" | "modify-link-monitor" => {
            format!("link-monitor:{}", field("id"))
        }
        // Healing policies (ED-17) key by their id,
        // like the link monitors.
        "add-healing-policy" | "remove-healing-policy" | "modify-healing-policy" => {
            format!("healing-policy:{}", field("id"))
        }
        other => {
            let base = other
                .strip_prefix("add-")
                .or_else(|| other.strip_prefix("modify-"))
                .or_else(|| other.strip_prefix("remove-"))
                .unwrap_or(other);
            format!("singleton:{base}")
        }
    }
}

/// Entity-level difference between two request sets.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RequestDiff {
    /// Entities present only in the new set.
    pub added: usize,
    /// Entities present only in the old set.
    pub removed: usize,
    /// Entities present in both whose parameters differ.
    pub modified: usize,
}

impl RequestDiff {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.added == 0 && self.removed == 0 && self.modified == 0
    }
}

/// Diffs two request sets entity by entity.
pub fn diff_requests(old: &[Value], new: &[Value]) -> RequestDiff {
    let old_map: HashMap<String, &Value> = old.iter().map(|req| (entity_key(req), req)).collect();
    let new_map: HashMap<String, &Value> = new.iter().map(|req| (entity_key(req), req)).collect();
    let mut diff = RequestDiff::default();
    for (key, req) in &new_map {
        match old_map.get(key) {
            None => diff.added += 1,
            Some(old_req) => {
                if old_req.get("params") != req.get("params") {
                    diff.modified += 1;
                }
            }
        }
    }
    for key in old_map.keys() {
        if !new_map.contains_key(key) {
            diff.removed += 1;
        }
    }
    diff
}

/// Context-aware difference of two `frr_config` sections
/// (F33, Phase 6 tranche 9). FRR configuration is
/// hierarchical: a block child (` match ip address ...`
/// under `route-map ...`, ` redistribute static ...`
/// under `router ospf`, an address-family grandchild
/// under `router bgp ...`) is meaningless — and rejected
/// by `vtysh` validation as an unknown command — without
/// its enclosing headers. A plain line diff drops exactly
/// that context whenever the header survives in the other
/// plan (only the child changed) and leaves the executor
/// to strip it again when it does not. Entries therefore
/// key by `(enclosing headers, line)` with occurrence
/// counting, so the same child under two interfaces is
/// two entries, and a changed child renders with its
/// headers on both the apply and the retract side.
/// Structural lines (`!`, `exit`, `exit-address-family`)
/// are not entries; rendering closes an open block with
/// `exit` / `exit-address-family` when the context
/// changes, so the rendered sequence is valid vtysh
/// input as it stands.
fn diff_frr_lines(old: &[String], new: &[String]) -> (Vec<String>, Vec<String>) {
    #[derive(Clone, PartialEq, Eq, Hash)]
    struct Entry {
        context: Vec<String>,
        line: String,
        header: bool,
    }
    fn is_block_header(trimmed: &str) -> bool {
        trimmed.starts_with("interface ")
            || trimmed.starts_with("router ")
            || trimmed.starts_with("route-map ")
    }
    fn entries(lines: &[String]) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut stack: Vec<String> = Vec::new();
        for line in lines {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "!" {
                stack.clear();
                continue;
            }
            if trimmed == "exit-address-family" {
                stack.truncate(1);
                continue;
            }
            if trimmed == "exit" {
                stack.clear();
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            if indent == 0 && is_block_header(trimmed) {
                out.push(Entry {
                    context: Vec::new(),
                    line: line.clone(),
                    header: true,
                });
                stack = vec![line.clone()];
            } else if indent > 0 && trimmed.starts_with("address-family ") {
                out.push(Entry {
                    context: stack.clone(),
                    line: line.clone(),
                    header: true,
                });
                stack.truncate(1);
                stack.push(line.clone());
            } else if indent == 0 {
                stack.clear();
                out.push(Entry {
                    context: Vec::new(),
                    line: line.clone(),
                    header: false,
                });
            } else {
                out.push(Entry {
                    context: stack.clone(),
                    line: line.clone(),
                    header: false,
                });
            }
        }
        out
    }
    fn render(selected: &[Entry]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut open: Vec<String> = Vec::new();
        for entry in selected {
            if open != entry.context {
                // Close whatever block the previous entry
                // left open before entering this entry's
                // context; a header entry then reopens
                // its own block below.
                if open.len() > 1 {
                    out.push(" exit-address-family".to_string());
                }
                if !open.is_empty() {
                    out.push("exit".to_string());
                }
                out.extend(entry.context.iter().cloned());
                open = entry.context.clone();
            }
            out.push(entry.line.clone());
            if entry.header {
                open.push(entry.line.clone());
            }
        }
        out
    }
    let old_entries = entries(old);
    let new_entries = entries(new);
    let mut old_counts: HashMap<&Entry, usize> = HashMap::new();
    for entry in &old_entries {
        *old_counts.entry(entry).or_default() += 1;
    }
    let mut apply = Vec::new();
    for entry in &new_entries {
        match old_counts.get_mut(entry) {
            Some(count) if *count > 0 => *count -= 1,
            _ => apply.push(entry.clone()),
        }
    }
    let mut new_counts: HashMap<&Entry, usize> = HashMap::new();
    for entry in &new_entries {
        *new_counts.entry(entry).or_default() += 1;
    }
    let mut retract = Vec::new();
    for entry in &old_entries {
        match new_counts.get_mut(entry) {
            Some(count) if *count > 0 => *count -= 1,
            _ => retract.push(entry.clone()),
        }
    }
    (render(&apply), render(&retract))
}

/// Line-level difference between two plans, per section, with
/// occurrence counting (a line present twice in the old plan
/// and once in the new is retracted once). The `frr_config`
/// section diffs context-aware instead (see
/// `diff_frr_lines`, F33). Returns `(apply, retract)`;
/// notes are not applied or retracted and are left empty
/// in both.
pub fn diff_plans(old: &EdgePlan, new: &EdgePlan) -> (EdgePlan, EdgePlan) {
    fn diff_lines(old: &[String], new: &[String]) -> (Vec<String>, Vec<String>) {
        let mut old_counts: HashMap<&str, usize> = HashMap::new();
        for line in old {
            *old_counts.entry(line.as_str()).or_default() += 1;
        }
        let mut apply = Vec::new();
        for line in new {
            match old_counts.get_mut(line.as_str()) {
                Some(count) if *count > 0 => *count -= 1,
                _ => apply.push(line.clone()),
            }
        }
        let mut new_counts: HashMap<&str, usize> = HashMap::new();
        for line in new {
            *new_counts.entry(line.as_str()).or_default() += 1;
        }
        let mut retract = Vec::new();
        for line in old {
            match new_counts.get_mut(line.as_str()) {
                Some(count) if *count > 0 => *count -= 1,
                _ => retract.push(line.clone()),
            }
        }
        (apply, retract)
    }
    let (vpp_cli, retract_cli) = diff_lines(&old.vpp_cli, &new.vpp_cli);
    let (frr_config, retract_frr) = diff_frr_lines(&old.frr_config, &new.frr_config);
    let (routing_yaml, retract_yaml) = diff_lines(&old.routing_yaml, &new.routing_yaml);
    let (system_config, retract_system) = diff_lines(&old.system_config, &new.system_config);
    let (vpp_api, retract_api) = diff_lines(&old.vpp_api, &new.vpp_api);
    let (host_config, retract_host) = diff_lines(&old.host_config, &new.host_config);
    let (host_commands, retract_commands) = diff_lines(&old.host_commands, &new.host_commands);
    // Structured sections diff as whole records, with
    // the same occurrence counting: host files (path +
    // mode + content), link-monitor definitions and
    // monitored links (ED-15).
    fn diff_records<T: Eq + std::hash::Hash + Clone>(old: &[T], new: &[T]) -> (Vec<T>, Vec<T>) {
        let mut old_counts: HashMap<&T, usize> = HashMap::new();
        for record in old {
            *old_counts.entry(record).or_default() += 1;
        }
        let mut apply = Vec::new();
        for record in new {
            match old_counts.get_mut(record) {
                Some(count) if *count > 0 => *count -= 1,
                _ => apply.push(record.clone()),
            }
        }
        let mut new_counts: HashMap<&T, usize> = HashMap::new();
        for record in new {
            *new_counts.entry(record).or_default() += 1;
        }
        let mut retract = Vec::new();
        for record in old {
            match new_counts.get_mut(record) {
                Some(count) if *count > 0 => *count -= 1,
                _ => retract.push(record.clone()),
            }
        }
        (apply, retract)
    }
    // Healing policies (ED-17) diff as whole records
    // too, but their thresholds are floats, so the
    // occurrence counting runs on PartialEq rather
    // than Hash.
    fn diff_records_by_eq<T: PartialEq + Clone>(old: &[T], new: &[T]) -> (Vec<T>, Vec<T>) {
        let mut unmatched_old: Vec<&T> = old.iter().collect();
        let mut apply = Vec::new();
        for record in new {
            match unmatched_old.iter().position(|old| *old == record) {
                Some(pos) => {
                    unmatched_old.remove(pos);
                }
                None => apply.push(record.clone()),
            }
        }
        let mut unmatched_new: Vec<&T> = new.iter().collect();
        let mut retract = Vec::new();
        for record in old {
            match unmatched_new.iter().position(|new| *new == record) {
                Some(pos) => {
                    unmatched_new.remove(pos);
                }
                None => retract.push(record.clone()),
            }
        }
        (apply, retract)
    }
    let (host_files, retract_files) = diff_records(&old.host_files, &new.host_files);
    let (link_monitors, retract_monitors) = diff_records(&old.link_monitors, &new.link_monitors);
    let (monitored_links, retract_links) = diff_records(&old.monitored_links, &new.monitored_links);
    let (healing_policies, retract_policies) =
        diff_records_by_eq(&old.healing_policies, &new.healing_policies);
    let (nm_connections, retract_nm) = diff_records(&old.nm_connections, &new.nm_connections);
    let (physical_interfaces, retract_physical) =
        diff_records(&old.physical_interfaces, &new.physical_interfaces);
    let (default_routes, retract_default_routes) =
        diff_records(&old.default_routes, &new.default_routes);
    let (forwarding_interfaces, retract_forwarding) =
        diff_records(&old.forwarding_interfaces, &new.forwarding_interfaces);
    // The cradle punt section is one typed record
    // (F68/F74): any change re-converges the whole
    // desired state (the target's convergence is
    // attach/detach/map-replace, not line inversion),
    // and the retract half carries the displaced
    // record so a plane switch detaches by name.
    let (cradle_punt, retract_punt) = if old.cradle_punt == new.cradle_punt {
        (
            crate::cradlepunt::CradlePunt::default(),
            crate::cradlepunt::CradlePunt::default(),
        )
    } else {
        (new.cradle_punt.clone(), old.cradle_punt.clone())
    };
    (
        EdgePlan {
            vpp_cli,
            frr_config,
            system_config,
            routing_yaml,
            vpp_api,
            host_config,
            host_commands,
            host_files,
            link_monitors,
            monitored_links,
            healing_policies,
            nm_connections,
            physical_interfaces,
            default_routes,
            forwarding_interfaces,
            cradle_punt,
            notes: Vec::new(),
            ..Default::default()
        },
        EdgePlan {
            vpp_cli: retract_cli,
            frr_config: retract_frr,
            system_config: retract_system,
            routing_yaml: retract_yaml,
            vpp_api: retract_api,
            host_config: retract_host,
            host_commands: retract_commands,
            host_files: retract_files,
            link_monitors: retract_monitors,
            monitored_links: retract_links,
            healing_policies: retract_policies,
            nm_connections: retract_nm,
            physical_interfaces: retract_physical,
            default_routes: retract_default_routes,
            forwarding_interfaces: retract_forwarding,
            cradle_punt: retract_punt,
            notes: Vec::new(),
            ..Default::default()
        },
    )
}

/// Folds one incremental job into a request set: `add-*`
/// upserts its entity, `modify-*` shallow-merges its parameters
/// into the stored request (kept under the stored verb),
/// `remove-*` drops the entity.
pub fn merge_incremental(applied: &[Value], job: &Value) -> Vec<Value> {
    let verb = job.get("message").and_then(Value::as_str).unwrap_or("");
    let key = entity_key(job);
    let mut out = Vec::new();
    let mut handled = false;
    for request in applied {
        if entity_key(request) != key {
            out.push(request.clone());
            continue;
        }
        handled = true;
        if verb.starts_with("remove-") {
            // Drop the entity.
        } else if verb.starts_with("modify-") {
            let mut merged = request.clone();
            if let (Some(params), Some(job_params)) = (merged.get_mut("params"), job.get("params"))
            {
                if let (Some(stored), Some(incoming)) =
                    (params.as_object_mut(), job_params.as_object())
                {
                    for (name, value) in incoming {
                        stored.insert(name.clone(), value.clone());
                    }
                }
            }
            out.push(merged);
        } else {
            out.push(job.clone());
        }
    }
    if !handled && !verb.starts_with("remove-") {
        out.push(job.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn iface(dev_id: &str, addr: &str) -> Value {
        json!({
            "entity": "interfaces", "message": "add-interface",
            "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                "addr": addr, "isAssigned": true,
            },
        })
    }

    #[test]
    fn nm_connections_render_redacted_and_diff_as_records() {
        // AG-11: plan text persists and prints, so secret
        // property values never render; the section diffs
        // as whole records like the host files.
        let conn = crate::nm::NmConnection {
            name: "reflexion-usb-1-2-gsm".to_string(),
            dev_id: "usb:1-2".to_string(),
            ifname: "wwan0".to_string(),
            kind: crate::nm::NmKind::Gsm,
            properties: vec![
                crate::nm::NmProperty::new("gsm.apn", "internet.example"),
                crate::nm::NmProperty::secret("gsm.pin", "1234"),
            ],
        };
        let plan = EdgePlan {
            nm_connections: vec![conn.clone()],
            ..Default::default()
        };
        let rendered = render_plan(&plan);
        assert!(rendered.contains("gsm.apn internet.example"), "{rendered}");
        assert!(rendered.contains("gsm.pin <redacted>"), "{rendered}");
        assert!(!rendered.contains("1234"), "{rendered}");
        let (apply, retract) = diff_plans(&EdgePlan::default(), &plan);
        assert_eq!(apply.nm_connections, vec![conn.clone()]);
        assert!(retract.nm_connections.is_empty());
        let (apply, retract) = diff_plans(&plan, &EdgePlan::default());
        assert!(apply.nm_connections.is_empty());
        assert_eq!(retract.nm_connections, vec![conn]);
        assert!(!plan_is_empty(&plan));
    }

    #[test]
    fn cradle_punt_diffs_as_one_record_and_renders() {
        // F68/F74: the punt section is one typed
        // record — a change re-converges the whole
        // desired state, the retract half carries the
        // displaced record, an unchanged section diffs
        // empty, and a punt-only plan is not empty.
        let punt = crate::cradlepunt::CradlePunt {
            interfaces: vec!["br1".to_string(), "eth1".to_string()],
            local_addresses: vec!["192.168.50.1".parse().unwrap()],
            svi_interfaces: vec!["br1".to_string()],
            local_macs: vec![],
            routed_interfaces: vec!["eth1".to_string()],
            routed_macs: vec![],
        };
        let plan = EdgePlan {
            cradle_punt: punt.clone(),
            ..Default::default()
        };
        let rendered = render_plan(&plan);
        assert!(
            rendered.contains("# cradle punt\ncradle-punt attach br1\n"),
            "{rendered}"
        );
        assert!(
            rendered.contains("cradle-punt local 192.168.50.1\n"),
            "{rendered}"
        );
        assert!(!plan_is_empty(&plan));
        let (apply, retract) = diff_plans(&EdgePlan::default(), &plan);
        assert_eq!(apply.cradle_punt, punt);
        assert!(retract.cradle_punt.is_empty());
        let (apply, retract) = diff_plans(&plan, &plan);
        assert!(apply.cradle_punt.is_empty() && retract.cradle_punt.is_empty());
        let (apply, retract) = diff_plans(&plan, &EdgePlan::default());
        assert!(apply.cradle_punt.is_empty());
        assert_eq!(retract.cradle_punt, punt);
    }

    #[test]
    fn lte_entities_key_by_device() {
        // AG-11: add-lte/remove-lte are per-device
        // entities, not a singleton.
        let add = json!({"message": "add-lte", "params": {"dev_id": "usb:1-2"}});
        let remove = json!({"message": "remove-lte", "params": {"dev_id": "usb:1-2"}});
        let other = json!({"message": "add-lte", "params": {"dev_id": "usb:1-3"}});
        assert_eq!(entity_key(&add), entity_key(&remove));
        assert_ne!(entity_key(&add), entity_key(&other));
    }

    #[test]
    fn entity_keys_distinguish_and_unify() {
        assert_eq!(
            entity_key(&iface("pci:1", "10.0.0.1/24")),
            "interface:pci:1"
        );
        let modify = json!({
            "message": "modify-tunnel", "params": { "tunnel-id": 7 },
        });
        let add = json!({
            "message": "add-tunnel", "params": { "tunnel-id": 7 },
        });
        assert_eq!(entity_key(&modify), entity_key(&add));
        let bgp = json!({ "message": "add-routing-bgp", "params": {} });
        let bgp_modify = json!({ "message": "modify-routing-bgp", "params": {} });
        assert_eq!(entity_key(&bgp), entity_key(&bgp_modify));
    }

    #[test]
    fn request_diff_counts_entities() {
        let old = vec![iface("pci:1", "10.0.0.1/24"), iface("pci:2", "10.0.1.1/24")];
        let new = vec![iface("pci:1", "10.0.0.2/24"), iface("pci:3", "10.0.2.1/24")];
        let diff = diff_requests(&old, &new);
        assert_eq!(
            diff,
            RequestDiff {
                added: 1,
                removed: 1,
                modified: 1
            }
        );
        assert!(diff_requests(&old, &old).is_empty());
    }

    #[test]
    fn plan_diff_counts_occurrences() {
        let old = EdgePlan {
            vpp_cli: vec!["a".into(), "b".into(), "b".into()],
            ..Default::default()
        };
        let new = EdgePlan {
            vpp_cli: vec!["b".into(), "c".into()],
            ..Default::default()
        };
        let (apply, retract) = diff_plans(&old, &new);
        assert_eq!(apply.vpp_cli, vec!["c".to_string()]);
        assert_eq!(retract.vpp_cli, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn frr_diff_carries_block_context_for_changed_children() {
        // F33: only the redistribution child leaves; the
        // `router ospf` header survives in the new plan.
        // The retract side must still carry the header,
        // or vtysh validation rejects the context-less
        // `no redistribute ...` as an unknown command.
        let plan = |lines: &[&str]| EdgePlan {
            frr_config: lines.iter().map(|line| line.to_string()).collect(),
            ..Default::default()
        };
        let old = plan(&[
            "router ospf",
            " redistribute static route-map flexiwan-redist-lan-nat-rm",
            " network 192.168.50.0/24 area 0",
            "!",
        ]);
        let new = plan(&["router ospf", " network 192.168.50.0/24 area 0", "!"]);
        let (apply, retract) = diff_plans(&old, &new);
        assert!(apply.frr_config.is_empty(), "{:?}", apply.frr_config);
        assert_eq!(
            retract.frr_config,
            vec![
                "router ospf".to_string(),
                " redistribute static route-map flexiwan-redist-lan-nat-rm".to_string(),
            ]
        );
        // The reverse direction carries the header on the
        // apply side too.
        let (apply, retract) = diff_plans(&new, &old);
        assert!(retract.frr_config.is_empty(), "{:?}", retract.frr_config);
        assert_eq!(
            apply.frr_config,
            vec![
                "router ospf".to_string(),
                " redistribute static route-map flexiwan-redist-lan-nat-rm".to_string(),
            ]
        );
        // An address-family grandchild carries both
        // headers.
        let old = plan(&[
            "router bgp 65001",
            " neighbor 203.0.113.1 remote-as 65002",
            " address-family ipv4 unicast",
            "  redistribute static route-map flexiwan-redist-lan-nat-rm",
            " exit-address-family",
            "!",
        ]);
        let new = plan(&[
            "router bgp 65001",
            " neighbor 203.0.113.1 remote-as 65002",
            " address-family ipv4 unicast",
            "  neighbor 203.0.113.1 activate",
            " exit-address-family",
            "!",
        ]);
        let (apply, retract) = diff_plans(&old, &new);
        assert_eq!(
            retract.frr_config,
            vec![
                "router bgp 65001".to_string(),
                " address-family ipv4 unicast".to_string(),
                "  redistribute static route-map flexiwan-redist-lan-nat-rm".to_string(),
            ]
        );
        assert_eq!(
            apply.frr_config,
            vec![
                "router bgp 65001".to_string(),
                " address-family ipv4 unicast".to_string(),
                "  neighbor 203.0.113.1 activate".to_string(),
            ]
        );
        // The same child under two interfaces is two
        // entries: removing one retracts it under its own
        // header only.
        let old = plan(&[
            "interface vpp0",
            " ip ospf cost 10",
            "!",
            "interface vpp1",
            " ip ospf cost 10",
            "!",
        ]);
        let new = plan(&["interface vpp0", " ip ospf cost 10", "!"]);
        let (apply, retract) = diff_plans(&old, &new);
        assert!(apply.frr_config.is_empty(), "{:?}", apply.frr_config);
        assert_eq!(
            retract.frr_config,
            vec!["interface vpp1".to_string(), " ip ospf cost 10".to_string()]
        );
        // Unchanged plans diff to nothing.
        let (apply, retract) = diff_plans(&old, &old);
        assert!(apply.frr_config.is_empty() && retract.frr_config.is_empty());
    }

    #[test]
    fn plan_diff_moves_host_files_as_whole_records() {
        let file = |content: &str, mode: u32| crate::edge::HostFile {
            path: "/etc/swanctl/x509/remote_certificate_edge-b.pem".to_string(),
            mode,
            content: content.to_string(),
        };
        let old = EdgePlan {
            host_files: vec![file("PEM-A", 0o644)],
            ..Default::default()
        };
        // Unchanged: nothing to apply or retract, and a
        // host-file-only plan is not "empty".
        let (apply, retract) = diff_plans(&old, &old);
        assert!(apply.host_files.is_empty());
        assert!(retract.host_files.is_empty());
        assert!(!plan_is_empty(&old));
        // A content or mode change moves the whole
        // record both ways.
        let new = EdgePlan {
            host_files: vec![file("PEM-B", 0o600)],
            ..Default::default()
        };
        let (apply, retract) = diff_plans(&old, &new);
        assert_eq!(apply.host_files, vec![file("PEM-B", 0o600)]);
        assert_eq!(retract.host_files, vec![file("PEM-A", 0o644)]);
        // The rendered record names the file and its
        // mode.
        let text = render_plan(&new);
        assert!(text.contains("# host files"), "{text}");
        assert!(
            text.contains("remote_certificate_edge-b.pem mode 0600"),
            "{text}"
        );
        assert!(text.contains("PEM-B"), "{text}");
    }

    #[test]
    fn link_monitor_entities_key_by_id() {
        // ED-15: two monitors are two entities (the
        // original's `add-link-monitor-<id>` store key);
        // add / modify / remove of one id unify.
        let add = json!({
            "entity": "agent", "message": "add-link-monitor",
            "params": { "id": "a", "icmp": { "servers": ["8.8.8.8"] } },
        });
        let other = json!({
            "entity": "agent", "message": "add-link-monitor",
            "params": { "id": "b", "icmp": { "servers": ["1.1.1.1"] } },
        });
        assert_eq!(entity_key(&add), "link-monitor:a");
        assert_ne!(entity_key(&add), entity_key(&other));
        let modify = json!({
            "entity": "agent", "message": "modify-link-monitor",
            "params": { "id": "a", "icmp": { "servers": ["9.9.9.9"] } },
        });
        assert_eq!(entity_key(&modify), entity_key(&add));
        let old_set = vec![add.clone()];
        let new_set = vec![add, other];
        let diff = diff_requests(&old_set, &new_set);
        assert_eq!(
            diff,
            RequestDiff {
                added: 1,
                removed: 0,
                modified: 0
            }
        );
        // An incremental remove drops exactly its own
        // monitor from the applied set.
        let remove = json!({
            "entity": "agent", "message": "remove-link-monitor",
            "params": { "id": "a" },
        });
        let applied = vec![
            json!({
                "entity": "agent", "message": "add-link-monitor",
                "params": { "id": "a", "icmp": { "servers": ["8.8.8.8"] } },
            }),
            json!({
                "entity": "agent", "message": "add-link-monitor",
                "params": { "id": "b", "icmp": { "servers": ["1.1.1.1"] } },
            }),
        ];
        let merged = merge_incremental(&applied, &remove);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0]["params"]["id"], "b");
    }

    #[test]
    fn healing_policy_entities_key_by_id() {
        // ED-17: policies key by id, like the link
        // monitors; add / modify / remove of one id
        // unify, and an incremental remove drops the
        // entity.
        let add = json!({
            "entity": "agent", "message": "add-healing-policy",
            "params": { "id": "p1", "target": "tunnel", "tunnel-id": 7,
                        "max-loss-pct": 20.0, "action": "restart-tunnel" },
        });
        let other = json!({
            "entity": "agent", "message": "add-healing-policy",
            "params": { "id": "p2", "target": "link", "dev_id": "pci:1" },
        });
        assert_eq!(entity_key(&add), "healing-policy:p1");
        assert_ne!(entity_key(&add), entity_key(&other));
        let remove = json!({
            "entity": "agent", "message": "remove-healing-policy",
            "params": { "id": "p1" },
        });
        assert_eq!(entity_key(&remove), entity_key(&add));
        let merged = merge_incremental(&[add, other.clone()], &remove);
        assert_eq!(merged, vec![other]);
    }

    #[test]
    fn plan_diff_moves_healing_policies_as_whole_records() {
        use crate::edge::{HealingAction, HealingPolicy, HealingTargetKind};
        let policy = |loss: f64| HealingPolicy {
            id: "p1".to_string(),
            target: HealingTargetKind::Tunnel,
            tunnel_id: Some("7".to_string()),
            dev_id: None,
            max_loss_pct: Some(loss),
            max_rtt_ms: None,
            sustain_cycles: 3,
            action: HealingAction::RestartTunnel,
            cooldown_secs: 900,
            max_attempts: 3,
        };
        let old = EdgePlan {
            healing_policies: vec![policy(20.0)],
            ..Default::default()
        };
        assert!(!plan_is_empty(&old));
        let (apply, retract) = diff_plans(&old, &old);
        assert!(apply.healing_policies.is_empty() && retract.healing_policies.is_empty());
        let new = EdgePlan {
            healing_policies: vec![policy(5.0)],
            ..Default::default()
        };
        let (apply, retract) = diff_plans(&old, &new);
        assert_eq!(apply.healing_policies, vec![policy(5.0)]);
        assert_eq!(retract.healing_policies, vec![policy(20.0)]);
        let text = render_plan(&new);
        assert!(text.contains("# healing policies"), "{text}");
        assert!(
            text.contains(
                "healing-policy p1 tunnel 7 loss 5 rtt - sustain 3 \
                 action restart-tunnel cooldown 900 attempts 3"
            ),
            "{text}"
        );
    }

    #[test]
    fn plan_diff_moves_link_monitors_as_whole_records() {
        use crate::edge::{LinkMonitorDef, LinkMonitorKind, MonitoredLink};
        let def = |targets: &[&str]| LinkMonitorDef {
            id: "m1".to_string(),
            kind: LinkMonitorKind::Icmp,
            targets: targets.iter().map(|t| t.to_string()).collect(),
            timeout_ms: 1000,
            attempts: 20,
            threshold: 12,
        };
        let link = MonitoredLink {
            dev_id: "pci:1".to_string(),
            ifname: "wan0".to_string(),
            monitor_id: Some("m1".to_string()),
        };
        let old = EdgePlan {
            link_monitors: vec![def(&["8.8.8.8"])],
            monitored_links: vec![link.clone()],
            ..Default::default()
        };
        // A monitor-only plan is not "empty", and an
        // unchanged one diffs to nothing.
        assert!(!plan_is_empty(&old));
        let (apply, retract) = diff_plans(&old, &old);
        assert!(apply.link_monitors.is_empty() && retract.link_monitors.is_empty());
        assert!(apply.monitored_links.is_empty() && retract.monitored_links.is_empty());
        // A changed definition moves as a whole record.
        let new = EdgePlan {
            link_monitors: vec![def(&["1.1.1.1"])],
            monitored_links: vec![link],
            ..Default::default()
        };
        let (apply, retract) = diff_plans(&old, &new);
        assert_eq!(apply.link_monitors, vec![def(&["1.1.1.1"])]);
        assert_eq!(retract.link_monitors, vec![def(&["8.8.8.8"])]);
        // The rendered plan names both sections.
        let text = render_plan(&new);
        assert!(text.contains("# link monitors"), "{text}");
        assert!(
            text.contains("link-monitor m1 icmp servers 1.1.1.1"),
            "{text}"
        );
        assert!(
            text.contains("monitored-link pci:1 if wan0 monitor m1"),
            "{text}"
        );
    }

    #[test]
    fn merge_incremental_upserts_merges_and_removes() {
        let applied = vec![iface("pci:1", "10.0.0.1/24")];
        let add = iface("pci:2", "10.0.1.1/24");
        assert_eq!(merge_incremental(&applied, &add).len(), 2);

        let modify = json!({
            "message": "modify-interface",
            "params": { "dev_id": "pci:1", "addr": "10.0.0.9/24" },
        });
        let merged = merge_incremental(&applied, &modify);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0]["params"]["addr"], "10.0.0.9/24");
        assert_eq!(merged[0]["message"], "add-interface");

        let remove = json!({
            "message": "remove-interface", "params": { "dev_id": "pci:1" },
        });
        assert!(merge_incremental(&applied, &remove).is_empty());
    }

    #[test]
    fn merge_incremental_replaces_the_application_set() {
        // ED-11's update path at the sync layer: an
        // incremental add-application job upserts the
        // stored one (the verb is a singleton whose
        // params carry the whole identification set),
        // and remove-application drops it.
        let app = |id: &str| {
            json!({
                "entity": "agent", "message": "add-application",
                "params": { "applications": [{ "id": id }] },
            })
        };
        let applied = vec![app("old")];
        let merged = merge_incremental(&applied, &app("new"));
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0]["params"]["applications"][0]["id"], "new");
        let remove = json!({ "message": "remove-application", "params": {} });
        assert!(merge_incremental(&applied, &remove).is_empty());
    }

    /// A target with scripted outcomes: `full_script` holds
    /// the results of successive `apply_full` calls (an empty
    /// script means success), `delta_result` the result of
    /// every `apply_delta`.
    struct MockTarget {
        full_script: std::collections::VecDeque<Result<(), String>>,
        delta_result: Result<(), String>,
        /// The displaced plans full replacements carried
        /// (F5), shared with the test.
        replacements: std::sync::Arc<std::sync::Mutex<Vec<EdgePlan>>>,
        /// The plans `converge_runtime` was handed
        /// (F61), shared with the test.
        runtime_converges: std::sync::Arc<std::sync::Mutex<Vec<EdgePlan>>>,
    }

    impl Default for MockTarget {
        fn default() -> Self {
            MockTarget {
                full_script: Default::default(),
                delta_result: Ok(()),
                replacements: Default::default(),
                runtime_converges: Default::default(),
            }
        }
    }

    impl PlanTarget for MockTarget {
        fn interface_names(&mut self, dev_ids: &[String]) -> HashMap<String, String> {
            dev_ids
                .iter()
                .map(|dev_id| (dev_id.clone(), format!("vpp-{dev_id}")))
                .collect()
        }

        fn apply_full(&mut self, _plan: &EdgePlan) -> Result<(), String> {
            self.full_script.pop_front().unwrap_or(Ok(()))
        }

        fn apply_full_replacing(
            &mut self,
            plan: &EdgePlan,
            previous: &EdgePlan,
        ) -> Result<(), String> {
            self.replacements
                .lock()
                .expect("replacements lock")
                .push(previous.clone());
            self.apply_full(plan)
        }

        fn apply_delta(
            &mut self,
            _apply: &EdgePlan,
            _retract: &EdgePlan,
            _resulting: &EdgePlan,
        ) -> Result<(), String> {
            self.delta_result.clone()
        }

        fn converge_runtime(&mut self, plan: &EdgePlan) -> Result<(), String> {
            self.runtime_converges
                .lock()
                .expect("runtime converges lock")
                .push(plan.clone());
            Ok(())
        }
    }

    fn engine(target: MockTarget) -> (tempfile::TempDir, SyncEngine) {
        let dir = tempfile::tempdir().unwrap();
        let applier = Applier::new(dir.path()).unwrap();
        let engine = SyncEngine::with_target(applier, Box::new(target));
        (dir, engine)
    }

    #[test]
    fn first_sync_is_full_second_is_noop_third_is_smart() {
        let (_dir, engine) = engine(MockTarget::default());
        let set = vec![iface("pci:1", "10.0.0.1/24")];
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert_eq!(report.added, 1);

        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);

        let changed = vec![iface("pci:1", "10.0.0.2/24")];
        let report = engine.sync(&changed, false).unwrap();
        assert_eq!(report.mode, SyncMode::Smart);
        assert_eq!(report.modified, 1);

        let report = engine.sync(&changed, true).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
    }

    #[test]
    fn sync_report_carries_plan_notes_on_full_and_noop() {
        // F81: disclosure notes reach the apply result
        // on every convergence mode, including the
        // idempotent re-apply (Noop) -- tranche 35 saw
        // no note in any apply because the report had
        // no notes field at all.
        let (_dir, engine) = engine(MockTarget::default());
        let set = vec![
            iface("pci:1", "10.0.0.1/24"),
            json!({"entity": "agent", "message": "remove-firewall-policy",
                   "params": {"id": "p1"}}),
        ];
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("remove-firewall-policy")),
            "{:?}",
            report.notes
        );
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("remove-firewall-policy")),
            "noop re-apply still discloses: {:?}",
            report.notes
        );
        // Retract to empty, then re-apply: notes follow
        // the desired plan each time.
        let report = engine.sync(&[], false).unwrap();
        assert!(report.notes.is_empty(), "{:?}", report.notes);
        let report = engine.sync(&set, false).unwrap();
        assert!(!report.notes.is_empty(), "{:?}", report.notes);
    }

    #[test]
    fn cradle_fail_closed_guard_never_wedges_retraction_or_plane_switch() {
        // F76-F78 guard at the sync layer: a refused
        // desired set leaves the applied state intact,
        // the same DIA set re-applies as a noop,
        // retract-to-empty and re-apply converge, and a
        // tunnel shape applied on the kernel plane can
        // be retracted after switching to cradle (the
        // guard judges the desired set, not the old
        // plan).
        let dir = tempfile::tempdir().unwrap();
        let dia = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:1", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
                "gateway": "203.0.113.1"
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:2", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
            }}),
        ];
        let tunnel = json!({"entity": "agent", "message": "add-tunnel", "params": {
            "tunnel-id": 1, "encryption-mode": "none",
            "src": "203.0.113.2", "dst": "198.51.100.2",
            "loopback-iface": {"addr": "10.100.0.2/31",
                "mac": "02:00:27:fd:00:02", "mtu": 1500, "routing": "ospf"}
        }});
        let cradle_engine = || {
            SyncEngine::with_options_and_target(
                dir.path(),
                ControlPlane::ZebraRs,
                DataPlane::Cradle,
                Box::new(MockTarget::default()),
            )
            .unwrap()
        };
        let engine = cradle_engine();
        let report = engine.sync(&dia, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("disclosed-and-watched")),
            "{:?}",
            report.notes
        );
        // Identical desired state re-applies as noop.
        assert_eq!(engine.sync(&dia, false).unwrap().mode, SyncMode::Noop);
        // Adding a tunnel shape refuses by name and the
        // applied state is untouched.
        let mut with_tunnel = dia.clone();
        with_tunnel.push(tunnel.clone());
        let err = engine.sync(&with_tunnel, false).unwrap_err();
        assert!(err.contains("fail-closed refusal"), "{err}");
        assert!(err.contains("tunnel 1"), "{err}");
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, dia);
        assert!(!applied.failed);
        // Retract to empty, then re-apply the DIA set.
        engine.sync(&[], false).unwrap();
        engine.sync(&dia, false).unwrap();
        // Plane switch: the tunnel shape applies on the
        // kernel plane over the same state directory,
        // then cradle refuses to keep it but accepts
        // the retraction.
        let kernel = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::Frr,
            DataPlane::Kernel,
            Box::new(MockTarget::default()),
        )
        .unwrap();
        kernel.sync(&with_tunnel, false).unwrap();
        let engine = cradle_engine();
        let err = engine.sync(&with_tunnel, false).unwrap_err();
        assert!(err.contains("fail-closed refusal"), "{err}");
        engine.sync(&dia, false).unwrap();
        engine.sync(&[], false).unwrap();
        engine.sync(&dia, false).unwrap();
    }

    #[test]
    fn runtime_reconvergence_bypasses_the_noop_diff() {
        // F61: an overlay-only change leaves the
        // request set identical, so a plain resync is a
        // Noop that never reaches the target's runtime
        // convergence; reconverage_runtime must hand
        // the applied plan to converge_runtime anyway,
        // without moving the applied record.
        let converges: std::sync::Arc<std::sync::Mutex<Vec<EdgePlan>>> = Default::default();
        let target = MockTarget {
            runtime_converges: converges.clone(),
            ..Default::default()
        };
        let (_dir, engine) = engine(target);
        // Nothing applied yet: nothing to converge.
        engine.reconverage_runtime().unwrap();
        assert!(converges.lock().expect("lock").is_empty());

        let set = vec![iface("pci:1", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        let report = engine.resync(&set).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);
        assert!(
            converges.lock().expect("lock").is_empty(),
            "a plain resync stays a noop (F61 keeps the Noop discipline)"
        );

        engine.reconverage_runtime().unwrap();
        engine.reconverage_runtime().unwrap();
        let seen = converges.lock().expect("lock");
        assert_eq!(seen.len(), 2, "each overlay tick re-converges");
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(seen[0], applied.plan);
        assert_eq!(applied.requests, set);
        assert!(!applied.failed);
    }

    #[test]
    fn delta_failure_rolls_back_and_keeps_old_state() {
        let target = MockTarget {
            delta_result: Err("delta boom".into()),
            ..Default::default()
        };
        let (_dir, engine) = engine(target);
        let set = vec![iface("pci:1", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        let changed = vec![iface("pci:1", "10.0.0.2/24")];
        let err = engine.sync(&changed, false).unwrap_err();
        assert!(err.contains("previous plan restored"), "{err}");
        // State still holds the old set: the same change is
        // attempted (and fails) again rather than being noop.
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert!(
            state.failed,
            "a rolled-back delta is recorded retryable (F5)"
        );
        assert_eq!(state.requests, set);
    }

    #[test]
    fn delta_and_rollback_failure_escalates_to_full_sync() {
        // Full calls in order: initial sync (ok), rollback
        // (fails), escalation to the full sync of the desired
        // set (ok) -- the sync as a whole recovers.
        let target = MockTarget {
            full_script: [Ok(()), Err("rollback boom".into()), Ok(())]
                .into_iter()
                .collect(),
            delta_result: Err("delta boom".into()),
            ..Default::default()
        };
        let (_dir, engine) = engine(target);
        let set = vec![iface("pci:1", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        let changed = vec![iface("pci:1", "10.0.0.2/24")];
        let report = engine.sync(&changed, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert!(report.recovered);
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert!(!state.failed);
        assert_eq!(state.requests, changed);
    }

    #[test]
    fn total_failure_marks_the_state_failed() {
        // Full calls: initial sync (ok), rollback (fails),
        // escalation (fails) -- nothing converged.
        let target = MockTarget {
            full_script: [Ok(()), Err("rollback boom".into()), Err("full boom".into())]
                .into_iter()
                .collect(),
            delta_result: Err("delta boom".into()),
            ..Default::default()
        };
        let (_dir, engine) = engine(target);
        let set = vec![iface("pci:1", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        let changed = vec![iface("pci:1", "10.0.0.2/24")];
        let err = engine.sync(&changed, false).unwrap_err();
        assert!(err.contains("full sync"), "{err}");
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert!(state.failed);
        // A failed state forces the next sync to be a full one
        // (the script is exhausted, so full applies succeed).
        let report = engine.sync(&changed, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert!(!engine.applier().applied_state().unwrap().unwrap().failed);
    }

    #[test]
    fn full_sync_removal_carries_the_displaced_plan() {
        // F5: removing everything by full sync hands the
        // target the old plan, so its state is retracted
        // instead of left behind.
        let replacements: std::sync::Arc<std::sync::Mutex<Vec<EdgePlan>>> = Default::default();
        let target = MockTarget {
            replacements: replacements.clone(),
            ..Default::default()
        };
        let (_dir, engine) = engine(target);
        let set = vec![iface("pci:1", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        engine.sync(&[], true).unwrap();
        let seen = replacements.lock().expect("replacements lock");
        assert_eq!(seen.len(), 2);
        assert!(seen[0].vpp_cli.is_empty(), "first sync displaces nothing");
        assert!(
            seen[1]
                .vpp_cli
                .iter()
                .any(|line| line.contains("10.0.0.1/24")),
            "the removal full sync carries the displaced plan: {:?}",
            seen[1].vpp_cli
        );
    }

    #[test]
    fn first_full_failure_records_the_desired_set_failed() {
        // F5: with no prior state, a failed first full
        // sync records the desired set as failed, so the
        // retry retracts or completes its partial residue
        // instead of starting from an empty record.
        let target = MockTarget {
            full_script: [Err("boom".into())].into_iter().collect(),
            ..Default::default()
        };
        let (_dir, engine) = engine(target);
        let set = vec![iface("pci:1", "10.0.0.1/24")];
        assert!(engine.sync(&set, false).is_err());
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert!(state.failed);
        assert_eq!(state.requests, set);
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
    }

    #[test]
    fn incremental_requires_a_prior_sync_then_merges() {
        let (_dir, engine) = engine(MockTarget::default());
        let job = iface("pci:1", "10.0.0.1/24");
        assert!(engine.incremental(&job).is_err());
        engine.sync(&[], false).unwrap();
        let report = engine.incremental(&job).unwrap();
        assert_eq!(report.added, 1);
        let remove = json!({
            "message": "remove-interface", "params": { "dev_id": "pci:1" },
        });
        let report = engine.incremental(&remove).unwrap();
        assert_eq!(report.removed, 1);
    }

    #[test]
    fn file_target_persists_the_resulting_plan() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        engine
            .sync(&[iface("pci:1", "10.0.0.1/24")], false)
            .unwrap();
        let text = fs::read_to_string(dir.path().join("plan-current.txt")).unwrap();
        assert!(text.contains("# vpp cli"), "{text}");
        assert!(text.contains("lcp create"), "{text}");
    }
    #[test]
    fn dataplane_change_forces_a_full_sync() {
        let dir = tempfile::tempdir().unwrap();
        let requests = vec![
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.0.0.0/8", "via": "192.0.2.1"
            }}),
        ];
        let kernel =
            SyncEngine::with_options(dir.path(), ControlPlane::ZebraRs, DataPlane::Kernel).unwrap();
        let report = kernel.sync(&requests, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        // Same engine, same set: nothing to do.
        let report = kernel.sync(&requests, false).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);
        // A different data plane over the same state
        // re-applies in full even though the set is
        // unchanged.
        let cradle =
            SyncEngine::with_options(dir.path(), ControlPlane::ZebraRs, DataPlane::Cradle).unwrap();
        let report = cradle.sync(&requests, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert_eq!(cradle.dataplane(), DataPlane::Cradle);
        // The ED-18a hybrid is a distinct plane identity
        // too: switching to it (and back) forces a full
        // sync through the same comparison, with no
        // variant-specific sync code.
        let hybrid =
            SyncEngine::with_options(dir.path(), ControlPlane::Frr, DataPlane::VppDpdkAfPacketWan)
                .unwrap();
        let report = hybrid.sync(&requests, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        let report = hybrid.sync(&requests, false).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);
        let dpdk =
            SyncEngine::with_options(dir.path(), ControlPlane::Frr, DataPlane::VppDpdk).unwrap();
        let report = dpdk.sync(&requests, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
    }

    #[test]
    fn successful_change_snapshots_the_previous_state() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let first = vec![iface("pci:1", "10.0.0.1/24")];
        let second = vec![iface("pci:1", "10.0.0.2/24")];
        engine.sync(&first, false).unwrap();
        // Nothing to roll back to yet: only one
        // configuration has ever been applied.
        assert!(engine.applier().previous_applied_state().unwrap().is_none());
        engine.sync(&second, false).unwrap();
        let previous = engine
            .applier()
            .previous_applied_state()
            .unwrap()
            .expect("the displaced state was snapshotted");
        assert_eq!(previous.requests, first);
        // Re-applying the same set changes nothing and
        // must not rotate the snapshot onto itself.
        engine.sync(&second, false).unwrap();
        let previous = engine.applier().previous_applied_state().unwrap().unwrap();
        assert_eq!(previous.requests, first);
    }

    #[test]
    fn rollback_converges_to_the_snapshot_without_rotating_it() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let first = vec![iface("pci:1", "10.0.0.1/24")];
        let second = vec![iface("pci:1", "10.0.0.2/24")];
        engine.sync(&first, false).unwrap();
        engine.sync(&second, false).unwrap();
        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = fired.clone();
        engine.set_config_applied_hook(std::sync::Arc::new(move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }));
        engine.rollback_to_previous().unwrap();
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, first);
        // The snapshot still names the pre-change state,
        // and the rollback did not fire the hook.
        let previous = engine.applier().previous_applied_state().unwrap().unwrap();
        assert_eq!(previous.requests, first);
        assert!(!fired.load(std::sync::atomic::Ordering::SeqCst));
        // A genuine change afterwards rotates the
        // snapshot and fires the hook as usual.
        engine.sync(&second, false).unwrap();
        assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
        let previous = engine.applier().previous_applied_state().unwrap().unwrap();
        assert_eq!(previous.requests, first);
    }

    #[test]
    fn rollback_without_a_snapshot_fails() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let err = engine.rollback_to_previous().unwrap_err();
        assert!(err.contains("no previous configuration snapshot"), "{err}");
        engine
            .sync(&[iface("pci:1", "10.0.0.1/24")], false)
            .unwrap();
        // One applied configuration is not a snapshot.
        assert!(engine.rollback_to_previous().is_err());
    }
}
