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
    /// Serializes device-token rotation transitions
    /// (request, delivery, promotion on reconnect) so two
    /// concurrent rotations cannot strand an agent with a
    /// superseded pending token (Phase 6 finding F10).
    rotation_lock: tokio::sync::Mutex<()>,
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

    fn unregister(&self, machine_id: &str, handle: &Arc<ConnectionHandle>) {
        if let Ok(mut map) = self.connections.lock() {
            // Only the session that registered this handle may
            // remove it: after a token rotation the agent
            // reconnects immediately, and the old socket's
            // teardown must not unregister the new session.
            if map
                .get(machine_id)
                .is_some_and(|current| Arc::ptr_eq(current, handle))
            {
                map.remove(machine_id);
            }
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

/// Timeout class of one device-channel message (F55).
///
/// The original backend distinguishes job-class messages
/// (`jobTimeout`, 180 s) from direct reads
/// (`directMessageTimeout`, 15 s) in `configs.js`; this
/// backend previously waited a fixed invented 10 s for
/// everything, which the first apply after a VPP restart
/// (interface-readiness preflight plus full
/// reprogramming, converging in about 38 s in tranche
/// 21) could never meet, so a converged apply answered
/// 502 and its configVersion never advanced. Every
/// `send_job` call site classifies explicitly:
///
/// - [`DeviceTimeout::Job`] -- mutations and long work —
///   `sync-device` apply, token rotation, LTE PIN
///   modification, and any unrecognised/raw message
///   (the raw send endpoint can carry anything, so it
///   gets the job budget unless it is a known read).
/// - [`DeviceTimeout::Direct`] -- direct reads —
///   statistics, info, routes, logs, BGP/LTE/WiFi
///   status. Packet traces are reads whose capture
///   window is a request parameter, so their budget is
///   the direct timeout or the capture window plus a
///   margin, whichever is larger, capped at the job
///   timeout.
/// - [`DeviceTimeout::Certificate`] -- certificate
///   generation (RSA-4096 keygen), the established
///   120 s precedent.
/// - [`DeviceTimeout::QueuedResend`] -- a bounded 30 s
///   delivery attempt for work that falls back to the
///   persistent job queue on failure (queued-job
///   dispatch, certificate redistribution); waiting
///   the full job budget there would only delay the
///   queue fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeviceTimeout {
    Job,
    Direct,
    Certificate,
    QueuedResend,
}

impl DeviceTimeout {
    /// Classifies a `{entity, message, params}` device
    /// message by its verb. Unknown verbs are job-class:
    /// a mutation must never inherit the short direct
    /// budget by accident.
    pub(crate) fn for_message(msg: &Value) -> DeviceTimeout {
        match msg.get("message").and_then(Value::as_str) {
            Some(
                "get-device-stats"
                | "get-device-info"
                | "get-device-os-routes"
                | "get-device-logs"
                | "get-device-packet-traces"
                | "get-bgp-status"
                | "get-lte-info"
                | "get-wifi-info",
            ) => DeviceTimeout::Direct,
            Some("get-device-certificate") => DeviceTimeout::Certificate,
            _ => DeviceTimeout::Job,
        }
    }

    /// The wait budget for this class under `config`;
    /// `msg` is consulted only for the packet-trace
    /// capture window.
    pub(crate) fn duration(self, config: &crate::config::Config, msg: &Value) -> Duration {
        match self {
            DeviceTimeout::Job => config.job_timeout(),
            DeviceTimeout::Direct => {
                let direct = config.direct_message_timeout();
                if msg.get("message").and_then(Value::as_str) == Some("get-device-packet-traces") {
                    let capture = msg
                        .get("params")
                        .and_then(|params| params.get("timeout"))
                        .and_then(Value::as_u64)
                        .unwrap_or(5);
                    // The agent captures for `timeout`
                    // seconds before answering; allow the
                    // window plus a margin, but never past
                    // the job budget.
                    direct
                        .max(Duration::from_secs(capture.saturating_add(5)))
                        .min(config.job_timeout().max(direct))
                } else {
                    direct
                }
            }
            DeviceTimeout::Certificate => Duration::from_secs(120),
            DeviceTimeout::QueuedResend => Duration::from_secs(30),
        }
    }

    /// Convenience: classify `msg` and resolve its budget.
    pub(crate) fn for_message_duration(config: &crate::config::Config, msg: &Value) -> Duration {
        DeviceTimeout::for_message(msg).duration(config, msg)
    }
}

/// Outcome of a device-token rotation request (F10). Carries
/// no token value: the new token travels only over the
/// authenticated device channel.
pub(crate) struct TokenRotationOutcome {
    /// Rotation identifier (also sent to the agent).
    pub id: String,
    /// `pending` (not yet acknowledged by the agent),
    /// `delivered` (agent persisted it and is reconnecting),
    /// or `completed` (agent reconnected with it).
    pub status: String,
    /// Whether the device held a channel when answered.
    pub connected: bool,
    /// Why an immediate delivery attempt failed, when it did;
    /// the rotation stays pending for the next connection.
    pub delivery_error: Option<String>,
}

/// The pending rotation object on a device payload, if any.
fn pending_rotation(device: &DeviceRecord) -> Option<&Value> {
    device.payload.get("tokenRotation").filter(|rotation| {
        rotation
            .get("pendingToken")
            .and_then(Value::as_str)
            .is_some_and(|token| !token.is_empty())
    })
}

/// Constant-time token comparison (lengths are not secret:
/// both sides are JWTs of a known shape).
fn token_eq(stored: Option<&str>, presented: &str) -> bool {
    let Some(stored) = stored else {
        return false;
    };
    stored.len() == presented.len()
        && stored
            .bytes()
            .zip(presented.bytes())
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// Requests a device-token rotation (F10; the fork has no
/// rotation shape, so this is a reflexion-native operation,
/// recorded as a deliberate extra route).
///
/// Semantics — overlap until confirmation, never a brick:
/// a fresh token is generated server-side and stored as
/// *pending* beside the current one. The current token
/// stays valid while the rotation is pending, so an offline
/// device is not stranded: delivery happens over its
/// existing authenticated channel when connected, otherwise
/// on its next connection. The agent persists the new
/// token atomically, acknowledges, and reconnects with it;
/// that reconnect *promotes* the pending token and the old
/// one stops working. Once delivery is acknowledged, new
/// connections presenting the old token are refused. A
/// repeated request while a rotation is pending reuses the
/// same pending token (superseding it could strand an agent
/// that already persisted it); a delivered-but-unconfirmed
/// rotation on an offline device is re-armed to pending so
/// the operator can recover a device that lost the new
/// identity before reconnecting. The price of the overlap
/// is explicit: until confirmation, a leaked old token
/// remains usable — an operator who cannot accept that
/// window unapproves or deletes the device instead.
pub(crate) async fn request_token_rotation(
    state: &AppState,
    user: &crate::store::UserRecord,
    device: &DeviceRecord,
) -> Result<TokenRotationOutcome, String> {
    let _guard = state.channels.rotation_lock.lock().await;
    // Reload under the lock: the caller's copy may predate a
    // concurrent transition.
    let device = state
        .store
        .get_device(&device.id)
        .await
        .map_err(|err| err.to_string())?
        .ok_or("Device not found")?;
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if machine_id.is_empty() {
        return Err("device has no machine id".to_string());
    }
    if device
        .payload
        .get("deviceToken")
        .and_then(Value::as_str)
        .is_none_or(|token| token.is_empty())
    {
        return Err("device has no current token to rotate".to_string());
    }
    let connected = state.channels.is_connected(&machine_id);
    if let Some(rotation) = pending_rotation(&device).cloned() {
        let id = rotation
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let status = rotation
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("pending")
            .to_string();
        if status == "delivered" && !connected {
            // Re-arm: the agent acknowledged but never
            // reconnected (identity lost, host rebuilt).
            // The same pending token is delivered again on
            // the next old-token connection.
            state
                .store
                .mutate_device(&device.id, |fresh| {
                    if let Some(obj) = fresh
                        .payload
                        .get_mut("tokenRotation")
                        .and_then(Value::as_object_mut)
                    {
                        obj.insert("status".to_string(), json!("pending"));
                        true
                    } else {
                        false
                    }
                })
                .await
                .map_err(|err| err.to_string())?;
            eprintln!(
                "[device-token] rotation re-armed device={} rotation={id} by={}",
                device.id, user.username
            );
            return Ok(TokenRotationOutcome {
                id,
                status: "pending".to_string(),
                connected,
                delivery_error: None,
            });
        }
        if status == "pending" && connected {
            return deliver_pending_rotation(state, &device.id).await;
        }
        return Ok(TokenRotationOutcome {
            id,
            status,
            connected,
            delivery_error: None,
        });
    }
    let rotation_id = auth::new_id();
    // The jti makes every issued token distinct even though
    // the fork's claims (machine_id, machine_name) repeat;
    // the channel compares the stored string, so the extra
    // claim is invisible to the fork's protocol.
    let new_token = auth::sign_device_claims(
        &device_secret(&state.config),
        &json!({
            "machine_id": machine_id,
            "machine_name": device.name,
            "jti": auth::new_id(),
        }),
    )
    .map_err(|_| "Token signing failed".to_string())?;
    let rotation = json!({
        "id": rotation_id,
        "status": "pending",
        "pendingToken": new_token,
        "requestedAt": crate::resources::iso_now(),
        "requestedBy": user.username,
    });
    state
        .store
        .mutate_device(&device.id, |fresh| {
            if let Some(obj) = fresh.payload.as_object_mut() {
                obj.insert("tokenRotation".to_string(), rotation);
                true
            } else {
                false
            }
        })
        .await
        .map_err(|err| err.to_string())?;
    eprintln!(
        "[device-token] rotation requested device={} rotation={rotation_id} by={} connected={connected}",
        device.id, user.username
    );
    if connected {
        return deliver_pending_rotation(state, &device.id).await;
    }
    Ok(TokenRotationOutcome {
        id: rotation_id,
        status: "pending".to_string(),
        connected,
        delivery_error: None,
    })
}

/// Delivers the pending rotation over the device's live
/// channel. The caller holds the rotation lock. On the
/// agent's acknowledgement the rotation becomes `delivered`
/// (old-token connections refused from then on); on any
/// failure it stays `pending` with the reason recorded, and
/// the old token keeps working — a failed delivery never
/// bricks the device.
async fn deliver_pending_rotation(
    state: &AppState,
    device_id: &str,
) -> Result<TokenRotationOutcome, String> {
    let device = state
        .store
        .get_device(device_id)
        .await
        .map_err(|err| err.to_string())?
        .ok_or("Device not found")?;
    let Some(rotation) = pending_rotation(&device).cloned() else {
        // Promoted between the caller's check and here.
        let id = device
            .payload
            .get("tokenRotationLast")
            .and_then(|last| last.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Ok(TokenRotationOutcome {
            id,
            status: "completed".to_string(),
            connected: true,
            delivery_error: None,
        });
    };
    let rotation_id = rotation
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let job = json!({
        "entity": "agent",
        "message": "rotate-device-token",
        "params": {
            "rotationId": rotation_id,
            "deviceToken": rotation.get("pendingToken").cloned().unwrap_or(Value::Null),
            "server": broker_entry(&state.config),
        },
    });
    let result = state
        .channels
        .send_job(
            &machine_id,
            job.clone(),
            DeviceTimeout::for_message_duration(&state.config, &job),
        )
        .await;
    let delivery_error = match &result {
        Ok(response) => {
            let ok = match response.get("ok") {
                Some(Value::Bool(value)) => *value,
                Some(Value::Number(number)) => number.as_i64() == Some(1),
                _ => false,
            };
            if ok {
                None
            } else {
                Some(
                    response
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("device rejected the token rotation")
                        .to_string(),
                )
            }
        }
        Err(err) => Some(err.clone()),
    };
    // Transition atomically on the freshest record: the
    // agent may already have reconnected with the new
    // token (promotion needs the rotation lock, so it
    // cannot have completed while we hold it — but other
    // writers may have touched the record, and a stale
    // whole-payload write would resurrect their fields).
    let mut still_pending = false;
    let found = state
        .store
        .mutate_device(device_id, |fresh| {
            still_pending = pending_rotation(fresh)
                .and_then(|rotation| rotation.get("id"))
                .and_then(Value::as_str)
                == Some(rotation_id.as_str());
            if !still_pending {
                return false;
            }
            if let Some(obj) = fresh
                .payload
                .get_mut("tokenRotation")
                .and_then(Value::as_object_mut)
            {
                match &delivery_error {
                    None => {
                        obj.insert("status".to_string(), json!("delivered"));
                        obj.insert(
                            "deliveredAt".to_string(),
                            json!(crate::resources::iso_now()),
                        );
                        obj.remove("lastDeliveryError");
                    }
                    Some(err) => {
                        obj.insert("status".to_string(), json!("pending"));
                        obj.insert("lastDeliveryError".to_string(), json!(err));
                    }
                }
                true
            } else {
                false
            }
        })
        .await
        .map_err(|err| err.to_string())?;
    if found.is_none() {
        return Err("Device not found".to_string());
    }
    if !still_pending {
        return Ok(TokenRotationOutcome {
            id: rotation_id,
            status: "completed".to_string(),
            connected: true,
            delivery_error: None,
        });
    }
    match &delivery_error {
        None => eprintln!(
            "[device-token] rotation delivered device={device_id} rotation={rotation_id}"
        ),
        Some(err) => eprintln!(
            "[device-token] rotation delivery failed device={device_id} rotation={rotation_id}: {err}"
        ),
    }
    Ok(TokenRotationOutcome {
        id: rotation_id,
        status: if delivery_error.is_none() {
            "delivered".to_string()
        } else {
            "pending".to_string()
        },
        connected: true,
        delivery_error,
    })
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
    /// The device's address list (`ip_list`), when sent.
    pub ip_list: Option<String>,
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
    let reported: Value = serde_json::from_str(&body.interfaces).unwrap_or(Value::Null);
    if reported.as_array().is_none_or(|list| list.is_empty()) {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Device without interfaces is not allowed",
        ));
    }
    // F1: the stored record carries the fork-normalised real
    // inventory (management defaults, WAN/LAN classification,
    // auto metrics), not the raw report.
    let interfaces = normalize_interfaces(&reported);
    if interfaces.is_empty() {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The interfaces are not supported",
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
        &json!({
            "machine_id": body.machine_id,
            "machine_name": machine_name,
            "jti": auth::new_id(),
        }),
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
            "ipList": body.ip_list.clone().unwrap_or_default(),
            "versions": body.versions.clone().unwrap_or_else(|| json!({
                "agent": body.agent_version.clone()
                    .or_else(|| body.fwagent_version.clone())
                    .unwrap_or_default(),
            })),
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
    // Token rotation (F10) transitions run under the
    // rotation lock, shared with the management request and
    // delivery paths. The pending token is accepted here —
    // presenting it is the agent's confirmation, and it is
    // promoted to current before the upgrade, which is the
    // moment the old token stops working. The old token is
    // accepted while a rotation is merely pending (delivery
    // then happens over this channel) and refused once
    // delivery was acknowledged.
    let device = {
        let _guard = state.channels.rotation_lock.lock().await;
        let mut device = state
            .store
            .find_device_by_machine_id(&machine_id)
            .await
            .map_err(internal_error)?
            .ok_or_else(reject)?;
        let approved = device
            .payload
            .get("isApproved")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !approved {
            return Err(reject());
        }
        let current = device
            .payload
            .get("deviceToken")
            .and_then(Value::as_str)
            .map(str::to_string);
        let rotation = pending_rotation(&device).cloned();
        let pending_token = rotation
            .as_ref()
            .and_then(|rotation| rotation.get("pendingToken"))
            .and_then(Value::as_str)
            .map(str::to_string);
        if token_eq(pending_token.as_deref(), token) {
            let rotation = rotation.unwrap_or(Value::Null);
            let rotation_id = rotation
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            // Promote atomically on the freshest record:
            // writers outside the rotation lock (session
            // teardown, interface refresh, statistics
            // mirroring) must neither resurrect the
            // pre-promotion payload nor lose their fields
            // to this write (patch 106).
            let promoted_token = pending_token.clone().unwrap_or_default();
            let last = json!({
                "id": rotation_id,
                "status": "completed",
                "requestedAt": rotation.get("requestedAt").cloned().unwrap_or(Value::Null),
                "requestedBy": rotation.get("requestedBy").cloned().unwrap_or(Value::Null),
                "completedAt": crate::resources::iso_now(),
            });
            if let Some(fresh) = state
                .store
                .mutate_device(&device.id, |fresh| {
                    if let Some(obj) = fresh.payload.as_object_mut() {
                        obj.insert("deviceToken".to_string(), json!(promoted_token));
                        obj.remove("tokenRotation");
                        obj.insert("tokenRotationLast".to_string(), last);
                        true
                    } else {
                        false
                    }
                })
                .await
                .map_err(internal_error)?
            {
                device = fresh;
            }
            eprintln!(
                "[device-token] rotation completed device={} rotation={rotation_id}",
                device.id
            );
        } else if token_eq(current.as_deref(), token) {
            let delivered = rotation
                .as_ref()
                .and_then(|rotation| rotation.get("status"))
                .and_then(Value::as_str)
                == Some("delivered");
            if delivered {
                return Err(reject());
            }
        } else {
            return Err(reject());
        }
        device
    };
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
            .send_job(
                &machine_id,
                task.clone(),
                DeviceTimeout::QueuedResend.duration(&state.config, &task),
            )
            .await
        {
            Ok(response) => {
                let mut ok = match response.get("ok") {
                    Some(Value::Bool(value)) => *value,
                    Some(Value::Number(number)) => number.as_i64() == Some(1),
                    _ => false,
                };
                // A queued get-device-certificate job
                // (ED-02a.1, P6-13b): the reply carries
                // the public certificate + expiry, which
                // is stored and redistributed here --
                // marking the job completed without
                // saving would lose the credential the
                // device just generated. A reply that
                // fails validation marks the job failed
                // and clears jobQueued so rotation
                // re-queues.
                if ok
                    && task.get("message").and_then(Value::as_str) == Some("get-device-certificate")
                {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    match crate::ikev2cert::parse_agent_reply(&response, now) {
                        Ok((certificate, expire)) => {
                            match crate::ikev2cert::save_certificate(
                                state,
                                &device.id,
                                &certificate,
                                expire,
                            )
                            .await
                            {
                                Ok(()) => {
                                    if let Ok(Some(fresh)) =
                                        state.store.get_device(&device.id).await
                                    {
                                        crate::ikev2cert::redistribute(state, &fresh).await;
                                    }
                                }
                                Err(err) => {
                                    eprintln!(
                                        "[ikev2-cert] queued generation save for {}: {err}",
                                        device.id
                                    );
                                    ok = false;
                                }
                            }
                        }
                        Err(err) => {
                            eprintln!(
                                "[ikev2-cert] queued generation reply for {}: {err}",
                                device.id
                            );
                            ok = false;
                        }
                    }
                    if !ok {
                        crate::ikev2cert::set_job_queued(state, &device.id, false).await;
                    }
                }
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
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let handle = Arc::new(ConnectionHandle {
        sender: tx,
        pending: Arc::new(Mutex::new(HashMap::new())),
        seq: Arc::new(AtomicU64::new(0)),
        chunks: Arc::new(Mutex::new(HashMap::new())),
    });
    // Register before marking connected: a predecessor
    // session tearing down concurrently (the rotation
    // reconnect) must see this session in the registry and
    // leave both the handle and the flag alone.
    state.channels.register(&machine_id, handle.clone());
    set_connected(&state, &device, true).await;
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
    // F10: a rotation requested while the device was
    // offline is delivered over this channel (the old token
    // authenticated it; that overlap is the documented
    // semantics). The agent persists, acknowledges, and
    // reconnects with the new token, which promotes it.
    {
        let rotation_state = state.clone();
        let rotation_device = device.clone();
        tokio::spawn(async move {
            let _guard = rotation_state.channels.rotation_lock.lock().await;
            let pending = match rotation_state.store.get_device(&rotation_device.id).await {
                Ok(Some(fresh)) => {
                    pending_rotation(&fresh)
                        .and_then(|rotation| rotation.get("status"))
                        .and_then(Value::as_str)
                        == Some("pending")
                }
                _ => false,
            };
            if pending {
                if let Err(err) =
                    deliver_pending_rotation(&rotation_state, &rotation_device.id).await
                {
                    eprintln!(
                        "[device-token] rotation delivery for {} failed: {err}",
                        rotation_device.id
                    );
                }
            }
        });
    }
    // F1: pull the live inventory right after the channel
    // opens (the fork's get-device-info on connect) and merge
    // it into the stored record, so a placeholder registration
    // is replaced by the real NICs without operator action.
    {
        let refresh_state = state.clone();
        let refresh_device = device.clone();
        tokio::spawn(async move {
            if let Err(err) = refresh_device_interfaces(&refresh_state, &refresh_device).await {
                eprintln!(
                    "[device] interface refresh for {} failed: {err}",
                    refresh_device.id
                );
            }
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
    state.channels.unregister(&machine_id, &handle);
    // A successor session may already be registered (the
    // token-rotation reconnect): only the last session out
    // marks the device disconnected.
    if !state.channels.is_connected(&machine_id) {
        if let Ok(Some(device)) = state.store.find_device_by_machine_id(&machine_id).await {
            set_connected(&state, &device, false).await;
        }
    }
}

/// Sets the `isConnected` flag on a device document.
/// The write is an atomic read-modify-write: a session
/// teardown that merely reloads first can still land its
/// stale payload after a concurrent token-rotation
/// promotion and resurrect the superseded
/// `deviceToken` / `tokenRotation` (patch 106).
async fn set_connected(state: &AppState, device: &DeviceRecord, connected: bool) {
    let _ = state
        .store
        .mutate_device(&device.id, |fresh| {
            if let Some(obj) = fresh.payload.as_object_mut() {
                obj.insert("isConnected".to_string(), json!(connected));
                true
            } else {
                false
            }
        })
        .await;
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

/// Whether a reported `devId` has a supported form (the fork's
/// `validateDevId`: PCI, USB or VLAN-over-PCI, hex groups
/// zero-padded as the agent derives them).
fn valid_dev_id(dev_id: &str) -> bool {
    fn pci(text: &str) -> bool {
        let Some(rest) = text.strip_prefix("pci:") else {
            return false;
        };
        let parts: Vec<&str> = rest.split(':').collect();
        let hex = |part: &str, lens: &[usize]| {
            lens.contains(&part.len()) && part.chars().all(|c| c.is_ascii_hexdigit())
        };
        match parts.as_slice() {
            [bus, slot_fn] => {
                hex(bus, &[2, 4])
                    && slot_fn
                        .split_once('.')
                        .map(|(slot, function)| hex(slot, &[2]) && hex(function, &[2]))
                        .unwrap_or(false)
            }
            [domain, bus, slot_fn] => {
                hex(domain, &[2, 4])
                    && hex(bus, &[2, 4])
                    && slot_fn
                        .split_once('.')
                        .map(|(slot, function)| hex(slot, &[2]) && hex(function, &[2]))
                        .unwrap_or(false)
            }
            _ => false,
        }
    }
    if pci(dev_id) {
        return true;
    }
    if let Some(rest) = dev_id.strip_prefix("vlan.") {
        if let Some((tag, parent)) = rest.split_once('.') {
            return tag
                .parse::<u32>()
                .map(|tag| (1..=4094).contains(&tag))
                .unwrap_or(false)
                && pci(parent);
        }
        return false;
    }
    dev_id.starts_with("usb:usb")
}

/// The placeholder pair the agent registers with when the host
/// has no usable interface (and the load simulator always
/// uses). A real inventory report must replace these, never
/// sit beside them (Phase 6 finding F1).
fn is_placeholder(iface: &Value) -> bool {
    matches!(
        iface.get("devId").and_then(Value::as_str),
        Some("pci:0000:00:00.00" | "pci:0000:00:01.00")
    ) && matches!(
        iface.get("name").and_then(Value::as_str),
        Some("dummy0" | "dummy1")
    )
}

/// Normalises one reported interface the way the fork's
/// registration does: management defaults (`locked`,
/// unassigned, STUN on, link/internet state, MTU), WAN when a
/// gateway (or LTE/PPPoE) is present, LAN otherwise, VLAN
/// tag/parent decomposition. Returns `None` for an unsupported
/// devId (the fork filters those out).
fn normalize_reported(iface: &Value) -> Option<Value> {
    let dev_id = iface.get("devId").and_then(Value::as_str)?;
    if !valid_dev_id(dev_id) {
        return None;
    }
    let mut entry = iface.clone();
    let obj = entry.as_object_mut()?;
    if let Some(rest) = dev_id.strip_prefix("vlan.") {
        if let Some((tag, parent)) = rest.split_once('.') {
            obj.insert("vlanTag".into(), json!(tag));
            obj.insert("parentDevId".into(), json!(parent));
        }
    }
    obj.insert("locked".into(), json!(true));
    obj.entry("isAssigned").or_insert(json!(false));
    obj.insert("useStun".into(), json!(true));
    obj.entry("useFixedPublicPort").or_insert(json!(false));
    let link = obj
        .get("link")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    obj.insert("linkStatus".into(), json!(link));
    let internet = match obj.get("internetAccess") {
        None | Some(Value::Null) => "",
        Some(Value::Bool(true)) if link != "down" => "yes",
        Some(Value::String(text)) if text == "yes" && link != "down" => "yes",
        Some(_) => "no",
    };
    obj.insert("internetAccess".into(), json!(internet));
    let mtu = obj
        .get("mtu")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|t| t.parse().ok()))
        })
        .unwrap_or(1500);
    obj.insert("mtu".into(), json!(mtu));
    let device_type = obj
        .get("deviceType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let gateway = obj
        .get("gateway")
        .and_then(Value::as_str)
        .filter(|g| !g.is_empty())
        .map(str::to_string);
    // F57: a reported gateway6 likewise marks a WAN.
    let gateway6 = obj
        .get("gateway6")
        .and_then(Value::as_str)
        .filter(|g| !g.is_empty())
        .map(str::to_string);
    if gateway.is_some() || gateway6.is_some() || device_type == "lte" || device_type == "pppoe" {
        obj.insert("type".into(), json!("WAN"));
        obj.entry("dhcp").or_insert(json!("no"));
        if device_type == "pppoe" {
            obj.insert("dhcp".into(), json!("yes"));
        }
    } else {
        obj.insert("type".into(), json!("LAN"));
        let dhcp_yes = obj.get("dhcp").and_then(Value::as_str) == Some("yes")
            && obj
                .get("IPv4")
                .and_then(Value::as_str)
                .map(|ip| !ip.is_empty())
                .unwrap_or(false);
        obj.insert("dhcp".into(), json!(if dhcp_yes { "yes" } else { "no" }));
        obj.entry("routing").or_insert(json!("NONE"));
        obj.insert("gateway".into(), json!(""));
        obj.insert("gateway6".into(), json!(""));
        obj.insert("metric".into(), json!(""));
    }
    Some(entry)
}

/// Assigns fork-style auto metrics (+100 steps above the
/// highest configured) to WAN interfaces without one.
fn assign_auto_metrics(interfaces: &mut [Value]) {
    let metric_of = |iface: &Value| -> Option<i64> {
        iface.get("metric").and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))
        })
    };
    let mut highest = interfaces.iter().filter_map(metric_of).max().unwrap_or(0);
    for iface in interfaces.iter_mut() {
        let is_wan = iface.get("type").and_then(Value::as_str) == Some("WAN");
        if is_wan && metric_of(iface).is_none() {
            highest += 100;
            if let Some(obj) = iface.as_object_mut() {
                obj.insert("metric".into(), json!(highest));
            }
        }
    }
}

/// Registration-time normalisation of the reported inventory.
pub(crate) fn normalize_interfaces(reported: &Value) -> Vec<Value> {
    let mut interfaces: Vec<Value> = reported
        .as_array()
        .map(|list| list.iter().filter_map(normalize_reported).collect())
        .unwrap_or_default();
    assign_auto_metrics(&mut interfaces);
    interfaces
}

/// Merges a live inventory report (`get-device-info`) into the
/// stored interface list. Matching is by devId, then MAC.
/// Operator configuration (assignment, type, addressing,
/// labels, QoS, …) survives on matched interfaces; inventory
/// facts (name, driver, MAC, MTU, link, reported addresses)
/// refresh. New real interfaces are added. Placeholder
/// entries are dropped once a real inventory arrives — unless
/// one carries operator configuration that matches nothing
/// real, which fails loudly instead of silently discarding
/// the operator's work. Stored real interfaces absent from
/// the report are kept (hardware can be down or removed
/// temporarily; the fork's reconfig merge never deletes).
pub(crate) fn merge_reported_interfaces(
    stored: &Value,
    reported: &[Value],
) -> Result<Value, String> {
    let reported: Vec<Value> = reported.iter().filter_map(normalize_reported).collect();
    if reported.is_empty() {
        return Err("device reported no supported interfaces".into());
    }
    let has_real = reported.iter().any(|iface| !is_placeholder(iface));
    let stored_list: Vec<Value> = stored.as_array().cloned().unwrap_or_default();
    let mut merged: Vec<Value> = Vec::new();
    let mut matched_reported = vec![false; reported.len()];

    let operator_configured = |iface: &Value| {
        iface.get("isAssigned").and_then(Value::as_bool) == Some(true)
            || iface
                .get("pathlabels")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false)
            || iface
                .get("qosPolicy")
                .map(|v| !v.is_null())
                .unwrap_or(false)
    };

    for entry in &stored_list {
        let dev_id = entry.get("devId").and_then(Value::as_str).unwrap_or("");
        let mac = entry
            .get("MAC")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let found = reported
            .iter()
            .position(|candidate| candidate.get("devId").and_then(Value::as_str) == Some(dev_id));
        let found = found.or_else(|| {
            if mac.is_empty() {
                None
            } else {
                reported.iter().position(|candidate| {
                    candidate
                        .get("MAC")
                        .and_then(Value::as_str)
                        .map(|m| m.to_ascii_lowercase() == mac)
                        .unwrap_or(false)
                })
            }
        });
        match found {
            Some(index) => {
                matched_reported[index] = true;
                let fresh = &reported[index];
                let mut out = entry.clone();
                if let (Some(obj), Some(fresh_obj)) = (out.as_object_mut(), fresh.as_object()) {
                    // Inventory facts refresh when reported.
                    for key in [
                        "devId",
                        "name",
                        "driver",
                        "MAC",
                        "mtu",
                        "link",
                        "linkStatus",
                        "internetAccess",
                        "deviceType",
                        "vlanTag",
                        "parentDevId",
                    ] {
                        if let Some(value) = fresh_obj.get(key) {
                            obj.insert(key.into(), value.clone());
                        }
                    }
                    // Reported addressing refreshes only an
                    // unassigned interface; an assigned one's
                    // addressing is operator configuration.
                    let assigned = obj.get("isAssigned").and_then(Value::as_bool) == Some(true);
                    if !assigned {
                        for key in [
                            "IPv4", "IPv4Mask", "IPv6", "IPv6Mask", "gateway", "gateway6", "type",
                        ] {
                            if let Some(value) = fresh_obj.get(key) {
                                obj.insert(key.into(), value.clone());
                            }
                        }
                    }
                    obj.insert("locked".into(), json!(true));
                }
                merged.push(out);
            }
            None => {
                if is_placeholder(entry) && has_real {
                    if operator_configured(entry) {
                        return Err(format!(
                            "placeholder interface {dev_id} carries operator configuration \
                             that matches no reported interface; reassign it to a real \
                             interface before applying"
                        ));
                    }
                    // Unconfigured placeholder: replaced by the
                    // real inventory below.
                    continue;
                }
                merged.push(entry.clone());
            }
        }
    }
    for (index, fresh) in reported.into_iter().enumerate() {
        if !(matched_reported[index] || has_real && is_placeholder(&fresh)) {
            merged.push(fresh);
        }
    }
    assign_auto_metrics(&mut merged);
    Ok(Value::Array(merged))
}

/// Asks the connected device for its current inventory
/// (`get-device-info`, which the fork sends right after the
/// channel opens) and merges it into the stored record,
/// returning the refreshed device. This is what stops a
/// placeholder registration from surviving contact with the
/// real hardware (F1).
pub(crate) async fn refresh_device_interfaces(
    state: &AppState,
    device: &DeviceRecord,
) -> Result<DeviceRecord, String> {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if machine_id.is_empty() || !state.channels.is_connected(&machine_id) {
        return Ok(device.clone());
    }
    let response = state
        .channels
        .send_job(
            &machine_id,
            json!({ "entity": "agent", "message": "get-device-info", "params": {} }),
            DeviceTimeout::Direct.duration(&state.config, &Value::Null),
        )
        .await?;
    let reported = response
        .get("message")
        .and_then(|message| message.get("network"))
        .and_then(|network| network.get("interfaces"))
        .and_then(Value::as_array)
        .cloned()
        .ok_or("device answered get-device-info without network.interfaces")?;
    // Merge atomically onto the freshest record: the
    // get-device-info round trip above can span a
    // token-rotation promotion, and a stale whole-payload
    // write would resurrect it (patch 106).
    let mut merge_error: Option<String> = None;
    let fresh = state
        .store
        .mutate_device(&device.id, |fresh| {
            let stored = fresh
                .payload
                .get("interfaces")
                .cloned()
                .unwrap_or_else(|| json!([]));
            match merge_reported_interfaces(&stored, &reported) {
                Ok(merged) => {
                    if let Some(obj) = fresh.payload.as_object_mut() {
                        obj.insert("interfaces".into(), merged);
                        true
                    } else {
                        false
                    }
                }
                Err(err) => {
                    merge_error = Some(err);
                    false
                }
            }
        })
        .await
        .map_err(|err| err.to_string())?;
    if let Some(err) = merge_error {
        return Err(err);
    }
    Ok(fresh.unwrap_or_else(|| device.clone()))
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

    #[test]
    fn timeout_classification_follows_the_original_classes() {
        use crate::config::Config;
        let config = Config::from_sources(None, &HashMap::new());
        let budget = |msg: Value| DeviceTimeout::for_message_duration(&config, &msg);
        // Job class: apply and mutations get jobTimeout.
        for verb in [
            "sync-device",
            "rotate-device-token",
            "modify-lte-pin",
            "modify-tunnel",
        ] {
            let msg = json!({"entity": "agent", "message": verb});
            assert_eq!(
                DeviceTimeout::for_message(&msg),
                DeviceTimeout::Job,
                "{verb}"
            );
            assert_eq!(budget(msg), Duration::from_secs(180), "{verb}");
        }
        // Unknown/raw verbs are job-class, never direct.
        let msg = json!({"entity": "agent", "message": "some-future-verb"});
        assert_eq!(budget(msg), Duration::from_secs(180));
        let msg = json!({"entity": "agent"});
        assert_eq!(budget(msg), Duration::from_secs(180));
        // Direct reads get directMessageTimeout.
        for verb in [
            "get-device-stats",
            "get-device-info",
            "get-device-os-routes",
            "get-device-logs",
            "get-bgp-status",
            "get-lte-info",
            "get-wifi-info",
        ] {
            let msg = json!({"entity": "agent", "message": verb});
            assert_eq!(
                DeviceTimeout::for_message(&msg),
                DeviceTimeout::Direct,
                "{verb}"
            );
            assert_eq!(budget(msg), Duration::from_secs(15), "{verb}");
        }
        // Certificate generation keeps its 120 s precedent.
        let msg = json!({"entity": "agent", "message": "get-device-certificate"});
        assert_eq!(budget(msg), Duration::from_secs(120));
        // Packet traces: direct budget for the default
        // capture window, window-plus-margin beyond it,
        // capped at the job budget.
        let msg = json!({"message": "get-device-packet-traces", "params": {"timeout": 5}});
        assert_eq!(budget(msg), Duration::from_secs(15));
        let msg = json!({"message": "get-device-packet-traces", "params": {"timeout": 30}});
        assert_eq!(budget(msg), Duration::from_secs(35));
        let msg = json!({"message": "get-device-packet-traces", "params": {"timeout": 9999}});
        assert_eq!(budget(msg), Duration::from_secs(180));
        // Queued resend is its own bounded class.
        assert_eq!(
            DeviceTimeout::QueuedResend.duration(&config, &Value::Null),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn registration_normalises_real_inventory() {
        let reported = json!([
            {"devId": "pci:0000:00:08.00", "name": "enp0s8", "driver": "virtio_net",
             "MAC": "52:54:00:12:34:56", "mtu": 1500, "link": "up",
             "IPv4": "192.168.1.78", "IPv4Mask": "24",
             "gateway": "192.168.1.1", "deviceType": "dpdk"},
            {"devId": "pci:0000:00:09.00", "name": "enp0s9", "driver": "virtio_net",
             "MAC": "52:54:00:12:34:57", "mtu": 1500, "link": "down",
             "deviceType": "dpdk"},
            {"devId": "not-a-devid", "name": "bogus"},
        ]);
        let interfaces = normalize_interfaces(&reported);
        assert_eq!(interfaces.len(), 2, "unsupported devId filtered");
        assert_eq!(interfaces[0]["type"], "WAN");
        assert_eq!(interfaces[0]["isAssigned"], false);
        assert_eq!(interfaces[0]["locked"], true);
        assert_eq!(interfaces[0]["metric"], 100, "auto metric assigned");
        assert_eq!(interfaces[1]["type"], "LAN");
        assert_eq!(interfaces[1]["linkStatus"], "down");
    }

    #[test]
    fn merge_replaces_placeholders_and_keeps_operator_config() {
        let stored = json!([
            {"devId": "pci:0000:00:00.00", "name": "dummy0", "driver": "dummy"},
            {"devId": "pci:0000:00:01.00", "name": "dummy1", "driver": "dummy"},
            {"devId": "pci:0000:00:08.00", "name": "old-name", "type": "WAN",
             "isAssigned": true, "IPv4": "192.168.1.78", "IPv4Mask": "24",
             "gateway": "192.168.1.1", "pathlabels": ["label1"]},
        ]);
        let reported = vec![
            json!({"devId": "pci:0000:00:08.00", "name": "enp0s8",
                   "MAC": "52:54:00:12:34:56", "mtu": 1500, "link": "up",
                   "IPv4": "192.168.1.99", "IPv4Mask": "24",
                   "gateway": "192.168.1.1", "deviceType": "dpdk"}),
            json!({"devId": "pci:0000:00:09.00", "name": "enp0s9",
                   "MAC": "52:54:00:12:34:57", "mtu": 1500, "link": "up",
                   "deviceType": "dpdk"}),
        ];
        let merged = merge_reported_interfaces(&stored, &reported).unwrap();
        let list = merged.as_array().unwrap();
        assert_eq!(list.len(), 2, "placeholders replaced: {merged}");
        assert_eq!(list[0]["name"], "enp0s8", "inventory name refreshed");
        assert_eq!(list[0]["isAssigned"], true, "operator config kept");
        assert_eq!(list[0]["IPv4"], "192.168.1.78", "assigned addressing kept");
        assert_eq!(list[0]["pathlabels"][0], "label1");
        assert_eq!(list[1]["devId"], "pci:0000:00:09.00");
    }

    #[test]
    fn merge_drops_reported_placeholder_only_beside_real_interfaces() {
        let placeholder = json!({"devId": "pci:0000:00:00.00", "name": "dummy0",
                                 "driver": "dummy"});
        let real = json!({"devId": "pci:0000:00:08.00", "name": "enp0s8",
                          "link": "up", "deviceType": "dpdk"});
        // A placeholder reported beside a real interface is
        // not added; a placeholder-only report is kept as-is.
        let merged = merge_reported_interfaces(&json!([]), &[real, placeholder.clone()]).unwrap();
        let list = merged.as_array().unwrap();
        assert_eq!(list.len(), 1, "placeholder beside real dropped: {merged}");
        assert_eq!(list[0]["devId"], "pci:0000:00:08.00");
        let merged = merge_reported_interfaces(&json!([]), &[placeholder]).unwrap();
        assert_eq!(merged.as_array().unwrap().len(), 1, "placeholder-only kept");
    }

    #[test]
    fn merge_refuses_to_drop_configured_placeholder() {
        let stored = json!([
            {"devId": "pci:0000:00:00.00", "name": "dummy0", "isAssigned": true,
             "type": "WAN", "IPv4": "192.0.2.1", "IPv4Mask": "24"},
        ]);
        let reported = vec![json!({
            "devId": "pci:0000:00:08.00", "name": "enp0s8", "link": "up",
            "deviceType": "dpdk",
        })];
        let err = merge_reported_interfaces(&stored, &reported).unwrap_err();
        assert!(err.contains("placeholder"), "{err}");
    }
}
