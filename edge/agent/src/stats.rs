// SPDX-License-Identifier: AGPL-3.0-or-later
//! Device statistics collection (Phase 6 finding F7):
//! the counters behind the `get-device-stats` reply.
//!
//! Wire semantics, from the original agent (`fwstats.py`)
//! and the fork backend's conversion
//! (`periodic/deviceStatus.js`): the agent reports, per
//! interface and per tunnel, the counter *deltas* since
//! the previous sample in fields named `rx_bytes` /
//! `rx_pkts` / `tx_bytes` / `tx_pkts`, plus the sample
//! `period` in seconds; the backend divides delta by
//! period to store rates (`rx_bps` etc. — byte rates
//! despite the name). Interface entries are keyed by
//! backend `devId`, tunnel entries by tunnel number.
//! Tunnel entries additionally carry `status` (`up` /
//! `down`), `rtt` (ms) and `drop_rate` (percent) when
//! the quality monitor has a fresh measurement.
//!
//! Counter sources per data plane: VPP planes read
//! `vppctl show interface` (the original's
//! `get_vpp_if_count` source); kernel-family planes and
//! kernel-owned devices (LTE/WiFi) read
//! `/sys/class/net/<name>/statistics`. The plan records
//! which device each reported key reads
//! ([`crate::edge::StatInterface`]), so collection never
//! guesses names. A device that cannot be read is
//! reported with zero deltas for that sample — the
//! backend validator requires the `stats` object, and a
//! missing device must not fail the whole poll — but the
//! previous snapshot is left untouched for it, so the
//! next readable sample still diffs against the last
//! real counters.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::edge::StatInterface;
use crate::monitor::QualityEntry;

/// One device's cumulative counters, as read from its
/// data plane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CounterSet {
    /// Received bytes, cumulative.
    pub rx_bytes: u64,
    /// Received packets, cumulative.
    pub rx_pkts: u64,
    /// Transmitted bytes, cumulative.
    pub tx_bytes: u64,
    /// Transmitted packets, cumulative.
    pub tx_pkts: u64,
}

impl CounterSet {
    /// The per-period delta against the previous sample.
    /// A counter that went backwards means the device was
    /// recreated (tunnel re-apply, VPP restart): the delta
    /// is the current value — the traffic since the
    /// recreation — never a negative wrap. The original
    /// reset its whole baseline on a VPP pid change; the
    /// per-counter form keeps the other devices' deltas
    /// intact across one device's recreation.
    pub fn delta_since(&self, previous: &CounterSet) -> CounterSet {
        fn delta(current: u64, previous: u64) -> u64 {
            if current >= previous {
                current - previous
            } else {
                current
            }
        }
        CounterSet {
            rx_bytes: delta(self.rx_bytes, previous.rx_bytes),
            rx_pkts: delta(self.rx_pkts, previous.rx_pkts),
            tx_bytes: delta(self.tx_bytes, previous.tx_bytes),
            tx_pkts: delta(self.tx_pkts, previous.tx_pkts),
        }
    }

    /// The wire form: the delta fields the backend's
    /// conversion divides by the sample period.
    pub fn to_wire(&self) -> Value {
        json!({
            "rx_bytes": self.rx_bytes,
            "rx_pkts": self.rx_pkts,
            "tx_bytes": self.tx_bytes,
            "tx_pkts": self.tx_pkts,
        })
    }
}

/// Parses `vppctl show interface` output into cumulative
/// counters by interface name. The output is one block
/// per interface: a header line (`name idx state mtu
/// ...`) followed by indented counter lines (`rx packets
/// N`, `rx bytes N`, `tx packets N`, `tx bytes N`, plus
/// error/drop lines this ignores). Interfaces in any
/// state are returned — the original kept only `up`
/// ones, which made a down tunnel vanish from the
/// statistics instead of reporting zero traffic; the
/// caller decides what a missing entry means.
pub fn parse_show_interface(text: &str) -> BTreeMap<String, CounterSet> {
    let mut out: BTreeMap<String, CounterSet> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            // Header line: `name idx state mtu ...`, and
            // the first counter rides on the same line
            // (`... rx packets N`). The column title row
            // (`Name Idx State MTU ...`) has a
            // non-numeric index and is skipped.
            let parts: Vec<&str> = line.split_whitespace().collect();
            current = match (parts.first(), parts.get(1)) {
                (Some(name), Some(idx)) if idx.parse::<u32>().is_ok() => {
                    out.entry(name.to_string()).or_default();
                    Some(name.to_string())
                }
                _ => None,
            };
            if let Some(name) = &current {
                for window in parts.windows(3) {
                    if let Ok(value) = window[2].parse::<u64>() {
                        let counters = out.entry(name.clone()).or_default();
                        match (window[0], window[1]) {
                            ("rx", "packets") => counters.rx_pkts = value,
                            ("rx", "bytes") => counters.rx_bytes = value,
                            ("tx", "packets") => counters.tx_pkts = value,
                            ("tx", "bytes") => counters.tx_bytes = value,
                            _ => {}
                        }
                    }
                }
            }
            continue;
        }
        let Some(name) = &current else { continue };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let Ok(value) = parts[2].parse::<u64>() else {
            continue;
        };
        let counters = out.entry(name.clone()).or_default();
        match (parts[0], parts[1]) {
            ("rx", "packets") => counters.rx_pkts = value,
            ("rx", "bytes") => counters.rx_bytes = value,
            ("tx", "packets") => counters.tx_pkts = value,
            ("tx", "bytes") => counters.tx_bytes = value,
            _ => {}
        }
    }
    out
}

/// Reads one kernel device's cumulative counters from
/// `<sys_class_net>/<name>/statistics`. `None` when any
/// counter file is missing or unparsable (device absent,
/// or not a real netdev).
pub fn read_sysfs_counters(sys_class_net: &Path, name: &str) -> Option<CounterSet> {
    // Device names come from the plan/inventory, never
    // from the wire, but a name with a separator must
    // still not escape the sysfs root.
    if name.is_empty() || name.contains('/') || name.contains("..") {
        return None;
    }
    let dir = sys_class_net.join(name).join("statistics");
    let read = |file: &str| -> Option<u64> {
        std::fs::read_to_string(dir.join(file))
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    Some(CounterSet {
        rx_bytes: read("rx_bytes")?,
        rx_pkts: read("rx_packets")?,
        tx_bytes: read("tx_bytes")?,
        tx_pkts: read("tx_packets")?,
    })
}

/// The persisted previous-sample snapshot: cumulative
/// counters by `stats:<key>` / `tunnel:<key>`, and when
/// the sample was taken (unix milliseconds), so the
/// reported period survives an agent restart between
/// polls.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PreviousSnapshot {
    /// When the snapshot was taken (unix milliseconds).
    #[serde(default)]
    pub at_unix_ms: u64,
    /// Cumulative counters by snapshot key.
    #[serde(default)]
    pub counters: BTreeMap<String, CounterSet>,
}

/// The snapshot file name in the agent state directory.
pub const PREVIOUS_SNAPSHOT_FILE: &str = "stats-previous.json";

fn snapshot_path(state_dir: &Path) -> PathBuf {
    state_dir.join(PREVIOUS_SNAPSHOT_FILE)
}

/// Loads the previous snapshot (empty when none was
/// persisted yet or it cannot be read/parsed — the next
/// sample then reports zero deltas and re-baselines).
pub fn load_previous(state_dir: &Path) -> PreviousSnapshot {
    match std::fs::read_to_string(snapshot_path(state_dir)) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => PreviousSnapshot::default(),
    }
}

/// Persists the snapshot with the store's stage + fsync
/// + rename discipline.
pub fn save_previous(state_dir: &Path, snapshot: &PreviousSnapshot) -> Result<(), String> {
    let staging = state_dir.join(format!("{PREVIOUS_SNAPSHOT_FILE}.staging"));
    let target = snapshot_path(state_dir);
    let write = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&staging)?;
        file.write_all(
            serde_json::to_string(snapshot)
                .unwrap_or_default()
                .as_bytes(),
        )?;
        file.sync_all()?;
        std::fs::rename(&staging, &target)
    })();
    write.map_err(|err| format!("cannot persist statistics snapshot: {err}"))
}

/// How fresh a quality measurement must be (seconds) to
/// decide a tunnel's reported `status`. The monitor
/// publishes on its tick while it runs; a measurement
/// older than this means the monitor stopped, and the
/// tunnel's status is honestly absent rather than a
/// stale `up`.
pub const QUALITY_FRESH_SECS: u64 = 120;

/// Builds the `stats` and `tunnel_stats` objects of one
/// `get-device-stats` entry from the wanted devices,
/// their freshly read cumulative counters (by snapshot
/// key; absent = unreadable this sample), the previous
/// snapshot, and the quality monitor's published state.
/// Returns the two objects and the snapshot to persist:
/// readable devices advance to their current counters,
/// unreadable ones keep their previous baseline, and
/// devices no longer wanted are dropped.
pub fn build_stats_objects(
    wanted: &[StatInterface],
    current: &BTreeMap<String, CounterSet>,
    previous: &PreviousSnapshot,
    quality: &BTreeMap<String, QualityEntry>,
    now_unix: u64,
) -> (Value, Value, PreviousSnapshot) {
    let mut stats = serde_json::Map::new();
    let mut tunnel_stats = serde_json::Map::new();
    let mut next = PreviousSnapshot {
        at_unix_ms: now_unix.saturating_mul(1000),
        counters: BTreeMap::new(),
    };
    for entry in wanted {
        let snapshot_key = entry.snapshot_key();
        let delta = match current.get(&snapshot_key) {
            Some(counters) => {
                next.counters.insert(snapshot_key.clone(), *counters);
                match previous.counters.get(&snapshot_key) {
                    Some(prev) => counters.delta_since(prev),
                    // First sight: baseline only, zero
                    // delta — the original likewise
                    // reported nothing until it had a
                    // previous sample.
                    None => CounterSet::default(),
                }
            }
            None => {
                if let Some(prev) = previous.counters.get(&snapshot_key) {
                    next.counters.insert(snapshot_key.clone(), *prev);
                }
                CounterSet::default()
            }
        };
        let mut row = delta.to_wire();
        if entry.tunnel {
            // Quality (rtt/drop/status) rides only when
            // the monitor has a fresh measurement for
            // this tunnel; counters are reported either
            // way (the original dropped the whole tunnel
            // entry when its quality side had none).
            if let Some(measured) = quality.get(&format!("tunnel-{}", entry.key)) {
                if now_unix.saturating_sub(measured.at_unix) <= QUALITY_FRESH_SECS {
                    row["rtt"] = json!(measured.delay_ms);
                    row["drop_rate"] = json!(measured.loss_pct);
                    row["status"] = json!(if measured.loss_pct < 100.0 {
                        "up"
                    } else {
                        "down"
                    });
                }
            }
            tunnel_stats.insert(entry.key.clone(), row);
        } else {
            stats.insert(entry.key.clone(), row);
        }
    }
    (Value::Object(stats), Value::Object(tunnel_stats), next)
}

/// The sample period in seconds to report: the elapsed
/// time since the persisted previous sample when there
/// is one (it survives restarts and extra read-triggered
/// polls), else the channel loop's since-last-poll
/// figure. Zero means "no baseline" and the backend
/// stores zero rates for the entry.
pub fn sample_period_secs(
    previous: &PreviousSnapshot,
    now_unix_ms: u64,
    channel_period_secs: u64,
) -> f64 {
    if previous.at_unix_ms > 0 && now_unix_ms > previous.at_unix_ms {
        (now_unix_ms - previous.at_unix_ms) as f64 / 1000.0
    } else {
        channel_period_secs as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counters(rx_bytes: u64, rx_pkts: u64, tx_bytes: u64, tx_pkts: u64) -> CounterSet {
        CounterSet {
            rx_bytes,
            rx_pkts,
            tx_bytes,
            tx_pkts,
        }
    }

    #[test]
    fn show_interface_parsing_reads_counter_blocks() {
        // Shape of `vppctl show interface` on the pinned
        // VPP (header + indented counters, error lines
        // interleaved).
        let text = "\
              Name               Idx    State  MTU (L3/IP4/IP6/MPLS)     Counter          Count
local0                            0     down          0/0/0/0
GigabitEthernet0/8/0              1      up         9000/0/0/0     rx packets                 1234
                                                                    rx bytes                 987654
                                                                    tx packets                  555
                                                                    tx bytes                  444333
                                                                    drops                        2
vxlan_tunnel0                     7      up         9000/0/0/0     rx packets                   27
                                                                    rx bytes                   4321
                                                                    tx packets                   19
                                                                    tx bytes                   2345
";
        let parsed = parse_show_interface(text);
        assert_eq!(
            parsed.get("GigabitEthernet0/8/0"),
            Some(&counters(987654, 1234, 444333, 555))
        );
        assert_eq!(
            parsed.get("vxlan_tunnel0"),
            Some(&counters(4321, 27, 2345, 19))
        );
        // A down interface with no counter lines is
        // present with zeros, not missing.
        assert_eq!(parsed.get("local0"), Some(&CounterSet::default()));
        assert!(!parsed.contains_key("Name"));
    }

    #[test]
    fn sysfs_counters_read_statistics_files() {
        let dir = tempfile::tempdir().unwrap();
        let stats = dir.path().join("fwvx1").join("statistics");
        std::fs::create_dir_all(&stats).unwrap();
        for (file, value) in [
            ("rx_bytes", "1000\n"),
            ("rx_packets", "10\n"),
            ("tx_bytes", "2000\n"),
            ("tx_packets", "20\n"),
        ] {
            std::fs::write(stats.join(file), value).unwrap();
        }
        assert_eq!(
            read_sysfs_counters(dir.path(), "fwvx1"),
            Some(counters(1000, 10, 2000, 20))
        );
        assert_eq!(read_sysfs_counters(dir.path(), "fwvx2"), None);
        assert_eq!(read_sysfs_counters(dir.path(), "../fwvx1"), None);
    }

    #[test]
    fn delta_handles_counter_reset_per_counter() {
        let prev = counters(1000, 10, 2000, 20);
        assert_eq!(
            counters(1500, 15, 2600, 26).delta_since(&prev),
            counters(500, 5, 600, 6)
        );
        // Device recreated: counters restart near zero;
        // the delta is the traffic since recreation.
        assert_eq!(
            counters(30, 2, 40, 3).delta_since(&prev),
            counters(30, 2, 40, 3)
        );
    }

    fn wanted() -> Vec<StatInterface> {
        vec![
            StatInterface {
                key: "pci:0000:00:08.0".to_string(),
                tunnel: false,
                device: "enp0s8".to_string(),
                kernel: true,
            },
            StatInterface {
                key: "1".to_string(),
                tunnel: true,
                device: "fwvx1".to_string(),
                kernel: true,
            },
        ]
    }

    #[test]
    fn build_objects_deltas_quality_and_baselines() {
        let mut previous = PreviousSnapshot {
            at_unix_ms: 1_000_000,
            counters: BTreeMap::new(),
        };
        previous.counters.insert(
            "stats:pci:0000:00:08.0".to_string(),
            counters(1000, 10, 2000, 20),
        );
        previous
            .counters
            .insert("tunnel:1".to_string(), counters(500, 5, 600, 6));
        let mut current = BTreeMap::new();
        current.insert(
            "stats:pci:0000:00:08.0".to_string(),
            counters(4000, 40, 8000, 80),
        );
        current.insert("tunnel:1".to_string(), counters(3500, 35, 6600, 66));
        let mut quality = BTreeMap::new();
        quality.insert(
            "tunnel-1".to_string(),
            QualityEntry {
                loss_pct: 2.5,
                delay_ms: 12.0,
                jitter_ms: 1.0,
                at_unix: 1030,
            },
        );
        let (stats, tunnels, next) =
            build_stats_objects(&wanted(), &current, &previous, &quality, 1030);
        assert_eq!(stats["pci:0000:00:08.0"]["rx_bytes"], json!(3000));
        assert_eq!(stats["pci:0000:00:08.0"]["tx_pkts"], json!(60));
        assert_eq!(tunnels["1"]["rx_bytes"], json!(3000));
        assert_eq!(tunnels["1"]["status"], json!("up"));
        assert_eq!(tunnels["1"]["rtt"], json!(12.0));
        assert_eq!(tunnels["1"]["drop_rate"], json!(2.5));
        assert_eq!(next.at_unix_ms, 1_030_000);
        assert_eq!(
            next.counters.get("tunnel:1"),
            Some(&counters(3500, 35, 6600, 66))
        );
    }

    #[test]
    fn build_objects_first_sight_stale_quality_and_unreadable() {
        let previous = PreviousSnapshot::default();
        let mut current = BTreeMap::new();
        current.insert("tunnel:1".to_string(), counters(500, 5, 600, 6));
        let mut quality = BTreeMap::new();
        quality.insert(
            "tunnel-1".to_string(),
            QualityEntry {
                loss_pct: 0.0,
                delay_ms: 5.0,
                jitter_ms: 0.0,
                at_unix: 100,
            },
        );
        // now is far past the quality measurement, the
        // physical interface is unreadable, and the
        // tunnel is seen for the first time.
        let (stats, tunnels, next) =
            build_stats_objects(&wanted(), &current, &previous, &quality, 10_000);
        assert_eq!(stats["pci:0000:00:08.0"]["rx_bytes"], json!(0));
        assert_eq!(tunnels["1"]["rx_bytes"], json!(0));
        assert!(tunnels["1"].get("status").is_none());
        assert!(tunnels["1"].get("rtt").is_none());
        // The unreadable interface keeps no baseline; the
        // tunnel's first counters become the baseline.
        assert!(!next.counters.contains_key("stats:pci:0000:00:08.0"));
        assert_eq!(
            next.counters.get("tunnel:1"),
            Some(&counters(500, 5, 600, 6))
        );
    }

    #[test]
    fn period_prefers_persisted_elapsed() {
        let previous = PreviousSnapshot {
            at_unix_ms: 1_000_000,
            counters: BTreeMap::new(),
        };
        assert_eq!(sample_period_secs(&previous, 1_030_500, 0), 30.5);
        assert_eq!(
            sample_period_secs(&PreviousSnapshot::default(), 1_030_500, 30),
            30.0
        );
    }
}
