// SPDX-License-Identifier: Apache-2.0
//! BE-05 load harness for the management backend store forms.
//!
//! This is an operator/developer measurement tool, not a test:
//! `cargo test --all-targets` compiles it but never runs it.
//! Run it explicitly in release mode, for example:
//!
//! ```text
//! cargo run --release --example load_harness -- \
//!   --fleets 10,50,100,250,500 --rounds 3
//! ```
//!
//! Each fleet size gets a fresh store seeded to steady state:
//! every device already carries `--history` stored statistics
//! entries (the backend's retention cap by default), because a
//! statistics poll reads that whole document, appends one entry
//! and rewrites it. Fake devices hold real WebSocket channels
//! and answer the backend's jobs. The backend's own periodic
//! poll is parked with `STATS_POLL_PERIOD` so rounds are
//! triggered deterministically through
//! `GET /api/devices/{id}/status`, which takes the same
//! `get-device-stats` poll and store path (plus the HTTP/auth
//! reads the periodic task does not pay, so the ingest numbers
//! are conservative). A round is one synchronized poll of the
//! whole fleet; at the original 30-second cadence it must
//! finish well inside 30 seconds or poll work accumulates.
//! Idle time between rounds is compressed out.
//!
//! PostgreSQL comparison: pass a maintenance-database URL and
//! the harness creates (and drops) one throwaway database per
//! fleet size:
//!
//! ```text
//! cargo run --release --example load_harness -- \
//!   --database-url postgres://postgres@127.0.0.1:5432/postgres
//! ```
//!
//! The load generator and backend share this process and host;
//! reported numbers are therefore a co-located measurement,
//! not a claim about a backend alone on separate hardware.

use futures_util::{SinkExt, StreamExt};
use reflexion_backend::app::{build_router, AppState};
use reflexion_backend::auth;
use reflexion_backend::config::Config;
use reflexion_backend::mail::LogMailer;
use reflexion_backend::store::{
    AccountRecord, DeviceRecord, DocRecord, MemberRecord, OrganizationRecord, Store, UserRecord,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Clone)]
struct Args {
    fleets: Vec<usize>,
    rounds: usize,
    interfaces: usize,
    tunnels: usize,
    history: usize,
    readers: usize,
    database_url: Option<String>,
    work_dir: Option<PathBuf>,
    keep: bool,
    json: bool,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            fleets: vec![10, 50, 100, 250, 500],
            rounds: 3,
            interfaces: 4,
            tunnels: 2,
            history: 1000,
            readers: 4,
            database_url: None,
            work_dir: None,
            keep: false,
            json: false,
        }
    }
}

fn parse_args() -> Result<Args, BoxError> {
    let mut args = Args::default();
    let mut iter = std::env::args().skip(1);
    while let Some(flag) = iter.next() {
        let mut value = || {
            iter.next()
                .ok_or_else(|| -> BoxError { format!("{flag} needs a value").into() })
        };
        match flag.as_str() {
            "--fleets" => {
                args.fleets = value()?
                    .split(',')
                    .map(|part| part.trim().parse::<usize>())
                    .collect::<Result<Vec<_>, _>>()?;
            }
            "--rounds" => args.rounds = value()?.parse()?,
            "--interfaces" => args.interfaces = value()?.parse()?,
            "--tunnels" => args.tunnels = value()?.parse()?,
            "--history" => args.history = value()?.parse()?,
            "--readers" => args.readers = value()?.parse()?,
            "--database-url" => args.database_url = Some(value()?),
            "--work-dir" => args.work_dir = Some(PathBuf::from(value()?)),
            "--keep" => args.keep = true,
            "--json" => args.json = true,
            "--help" | "-h" => {
                println!(
                    "usage: load_harness [--fleets 10,50,100,250,500] [--rounds 3] \
                     [--interfaces 4] [--tunnels 2] [--history 1000] [--readers 4] \
                     [--database-url postgres://.../postgres | sqlite:///path/load-{{fleet}}.db] \
                     [--work-dir DIR] [--keep] [--json]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    if args.fleets.is_empty() || args.fleets.contains(&0) {
        return Err("--fleets must list positive fleet sizes".into());
    }
    if args.rounds == 0 || args.interfaces == 0 {
        return Err("--rounds and --interfaces must be positive".into());
    }
    Ok(args)
}

#[derive(Debug, Clone)]
struct DeviceSeed {
    id: String,
    machine_id: String,
    token: String,
}

#[derive(Debug, Clone, Serialize)]
struct Phase {
    requests: usize,
    errors: usize,
    timeouts: usize,
    bytes: u64,
    wall_secs: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
struct FleetReport {
    store: String,
    store_version: String,
    fleet: usize,
    interfaces: usize,
    tunnels: usize,
    history_entries: usize,
    stats_doc_bytes: usize,
    seed_secs: f64,
    connect_secs: f64,
    ingest_round_secs: Vec<f64>,
    ingest_round_median_secs: f64,
    ingest_round_max_secs: f64,
    ingest_stored_per_sec_median: f64,
    ingest_offered_per_sec_at_30s: f64,
    ingest_errors: usize,
    ingest_timeouts: usize,
    ingest_missing_stored: usize,
    status: Phase,
    health: Phase,
    configuration: Phase,
    mixed_ingest: Phase,
    mixed_readers: Phase,
    db_mib_seeded: f64,
    db_mib_after_raw: f64,
    db_mib_after_checkpoint: f64,
    db_growth_mib_checkpointed: f64,
    saturated: bool,
    saturation_reasons: Vec<String>,
}

#[derive(Debug, Clone)]
struct Outcome {
    latency: Duration,
    bytes: u64,
    timeout: bool,
    error: bool,
}

fn percentile(sorted_ms: &[f64], q: f64) -> f64 {
    if sorted_ms.is_empty() {
        return 0.0;
    }
    let rank = ((sorted_ms.len() as f64) * q).ceil() as usize;
    sorted_ms[rank.saturating_sub(1).min(sorted_ms.len() - 1)]
}

fn phase(outcomes: &[Outcome], wall: Duration) -> Phase {
    let mut ms: Vec<f64> = outcomes
        .iter()
        .map(|outcome| outcome.latency.as_secs_f64() * 1000.0)
        .collect();
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Phase {
        requests: outcomes.len(),
        errors: outcomes.iter().filter(|outcome| outcome.error).count(),
        timeouts: outcomes.iter().filter(|outcome| outcome.timeout).count(),
        bytes: outcomes.iter().map(|outcome| outcome.bytes).sum(),
        wall_secs: wall.as_secs_f64(),
        p50_ms: percentile(&ms, 0.50),
        p95_ms: percentile(&ms, 0.95),
        p99_ms: percentile(&ms, 0.99),
        max_ms: ms.last().copied().unwrap_or(0.0),
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    percentile(&sorted, 0.50)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn interface_names(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("eth{index}")).collect()
}

fn interfaces_value(count: usize) -> Value {
    Value::Array(
        interface_names(count)
            .iter()
            .enumerate()
            .map(|(index, name)| {
                json!({
                    "devId": format!("pci-0000:00:{:02x}.0", index + 3),
                    "name": name,
                    "link": "up",
                    "ip": format!("192.0.2.{}", index + 2),
                    "mask": "255.255.255.0",
                })
            })
            .collect(),
    )
}

fn raw_stats_entry(
    utc: i64,
    device_index: usize,
    round: u64,
    interfaces: usize,
    tunnels: usize,
) -> Value {
    let mut stats = serde_json::Map::new();
    for (index, name) in interface_names(interfaces).iter().enumerate() {
        let base =
            1_000_000_000_u64 + (device_index as u64) * 10_000_000 + (index as u64) * 1_000_000;
        stats.insert(
            name.clone(),
            json!({
                "rx_bytes": base + round * 3_000_000,
                "rx_pkts": base / 1000 + round * 20_000,
                "tx_bytes": base / 2 + round * 1_500_000,
                "tx_pkts": base / 2000 + round * 10_000,
            }),
        );
    }
    let mut tunnel_stats = serde_json::Map::new();
    for index in 0..tunnels {
        let base = 500_000_000_u64 + (device_index as u64) * 5_000_000 + (index as u64) * 500_000;
        tunnel_stats.insert(
            format!("tunnel-{index}"),
            json!({
                "rx_bytes": base + round * 1_000_000,
                "rx_pkts": base / 1000 + round * 8_000,
                "tx_bytes": base / 2 + round * 500_000,
                "tx_pkts": base / 2000 + round * 4_000,
                "status": "up",
                "rtt": 12.5,
                "drop_rate": 0.001,
            }),
        );
    }
    json!({
        "ok": 1,
        "period": 30,
        "utc": utc,
        "running": true,
        "state": "running",
        "stats": stats,
        "application_stats": {},
        "tunnel_stats": tunnel_stats,
    })
}

fn stored_stats_entry(time: i64, interfaces: usize, tunnels: usize) -> Value {
    let mut stats = serde_json::Map::new();
    for name in interface_names(interfaces) {
        stats.insert(
            name,
            json!({
                "rx_bps": 100_000.0,
                "tx_bps": 50_000.0,
                "rx_pps": 666.666_666_666_666_6,
                "tx_pps": 333.333_333_333_333_3,
            }),
        );
    }
    let mut tunnel_rows = serde_json::Map::new();
    for index in 0..tunnels {
        tunnel_rows.insert(
            format!("tunnel-{index}"),
            json!({
                "rx_bps": 33_333.333_333_333_336,
                "tx_bps": 16_666.666_666_666_668,
                "rx_pps": 266.666_666_666_666_7,
                "tx_pps": 133.333_333_333_333_34,
                "status": "up",
                "rtt": 12.5,
                "drop_rate": 0.001,
            }),
        );
    }
    json!({ "time": time, "stats": stats, "tunnels": tunnel_rows })
}

struct PreparedStore {
    store: Store,
    kind: String,
    sqlite_path: Option<PathBuf>,
    postgres_cleanup: Option<(String, String)>,
}

async fn prepare_store(
    args: &Args,
    fleet: usize,
    work_dir: &Path,
) -> Result<PreparedStore, BoxError> {
    if let Some(url) = &args.database_url {
        if url.starts_with("postgres://") || url.starts_with("postgresql://") {
            let name = format!("reflexion_load_{}_{fleet}", std::process::id());
            let admin = sqlx::PgPool::connect(url).await?;
            sqlx::query(&format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"))
                .execute(&admin)
                .await?;
            sqlx::query(&format!("CREATE DATABASE \"{name}\""))
                .execute(&admin)
                .await?;
            admin.close().await;
            let root = url.split('?').next().unwrap_or(url);
            let root = root.rsplit_once('/').map(|(head, _)| head).unwrap_or(root);
            let store = Store::connect(&format!("{root}/{name}")).await?;
            return Ok(PreparedStore {
                store,
                kind: "postgres".to_string(),
                sqlite_path: None,
                postgres_cleanup: Some((url.clone(), name)),
            });
        }
        if url.starts_with("sqlite:") {
            if !url.contains("{fleet}") && args.fleets.len() > 1 {
                return Err(
                    "a sqlite --database-url sweeping several fleets must contain {fleet}".into(),
                );
            }
            let concrete = url.replace("{fleet}", &fleet.to_string());
            let path = sqlite_path_from_url(&concrete);
            if let Some(path) = &path {
                remove_sqlite_files(path);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            let store = Store::connect(&concrete).await?;
            return Ok(PreparedStore {
                store,
                kind: "sqlite".to_string(),
                sqlite_path: path,
                postgres_cleanup: None,
            });
        }
        return Err("--database-url must be postgres:// or sqlite:".into());
    }
    let path = work_dir.join(format!("load-{fleet}.db"));
    remove_sqlite_files(&path);
    let store = Store::connect(&format!("sqlite://{}", path.display())).await?;
    Ok(PreparedStore {
        store,
        kind: "sqlite".to_string(),
        sqlite_path: Some(path),
        postgres_cleanup: None,
    })
}

fn sqlite_path_from_url(url: &str) -> Option<PathBuf> {
    let rest = url
        .strip_prefix("sqlite://")
        .or_else(|| url.strip_prefix("sqlite:"))?;
    let path = rest.split('?').next().unwrap_or(rest);
    if path == ":memory:" || path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

fn remove_sqlite_files(path: &Path) {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let candidate = PathBuf::from(format!("{}{suffix}", path.display()));
        let _ = std::fs::remove_file(candidate);
    }
}

fn sqlite_files_bytes(path: &Path) -> u64 {
    ["", "-wal", "-shm"]
        .iter()
        .map(|suffix| {
            std::fs::metadata(format!("{}{suffix}", path.display()))
                .map(|meta| meta.len())
                .unwrap_or(0)
        })
        .sum()
}

async fn db_bytes(prepared: &PreparedStore, checkpoint: bool) -> Result<u64, BoxError> {
    match &prepared.store {
        Store::Sqlite(pool) => {
            if checkpoint {
                let _row = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
                    .fetch_one(pool)
                    .await?;
            }
            Ok(prepared
                .sqlite_path
                .as_deref()
                .map(sqlite_files_bytes)
                .unwrap_or(0))
        }
        Store::Postgres(pool) => {
            let bytes: i64 = sqlx::query_scalar("SELECT pg_database_size(current_database())")
                .fetch_one(pool)
                .await?;
            Ok(bytes.max(0) as u64)
        }
    }
}

async fn store_version(store: &Store) -> String {
    match store {
        Store::Sqlite(pool) => {
            let version: Result<String, _> = sqlx::query_scalar("SELECT sqlite_version()")
                .fetch_one(pool)
                .await;
            let journal: Result<String, _> = sqlx::query_scalar("PRAGMA journal_mode")
                .fetch_one(pool)
                .await;
            let synchronous: Result<i64, _> = sqlx::query_scalar("PRAGMA synchronous")
                .fetch_one(pool)
                .await;
            format!(
                "sqlite {} journal={} synchronous={}",
                version.unwrap_or_else(|_| "unknown".to_string()),
                journal.unwrap_or_else(|_| "unknown".to_string()),
                synchronous
                    .map(|value| value.to_string())
                    .unwrap_or_else(|_| "unknown".to_string()),
            )
        }
        Store::Postgres(pool) => sqlx::query_scalar::<_, String>("SELECT version()")
            .fetch_one(pool)
            .await
            .unwrap_or_else(|_| "postgres unknown".to_string()),
    }
}

async fn stored_count(store: &Store, expected_utc: i64) -> Result<i64, BoxError> {
    let count = match store {
        Store::Sqlite(pool) => {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM docs WHERE collection = 'devicestats' \
                 AND json_extract(payload, '$.lastRaw.utc') = ?",
            )
            .bind(expected_utc)
            .fetch_one(pool)
            .await?
        }
        Store::Postgres(pool) => {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM docs WHERE collection = 'devicestats' \
                 AND payload -> 'lastRaw' ->> 'utc' = $1",
            )
            .bind(expected_utc.to_string())
            .fetch_one(pool)
            .await?
        }
    };
    Ok(count)
}

async fn seed(
    store: &Store,
    args: &Args,
    fleet: usize,
    base_utc: i64,
) -> Result<(Vec<DeviceSeed>, String, usize), BoxError> {
    store.init_schema().await?;
    store.init_resource_schema().await?;
    store.init_device_schema().await?;
    store.init_doc_schema().await?;

    let account_id = auth::new_id();
    let org_id = auth::new_id();
    let user_id = auth::new_id();
    store
        .insert_account(&AccountRecord {
            id: account_id.clone(),
            name: "Load harness account".to_string(),
            payload: json!({ "country": "JP" }),
        })
        .await?;
    store
        .insert_organization(&OrganizationRecord {
            id: org_id.clone(),
            account_id: account_id.clone(),
            name: "Load harness organization".to_string(),
            payload: json!({ "group": "load" }),
        })
        .await?;
    store
        .insert_user(&UserRecord {
            id: user_id.clone(),
            username: "load@example.invalid".to_string(),
            account_id: account_id.clone(),
            state: "verified".to_string(),
            payload: json!({
                "name": "Load Operator",
                "admin": true,
                "defaultOrg": org_id,
            }),
        })
        .await?;
    store
        .insert_member(&MemberRecord {
            id: auth::new_id(),
            org_id: org_id.clone(),
            user_id: user_id.clone(),
            payload: json!({ "role": "admin" }),
        })
        .await?;

    let entries: Vec<Value> = (0..args.history)
        .map(|index| {
            let offset = (args.history - 1 - index) as i64 * 30;
            stored_stats_entry(base_utc - offset, args.interfaces, args.tunnels)
        })
        .collect();
    let mut devices = Vec::with_capacity(fleet);
    let mut stats_doc_bytes = 0_usize;
    for index in 0..fleet {
        let id = auth::new_id();
        let machine_id = format!("load-{index:05}");
        let token = format!("load-token-{index:05}");
        let name = format!("load-device-{index:05}");
        let interfaces = interfaces_value(args.interfaces);
        store
            .insert_device(&DeviceRecord {
                id: id.clone(),
                org_id: org_id.clone(),
                name: name.clone(),
                payload: json!({
                    "name": name,
                    "machineId": machine_id,
                    "deviceToken": token,
                    "isApproved": true,
                    "isConnected": false,
                    "interfaces": interfaces,
                    "versions": { "agent": "6.5.1" },
                    "configVersion": 1,
                    "lastAppliedConfig": {
                        "version": 1,
                        "device": name,
                        "interfaces": interfaces,
                    },
                }),
            })
            .await?;
        let payload = json!({
            "entries": entries,
            "lastRaw": raw_stats_entry(base_utc, index, 0, args.interfaces, args.tunnels),
        });
        stats_doc_bytes = payload.to_string().len();
        store
            .insert_doc(&DocRecord {
                collection: "devicestats".to_string(),
                id: id.clone(),
                org_id: org_id.clone(),
                account_id: String::new(),
                payload,
            })
            .await?;
        devices.push(DeviceSeed {
            id,
            machine_id,
            token,
        });
    }

    let jwt = auth::issue_access_token(
        "load-user-secret",
        &user_id,
        "load@example.invalid",
        true,
        Some(org_id),
        Some("Load harness organization".to_string()),
        Some(account_id),
        Some("Load harness account".to_string()),
        3600,
    )?;
    Ok((devices, jwt, stats_doc_bytes))
}

async fn fake_device(
    base_ws: String,
    device: DeviceSeed,
    device_index: usize,
    base_utc: i64,
    interfaces: usize,
    tunnels: usize,
) -> Result<(), BoxError> {
    let url = format!("{base_ws}/{}?token={}", device.machine_id, device.token);
    let mut request = url.into_client_request()?;
    request
        .headers_mut()
        .insert("User-Agent", "reflexion-agent/6.5.1".parse()?);
    request
        .headers_mut()
        .insert("Origin", base_ws.replacen("ws://", "http://", 1).parse()?);
    let (socket, _response) = tokio_tungstenite::connect_async(request).await?;
    let (mut sink, mut stream) = socket.split();
    let mut stats_round = 0_u64;
    while let Some(frame) = stream.next().await {
        match frame? {
            Message::Text(text) => {
                let Ok(request) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let seq = request.get("seq").cloned().unwrap_or(Value::Null);
                let verb = request
                    .get("msg")
                    .and_then(|msg| msg.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let message = match verb {
                    "get-device-stats" => {
                        stats_round += 1;
                        json!([raw_stats_entry(
                            base_utc + (stats_round as i64) * 30,
                            device_index,
                            stats_round,
                            interfaces,
                            tunnels,
                        )])
                    }
                    "get-device-info" => json!({
                        "device": "6.5.1",
                        "reflexionVersion": "0.1.0",
                        "components": {
                            "agent": { "version": "6.5.1" },
                            "router": { "version": "6.5.1" },
                            "vpp": { "version": "6.5.1" },
                            "frr": { "version": "6.5.1" },
                        },
                        "network": { "interfaces": [] },
                        "reconfig": "",
                    }),
                    "sync-device" => json!({
                        "version": request
                            .get("msg")
                            .and_then(|msg| msg.get("params"))
                            .and_then(|params| params.get("version"))
                            .cloned()
                            .unwrap_or(json!(1)),
                    }),
                    _ => json!({}),
                };
                let response = json!({
                    "seq": seq,
                    "msg": { "ok": 1, "message": message },
                });
                sink.send(Message::Text(response.to_string().into()))
                    .await?;
            }
            Message::Ping(payload) => sink.send(Message::Pong(payload)).await?,
            Message::Close(_) => break,
            _ => {}
        }
    }
    Ok(())
}

async fn one_request(
    client: reqwest::Client,
    url: String,
    jwt: String,
    barrier: Option<Arc<tokio::sync::Barrier>>,
) -> Outcome {
    if let Some(barrier) = barrier {
        barrier.wait().await;
    }
    let started = Instant::now();
    match client.get(&url).bearer_auth(&jwt).send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            match response.bytes().await {
                Ok(body) => Outcome {
                    latency: started.elapsed(),
                    bytes: body.len() as u64,
                    timeout: false,
                    error: !(200..300).contains(&(status as usize)),
                },
                Err(error) => Outcome {
                    latency: started.elapsed(),
                    bytes: 0,
                    timeout: error.is_timeout(),
                    error: true,
                },
            }
        }
        Err(error) => Outcome {
            latency: started.elapsed(),
            bytes: 0,
            timeout: error.is_timeout(),
            error: true,
        },
    }
}

async fn concurrent_phase(
    client: &reqwest::Client,
    base_url: &str,
    jwt: &str,
    devices: &[DeviceSeed],
    suffix: &str,
) -> (Vec<Outcome>, Duration) {
    let barrier = Arc::new(tokio::sync::Barrier::new(devices.len() + 1));
    let mut handles = Vec::with_capacity(devices.len());
    for device in devices {
        handles.push(tokio::spawn(one_request(
            client.clone(),
            format!("{base_url}/api/devices/{}{suffix}", device.id),
            jwt.to_string(),
            Some(barrier.clone()),
        )));
    }
    let started = Instant::now();
    barrier.wait().await;
    let mut outcomes = Vec::with_capacity(handles.len());
    for handle in handles {
        outcomes.push(handle.await.unwrap_or(Outcome {
            latency: started.elapsed(),
            bytes: 0,
            timeout: false,
            error: true,
        }));
    }
    (outcomes, started.elapsed())
}

async fn run_fleet(args: &Args, fleet: usize, work_dir: &Path) -> Result<FleetReport, BoxError> {
    let prepared = prepare_store(args, fleet, work_dir).await?;
    let base_utc = now_secs();
    let seed_started = Instant::now();
    let (devices, jwt, stats_doc_bytes) = seed(&prepared.store, args, fleet, base_utc).await?;
    let seed_secs = seed_started.elapsed().as_secs_f64();
    let db_seeded = db_bytes(&prepared, true).await?;

    let env: HashMap<String, String> = [
        ("CAPTCHA_ENFORCED".to_string(), "false".to_string()),
        (
            "USER_SECRET_KEY".to_string(),
            "load-user-secret".to_string(),
        ),
        (
            "DEVICE_SECRET_KEY".to_string(),
            "load-device-secret".to_string(),
        ),
        // Park the periodic task; rounds below trigger the same
        // poll/store path deterministically through /status.
        ("STATS_POLL_PERIOD".to_string(), "3600000".to_string()),
    ]
    .into_iter()
    .collect();
    let state = Arc::new(AppState {
        config: Config::from_sources(None, &env),
        store: prepared.store.clone(),
        mailer: Arc::new(LogMailer::default()),
        channels: Arc::new(reflexion_backend::device_api::ChannelRegistry::default()),
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let server_state = state.clone();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, build_router(server_state)).await;
    });
    let base_url = format!("http://127.0.0.1:{port}");
    let base_ws = format!("ws://127.0.0.1:{port}");

    let connect_started = Instant::now();
    let mut device_tasks = Vec::with_capacity(fleet);
    for (index, device) in devices.iter().enumerate() {
        device_tasks.push(tokio::spawn(fake_device(
            base_ws.clone(),
            device.clone(),
            index,
            base_utc,
            args.interfaces,
            args.tunnels,
        )));
    }
    let connect_deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if devices
            .iter()
            .all(|device| state.channels.is_connected(&device.machine_id))
        {
            break;
        }
        if Instant::now() > connect_deadline {
            return Err(format!("fleet {fleet}: devices did not all connect in 60s").into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let connect_secs = connect_started.elapsed().as_secs_f64();

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(fleet + args.readers + 8)
        .tcp_nodelay(true)
        .build()?;

    // Warm the HTTP connection pool and the store's page cache
    // with the configuration read; not a measured phase.
    let _ = concurrent_phase(&client, &base_url, &jwt, &devices, "/configuration").await;

    let mut ingest_round_secs = Vec::new();
    let mut status_outcomes = Vec::new();
    let mut ingest_wall = Duration::ZERO;
    let mut ingest_missing = 0_usize;
    for round in 1..=args.rounds {
        let (outcomes, wall) =
            concurrent_phase(&client, &base_url, &jwt, &devices, "/status").await;
        ingest_round_secs.push(wall.as_secs_f64());
        ingest_wall += wall;
        status_outcomes.extend(outcomes);
        let stored = stored_count(&prepared.store, base_utc + (round as i64) * 30).await?;
        ingest_missing += fleet.saturating_sub(stored.max(0) as usize);
    }
    let status = phase(&status_outcomes, ingest_wall);

    let (health_outcomes, health_wall) =
        concurrent_phase(&client, &base_url, &jwt, &devices, "/health").await;
    let health = phase(&health_outcomes, health_wall);
    let (config_outcomes, config_wall) =
        concurrent_phase(&client, &base_url, &jwt, &devices, "/configuration").await;
    let configuration = phase(&config_outcomes, config_wall);

    // Mixed phase: operator readers cycle the aggregate counts,
    // the fleet list and one device configuration while another
    // synchronized ingest round runs.
    let stop = Arc::new(AtomicBool::new(false));
    let reader_outcomes = Arc::new(Mutex::new(Vec::<Outcome>::new()));
    let reader_counter = Arc::new(AtomicU64::new(0));
    let mut reader_tasks = Vec::new();
    for _ in 0..args.readers {
        let client = client.clone();
        let base_url = base_url.clone();
        let jwt = jwt.clone();
        let devices = devices.clone();
        let stop = stop.clone();
        let reader_outcomes = reader_outcomes.clone();
        let reader_counter = reader_counter.clone();
        reader_tasks.push(tokio::spawn(async move {
            while !stop.load(Ordering::Relaxed) {
                let n = reader_counter.fetch_add(1, Ordering::Relaxed) as usize;
                let url = match n % 3 {
                    0 => format!("{base_url}/api/devices/statistics"),
                    1 => format!("{base_url}/api/devices"),
                    _ => format!(
                        "{base_url}/api/devices/{}/configuration",
                        devices[n % devices.len()].id
                    ),
                };
                let outcome = one_request(client.clone(), url, jwt.clone(), None).await;
                reader_outcomes.lock().unwrap().push(outcome);
            }
        }));
    }
    // Let readers get going before the ingest burst lands.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mixed_started = Instant::now();
    let (mixed_outcomes, mixed_wall) =
        concurrent_phase(&client, &base_url, &jwt, &devices, "/status").await;
    stop.store(true, Ordering::Relaxed);
    for task in reader_tasks {
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    }
    let mixed_elapsed = mixed_started.elapsed();
    let mixed_ingest = phase(&mixed_outcomes, mixed_wall);
    let mixed_round = args.rounds + 1;
    let mixed_stored = stored_count(&prepared.store, base_utc + (mixed_round as i64) * 30).await?;
    let mixed_missing = fleet.saturating_sub(mixed_stored.max(0) as usize);
    ingest_missing += mixed_missing;
    let reader_outcomes = reader_outcomes.lock().unwrap().clone();
    // Reader latencies were collected over the mixed window;
    // report that window as the phase wall time.
    let mixed_readers = phase(&reader_outcomes, mixed_elapsed);

    let db_after_raw = db_bytes(&prepared, false).await?;
    let db_after_checkpoint = db_bytes(&prepared, true).await?;

    server.abort();
    for task in device_tasks {
        task.abort();
    }
    drop(client);
    drop(state);

    let ingest_median = median(&ingest_round_secs);
    let ingest_max = ingest_round_secs.iter().copied().fold(0.0, f64::max);
    let ingest_errors = status.errors + mixed_ingest.errors;
    let ingest_timeouts = status.timeouts + mixed_ingest.timeouts;
    let mut reasons = Vec::new();
    if ingest_max > 30.0 {
        reasons.push(format!(
            "synchronized ingest round {ingest_max:.2}s exceeds the 30s poll period"
        ));
    }
    if ingest_errors > 0 {
        reasons.push(format!("{ingest_errors} ingest HTTP errors"));
    }
    if ingest_missing > 0 {
        reasons.push(format!(
            "{ingest_missing} polled statistics entries were not stored"
        ));
    }
    if mixed_readers.errors > 0 {
        reasons.push(format!(
            "{} operator-read errors during ingest",
            mixed_readers.errors
        ));
    }

    let report = FleetReport {
        store: prepared.kind.clone(),
        store_version: store_version(&prepared.store).await,
        fleet,
        interfaces: args.interfaces,
        tunnels: args.tunnels,
        history_entries: args.history,
        stats_doc_bytes,
        seed_secs,
        connect_secs,
        ingest_round_secs,
        ingest_round_median_secs: ingest_median,
        ingest_round_max_secs: ingest_max,
        ingest_stored_per_sec_median: if ingest_median > 0.0 {
            fleet as f64 / ingest_median
        } else {
            0.0
        },
        ingest_offered_per_sec_at_30s: fleet as f64 / 30.0,
        ingest_errors,
        ingest_timeouts,
        ingest_missing_stored: ingest_missing,
        status,
        health,
        configuration,
        mixed_ingest,
        mixed_readers,
        db_mib_seeded: db_seeded as f64 / 1_048_576.0,
        db_mib_after_raw: db_after_raw as f64 / 1_048_576.0,
        db_mib_after_checkpoint: db_after_checkpoint as f64 / 1_048_576.0,
        db_growth_mib_checkpointed: (db_after_checkpoint as f64 - db_seeded as f64) / 1_048_576.0,
        saturated: !reasons.is_empty(),
        saturation_reasons: reasons,
    };

    if !args.keep {
        if let Some((maintenance_url, name)) = &prepared.postgres_cleanup {
            // Detached per-connection poll tasks still hold the
            // old store; FORCE terminates their sessions.
            if let Ok(admin) = sqlx::PgPool::connect(maintenance_url).await {
                let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"))
                    .execute(&admin)
                    .await;
                admin.close().await;
            }
        }
        if let Some(path) = &prepared.sqlite_path {
            remove_sqlite_files(path);
        }
    }
    Ok(report)
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), BoxError> {
    let args = parse_args()?;
    let temp_dir;
    let work_dir = match &args.work_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir)?;
            dir.clone()
        }
        None => {
            temp_dir = tempfile::tempdir()?;
            temp_dir.path().to_path_buf()
        }
    };
    println!(
        "load harness: fleets={:?} rounds={} interfaces={} tunnels={} history={} readers={} \
         (synchronized 30s-cadence poll rounds, idle time compressed; \
         load generator co-located with the backend)",
        args.fleets, args.rounds, args.interfaces, args.tunnels, args.history, args.readers
    );
    println!(
        "| store | fleet | ingest round median/max (s) | stored/s | status p50/p95/p99 (ms) | \
         ingest errors/missing | health p95 (ms) | config p95 (ms) | reader p95 (ms)/errors | \
         DB seeded→after MiB | saturated |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|");
    for fleet in &args.fleets {
        let report = run_fleet(&args, *fleet, &work_dir).await?;
        println!(
            "| {} | {} | {:.3}/{:.3} | {:.1} | {:.1}/{:.1}/{:.1} | {}/{} | {:.1} | {:.1} | {:.1}/{} | {:.1}→{:.1} | {} |",
            report.store,
            report.fleet,
            report.ingest_round_median_secs,
            report.ingest_round_max_secs,
            report.ingest_stored_per_sec_median,
            report.status.p50_ms,
            report.status.p95_ms,
            report.status.p99_ms,
            report.ingest_errors,
            report.ingest_missing_stored,
            report.health.p95_ms,
            report.configuration.p95_ms,
            report.mixed_readers.p95_ms,
            report.mixed_readers.errors,
            report.db_mib_seeded,
            report.db_mib_after_checkpoint,
            if report.saturated { "yes" } else { "no" },
        );
        if !report.saturation_reasons.is_empty() {
            println!("  saturation: {}", report.saturation_reasons.join("; "));
        }
        if args.json {
            println!("JSON: {}", serde_json::to_string(&report)?);
        }
    }
    Ok(())
}
