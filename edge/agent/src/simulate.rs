// SPDX-License-Identifier: AGPL-3.0-or-later
//! The load simulator (`reflexion-agent simulate`): the
//! original's tool for registering many fake devices with the
//! management backend and holding their channels open, so a
//! backend can be load-tested without hardware.
//!
//! Faithful to the original's shape: each simulated device has
//! its own machine id and registration, persisted in a local
//! registry (`<state-dir>/simulate/dev-<n>/`) so a later run
//! can reconnect the same devices (`-r`). `-d` clears the
//! registry — the original's delete also only clears its local
//! device list; the devices themselves remain in the backend
//! and are removed there. Clearly a test tool: it is not part
//! of the agent's normal operation and registers devices named
//! `sim-<n>-<hostname>`.

use crate::client;
use crate::config::{AgentConfig, Identity};
use crate::sync::SyncEngine;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One simulated device's registry entry.
#[derive(Debug, Clone, PartialEq)]
pub struct SimDevice {
    /// 1-based index within the registry.
    pub index: usize,
    /// The device's own state directory.
    pub dir: PathBuf,
    /// The device's machine id (persisted in the directory).
    pub machine_id: String,
}

/// The registry directory under the agent state dir.
pub fn registry_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("simulate")
}

/// The state directory of simulated device `index`.
pub fn device_dir(state_dir: &Path, index: usize) -> PathBuf {
    registry_dir(state_dir).join(format!("dev-{index}"))
}

/// Lists the registered simulated devices, in index order.
/// Devices are directories with a persisted machine id;
/// anything else in the registry is ignored.
pub fn list_devices(state_dir: &Path) -> Vec<SimDevice> {
    let mut devices = Vec::new();
    let Ok(entries) = std::fs::read_dir(registry_dir(state_dir)) else {
        return devices;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(index) = name
            .strip_prefix("dev-")
            .and_then(|rest| rest.parse::<usize>().ok())
        else {
            continue;
        };
        let dir = entry.path();
        if let Ok(machine_id) = std::fs::read_to_string(dir.join("machine-id")) {
            devices.push(SimDevice {
                index,
                dir,
                machine_id: machine_id.trim().to_string(),
            });
        }
    }
    devices.sort_by_key(|device| device.index);
    devices
}

/// Clears the simulation registry (`simulate -d`): removes
/// every simulated device's local state and returns how many
/// there were. Server-side the devices remain registered; the
/// original behaves the same way (it empties its local device
/// list only).
pub fn clear_registry(state_dir: &Path) -> Result<usize, String> {
    let count = list_devices(state_dir).len();
    let dir = registry_dir(state_dir);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|err| format!("cannot remove {}: {err}", dir.display()))?;
    }
    Ok(count)
}

/// Generates a 32-hex-character machine id for a simulated
/// device (same construction as the agent's own fallback id).
fn generate_machine_id() -> String {
    use std::io::Read;
    let mut buf = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut buf))
        .is_ok();
    if !filled {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            ^ u128::from(std::process::id());
        buf.copy_from_slice(&seed.to_le_bytes());
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// The per-device configuration: the base server, a state dir
/// of its own, and a clearly-simulated machine name.
fn device_config(base: &AgentConfig, device: &SimDevice) -> AgentConfig {
    AgentConfig {
        server: base.server.clone(),
        machine_name: format!("sim-{}-{}", device.index, base.machine_name),
        state_dir: device.dir.clone(),
        machine_id_override: None,
    }
}

/// Runs the simulation until interrupted (Ctrl-C / SIGTERM):
/// registers devices up to `count` (unless `reconnect`, which
/// only reopens previously registered devices) and holds every
/// channel open with reconnect backoff. Progress goes to
/// stderr; the return value is the process exit code.
pub async fn run_simulation(
    base: &AgentConfig,
    token: Option<&str>,
    count: usize,
    reconnect: bool,
) -> i32 {
    let mut devices = list_devices(&base.state_dir);
    let mut targets: Vec<(AgentConfig, Identity)> = Vec::new();

    for device in &devices {
        let config = device_config(base, device);
        match Identity::load(&config.state_dir) {
            Ok(Some(identity)) => targets.push((config, identity)),
            Ok(None) => {
                if !reconnect {
                    eprintln!(
                        "simulate: device {} is not registered; it will be re-registered",
                        device.index
                    );
                }
            }
            Err(err) => {
                eprintln!(
                    "simulate: cannot read device {} identity: {err}",
                    device.index
                );
                return 1;
            }
        }
    }

    if reconnect {
        if targets.is_empty() {
            eprintln!("simulate: no previously registered devices to reconnect");
            return 1;
        }
    } else {
        let Some(token) = token else {
            if targets.len() < count {
                eprintln!(
                    "simulate: registering new devices requires --token TOKEN \
                     (or use -r to reconnect the {} already registered)",
                    targets.len()
                );
                return 1;
            }
            // All requested devices already registered: hold them.
            return hold(targets).await;
        };
        let mut next_index = devices.iter().map(|d| d.index).max().unwrap_or(0) + 1;
        while targets.len() < count {
            let dir = device_dir(&base.state_dir, next_index);
            if let Err(err) = std::fs::create_dir_all(&dir) {
                eprintln!("simulate: cannot create {}: {err}", dir.display());
                return 1;
            }
            let machine_id = match std::fs::read_to_string(dir.join("machine-id")) {
                Ok(text) => text.trim().to_string(),
                Err(_) => {
                    let id = generate_machine_id();
                    if let Err(err) = std::fs::write(dir.join("machine-id"), &id) {
                        eprintln!("simulate: cannot persist the machine id: {err}");
                        return 1;
                    }
                    id
                }
            };
            let device = SimDevice {
                index: next_index,
                dir,
                machine_id,
            };
            let config = device_config(base, &device);
            match client::register_simulated(&config, token, &device.machine_id).await {
                Ok(identity) => {
                    eprintln!(
                        "simulate: registered device {} ({})",
                        device.index, config.machine_name
                    );
                    targets.push((config, identity));
                    devices.push(device);
                }
                Err(err) => {
                    eprintln!("simulate: registration of device {next_index} failed: {err}");
                    return 1;
                }
            }
            next_index += 1;
        }
    }

    hold(targets).await
}

/// Holds every target's channel open until the process is
/// interrupted; each device reconnects with backoff on its own
/// task, applying whatever the backend pushes to its private
/// file target.
async fn hold(targets: Vec<(AgentConfig, Identity)>) -> i32 {
    eprintln!(
        "simulate: holding {} device channel(s); interrupt to stop",
        targets.len()
    );
    let mut tasks = Vec::new();
    for (config, mut identity) in targets {
        tasks.push(tokio::spawn(async move {
            let engine = match SyncEngine::new(&config.state_dir) {
                Ok(engine) => engine,
                Err(err) => {
                    eprintln!(
                        "simulate: cannot open state for {}: {err}",
                        config.machine_name
                    );
                    return;
                }
            };
            let mut backoff = Duration::from_secs(1);
            loop {
                // Adopt a rotated identity from disk (F10),
                // as the daemon loop does.
                if let Ok(Some(current)) = Identity::load(&config.state_dir) {
                    identity = current;
                }
                match client::run(&config, &identity, &engine, None, None).await {
                    Ok(()) => {}
                    Err(err) if err.to_string() == client::TOKEN_ROTATED => {
                        backoff = Duration::from_secs(1);
                        continue;
                    }
                    Err(err) => {
                        eprintln!("simulate: {}: channel error: {err}", config.machine_name)
                    }
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(60));
            }
        }));
    }
    let _ = tokio::signal::ctrl_c().await;
    for task in tasks {
        task.abort();
    }
    eprintln!("simulate: stopped");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn register_fake_device(state_dir: &Path, index: usize) -> SimDevice {
        let dir = device_dir(state_dir, index);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("machine-id"), format!("machine-{index}\n")).unwrap();
        SimDevice {
            index,
            dir,
            machine_id: format!("machine-{index}"),
        }
    }

    #[test]
    fn registry_lists_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_devices(dir.path()).is_empty());
        register_fake_device(dir.path(), 2);
        register_fake_device(dir.path(), 1);
        // Noise in the registry is ignored.
        fs::create_dir_all(registry_dir(dir.path()).join("scratch")).unwrap();
        let devices = list_devices(dir.path());
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].index, 1);
        assert_eq!(devices[1].machine_id, "machine-2");
        assert_eq!(clear_registry(dir.path()).unwrap(), 2);
        assert!(list_devices(dir.path()).is_empty());
        // Clearing an absent registry is fine.
        assert_eq!(clear_registry(dir.path()).unwrap(), 0);
    }

    #[test]
    fn generated_machine_ids_are_hex_and_unique() {
        let a = generate_machine_id();
        let b = generate_machine_id();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
