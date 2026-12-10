// SPDX-License-Identifier: AGPL-3.0-or-later
//! The daemon's two configuration files (AG-07): the
//! original fwagent's `-c fwagent_conf.yaml` and
//! `-d debug_conf.yaml`, read by `reflexion-agent daemon`
//! when the flags are given. (Until this patch the flags
//! were accepted and noted, not read.)
//!
//! The original loads both files into its globals
//! (`fwglobals.FwConfiguration` for the agent conf,
//! `load_debug_configuration_from_file` for the debug
//! conf) and silently falls back to compiled-in defaults
//! on any error. This loader takes the opposite stance,
//! because a configuration file an operator explicitly
//! passes must not be silently half-applied:
//!
//! - every setting the original's loaders read is
//!   inventoried below; a setting with a reflexion
//!   equivalent is *applied*;
//! - a setting with no equivalent *fails the load*,
//!   naming the setting and the reason — unless its value
//!   requests exactly the state this agent is already in
//!   (a subsystem that does not exist here being switched
//!   off, certificate verification being left on, …), in
//!   which case it is accepted and reported as a note for
//!   the daemon's startup log;
//! - unknown keys, at any level, fail the load by name —
//!   a typo'd setting must not pass as a no-op;
//! - all failures are collected and reported together.
//!
//! The applied settings are few, because most of the
//! original's knobs tune subsystems this agent does not
//! have (its Pyro RPC service, the WAN monitor's
//! unassigned-interface probing, the FQDN resolver,
//! STUN, PPPoE, autosense, a Python profiler). They are:
//!
//! - `agent.server` — the management server URL (the
//!   daemon's `--server` flag wins when both are given);
//! - `agent.uuid` — the machine-id override
//!   ([`crate::config::AgentConfig::machine_id_override`]);
//! - `agent.message_transmission.delay_between_chunks` —
//!   the pause between the chunk frames of a large
//!   channel response, clamped to the original's
//!   validation range (10–5000 ms, `calc_msg_chunk_interval`);
//! - `daemon.standalone` — start the router side but do
//!   not connect to the management server (the original
//!   skips `connect_to_management` the same way);
//! - `agent.watchdog.connection.enabled` /
//!   `agent.watchdog.connection.router_cfg_window` — the
//!   connection-recovery watchdog (AG-10, see
//!   [`crate::recovery`]): whether it runs, and how
//!   recent a configuration change must be for a lost
//!   connection to be rolled back to the previous
//!   configuration (0 disables the recovery, the
//!   original's user opt-out). The defaults are the
//!   original's: on, 240 seconds;
//! - `agent.requests.ignored` — request verbs the channel
//!   answers `ok: 1` without processing, exactly as the
//!   original's receive loop does (for `sync-device` the
//!   original additionally resets its configuration
//!   signature so the backend does not retry; this agent
//!   keeps no signature — its version record only
//!   advances when a sync actually runs, so there is
//!   nothing to reset).

use serde_json::{Map, Value};
use std::path::Path;
use std::time::Duration;

/// What the daemon does with the two configuration files:
/// the applied settings plus the accepted-as-noted ones.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DaemonSettings {
    /// `agent.server` from the agent conf.
    pub server: Option<String>,
    /// `agent.uuid` from the agent conf.
    pub machine_id: Option<String>,
    /// `agent.message_transmission.delay_between_chunks`,
    /// clamped to 10–5000 ms.
    pub chunk_delay: Option<Duration>,
    /// `daemon.standalone` from the debug conf.
    pub standalone: bool,
    /// `agent.requests.ignored` from the debug conf.
    pub ignored_requests: Vec<String>,
    /// `agent.watchdog.connection` from the agent conf
    /// (AG-10): the connection-recovery watchdog's
    /// settings. The default is the original's
    /// compiled-in one (enabled, 240 s window).
    pub connection_watchdog: crate::recovery::ConnectionWatchdogSettings,
    /// Settings that were present, have no equivalent,
    /// and request the state this agent is already in:
    /// accepted, with no effect. Printed at daemon start.
    pub notes: Vec<String>,
}

/// Loads the agent conf (`-c`) and/or the debug conf
/// (`-d`); either may be absent, never both-called-with
/// a missing file — an explicitly named file that does
/// not exist or does not parse fails the load, as the
/// original's loaders raise for an explicitly passed
/// file.
pub fn load(
    agent_conf: Option<&Path>,
    debug_conf: Option<&Path>,
) -> Result<DaemonSettings, String> {
    let mut walk = Walk {
        settings: DaemonSettings::default(),
        errors: Vec::new(),
    };
    if let Some(path) = agent_conf {
        let root = read_yaml(path)?;
        walk.agent_conf(&path.display().to_string(), &root);
    }
    if let Some(path) = debug_conf {
        let root = read_yaml(path)?;
        walk.debug_conf(&path.display().to_string(), &root);
    }
    if walk.errors.is_empty() {
        Ok(walk.settings)
    } else {
        Err(walk.errors.join("\n"))
    }
}

/// Reads a YAML file into a JSON-shaped value.
fn read_yaml(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("{}: cannot read the file: {err}", path.display()))?;
    let yaml: serde_yaml::Value = serde_yaml::from_str(&text)
        .map_err(|err| format!("{}: invalid YAML: {err}", path.display()))?;
    let json_text = serde_json::to_string(&yaml)
        .map_err(|err| format!("{}: cannot convert the YAML: {err}", path.display()))?;
    serde_json::from_str(&json_text)
        .map_err(|err| format!("{}: cannot convert the YAML: {err}", path.display()))
}

/// The load in progress: settings gathered so far, and
/// every problem found (the load reports them together).
struct Walk {
    settings: DaemonSettings,
    errors: Vec<String>,
}

impl Walk {
    fn reject(&mut self, file: &str, setting: &str, reason: &str) {
        self.errors
            .push(format!("{file}: setting {setting}: {reason}"));
    }

    fn unknown(&mut self, file: &str, setting: &str) {
        self.errors.push(format!(
            "{file}: unknown setting {setting} (not a setting of the original's file)"
        ));
    }

    fn type_error(&mut self, file: &str, setting: &str, expected: &str, value: &Value) {
        self.errors.push(format!(
            "{file}: setting {setting}: expects {expected}, got {}",
            brief(value)
        ));
    }

    fn note(&mut self, file: &str, setting: &str, text: &str) {
        self.settings
            .notes
            .push(format!("{file}: {setting}: {text}"));
    }

    /// The `agent:` section of fwagent_conf.yaml, key by
    /// key as `FwConfiguration` reads it.
    fn agent_conf(&mut self, file: &str, root: &Value) {
        let Some(root) = object(self, file, "", root) else {
            return;
        };
        for (key, value) in root {
            match key.as_str() {
                "agent" => self.agent_conf_agent(file, value),
                "edgeui" => {
                    let Some(edgeui) = object(self, file, "edgeui", value) else {
                        continue;
                    };
                    for (key, value) in edgeui {
                        match key.as_str() {
                            "enabled" => {
                                let _ = self.boolean(file, "edgeui.enabled", value);
                                self.reject(
                                    file,
                                    "edgeui.enabled",
                                    "the local web UI is a separate command and systemd \
                                     unit (`reflexion-agent ui`); the daemon does not manage it",
                                );
                            }
                            _ => self.unknown(file, &format!("edgeui.{key}")),
                        }
                    }
                }
                _ => self.unknown(file, key),
            }
        }
    }

    fn agent_conf_agent(&mut self, file: &str, value: &Value) {
        let Some(agent) = object(self, file, "agent", value) else {
            return;
        };
        for (key, value) in agent {
            match key.as_str() {
                "server" => {
                    if let Some(server) = self.string(file, "agent.server", value) {
                        self.settings.server = Some(server);
                    }
                }
                "uuid" => {
                    if let Some(uuid) = self.string(file, "agent.uuid", value) {
                        self.settings.machine_id = Some(uuid);
                    }
                }
                "token" => self.reject(
                    file,
                    "agent.token",
                    "no token file is read: registration is the separate \
                     `register` command (`--token`), and the issued device \
                     token is kept in the state directory's identity.json",
                ),
                "bypass_certificate" => match self.boolean(file, "agent.bypass_certificate", value)
                {
                    Some(true) => self.reject(
                        file,
                        "agent.bypass_certificate",
                        "no certificate-verification bypass exists; \
                         TLS verification is always on",
                    ),
                    Some(false) => self.note(
                        file,
                        "agent.bypass_certificate",
                        "false — already the behaviour (TLS verification is always on)",
                    ),
                    None => {}
                },
                "debug" => match self.boolean(file, "agent.debug", value) {
                    Some(true) => self.reject(
                        file,
                        "agent.debug",
                        "there is no log-level machinery to raise: the daemon's \
                         logging is unconditional (stderr / the journal)",
                    ),
                    Some(false) => self.note(
                        file,
                        "agent.debug",
                        "false — already the behaviour (logging is unconditional)",
                    ),
                    None => {}
                },
                "daemon_socket" => self.reject(
                    file,
                    "agent.daemon_socket",
                    "the Pyro RPC listen address: this agent has no RPC \
                     service — local control is the state directory",
                ),
                "logical_interface_ip" => self.reject(
                    file,
                    "agent.logical_interface_ip",
                    "the translator has no logical-interface-IP announcement \
                     (the original announces it to OSPF/BGP as a /32 network)",
                ),
                "monitor_wan" => {
                    if let Some(monitor) = object(self, file, "agent.monitor_wan", value) {
                        for key in monitor.keys() {
                            match key.as_str() {
                                "monitor_unassigned_interfaces" | "servers" | "probe_timeout" => {
                                    self.reject(
                                        file,
                                        &format!("agent.monitor_wan.{key}"),
                                        "the quality monitor probes the applied multilink \
                                         links with the original's fixed 1000 ms timeout; \
                                         it has no unassigned-interface probing, \
                                         probe-server list or timeout setting",
                                    )
                                }
                                _ => self.unknown(file, &format!("agent.monitor_wan.{key}")),
                            }
                        }
                    }
                }
                "fqdn_resolver" => {
                    if let Some(resolver) = object(self, file, "agent.fqdn_resolver", value) {
                        for key in resolver.keys() {
                            match key.as_str() {
                                "resolution_interval" => self.reject(
                                    file,
                                    "agent.fqdn_resolver.resolution_interval",
                                    "there is no FQDN resolver subsystem: this agent \
                                     does not resolve FQDN objects",
                                ),
                                _ => self.unknown(file, &format!("agent.fqdn_resolver.{key}")),
                            }
                        }
                    }
                }
                "watchdog" => self.agent_conf_watchdog(file, value),
                "message_transmission" => {
                    if let Some(transmission) =
                        object(self, file, "agent.message_transmission", value)
                    {
                        for (key, value) in transmission {
                            match key.as_str() {
                                "delay_between_chunks" => {
                                    if let Some(ms) = self.integer(
                                        file,
                                        "agent.message_transmission.delay_between_chunks",
                                        value,
                                    ) {
                                        // The original's validation
                                        // (calc_msg_chunk_interval):
                                        // clamp to 10..=5000 ms.
                                        let clamped = ms.clamp(10, 5000);
                                        self.settings.chunk_delay =
                                            Some(Duration::from_millis(clamped as u64));
                                    }
                                }
                                _ => {
                                    self.unknown(file, &format!("agent.message_transmission.{key}"))
                                }
                            }
                        }
                    }
                }
                "vrouter" => {
                    if let Some(vrouter) = object(self, file, "agent.vrouter", value) {
                        for key in vrouter.keys() {
                            match key.as_str() {
                                "api_read_timeout" => self.reject(
                                    file,
                                    "agent.vrouter.api_read_timeout",
                                    "the VPP binary-API client's per-call I/O \
                                     timeout is a fixed 10 s constant with no \
                                     configuration slot",
                                ),
                                _ => self.unknown(file, &format!("agent.vrouter.{key}")),
                            }
                        }
                    }
                }
                _ => self.unknown(file, &format!("agent.{key}")),
            }
        }
    }

    fn agent_conf_watchdog(&mut self, file: &str, value: &Value) {
        let Some(watchdog) = object(self, file, "agent.watchdog", value) else {
            return;
        };
        for (key, value) in watchdog {
            match key.as_str() {
                "deadlock" => {
                    if let Some(deadlock) = object(self, file, "agent.watchdog.deadlock", value) {
                        for (key, value) in deadlock {
                            match key.as_str() {
                                "enabled" => match self.boolean(
                                    file,
                                    "agent.watchdog.deadlock.enabled",
                                    value,
                                ) {
                                    Some(true) => self.reject(
                                        file,
                                        "agent.watchdog.deadlock.enabled",
                                        "there is no deadlock watchdog (the watchdog \
                                         here watches for VPP restarts, ED-13)",
                                    ),
                                    Some(false) => self.note(
                                        file,
                                        "agent.watchdog.deadlock.enabled",
                                        "false — already the behaviour (no deadlock watchdog)",
                                    ),
                                    None => {}
                                },
                                _ => self.unknown(file, &format!("agent.watchdog.deadlock.{key}")),
                            }
                        }
                    }
                }
                "connection" => {
                    if let Some(connection) = object(self, file, "agent.watchdog.connection", value)
                    {
                        // Both settings apply (AG-10): the
                        // watchdog exists now, so `enabled`
                        // in either position and the window
                        // are real settings, not notes or
                        // rejections. The defaults (on,
                        // 240 s) are already in the settings
                        // the walk started from.
                        for (key, value) in connection {
                            match key.as_str() {
                                "enabled" => {
                                    if let Some(enabled) = self.boolean(
                                        file,
                                        "agent.watchdog.connection.enabled",
                                        value,
                                    ) {
                                        self.settings.connection_watchdog.enabled = enabled;
                                    }
                                }
                                "router_cfg_window" => match self.integer(
                                    file,
                                    "agent.watchdog.connection.router_cfg_window",
                                    value,
                                ) {
                                    Some(secs) if secs >= 0 => {
                                        self.settings.connection_watchdog.router_cfg_window =
                                            std::time::Duration::from_secs(secs as u64);
                                    }
                                    Some(_) => self.reject(
                                        file,
                                        "agent.watchdog.connection.router_cfg_window",
                                        "the window is a number of seconds and cannot \
                                         be negative",
                                    ),
                                    None => {}
                                },
                                _ => {
                                    self.unknown(file, &format!("agent.watchdog.connection.{key}"))
                                }
                            }
                        }
                    }
                }
                _ => self.unknown(file, &format!("agent.watchdog.{key}")),
            }
        }
    }

    /// The debug_conf.yaml sections, as
    /// `load_debug_configuration_from_file` deep-updates
    /// them over the defaults.
    fn debug_conf(&mut self, file: &str, root: &Value) {
        let Some(root) = object(self, file, "", root) else {
            return;
        };
        for (key, value) in root {
            match key.as_str() {
                "daemon" => {
                    if let Some(daemon) = object(self, file, "daemon", value) {
                        for (key, value) in daemon {
                            match key.as_str() {
                                "standalone" => {
                                    if let Some(standalone) =
                                        self.boolean(file, "daemon.standalone", value)
                                    {
                                        self.settings.standalone = standalone;
                                    }
                                }
                                _ => self.unknown(file, &format!("daemon.{key}")),
                            }
                        }
                    }
                }
                "agent" => self.debug_conf_agent(file, value),
                "network" => {
                    if let Some(network) = object(self, file, "network", value) {
                        for (key, value) in network {
                            match key.as_str() {
                                "debugger_interface" => {
                                    if let Some(debugger) =
                                        object(self, file, "network.debugger_interface", value)
                                    {
                                        for (key, value) in debugger {
                                            match key.as_str() {
                                                "ethernets" => {
                                                    if let Some(ethernets) = object(
                                                        self,
                                                        file,
                                                        "network.debugger_interface.ethernets",
                                                        value,
                                                    ) {
                                                        if !ethernets.is_empty() {
                                                            self.reject(file,
                                                                "network.debugger_interface.ethernets",
                                                                "there is no debugger-interface \
                                                                 netplan machinery: the daemon \
                                                                 does not manage a debugger \
                                                                 interface (the web UI manages \
                                                                 its own netplan file)");
                                                        }
                                                    }
                                                }
                                                _ => self.unknown(
                                                    file,
                                                    &format!("network.debugger_interface.{key}"),
                                                ),
                                            }
                                        }
                                    }
                                }
                                _ => self.unknown(file, &format!("network.{key}")),
                            }
                        }
                    }
                }
                "profiling" => {
                    if let Some(profiling) = object(self, file, "profiling", value) {
                        let enabled = profiling
                            .get("enabled")
                            .and_then(|value| self.boolean(file, "profiling.enabled", value));
                        for key in profiling.keys() {
                            match key.as_str() {
                                "enabled" | "exec_timeout" | "print_lines" => {}
                                _ => self.unknown(file, &format!("profiling.{key}")),
                            }
                        }
                        if enabled == Some(true) {
                            self.reject(
                                file,
                                "profiling.enabled",
                                "there is no profiler (the original wraps its \
                                 Python daemon in cProfile)",
                            );
                        } else if !profiling.is_empty() {
                            self.note(
                                file,
                                "profiling",
                                "profiling is off — already the behaviour \
                                 (this agent has no profiler)",
                            );
                        }
                    }
                }
                _ => self.unknown(file, key),
            }
        }
    }

    fn debug_conf_agent(&mut self, file: &str, value: &Value) {
        let Some(agent) = object(self, file, "agent", value) else {
            return;
        };
        for (key, value) in agent {
            match key.as_str() {
                "features" => {
                    if let Some(features) = object(self, file, "agent.features", value) {
                        for (feature, value) in features {
                            self.debug_conf_feature(file, feature, value);
                        }
                    }
                }
                "requests" => {
                    if let Some(requests) = object(self, file, "agent.requests", value) {
                        for (key, value) in requests {
                            match key.as_str() {
                                "ignored" => match value.as_array() {
                                    Some(items) => {
                                        for item in items {
                                            match item.as_str() {
                                                Some(verb) => self
                                                    .settings
                                                    .ignored_requests
                                                    .push(verb.to_string()),
                                                None => self.type_error(
                                                    file,
                                                    "agent.requests.ignored",
                                                    "a list of request-verb strings",
                                                    item,
                                                ),
                                            }
                                        }
                                    }
                                    None => self.type_error(
                                        file,
                                        "agent.requests.ignored",
                                        "a list of request-verb strings",
                                        value,
                                    ),
                                },
                                _ => self.unknown(file, &format!("agent.requests.{key}")),
                            }
                        }
                    }
                }
                _ => self.unknown(file, &format!("agent.{key}")),
            }
        }
    }

    fn debug_conf_feature(&mut self, file: &str, feature: &str, value: &Value) {
        let setting = format!("agent.features.{feature}");
        let Some(map) = object(self, file, &setting, value) else {
            return;
        };
        for key in map.keys() {
            if key != "enabled" {
                self.unknown(file, &format!("{setting}.{key}"));
            }
        }
        let enabled = map
            .get("enabled")
            .and_then(|value| self.boolean(file, &format!("{setting}.enabled"), value));
        // Subsystems that do not exist here at all: off is
        // the state this agent is in (accepted, noted); on
        // requests a subsystem that is not here (rejected).
        // The WAN-monitor flag is different: a monitor
        // exists, but it is the multilink quality monitor,
        // driven by the applied policies — the flag has no
        // slot at either value.
        let (absent, reason): (bool, &str) = match feature {
            "stun" => (true, "there is no STUN subsystem"),
            "pppoe" => (true, "there is no PPPoE subsystem"),
            "autosense" => (
                true,
                "there is no autosense subsystem (no fwautosense tool)",
            ),
            "wan_monitor" => (
                false,
                "there is no WAN-monitor feature toggle: the quality \
                 monitor runs when the applied configuration carries a \
                 link-quality policy, not under a feature flag",
            ),
            _ => {
                self.unknown(file, &setting);
                return;
            }
        };
        match (absent, enabled) {
            (true, Some(false)) => self.note(
                file,
                &setting,
                &format!("disabled — already the behaviour ({reason})"),
            ),
            (true, _) => self.reject(file, &format!("{setting}.enabled"), reason),
            (false, _) => self.reject(file, &format!("{setting}.enabled"), reason),
        }
    }

    // -- typed accessors ------------------------------------

    fn string(&mut self, file: &str, setting: &str, value: &Value) -> Option<String> {
        match value.as_str() {
            Some(text) => Some(text.to_string()),
            None => {
                self.type_error(file, setting, "a string", value);
                None
            }
        }
    }

    fn boolean(&mut self, file: &str, setting: &str, value: &Value) -> Option<bool> {
        match value.as_bool() {
            Some(flag) => Some(flag),
            None => {
                self.type_error(file, setting, "a boolean", value);
                None
            }
        }
    }

    fn integer(&mut self, file: &str, setting: &str, value: &Value) -> Option<i64> {
        match value.as_i64() {
            Some(number) => Some(number),
            None => {
                self.type_error(file, setting, "an integer", value);
                None
            }
        }
    }
}

/// Expects a mapping; records a type error and yields
/// `None` otherwise.
fn object<'v>(
    walk: &mut Walk,
    file: &str,
    setting: &str,
    value: &'v Value,
) -> Option<&'v Map<String, Value>> {
    match value.as_object() {
        Some(map) => Some(map),
        None => {
            walk.type_error(
                file,
                if setting.is_empty() {
                    "<root>"
                } else {
                    setting
                },
                "a mapping",
                value,
            );
            None
        }
    }
}

/// A short rendering of a value for type-error messages.
fn brief(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => format!("boolean {flag}"),
        Value::Number(number) => format!("number {number}"),
        Value::String(text) => format!("string {text:?}"),
        Value::Array(_) => "a list".to_string(),
        Value::Object(_) => "a mapping".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn load_from(agent: Option<&str>, debug: Option<&str>) -> Result<DaemonSettings, String> {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            let mut file = std::fs::File::create(&path).unwrap();
            file.write_all(text.as_bytes()).unwrap();
            Box::leak(Box::new(path))
        };
        // The tempdir is leaked along with the paths: the
        // loader only reads during this call, and the test
        // process reaps everything at exit.
        let agent_path: Option<&Path> = agent.map(|text| write("agent.yaml", text).as_path());
        let debug_path: Option<&Path> = debug.map(|text| write("debug.yaml", text).as_path());
        load(agent_path, debug_path)
    }

    /// The shipped fwagent_conf.yaml, verbatim in the
    /// settings it sets (comments dropped).
    const SAMPLE_AGENT_CONF: &str = "\
agent:
  server: https://manage.flexiwan.com:443
  token: /etc/flexiwan/agent/token.txt
  bypass_certificate: false
  monitor_wan:
    monitor_unassigned_interfaces: true
    servers: [1.1.1.1, 8.8.8.8]
    probe_timeout: 1000
  debug: true
  daemon_socket: 127.0.0.1:9090
  watchdog:
    deadlock:
      enabled: true
    connection:
      enabled: true
      router_cfg_window: 240
  fqdn_resolver:
    resolution_interval: 300
  message_transmission:
    delay_between_chunks: 10
  vrouter:
    api_read_timeout: 30
edgeui:
  enabled: true
";

    /// The shipped debug_conf.yaml, verbatim in the
    /// settings it sets (comments dropped).
    const SAMPLE_DEBUG_CONF: &str = "\
daemon:
  standalone: false
agent:
  features:
    stun:
      enabled: true
    wan_monitor:
      enabled: true
    pppoe:
      enabled: true
    autosense:
      enabled: false
  requests:
    ignored: []
network:
  debugger_interface:
    ethernets:
      enp0s10:
        dhcp4: false
        addresses: [192.168.56.171]
profiling:
  enabled: false
  exec_timeout: 30
  print_lines: 10
";

    #[test]
    fn applied_settings_are_read() {
        let settings = load_from(
            Some(
                "agent:\n  server: https://manage.example:3443\n  uuid: 1234-ABCD\n  message_transmission:\n    delay_between_chunks: 250\n",
            ),
            Some("daemon:\n  standalone: true\nagent:\n  requests:\n    ignored: [sync-device, get-device-stats]\n"),
        )
        .unwrap();
        assert_eq!(
            settings.server.as_deref(),
            Some("https://manage.example:3443")
        );
        assert_eq!(settings.machine_id.as_deref(), Some("1234-ABCD"));
        assert_eq!(settings.chunk_delay, Some(Duration::from_millis(250)));
        assert!(settings.standalone);
        assert_eq!(
            settings.ignored_requests,
            ["sync-device", "get-device-stats"]
        );
        assert!(settings.notes.is_empty());
    }

    #[test]
    fn chunk_delay_is_clamped_like_the_original() {
        let settings = load_from(
            Some("agent:\n  message_transmission:\n    delay_between_chunks: 3\n"),
            None,
        )
        .unwrap();
        assert_eq!(settings.chunk_delay, Some(Duration::from_millis(10)));
        let settings = load_from(
            Some("agent:\n  message_transmission:\n    delay_between_chunks: 99999\n"),
            None,
        )
        .unwrap();
        assert_eq!(settings.chunk_delay, Some(Duration::from_millis(5000)));
    }

    #[test]
    fn the_sample_agent_conf_fails_naming_every_unappliable_setting() {
        let err = load_from(Some(SAMPLE_AGENT_CONF), None).unwrap_err();
        for named in [
            "agent.token",
            "agent.debug",
            "agent.daemon_socket",
            "agent.monitor_wan.monitor_unassigned_interfaces",
            "agent.monitor_wan.servers",
            "agent.monitor_wan.probe_timeout",
            "agent.fqdn_resolver.resolution_interval",
            "agent.watchdog.deadlock.enabled",
            "agent.vrouter.api_read_timeout",
            "edgeui.enabled",
        ] {
            assert!(err.contains(named), "error names {named}:\n{err}");
        }
        // bypass_certificate: false requests the state this
        // agent is in, so it is a note, not a failure.
        assert!(!err.contains("bypass_certificate"), "{err}");
        // The connection watchdog exists (AG-10): its
        // section applies, so it must not be named either.
        assert!(!err.contains("agent.watchdog.connection"), "{err}");
    }

    #[test]
    fn the_sample_debug_conf_fails_only_where_it_must() {
        let err = load_from(None, Some(SAMPLE_DEBUG_CONF)).unwrap_err();
        for named in [
            "agent.features.stun.enabled",
            "agent.features.wan_monitor.enabled",
            "agent.features.pppoe.enabled",
            "network.debugger_interface.ethernets",
        ] {
            assert!(err.contains(named), "error names {named}:\n{err}");
        }
        // standalone: false applies, autosense off and
        // profiling off are the state this agent is in,
        // and an empty ignored list applies cleanly.
        for accepted in ["standalone", "autosense", "profiling"] {
            assert!(!err.contains(accepted), "{accepted} must not fail:\n{err}");
        }
    }

    #[test]
    fn status_quo_settings_are_notes_not_errors() {
        let settings = load_from(
            Some(
                "agent:\n  bypass_certificate: false\n  debug: false\n  watchdog:\n    deadlock:\n      enabled: false\n    connection:\n      enabled: false\n      router_cfg_window: 240\n",
            ),
            Some("agent:\n  features:\n    pppoe:\n      enabled: false\nprofiling:\n  enabled: false\n"),
        )
        .unwrap();
        // Five notes: the connection section is not one of
        // them any more — `enabled: false` applies now
        // (AG-10), it does not merely restate the agent's
        // behaviour.
        assert_eq!(settings.notes.len(), 5, "{:?}", settings.notes);
        assert!(!settings.connection_watchdog.enabled);
    }

    #[test]
    fn connection_watchdog_settings_are_applied() {
        // The defaults are the original's: on, 240 s.
        let settings = load_from(None, None).unwrap();
        assert!(settings.connection_watchdog.enabled);
        assert_eq!(
            settings.connection_watchdog.router_cfg_window,
            Duration::from_secs(240)
        );
        let settings = load_from(
            Some(
                "agent:\n  watchdog:\n    connection:\n      enabled: true\n      router_cfg_window: 600\n",
            ),
            None,
        )
        .unwrap();
        assert!(settings.connection_watchdog.enabled);
        assert_eq!(
            settings.connection_watchdog.router_cfg_window,
            Duration::from_secs(600)
        );
        // A zero window is the user's opt-out and applies
        // as zero, not as an error.
        let settings = load_from(
            Some("agent:\n  watchdog:\n    connection:\n      router_cfg_window: 0\n"),
            None,
        )
        .unwrap();
        assert!(settings.connection_watchdog.router_cfg_window.is_zero());
    }

    #[test]
    fn connection_watchdog_window_type_errors_name_the_setting() {
        let err = load_from(
            Some("agent:\n  watchdog:\n    connection:\n      router_cfg_window: soon\n"),
            None,
        )
        .unwrap_err();
        assert!(
            err.contains("agent.watchdog.connection.router_cfg_window"),
            "{err}"
        );
        let err = load_from(
            Some("agent:\n  watchdog:\n    connection:\n      router_cfg_window: -5\n"),
            None,
        )
        .unwrap_err();
        assert!(
            err.contains("agent.watchdog.connection.router_cfg_window"),
            "{err}"
        );
        let err = load_from(
            Some("agent:\n  watchdog:\n    connection:\n      bogus: 1\n"),
            None,
        )
        .unwrap_err();
        assert!(err.contains("agent.watchdog.connection.bogus"), "{err}");
    }

    #[test]
    fn unknown_settings_fail_by_name_at_any_level() {
        let err = load_from(Some("agent:\n  sevr: https://x\n"), None).unwrap_err();
        assert!(err.contains("unknown setting agent.sevr"), "{err}");
        let err = load_from(Some("bogus:\n  x: 1\n"), None).unwrap_err();
        assert!(err.contains("unknown setting bogus"), "{err}");
        let err = load_from(
            None,
            Some("agent:\n  features:\n    lte:\n      enabled: true\n"),
        )
        .unwrap_err();
        assert!(err.contains("agent.features.lte"), "{err}");
    }

    #[test]
    fn type_errors_name_the_setting() {
        let err = load_from(Some("agent:\n  server: 42\n"), None).unwrap_err();
        assert!(err.contains("agent.server"), "{err}");
        assert!(err.contains("expects a string"), "{err}");
        let err = load_from(None, Some("agent:\n  requests:\n    ignored: [1]\n")).unwrap_err();
        assert!(err.contains("agent.requests.ignored"), "{err}");
    }

    #[test]
    fn missing_and_malformed_files_fail() {
        let err = load(Some(Path::new("/nonexistent/fwagent_conf.yaml")), None).unwrap_err();
        assert!(err.contains("cannot read the file"), "{err}");
        let err = load_from(Some("agent: [unclosed\n"), None).unwrap_err();
        assert!(err.contains("invalid YAML"), "{err}");
    }
}
