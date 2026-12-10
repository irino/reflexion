// SPDX-License-Identifier: AGPL-3.0-or-later
//! Local control of the agent's persisted state: the operations
//! the original fwagent exposes as `reset`, `start` and `stop`,
//! shared by the CLI (see [`crate::cli`]) and the web UI's
//! Advanced page (see [`crate::ui`]).
//!
//! The original drives its resident daemon over a Pyro4 RPC
//! channel; this agent has no RPC. CLI commands act on the state
//! directory directly, and the running daemon observes the
//! results: the connection-stopped flag below is polled by the
//! channel loop (see [`crate::client`]), and the sync engine
//! re-reads the applied state from disk on every sync, so
//! clearing it under a running daemon is safe — the next sync
//! simply starts from an empty baseline.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The applied-configuration state files: the applier's current
/// / previous / staging documents, the sync engine's applied
/// state (plus its staging file), the previous-applied snapshot
/// and the connection-recovery watchdog's record (AG-10 — both
/// describe the pre-change configuration, and clearing the
/// configuration must not leave the watchdog able to roll back
/// to it) and the local configure store
/// (AG-05 — locally configured state is configuration too, and
/// clearing it must not leave the tree able to resurrect what
/// was cleared). The identity is *not* in this list — clearing
/// the configuration keeps the registration.
pub const APPLIED_STATE_FILES: [&str; 10] = [
    "current.json",
    "previous.json",
    "staging.json",
    "applied.json",
    "applied-staging.json",
    "applied-previous.json",
    "applied-previous-staging.json",
    crate::recovery::RECOVERY_FILE,
    "recovery-staging.json",
    crate::localcfg::LOCAL_REQUESTS_FILE,
];

/// Removes `names` from `dir`, returning the names actually
/// removed. Missing files are skipped; any other failure is
/// reported after all removals were attempted.
fn remove_state_files(dir: &Path, names: &[&str]) -> Result<Vec<String>, String> {
    let mut removed = Vec::new();
    let mut errors = Vec::new();
    for name in names {
        match std::fs::remove_file(dir.join(name)) {
            Ok(()) => removed.push(name.to_string()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => errors.push(format!("{name}: {err}")),
        }
    }
    if errors.is_empty() {
        Ok(removed)
    } else {
        Err(format!("could not remove: {}", errors.join("; ")))
    }
}

/// "Clear Device Configuration" (the original's `reset --soft`):
/// deletes the applied state (see [`APPLIED_STATE_FILES`]); the
/// identity is kept.
pub fn clear_applied_state(state_dir: &Path) -> Result<Vec<String>, String> {
    remove_state_files(state_dir, &APPLIED_STATE_FILES)
}

/// "Reset Device" (the original's `reset`): deletes the identity
/// plus the applied state, returning the device to unregistered.
/// The applications registry goes with it (the original's reset
/// uninstalls its applications and cleans their store; the CLI
/// reset stops the applications themselves first — the
/// per-application runtime directories are removed there too).
/// A soft reset keeps the registry: it clears the router
/// configuration only, as the original's `reset -s` does.
pub fn reset_device(state_dir: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<&str> = vec!["identity.json", crate::applications::APPLICATIONS_FILE];
    names.extend(APPLIED_STATE_FILES);
    remove_state_files(state_dir, &names)
}

// ----------------------------------------------------------------
// The connection-stopped flag (`fwagent stop` / `fwagent start`)
//
// The original's stop/start are RPC calls that disconnect /
// reconnect the daemon's management channel while the daemon
// process keeps running. Here the flag file is the whole
// mechanism: while it exists, the channel loop stays
// disconnected and idles; removing it lets the loop reconnect.
// The flag persists across daemon restarts, like the original's
// stopped state persisted in the daemon until `start` was run.

/// The state-dir file whose presence means "connection stopped".
pub const CONNECTION_STOPPED_FILE: &str = "connection-stopped";

/// Whether the management connection is locally stopped.
pub fn connection_stopped(state_dir: &Path) -> bool {
    state_dir.join(CONNECTION_STOPPED_FILE).exists()
}

/// Sets or clears the connection-stopped flag.
pub fn set_connection_stopped(state_dir: &Path, stopped: bool) -> std::io::Result<()> {
    let path = state_dir.join(CONNECTION_STOPPED_FILE);
    if stopped {
        std::fs::create_dir_all(state_dir)?;
        std::fs::write(
            &path,
            "stopped by `reflexion-agent stop`; remove with `reflexion-agent start`\n",
        )
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }
}

// ----------------------------------------------------------------
// PPPoE clearing (`fwagent reset -p`)
//
// The original keeps PPPoE interfaces in a dedicated subsystem
// and removes them on `reset -p`. This agent has no PPPoE
// subsystem: the only place PPPoE-shaped configuration could
// live is the web UI's netplan edit store (`ui-interfaces.json`),
// whose current schema holds static edits keyed by interface
// name. Clearing therefore removes any edits for PPP interfaces
// (`ppp*`) and a top-level `pppoe` section if a future schema
// adds one. It mutates the store only; re-rendering netplan is
// the caller's decision.

/// The file (in the state dir) holding the UI's interface edits.
pub const UI_INTERFACES_FILE: &str = "ui-interfaces.json";

/// Removes PPPoE entries from the UI's netplan edit store,
/// returning a description of each removed entry. An absent or
/// PPPoE-free store is not an error.
pub fn clear_pppoe(state_dir: &Path) -> Result<Vec<String>, String> {
    let path = state_dir.join(UI_INTERFACES_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    let mut value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|err| format!("cannot parse {}: {err}", path.display()))?;
    let mut removed = Vec::new();
    if let Some(map) = value.as_object_mut() {
        if map.remove("pppoe").is_some() {
            removed.push("pppoe section".to_string());
        }
        let ppp_names: Vec<String> = map
            .keys()
            .filter(|name| name.starts_with("ppp"))
            .cloned()
            .collect();
        for name in ppp_names {
            map.remove(&name);
            removed.push(format!("interface {name}"));
        }
    }
    if !removed.is_empty() {
        let text = serde_json::to_string_pretty(&value)
            .map_err(|err| format!("cannot serialize the edit store: {err}"))?;
        std::fs::write(&path, text)
            .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    }
    Ok(removed)
}

/// Whether the UI edit store currently holds any PPPoE entry
/// (the check behind the original reset's "this command doesn't
/// clear pppoe configuration" note).
pub fn has_pppoe_entries(state_dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(state_dir.join(UI_INTERFACES_FILE)) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    match value.as_object() {
        Some(map) => map.contains_key("pppoe") || map.keys().any(|name| name.starts_with("ppp")),
        None => false,
    }
}

/// The directory holding the UI-managed netplan file: the
/// `REFLEXION_UI_NETPLAN_DIR` override, else `/etc/netplan`
/// (the same resolution the UI itself uses).
pub fn netplan_dir() -> PathBuf {
    std::env::var("REFLEXION_UI_NETPLAN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/etc/netplan"))
}

/// The UI-managed netplan file within [`netplan_dir`].
pub fn netplan_file() -> PathBuf {
    netplan_dir().join("60-reflexion-ui.yaml")
}

// ----------------------------------------------------------------
// Data-plane service control (the router half of stop/start)
//
// In the original, stop/start reach into the daemon to stop or
// start VPP in-process. Here VPP and FRR are independent systemd
// services the agent never owned; the closest faithful mapping
// is to stop / start those units alongside the connection.

/// The systemd units that make up the data plane on an edge
/// installed by the reflexion playbooks.
pub const ROUTER_UNITS: [&str; 2] = ["vpp", "frr"];

/// Starts or stops one systemd unit, returning a one-line
/// outcome. Units that are not installed are reported as such
/// rather than failing.
pub fn set_service_active(unit: &str, active: bool) -> String {
    if !crate::sysinfo::service_exists(unit) {
        return format!("{unit}: not installed, skipped");
    }
    let verb = if active { "start" } else { "stop" };
    match Command::new("systemctl").args([verb, unit]).output() {
        Ok(output) if output.status.success() => {
            format!("{unit}: {}", if active { "started" } else { "stopped" })
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                format!("{unit}: systemctl {verb} failed ({})", output.status)
            } else {
                format!("{unit}: systemctl {verb} failed: {stderr}")
            }
        }
        Err(err) => format!("{unit}: cannot run systemctl: {err}"),
    }
}

/// Starts or stops all data-plane units, one outcome line each.
pub fn set_router_services(active: bool) -> Vec<String> {
    ROUTER_UNITS
        .iter()
        .map(|unit| set_service_active(unit, active))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn connection_flag_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!connection_stopped(dir.path()));
        set_connection_stopped(dir.path(), true).unwrap();
        assert!(connection_stopped(dir.path()));
        set_connection_stopped(dir.path(), false).unwrap();
        assert!(!connection_stopped(dir.path()));
        // Clearing an absent flag is fine.
        set_connection_stopped(dir.path(), false).unwrap();
    }

    #[test]
    fn clear_pppoe_removes_ppp_entries_only() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(UI_INTERFACES_FILE),
            r#"{"eth0": {"address": "192.168.1.1/24"}, "ppp0": {"address": "10.0.0.2/32"}, "pppoe": {"user": "u"}}"#,
        )
        .unwrap();
        let removed = clear_pppoe(dir.path()).unwrap();
        assert_eq!(removed.len(), 2);
        let edits = crate::sysinfo::load_edits(dir.path());
        assert!(edits.contains_key("eth0"));
        assert!(!edits.contains_key("ppp0"));
        // Second run: nothing left to remove.
        assert!(clear_pppoe(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn clear_pppoe_absent_store_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(clear_pppoe(dir.path()).unwrap().is_empty());
    }
}
