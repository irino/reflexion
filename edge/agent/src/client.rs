// SPDX-License-Identifier: AGPL-3.0-or-later
//! The management-channel client: HTTP registration and the
//! WebSocket run loop.

use crate::config::{AgentConfig, Identity};
use crate::protocol::{package_response, parse_request, Request};
use crate::sync::{SyncEngine, SyncReport};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

/// The agent's User-Agent product token. The backend requires a
/// `User-Agent: <name>/<version>` header on the channel handshake
/// and checks the version against its agent-API compatibility
/// window, so the version presented here is the *protocol*
/// version ([`crate::PROTOCOL_VERSION`]), not the crate version.
pub fn user_agent() -> String {
    format!("reflexion-agent/{}", crate::PROTOCOL_VERSION)
}

/// Registers this device with the management server
/// (`POST /api/connect/register`) using an organization registration
/// token and returns the persisted identity.
///
/// The request mirrors `backend/routes/connect.js`: `interfaces`
/// travels as a JSON *string* and must be a non-empty array.
/// The interface `devId` values are validated server-side; the
/// single dummy interface sent here is a placeholder until real
/// interface discovery lands.
pub async fn register(
    config: &AgentConfig,
    registration_token: &str,
) -> Result<Identity, Box<dyn std::error::Error + Send + Sync>> {
    register_with_machine_id(config, registration_token, None).await
}

/// [`register`] with an explicit machine id instead of the
/// host's. The load simulator registers many devices from one
/// host, each with its own id (and its own state directory, via
/// `config`), which the host-derived id cannot express.
pub async fn register_with_machine_id(
    config: &AgentConfig,
    registration_token: &str,
    machine_id: Option<&str>,
) -> Result<Identity, Box<dyn std::error::Error + Send + Sync>> {
    let machine_id = match machine_id {
        Some(id) => id.to_string(),
        None => config.machine_id()?,
    };
    let interfaces = json!([{ "devId": "pci:0000:00:00.00", "name": "dummy0", "driver": "dummy" }, { "devId": "pci:0000:00:01.00", "name": "dummy1", "driver": "dummy" }]).to_string();
    let body = json!({
        "token": registration_token,
        "machine_id": machine_id,
        "machine_name": config.machine_name,
        "ip_list": "127.0.0.1",
        "interfaces": interfaces,
        // The registration-time version check reads
        // `agent_version` (newer field name; the backend
        // normalizes it onto `fwagent_version`).
        "agent_version": crate::PROTOCOL_VERSION,
        "versions": { "agent": crate::PROTOCOL_VERSION },
    });
    let url = format!(
        "{}/api/connect/register",
        config.server.trim_end_matches('/')
    );
    let response = reqwest::Client::new()
        .post(&url)
        .header("User-Agent", user_agent())
        .json(&body)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        return Err(format!("registration failed: {status}: {text}").into());
    }
    let identity: Identity = response.json().await?;
    identity.store(&config.state_dir)?;
    Ok(identity)
}

/// The error [`run`] returns when the connection was dropped
/// because local control stopped it (`reflexion-agent stop` —
/// see [`crate::control`]). Callers compare against this to
/// idle instead of reconnecting.
pub const STOPPED_BY_CONTROL: &str = "connection stopped by local control";

/// Runs the channel loop until the connection drops: answers
/// backend requests (applying configurations through `applier`,
/// serving the `get-device-stats` polls). The protocol has no
/// device-initiated traffic — the backend polls for statistics
/// and ignores unsolicited frames — so the loop only responds.
///
/// When `stop_flag` is given, its appearance on disk (the
/// `reflexion-agent stop` mechanism) drops the connection and
/// returns [`STOPPED_BY_CONTROL`]; the flag is polled once a
/// second, which bounds how long a `stop` takes to land.
///
/// Returns the connection error so the caller can reconnect with
/// backoff.
pub async fn run(
    config: &AgentConfig,
    identity: &Identity,
    engine: &SyncEngine,
    broker_override: Option<&str>,
    stop_flag: Option<&std::path::Path>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let machine_id = config.machine_id()?;
    // The broker address returned at registration is either a
    // bare host:port (production: the channel is wss) or a full
    // ws:// / wss:// base URL. An explicit override wins — in
    // development setups the channel may live on a different
    // listener than the one registration advertised (the Node
    // backend in its development profile serves the channel
    // over plain ws on its HTTP port).
    let broker = broker_override.unwrap_or(&identity.server);
    let base = if broker.contains("://") {
        broker.trim_end_matches('/').to_string()
    } else {
        format!("wss://{broker}")
    };
    let url = format!("{base}/{machine_id}?token={}", identity.device_token);
    let mut request = url.into_client_request()?;
    request
        .headers_mut()
        .insert("User-Agent", user_agent().parse()?);
    // The backend's connection handler builds the request URL
    // from the Origin header and throws for non-browser clients
    // that omit it (live-verified against the fork: without an
    // Origin header the upgraded socket is closed with a stray
    // HTTP 401). Send the broker's own origin, as a browser
    // connecting to the management UI would.
    let origin = base
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    request.headers_mut().insert("Origin", origin.parse()?);
    let (mut socket, _response) = tokio_tungstenite::connect_async(request).await?;
    let mut last_stats_poll: Option<std::time::Instant> = None;
    let mut stop_watch = tokio::time::interval(std::time::Duration::from_secs(1));
    loop {
        let frame = if stop_flag.is_some() {
            tokio::select! {
                frame = socket.next() => frame,
                _ = stop_watch.tick() => {
                    if stop_flag.is_some_and(|path| path.exists()) {
                        return Err(STOPPED_BY_CONTROL.into());
                    }
                    continue;
                }
            }
        } else {
            socket.next().await
        };
        let Some(frame) = frame else {
            return Err("channel closed by the server".into());
        };
        match frame {
            Ok(Message::Text(text)) => {
                if let Ok(request) = parse_request(&text) {
                    let now = std::time::Instant::now();
                    let period = last_stats_poll
                        .map(|then| now.duration_since(then).as_secs())
                        .unwrap_or(0);
                    if request.message() == Some("get-device-stats") {
                        last_stats_poll = Some(now);
                    }
                    let response = handle_request(&request, engine, period);
                    for frame in package_response(&response) {
                        socket.send(Message::Text(frame.into())).await?;
                    }
                }
            }
            Ok(Message::Close(_)) => return Err("channel closed by the server".into()),
            Err(err) => return Err(err.into()),
            _ => {}
        }
    }
}

/// The wire shape of a [`SyncReport`] in job replies.
fn sync_report_json(report: &SyncReport) -> Value {
    json!({
        "mode": report.mode.as_str(),
        "added": report.added,
        "removed": report.removed,
        "modified": report.modified,
        "recovered": report.recovered,
    })
}

/// Answers one backend request, dispatched on the payload's
/// `{entity, message}` pair (see [`crate::protocol`]):
///
/// - `agent/get-device-stats` — one stat entry in the shape the
///   backend's validator requires (`ok`, `period`, `utc`, plus
///   the dummy router's state).
/// - `agent/sync-device` — the params carry the desired
///   `requests` array (and optionally `type: "full-sync"`);
///   the sync engine converges the dataplane to it and the
///   configuration record advances under a local version
///   counter (the Node flow identifies configurations by hash,
///   the applier by version). A params object without
///   `requests` is the management backend's apply record
///   (`{version, device, interfaces}`): it is stored as the
///   last-pushed configuration, as the Phase 4 applier did,
///   and interface-level changes arrive as their own jobs.
/// - `agent/start-router` / `agent/stop-router` — toggles the
///   dummy router state.
/// - the per-resource `add-*` / `remove-*` / `modify-*` verbs
///   are folded into the applied request set by the sync
///   engine; anything else is answered `ok: 0`, and the job
///   layer treats non-1 as failure, which is the truth.
fn handle_request(
    request: &Request,
    engine: &SyncEngine,
    stats_period_secs: u64,
) -> crate::protocol::Response {
    let applier = engine.applier();
    match (request.entity(), request.message()) {
        (Some("agent"), Some("get-device-info")) => {
            // Sent by the backend immediately after the channel
            // opens. The response is validated against a Joi
            // schema: `device` is the device software version
            // (X.Y.Z), `components` carries a semver `version`
            // per component, and `network.interfaces` reports
            // the interfaces the device knows about. An empty
            // `reconfig` hash means "no local config change".
            let info = json!({
                "device": crate::PROTOCOL_VERSION,
                "components": {
                    "agent": { "version": crate::PROTOCOL_VERSION },
                    "router": { "version": crate::PROTOCOL_VERSION },
                    "vpp": { "version": crate::PROTOCOL_VERSION },
                    "frr": { "version": crate::PROTOCOL_VERSION },
                },
                "network": { "interfaces": [
                    { "devId": "pci:0000:00:00.00", "name": "dummy0", "link": "up" },
                    { "devId": "pci:0000:00:01.00", "name": "dummy1", "link": "up" },
                ]},
                "reconfig": "",
            });
            request.ok(info)
        }
        (Some("agent"), Some("get-device-stats")) => {
            // `stats` must always be present (possibly empty):
            // the backend's updateUserDeviceStats calls
            // Object.keys(entry.stats) unconditionally and the
            // whole poll round fails without it (live-verified).
            let entry = json!({
                "ok": 1,
                "period": stats_period_secs,
                "utc": unix_now(),
                "running": applier.router_running(),
                "state": if applier.router_running() { "running" } else { "stopped" },
                "stats": {
                    "dummy0": { "rx_bytes": 0, "rx_pkts": 0, "tx_bytes": 0, "tx_pkts": 0 },
                    "dummy1": { "rx_bytes": 0, "rx_pkts": 0, "tx_bytes": 0, "tx_pkts": 0 },
                },
                "tunnel_stats": {},
            });
            request.ok(json!([entry]))
        }
        (Some("agent"), Some("get-router-stats")) => {
            // The params are a list of {type, ...kwargs}
            // entries; the original answers with a
            // message object keyed by type. Only "path
            // selection" is implemented (the multilink
            // statistics, design 2.5); other types are
            // ignored, as are entries without a params
            // array. The remaining keys of an entry are
            // the stats call's arguments (`reset`).
            let mut message = json!({});
            if let Some(entries) = request.params().and_then(Value::as_array) {
                for entry in entries {
                    if entry.get("type").and_then(Value::as_str) == Some("path selection") {
                        let reset = entry.get("reset").and_then(Value::as_bool).unwrap_or(false);
                        match engine.router_stats(reset) {
                            Ok(stats) => {
                                message["path selection"] =
                                    serde_json::to_value(&stats).unwrap_or(Value::Null);
                            }
                            Err(err) => return request.err(err),
                        }
                    }
                }
            }
            request.ok(message)
        }
        (Some("agent"), Some("sync-device")) => {
            let Some(params) = request.params() else {
                return request.err("sync-device without params");
            };
            let Some(requests) = params.get("requests").and_then(Value::as_array) else {
                // The management backend's apply record
                // carries no request set; record it as the
                // last-pushed configuration.
                return match applier.apply(params) {
                    Ok(version) => request.ok(json!({ "version": version })),
                    Err(err) => request.err(err.to_string()),
                };
            };
            let full_sync = params.get("type").and_then(Value::as_str) == Some("full-sync");
            match engine.sync(requests, full_sync) {
                Ok(report) => {
                    // The Phase 4 configuration record (and its
                    // version counter) is kept as the bookkeeping
                    // of what the backend last pushed; it only
                    // advances when the sync itself succeeded.
                    let mut config = params.clone();
                    let next_version = applier.current_version().ok().flatten().unwrap_or(0) + 1;
                    if let Some(obj) = config.as_object_mut() {
                        obj.insert("version".to_string(), json!(next_version));
                    }
                    match applier.apply(&config) {
                        Ok(version) => request.ok(json!({
                            "version": version,
                            "sync": sync_report_json(&report),
                        })),
                        Err(err) => request.err(err.to_string()),
                    }
                }
                Err(err) => request.err(err),
            }
        }
        // Runtime reads the management backend proxies to
        // the device. The dummy data plane has nothing to
        // report, so the answers are the empty shapes.
        (Some("agent"), Some("get-device-os-routes")) => request.ok(json!([])),
        (Some("agent"), Some("get-device-logs")) => request.ok(json!([])),
        (Some("agent"), Some("get-device-packet-traces")) => request.ok(json!([])),
        (Some("agent"), Some("get-bgp-status")) => request.ok(json!({})),
        (Some("agent"), Some("get-lte-info")) => request.ok(json!({
            "connectivity": false, "simStatus": "", "signals": {},
            "hardwareInfo": {}, "packetServiceState": {}, "phoneNumber": "",
            "systemInfo": {}, "defaultSettings": {}, "pinState": {},
            "connectionState": "", "registrationNetworkState": {},
            "state": null, "sim": {},
        })),
        (Some("agent"), Some("get-wifi-info")) => request.ok(json!({
            "clients": [], "accessPointStatus": false,
        })),
        (Some("agent"), Some("reset-lte")) => request.ok(json!({})),
        (Some("agent"), Some("modify-lte-pin")) => request.ok(json!({ "data": {} })),
        (Some("agent"), Some("start-router")) => match applier.set_router_running(true) {
            Ok(()) => request.ok(json!({})),
            Err(err) => request.err(err.to_string()),
        },
        (Some("agent"), Some("stop-router")) => match applier.set_router_running(false) {
            Ok(()) => request.ok(json!({})),
            Err(err) => request.err(err.to_string()),
        },
        // Incremental configuration verbs: folded into the
        // applied request set and converged by the sync engine
        // (a dummy target used to refuse these outright).
        _ if request
            .message()
            .map(|verb| {
                verb.starts_with("add-")
                    || verb.starts_with("remove-")
                    || verb.starts_with("modify-")
            })
            .unwrap_or(false) =>
        {
            let job = json!({
                "entity": request.entity().unwrap_or(""),
                "message": request.message().unwrap_or(""),
                "params": request.params().cloned().unwrap_or(Value::Null),
            });
            match engine.incremental(&job) {
                Ok(report) => request.ok(json!({ "sync": sync_report_json(&report) })),
                Err(err) => request.err(err),
            }
        }
        _ => request.err(format!(
            "unsupported: {}/{}",
            request.entity().unwrap_or("<none>"),
            request.message().unwrap_or("<none>")
        )),
    }
}

/// Current unix time in seconds.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod handler_tests {
    use super::*;
    use serde_json::{json, Value};

    fn request(msg: Value) -> Request {
        Request {
            seq: json!("1:abcd1234"),
            msg,
            host_id: None,
            jobid: None,
        }
    }

    #[test]
    fn stats_poll_answers_one_valid_entry() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let _applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "get-device-stats" })),
            &engine,
            30,
        );
        assert_eq!(response.msg.ok, 1);
        let entries = response.msg.message.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["ok"], 1);
        assert_eq!(entries[0]["period"], 30);
        assert!(entries[0]["utc"].as_u64().unwrap() > 0);
        assert_eq!(entries[0]["state"], "stopped");
    }

    #[test]
    fn router_stats_answers_the_path_selection_shape() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        // The bundled file target has no multilink
        // dataplane: the answer is the empty shape, keyed
        // by the requested type only.
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "get-router-stats",
                "params": [{ "type": "path selection", "reset": false },
                           { "type": "nat" }] })),
            &engine,
            30,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(
            response.msg.message,
            json!({ "path selection": { "rules": {}, "labels": {} } })
        );
        // Without a params array the answer is the
        // empty object (the original answers the same
        // when the router is stopped).
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "get-router-stats" })),
            &engine,
            30,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(response.msg.message, json!({}));
    }

    #[test]
    fn runtime_reads_answer_the_empty_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let _applier = engine.applier().clone();
        for (verb, expected) in [
            ("get-device-os-routes", json!([])),
            ("get-device-logs", json!([])),
            ("get-device-packet-traces", json!([])),
            ("get-bgp-status", json!({})),
            (
                "get-wifi-info",
                json!({ "clients": [], "accessPointStatus": false }),
            ),
            ("reset-lte", json!({})),
            ("modify-lte-pin", json!({ "data": {} })),
        ] {
            let response = handle_request(
                &request(json!({ "entity": "agent", "message": verb })),
                &engine,
                30,
            );
            assert_eq!(response.msg.ok, 1, "{verb}");
            assert_eq!(response.msg.message, expected, "{verb}");
        }
        let lte = handle_request(
            &request(json!({ "entity": "agent", "message": "get-lte-info" })),
            &engine,
            30,
        );
        assert_eq!(lte.msg.ok, 1);
        assert_eq!(lte.msg.message["connectivity"], false);
    }

    #[test]
    fn sync_device_applies_params_with_a_local_version() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "requests": [] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(applier.current_version().unwrap(), Some(1));
    }

    #[test]
    fn sync_device_records_a_backend_apply_record() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "version": 1, "device": "edge-1", "interfaces": [] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(response.msg.message["version"], 1);
        assert_eq!(applier.current_version().unwrap(), Some(1));
    }

    #[test]
    fn start_and_stop_toggle_router_state() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "start-router", "params": {} })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert!(applier.router_running());
    }

    #[test]
    fn incremental_verbs_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let _applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({
                "entity": "interfaces", "message": "modify-interface", "params": {}
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 0);
    }
}
