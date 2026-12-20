// SPDX-License-Identifier: AGPL-3.0-or-later
//! Agent configuration and persisted identity.
//!
//! The agent keeps two files in its state directory:
//! - `machine-id` — the device identity used in the channel URL,
//!   created on first run when `/etc/machine-id` is unavailable.
//! - `identity.json` — the registration result (`deviceToken` and
//!   the broker `server` returned by `POST /api/connect`).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Static agent configuration (CLI / environment supplied).
#[derive(Debug, Clone)]
pub struct AgentConfig {
    /// Management server base URL, e.g. `https://manage:3443`.
    pub server: String,
    /// This machine's name, reported at registration.
    pub machine_name: String,
    /// State directory (identity, applied configuration).
    pub state_dir: PathBuf,
    /// An explicit machine-id override (the daemon
    /// configuration file's `agent.uuid`, AG-07): when set,
    /// [`AgentConfig::machine_id`] returns it verbatim, as
    /// the original returns its configured UUID instead of
    /// the DMI product UUID.
    pub machine_id_override: Option<String>,
}

impl AgentConfig {
    /// This machine's id: the configured override when one
    /// is set, else `/etc/machine-id` when readable,
    /// otherwise a persisted generated id from the state dir.
    pub fn machine_id(&self) -> std::io::Result<String> {
        resolve_machine_id(&self.state_dir, self.machine_id_override.as_deref())
    }
}

/// This machine's id without a full [`AgentConfig`]:
/// the configured override when one is set, else
/// `/etc/machine-id` when readable, otherwise a
/// persisted generated id from the state dir. The
/// channel handler resolves it this way for the
/// `get-device-certificate` job (the certificate CN
/// is the machine id, as in the original), where no
/// config value is threaded through.
pub fn resolve_machine_id(
    state_dir: &Path,
    machine_id_override: Option<&str>,
) -> std::io::Result<String> {
    {
        if let Some(id) = machine_id_override {
            return Ok(id.to_string());
        }
        if let Ok(text) = fs::read_to_string("/etc/machine-id") {
            let id = text.trim();
            if !id.is_empty() {
                return Ok(id.to_string());
            }
        }
        let path = state_dir.join("machine-id");
        if let Ok(text) = fs::read_to_string(&path) {
            return Ok(text.trim().to_string());
        }
        fs::create_dir_all(state_dir)?;
        let id = generate_machine_id();
        fs::write(&path, &id)?;
        Ok(id)
    }
}

/// The registration result persisted after `POST /api/connect`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    /// The per-device JWT (`deviceToken` in the response).
    #[serde(rename = "deviceToken")]
    pub device_token: String,
    /// The broker address (`host:port`) the channel connects to.
    pub server: String,
}

impl Identity {
    /// Loads the persisted identity, if registration has run.
    pub fn load(state_dir: &Path) -> std::io::Result<Option<Identity>> {
        let path = state_dir.join("identity.json");
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Persists the identity (0600: it carries a credential)
    /// atomically — staged to a same-directory temporary,
    /// fsynced, renamed over `identity.json`, and the
    /// directory fsynced — so a crash or power loss during
    /// a token rotation (F10) leaves either the old or the
    /// new identity whole, never a torn file that strands
    /// the device.
    pub fn store(&self, state_dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(state_dir)?;
        let path = state_dir.join("identity.json");
        let staged = state_dir.join(format!(".identity.json.tmp-{}", std::process::id()));
        let write_staged = |staged: &Path| -> std::io::Result<()> {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(staged)?;
            use std::io::Write;
            file.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            file.sync_all()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // The staged file may predate this call with
                // looser bits (a crashed earlier attempt).
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            Ok(())
        };
        if let Err(err) = write_staged(&staged) {
            let _ = fs::remove_file(&staged);
            return Err(err);
        }
        fs::rename(&staged, &path)?;
        #[cfg(unix)]
        {
            // Make the rename itself durable.
            if let Ok(dir) = fs::File::open(state_dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }
}

/// Generates a 32-hex-character machine id from the system
/// random source.
fn generate_machine_id() -> String {
    use std::io::Read;
    let mut buf = [0u8; 16];
    // Read exactly 16 bytes: a plain `fs::read` on /dev/urandom
    // never sees EOF and would grow without bound.
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut buf))
        .is_ok();
    if !filled {
        // Last-resort entropy: time + pid. Only reached when the
        // machine has no /dev/urandom, which is not a real target.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            ^ u128::from(std::process::id());
        buf.copy_from_slice(&seed.to_le_bytes());
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let identity = Identity {
            device_token: "token".to_string(),
            server: "manage:3443".to_string(),
        };
        identity.store(dir.path()).unwrap();
        assert_eq!(Identity::load(dir.path()).unwrap(), Some(identity));
    }

    #[test]
    fn identity_store_replaces_atomically_at_0600() {
        let dir = tempfile::tempdir().unwrap();
        let old = Identity {
            device_token: "old-token".to_string(),
            server: "manage:3443".to_string(),
        };
        old.store(dir.path()).unwrap();
        let new = Identity {
            device_token: "new-token".to_string(),
            server: "manage:3443".to_string(),
        };
        new.store(dir.path()).unwrap();
        assert_eq!(Identity::load(dir.path()).unwrap(), Some(new));
        // No staged temporary survives a successful store.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains("tmp"))
            .collect();
        assert!(leftovers.is_empty(), "staged files left: {leftovers:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("identity.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn machine_id_override_wins() {
        let dir = tempfile::tempdir().unwrap();
        let config = AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.path().to_path_buf(),
            machine_id_override: Some("configured-uuid".to_string()),
        };
        assert_eq!(config.machine_id().unwrap(), "configured-uuid");
    }

    #[test]
    fn missing_identity_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Identity::load(dir.path()).unwrap(), None);
    }
}
