// SPDX-License-Identifier: Apache-2.0
//! The device-facing API: registration (`POST /api/connect/register`)
//! and the WebSocket device channel, implemented from the Node
//! backend's `routes/connect.js` and `websocket/Connections.js`.
//!
//! Registration: the organization token is a JWT signed with
//! the device-token secret; a valid token whose value is on
//! record creates an *unapproved* device and returns
//! `{deviceToken, server}`. The channel then accepts only
//! approved devices whose `{machineId, deviceToken}` pair
//! matches, at `GET /<machineId>?token=<deviceToken>` with a
//! `User-Agent: <name>/<x.y.z>` header.

use crate::app::{api_error, internal_error, AppState};
use crate::auth;
use crate::resources::{broker_entry, device_secret};
use crate::store::DeviceRecord;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

type ApiResult<T> = Result<T, (StatusCode, Json<Value>)>;

/// One live device connection: outgoing frames go through
/// `sender`; `pending` maps request sequence numbers to the
/// callers waiting for the device's response.
struct ConnectionHandle {
    sender: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    seq: Arc<AtomicU64>,
    /// Partially received compressed responses, keyed by
    /// seq: chunk payloads indexed by chunk number.
    chunks: Arc<Mutex<HashMap<u64, Vec<String>>>>,
}

/// Registry of live device channels, keyed by machine id.
#[derive(Default)]
pub struct ChannelRegistry {
    connections: Mutex<HashMap<String, Arc<ConnectionHandle>>>,
}

impl ChannelRegistry {
    /// Whether a device currently holds a channel open.
    pub fn is_connected(&self, machine_id: &str) -> bool {
        self.connections
            .lock()
            .map(|map| map.contains_key(machine_id))
            .unwrap_or(false)
    }

    fn register(&self, machine_id: &str, handle: Arc<ConnectionHandle>) {
        if let Ok(mut map) = self.connections.lock() {
            map.insert(machine_id.to_string(), handle);
        }
    }

    fn unregister(&self, machine_id: &str) {
        if let Ok(mut map) = self.connections.lock() {
            map.remove(machine_id);
        }
    }

    fn handle(&self, machine_id: &str) -> Option<Arc<ConnectionHandle>> {
        self.connections.lock().ok()?.get(machine_id).cloned()
    }

    /// Sends one job to a connected device and waits for its
    /// `{ok, message}` response (the fork's dispatcher model).
    pub async fn send_job(
        &self,
        machine_id: &str,
        msg: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let handle = self
            .handle(machine_id)
            .ok_or_else(|| "device not connected".to_string())?;
        let seq = handle.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = oneshot::channel();
        if let Ok(mut pending) = handle.pending.lock() {
            pending.insert(seq, tx);
        }
        let frame = json!({ "seq": seq, "msg": msg }).to_string();
        handle
            .sender
            .send(frame)
            .map_err(|_| "device channel closed".to_string())?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(_)) => Err("device channel closed".to_string()),
            Err(_) => {
                if let Ok(mut pending) = handle.pending.lock() {
                    pending.remove(&seq);
                }
                Err("device did not respond in time".to_string())
            }
        }
    }
}

/// Device registration payload (`POST /api/connect/register`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ConnectBody {
    /// Organization registration token (JWT).
    pub token: String,
    /// The device's machine id.
    pub machine_id: String,
    /// The device's name.
    pub machine_name: Option<String>,
    /// Interfaces as a JSON *string* (the fork parses it).
    pub interfaces: String,
    /// Reported software versions, when sent.
    pub versions: Option<Value>,
    /// The agent's protocol version (newer field name; the
    /// fork also accepts `fwagent_version`).
    pub agent_version: Option<String>,
    /// The agent's protocol version (legacy field name).
    pub fwagent_version: Option<String>,
}

/// The fork's agent-version compatibility window
/// (`versioning.js`): the presented version must be semver-like
/// (`X.Y` or `X.Y.Z`, 1–3 digits per part) and its major must be
/// the management `agentApiVersion` major or the one before it.
/// Too high or malformed is a 400, too low a 403.
fn verify_agent_version(config: &crate::config::Config, version: Option<&str>) -> ApiResult<()> {
    let mgmt_major: i64 = config
        .get_string("agentApiVersion")
        .and_then(|v| v.split('.').next().map(|p| p.parse().ok()))
        .flatten()
        .unwrap_or(6);
    let invalid = || {
        api_error(
            StatusCode::BAD_REQUEST,
            &format!("Invalid device version: {}", version.unwrap_or("none")),
        )
    };
    let version = version.ok_or_else(invalid)?;
    let parts: Vec<&str> = version.split('.').collect();
    let semver_ok = (parts.len() == 2 || parts.len() == 3)
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 3 && part.chars().all(|c| c.is_ascii_digit())
        });
    if !semver_ok {
        return Err(invalid());
    }
    let major: i64 = parts[0].parse().map_err(|_| invalid())?;
    if major > mgmt_major {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Incompatible version: agent version too high",
        ));
    }
    if major < mgmt_major - 1 {
        return Err(api_error(
            StatusCode::FORBIDDEN,
            "Incompatible version: agent version too low",
        ));
    }
    Ok(())
}

/// `POST /api/connect/register` — registers a device (unapproved) and
/// issues its device token.
#[utoipa::path(
    post,
    path = "/connect/register",
    tag = "devices",
    request_body = ConnectBody,
    responses(
        (status = 200, description = "Device registered; the answer carries its device token (free-form document)", body = serde_json::Value),
        (status = 400, description = "Malformed or too-new agent version", body = crate::openapi::ErrorBody),
        (status = 401, description = "Invalid registration token", body = crate::openapi::ErrorBody),
        (status = 403, description = "Agent version too low", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn connect_device(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConnectBody>,
) -> ApiResult<Response> {
    verify_agent_version(
        &state.config,
        body.agent_version
            .as_deref()
            .or(body.fwagent_version.as_deref()),
    )?;
    let secret = device_secret(&state.config);
    let claims = auth::verify_device_claims_with_previous(
        &secret,
        state.config.device_token_secret_previous().as_deref(),
        &body.token,
    )
    .map_err(|_| api_error(StatusCode::UNAUTHORIZED, "Invalid token"))?;
    let org_id = claims
        .get("org")
        .and_then(Value::as_str)
        .ok_or_else(|| api_error(StatusCode::UNAUTHORIZED, "Invalid token"))?;
    let record = state
        .store
        .find_token_by_value(org_id, &body.token)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::UNAUTHORIZED, "Invalid token"))?;
    let interfaces: Value = serde_json::from_str(&body.interfaces).unwrap_or(Value::Null);
    if interfaces.as_array().is_none_or(|list| list.is_empty()) {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Device without interfaces is not allowed",
        ));
    }
    if state
        .store
        .find_device_by_machine_id(&body.machine_id)
        .await
        .map_err(internal_error)?
        .is_some()
    {
        // The fork's exact behaviour for a re-registration is
        // unverified; rejecting is the conservative choice.
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Device already registered",
        ));
    }
    let machine_name = body
        .machine_name
        .clone()
        .unwrap_or_else(|| body.machine_id.clone());
    let device_token = auth::sign_device_claims(
        &secret,
        &json!({ "machine_id": body.machine_id, "machine_name": machine_name }),
    )
    .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "Token signing failed"))?;
    let device = DeviceRecord {
        id: auth::new_id(),
        org_id: record.org_id.clone(),
        name: machine_name.clone(),
        payload: json!({
            "name": machine_name,
            "machineId": body.machine_id,
            "deviceToken": device_token,
            "isApproved": false,
            "isConnected": false,
            "interfaces": interfaces,
            "versions": body.versions.unwrap_or(Value::Null),
            "configVersion": 0,
        }),
    };
    state
        .store
        .insert_device(&device)
        .await
        .map_err(internal_error)?;
    Ok(Json(json!({
        "deviceToken": device_token,
        "server": broker_entry(&state.config),
    }))
    .into_response())
}

/// `GET /<machineId>?token=<deviceToken>` — the device channel.
/// Verification mirrors the fork's `verifyDevice`: a token must
/// be present exactly once, a `User-Agent: <name>/<x.y.z>`
/// header is required, and the `{machineId, deviceToken}` pair
/// must belong to an approved device.
/// `GET /{machine_id}` — the device WebSocket channel. Not part
/// of the golden master (a deliberate extra, like
/// `POST /api/connect/register`); the path is relative to the
/// server root, not to `/api`.
#[utoipa::path(
    get,
    path = "/{machine_id}",
    tag = "devices",
    params(
        ("machine_id" = String, Path, description = "The device's machine id"),
    ),
    responses(
        (status = 101, description = "WebSocket upgrade; the device channel protocol runs over the socket"),
        (status = 400, description = "Device verification failed", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn device_channel(
    State(state): State<Arc<AppState>>,
    Path(machine_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw_query): RawQuery,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let reject = || api_error(StatusCode::BAD_REQUEST, "Device verification failed");
    let token = query.get("token").ok_or_else(reject)?;
    let token_count = raw_query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .filter(|pair| pair.split('=').next() == Some("token"))
        .count();
    if token_count != 1 {
        return Err(reject());
    }
    let user_agent = headers
        .get("user-agent")
        .and_then(|value| value.to_str().ok())
        .ok_or_else(reject)?;
    let version = user_agent.split('/').nth(1);
    verify_agent_version(&state.config, version)?;
    let device = state
        .store
        .find_device_by_machine_id(&machine_id)
        .await
        .map_err(internal_error)?
        .ok_or_else(reject)?;
    let stored_token = device.payload.get("deviceToken").and_then(Value::as_str);
    let approved = device
        .payload
        .get("isApproved")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if stored_token != Some(token.as_str()) || !approved {
        return Err(reject());
    }
    // The fork polls connected devices for statistics on
    // its statsPollPeriod (30s by default) and stores the
    // answers in its analytics database; the statistics
    // reads serve that store. One poll task per channel
    // session.
    {
        let poll_state = state.clone();
        let poll_device = device.clone();
        tokio::spawn(async move {
            let machine_id = poll_device
                .payload
                .get("machineId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let mut ticker = tokio::time::interval(poll_state.config.stats_poll_period());
            // A poll that overruns its period (a large fleet
            // draining through the bounded statistics store)
            // must not burst catch-up polls afterwards; the
            // next regular tick is soon enough.
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if !poll_state.channels.is_connected(&machine_id) {
                    break;
                }
                crate::generic::poll_device_stats(&poll_state, &poll_device).await;
            }
        });
    }
    let state = state.clone();
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, state, device)))
}

/// Dispatches the device's queued jobs over the channel:
/// job documents that carry a stored `task` (recorded by
/// handlers that queue work for the device — today the LTE
/// reset) and are still `pending`, in recording order. Each
/// record becomes `completed` when the device accepts its
/// task and `failed` when it refuses it; a job whose
/// delivery fails outright stays `pending` for the next
/// connection. This is the broker role of the fork's
/// `deviceQueues` (consumed by `broker.js` when a device
/// connects): delivery happens promptly when the device is
/// already connected and on its next connection otherwise.
pub(crate) async fn dispatch_queued_jobs(state: &AppState, device: &DeviceRecord) {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if machine_id.is_empty() || !state.channels.is_connected(&machine_id) {
        return;
    }
    let jobs = match state.store.list_docs("jobs", &device.org_id, "").await {
        Ok(jobs) => jobs,
        Err(_) => return,
    };
    for mut job in jobs {
        let is_target =
            job.payload.get("device").and_then(Value::as_str) == Some(device.id.as_str());
        let is_pending = job.payload.get("status").and_then(Value::as_str) == Some("pending");
        let Some(task) = job.payload.get("task").cloned() else {
            continue;
        };
        if !is_target || !is_pending {
            continue;
        }
        match state
            .channels
            .send_job(&machine_id, task, Duration::from_secs(30))
            .await
        {
            Ok(response) => {
                let ok = match response.get("ok") {
                    Some(Value::Bool(value)) => *value,
                    Some(Value::Number(number)) => number.as_i64() == Some(1),
                    _ => false,
                };
                if let Some(obj) = job.payload.as_object_mut() {
                    obj.insert(
                        "status".to_string(),
                        json!(if ok { "completed" } else { "failed" }),
                    );
                }
                let _ = state.store.replace_doc(&job).await;
            }
            Err(_) => {
                // Delivery failed outright: the record
                // stays pending for the next connection, as
                // the fork's queue leaves such jobs inactive.
            }
        }
    }
}

/// Runs one device channel session: forwards queued jobs,
/// resolves job responses, pings on an interval (the fork's
/// keepalive), and maintains the device's `isConnected` flag.
async fn handle_socket(socket: WebSocket, state: Arc<AppState>, device: DeviceRecord) {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    set_connected(&state, &device, true).await;
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let handle = Arc::new(ConnectionHandle {
        sender: tx,
        pending: Arc::new(Mutex::new(HashMap::new())),
        seq: Arc::new(AtomicU64::new(0)),
        chunks: Arc::new(Mutex::new(HashMap::new())),
    });
    state.channels.register(&machine_id, handle.clone());
    // Jobs queued while the device was away are delivered
    // now that it connected (the fork's broker starts the
    // device's queue on connection).
    {
        let queue_state = state.clone();
        let queue_device = device.clone();
        tokio::spawn(async move {
            dispatch_queued_jobs(&queue_state, &queue_device).await;
        });
    }
    let (mut sink, mut stream) = socket.split();
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            frame = stream.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        resolve_response(&handle, &text);
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            outgoing = rx.recv() => {
                match outgoing {
                    Some(text) => {
                        if sink.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            _ = ping.tick() => {
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
        }
    }
    state.channels.unregister(&machine_id);
    if let Ok(Some(device)) = state.store.find_device_by_machine_id(&machine_id).await {
        set_connected(&state, &device, false).await;
    }
}

/// Sets the `isConnected` flag on a device document.
async fn set_connected(state: &AppState, device: &DeviceRecord, connected: bool) {
    let mut device = device.clone();
    if let Some(obj) = device.payload.as_object_mut() {
        obj.insert("isConnected".to_string(), json!(connected));
    }
    let _ = state.store.update_device(&device).await;
}

/// The seq of a device frame: a number, or its string
/// form (the original agent renders seq as a string in
/// compressed frames).
fn frame_seq(frame: &Value) -> Option<u64> {
    frame.get("seq").and_then(|seq| {
        seq.as_u64()
            .or_else(|| seq.as_str().and_then(|text| text.parse().ok()))
    })
}

/// Decodes one compressed response body (base64 of zlib
/// of the JSON body), the encoding the original agent
/// sends (fwutils.compress_encode_string).
fn decode_compressed(data: &str) -> Option<Value> {
    use base64::Engine;
    use std::io::Read;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let mut decoder = flate2::read::ZlibDecoder::new(&bytes[..]);
    let mut text = String::new();
    decoder.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// Matches an incoming frame against the pending job table.
///
/// Devices may answer in the original agent's compressed
/// form (`"compressed": 1`): the body arrives as base64
/// zlib, split into `chunk` / `lastChunk` frames when
/// large. Chunks are buffered per seq until the last one
/// lands, then decoded and delivered as one message.
fn resolve_response(handle: &ConnectionHandle, text: &str) {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(seq) = frame_seq(&frame) else {
        return;
    };
    let msg = if frame.get("compressed").and_then(Value::as_u64) == Some(1) {
        let Some(part) = frame.get("msg").and_then(Value::as_str) else {
            return;
        };
        match frame.get("chunk").and_then(Value::as_u64) {
            None => match decode_compressed(part) {
                Some(msg) => msg,
                None => return,
            },
            Some(index) => {
                let last = frame
                    .get("lastChunk")
                    .and_then(Value::as_u64)
                    .unwrap_or(index);
                let assembled = {
                    let Ok(mut chunks) = handle.chunks.lock() else {
                        return;
                    };
                    let entry = chunks.entry(seq).or_default();
                    if entry.len() <= index as usize {
                        entry.resize(index as usize + 1, String::new());
                    }
                    entry[index as usize] = part.to_string();
                    if index >= last {
                        chunks.remove(&seq).map(|parts| parts.concat())
                    } else {
                        None
                    }
                };
                match assembled.and_then(|data| decode_compressed(&data)) {
                    Some(msg) => msg,
                    None => return,
                }
            }
        }
    } else {
        frame.get("msg").cloned().unwrap_or(Value::Null)
    };
    if let Ok(mut pending) = handle.pending.lock() {
        if let Some(waiter) = pending.remove(&seq) {
            let _ = waiter.send(msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    fn handle_with_waiter(seq: u64) -> (Arc<ConnectionHandle>, oneshot::Receiver<Value>) {
        let (tx, _rx) = mpsc::unbounded_channel::<String>();
        let handle = Arc::new(ConnectionHandle {
            sender: tx,
            pending: Arc::new(Mutex::new(HashMap::new())),
            seq: Arc::new(AtomicU64::new(0)),
            chunks: Arc::new(Mutex::new(HashMap::new())),
        });
        let (waiter_tx, waiter_rx) = oneshot::channel();
        handle.pending.lock().unwrap().insert(seq, waiter_tx);
        (handle, waiter_rx)
    }

    #[test]
    fn plain_response_still_resolves() {
        let (handle, mut rx) = handle_with_waiter(3);
        resolve_response(
            &handle,
            r#"{"seq": 3, "msg": {"ok": 1, "message": "done"}}"#,
        );
        assert_eq!(
            rx.try_recv().expect("waiter resolved"),
            json!({"ok": 1, "message": "done"})
        );
    }

    #[test]
    fn compressed_response_resolves_the_waiter() {
        let (handle, mut rx) = handle_with_waiter(5);
        let body = json!({ "ok": 1, "message": { "status": "synced" } });
        let data = reflexion_agent::protocol::compress_encode(&body.to_string());
        // The original agent renders seq as a string in
        // compressed frames.
        let frame = json!({ "seq": "5", "msg": data, "compressed": 1 }).to_string();
        resolve_response(&handle, &frame);
        assert_eq!(rx.try_recv().expect("waiter resolved"), body);
    }

    #[test]
    fn chunked_response_resolves_after_the_last_chunk() {
        let (handle, mut rx) = handle_with_waiter(9);
        let body = json!({ "ok": 1, "message": "x" });
        let data = reflexion_agent::protocol::compress_encode(&body.to_string());
        let half = data.len() / 2;
        let first =
            json!({ "seq": 9, "msg": &data[..half], "chunk": 0, "lastChunk": 1, "compressed": 1 })
                .to_string();
        let second =
            json!({ "seq": 9, "msg": &data[half..], "chunk": 1, "lastChunk": 1, "compressed": 1 })
                .to_string();
        resolve_response(&handle, &first);
        assert!(rx.try_recv().is_err(), "not resolved before the last chunk");
        resolve_response(&handle, &second);
        assert_eq!(rx.try_recv().expect("waiter resolved"), body);
    }
}
