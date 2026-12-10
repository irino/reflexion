// SPDX-License-Identifier: AGPL-3.0-or-later
//! Live injection of request sets into the running
//! daemon (AG-07): the mechanism behind
//! `reflexion-agent cli … inject_requests`.
//!
//! The original's `inject_requests` is a synchronous
//! Pyro RPC into its resident daemon: each request is
//! wrapped as `{seq, msg}` and pushed through the same
//! message handler the WebSocket receive loop uses, and
//! the caller gets the replies back immediately. This
//! agent has no RPC (its local control is the state
//! directory), so injection is a file-drop inbox in the
//! state directory instead:
//!
//! - the CLI writes one drop file,
//!   `inbox/<id>.json` — `{id, ignore_errors, requests}` —
//!   atomically (stage + rename), and waits briefly for
//!   the result record;
//! - a watcher thread in the daemon (spawned by
//!   `run`/`daemon`, whatever the channel's state) picks
//!   drops up in name order and dispatches every request
//!   through [`crate::client::handle_request`] — the
//!   engine-only entry of the very dispatch backend jobs
//!   take — with the debug conf's ignored list honoured
//!   at this receive point, as in the channel loop;
//! - the outcome lands in `inbox/<id>.result.json`:
//!   per-request replies plus the return value in the
//!   original's shape (see [`InjectResult::return_value`]).
//!   The CLI reads it, prints the per-request results and
//!   removes it; a result nobody collected stays on disk.
//!
//! The remaining semantic differences from the Pyro RPC
//! are deliberate and recorded (also in the design
//! document, internal-design §4):
//!
//! - **Queued, not synchronous.** A drop submitted while
//!   no daemon runs is not an error: it stays in the
//!   inbox and is processed by the next daemon that
//!   starts (the original fails the call with "Device
//!   management not running" unless its developer-only
//!   `-l` spawns a throwaway local agent). The CLI's
//!   wait is bounded; a timeout does not cancel the
//!   queued injection, it only stops the waiting.
//! - **At least once.** The drop is removed only after
//!   its result record is written, so a daemon killed
//!   mid-processing leaves the drop to be processed
//!   again on restart. The configuration verbs are
//!   converge-style and re-apply cleanly; an operator
//!   injecting one-shot actions should know a crash can
//!   repeat them.
//! - **The daemon's settings apply.** Translation uses
//!   the running daemon's plane / dataplane / target,
//!   not the CLI's `--plane` / `--dataplane` /
//!   `--ifname` (those tuned the pre-AG-07 offline
//!   runner; offline translation of a request set now
//!   lives on the `plan` command alone).

use crate::protocol::Request;
use crate::sync::SyncEngine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The state-dir subdirectory holding injection drops
/// and their result records.
pub const INBOX_DIR: &str = "inbox";

/// How long the watcher sleeps between inbox passes.
const WATCH_POLL: Duration = Duration::from_millis(500);

/// One request's outcome within an [`InjectResult`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestOutcome {
    /// The request's entity (`agent`, …), when it had one.
    pub entity: Option<String>,
    /// The request's verb, when it had one.
    pub message: Option<String>,
    /// Whether the daemon's reply was `ok: 1`.
    pub ok: bool,
    /// The reply body (`{ok, message[, identity]}`), as
    /// the channel would have sent it.
    pub response: Value,
}

/// The result record of one injection, written by the
/// daemon to `inbox/<id>.result.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InjectResult {
    /// The drop's id (its file stem).
    pub id: String,
    /// Whether every processed request answered `ok: 1`.
    pub ok: bool,
    /// The value the original's `inject_requests` would
    /// have returned, in its shape: the single request's
    /// reply body when the set held exactly one request;
    /// `{"ok": 0, "error": …}` when a request failed
    /// without `ignore_errors`; otherwise `{"ok": 1}` (a
    /// multi-request set returns nothing in the original,
    /// which its CLI renders as `{"ok": 1}` — even when
    /// `ignore_errors` let failures through; the failures
    /// are in [`InjectResult::results`] either way).
    pub return_value: Value,
    /// Per-request outcomes, in submission order. Without
    /// `ignore_errors` the list stops at the first
    /// failure, as the original stops injecting there.
    pub results: Vec<RequestOutcome>,
    /// When the daemon finished processing the drop.
    pub processed_unix: u64,
}

fn inbox_dir(state_dir: &Path) -> PathBuf {
    state_dir.join(INBOX_DIR)
}

/// The file a drop with this id is queued in.
pub fn drop_path(state_dir: &Path, id: &str) -> PathBuf {
    inbox_dir(state_dir).join(format!("{id}.json"))
}

/// The file a drop's result record lands in.
pub fn result_path(state_dir: &Path, id: &str) -> PathBuf {
    inbox_dir(state_dir).join(format!("{id}.result.json"))
}

/// The drop id sequence (per process; the timestamp and
/// pid in the id keep it unique across processes).
static DROP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_drop_id() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let counter = DROP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{millis}-{}-{counter}", std::process::id())
}

/// Writes `text` to `path` atomically (stage + fsync +
/// rename), the discipline the other state stores use.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let staging = path.with_extension("staging");
    let write = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&staging)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&staging, path)
    })();
    write.map_err(|err| format!("cannot write {}: {err}", path.display()))
}

/// Submits a request set to the daemon's inbox and
/// returns the drop id. The set is queued durably: it
/// is processed by the running daemon, or by the next
/// one that starts.
pub fn submit(state_dir: &Path, requests: &[Value], ignore_errors: bool) -> Result<String, String> {
    let dir = inbox_dir(state_dir);
    fs::create_dir_all(&dir).map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    let id = new_drop_id();
    let drop = json!({
        "id": id,
        "ignore_errors": ignore_errors,
        "requests": requests,
    });
    let text = serde_json::to_string(&drop).map_err(|err| format!("cannot serialize: {err}"))?;
    write_atomic(&drop_path(state_dir, &id), &text)?;
    Ok(id)
}

/// Reads a drop's result record, if the daemon has
/// written it.
pub fn read_result(state_dir: &Path, id: &str) -> Option<InjectResult> {
    let text = fs::read_to_string(result_path(state_dir, id)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Reads and removes a drop's result record (the CLI
/// consumes its own result).
pub fn take_result(state_dir: &Path, id: &str) -> Option<InjectResult> {
    let result = read_result(state_dir, id)?;
    let _ = fs::remove_file(result_path(state_dir, id));
    Some(result)
}

/// Waits up to `timeout` for a drop's result record,
/// polling every 100 ms.
pub fn await_result(state_dir: &Path, id: &str, timeout: Duration) -> Option<InjectResult> {
    let start = Instant::now();
    loop {
        if let Some(result) = read_result(state_dir, id) {
            return Some(result);
        }
        if start.elapsed() >= timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The drop files awaiting processing, oldest first
/// (the id's timestamp prefix sorts chronologically).
fn pending_drops(state_dir: &Path) -> Vec<PathBuf> {
    let dir = inbox_dir(state_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut drops: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.ends_with(".json") && !name.ends_with(".result.json") && !name.contains("staging")
        })
        .collect();
    drops.sort();
    drops
}

/// Dispatches one request through the daemon's job path,
/// honouring the ignored list at this receive point (as
/// the channel loop does).
fn dispatch(
    engine: &SyncEngine,
    ignored: &[String],
    seq: u64,
    request_value: &Value,
) -> RequestOutcome {
    let request = Request {
        seq: json!(seq),
        msg: request_value.clone(),
        host_id: None,
        jobid: None,
    };
    let response = if request
        .message()
        .is_some_and(|verb| ignored.iter().any(|v| v == verb))
    {
        request.ok(json!({}))
    } else {
        crate::client::handle_request(&request, engine, 0)
    };
    RequestOutcome {
        entity: request.entity().map(str::to_string),
        message: request.message().map(str::to_string),
        ok: response.msg.ok == 1,
        response: serde_json::to_value(&response.msg).unwrap_or(Value::Null),
    }
}

/// Processes one drop file: dispatches its requests in
/// order (stopping at the first failure unless the drop
/// carries `ignore_errors`), writes the result record,
/// and removes the drop. A malformed drop yields a
/// failed result record, so a poison drop cannot wedge
/// the queue behind it.
fn process_drop(state_dir: &Path, engine: &SyncEngine, ignored: &[String], path: &Path) {
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let parsed: Result<Value, String> = (|| {
        let text = fs::read_to_string(path)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        serde_json::from_str(&text).map_err(|err| format!("invalid drop JSON: {err}"))
    })();
    let result = match parsed {
        Ok(drop) => {
            let id = drop
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or(&stem)
                .to_string();
            let ignore_errors = drop
                .get("ignore_errors")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match drop.get("requests").and_then(Value::as_array) {
                Some(requests) => {
                    let mut results = Vec::new();
                    let mut first_error: Option<String> = None;
                    for (index, request) in requests.iter().enumerate() {
                        let outcome = dispatch(engine, ignored, index as u64 + 1, request);
                        if !outcome.ok && first_error.is_none() {
                            first_error = Some(match &outcome.response["message"] {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            });
                        }
                        let failed = !outcome.ok;
                        results.push(outcome);
                        if failed && !ignore_errors {
                            break;
                        }
                    }
                    let ok =
                        results.iter().all(|outcome| outcome.ok) && results.len() == requests.len();
                    let return_value = if !ok && !ignore_errors {
                        json!({ "ok": 0, "error": first_error.clone().unwrap_or_default() })
                    } else if requests.len() == 1 && results.len() == 1 {
                        results[0].response.clone()
                    } else {
                        json!({ "ok": 1 })
                    };
                    InjectResult {
                        id,
                        ok,
                        return_value,
                        results,
                        processed_unix: crate::dump::unix_now(),
                    }
                }
                None => InjectResult {
                    id,
                    ok: false,
                    return_value: json!({
                        "ok": 0,
                        "error": "the drop carries no requests array",
                    }),
                    results: Vec::new(),
                    processed_unix: crate::dump::unix_now(),
                },
            }
        }
        Err(err) => InjectResult {
            id: stem.clone(),
            ok: false,
            return_value: json!({ "ok": 0, "error": err }),
            results: Vec::new(),
            processed_unix: crate::dump::unix_now(),
        },
    };
    let text = serde_json::to_string_pretty(&result).unwrap_or_default();
    if let Err(err) = write_atomic(&result_path(state_dir, &result.id), &text) {
        eprintln!("inject: {err}");
        return;
    }
    // The drop is removed only once its result record is
    // durable (at-least-once: a crash in between leaves
    // the drop to be processed again).
    let _ = fs::remove_file(path);
}

/// One watcher pass: processes every pending drop,
/// returning how many were processed.
pub fn process_pending(state_dir: &Path, engine: &SyncEngine, ignored: &[String]) -> usize {
    let drops = pending_drops(state_dir);
    let count = drops.len();
    for drop in drops {
        process_drop(state_dir, engine, ignored, &drop);
    }
    count
}

/// Spawns the inbox watcher thread: a pass every
/// at the watch poll interval, for the daemon's lifetime. The watcher
/// is independent of the management channel — it runs
/// while the connection is stopped and in standalone
/// mode too, as the original's RPC service answers its
/// CLI regardless of the channel's state.
pub fn spawn_watcher(
    engine: Arc<SyncEngine>,
    state_dir: PathBuf,
    ignored: Vec<String>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || loop {
        process_pending(&state_dir, &engine, &ignored);
        std::thread::sleep(WATCH_POLL);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn engine(dir: &Path) -> SyncEngine {
        SyncEngine::new(dir).unwrap()
    }

    fn add_interface(dev_id: &str) -> Value {
        // The fork's add-interface shape, as the channel
        // tests use it.
        json!({
            "entity": "agent",
            "message": "add-interface",
            "params": { "dev_id": dev_id, "deviceType": "dpdk",
                        "type": "LAN", "dhcp": "no", "addr": "192.168.1.1/24",
                        "addr6": "" },
        })
    }

    /// A sync-device request carrying one interface — the
    /// canonical injectable set (an incremental verb on a
    /// fresh device legitimately waits for a sync first).
    fn sync_set(dev_id: &str) -> Value {
        json!({
            "entity": "agent",
            "message": "sync-device",
            "params": { "requests": [add_interface(dev_id)] },
        })
    }

    #[test]
    fn submit_process_roundtrip_applies_through_the_job_path() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        let id = submit(dir.path(), &[sync_set("pci:0000:00:08.0")], false).unwrap();
        assert!(drop_path(dir.path(), &id).exists());
        assert_eq!(process_pending(dir.path(), &engine, &[]), 1);
        assert!(!drop_path(dir.path(), &id).exists(), "drop consumed");
        let result = read_result(dir.path(), &id).expect("result record written");
        assert!(result.ok, "{result:?}");
        assert_eq!(result.results.len(), 1);
        assert_eq!(result.results[0].message.as_deref(), Some("sync-device"));
        assert!(result.results[0].ok);
        // A single-request set returns the request's reply
        // body, as the original returns the reply.
        assert_eq!(result.return_value["ok"], 1);
        // The job path really applied it: the applied
        // state carries the interface entity.
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests.len(), 1);
        assert_eq!(
            crate::sync::entity_key(&applied.requests[0]),
            "interface:pci:0000:00:08.0"
        );
        // take_result consumes the record.
        assert!(take_result(dir.path(), &id).is_some());
        assert!(read_result(dir.path(), &id).is_none());
    }

    #[test]
    fn failure_stops_the_set_unless_ignore_errors() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        let bad = json!({ "entity": "agent", "message": "no-such-verb", "params": {} });
        let set = vec![bad.clone(), sync_set("pci:0000:00:09.0")];

        let id = submit(dir.path(), &set, false).unwrap();
        process_pending(dir.path(), &engine, &[]);
        let result = read_result(dir.path(), &id).unwrap();
        assert!(!result.ok);
        assert_eq!(result.results.len(), 1, "stopped at the first failure");
        assert_eq!(result.return_value["ok"], 0);
        assert!(engine.applier().applied_state().unwrap().is_none());

        let id = submit(dir.path(), &set, true).unwrap();
        process_pending(dir.path(), &engine, &[]);
        let result = read_result(dir.path(), &id).unwrap();
        assert!(!result.ok, "the failure is recorded");
        assert_eq!(result.results.len(), 2, "ignore_errors ran the whole set");
        assert_eq!(result.results[1].message.as_deref(), Some("sync-device"));
        assert!(result.results[1].ok);
        // A multi-request set returns {"ok": 1} even with
        // an ignored failure, as the original returns
        // nothing for a list.
        assert_eq!(result.return_value, json!({ "ok": 1 }));
        assert!(engine.applier().applied_state().unwrap().is_some());
    }

    #[test]
    fn ignored_verbs_are_answered_without_processing() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        let id = submit(dir.path(), &[sync_set("pci:0000:00:08.0")], false).unwrap();
        let ignored = vec!["sync-device".to_string()];
        process_pending(dir.path(), &engine, &ignored);
        let result = read_result(dir.path(), &id).unwrap();
        assert!(result.ok);
        assert!(
            engine.applier().applied_state().unwrap().is_none(),
            "an ignored request applies nothing"
        );
    }

    #[test]
    fn malformed_drops_fail_without_wedging_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        let dir_path = inbox_dir(dir.path());
        fs::create_dir_all(&dir_path).unwrap();
        fs::write(dir_path.join("0000-poison.json"), "{not json").unwrap();
        let id = submit(dir.path(), &[sync_set("pci:0000:00:08.0")], false).unwrap();
        assert_eq!(process_pending(dir.path(), &engine, &[]), 2);
        let poison = read_result(dir.path(), "0000-poison").unwrap();
        assert!(!poison.ok);
        assert_eq!(poison.return_value["ok"], 0);
        let good = read_result(dir.path(), &id).unwrap();
        assert!(good.ok);
    }

    #[test]
    fn await_result_times_out_and_sees_late_results() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        let id = submit(dir.path(), &[sync_set("pci:0000:00:08.0")], false).unwrap();
        assert!(await_result(dir.path(), &id, Duration::from_millis(250)).is_none());
        process_pending(dir.path(), &engine, &[]);
        let result = await_result(dir.path(), &id, Duration::from_secs(2)).unwrap();
        assert!(result.ok);
    }

    #[test]
    fn the_watcher_processes_drops_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(engine(dir.path()));
        let watcher = spawn_watcher(engine, dir.path().to_path_buf(), Vec::new());
        let id = submit(dir.path(), &[sync_set("pci:0000:00:08.0")], false).unwrap();
        let result = await_result(dir.path(), &id, Duration::from_secs(5)).unwrap();
        assert!(result.ok);
        watcher.thread().unpark();
    }
}
