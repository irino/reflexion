// SPDX-License-Identifier: AGPL-3.0-or-later
//! The support dump (the original's `fwdump`): a `.tar.gz` of
//! journals and host facts for offline analysis, shared by the
//! web UI's "Download all logs" (see [`crate::ui`]) and the
//! `reflexion-agent dump` CLI command (see [`crate::cli`]).
//!
//! The original runs about a hundred shell probes (Linux, VPP,
//! FRR, agent state) into a folder and archives it. Since AG-07
//! the probe set is reproduced in full (see [`PROBES`]): every
//! probe in the original's `fwdump` table appears here, run
//! through the command-runner seam so it is testable, and a
//! probe whose target subsystem does not exist in this agent
//! is recorded in the archive as unavailable, with the reason —
//! never silently skipped. Alongside the probes, the archive
//! keeps what the agent already gathers for its UI: the agent
//! units' journals, the system-checker results, the interface
//! inventory, and version facts. `probe-index.txt` lists every
//! probe and its disposition.
//!
//! Redaction is by construction. A normal dump is built only
//! from those gathered texts — state files are never read, so
//! `identity.json` (the device token), the `ui-password` file
//! and registration tokens cannot leak into it. A *full* dump
//! (the CLI's `--full`) additionally includes the applied
//! configuration documents (`current.json`, the applied request
//! set and its rendered plan): configuration, not credentials —
//! but tunnel keys live in configuration, so a full dump must
//! be handled like one.

use crate::config::AgentConfig;
use crate::sysinfo;
use std::path::{Path, PathBuf};

/// Assembles the archive's members from pre-rendered texts:
/// (member name, content) pairs.
pub fn archive_entries(
    journals: &[(&str, String)],
    checker_text: &str,
    interfaces_text: &str,
    versions_text: &str,
) -> Vec<(String, Vec<u8>)> {
    let mut entries: Vec<(String, Vec<u8>)> = journals
        .iter()
        .map(|(unit, text)| (format!("journal/{unit}.log"), text.clone().into_bytes()))
        .collect();
    entries.push((
        "system-checker.txt".to_string(),
        checker_text.as_bytes().to_vec(),
    ));
    entries.push((
        "interfaces.txt".to_string(),
        interfaces_text.as_bytes().to_vec(),
    ));
    entries.push((
        "versions.txt".to_string(),
        versions_text.as_bytes().to_vec(),
    ));
    entries
}

/// Writes one ustar header block for a regular file.
fn tar_header(name: &str, size: u64, mtime: u64) -> [u8; 512] {
    fn put_octal(header: &mut [u8], offset: usize, width: usize, value: u64) {
        let text = format!("{:0width$o}", value, width = width - 1);
        header[offset..offset + width - 1].copy_from_slice(text.as_bytes());
        header[offset + width - 1] = 0;
    }
    let mut header = [0u8; 512];
    let name = name.as_bytes();
    let kept = name.len().min(100);
    header[..kept].copy_from_slice(&name[..kept]);
    put_octal(&mut header, 100, 8, 0o644);
    put_octal(&mut header, 108, 8, 0);
    put_octal(&mut header, 116, 8, 0);
    put_octal(&mut header, 124, 12, size);
    put_octal(&mut header, 136, 12, mtime);
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    for byte in &mut header[148..156] {
        *byte = b' ';
    }
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    let checksum = format!("{sum:06o}");
    header[148..154].copy_from_slice(checksum.as_bytes());
    header[154] = 0;
    header[155] = b' ';
    header
}

/// Builds an uncompressed ustar archive from (name, content)
/// members, all stamped with `mtime`.
pub fn build_tar(entries: &[(String, Vec<u8>)], mtime: u64) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in entries {
        out.extend_from_slice(&tar_header(name, data.len() as u64, mtime));
        out.extend_from_slice(data);
        let pad = (512 - data.len() % 512) % 512;
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    out.extend(std::iter::repeat_n(0u8, 1024));
    out
}

/// gzip-compresses `data` (flate2 is already an agent
/// dependency, for the channel protocol).
pub fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    if encoder.write_all(data).is_err() {
        return Vec::new();
    }
    encoder.finish().unwrap_or_default()
}

/// The current unix time in seconds (archive timestamps).
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Formats unix seconds as `YYYYMMDD-HHMMSS` in UTC (dump file
/// names, mirroring the original's hostname+timestamp suffix).
pub fn format_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs = unix_secs % 86_400;
    // Civil-from-days conversion (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// The default dump file name: `fwdump-<hostname>-<timestamp>.tar.gz`,
/// the original's naming scheme.
pub fn dump_filename(machine_name: &str, unix_secs: u64) -> String {
    format!("fwdump-{}-{}.tar.gz", machine_name, format_utc(unix_secs))
}

/// The full dump's default name: the original marks full
/// dumps with a `_full` name part (its retention groups on
/// it); here `fwdump-<hostname>-full-<timestamp>.tar.gz`.
pub fn dump_filename_full(machine_name: &str, unix_secs: u64) -> String {
    format!(
        "fwdump-{}-full-{}.tar.gz",
        machine_name,
        format_utc(unix_secs)
    )
}

/// Renders the system-checker results as plain text.
pub fn checker_text(checks: &[sysinfo::Check]) -> String {
    let mut text = String::from("System Checker results\n");
    for check in checks {
        text.push_str(&format!(
            "{:<7} {} — {}\n",
            check.level.label(),
            check.name,
            check.detail
        ));
    }
    text
}

/// Renders the interface inventory as plain text.
pub fn interfaces_text(interfaces: &[sysinfo::InterfaceInfo]) -> String {
    let mut text = String::new();
    for iface in interfaces {
        text.push_str(&format!(
            "{} mac={} mtu={} state={} carrier={} driver={} addresses={}\n",
            iface.name,
            iface.mac,
            iface.mtu,
            iface.operstate,
            iface.carrier.map(|c| c.to_string()).unwrap_or_default(),
            iface.driver.as_deref().unwrap_or(""),
            iface.addresses.join(","),
        ));
    }
    text
}

/// Renders the component-version facts as plain text.
pub fn versions_text(config: &AgentConfig) -> String {
    let mut text = format!(
        "hostname: {}\nserver: {}\n",
        config.machine_name, config.server
    );
    for (name, version) in sysinfo::component_versions() {
        text.push_str(&format!(
            "{}: {}\n",
            name,
            version.as_deref().unwrap_or("not installed")
        ));
    }
    text.push_str(&format!("generated: unix {}\n", unix_now()));
    text
}

// ----------------------------------------------------------------
// The fwdump probe set (AG-07).
// ----------------------------------------------------------------

use crate::realtarget::CommandRunner;

/// One copy instruction of a [`ProbeKind::Copy`] probe.
#[derive(Debug, Clone, Copy)]
pub enum CopySpec {
    /// One file, copied to an exact member name.
    File {
        src: &'static str,
        member: &'static str,
    },
    /// Every regular file directly inside a directory,
    /// copied under `member_dir/<file name>`.
    Dir {
        src: &'static str,
        member_dir: &'static str,
    },
    /// Files in a directory whose names match a
    /// single-`*` pattern (e.g. `/var/log/dpkg.log*`),
    /// copied under `member_dir/<file name>`.
    Glob {
        pattern: &'static str,
        member_dir: &'static str,
    },
}

/// A text the agent renders itself, no subprocess.
#[derive(Debug, Clone, Copy)]
pub enum InternalProbe {
    /// `fwagent show --agent <what>` via the CLI renderer.
    ShowAgent(&'static str),
    /// `fwagent show --configuration <what>`.
    ShowConfiguration(&'static str),
    /// `fwagent show --database <what>`.
    ShowDatabase(&'static str),
    /// The `linux_pidof_vpp` rendering (`vpp: <pid>` lines).
    PidofVpp,
    /// `fwagent_conf`: the state-dir whitelist copy.
    StateFiles,
    /// Full dumps only: the VPP core-dump *listing*
    /// (binaries are never copied — see the probe).
    CoreDumpList,
}

/// How a probe gathers its member(s).
#[derive(Debug, Clone, Copy)]
pub enum ProbeKind {
    /// One command through the runner; its stdout (and
    /// stderr, on failure) becomes the probe's member.
    Command(&'static [&'static str]),
    /// File copies (size-capped; see [`MAX_COPY_BYTES`]).
    Copy(&'static [CopySpec]),
    /// An internally rendered text.
    Internal(InternalProbe),
    /// The probe's target genuinely does not exist in
    /// this agent; the member records the reason.
    Unavailable(&'static str),
}

/// One probe of the original's `fwdump` table.
#[derive(Debug, Clone, Copy)]
pub struct Probe {
    /// The original's dumper name.
    pub name: &'static str,
    /// The archive member for single-output probes;
    /// empty means the default `<name>.log`. Unused for
    /// copies, whose members come from the specs.
    pub member: &'static str,
    pub kind: ProbeKind,
    /// Full dumps only (the original's `dump_all`
    /// additions gated on the full flags).
    pub full_only: bool,
}

const fn cmd(name: &'static str, member: &'static str, argv: &'static [&'static str]) -> Probe {
    Probe {
        name,
        member,
        kind: ProbeKind::Command(argv),
        full_only: false,
    }
}

/// A `vppctl` probe; its member defaults to
/// `<name>.log` (see [`Probe::member`]).
const fn vppctl(name: &'static str, argv: &'static [&'static str]) -> Probe {
    Probe {
        name,
        member: "",
        kind: ProbeKind::Command(argv),
        full_only: false,
    }
}

/// The per-file copy cap: support files larger than this
/// are recorded as skipped rather than copied (the
/// original copies unboundedly; a runaway log must not
/// blow up the archive).
pub const MAX_COPY_BYTES: u64 = 16 * 1024 * 1024;

/// State-dir files the `fwagent_conf` probe may copy:
/// configuration and bookkeeping only. `identity.json`
/// (device token), `ui-password` and the `simulate/` and
/// `inbox/` subdirectories are deliberately absent; the
/// probe's `_contents.txt` member says so in the archive.
const STATE_FILE_WHITELIST: &[&str] = &[
    "current.json",
    "previous.json",
    "applied.json",
    "applications.json",
    "local-requests.json",
    "machine-id",
];

/// The probe table: the original's `g_dumpers` (tools/
/// fwdump.py) plus the `dump_all` additions, in the
/// original's grouping. VPP command spellings are the
/// pinned 27.02 upstream ones (several of the original's
/// predate upstream renames: `sh ike` → `show ikev2`,
/// `show classifier-acls` → `show classify tables`, the
/// nat44 `verbose` flag is gone).
#[rustfmt::skip]
pub static PROBES: &[Probe] = &[
    // ---- Linux ----
    Probe { name: "linux_apt", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Dir { src: "/var/log/apt", member_dir: "linux_apt" }]), full_only: false },
    Probe { name: "linux_autosense", member: "linux_autosense.log", kind: ProbeKind::Unavailable(
        "no autosense subsystem: the original's autosense (networkd-dispatcher) feature has no \
         counterpart in this agent; interface assignment is the sync engine's"), full_only: false },
    cmd("linux_brctl", "linux_brctl.log", &["brctl", "show"]),
    Probe { name: "linux_cpu", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/proc/cpuinfo", member: "linux_cpu.log" }]), full_only: false },
    Probe { name: "linux_dhcpd", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Dir { src: "/etc/kea", member_dir: "linux_dhcpd" },
        CopySpec::File { src: "/var/log/kea/kea-dhcp4.log", member: "linux_dhcpd/kea-dhcp4.log" },
        CopySpec::File { src: "/var/lib/kea/dhcp4.leases", member: "linux_dhcpd/dhcp4.leases" }]), full_only: false },
    cmd("linux_disk", "linux_disk.log", &["df", "-h"]),
    Probe { name: "linux_dist_upgrade", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Dir { src: "/var/log/dist-upgrade", member_dir: "linux_dist_upgrade" }]), full_only: false },
    cmd("linux_dpdk_devbind_status", "linux_dpdk_devbind_status.log", &["dpdk-devbind", "-s"]),
    Probe { name: "linux_grub", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/etc/default/grub", member: "linux_grub.log" }]), full_only: false },
    cmd("linux_hardware", "linux_hardware.log", &["dmidecode"]),
    cmd("linux_interfaces", "linux_interfaces.log", &["ip", "addr"]),
    cmd("linux_wifi", "linux_wifi.log", &["iwconfig"]),
    Probe { name: "linux_lsb_release", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/etc/lsb-release", member: "linux_lsb-release.log" }]), full_only: false },
    cmd("linux_lspci", "linux_lspci.log", &["lspci", "-Dvmmn"]),
    cmd("linux_lspci_vnn", "linux_lspci_vnn.log", &["lspci", "-vnn"]),
    Probe { name: "linux_meminfo", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/proc/meminfo", member: "linux_meminfo.log" }]), full_only: false },
    cmd("linux_neighbors", "linux_neighbors.log", &["ip", "neigh"]),
    Probe { name: "linux_netplan", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Dir { src: "/etc/netplan", member_dir: "linux_netplan/etc" },
        CopySpec::Dir { src: "/lib/netplan", member_dir: "linux_netplan/lib" },
        CopySpec::Dir { src: "/run/netplan", member_dir: "linux_netplan/run" }]), full_only: false },
    Probe { name: "linux_pidof_vpp", member: "linux_pidof_vpp.log",
            kind: ProbeKind::Internal(InternalProbe::PidofVpp), full_only: false },
    Probe { name: "linux_pppoe", member: "linux_pppoe.log", kind: ProbeKind::Unavailable(
        "no PPPoE subsystem: /etc/ppp belongs to the original's PPPoE feature, which this agent \
         does not have"), full_only: false },
    cmd("linux_ps", "linux_ps.log", &["ps", "-ww", "-elf"]),
    cmd("linux_ram", "linux_ram.log", &["free"]),
    Probe { name: "linux_resolvconf", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/etc/resolv.conf", member: "linux_resolvconf/resolv.conf" },
        CopySpec::File { src: "/etc/resolvconf/resolv.conf.d/base", member: "linux_resolvconf/base" },
        CopySpec::File { src: "/etc/resolvconf/resolv.conf.d/head", member: "linux_resolvconf/head" },
        CopySpec::File { src: "/etc/resolvconf/resolv.conf.d/tail", member: "linux_resolvconf/tail" }]), full_only: false },
    Probe { name: "linux_systemd_resolved_conf", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/etc/systemd/resolved.conf", member: "systemd_resolved.conf" }]), full_only: false },
    Probe { name: "linux_systemd_resolved_conf_orig", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/etc/systemd/resolved.conf.orig", member: "systemd_resolved.conf.orig" }]), full_only: false },
    // The original's `systemd-resolve --status` binary was
    // removed from systemd; resolvectl is its successor.
    cmd("linux_systemd_resolved_status", "systemd_resolved.status.log", &["resolvectl", "status"]),
    cmd("linux_routes", "linux_routes.log", &["ip", "route"]),
    cmd("linux_sys_class_net", "linux_sys_class_net.log", &["ls", "-l", "/sys/class/net/"]),
    Probe { name: "linux_syslog", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/var/log/syslog", member: "logs/syslog.log" },
        CopySpec::File { src: "/var/log/syslog.1", member: "logs/syslog.1" }]), full_only: false },
    Probe { name: "linux_uuid", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/sys/class/dmi/id/product_uuid", member: "linux_uuid.log" }]), full_only: false },
    // ---- VPP facts on the Linux side ----
    Probe { name: "linux_vpp_api_trace", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Glob { pattern: "/tmp/*.vpp.api", member_dir: "" }]), full_only: false },
    Probe { name: "linux_vpp_startup_conf", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Dir { src: "/etc/vpp", member_dir: "vpp_startup_conf" }]), full_only: false },
    // ---- FRR ----
    Probe { name: "frr_conf", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Dir { src: "/etc/frr", member_dir: "frr" }]), full_only: false },
    cmd("frr_bgp_summary", "frr/frr_bgp_summary.json", &["vtysh", "-c", "show bgp summary"]),
    cmd("frr_ip_bgp", "frr/frr_ip_bgp.log", &["vtysh", "-c", "show ip bgp"]),
    cmd("frr_ip_route", "frr/frr_ip_route.json", &["vtysh", "-c", "show ip route json"]),
    Probe { name: "frr_log", member: "", kind: ProbeKind::Copy(&[
        CopySpec::File { src: "/var/log/frr/ospfd.log", member: "frr/frr.log" }]), full_only: false },
    cmd("frr_ospf_neighbors", "frr/frr_ip_ospf_neighbors.json", &["vtysh", "-c", "show ip ospf neighbor all json"]),
    cmd("frr_ospf_database", "frr/frr_ip_ospf_database.log", &["vtysh", "-c", "show ip ospf database"]),
    // ---- The agent itself ----
    Probe { name: "fwagent_cache", member: "fwagent_cache.log",
            kind: ProbeKind::Internal(InternalProbe::ShowAgent("cache")), full_only: false },
    Probe { name: "fwagent_conf", member: "",
            kind: ProbeKind::Internal(InternalProbe::StateFiles), full_only: false },
    Probe { name: "fwagent_device_signature", member: "fwagent_device_signature.log",
            kind: ProbeKind::Internal(InternalProbe::ShowConfiguration("signature")), full_only: false },
    Probe { name: "fwagent_logs", member: "fwagent_logs.log", kind: ProbeKind::Unavailable(
        "this agent logs to the systemd journal, not to /var/log/flexiwan files; its journals \
         are in this dump under journal/"), full_only: false },
    Probe { name: "dpkg_log", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Glob { pattern: "/var/log/dpkg.log*", member_dir: "logs" }]), full_only: false },
    Probe { name: "hostapd.log", member: "hostapd.log.log", kind: ProbeKind::Unavailable(
        "no hostapd subsystem: WiFi AP is part of the original's WiFi feature, which this agent \
         does not have (see AG-10)"), full_only: false },
    Probe { name: "hostapd.log.backup", member: "hostapd.log.backup.log", kind: ProbeKind::Unavailable(
        "no hostapd subsystem: WiFi AP is part of the original's WiFi feature, which this agent \
         does not have (see AG-10)"), full_only: false },
    Probe { name: "fwagent_db_applications", member: "fwagent_db_applications.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("applications")), full_only: false },
    Probe { name: "fwagent_db_frr", member: "fwagent_db_frr.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("frr")), full_only: false },
    Probe { name: "fwagent_db_general", member: "fwagent_db_general.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("general")), full_only: false },
    Probe { name: "fwagent_db_multilink", member: "fwagent_db_multilink.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("multilink")), full_only: false },
    Probe { name: "fwagent_qos", member: "fwagent_qos.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("qos")), full_only: false },
    Probe { name: "fwagent_firewall", member: "fwagent_firewall.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("firewall")), full_only: false },
    Probe { name: "fwagent_multilink_cfg", member: "fwagent_multilink_cfg.log",
            kind: ProbeKind::Internal(InternalProbe::ShowConfiguration("multilink-policy")), full_only: false },
    Probe { name: "fwagent_router_cfg", member: "fwagent_router_cfg.log",
            kind: ProbeKind::Internal(InternalProbe::ShowConfiguration("router")), full_only: false },
    Probe { name: "fwagent_router_pending_cfg", member: "fwagent_router_pending_cfg.log",
            kind: ProbeKind::Internal(InternalProbe::ShowConfiguration("router-pending")), full_only: false },
    Probe { name: "fwagent_system_configuration", member: "fwagent_system_configuration.log",
            kind: ProbeKind::Internal(InternalProbe::ShowConfiguration("system")), full_only: false },
    Probe { name: "fwagent_jobs", member: "fwagent_jobs.log",
            kind: ProbeKind::Internal(InternalProbe::ShowDatabase("jobs")), full_only: false },
    Probe { name: "fwagent_threads", member: "fwagent_threads.log",
            kind: ProbeKind::Internal(InternalProbe::ShowAgent("threads")), full_only: false },
    Probe { name: "fwagent_version", member: "fwagent_version.log",
            kind: ProbeKind::Internal(InternalProbe::ShowAgent("version")), full_only: false },
    // ---- VPP (gated on VPP running, as the original) ----
    // The original's vpp_acl_dump drives vpp_api_test with a
    // script file; the CLI equivalent is the acl-plugin show.
    vppctl("vpp_acl_dump", &["vppctl", "show", "acl-plugin", "acl"]),
    vppctl("vpp_acl_plugin_interface_acl", &["vppctl", "show", "acl-plugin", "interface"]),
    vppctl("vpp_acl_plugin_lookup_context", &["vppctl", "show", "acl-plugin", "lookup", "context"]),
    vppctl("vpp_acl_plugin_sessions", &["vppctl", "show", "acl-plugin", "sessions"]),
    vppctl("vpp_acl_plugin_tables", &["vppctl", "show", "acl-plugin", "tables"]),
    vppctl("vpp_adj", &["vppctl", "show", "adj"]),
    vppctl("vpp_bridge", &["vppctl", "show", "bridge-domain"]),
    vppctl("vpp_buffers", &["vppctl", "show", "buffers"]),
    vppctl("vpp_default_gateways", &["vppctl", "show", "ip", "fib", "0.0.0.0/0"]),
    vppctl("vpp_ike_profile", &["vppctl", "show", "ikev2", "profile"]),
    vppctl("vpp_ike_sa", &["vppctl", "show", "ikev2", "sa"]),
    vppctl("vpp_interfaces_addresses", &["vppctl", "show", "interface", "address"]),
    vppctl("vpp_interfaces_hw", &["vppctl", "show", "hardware-interfaces"]),
    vppctl("vpp_interfaces_rx_placement", &["vppctl", "show", "interface", "rx-placement"]),
    vppctl("vpp_interfaces_sw", &["vppctl", "show", "interface"]),
    vppctl("vpp_interfaces_vmxnet3", &["vppctl", "show", "vmxnet3"]),
    vppctl("vpp_ipip_tunnel", &["vppctl", "show", "ipip", "tunnel"]),
    vppctl("vpp_ipsec_sa", &["vppctl", "show", "ipsec", "sa"]),
    vppctl("vpp_ipsec_tunnel", &["vppctl", "show", "ipsec", "tunnel"]),
    vppctl("vpp_fib", &["vppctl", "show", "ip", "fib"]),
    // `show fib entry`, singular: the plural is unknown
    // input on the pinned VPP (patch 118 probe). The
    // neighbouring `show fib paths` / `path-lists`
    // forms were not probed and stay as rendered.
    vppctl("vpp_fib_entries", &["vppctl", "show", "fib", "entry"]),
    vppctl("vpp_fib_paths", &["vppctl", "show", "fib", "paths"]),
    vppctl("vpp_fib_pathlists", &["vppctl", "show", "fib", "path-lists"]),
    vppctl("vpp_fwabf_labels", &["vppctl", "show", "fwabf", "label"]),
    Probe { name: "vpp_fwabf_links", member: "vpp_fwabf_links.log", kind: ProbeKind::Unavailable(
        "the pinned upstream fwabf plug-in registers only `show fwabf label` and \
         `show fwabf policy`; it has no link listing"), full_only: false },
    vppctl("vpp_fwabf_policies", &["vppctl", "show", "fwabf", "policy"]),
    Probe { name: "vpp_fwabf_attachments", member: "vpp_fwabf_attachments.log", kind: ProbeKind::Unavailable(
        "the pinned upstream fwabf plug-in registers only `show fwabf label` and \
         `show fwabf policy`; it has no attachment listing"), full_only: false },
    vppctl("vpp_l3xc", &["vppctl", "show", "l3xc"]),
    vppctl("vpp_neighbors", &["vppctl", "show", "ip", "neighbors"]),
    vppctl("vpp_nat44_addresses", &["vppctl", "show", "nat44", "addresses"]),
    vppctl("vpp_nat44_hash_tables", &["vppctl", "show", "nat44", "hash", "tables"]),
    vppctl("vpp_nat44_interfaces", &["vppctl", "show", "nat44", "interfaces"]),
    vppctl("vpp_nat44_interface_address", &["vppctl", "show", "nat44", "interface", "address"]),
    vppctl("vpp_nat44_static_mappings", &["vppctl", "show", "nat44", "static", "mappings"]),
    vppctl("vpp_nat44_sessions", &["vppctl", "show", "nat44", "sessions"]),
    // The original reads the fork plug-in's nat44 1:1 ACL
    // actions; here the 1:1 semantics live in the LAN-NAT
    // plug-in (patch 45), whose show command this is.
    vppctl("vpp_nat44_1to1_actions", &["vppctl", "show", "reflexion-lannat"]),
    vppctl("vpp_nat44_summary", &["vppctl", "show", "nat44", "summary"]),
    Probe { name: "vpp_tap_inject", member: "vpp_tap_inject.log", kind: ProbeKind::Unavailable(
        "VPPSB tap-inject was not ported: FRR<->VPP route transfer uses linux-cp in this agent, \
         which has no tap-inject CLI"), full_only: false },
    Probe { name: "vpp_tap_inject_routes", member: "vpp_tap_inject_routes.log", kind: ProbeKind::Unavailable(
        "VPPSB tap-inject was not ported: FRR<->VPP route transfer uses linux-cp in this agent, \
         which has no tap-inject CLI"), full_only: false },
    vppctl("vpp_vrrp_vr", &["vppctl", "show", "vrrp", "vr"]),
    vppctl("vpp_vxlan_tunnel", &["vppctl", "show", "vxlan", "tunnel"]),
    vppctl("vpp_qos_classifier_acls", &["vppctl", "show", "classify", "tables"]),
    Probe { name: "vpp_qos_interface_config", member: "vpp_qos_interface_config.log", kind: ProbeKind::Unavailable(
        "DPDK HQoS is not part of upstream VPP (see ED-03); QoS here is classifier/policer based"), full_only: false },
    Probe { name: "vpp_qos_interface_stats", member: "vpp_qos_interface_stats.log", kind: ProbeKind::Unavailable(
        "DPDK HQoS is not part of upstream VPP (see ED-03); QoS here is classifier/policer based"), full_only: false },
    vppctl("vpp_qos_egress_map", &["vppctl", "show", "qos", "egress", "map"]),
    vppctl("vpp_qos_egress_mark", &["vppctl", "show", "qos", "mark"]),
    vppctl("vpp_qos_show_policer", &["vppctl", "show", "policer"]),
    vppctl("vpp_show_errors", &["vppctl", "show", "errors"]),
    // ---- dump_all additions ----
    Probe { name: "applications_files", member: "applications_files.log", kind: ProbeKind::Unavailable(
        "no application dump hook: the original collects per-application files through each \
         add-on's get_fwdump_files hook; this agent's applications (AG-06) expose no such hook — \
         their registry state is in the fwagent_conf probe and the full dump's config/ members"), full_only: false },
    Probe { name: "lte_files", member: "lte_files.log", kind: ProbeKind::Unavailable(
        "no LTE subsystem in this agent (see AG-10)"), full_only: false },
    Probe { name: "logs_rotated", member: "", kind: ProbeKind::Copy(&[
        CopySpec::Glob { pattern: "/var/log/syslog*.gz", member_dir: "logs" },
        CopySpec::Glob { pattern: "/var/log/flexiwan/*.gz", member_dir: "logs" }]), full_only: true },
    Probe { name: "vpp_coredumps", member: "corefiles/coredump-list.txt",
            kind: ProbeKind::Internal(InternalProbe::CoreDumpList), full_only: true },
    // The original's full-dump agent-etc copy (the whole
    // /etc/flexiwan/agent folder) is covered by the
    // fwagent_conf probe above, under this agent's
    // redaction rules.
];

/// Runs the probe set and returns its archive members,
/// ending with `probe-index.txt` (every probe and its
/// disposition). `full` adds the full-only probes. Every
/// probe produces at least one member: a failed command's
/// member carries the failure, a copy with no sources a
/// `_missing.txt`, an unavailable probe its reason.
pub fn run_probes(
    config: &AgentConfig,
    full: bool,
    runner: &mut dyn CommandRunner,
) -> Vec<(String, Vec<u8>)> {
    // The original skips the VPP probes when VPP is not
    // running; here they are recorded as such instead.
    let vpp_running = runner
        .run(&["pidof", "vpp"], None)
        .map(|out| out.success && !out.stdout.trim().is_empty())
        .unwrap_or(false);
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut index = String::from("fwdump probe index\n");
    for probe in PROBES {
        if probe.full_only && !full {
            continue;
        }
        let (status, members) = run_probe(config, probe, vpp_running, runner);
        index.push_str(&format!("{}: {}\n", probe.name, status));
        entries.extend(members);
    }
    entries.push(("probe-index.txt".to_string(), index.into_bytes()));
    entries
}

fn run_probe(
    config: &AgentConfig,
    probe: &Probe,
    vpp_running: bool,
    runner: &mut dyn CommandRunner,
) -> (String, Vec<(String, Vec<u8>)>) {
    let member = if probe.member.is_empty() {
        format!("{}.log", probe.name)
    } else {
        probe.member.to_string()
    };
    let single = |text: String| vec![(member.clone(), text.into_bytes())];
    match &probe.kind {
        ProbeKind::Unavailable(reason) => (
            format!("unavailable: {reason}"),
            single(format!("unavailable: {reason}\n")),
        ),
        ProbeKind::Command(argv) => {
            if probe.name.starts_with("vpp_") && !vpp_running {
                return (
                    "vpp not running".to_string(),
                    single(
                        "unavailable: VPP is not running on this host (pidof vpp found no \
                         process); the original skips its VPP probes in this case\n"
                            .to_string(),
                    ),
                );
            }
            match runner.run(argv, None) {
                Ok(out) => {
                    // Probe output is a diagnostic
                    // capture that leaves the device:
                    // the pinned VPP prints the IKEv2
                    // PSK in `show ikev2 profile`
                    // (`auth data <psk>`, F39 probe), so
                    // secret values are masked before
                    // the text becomes an archive member.
                    let mut text = crate::vppgen::redact_secrets(&out.stdout);
                    if out.success {
                        ("ok".to_string(), single(text))
                    } else {
                        if !out.stderr.is_empty() {
                            text.push_str(&crate::vppgen::redact_secrets(&out.stderr));
                        }
                        (
                            format!("failed: `{}` exited unsuccessfully", argv.join(" ")),
                            single(text),
                        )
                    }
                }
                Err(err) => (
                    format!("failed: `{}`: {err}", argv.join(" ")),
                    single(format!("(probe failed: {err})\n")),
                ),
            }
        }
        ProbeKind::Copy(specs) => run_copy_probe(probe, specs),
        ProbeKind::Internal(internal) => match internal {
            InternalProbe::PidofVpp => {
                let mut pid = |program: &str| {
                    runner
                        .run(&["pidof", program], None)
                        .ok()
                        .filter(|out| out.success)
                        .map(|out| out.stdout.trim().to_string())
                        .unwrap_or_default()
                };
                (
                    "ok".to_string(),
                    single(format!("vpp: {}\nvppctl: {}\n", pid("vpp"), pid("vppctl"))),
                )
            }
            InternalProbe::StateFiles => ("ok".to_string(), state_file_entries(config)),
            InternalProbe::CoreDumpList => {
                let mut text = String::from(
                    "VPP core dumps are listed, not copied: a core file is gigabytes and \
                     would dwarf the rest of the dump. Retrieve one with coredumpctl on \
                     the device if needed.\n",
                );
                match runner.run(&["coredumpctl", "list", "vpp", "--no-pager"], None) {
                    Ok(out) => {
                        text.push_str(&out.stdout);
                        if !out.success && !out.stderr.is_empty() {
                            text.push_str(&out.stderr);
                        }
                    }
                    Err(err) => text.push_str(&format!("(coredumpctl unavailable: {err})\n")),
                }
                ("ok".to_string(), single(text))
            }
            InternalProbe::ShowAgent(what) => match crate::cli::show_agent(config, what) {
                Ok(text) => ("ok".to_string(), single(text)),
                Err(err) => (
                    format!("failed: {err}"),
                    single(format!("(unavailable: {err})\n")),
                ),
            },
            InternalProbe::ShowConfiguration(what) => {
                match crate::cli::show_configuration(config, what) {
                    Ok(text) => ("ok".to_string(), single(text)),
                    Err(err) => (
                        format!("failed: {err}"),
                        single(format!("(unavailable: {err})\n")),
                    ),
                }
            }
            InternalProbe::ShowDatabase(what) => match crate::cli::show_database(config, what) {
                Ok(text) => ("ok".to_string(), single(text)),
                Err(err) => (
                    format!("failed: {err}"),
                    single(format!("(unavailable: {err})\n")),
                ),
            },
        },
    }
}

/// The `fwagent_conf` probe's members: the whitelisted
/// state files under `fwagent/`, plus a `_contents.txt`
/// stating what was deliberately left out.
fn state_file_entries(config: &AgentConfig) -> Vec<(String, Vec<u8>)> {
    let mut entries = Vec::new();
    let mut copied: Vec<&str> = Vec::new();
    for name in STATE_FILE_WHITELIST {
        let path = config.state_dir.join(name);
        match read_capped(&path) {
            CopyOutcome::Copied(bytes) => {
                entries.push((format!("fwagent/{name}"), bytes));
                copied.push(name);
            }
            CopyOutcome::TooBig => entries.push((
                "fwagent/_skipped.txt".to_string(),
                format!("{name}: exceeds the {MAX_COPY_BYTES}-byte copy cap\n").into_bytes(),
            )),
            CopyOutcome::Missing => {}
        }
    }
    let contents = format!(
        "fwagent_conf: the agent state directory, redacted by whitelist.\n\
         copied: {}\n\
         deliberately excluded: identity.json (the device token), ui-password, \
         simulate/ (simulator identities), inbox/ (injection drops and results)\n",
        if copied.is_empty() {
            "(none present)".to_string()
        } else {
            copied.join(", ")
        }
    );
    entries.push(("fwagent/_contents.txt".to_string(), contents.into_bytes()));
    entries
}

enum CopyOutcome {
    Copied(Vec<u8>),
    TooBig,
    Missing,
}

fn read_capped(path: &Path) -> CopyOutcome {
    let Ok(metadata) = std::fs::metadata(path) else {
        return CopyOutcome::Missing;
    };
    if !metadata.is_file() {
        return CopyOutcome::Missing;
    }
    if metadata.len() > MAX_COPY_BYTES {
        return CopyOutcome::TooBig;
    }
    match std::fs::read(path) {
        Ok(bytes) => CopyOutcome::Copied(bytes),
        Err(_) => CopyOutcome::Missing,
    }
}

/// Copies one file into the entry list, recording an
/// oversize skip. A missing source is not an entry (the
/// probe-level `_missing.txt` covers it when nothing at
/// all was found).
fn copy_one(
    src: &Path,
    member: String,
    entries: &mut Vec<(String, Vec<u8>)>,
    skipped: &mut Vec<String>,
) {
    match read_capped(src) {
        CopyOutcome::Copied(bytes) => entries.push((member, bytes)),
        CopyOutcome::TooBig => skipped.push(format!(
            "{}: exceeds the {MAX_COPY_BYTES}-byte copy cap",
            src.display()
        )),
        CopyOutcome::Missing => {}
    }
}

fn member_for(member_dir: &str, path: &Path) -> String {
    let file_name = path.file_name().unwrap().to_string_lossy().to_string();
    if member_dir.is_empty() {
        file_name
    } else {
        format!("{member_dir}/{file_name}")
    }
}

fn run_copy_probe(probe: &Probe, specs: &[CopySpec]) -> (String, Vec<(String, Vec<u8>)>) {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut attempted: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for spec in specs {
        match spec {
            CopySpec::File { src, member } => {
                attempted.push(src.to_string());
                copy_one(
                    Path::new(src),
                    member.to_string(),
                    &mut entries,
                    &mut skipped,
                );
            }
            CopySpec::Dir { src, member_dir } => {
                attempted.push(format!("{src}/"));
                let mut names: Vec<PathBuf> = match std::fs::read_dir(src) {
                    Ok(read) => read
                        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                        .filter(|path| path.is_file())
                        .collect(),
                    Err(_) => Vec::new(),
                };
                names.sort();
                for path in names {
                    let member = member_for(member_dir, &path);
                    copy_one(&path, member, &mut entries, &mut skipped);
                }
            }
            CopySpec::Glob {
                pattern,
                member_dir,
            } => {
                attempted.push(pattern.to_string());
                for path in glob_matches(pattern) {
                    let member = member_for(member_dir, &path);
                    copy_one(&path, member, &mut entries, &mut skipped);
                }
            }
        }
    }
    if !skipped.is_empty() {
        entries.push((
            format!("{}/_skipped.txt", probe.name),
            format!("{}\n", skipped.join("\n")).into_bytes(),
        ));
    }
    if entries.is_empty() {
        entries.push((
            format!("{}/_missing.txt", probe.name),
            format!(
                "no source files found (looked for: {})\n",
                attempted.join(", ")
            )
            .into_bytes(),
        ));
        return ("no source files found".to_string(), entries);
    }
    ("ok".to_string(), entries)
}

/// Expands a single-`*` file pattern against its
/// directory, sorted by name.
fn glob_matches(pattern: &str) -> Vec<PathBuf> {
    let Some((dir, file_pattern)) = pattern.rsplit_once('/') else {
        return Vec::new();
    };
    let (prefix, suffix) = match file_pattern.split_once('*') {
        Some((prefix, suffix)) => (prefix, suffix),
        None => (file_pattern, ""),
    };
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut matches: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            name.starts_with(prefix) && name.ends_with(suffix) && path.is_file()
        })
        .collect();
    matches.sort();
    matches
}

/// The original's dump retention (`fwutils.fwdump`):
/// at most the last 3 dumps of every type in the dump
/// directory. Types follow the name: full dumps form one
/// group, the rest group by their first two name fields.
/// The original prunes *before* creating the new dump;
/// this runs after the write, so the on-disk count never
/// exceeds the keep. Returns the removed paths.
pub fn prune_dump_dir(dir: &Path, keep: usize) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut groups: std::collections::BTreeMap<String, Vec<PathBuf>> =
        std::collections::BTreeMap::new();
    for entry in read.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("fwdump") || !name.ends_with(".tar.gz") {
            continue;
        }
        groups.entry(dump_group(&name)).or_default().push(path);
    }
    let mut removed = Vec::new();
    for (_, mut paths) in groups {
        paths.sort();
        while paths.len() > keep {
            let oldest = paths.remove(0);
            if std::fs::remove_file(&oldest).is_ok() {
                removed.push(oldest);
            }
        }
    }
    removed
}

fn dump_group(name: &str) -> String {
    if name.contains("-full-") || name.contains("_full_") {
        return "full".to_string();
    }
    let fields: Vec<&str> = name.split(['-', '_']).collect();
    fields.into_iter().take(2).collect::<Vec<_>>().join("-")
}

/// Collects a dump's members from the live host. `full` widens
/// the journals and adds the applied configuration documents
/// (see the module docs for the redaction rules).
pub fn collect_entries(config: &AgentConfig, full: bool) -> Vec<(String, Vec<u8>)> {
    let mut runner = crate::realtarget::SystemRunner;
    collect_entries_with(config, full, &mut runner)
}

/// [`collect_entries`] with the probe command runner
/// injected (the tests drive it with a fake).
pub fn collect_entries_with(
    config: &AgentConfig,
    full: bool,
    runner: &mut dyn CommandRunner,
) -> Vec<(String, Vec<u8>)> {
    let journal_lines = if full { 5000 } else { 500 };
    let mut journals: Vec<(&str, String)> = Vec::new();
    for unit in sysinfo::JOURNAL_UNITS {
        let text = match sysinfo::journal(unit, journal_lines) {
            Ok(text) => text,
            Err(err) => format!("(journal unavailable: {err})\n"),
        };
        journals.push((unit, text));
    }
    let interfaces = {
        let ip_json = sysinfo::ip_addr_json();
        sysinfo::gather_interfaces(Path::new("/sys/class/net"), ip_json.as_ref())
    };
    let facts = sysinfo::gather_facts(&interfaces);
    let checks = sysinfo::evaluate(&facts);
    let mut entries = archive_entries(
        &journals,
        &checker_text(&checks),
        &interfaces_text(&interfaces),
        &versions_text(config),
    );
    if full {
        if let Ok(text) = std::fs::read_to_string(config.state_dir.join("current.json")) {
            entries.push(("config/current.json".to_string(), text.into_bytes()));
        }
        if let Ok(applier) = crate::applier::Applier::new(&config.state_dir) {
            if let Ok(Some(state)) = applier.applied_state() {
                if let Ok(text) = serde_json::to_string_pretty(&state.requests) {
                    entries.push((
                        "config/applied-requests.json".to_string(),
                        text.into_bytes(),
                    ));
                }
                entries.push((
                    "config/applied-plan.txt".to_string(),
                    crate::sync::render_plan(&state.plan).into_bytes(),
                ));
            }
        }
    }
    entries.extend(run_probes(config, full, runner));
    entries
}

/// Builds a dump and writes it into `dir` under `filename`
/// (default: [`dump_filename`]), returning the written path.
pub fn write_dump(
    config: &AgentConfig,
    filename: Option<&str>,
    dir: &Path,
    full: bool,
) -> Result<PathBuf, String> {
    let entries = collect_entries(config, full);
    let tar = build_tar(&entries, unix_now());
    let gz = gzip(&tar);
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    let name = filename.map(str::to_string).unwrap_or_else(|| {
        if full {
            dump_filename_full(&config.machine_name, unix_now())
        } else {
            dump_filename(&config.machine_name, unix_now())
        }
    });
    let path = dir.join(name);
    std::fs::write(&path, gz).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    // The original's keep-last-3 retention per dump type.
    prune_dump_dir(dir, 3);
    Ok(path)
}

/// The `--clean-log` half of the original's dump: clears the
/// agent's log after the dump is taken. The original truncates
/// its log file; this agent logs to the systemd journal, which
/// has no per-unit clear — the closest mechanism is rotating
/// and vacuuming the journal, which affects the whole system
/// journal. Returns a one-line outcome.
pub fn clean_agent_log() -> String {
    let rotate = std::process::Command::new("journalctl")
        .arg("--rotate")
        .output();
    let vacuum = std::process::Command::new("journalctl")
        .args(["--vacuum-time=1s"])
        .output();
    match (rotate, vacuum) {
        (Ok(r), Ok(v)) if r.status.success() && v.status.success() => {
            "journal rotated and vacuumed (system-wide; the journal has no per-unit clear)"
                .to_string()
        }
        _ => "could not vacuum the journal (journalctl unavailable or not permitted)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Identity;
    use std::io::Read;

    fn ungzip(data: &[u8]) -> Vec<u8> {
        let mut decoder = flate2::read::GzDecoder::new(data);
        let mut out = Vec::new();
        decoder.read_to_end(&mut out).unwrap();
        out
    }

    fn tar_members(tar: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut members = Vec::new();
        let mut offset = 0;
        while offset + 512 <= tar.len() {
            let header = &tar[offset..offset + 512];
            if header.iter().all(|b| *b == 0) {
                break;
            }
            let name = String::from_utf8_lossy(&header[..100])
                .trim_end_matches('\0')
                .to_string();
            let size_text = String::from_utf8_lossy(&header[124..136])
                .trim()
                .trim_end_matches('\0')
                .to_string();
            let size: usize = usize::from_str_radix(size_text.trim(), 8).unwrap_or(0);
            let body = tar[offset + 512..offset + 512 + size].to_vec();
            members.push((name, body));
            offset += 512 + size.div_ceil(512) * 512;
        }
        members
    }

    #[test]
    fn tar_roundtrip() {
        let entries = archive_entries(
            &[("reflexion-agent", "log line\n".to_string())],
            "checker",
            "interfaces",
            "versions",
        );
        let tar = build_tar(&entries, 1_700_000_000);
        let members = tar_members(&tar);
        let names: Vec<&str> = members.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "journal/reflexion-agent.log",
                "system-checker.txt",
                "interfaces.txt",
                "versions.txt"
            ]
        );
        assert_eq!(members[0].1, b"log line\n");
        // And through gzip.
        let gz = gzip(&tar);
        assert_eq!(ungzip(&gz), tar);
    }

    #[test]
    fn utc_format_known_values() {
        assert_eq!(format_utc(0), "19700101-000000");
        assert_eq!(format_utc(1_700_000_000), "20231114-221320");
        assert_eq!(format_utc(1_735_689_600), "20250101-000000");
    }

    #[test]
    fn dump_never_contains_identity_material() {
        let dir = tempfile::tempdir().unwrap();
        // A registered device with a distinctive token, plus an
        // applied configuration (which a full dump may include).
        Identity {
            device_token: "SECRET-DEVICE-TOKEN".to_string(),
            server: "manage:3443".to_string(),
        }
        .store(dir.path())
        .unwrap();
        std::fs::write(dir.path().join("ui-password"), "SECRET-UI-PASSWORD").unwrap();
        let config = AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.path().to_path_buf(),
            machine_id_override: None,
        };
        for full in [false, true] {
            let entries = collect_entries(&config, full);
            for (name, body) in &entries {
                let text = String::from_utf8_lossy(body);
                assert!(
                    !text.contains("SECRET-DEVICE-TOKEN"),
                    "{name} leaked the device token (full={full})"
                );
                assert!(
                    !text.contains("SECRET-UI-PASSWORD"),
                    "{name} leaked the UI password (full={full})"
                );
                assert_ne!(name, "identity.json");
            }
        }
    }

    fn test_config(dir: &Path) -> AgentConfig {
        AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.to_path_buf(),
            machine_id_override: None,
        }
    }

    #[test]
    fn probe_table_covers_the_original_dumper_set() {
        let mut names: Vec<&str> = PROBES.iter().map(|probe| probe.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PROBES.len(), "probe names must be unique");
        // The original's g_dumpers plus the dump_all
        // additions (applications_files, lte_files,
        // logs_rotated, vpp_coredumps).
        assert_eq!(PROBES.len(), 111);
        for expected in [
            "linux_cpu",
            "frr_bgp_summary",
            "fwagent_conf",
            "fwagent_jobs",
            "vpp_nat44_sessions",
            "vpp_tap_inject",
            "applications_files",
            "vpp_coredumps",
        ] {
            assert!(names.contains(&expected), "missing probe {expected}");
        }
    }

    #[test]
    fn probes_are_recorded_never_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        // Default fake: every command succeeds silently, so
        // pidof finds no VPP.
        let mut runner = crate::realtarget::FakeRunner::new();
        let entries = run_probes(&config, false, &mut runner);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        let index = entries
            .iter()
            .find(|(name, _)| name == "probe-index.txt")
            .map(|(_, body)| String::from_utf8_lossy(body).to_string())
            .expect("probe index present");
        // Unavailable probes record their reason.
        assert!(index.contains("linux_autosense: unavailable:"), "{index}");
        assert!(index.contains("vpp_tap_inject: unavailable:"), "{index}");
        assert!(names.contains(&"linux_autosense.log"));
        // VPP probes are gated and recorded, not skipped.
        assert!(index.contains("vpp_fib: vpp not running"), "{index}");
        let fib = entries
            .iter()
            .find(|(name, _)| name == "vpp_fib.log")
            .expect("vpp_fib member present");
        assert!(String::from_utf8_lossy(&fib.1).contains("not running"));
        // Full-only probes stay out of a normal dump.
        assert!(!index.contains("logs_rotated"), "{index}");
        assert!(!index.contains("vpp_coredumps"), "{index}");
        // The fwagent_conf whitelist copy ran.
        assert!(names.contains(&"fwagent/_contents.txt"));
    }

    #[test]
    fn ike_profile_probe_redacts_the_psk() {
        // F39: `show ikev2 profile` prints the PSK in
        // plaintext (`auth data <psk>`, pinned-VPP
        // probe); the dump member must not.
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let mut runner = crate::realtarget::FakeRunner::new()
            .respond("pidof", crate::realtarget::CmdOutput::ok("4242\n"))
            .respond(
                "show ikev2 profile",
                crate::realtarget::CmdOutput::ok(
                    "profile tunnel_1\n  auth-method shared-key-mic auth data topsecret-psk\n  ike-crypto-alg aes-cbc 256 ike-integ-alg hmac-sha2-256-128 ike-dh modp-2048\n",
                ),
            );
        let entries = run_probes(&config, false, &mut runner);
        let member = entries
            .iter()
            .find(|(name, _)| name == "vpp_ike_profile.log")
            .expect("vpp_ike_profile member present");
        let text = String::from_utf8_lossy(&member.1);
        assert!(!text.contains("topsecret-psk"), "{text}");
        assert!(text.contains("auth data <redacted>"), "{text}");
        assert!(text.contains("ike-crypto-alg aes-cbc 256"), "{text}");
    }

    #[test]
    fn probes_run_vpp_commands_when_vpp_is_up() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let mut runner = crate::realtarget::FakeRunner::new()
            .respond("pidof", crate::realtarget::CmdOutput::ok("4242\n"))
            .respond(
                "show ip fib",
                crate::realtarget::CmdOutput::ok("fib-content\n"),
            );
        let entries = run_probes(&config, true, &mut runner);
        let fib = entries
            .iter()
            .find(|(name, _)| name == "vpp_fib.log")
            .expect("vpp_fib member present");
        assert_eq!(fib.1, b"fib-content\n");
        let index = entries
            .iter()
            .find(|(name, _)| name == "probe-index.txt")
            .map(|(_, body)| String::from_utf8_lossy(body).to_string())
            .unwrap();
        assert!(index.contains("vpp_fib: ok"), "{index}");
        // Full dumps add the rotated-log and coredump probes.
        assert!(index.contains("vpp_coredumps: ok"), "{index}");
        let cores = entries
            .iter()
            .find(|(name, _)| name == "corefiles/coredump-list.txt")
            .expect("coredump listing present");
        assert!(String::from_utf8_lossy(&cores.1).contains("listed, not copied"));
    }

    #[test]
    fn state_file_probe_never_copies_credentials() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("identity.json"), "SECRET-TOKEN").unwrap();
        std::fs::write(dir.path().join("ui-password"), "SECRET-PASSWORD").unwrap();
        std::fs::write(dir.path().join("current.json"), "{\"version\": 3}").unwrap();
        let config = test_config(dir.path());
        let entries = state_file_entries(&config);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert!(names.contains(&"fwagent/current.json"));
        assert!(!names.iter().any(|name| name.contains("identity")));
        for (_, body) in &entries {
            let text = String::from_utf8_lossy(body);
            assert!(!text.contains("SECRET-TOKEN"));
            assert!(!text.contains("SECRET-PASSWORD"));
        }
        let contents = entries
            .iter()
            .find(|(name, _)| name == "fwagent/_contents.txt")
            .unwrap();
        assert!(String::from_utf8_lossy(&contents.1).contains("identity.json"));
    }

    #[test]
    fn retention_keeps_the_last_three_per_type() {
        let dir = tempfile::tempdir().unwrap();
        for stamp in [
            "20260101-000001",
            "20260102-000001",
            "20260103-000001",
            "20260104-000001",
            "20260105-000001",
        ] {
            std::fs::write(dir.path().join(format!("fwdump-edge-{stamp}.tar.gz")), "x").unwrap();
        }
        for stamp in [
            "20260101-000001",
            "20260102-000001",
            "20260103-000001",
            "20260104-000001",
        ] {
            std::fs::write(
                dir.path().join(format!("fwdump-edge-full-{stamp}.tar.gz")),
                "x",
            )
            .unwrap();
        }
        std::fs::write(dir.path().join("fwdump-other-20260101-000001.tar.gz"), "x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let removed = prune_dump_dir(dir.path(), 3);
        assert_eq!(removed.len(), 3, "{removed:?}");
        let remaining: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(remaining.len(), 3 + 3 + 1 + 1);
        assert!(remaining.contains(&"fwdump-edge-20260105-000001.tar.gz".to_string()));
        assert!(!remaining.contains(&"fwdump-edge-20260101-000001.tar.gz".to_string()));
        assert!(remaining.contains(&"fwdump-edge-full-20260104-000001.tar.gz".to_string()));
        assert!(remaining.contains(&"notes.txt".to_string()));
    }

    #[test]
    fn full_dump_adds_configuration_members() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("current.json"),
            r#"{"version": 7, "device": "x"}"#,
        )
        .unwrap();
        let config = AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.path().to_path_buf(),
            machine_id_override: None,
        };
        let normal: Vec<String> = collect_entries(&config, false)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(!normal.iter().any(|name| name.starts_with("config/")));
        let full: Vec<String> = collect_entries(&config, true)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(full.iter().any(|name| name == "config/current.json"));
    }
}
