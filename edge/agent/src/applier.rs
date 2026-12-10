// SPDX-License-Identifier: AGPL-3.0-or-later
//! Transactional configuration application.
//!
//! Phase 4 starts with a dummy apply target: the "applied
//! configuration" is a JSON document in the agent's state
//! directory. The transactional discipline is the real thing,
//! though, and is what the OS-level appliers (interfaces, routes,
//! tunnels, firewall) will reuse later:
//!
//! 1. The new configuration is written to a staging file and
//!    fsynced.
//! 2. It is validated (must parse and carry a version).
//! 3. It atomically replaces the current configuration
//!    (`rename`), keeping the previous one as `previous.json`.
//! 4. Any failure before the rename leaves the running
//!    configuration untouched; [`Applier::rollback`] restores the
//!    previous configuration after a failed activation.

use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Errors returned by the applier.
#[derive(Debug)]
pub enum ApplyError {
    /// The candidate configuration is not usable.
    Invalid(String),
    /// A filesystem operation failed.
    Io(std::io::Error),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::Invalid(why) => write!(f, "invalid configuration: {why}"),
            ApplyError::Io(err) => write!(f, "configuration store error: {err}"),
        }
    }
}

impl std::error::Error for ApplyError {}

impl From<std::io::Error> for ApplyError {
    fn from(err: std::io::Error) -> Self {
        ApplyError::Io(err)
    }
}

/// A configuration applier rooted at one state directory.
#[derive(Debug, Clone)]
pub struct Applier {
    dir: PathBuf,
}

impl Applier {
    /// Creates an applier for `dir`, creating the directory when
    /// missing.
    /// The state directory this applier owns.
    pub fn state_dir(&self) -> &Path {
        &self.dir
    }

    pub fn new(dir: impl AsRef<Path>) -> Result<Self, ApplyError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;
        Ok(Applier { dir })
    }

    fn current_path(&self) -> PathBuf {
        self.dir.join("current.json")
    }

    fn previous_path(&self) -> PathBuf {
        self.dir.join("previous.json")
    }

    fn staging_path(&self) -> PathBuf {
        self.dir.join("staging.json")
    }

    /// The currently applied configuration, if any.
    pub fn current(&self) -> Result<Option<Value>, ApplyError> {
        match fs::read_to_string(self.current_path()) {
            Ok(text) => Ok(Some(
                serde_json::from_str(&text).map_err(|err| ApplyError::Invalid(err.to_string()))?,
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// The version of the currently applied configuration
    /// (the top-level `version` field the backend stamps on
    /// device configurations), if one is applied.
    pub fn current_version(&self) -> Result<Option<u64>, ApplyError> {
        Ok(self
            .current()?
            .and_then(|config| config.get("version").and_then(Value::as_u64)))
    }

    /// Applies `config` transactionally; on success returns the
    /// applied version. The previous configuration is retained
    /// for [`Applier::rollback`].
    pub fn apply(&self, config: &Value) -> Result<u64, ApplyError> {
        let version = config
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| ApplyError::Invalid("configuration has no numeric version".into()))?;
        // Stage + fsync, then atomically swap in.
        {
            let mut file = fs::File::create(self.staging_path())?;
            file.write_all(serde_json::to_string_pretty(config)?.as_bytes())?;
            file.sync_all()?;
        }
        if self.current_path().exists() {
            fs::rename(self.current_path(), self.previous_path())?;
        }
        fs::rename(self.staging_path(), self.current_path())?;
        Ok(version)
    }

    /// Restores the previous configuration, if one was retained.
    /// Returns whether a rollback happened.
    pub fn rollback(&self) -> Result<bool, ApplyError> {
        if !self.previous_path().exists() {
            return Ok(false);
        }
        fs::rename(self.previous_path(), self.current_path())?;
        Ok(true)
    }
}

impl From<serde_json::Error> for ApplyError {
    fn from(err: serde_json::Error) -> Self {
        ApplyError::Invalid(err.to_string())
    }
}

/// The request set the sync engine last applied, the plan it
/// produced, and whether the dataplane is known to have
/// converged to it (`failed` marks a state a rollback could not
/// restore; the next sync is forced to a full apply).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AppliedState {
    /// The applied sync-device `requests` array.
    pub requests: Vec<Value>,
    /// The plan those requests translated to.
    pub plan: crate::edge::EdgePlan,
    /// A previous sync failed and could not be rolled back.
    pub failed: bool,
    /// The multilink target's persisted state (label
    /// registry, programmed links and policies), so a
    /// restart keeps label IDs stable (design 5.1).
    /// Absent in state files written before D5.
    #[serde(default)]
    pub multilink: crate::multilink::MultilinkState,
}

impl Applier {
    fn applied_path(&self) -> PathBuf {
        self.dir.join("applied.json")
    }

    fn applied_staging_path(&self) -> PathBuf {
        self.dir.join("applied-staging.json")
    }

    /// The sync engine's applied state, if any sync succeeded
    /// (or failed unrecoverably) so far.
    pub fn applied_state(&self) -> Result<Option<AppliedState>, ApplyError> {
        match fs::read_to_string(self.applied_path()) {
            Ok(text) => Ok(Some(
                serde_json::from_str(&text).map_err(|err| ApplyError::Invalid(err.to_string()))?,
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Persists the applied state with the same stage + fsync +
    /// atomic rename discipline as [`Applier::apply`].
    pub fn save_applied(&self, state: &AppliedState) -> Result<(), ApplyError> {
        {
            let mut file = fs::File::create(self.applied_staging_path())?;
            file.write_all(serde_json::to_string(state)?.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(self.applied_staging_path(), self.applied_path())?;
        Ok(())
    }

    fn previous_applied_path(&self) -> PathBuf {
        self.dir.join("applied-previous.json")
    }

    fn previous_applied_staging_path(&self) -> PathBuf {
        self.dir.join("applied-previous-staging.json")
    }

    /// The applied state the last configuration change
    /// displaced — the connection-recovery watchdog's
    /// rollback target (AG-10), snapshotted by the sync
    /// engine on every successful change. Absent until a
    /// second distinct configuration has been applied.
    pub fn previous_applied_state(&self) -> Result<Option<AppliedState>, ApplyError> {
        match fs::read_to_string(self.previous_applied_path()) {
            Ok(text) => Ok(Some(
                serde_json::from_str(&text).map_err(|err| ApplyError::Invalid(err.to_string()))?,
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Persists the previous-applied snapshot, with the
    /// same stage + fsync + atomic rename discipline as
    /// [`Applier::save_applied`].
    pub fn save_previous_applied(&self, state: &AppliedState) -> Result<(), ApplyError> {
        {
            let mut file = fs::File::create(self.previous_applied_staging_path())?;
            file.write_all(serde_json::to_string(state)?.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(
            self.previous_applied_staging_path(),
            self.previous_applied_path(),
        )?;
        Ok(())
    }
}

impl Applier {
    fn router_state_path(&self) -> PathBuf {
        self.dir.join("router-state.json")
    }

    /// Whether the (dummy) router is marked running, as toggled
    /// by the backend's `start-router` / `stop-router` jobs.
    pub fn router_running(&self) -> bool {
        fs::read_to_string(self.router_state_path())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("running").and_then(Value::as_bool))
            .unwrap_or(false)
    }

    /// Marks the (dummy) router running or stopped.
    pub fn set_router_running(&self, running: bool) -> Result<(), ApplyError> {
        fs::write(
            self.router_state_path(),
            serde_json::to_string(&serde_json::json!({ "running": running }))?,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn applier() -> (tempfile::TempDir, Applier) {
        let dir = tempfile::tempdir().unwrap();
        let applier = Applier::new(dir.path()).unwrap();
        (dir, applier)
    }

    #[test]
    fn apply_then_read_back() {
        let (_dir, applier) = applier();
        assert_eq!(applier.current_version().unwrap(), None);
        let version = applier
            .apply(&json!({ "version": 3, "tunnels": [] }))
            .unwrap();
        assert_eq!(version, 3);
        assert_eq!(applier.current_version().unwrap(), Some(3));
    }

    #[test]
    fn apply_rejects_versionless_config_and_keeps_current() {
        let (_dir, applier) = applier();
        applier.apply(&json!({ "version": 1 })).unwrap();
        assert!(applier.apply(&json!({ "tunnels": [] })).is_err());
        assert_eq!(applier.current_version().unwrap(), Some(1));
    }

    #[test]
    fn rollback_restores_previous() {
        let (_dir, applier) = applier();
        applier.apply(&json!({ "version": 1 })).unwrap();
        applier.apply(&json!({ "version": 2 })).unwrap();
        assert!(applier.rollback().unwrap());
        assert_eq!(applier.current_version().unwrap(), Some(1));
        assert!(!applier.rollback().unwrap());
    }
}
