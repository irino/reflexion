// SPDX-License-Identifier: AGPL-3.0-or-later
//! The NetworkManager channel for kernel-owned interfaces
//! (AG-11).
//!
//! Maintainer policy (2026-12-09, AG-08): LTE/WiFi hardware
//! is not predetermined, so modem/WiFi handling is delegated
//! to the kernel; using NetworkManager to instruct the
//! kernel is permitted, modem-specific tooling
//! (ModemManager/QMI/AT commands) is not. This module is
//! that channel: when the management model carries a WiFi
//! or LTE `configuration` for a kernel-owned interface, the
//! translator renders one typed [`NmConnection`] into the
//! plan and the real target converges it through `nmcli`.
//! An interface without a configuration keeps the plain
//! host-`ip` treatment (AG-08) and never touches
//! NetworkManager, so NM is a dependency only where a
//! configuration designates it.
//!
//! Choice of surface: `nmcli` subprocesses, not D-Bus. The
//! agent's host programming already runs through the
//! [`CommandRunner`] seam (`ip`, `nft`, `vtysh`, `swanctl`),
//! which gives this channel the same fake-runner testability
//! and needs no new dependency; a D-Bus client would add a
//! large dependency tree to save argv rendering. The cost
//! is that secrets travel in argv (visible in the process
//! list while `nmcli` runs, as with `swanctl` file loads
//! they do not) — mitigated by never logging argv, error
//! text or plan renderings with secret values (see
//! [`NmProperty::secret`]).
//!
//! Ownership discipline: the agent only ever creates,
//! modifies or deletes connections it created itself. They
//! are named `reflexion-<dev_id>-wifi|gsm` and recorded in
//! `nm-connections.json` in the state directory (mode
//! 0600; the record carries the secrets, like the applied
//! plan does). A pre-existing connection carrying one of
//! our names but absent from the record is an operator
//! connection: convergence refuses to adopt or overwrite
//! it. Retraction deletes only recorded connections, and
//! deleting an already-absent connection is success
//! (patch-85 discipline). The management interface is
//! refused before anything is programmed.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::realtarget::CommandRunner;

/// Which NetworkManager connection type a designated
/// kernel-owned interface converges to. The fork model has
/// exactly two: WiFi is an access point (LAN side: SSID,
/// band, channel, WPA-PSK), LTE is a modem-as-kernel-device
/// WAN (APN, optional user/password/PIN).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NmKind {
    /// `type wifi`, `802-11-wireless.mode ap`.
    WifiAp,
    /// `type gsm` (the modem presents a kernel netdev;
    /// NetworkManager drives the bearer, the agent never
    /// speaks to the modem).
    Gsm,
}

impl NmKind {
    /// The `nmcli connection add type` value.
    pub fn nm_type(&self) -> &'static str {
        match self {
            NmKind::WifiAp => "wifi",
            NmKind::Gsm => "gsm",
        }
    }

    /// The connection-name suffix for this kind.
    pub fn suffix(&self) -> &'static str {
        match self {
            NmKind::WifiAp => "wifi",
            NmKind::Gsm => "gsm",
        }
    }
}

/// One `nmcli` connection property (`key value` pair in the
/// `connection add` argv). Secret properties (WiFi PSK, APN
/// password, SIM PIN) are flagged so every rendering —
/// plan text, `Debug`, error messages — redacts them; the
/// value itself only reaches the `nmcli` argv and the
/// 0600 record file.
#[derive(Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct NmProperty {
    /// The NetworkManager property name
    /// (`802-11-wireless.ssid`, `gsm.apn`, `ipv4.method`, …).
    pub key: String,
    /// The property value as `nmcli` takes it.
    pub value: String,
    /// Whether the value is a secret that must never be
    /// logged or rendered.
    #[serde(default)]
    pub secret: bool,
}

impl NmProperty {
    /// A plain (non-secret) property.
    pub fn new(key: &str, value: impl Into<String>) -> Self {
        NmProperty {
            key: key.to_string(),
            value: value.into(),
            secret: false,
        }
    }

    /// A secret property (PSK, password, PIN).
    pub fn secret(key: &str, value: impl Into<String>) -> Self {
        NmProperty {
            key: key.to_string(),
            value: value.into(),
            secret: true,
        }
    }

    /// The value as renderings may show it.
    pub fn display_value(&self) -> &str {
        if self.secret {
            "<redacted>"
        } else {
            &self.value
        }
    }
}

impl fmt::Debug for NmProperty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NmProperty")
            .field("key", &self.key)
            .field("value", &self.display_value())
            .field("secret", &self.secret)
            .finish()
    }
}

/// One NetworkManager connection the plan desires for a
/// designated kernel-owned interface (AG-11). Converged by
/// the real target as a stateful plan section, like the
/// host files: the resulting plan's set is the truth, the
/// record file remembers what the agent created.
#[derive(Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct NmConnection {
    /// The connection name (`reflexion-<dev_id>-wifi|gsm`,
    /// dev_id flattened) — the ownership mark.
    pub name: String,
    /// The backend device id this connection serves.
    pub dev_id: String,
    /// The kernel interface name the connection binds to.
    pub ifname: String,
    /// WiFi AP or GSM.
    pub kind: NmKind,
    /// The connection properties, in rendering order
    /// (addressing included: an NM-designated interface is
    /// addressed by NetworkManager, never by host `ip`
    /// commands fighting it).
    pub properties: Vec<NmProperty>,
}

impl fmt::Debug for NmConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NmConnection")
            .field("name", &self.name)
            .field("dev_id", &self.dev_id)
            .field("ifname", &self.ifname)
            .field("kind", &self.kind)
            .field("properties", &self.properties)
            .finish()
    }
}

/// The connection name for a designated interface: the
/// ownership mark every reflexion-created NM connection
/// carries.
pub fn connection_name(dev_id: &str, kind: NmKind) -> String {
    format!(
        "reflexion-{}-{}",
        dev_id.replace([':', '.', '/'], "-"),
        kind.suffix()
    )
}

/// The record of the connections the agent has created:
/// `nm-connections.json` in the state directory, written
/// 0600 (it carries the secrets, so convergence can tell a
/// changed PSK from an unchanged one without reading
/// secrets back out of NetworkManager).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct NmRecord {
    #[serde(default)]
    connections: Vec<NmConnection>,
}

fn record_path(state_dir: &Path) -> PathBuf {
    state_dir.join("nm-connections.json")
}

/// Whether the agent has any recorded NM connection —
/// the cheap check that lets an apply with no designated
/// or recorded connection skip NetworkManager (and the
/// management-interface detection that guards it)
/// entirely.
pub fn has_recorded_connections(state_dir: &Path) -> bool {
    load_record(state_dir)
        .map(|record| !record.connections.is_empty())
        .unwrap_or(false)
}

fn load_record(state_dir: &Path) -> Result<NmRecord, String> {
    let path = record_path(state_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(NmRecord::default()),
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    serde_json::from_str(&text).map_err(|err| format!("cannot parse {}: {err}", path.display()))
}

fn save_record(state_dir: &Path, record: &NmRecord) -> Result<(), String> {
    let text = serde_json::to_string(record)
        .map_err(|err| format!("cannot serialize the NM connection record: {err}"))?;
    crate::realtarget::staged_write_mode(&record_path(state_dir), text.as_bytes(), 0o600)
}

/// Runs one `nmcli` invocation, mapping a spawn failure to
/// the named-absence error: NetworkManager is required
/// only because a configuration designated it, and the
/// error says how to provision it. `what` describes the
/// operation without secret values; `nmcli`'s own stderr
/// is passed through (it names properties, not values —
/// and the argv, which carries the secrets, is never
/// included).
fn run_nmcli(
    runner: &mut dyn CommandRunner,
    nmcli: &str,
    argv: &[&str],
    what: &str,
) -> Result<crate::realtarget::CmdOutput, String> {
    runner
        .run(argv, None)
        .map_err(|err| {
            format!(
                "NetworkManager is required by an LTE/WiFi configuration but \
             {nmcli} could not run ({err}); provision it with the Edge \
             Ansible opt-in edge_networkmanager=true — nothing was applied \
             for this connection"
            )
        })
        .and_then(|output| {
            if output.success {
                Ok(output)
            } else {
                let detail = if output.stderr.trim().is_empty() {
                    output.stdout.trim()
                } else {
                    output.stderr.trim()
                };
                Err(format!("{what} failed: {detail}"))
            }
        })
}

/// Whether a connection of this name exists in
/// NetworkManager at all (ours or the operator's).
fn connection_exists(
    runner: &mut dyn CommandRunner,
    nmcli: &str,
    name: &str,
) -> Result<bool, String> {
    let output = runner
        .run(&[nmcli, "-t", "-f", "NAME", "connection", "show"], None)
        .map_err(|err| {
            format!(
                "NetworkManager is required by an LTE/WiFi configuration but \
                 {nmcli} could not run ({err}); provision it with the Edge \
                 Ansible opt-in edge_networkmanager=true — nothing was applied \
                 for this connection"
            )
        })?;
    if !output.success {
        let detail = if output.stderr.trim().is_empty() {
            output.stdout.trim()
        } else {
            output.stderr.trim()
        };
        return Err(format!(
            "listing NetworkManager connections failed: {detail}"
        ));
    }
    Ok(output.stdout.lines().any(|line| line.trim() == name))
}

/// Deletes one recorded connection: down first (tolerating
/// not-active), then delete (tolerating already-absent —
/// retraction is idempotent, patch 85). Failures aggregate
/// into the returned error; the caller still attempts the
/// remaining retractions.
fn delete_connection(
    runner: &mut dyn CommandRunner,
    nmcli: &str,
    name: &str,
) -> Result<(), String> {
    let mut errors = Vec::new();
    // Down is best-effort: a connection that is not active
    // (or already gone) must not block its deletion.
    let _ = runner.run(&[nmcli, "connection", "down", name], None);
    match runner.run(&[nmcli, "connection", "delete", name], None) {
        Ok(output) if output.success => {}
        Ok(output) => {
            let detail = format!("{}{}", output.stdout, output.stderr).to_ascii_lowercase();
            if !(detail.contains("unknown connection")
                || detail.contains("no such")
                || detail.contains("not found"))
            {
                errors.push(format!(
                    "deleting NetworkManager connection {name} failed: {}",
                    output.stderr.trim()
                ));
            }
        }
        Err(err) => errors.push(format!(
            "NetworkManager is required to retract connection {name} but \
             {nmcli} could not run ({err}); provision it with the Edge \
             Ansible opt-in edge_networkmanager=true"
        )),
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Converges NetworkManager to the plan's desired
/// connections (AG-11), against the agent's own record.
///
/// - No desired and no recorded connections: `nmcli` is
///   never invoked — NetworkManager is not a dependency of
///   configurations that do not designate it.
/// - A desired connection bound to the management
///   interface is refused before anything is programmed.
/// - Changed or new connections are (re)created in one
///   `connection add` argv and brought up; unchanged ones
///   are left alone (no bounce).
/// - Recorded connections the plan dropped are taken down
///   and deleted; operator connections are never touched,
///   and a same-named operator connection refuses the
///   apply instead of being adopted.
/// - The record is rewritten (0600) only after every
///   operation succeeded, so a failure leaves the previous
///   record authoritative and the next apply re-converges
///   idempotently.
pub fn converge(
    runner: &mut dyn CommandRunner,
    nmcli: &str,
    state_dir: &Path,
    desired: &[NmConnection],
    management: Option<&str>,
) -> Result<(), String> {
    let record = load_record(state_dir)?;
    if desired.is_empty() && record.connections.is_empty() {
        return Ok(());
    }
    for conn in desired {
        if conn.ifname.is_empty() {
            return Err(format!(
                "NetworkManager connection {} names no interface; refusing",
                conn.name
            ));
        }
        if management == Some(conn.ifname.as_str()) {
            return Err(format!(
                "NetworkManager connection {} is bound to the management \
                 interface {}; refusing to reconfigure the management path",
                conn.name, conn.ifname
            ));
        }
    }
    // Duplicate names in one plan are a translator bug,
    // not a choice to arbitrate.
    for (idx, conn) in desired.iter().enumerate() {
        if desired[..idx].iter().any(|seen| seen.name == conn.name) {
            return Err(format!(
                "NetworkManager connection {} is carried twice in one plan",
                conn.name
            ));
        }
    }

    let mut errors: Vec<String> = Vec::new();
    // Retractions first, like every other section: a
    // dropped connection leaves before its replacement (or
    // a route through it) is judged.
    for recorded in &record.connections {
        if !desired.iter().any(|conn| conn.name == recorded.name) {
            if let Err(err) = delete_connection(runner, nmcli, &recorded.name) {
                errors.push(err);
            }
        }
    }
    for conn in desired {
        let recorded = record
            .connections
            .iter()
            .find(|seen| seen.name == conn.name);
        if recorded == Some(conn) {
            continue;
        }
        let result = (|| -> Result<(), String> {
            if recorded.is_some() {
                // Our own connection, changed: recreate it
                // wholesale so no stale property survives.
                delete_connection(runner, nmcli, &conn.name)?;
            } else if connection_exists(runner, nmcli, &conn.name)? {
                return Err(format!(
                    "a NetworkManager connection named {} already exists but \
                     was not created by reflexion; refusing to adopt or \
                     overwrite an operator connection",
                    conn.name
                ));
            }
            let mut argv: Vec<&str> = vec![
                nmcli,
                "connection",
                "add",
                "type",
                conn.kind.nm_type(),
                "ifname",
                &conn.ifname,
                "con-name",
                &conn.name,
                "autoconnect",
                "yes",
            ];
            for property in &conn.properties {
                argv.push(&property.key);
                argv.push(&property.value);
            }
            run_nmcli(
                runner,
                nmcli,
                &argv,
                &format!("creating NetworkManager connection {}", conn.name),
            )?;
            run_nmcli(
                runner,
                nmcli,
                &[nmcli, "connection", "up", &conn.name],
                &format!("bringing up NetworkManager connection {}", conn.name),
            )?;
            Ok(())
        })();
        if let Err(err) = result {
            errors.push(err);
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    let new_record = NmRecord {
        connections: desired.to_vec(),
    };
    if new_record != record {
        save_record(state_dir, &new_record)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtarget::{CmdOutput, FakeRunner};

    fn wifi() -> NmConnection {
        NmConnection {
            name: connection_name("pci:0000:00:0a.0", NmKind::WifiAp),
            dev_id: "pci:0000:00:0a.0".to_string(),
            ifname: "wlan0".to_string(),
            kind: NmKind::WifiAp,
            properties: vec![
                NmProperty::new("802-11-wireless.mode", "ap"),
                NmProperty::new("802-11-wireless.ssid", "site-lan"),
                NmProperty::secret("802-11-wireless-security.psk", "correct horse"),
                NmProperty::new("ipv4.method", "manual"),
                NmProperty::new("ipv4.addresses", "192.168.9.1/24"),
            ],
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("reflexion-nm-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn no_designation_never_invokes_nmcli() {
        let dir = temp_dir("empty");
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[], None).unwrap();
        assert!(runner.calls.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_brings_up_and_records_0600_then_noops() {
        let dir = temp_dir("create");
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[wifi()], None).unwrap();
        let joined: Vec<String> = runner
            .calls
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        assert!(joined.iter().any(|call| call.contains(
            "connection add type wifi ifname wlan0 con-name reflexion-pci-0000-00-0a-0-wifi"
        )));
        assert!(joined
            .iter()
            .any(|call| call.contains("connection up reflexion-pci-0000-00-0a-0-wifi")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(record_path(&dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Unchanged: no bounce, no nmcli at all.
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[wifi()], None).unwrap();
        assert!(runner.calls.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retracts_only_recorded_connections_idempotently() {
        let dir = temp_dir("retract");
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[wifi()], None).unwrap();
        // Dropped from the plan: down + delete, record emptied.
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[], None).unwrap();
        let joined: Vec<String> = runner
            .calls
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        assert!(joined.iter().any(|call| call.contains("connection down")));
        assert!(joined.iter().any(|call| call.contains("connection delete")));
        // Again: nothing recorded, nothing invoked.
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[], None).unwrap();
        assert!(runner.calls.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_the_management_interface_before_programming() {
        let dir = temp_dir("mgmt");
        let mut runner = FakeRunner::new();
        let err = converge(&mut runner, "nmcli", &dir, &[wifi()], Some("wlan0")).unwrap_err();
        assert!(err.contains("management interface"), "{err}");
        assert!(runner.calls.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_to_adopt_an_operator_connection() {
        let dir = temp_dir("adopt");
        let mut runner = FakeRunner::new().respond(
            "connection show",
            CmdOutput::ok("reflexion-pci-0000-00-0a-0-wifi\noperator-wifi\n"),
        );
        let err = converge(&mut runner, "nmcli", &dir, &[wifi()], None).unwrap_err();
        assert!(err.contains("refusing to adopt"), "{err}");
        assert!(!runner
            .calls
            .iter()
            .any(|(argv, _)| argv.join(" ").contains("connection add")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn changed_secret_recreates_without_leaking_it() {
        let dir = temp_dir("rotate");
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[wifi()], None).unwrap();
        let mut changed = wifi();
        changed.properties[2] = NmProperty::secret("802-11-wireless-security.psk", "new secret");
        let mut runner = FakeRunner::new();
        converge(&mut runner, "nmcli", &dir, &[changed], None).unwrap();
        let joined: Vec<String> = runner
            .calls
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        assert!(joined.iter().any(|call| call.contains("connection delete")));
        assert!(joined.iter().any(|call| call.contains("connection add")));
        // Debug rendering redacts both secrets.
        let debug = format!("{:?}", wifi());
        assert!(!debug.contains("correct horse"), "{debug}");
        assert!(debug.contains("<redacted>"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn absent_nmcli_is_a_named_error_only_when_designated() {
        struct SpawnFail;
        impl CommandRunner for SpawnFail {
            fn run(&mut self, _argv: &[&str], _stdin: Option<&str>) -> Result<CmdOutput, String> {
                Err("cannot run nmcli: No such file or directory".to_string())
            }
        }
        let dir = temp_dir("absent");
        let err = converge(&mut SpawnFail, "nmcli", &dir, &[wifi()], None).unwrap_err();
        assert!(err.contains("edge_networkmanager=true"), "{err}");
        assert!(!err.contains("correct horse"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
