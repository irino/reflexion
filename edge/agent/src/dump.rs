// SPDX-License-Identifier: AGPL-3.0-or-later
//! The support dump (the original's `fwdump`): a `.tar.gz` of
//! journals and host facts for offline analysis, shared by the
//! web UI's "Download all logs" (see [`crate::ui`]) and the
//! `reflexion-agent dump` CLI command (see [`crate::cli`]).
//!
//! The original runs about a hundred shell probes (Linux, VPP,
//! FRR, agent state) into a folder and archives it. This
//! implementation archives what the agent already gathers for
//! its UI: the agent units' journals, the system-checker
//! results, the interface inventory, and version facts.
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

/// Collects a dump's members from the live host. `full` widens
/// the journals and adds the applied configuration documents
/// (see the module docs for the redaction rules).
pub fn collect_entries(config: &AgentConfig, full: bool) -> Vec<(String, Vec<u8>)> {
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
    let name = filename
        .map(str::to_string)
        .unwrap_or_else(|| dump_filename(&config.machine_name, unix_now()));
    let path = dir.join(name);
    std::fs::write(&path, gz).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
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
