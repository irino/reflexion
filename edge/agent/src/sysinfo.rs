// SPDX-License-Identifier: AGPL-3.0-or-later
//! Host facts for the local web UI: system-checker evaluation
//! and network-interface inventory.
//!
//! The split is deliberate: probing the machine (reading `/proc`
//! and `/sys`, asking `systemctl` and `ip`) is separated from
//! evaluating what was found, so the evaluation — thresholds,
//! parsers, netplan rendering — is pure and unit-tested, and the
//! probing layer stays a thin shell over the same mechanisms the
//! rest of the agent already uses (`std::process::Command`, as
//! in `fwabf.rs`, plus plain file reads).

use crate::edge::ControlPlane;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Severity of one system-checker line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Pass,
    Warn,
    Fail,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Pass => "PASS",
            Level::Warn => "WARN",
            Level::Fail => "FAIL",
        }
    }

    pub fn css_class(self) -> &'static str {
        match self {
            Level::Pass => "pass",
            Level::Warn => "warn",
            Level::Fail => "fail",
        }
    }
}

/// One evaluated system-checker line.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: String,
    pub level: Level,
    pub detail: String,
    /// The auto-fix [`evaluate`] offers for this line, if any.
    /// Fixes are decided here, from the same facts as the
    /// verdict, so the UI never invents one: the set is the
    /// safe scope recorded for AG-03 (reversible, idempotent,
    /// non-disruptive — no package operations, no network or
    /// NIC changes, nothing reboot-bound).
    pub fix: Option<Fix>,
    /// Why a non-passing line offers no fix even though one
    /// exists in principle (e.g. the hugepages fix is withheld
    /// while the `vpp` service runs). `None` when the line
    /// simply has no fix.
    pub fix_note: Option<String>,
}

/// A checker auto-fix: the whole catalogue, deliberately
/// small. Each variant is reversible and idempotent, and
/// applying it needs root (the UI withholds fixes when it
/// does not run as root).
#[derive(Debug, Clone, PartialEq)]
pub enum Fix {
    /// Raise `vm.nr_hugepages` to `target` at runtime (the
    /// persistent value is the edge playbook's business; this
    /// is the runtime half of the original checker's fix).
    Hugepages { target: u64 },
    /// Start a systemd unit that [`gather_facts`] probes and
    /// that exists but is not active.
    StartService { unit: String },
}

impl Fix {
    /// The confirmation page's one-line summary of what
    /// applying this fix does.
    pub fn describe(&self) -> String {
        match self {
            Fix::Hugepages { target } => format!(
                "This writes {target} to /proc/sys/vm/nr_hugepages, raising the \
                 number of 2 MiB hugepages at runtime. Nothing is installed and \
                 no service is restarted; the value returns to the configured \
                 one on reboot."
            ),
            Fix::StartService { unit } => format!(
                "This runs `systemctl start {unit}`. The unit is not started \
                 at boot by this fix and nothing else is changed."
            ),
        }
    }
}

/// Raw host facts, gathered by the probing functions and consumed
/// by [`evaluate`]. Everything is plain data so tests can build
/// facts directly.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// `ID` from /etc/os-release (e.g. "ubuntu").
    pub os_id: String,
    /// `VERSION_ID` from /etc/os-release (e.g. "26.04").
    pub os_version: String,
    /// `PRETTY_NAME` from /etc/os-release.
    pub os_pretty: String,
    /// Kernel release (`uname -r` equivalent, from /proc/sys/kernel/osrelease).
    pub kernel: String,
    pub cpu_cores: usize,
    pub mem_total_kb: u64,
    /// Root filesystem total / free bytes (`df`).
    pub disk_total_bytes: u64,
    pub disk_free_bytes: u64,
    /// /proc/sys/vm/nr_hugepages.
    pub nr_hugepages: u64,
    /// systemd units of interest: (unit, state) where state is
    /// "active", "inactive", "failed", "not-found", ...
    pub services: Vec<(String, String)>,
    pub nic_count: usize,
    /// Backend probe outcome: None when no probe ran, otherwise
    /// (target, reachable).
    pub backend: Option<(String, bool)>,
    /// Whether the probing process runs as root. Auto-fixes
    /// are only offered when it does (they write to /proc and
    /// drive systemctl).
    pub root: bool,
}

/// The systemd units [`gather_facts`] probes for the checker,
/// and the only units a checker fix may ever start.
pub const CHECKED_SERVICES: [&str; 4] = ["vpp", "frr", "zebra-rs", "reflexion-agent"];

/// The hugepage count the edge playbook configures for VPP,
/// and the checker's pass threshold / fix target.
pub const HUGEPAGES_TARGET: u64 = 1024;

/// The runtime sysctl the hugepages fix writes.
pub const NR_HUGEPAGES_PATH: &str = "/proc/sys/vm/nr_hugepages";

/// Parses /etc/os-release content into (ID, VERSION_ID, PRETTY_NAME).
pub fn parse_os_release(text: &str) -> (String, String, String) {
    let get = |key: &str| -> String {
        for line in text.lines() {
            if let Some(value) = line.strip_prefix(&format!("{key}=")) {
                return value.trim().trim_matches('"').to_string();
            }
        }
        String::new()
    };
    (get("ID"), get("VERSION_ID"), get("PRETTY_NAME"))
}

/// Parses /proc/meminfo for (MemTotal kB, HugePages_Total count).
pub fn parse_meminfo(text: &str) -> (u64, u64) {
    let mut mem_total = 0u64;
    let mut huge_total = 0u64;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match (parts.next(), parts.next()) {
            (Some("MemTotal:"), Some(value)) => mem_total = value.parse().unwrap_or(0),
            (Some("HugePages_Total:"), Some(value)) => huge_total = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    (mem_total, huge_total)
}

/// Parses `df -B1 --output=size,avail <path>` output (header line
/// plus one data line) into (total, free) bytes.
pub fn parse_df(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().nth(1)?;
    let mut parts = line.split_whitespace();
    let total: u64 = parts.next()?.parse().ok()?;
    let free: u64 = parts.next()?.parse().ok()?;
    Some((total, free))
}

/// The effective uid from /proc/self/status content.
pub fn parse_effective_uid(status_text: &str) -> Option<u32> {
    for line in status_text.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            // Uid: <real> <effective> <saved> <fs>
            return rest.split_whitespace().nth(1)?.parse().ok();
        }
    }
    None
}

/// Whether the current process runs as root.
pub fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| parse_effective_uid(&text))
        == Some(0)
}

/// Runs `systemctl is-active <unit>` and normalizes the answer.
/// "not-found" when the unit does not exist (systemctl prints
/// "inactive" with a non-zero exit for missing units on some
/// versions and "not-found" via is-enabled; the pair is checked
/// by the caller through [`service_state`]).
pub fn service_state(unit: &str) -> String {
    match Command::new("systemctl").args(["is-active", unit]).output() {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if text.is_empty() {
                "unknown".to_string()
            } else {
                text
            }
        }
        Err(_) => "unknown".to_string(),
    }
}

/// The first line of a command's stdout, when the command runs
/// and prints anything.
pub fn command_first_line(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().next().map(|line| line.trim().to_string())
}

/// Component versions for `reflexion-agent version` and the
/// dump archive: this agent, the device protocol it speaks, and
/// the data-plane components when installed on the host (`None`
/// = not detected). The original reads a packaged versions file;
/// here the host is asked directly, which cannot go stale.
pub fn component_versions() -> Vec<(String, Option<String>)> {
    let mut versions = vec![
        (
            "reflexion-agent".to_string(),
            Some(env!("CARGO_PKG_VERSION").to_string()),
        ),
        (
            "agent protocol".to_string(),
            Some(crate::PROTOCOL_VERSION.to_string()),
        ),
    ];
    versions.push((
        "vpp".to_string(),
        command_first_line("vppctl", &["version"])
            .map(|line| line.trim_start_matches("vpp ").to_string()),
    ));
    versions.push((
        "frr".to_string(),
        command_first_line("vtysh", &["-c", "show version"]),
    ));
    let os = std::fs::read_to_string("/etc/os-release")
        .map(|text| parse_os_release(&text).2)
        .unwrap_or_default();
    versions.push((
        "os".to_string(),
        if os.is_empty() { None } else { Some(os) },
    ));
    versions
}

/// Whether a systemd unit file exists at all.
pub fn service_exists(unit: &str) -> bool {
    Command::new("systemctl")
        .args(["cat", unit])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Splits a management-server URL into (host, port) for a plain
/// TCP reachability probe. Understands the shapes the agent's
/// `--server` takes: `https://host:port`, `http://host`,
/// `host:port`.
pub fn server_host_port(server: &str) -> Option<(String, u16)> {
    let (scheme, rest) = match server.split_once("://") {
        Some((scheme, rest)) => (scheme, rest),
        None => ("", server),
    };
    let authority = rest.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if let Ok(port) = port.parse::<u16>() {
            return Some((host.trim_matches(['[', ']']).to_string(), port));
        }
    }
    let default = match scheme {
        "http" | "ws" => 80,
        _ => 443,
    };
    Some((authority.trim_matches(['[', ']']).to_string(), default))
}

/// Evaluates gathered facts into system-checker lines. The
/// thresholds are the flexiWAN system requirements the original
/// checker enforces: 2 CPU cores (3 with QoS), 4 GiB RAM minimum
/// (8 GiB recommended), 16 GiB disk, at least two NICs, and the
/// 1024 x 2 MiB hugepages the edge playbook configures for VPP.
pub fn evaluate(facts: &Facts) -> Vec<Check> {
    let mut checks = Vec::new();
    let push = |checks: &mut Vec<Check>,
                name: &str,
                level: Level,
                detail: String,
                fix: Option<Fix>,
                fix_note: Option<String>| {
        checks.push(Check {
            name: name.to_string(),
            level,
            detail,
            fix,
            fix_note,
        });
    };
    // Lines with no fix in the safe scope at all.
    let plain = |checks: &mut Vec<Check>, name: &str, level: Level, detail: String| {
        push(checks, name, level, detail, None, None);
    };
    // Why fixes are withheld wholesale: every fix drives the
    // host (a /proc write or systemctl), which needs root.
    let root_note = |facts: &Facts| -> Option<String> {
        if facts.root {
            None
        } else {
            Some("auto-fix is unavailable: the UI is not running as root".to_string())
        }
    };

    // Operating system: the edge playbook targets Ubuntu LTS.
    let os_level = if facts.os_id == "ubuntu" {
        let major: u32 = facts
            .os_version
            .split('.')
            .next()
            .and_then(|part| part.parse().ok())
            .unwrap_or(0);
        if major >= 22 {
            Level::Pass
        } else {
            Level::Warn
        }
    } else {
        Level::Warn
    };
    // Operating system: no fix in the safe scope (an OS
    // upgrade is none of reversible / non-disruptive).
    plain(
        &mut checks,
        "Operating system",
        os_level,
        if facts.os_pretty.is_empty() {
            "unknown OS".to_string()
        } else {
            format!("{}, kernel {}", facts.os_pretty, facts.kernel)
        },
    );

    // CPU cores: hardware; advice only.
    let (level, want) = match facts.cpu_cores {
        0 => (Level::Fail, "could not be determined"),
        1 => (Level::Fail, "flexiWAN requires at least 2 cores"),
        2 => (Level::Warn, "2 cores; 3 are required when QoS is used"),
        _ => (Level::Pass, ""),
    };
    plain(
        &mut checks,
        "CPU cores",
        level,
        format!("{} core(s) detected. {}", facts.cpu_cores, want),
    );

    // Memory: hardware; advice only.
    let gib = facts.mem_total_kb as f64 / (1024.0 * 1024.0);
    let level = if facts.mem_total_kb == 0 {
        Level::Fail
    } else if gib >= 7.5 {
        Level::Pass
    } else if gib >= 3.5 {
        Level::Warn
    } else {
        Level::Fail
    };
    plain(
        &mut checks,
        "Memory",
        level,
        format!("{gib:.1} GiB total (minimum 4 GiB, recommended 8 GiB)"),
    );

    // Disk (root filesystem): freeing space means deleting
    // data, which the safe scope forbids; advice only.
    let total_gib = facts.disk_total_bytes as f64 / 1e9;
    let free_gib = facts.disk_free_bytes as f64 / 1e9;
    let level = if facts.disk_total_bytes == 0 {
        Level::Fail
    } else if total_gib >= 16.0 && free_gib >= 2.0 {
        Level::Pass
    } else if total_gib >= 16.0 {
        Level::Warn
    } else {
        Level::Fail
    };
    plain(
        &mut checks,
        "Disk",
        level,
        format!("{total_gib:.0} GB total, {free_gib:.1} GB free on / (minimum 16 GB)"),
    );

    // Hugepages: the playbook configures 1024 for the VPP data
    // planes; kernel/cradle planes do not need them, so a shortfall
    // is a warning, not a failure. The runtime half of the
    // original's fix (raise vm.nr_hugepages now) is in the safe
    // scope, with one gate: while the vpp service is running the
    // fix is withheld — a running VPP only takes pages at start,
    // and allocating 2 GiB under it can pressure memory for no
    // benefit until it restarts anyway.
    let level = if facts.nr_hugepages >= HUGEPAGES_TARGET {
        Level::Pass
    } else {
        Level::Warn
    };
    let (fix, fix_note) = if level == Level::Pass {
        (None, None)
    } else if let Some(note) = root_note(facts) {
        (None, Some(note))
    } else if facts
        .services
        .iter()
        .any(|(unit, state)| unit == "vpp" && state == "active")
    {
        (
            None,
            Some(
                "auto-fix is withheld while the vpp service is running: it only \
                 takes hugepages at start, so stop vpp first (or set \
                 vm.nr_hugepages and reboot)"
                    .to_string(),
            ),
        )
    } else {
        (
            Some(Fix::Hugepages {
                target: HUGEPAGES_TARGET,
            }),
            None,
        )
    };
    push(
        &mut checks,
        "Hugepages",
        level,
        format!(
            "vm.nr_hugepages = {} (the edge playbook sets {} for the VPP data planes)",
            facts.nr_hugepages, HUGEPAGES_TARGET
        ),
        fix,
        fix_note,
    );

    // Services: starting a unit the deployment itself owns is
    // in the safe scope, for the states a start can change
    // (inactive / failed). Transitional states get a note, not
    // a button.
    for (unit, state) in &facts.services {
        let level = if state == "active" {
            Level::Pass
        } else {
            Level::Warn
        };
        let (fix, fix_note) = if level == Level::Pass {
            (None, None)
        } else if let Some(note) = root_note(facts) {
            (None, Some(note))
        } else if state == "inactive" || state == "failed" {
            (Some(Fix::StartService { unit: unit.clone() }), None)
        } else {
            (
                None,
                Some(format!(
                    "no start is offered while the unit is {state}; let it settle first"
                )),
            )
        };
        push(
            &mut checks,
            &format!("Service {unit}"),
            level,
            format!("systemctl reports {state}"),
            fix,
            fix_note,
        );
    }

    // Network interfaces: hardware; advice only.
    let level = if facts.nic_count >= 2 {
        Level::Pass
    } else {
        Level::Fail
    };
    plain(
        &mut checks,
        "Network interfaces",
        level,
        format!(
            "{} interface(s) found (at least 2 are required: WAN and LAN)",
            facts.nic_count
        ),
    );

    // Backend reachability (only when a probe ran): the fix
    // would be network configuration or a server-side change,
    // both outside the safe scope; advice only.
    if let Some((target, reachable)) = &facts.backend {
        let (level, detail) = if *reachable {
            (Level::Pass, format!("{target} accepts TCP connections"))
        } else {
            (
                Level::Warn,
                format!("{target} did not answer a TCP connection"),
            )
        };
        plain(&mut checks, "Management backend", level, detail);
    }

    checks
}

/// Gathers the host facts (probing layer; the only impure part
/// besides the TCP probe, which the caller runs).
pub fn gather_facts(interfaces: &[InterfaceInfo]) -> Facts {
    let mut facts = Facts::default();
    if let Ok(text) = std::fs::read_to_string("/etc/os-release") {
        let (id, version, pretty) = parse_os_release(&text);
        facts.os_id = id;
        facts.os_version = version;
        facts.os_pretty = pretty;
    }
    if let Ok(text) = std::fs::read_to_string("/proc/sys/kernel/osrelease") {
        facts.kernel = text.trim().to_string();
    }
    facts.cpu_cores = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(0);
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        let (mem_total, _huge) = parse_meminfo(&text);
        facts.mem_total_kb = mem_total;
    }
    if let Ok(output) = Command::new("df")
        .args(["-B1", "--output=size,avail", "/"])
        .output()
    {
        if let Some((total, free)) = parse_df(&String::from_utf8_lossy(&output.stdout)) {
            facts.disk_total_bytes = total;
            facts.disk_free_bytes = free;
        }
    }
    facts.nr_hugepages = read_nr_hugepages(Path::new(NR_HUGEPAGES_PATH)).unwrap_or(0);
    for unit in CHECKED_SERVICES {
        if service_exists(unit) {
            facts.services.push((unit.to_string(), service_state(unit)));
        }
    }
    facts.nic_count = interfaces.iter().filter(|iface| iface.name != "lo").count();
    facts.root = is_root();
    facts
}

/// Reads a `nr_hugepages`-style proc file. The path is a
/// parameter so tests can point it at a temp file.
pub fn read_nr_hugepages(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse().ok())
}

/// Writes `target` to a `nr_hugepages`-style proc file (the
/// filesystem half of the hugepages fix; a temp file in tests,
/// [`NR_HUGEPAGES_PATH`] in production).
pub fn write_nr_hugepages(path: &Path, target: u64) -> Result<(), String> {
    std::fs::write(path, format!("{target}\n"))
        .map_err(|err| format!("cannot write {} to {}: {err}", target, path.display()))
}

/// Starts a systemd unit with systemctl. Only units the
/// checker itself probes may be started — the name reaches a
/// subprocess argument, so anything else is refused before
/// systemctl runs.
pub fn start_service(unit: &str) -> Result<String, String> {
    if !CHECKED_SERVICES.contains(&unit) {
        return Err(format!("{unit} is not a unit the checker probes"));
    }
    match Command::new("systemctl").args(["start", unit]).output() {
        Ok(output) if output.status.success() => Ok(format!("{unit} started")),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                Err(format!("systemctl start {unit} failed ({})", output.status))
            } else {
                Err(format!("systemctl start {unit} failed: {stderr}"))
            }
        }
        Err(err) => Err(format!("cannot run systemctl: {err}")),
    }
}

/// Applies one fix [`evaluate`] offered. Returns a summary of
/// what actually happened — for hugepages that is the value
/// the kernel granted, read back after the write (it may be
/// less than requested when memory is fragmented).
pub fn apply_fix(fix: &Fix) -> Result<String, String> {
    match fix {
        Fix::Hugepages { target } => {
            let path = Path::new(NR_HUGEPAGES_PATH);
            write_nr_hugepages(path, *target)?;
            match read_nr_hugepages(path) {
                Some(actual) if actual >= *target => Ok(format!("vm.nr_hugepages is now {actual}")),
                Some(actual) => Ok(format!(
                    "vm.nr_hugepages raised to {actual} of the requested {target} \
                     (the kernel grants only what it can allocate)"
                )),
                None => Ok(format!("vm.nr_hugepages set to {target}")),
            }
        }
        Fix::StartService { unit } => start_service(unit),
    }
}

// ----------------------------------------------------------------
// Interface inventory

/// One host network interface, as shown on the Interfaces page.
#[derive(Debug, Clone, PartialEq)]
pub struct InterfaceInfo {
    pub name: String,
    pub mac: String,
    pub mtu: u32,
    /// "up" / "down" / "unknown" (operstate).
    pub operstate: String,
    /// Carrier when readable (absent on some virtual devices).
    pub carrier: Option<bool>,
    /// Driver name from /sys when the device has one.
    pub driver: Option<String>,
    /// CIDR addresses, IPv4 and IPv6 ("192.168.1.1/24").
    pub addresses: Vec<String>,
    /// The backend-facing device id derived from the
    /// canonical sysfs path (`pci:…`, `usb:…` or
    /// `vlan.<tag>.pci:…`), when the interface has one.
    /// Virtual interfaces have none; the original agent
    /// skips those at registration time.
    pub dev_id: Option<String>,
}

/// Derives the backend-facing device id from an interface's
/// canonical sysfs path. Components are scanned
/// right-to-left (nearest the device first): a USB
/// configuration component (`<port>:<config>.<interface>`,
/// preceded by its port component and a `usb<N>` bus
/// component) yields `usb:usb<N>/<port>/<port>:<c>.<i>`, and
/// a PCI address component (`DDDD:BB:SS.F`) yields
/// `pci:DDDD:BB:SS.FF` — lowercased, with the function
/// zero-padded to two hex digits, as the backend's
/// validation requires (`0000:00:08.0` becomes
/// `pci:0000:00:08.00`). Anything else (virtual devices,
/// bridges, bonds) yields `None`.
pub fn dev_id_from_sysfs_path(path: &Path, _name: &str) -> Option<String> {
    let components: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    for (index, component) in components.iter().enumerate().rev() {
        if let Some(dev_id) = parse_pci_component(component) {
            return Some(dev_id);
        }
        if let Some((port, config)) = component.split_once(':') {
            // USB configuration component: its port must be
            // the preceding component, with a usb<N> bus
            // component somewhere before it.
            if index >= 2
                && components[index - 1] == port
                && is_usb_port(port)
                && is_usb_config(config)
            {
                if let Some(bus) = components[..index - 1]
                    .iter()
                    .rev()
                    .find(|part| is_usb_bus(part))
                {
                    return Some(format!("usb:{bus}/{port}/{component}"));
                }
            }
        }
    }
    None
}

/// Parses one sysfs path component as a PCI address
/// (`DDDD:BB:SS.F`, hex) and formats it as a `pci:` devId.
fn parse_pci_component(component: &str) -> Option<String> {
    let (address, function) = component.split_once('.')?;
    let mut fields = address.split(':');
    let (domain, bus, slot) = (fields.next()?, fields.next()?, fields.next()?);
    if fields.next().is_some()
        || domain.len() != 4
        || bus.len() != 2
        || slot.len() != 2
        || function.is_empty()
        || function.len() > 2
        || ![domain, bus, slot, function]
            .iter()
            .all(|field| field.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return None;
    }
    let function = u8::from_str_radix(function, 16).ok()?;
    Some(format!(
        "pci:{}:{}:{}.{:02x}",
        domain.to_lowercase(),
        bus.to_lowercase(),
        slot.to_lowercase(),
        function
    ))
}

/// Whether a component names a USB bus (`usb<N>`).
fn is_usb_bus(component: &str) -> bool {
    component
        .strip_prefix("usb")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

/// Whether a component is a USB port path (`<a>-<b>`,
/// plain digits on both sides).
fn is_usb_port(component: &str) -> bool {
    component.split_once('-').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.is_empty()
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
    })
}

/// Whether the part after a USB port's `:` is a
/// configuration/interface pair (`<c>.<i>`, digits).
fn is_usb_config(component: &str) -> bool {
    component.split_once('.').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.is_empty()
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
    })
}

/// Parses `ip -json addr` output into (name, CIDR addresses).
pub fn parse_ip_addr_json(value: &Value) -> Vec<(String, Vec<String>)> {
    let mut result = Vec::new();
    let Some(items) = value.as_array() else {
        return result;
    };
    for item in items {
        let Some(name) = item.get("ifname").and_then(Value::as_str) else {
            continue;
        };
        let mut addresses = Vec::new();
        if let Some(infos) = item.get("addr_info").and_then(Value::as_array) {
            for info in infos {
                if let (Some(local), Some(prefix)) = (
                    info.get("local").and_then(Value::as_str),
                    info.get("prefixlen").and_then(Value::as_u64),
                ) {
                    addresses.push(format!("{local}/{prefix}"));
                }
            }
        }
        result.push((name.to_string(), addresses));
    }
    result
}

/// Enumerates interfaces: link data from `sys_net` (normally
/// /sys/class/net), addresses merged in from `ip -json addr`
/// output when available. Sorted by name.
pub fn gather_interfaces(sys_net: &Path, ip_json: Option<&Value>) -> Vec<InterfaceInfo> {
    let addresses: BTreeMap<String, Vec<String>> = ip_json
        .map(parse_ip_addr_json)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let mut names: Vec<String> = std::fs::read_dir(sys_net)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut interfaces: Vec<InterfaceInfo> = names
        .iter()
        .map(|name| {
            let dir = sys_net.join(name);
            let read = |file: &str| {
                std::fs::read_to_string(dir.join(file))
                    .map(|text| text.trim().to_string())
                    .unwrap_or_default()
            };
            let driver = std::fs::read_link(dir.join("device/driver"))
                .ok()
                .and_then(|target| {
                    target
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                });
            let dev_id = std::fs::canonicalize(&dir)
                .ok()
                .and_then(|path| dev_id_from_sysfs_path(&path, name));
            InterfaceInfo {
                name: name.clone(),
                mac: read("address"),
                mtu: read("mtu").parse().unwrap_or(0),
                operstate: read("operstate"),
                carrier: match read("carrier").as_str() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                },
                driver,
                addresses: addresses.get(name).cloned().unwrap_or_default(),
                dev_id,
            }
        })
        .collect();
    // VLAN overlay: a `<parent>.<tag>` name whose parent is
    // another enumerated interface takes the parent's devId
    // in `vlan.<tag>.<parent devId>` form. Only a PCI parent
    // qualifies (the backend's VLAN form embeds a PCI tail);
    // a VLAN over a USB parent has no valid form and is left
    // with no devId.
    let parents: BTreeMap<String, Option<String>> = interfaces
        .iter()
        .map(|iface| (iface.name.clone(), iface.dev_id.clone()))
        .collect();
    for iface in &mut interfaces {
        let Some((parent, tag)) = iface.name.rsplit_once('.') else {
            continue;
        };
        let Ok(tag) = tag.parse::<u32>() else {
            continue;
        };
        if !(1..=4094).contains(&tag) {
            continue;
        }
        if let Some(parent_dev_id) = parents.get(parent) {
            iface.dev_id = match parent_dev_id {
                Some(dev_id) if dev_id.starts_with("pci:") => Some(format!("vlan.{tag}.{dev_id}")),
                _ => None,
            };
        }
    }
    interfaces
}

/// The journal units the Troubleshoot page may show. A closed
/// whitelist: the unit name reaches a subprocess argument, so
/// nothing outside this list is ever passed to journalctl.
pub const JOURNAL_UNITS: [&str; 2] = ["reflexion-agent", "reflexion-agent-ui"];

/// The line counts the Troubleshoot page offers.
pub const JOURNAL_LINE_COUNTS: [u32; 3] = [100, 200, 500];

/// Runs `journalctl -u <unit> -n <lines> --no-pager` and returns
/// its output. Units outside [`JOURNAL_UNITS`] are refused
/// before any subprocess runs. A journalctl failure (no systemd,
/// no journal for the unit) is an `Err` carrying what journalctl
/// said, so the page can show it instead of a blank log.
pub fn journal(unit: &str, lines: u32) -> Result<String, String> {
    if !JOURNAL_UNITS.contains(&unit) {
        return Err(format!("unknown journal unit: {unit}"));
    }
    let lines = if JOURNAL_LINE_COUNTS.contains(&lines) {
        lines
    } else {
        JOURNAL_LINE_COUNTS[0]
    };
    match Command::new("journalctl")
        .args(["-u", unit, "-n", &lines.to_string(), "--no-pager"])
        .output()
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            if output.status.success() {
                Ok(stdout)
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if !stdout.trim().is_empty() {
                    Ok(stdout)
                } else if stderr.is_empty() {
                    Err(format!("journalctl for {unit} produced no output"))
                } else {
                    Err(stderr)
                }
            }
        }
        Err(err) => Err(format!("cannot run journalctl: {err}")),
    }
}

/// Keeps only the lines of `text` containing `filter` (a plain
/// substring match). An empty filter keeps everything.
pub fn filter_log_lines(text: &str, filter: &str) -> String {
    if filter.is_empty() {
        return text.to_string();
    }
    text.lines()
        .filter(|line| line.contains(filter))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs `ip -json addr` and parses its output. None when iproute2
/// is unavailable (the inventory then shows link data only).
pub fn ip_addr_json() -> Option<Value> {
    let output = Command::new("ip").args(["-json", "addr"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

// ----------------------------------------------------------------
// Live-read collectors (AG-09)
//
// The collectors behind the channel's runtime-read verbs
// (`get-device-os-routes`, `get-device-logs`, `get-bgp-status`).
// The channel handler is synchronous and the backend waits at
// most ~10 s for an answer, so every collector is a single
// bounded subprocess call — no retries, no sleeps. Each follows
// the split used above: a pure parser over captured output plus
// a thin `Command` runner, and any failure degrades to the
// empty shape rather than an error.

/// Passes `ip -json route show` output through as the route
/// entries themselves. The backend renders the entries as-is,
/// so no field is interpreted here; a non-array yields nothing.
pub fn parse_ip_route_json(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

/// Runs one `ip -json route show` family query. None when
/// iproute2 is unavailable or the query fails.
fn ip_route_json(ipv6: bool) -> Option<Value> {
    let mut args = vec!["-json"];
    if ipv6 {
        args.push("-6");
    }
    args.extend(["route", "show"]);
    let output = Command::new("ip").args(&args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

/// The host's OS routes: the IPv4 and IPv6 `ip route` tables
/// concatenated. A family that cannot be read contributes
/// nothing, so a host without iproute2 answers `[]`.
pub fn os_routes() -> Vec<Value> {
    let mut routes = Vec::new();
    for ipv6 in [false, true] {
        if let Some(value) = ip_route_json(ipv6) {
            routes.extend(parse_ip_route_json(&value));
        }
    }
    routes
}

/// Where one `get-device-logs` filter reads from. The variants
/// are the whole whitelist: a unit name reaches a journalctl
/// argument only as one of the literals [`log_source_for_filter`]
/// returns, never as caller-supplied text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSource {
    /// `journalctl -u <unit>` for one of the device's services.
    JournalUnit(&'static str),
    /// `journalctl` with no unit filter (the whole journal).
    JournalAll,
}

/// Maps a `get-device-logs` filter to its log source. Filters
/// with no collector on this agent (`dhcp`, `hostapd`,
/// `application_ids`, `application`, anything else) return
/// `None`; the caller answers those with an error so the
/// backend emits its filter-specific failure instead of a
/// fake empty success.
pub fn log_source_for_filter(filter: &str) -> Option<LogSource> {
    match filter {
        "fwagent" => Some(LogSource::JournalUnit("reflexion-agent")),
        "agentui" => Some(LogSource::JournalUnit("reflexion-agent-ui")),
        "vpp" => Some(LogSource::JournalUnit("vpp")),
        "ospf" => Some(LogSource::JournalUnit("frr")),
        "syslog" | "all" => Some(LogSource::JournalAll),
        _ => None,
    }
}

/// The default `get-device-logs` line count.
pub const LOG_LINES_DEFAULT: u32 = 100;

/// The most lines one `get-device-logs` answer carries.
pub const LOG_LINES_MAX: u32 = 500;

/// Parses the `lines` parameter of `get-device-logs`. The
/// backend sends it as a *string* (the raw `limit` query
/// parameter); an absent or unparsable value falls back to
/// [`LOG_LINES_DEFAULT`] and any count is clamped to
/// [`LOG_LINES_MAX`], keeping the journal read bounded.
pub fn parse_log_lines(param: Option<&Value>) -> u32 {
    let parsed = param.and_then(|value| match value {
        Value::String(text) => text.trim().parse::<u32>().ok(),
        Value::Number(number) => number.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    });
    parsed.unwrap_or(LOG_LINES_DEFAULT).min(LOG_LINES_MAX)
}

/// Runs `journalctl -n <lines> --no-pager` for `source` and
/// returns its lines. Any failure (no systemd, no journal)
/// yields no lines: a log read that cannot run is an empty
/// log, not a channel error.
fn journal_lines(source: LogSource, lines: u32) -> Vec<String> {
    let mut command = Command::new("journalctl");
    command.args(["-n", &lines.to_string(), "--no-pager"]);
    if let LogSource::JournalUnit(unit) = source {
        command.args(["-u", unit]);
    }
    match command.output() {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// The device log lines for one `get-device-logs` request:
/// `Some(lines)` for a whitelisted filter, `None` for a
/// filter this agent has no collector for.
pub fn device_logs(filter: &str, lines_param: Option<&Value>) -> Option<Vec<String>> {
    let source = log_source_for_filter(filter)?;
    Some(journal_lines(source, parse_log_lines(lines_param)))
}

/// Parses `vtysh -c "show bgp summary json"` output. The
/// parsed object passes through untouched (the backend reads
/// the FRR shape directly); malformed output or a non-object
/// yields the empty object.
pub fn parse_bgp_summary_json(text: &str) -> Value {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// The BGP status for the engine's control plane. The FRR
/// plane is read from vtysh; a missing or failing vtysh (or
/// malformed output) yields `{}`. The zebra-rs plane has no
/// verified show-bgp surface in this repository, so it answers
/// `{}` rather than fabricating one (AG-09).
pub fn bgp_status(plane: ControlPlane) -> Value {
    match plane {
        ControlPlane::Frr => {
            match Command::new("vtysh")
                .args(["-c", "show bgp summary json"])
                .output()
            {
                Ok(output) if output.status.success() => {
                    parse_bgp_summary_json(&String::from_utf8_lossy(&output.stdout))
                }
                _ => json!({}),
            }
        }
        ControlPlane::ZebraRs => json!({}),
    }
}

// ----------------------------------------------------------------
// Netplan editing (Interfaces page)
//
// The edge playbook deliberately does not manage the host's
// netplan configuration; Ubuntu's installer owns
// /etc/netplan/*.yaml. The UI therefore writes its own file,
// 60-reflexion-ui.yaml, holding only the interfaces an admin set
// through the Interfaces page. The edit set is kept as JSON in
// the agent state directory so the file can be re-rendered
// wholesale on every change; before each write the previous file
// is copied to a timestamped backup, and `netplan generate` must
// accept the result before `netplan apply` runs.

/// One interface's static configuration, as edited in the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterfaceEdit {
    /// IPv4 CIDR, e.g. "192.168.1.1/24".
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dns: Vec<String>,
}

/// The full UI-managed edit set, keyed by interface name.
pub type InterfaceEdits = BTreeMap<String, InterfaceEdit>;

/// Validates one edit form submission. All inputs come from the
/// admin's browser; nothing is trusted.
pub fn validate_edit(
    interface: &str,
    address: &str,
    gateway: &str,
    dns: &str,
) -> Result<InterfaceEdit, String> {
    if interface.is_empty()
        || !interface
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!("invalid interface name: {interface:?}"));
    }
    let (addr, prefix) = address.split_once('/').ok_or_else(|| {
        format!("address must be in CIDR form (e.g. 192.168.1.1/24): {address:?}")
    })?;
    let addr: Ipv4Addr = addr
        .trim()
        .parse()
        .map_err(|_| format!("invalid IPv4 address: {addr:?}"))?;
    let prefix: u8 = prefix
        .trim()
        .parse()
        .map_err(|_| format!("invalid prefix length: {prefix:?}"))?;
    if prefix > 32 {
        return Err(format!("prefix length out of range: {prefix}"));
    }
    let gateway = if gateway.trim().is_empty() {
        None
    } else {
        let parsed: Ipv4Addr = gateway
            .trim()
            .parse()
            .map_err(|_| format!("invalid gateway address: {gateway:?}"))?;
        Some(parsed.to_string())
    };
    let mut servers = Vec::new();
    for part in dns.split([',', ' ', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let parsed: Ipv4Addr = part
            .parse()
            .map_err(|_| format!("invalid DNS server address: {part:?}"))?;
        servers.push(parsed.to_string());
    }
    Ok(InterfaceEdit {
        address: format!("{addr}/{prefix}"),
        gateway,
        dns: servers,
    })
}

/// Renders the UI-managed netplan file from the edit set.
pub fn render_netplan(edits: &InterfaceEdits) -> String {
    let mut out = String::from(
        "# Managed by reflexion-agent ui (Interfaces page). Manual edits\n\
         # are overwritten on the next change made through the UI.\n\
         network:\n  version: 2\n  ethernets:\n",
    );
    for (name, edit) in edits {
        out.push_str(&format!(
            "    {name}:\n      dhcp4: false\n      addresses:\n        - {}\n",
            edit.address
        ));
        if let Some(gateway) = &edit.gateway {
            out.push_str(&format!(
                "      routes:\n        - to: default\n          via: {gateway}\n"
            ));
        }
        if !edit.dns.is_empty() {
            out.push_str("      nameservers:\n        addresses:\n");
            for server in &edit.dns {
                out.push_str(&format!("          - {server}\n"));
            }
        }
    }
    out
}

/// Loads the persisted edit set (empty when absent or unreadable).
pub fn load_edits(state_dir: &Path) -> InterfaceEdits {
    std::fs::read_to_string(state_dir.join("ui-interfaces.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Persists the edit set next to the other agent state.
pub fn store_edits(state_dir: &Path, edits: &InterfaceEdits) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    std::fs::write(
        state_dir.join("ui-interfaces.json"),
        serde_json::to_string_pretty(edits)?,
    )
}

/// Applies an edit set to the host: writes `netplan_file`
/// (backing the previous content up to `<file>.bak-<unix secs>`),
/// validates with `netplan generate`, and runs `netplan apply`.
/// On a validation failure the backup is restored. Returns a
/// human-readable summary of what happened.
pub fn apply_netplan(
    netplan_dir: &Path,
    netplan_file: &Path,
    edits: &InterfaceEdits,
) -> Result<String, String> {
    std::fs::create_dir_all(netplan_dir)
        .map_err(|err| format!("cannot create {}: {err}", netplan_dir.display()))?;
    if edits.is_empty() {
        // No UI-managed interfaces left: remove the file (with a
        // backup) and re-apply, returning the host to the
        // installer's configuration alone.
        if netplan_file.exists() {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup = netplan_dir.join(format!("60-reflexion-ui.yaml.bak-{secs}"));
            std::fs::copy(netplan_file, &backup)
                .map_err(|err| format!("cannot back up {}: {err}", netplan_file.display()))?;
            std::fs::remove_file(netplan_file)
                .map_err(|err| format!("cannot remove {}: {err}", netplan_file.display()))?;
            match Command::new("netplan").args(["apply"]).output() {
                Ok(output) if output.status.success() => {}
                Ok(output) => {
                    let _ = std::fs::copy(&backup, netplan_file);
                    return Err(format!(
                        "`netplan apply` failed ({}); the previous configuration was restored",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                }
                Err(err) => {
                    let _ = std::fs::copy(&backup, netplan_file);
                    return Err(format!("cannot run netplan: {err}"));
                }
            }
            return Ok(format!(
                "removed {} (backed up to {}) and applied the remaining netplan configuration",
                netplan_file.display(),
                backup.display()
            ));
        }
        return Ok("no UI-managed interfaces; nothing to apply".to_string());
    }
    let rendered = render_netplan(edits);
    let backup = if netplan_file.exists() {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup = netplan_dir.join(format!("60-reflexion-ui.yaml.bak-{secs}"));
        std::fs::copy(netplan_file, &backup)
            .map_err(|err| format!("cannot back up {}: {err}", netplan_file.display()))?;
        Some(backup)
    } else {
        None
    };
    let restore = |backup: &Option<PathBuf>| {
        if let Some(backup) = backup {
            let _ = std::fs::copy(backup, netplan_file);
        } else {
            let _ = std::fs::remove_file(netplan_file);
        }
    };
    std::fs::write(netplan_file, &rendered)
        .map_err(|err| format!("cannot write {}: {err}", netplan_file.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(netplan_file, std::fs::Permissions::from_mode(0o600));
    }
    for args in [["generate"], ["apply"]] {
        match Command::new("netplan").args(args).output() {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                restore(&backup);
                return Err(format!(
                    "`netplan {}` failed ({stderr}); the previous configuration was restored",
                    args[0]
                ));
            }
            Err(err) => {
                restore(&backup);
                return Err(format!("cannot run netplan: {err}"));
            }
        }
    }
    Ok(format!(
        "wrote {} and applied it with netplan{}",
        netplan_file.display(),
        match &backup {
            Some(path) => format!(" (previous file backed up to {})", path.display()),
            None => String::new(),
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_parsing() {
        let text = "PRETTY_NAME=\"Ubuntu 26.04 LTS\"\nID=ubuntu\nVERSION_ID=\"26.04\"\n";
        let (id, version, pretty) = parse_os_release(text);
        assert_eq!(id, "ubuntu");
        assert_eq!(version, "26.04");
        assert_eq!(pretty, "Ubuntu 26.04 LTS");
    }

    #[test]
    fn meminfo_parsing() {
        let text =
            "MemTotal:        8167848 kB\nMemFree:         1000000 kB\nHugePages_Total:    1024\n";
        assert_eq!(parse_meminfo(text), (8167848, 1024));
    }

    #[test]
    fn df_parsing() {
        let text = " 1B-blocks   Avail\n  50000000000  20000000000\n";
        assert_eq!(parse_df(text), Some((50_000_000_000, 20_000_000_000)));
        assert_eq!(parse_df("garbage"), None);
    }

    #[test]
    fn effective_uid_parsing() {
        let text = "Name:\tbash\nUid:\t1000\t0\t0\t0\n";
        assert_eq!(parse_effective_uid(text), Some(0));
        assert_eq!(parse_effective_uid("nothing here"), None);
    }

    #[test]
    fn server_host_port_parsing() {
        assert_eq!(
            server_host_port("https://manage.example:3443"),
            Some(("manage.example".to_string(), 3443))
        );
        assert_eq!(
            server_host_port("https://manage.example"),
            Some(("manage.example".to_string(), 443))
        );
        assert_eq!(
            server_host_port("http://127.0.0.1:8080/base"),
            Some(("127.0.0.1".to_string(), 8080))
        );
        assert_eq!(
            server_host_port("manage:3443"),
            Some(("manage".to_string(), 3443))
        );
        assert_eq!(server_host_port(""), None);
    }

    fn healthy_facts() -> Facts {
        Facts {
            os_id: "ubuntu".to_string(),
            os_version: "26.04".to_string(),
            os_pretty: "Ubuntu 26.04 LTS".to_string(),
            kernel: "7.0.0".to_string(),
            cpu_cores: 4,
            mem_total_kb: 8 * 1024 * 1024,
            disk_total_bytes: 50_000_000_000,
            disk_free_bytes: 20_000_000_000,
            nr_hugepages: 1024,
            services: vec![("vpp".to_string(), "active".to_string())],
            nic_count: 3,
            backend: Some(("manage:3443".to_string(), true)),
            root: true,
        }
    }

    fn find_check<'a>(checks: &'a [Check], name: &str) -> &'a Check {
        checks.iter().find(|check| check.name == name).unwrap()
    }

    #[test]
    fn evaluate_offers_the_safe_fixes() {
        let mut facts = healthy_facts();
        facts.nr_hugepages = 0;
        facts.services = vec![
            ("frr".to_string(), "inactive".to_string()),
            ("zebra-rs".to_string(), "failed".to_string()),
        ];
        let checks = evaluate(&facts);
        // Hugepages: vpp is not running (not even probed), so
        // the runtime raise is offered.
        let hugepages = find_check(&checks, "Hugepages");
        assert_eq!(
            hugepages.fix,
            Some(Fix::Hugepages {
                target: HUGEPAGES_TARGET
            })
        );
        assert_eq!(hugepages.fix_note, None);
        // Stopped and failed units are offered a start.
        for name in ["Service frr", "Service zebra-rs"] {
            let check = find_check(&checks, name);
            assert!(
                matches!(check.fix, Some(Fix::StartService { .. })),
                "{name}: {:?}",
                check.fix
            );
            assert_eq!(check.fix_note, None);
        }
        // Hardware / external lines never offer a fix.
        for name in [
            "Operating system",
            "CPU cores",
            "Memory",
            "Disk",
            "Network interfaces",
            "Management backend",
        ] {
            let check = find_check(&checks, name);
            assert_eq!(check.fix, None, "{name}");
            assert_eq!(check.fix_note, None, "{name}");
        }
    }

    #[test]
    fn evaluate_hugepages_fix_withheld_while_vpp_runs() {
        let mut facts = healthy_facts();
        facts.nr_hugepages = 0;
        // healthy_facts has vpp active.
        let checks = evaluate(&facts);
        let hugepages = find_check(&checks, "Hugepages");
        assert_eq!(hugepages.fix, None);
        let note = hugepages.fix_note.as_deref().unwrap();
        assert!(note.contains("vpp"), "{note}");
        // With vpp stopped the same shortfall is fixable.
        facts.services = vec![("vpp".to_string(), "inactive".to_string())];
        let checks = evaluate(&facts);
        assert_eq!(
            find_check(&checks, "Hugepages").fix,
            Some(Fix::Hugepages {
                target: HUGEPAGES_TARGET
            })
        );
    }

    #[test]
    fn evaluate_fixes_withheld_without_root() {
        let mut facts = healthy_facts();
        facts.root = false;
        facts.nr_hugepages = 0;
        facts.services = vec![("frr".to_string(), "inactive".to_string())];
        let checks = evaluate(&facts);
        for name in ["Hugepages", "Service frr"] {
            let check = find_check(&checks, name);
            assert_eq!(check.fix, None, "{name}");
            assert!(
                check.fix_note.as_deref().unwrap().contains("root"),
                "{name}: {:?}",
                check.fix_note
            );
        }
    }

    #[test]
    fn evaluate_service_fix_only_for_startable_states() {
        let mut facts = healthy_facts();
        facts.services = vec![("frr".to_string(), "activating".to_string())];
        let checks = evaluate(&facts);
        let check = find_check(&checks, "Service frr");
        assert_eq!(check.fix, None);
        assert!(check.fix_note.as_deref().unwrap().contains("activating"));
        // A passing line carries neither fix nor note.
        facts.services = vec![("frr".to_string(), "active".to_string())];
        let checks = evaluate(&facts);
        let check = find_check(&checks, "Service frr");
        assert_eq!(check.fix, None);
        assert_eq!(check.fix_note, None);
    }

    #[test]
    fn nr_hugepages_write_roundtrip_and_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nr_hugepages");
        std::fs::write(&path, "0\n").unwrap();
        write_nr_hugepages(&path, HUGEPAGES_TARGET).unwrap();
        assert_eq!(read_nr_hugepages(&path), Some(HUGEPAGES_TARGET));
        // A path in a missing directory reports, not panics.
        let err = write_nr_hugepages(&dir.path().join("nope/nr_hugepages"), 1).unwrap_err();
        assert!(err.contains("cannot write"), "{err}");
    }

    #[test]
    fn apply_fix_refuses_units_the_checker_does_not_probe() {
        // Refused before systemctl runs, so the test is hermetic.
        let err = apply_fix(&Fix::StartService {
            unit: "sshd".to_string(),
        })
        .unwrap_err();
        assert!(err.contains("not a unit the checker probes"), "{err}");
        let err = apply_fix(&Fix::StartService {
            unit: "vpp; reboot".to_string(),
        })
        .unwrap_err();
        assert!(err.contains("not a unit the checker probes"), "{err}");
    }

    #[test]
    fn evaluate_healthy_host_passes() {
        let checks = evaluate(&healthy_facts());
        assert!(
            checks.iter().all(|check| check.level == Level::Pass),
            "{checks:?}"
        );
    }

    #[test]
    fn evaluate_undersized_host() {
        let mut facts = healthy_facts();
        facts.cpu_cores = 1;
        facts.mem_total_kb = 2 * 1024 * 1024;
        facts.disk_total_bytes = 8_000_000_000;
        facts.nic_count = 1;
        facts.nr_hugepages = 0;
        let checks = evaluate(&facts);
        let level = |name: &str| {
            checks
                .iter()
                .find(|check| check.name == name)
                .unwrap()
                .level
        };
        assert_eq!(level("CPU cores"), Level::Fail);
        assert_eq!(level("Memory"), Level::Fail);
        assert_eq!(level("Disk"), Level::Fail);
        assert_eq!(level("Network interfaces"), Level::Fail);
        assert_eq!(level("Hugepages"), Level::Warn);
    }

    #[test]
    fn evaluate_two_cores_and_unreachable_backend_warn() {
        let mut facts = healthy_facts();
        facts.cpu_cores = 2;
        facts.backend = Some(("manage:3443".to_string(), false));
        let checks = evaluate(&facts);
        let level = |name: &str| {
            checks
                .iter()
                .find(|check| check.name == name)
                .unwrap()
                .level
        };
        assert_eq!(level("CPU cores"), Level::Warn);
        assert_eq!(level("Management backend"), Level::Warn);
    }

    #[test]
    fn ip_addr_json_parsing() {
        let value = serde_json::json!([
            {"ifname": "eth0", "addr_info": [
                {"family": "inet", "local": "192.168.1.10", "prefixlen": 24},
                {"family": "inet6", "local": "fe80::1", "prefixlen": 64}
            ]},
            {"ifname": "lo", "addr_info": [
                {"family": "inet", "local": "127.0.0.1", "prefixlen": 8}
            ]}
        ]);
        let parsed = parse_ip_addr_json(&value);
        assert_eq!(
            parsed,
            vec![
                (
                    "eth0".to_string(),
                    vec!["192.168.1.10/24".to_string(), "fe80::1/64".to_string()]
                ),
                ("lo".to_string(), vec!["127.0.0.1/8".to_string()]),
            ]
        );
        assert!(parse_ip_addr_json(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn gather_interfaces_from_fake_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path().join("net");
        for (name, mac, mtu, operstate, carrier) in [
            ("eth0", "52:54:00:12:34:56", "1500", "up", "1"),
            ("lo", "00:00:00:00:00:00", "65536", "unknown", ""),
        ] {
            let iface = sys.join(name);
            std::fs::create_dir_all(&iface).unwrap();
            std::fs::write(iface.join("address"), format!("{mac}\n")).unwrap();
            std::fs::write(iface.join("mtu"), format!("{mtu}\n")).unwrap();
            std::fs::write(iface.join("operstate"), format!("{operstate}\n")).unwrap();
            if !carrier.is_empty() {
                std::fs::write(iface.join("carrier"), format!("{carrier}\n")).unwrap();
            }
        }
        let ip = serde_json::json!([
            {"ifname": "eth0", "addr_info": [
                {"family": "inet", "local": "10.0.0.2", "prefixlen": 24}
            ]}
        ]);
        let interfaces = gather_interfaces(&sys, Some(&ip));
        assert_eq!(interfaces.len(), 2);
        let eth0 = &interfaces[0];
        assert_eq!(eth0.name, "eth0");
        assert_eq!(eth0.mac, "52:54:00:12:34:56");
        assert_eq!(eth0.mtu, 1500);
        assert_eq!(eth0.operstate, "up");
        assert_eq!(eth0.carrier, Some(true));
        assert_eq!(eth0.addresses, vec!["10.0.0.2/24".to_string()]);
        assert_eq!(interfaces[1].carrier, None);
    }

    #[test]
    fn dev_id_from_pci_sysfs_paths() {
        // The function is zero-padded to two hex digits.
        assert_eq!(
            dev_id_from_sysfs_path(
                Path::new("/sys/devices/pci0000:00/0000:00:03.0/net/eth0"),
                "eth0"
            ),
            Some("pci:0000:00:03.00".to_string())
        );
        assert_eq!(
            dev_id_from_sysfs_path(
                Path::new("/sys/devices/pci0000:00/0000:00:08.0/net/eth0"),
                "eth0"
            ),
            Some("pci:0000:00:08.00".to_string())
        );
        // A function at or above 0x10 keeps both digits.
        assert_eq!(
            dev_id_from_sysfs_path(
                Path::new("/sys/devices/pci0000:00/0000:00:03.10/net/eth0"),
                "eth0"
            ),
            Some("pci:0000:00:03.10".to_string())
        );
        // Uppercase input is lowercased.
        assert_eq!(
            dev_id_from_sysfs_path(
                Path::new("/sys/devices/pci0000:00/0000:0A:1F.6/net/eth0"),
                "eth0"
            ),
            Some("pci:0000:0a:1f.06".to_string())
        );
    }

    #[test]
    fn dev_id_from_usb_sysfs_path() {
        assert_eq!(
            dev_id_from_sysfs_path(
                Path::new("/sys/devices/usb1/1-2/1-2:1.0/net/wlan0"),
                "wlan0"
            ),
            Some("usb:usb1/1-2/1-2:1.0".to_string())
        );
    }

    #[test]
    fn dev_id_from_virtual_sysfs_path_is_none() {
        assert_eq!(
            dev_id_from_sysfs_path(Path::new("/sys/devices/virtual/net/lo"), "lo"),
            None
        );
        assert_eq!(
            dev_id_from_sysfs_path(Path::new("/sys/devices/virtual/net/host0"), "host0"),
            None
        );
    }

    #[test]
    fn gather_interfaces_dev_ids_from_fake_sysfs() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path().join("net");
        std::fs::create_dir_all(&sys).unwrap();
        let write_iface = |dir: &Path, mac: &str| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("address"), format!("{mac}\n")).unwrap();
            std::fs::write(dir.join("mtu"), "1500\n").unwrap();
            std::fs::write(dir.join("operstate"), "up\n").unwrap();
        };
        // eth0 lives behind a PCI sysfs path, linked into
        // the fake /sys/class/net like the real one.
        let eth0_real = dir.path().join("devices/pci0000:00/0000:00:03.0/net/eth0");
        write_iface(&eth0_real, "52:54:00:12:34:56");
        symlink(&eth0_real, sys.join("eth0")).unwrap();
        // Its VLAN child is a plain (virtual) directory; the
        // devId comes from the name-based overlay.
        write_iface(&sys.join("eth0.10"), "52:54:00:12:34:56");
        // lo is virtual and gets no devId.
        write_iface(&sys.join("lo"), "00:00:00:00:00:00");
        let interfaces = gather_interfaces(&sys, None);
        let by_name = |name: &str| interfaces.iter().find(|i| i.name == name).unwrap();
        assert_eq!(by_name("eth0").dev_id.as_deref(), Some("pci:0000:00:03.00"));
        assert_eq!(
            by_name("eth0.10").dev_id.as_deref(),
            Some("vlan.10.pci:0000:00:03.00")
        );
        assert_eq!(by_name("lo").dev_id, None);
    }

    #[test]
    fn validate_edit_accepts_and_normalizes() {
        let edit = validate_edit(
            "eth1",
            "192.168.1.1/24",
            "192.168.1.254",
            "1.1.1.1, 8.8.8.8",
        )
        .unwrap();
        assert_eq!(edit.address, "192.168.1.1/24");
        assert_eq!(edit.gateway.as_deref(), Some("192.168.1.254"));
        assert_eq!(edit.dns, vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()]);
        let bare = validate_edit("eth0", "10.0.0.2/30", "", "").unwrap();
        assert_eq!(bare.gateway, None);
        assert!(bare.dns.is_empty());
    }

    #[test]
    fn validate_edit_rejects_garbage() {
        assert!(validate_edit("eth 0", "10.0.0.2/24", "", "").is_err());
        assert!(validate_edit("../etc", "10.0.0.2/24", "", "").is_err());
        assert!(validate_edit("eth0", "10.0.0.2", "", "").is_err());
        assert!(validate_edit("eth0", "10.0.0.2/33", "", "").is_err());
        assert!(validate_edit("eth0", "999.0.0.2/24", "", "").is_err());
        assert!(validate_edit("eth0", "10.0.0.2/24", "not-an-ip", "").is_err());
        assert!(validate_edit("eth0", "10.0.0.2/24", "", "1.1.1.1, bogus").is_err());
    }

    #[test]
    fn render_netplan_shape() {
        let mut edits = InterfaceEdits::new();
        edits.insert(
            "eth1".to_string(),
            InterfaceEdit {
                address: "192.168.1.1/24".to_string(),
                gateway: Some("192.168.1.254".to_string()),
                dns: vec!["1.1.1.1".to_string()],
            },
        );
        let rendered = render_netplan(&edits);
        assert!(rendered.contains("network:\n  version: 2\n"));
        assert!(rendered.contains("    eth1:\n      dhcp4: false\n"));
        assert!(rendered.contains("        - 192.168.1.1/24\n"));
        assert!(rendered.contains("          via: 192.168.1.254\n"));
        assert!(rendered.contains("          - 1.1.1.1\n"));
    }

    #[test]
    fn journal_refuses_unknown_units() {
        // Refused before any subprocess runs, so this is safe on
        // hosts without systemd.
        assert!(journal("sshd", 100).unwrap_err().contains("unknown"));
        assert!(journal("reflexion-agent; rm -rf /", 100).is_err());
    }

    #[test]
    fn log_line_filtering() {
        let text = "one match here\nplain line\nanother match\n";
        assert_eq!(filter_log_lines(text, ""), text);
        assert_eq!(
            filter_log_lines(text, "match"),
            "one match here\nanother match"
        );
        assert_eq!(filter_log_lines(text, "absent"), "");
    }

    #[test]
    fn ip_route_json_passes_entries_through() {
        // Captured shape: a default route via a gateway and a
        // connected route with a source address.
        let value = serde_json::json!([
            {"dst": "default", "gateway": "192.168.1.1", "dev": "eth0",
             "protocol": "dhcp", "scope": "global", "metric": 100,
             "flags": []},
            {"dst": "192.168.1.0/24", "dev": "eth0", "protocol": "kernel",
             "scope": "link", "prefsrc": "192.168.1.10", "flags": []}
        ]);
        assert_eq!(
            parse_ip_route_json(&value),
            value.as_array().unwrap().clone()
        );
        // IPv6 entries pass through the same way.
        let v6 = serde_json::json!([
            {"dst": "default", "gateway": "fe80::1", "dev": "eth0",
             "protocol": "ra", "metric": 1024, "flags": []},
            {"dst": "fe80::/64", "dev": "eth0", "protocol": "kernel",
             "metric": 256, "flags": []}
        ]);
        assert_eq!(parse_ip_route_json(&v6), v6.as_array().unwrap().clone());
        // A multipath route keeps its nexthops array intact.
        let multipath = serde_json::json!([
            {"dst": "10.0.0.0/24", "nexthops": [
                {"gateway": "10.0.1.1", "dev": "eth0", "weight": 1, "flags": []},
                {"gateway": "10.0.2.1", "dev": "eth1", "weight": 1, "flags": []}
            ], "protocol": "static", "scope": "global", "flags": []}
        ]);
        let parsed = parse_ip_route_json(&multipath);
        assert_eq!(parsed[0]["nexthops"].as_array().unwrap().len(), 2);
        // Empty and non-array inputs yield no routes.
        assert!(parse_ip_route_json(&serde_json::json!([])).is_empty());
        assert!(parse_ip_route_json(&serde_json::json!({})).is_empty());
        assert!(parse_ip_route_json(&Value::Null).is_empty());
    }

    #[test]
    fn log_source_whitelist_mapping() {
        assert_eq!(
            log_source_for_filter("fwagent"),
            Some(LogSource::JournalUnit("reflexion-agent"))
        );
        assert_eq!(
            log_source_for_filter("agentui"),
            Some(LogSource::JournalUnit("reflexion-agent-ui"))
        );
        assert_eq!(
            log_source_for_filter("vpp"),
            Some(LogSource::JournalUnit("vpp"))
        );
        assert_eq!(
            log_source_for_filter("ospf"),
            Some(LogSource::JournalUnit("frr"))
        );
        assert_eq!(log_source_for_filter("syslog"), Some(LogSource::JournalAll));
        assert_eq!(log_source_for_filter("all"), Some(LogSource::JournalAll));
        // Filters with no collector on this agent are unmapped.
        for filter in [
            "dhcp",
            "hostapd",
            "application_ids",
            "application",
            "",
            "FWAGENT",
        ] {
            assert_eq!(log_source_for_filter(filter), None, "{filter}");
        }
        // An injection-shaped filter never maps to a source, so
        // it can never reach a journalctl argument.
        assert_eq!(log_source_for_filter("vpp; rm -rf /"), None);
        assert_eq!(log_source_for_filter("vpp -n 1"), None);
    }

    #[test]
    fn log_lines_parsing_and_clamping() {
        // The backend sends `lines` as a string.
        assert_eq!(parse_log_lines(Some(&json!("50"))), 50);
        assert_eq!(parse_log_lines(Some(&json!("abc"))), LOG_LINES_DEFAULT);
        assert_eq!(parse_log_lines(Some(&json!("99999"))), LOG_LINES_MAX);
        assert_eq!(parse_log_lines(Some(&json!("500"))), 500);
        assert_eq!(parse_log_lines(None), LOG_LINES_DEFAULT);
        assert_eq!(parse_log_lines(Some(&Value::Null)), LOG_LINES_DEFAULT);
        // A numeric value is accepted too.
        assert_eq!(parse_log_lines(Some(&json!(25))), 25);
    }

    #[test]
    fn bgp_summary_json_parsing() {
        // Captured shape of `vtysh -c "show bgp summary json"`.
        let text = r#"{
            "routerId": "10.0.0.1",
            "as": 65001,
            "peers": {
                "10.0.0.2": {"hostname": "peer1", "remoteAs": 65002,
                             "state": "Established", "pfxRcd": 12},
                "10.0.0.3": {"hostname": "peer2", "remoteAs": 65003,
                             "state": "Idle", "pfxRcd": 0}
            },
            "failedPeers": 1,
            "displayedPeers": 2,
            "totalPeers": 2
        }"#;
        let parsed = parse_bgp_summary_json(text);
        assert_eq!(parsed["routerId"], "10.0.0.1");
        assert_eq!(parsed["peers"].as_object().unwrap().len(), 2);
        assert_eq!(parsed["peers"]["10.0.0.2"]["state"], "Established");
        // No neighbors: vtysh prints an object without peers,
        // which passes through; an entirely empty object stays
        // an empty object.
        assert_eq!(parse_bgp_summary_json("{}"), json!({}));
        let no_peers = parse_bgp_summary_json(r#"{"routerId": "10.0.0.1", "peers": {}}"#);
        assert_eq!(no_peers["peers"], json!({}));
        // Garbage and non-objects degrade to {}.
        assert_eq!(parse_bgp_summary_json("not json at all"), json!({}));
        assert_eq!(parse_bgp_summary_json(""), json!({}));
        assert_eq!(parse_bgp_summary_json("[1, 2]"), json!({}));
    }

    #[test]
    fn edits_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut edits = InterfaceEdits::new();
        edits.insert(
            "eth0".to_string(),
            InterfaceEdit {
                address: "10.0.0.2/24".to_string(),
                gateway: None,
                dns: vec![],
            },
        );
        store_edits(dir.path(), &edits).unwrap();
        assert_eq!(load_edits(dir.path()), edits);
        assert!(load_edits(dir.path().join("missing").as_path()).is_empty());
    }
}
