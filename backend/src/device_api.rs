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
#[derive(Debug, Deserialize)]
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
    let claims = auth::verify_device_claims(&secret, &body.token)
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
    if !interfaces.as_array().is_some_and(|list| !list.is_empty()) {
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
    // its statsPollPeriod (30s) and stores the answers in
    // its analytics database; the statistics reads serve
    // that store. One poll task per channel session.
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
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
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
    });
    state.channels.register(&machine_id, handle.clone());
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

/// Matches an incoming frame against the pending job table.
fn resolve_response(handle: &ConnectionHandle, text: &str) {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(seq) = frame.get("seq").and_then(Value::as_u64) else {
        return;
    };
    let msg = frame.get("msg").cloned().unwrap_or(Value::Null);
    if let Ok(mut pending) = handle.pending.lock() {
        if let Some(waiter) = pending.remove(&seq) {
            let _ = waiter.send(msg);
        }
    }
}
