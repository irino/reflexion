// SPDX-License-Identifier: Apache-2.0
//! IKEv2 device-certificate provisioning, backend
//! half (ED-02a.1, P6-13b; maintainer decision
//! 2026-12-21, option A: original-faithful).
//!
//! The original shape: the backend sends a
//! `get-device-certificate` job (`{days: 360, type:
//! "ikev2", new: true}`), the agent generates an
//! RSA-4096 self-signed pair on the device (patch
//! 161) and returns only the public certificate and
//! expiry; the backend stores them on the device
//! document as `IKEv2.certificate` /
//! `IKEv2.expireTime` (with `IKEv2.jobQueued` while a
//! generation job is outstanding) and redistributes
//! the public certificate to every peer the device
//! holds an IKEv2 tunnel with, as a `modify-tunnel`
//! job carrying the regenerated tunnel parameters
//! (`ikev2.certificate`, plus the original's
//! role-dependent `ikev2.remote-cert-applied`):
//! responder peers first, then initiator peers, then
//! the device itself (the two-stage order — a peer
//! must trust the new certificate before the device
//! starts presenting it, and the device's own modify
//! reloads its local key/certificate). Rotation: a
//! periodic check (and every management apply)
//! re-queues generation when the certificate is
//! missing or expires within 30 days (the original's
//! `ikev2ExpireDays: 360` /
//! `ikev2RenewBeforeExpireDays: 30`). There is no
//! CRL/OCSP in the original and none here: revocation
//! is regeneration plus redistribution.
//!
//! The private key never reaches this module: the
//! agent's reply is validated to carry a certificate
//! PEM and no private-key material, and nothing here
//! logs certificate contents.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::app::AppState;
use crate::auth;
use crate::store::{DeviceRecord, DocRecord};

/// Certificate lifetime requested from the agent, in
/// days (the original's `ikev2ExpireDays`).
pub const EXPIRE_DAYS: u64 = 360;
/// Rotation window: regenerate when expiry is this
/// close (the original's `ikev2RenewBeforeExpireDays`).
pub const RENEW_BEFORE_DAYS: u64 = 30;
// Generation waits use the certificate timeout class
// (120 s; RSA-4096 keygen on a loaded edge is seconds,
// not the direct-read budget) — see
// `device_api::DeviceTimeout` (F55).

/// The generation job in the original's shape.
pub fn generation_task() -> Value {
    json!({
        "entity": "agent",
        "message": "get-device-certificate",
        "params": { "days": EXPIRE_DAYS, "type": "ikev2", "new": true },
    })
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parses a stored `expireTime` in any producer form:
/// unix seconds (what this backend writes), unix
/// milliseconds (a JS `Date` value), a numeric
/// string, or an ISO-8601 UTC string (a serialised
/// JS `Date`). Anything else is `None` — treated as
/// missing, so rotation re-queues instead of
/// trusting an unreadable expiry.
pub fn parse_expire_time(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => {
            let raw = number.as_u64()?;
            // Milliseconds since epoch are ~1.7e12,
            // seconds ~1.7e9; the threshold sits
            // between the two for any plausible date.
            Some(if raw > 100_000_000_000 {
                raw / 1_000
            } else {
                raw
            })
        }
        Value::String(text) => {
            let text = text.trim();
            if let Ok(raw) = text.parse::<u64>() {
                return parse_expire_time(&json!(raw));
            }
            parse_iso8601_utc(text)
        }
        _ => None,
    }
}

/// `YYYY-MM-DDTHH:MM:SS(.fff)?Z` to unix seconds.
fn parse_iso8601_utc(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: u32 = date.next()?.parse().ok()?;
    let day: u32 = date.next()?.parse().ok()?;
    if date.next().is_some() || !(1..=12).contains(&month) || day == 0 || day > 31 {
        return None;
    }
    let time = time.split('.').next()?;
    let mut time = time.split(':');
    let hour: u64 = time.next()?.parse().ok()?;
    let minute: u64 = time.next()?.parse().ok()?;
    let second: u64 = time.next()?.parse().ok()?;
    if time.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// The stored public certificate and expiry, when
/// both are present and readable.
pub fn stored_certificate(payload: &Value) -> Option<(String, u64)> {
    let ikev2 = payload.get("IKEv2")?;
    let certificate = ikev2.get("certificate")?.as_str()?;
    if !certificate.contains("-----BEGIN CERTIFICATE-----") {
        return None;
    }
    let expire = parse_expire_time(ikev2.get("expireTime")?)?;
    Some((certificate.to_string(), expire))
}

/// Whether generation must (re)run for this device
/// document: no readable certificate, or expiry
/// inside the rotation window.
pub fn needs_renewal(payload: &Value, now: u64) -> bool {
    match stored_certificate(payload) {
        None => true,
        Some((_, expire)) => expire <= now.saturating_add(RENEW_BEFORE_DAYS * 86_400),
    }
}

/// Whether a usable (unexpired) certificate is
/// stored, even if rotation is due: an offline
/// device inside the rotation window keeps working
/// on the old certificate until it reconnects.
pub fn has_usable_certificate(payload: &Value, now: u64) -> bool {
    stored_certificate(payload).is_some_and(|(_, expire)| expire > now)
}

fn ref_id(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        Some(Value::Object(map)) => map
            .get("_id")
            .or_else(|| map.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

fn is_active_ikev2_tunnel(tunnel: &Value) -> bool {
    let truthy = |key: &str| match tunnel.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => matches!(
            text.trim().to_ascii_lowercase().as_str(),
            "true" | "yes" | "1"
        ),
        _ => false,
    };
    tunnel.get("encryptionMethod").and_then(Value::as_str) == Some("ikev2")
        && tunnel.get("peer").is_none()
        && truthy("isActive")
        && !truthy("isPending")
}

/// The IKEv2 tunnels involving `device`, as
/// `(tunnel payload, device_is_side_a)`.
pub fn ikev2_tunnels_for<'a>(
    tunnels: &'a [DocRecord],
    device: &DeviceRecord,
) -> Vec<(&'a Value, bool)> {
    let machine = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mine =
        |value: Option<&Value>| ref_id(value).is_some_and(|id| id == device.id || id == machine);
    tunnels
        .iter()
        .filter(|doc| is_active_ikev2_tunnel(&doc.payload))
        .filter_map(|doc| {
            if mine(doc.payload.get("deviceA")) {
                Some((&doc.payload, true))
            } else if mine(doc.payload.get("deviceB")) {
                Some((&doc.payload, false))
            } else {
                None
            }
        })
        .collect()
}

/// Validates the agent's `get-device-certificate`
/// reply (`{ok, message: {certificate, expireTime}}`):
/// a certificate PEM, a future expiry, and — as a
/// hard guard — no private-key material anywhere in
/// the reply. The error never echoes the reply.
pub fn parse_agent_reply(response: &Value, now: u64) -> Result<(String, u64), String> {
    let ok = match response.get("ok") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_i64() == Some(1),
        _ => false,
    };
    if !ok {
        let message = response
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("device refused get-device-certificate");
        return Err(message.to_string());
    }
    let message = response
        .get("message")
        .ok_or("get-device-certificate reply without a message")?;
    if message.to_string().contains("PRIVATE KEY") {
        return Err(
            "get-device-certificate reply carried private-key material; refusing to store it"
                .to_string(),
        );
    }
    let certificate = message
        .get("certificate")
        .and_then(Value::as_str)
        .filter(|pem| pem.contains("-----BEGIN CERTIFICATE-----"))
        .ok_or("get-device-certificate reply without a certificate PEM")?
        .to_string();
    let expire = message
        .get("expireTime")
        .and_then(parse_expire_time)
        .ok_or("get-device-certificate reply without a readable expireTime")?;
    if expire <= now {
        return Err("get-device-certificate reply carries an already-expired certificate".into());
    }
    Ok((certificate, expire))
}

pub(crate) async fn set_job_queued(state: &AppState, device_id: &str, queued: bool) {
    let _ = state
        .store
        .mutate_device(device_id, |fresh| {
            let Some(obj) = fresh.payload.as_object_mut() else {
                return false;
            };
            let ikev2 = obj.entry("IKEv2".to_string()).or_insert_with(|| json!({}));
            let Some(ikev2) = ikev2.as_object_mut() else {
                return false;
            };
            ikev2.insert("jobQueued".to_string(), json!(queued));
            true
        })
        .await;
}

/// Stores the public certificate + expiry on the
/// device document (atomically on the freshest
/// record, patch-106 discipline), clearing
/// `jobQueued`.
pub(crate) async fn save_certificate(
    state: &AppState,
    device_id: &str,
    certificate: &str,
    expire: u64,
) -> Result<(), String> {
    state
        .store
        .mutate_device(device_id, |fresh| {
            let Some(obj) = fresh.payload.as_object_mut() else {
                return false;
            };
            let ikev2 = obj.entry("IKEv2".to_string()).or_insert_with(|| json!({}));
            let Some(ikev2) = ikev2.as_object_mut() else {
                return false;
            };
            ikev2.insert("certificate".to_string(), json!(certificate));
            ikev2.insert("expireTime".to_string(), json!(expire));
            ikev2.insert("jobQueued".to_string(), json!(false));
            true
        })
        .await
        .map_err(|err| format!("store IKEv2 certificate: {err}"))?;
    Ok(())
}

/// Queues a generation job for an offline (or
/// not-yet-connected) device: a pending job document
/// carrying the task, delivered by
/// `dispatch_queued_jobs` on the next connection,
/// whose reply handling saves and redistributes.
/// Deduplicated by `IKEv2.jobQueued`.
pub async fn queue_generation(state: &AppState, device: &DeviceRecord) {
    let already = device
        .payload
        .get("IKEv2")
        .and_then(|ikev2| ikev2.get("jobQueued"))
        .and_then(Value::as_bool)
        == Some(true);
    if already {
        return;
    }
    let job = DocRecord {
        collection: "jobs".to_string(),
        id: auth::new_id(),
        org_id: device.org_id.clone(),
        account_id: String::new(),
        payload: json!({
            "title": "Get device certificate",
            "device": device.id,
            "method": "get-device-certificate",
            "status": "pending",
            "task": generation_task(),
        }),
    };
    if state.store.insert_doc(&job).await.is_ok() {
        set_job_queued(state, &device.id, true).await;
    }
}

/// Sends the generation job to a connected device,
/// saves the returned public certificate and
/// redistributes it to the peers. The device
/// document is reloaded first so the tunnel set and
/// machine id are current.
pub async fn request_certificate(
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
        return Err(format!(
            "device {} is not connected; cannot run get-device-certificate",
            device.id
        ));
    }
    let response = state
        .channels
        .send_job(
            &machine_id,
            generation_task(),
            crate::device_api::DeviceTimeout::Certificate.duration(&state.config, &Value::Null),
        )
        .await
        .map_err(|err| format!("get-device-certificate to {}: {err}", device.id))?;
    let (certificate, expire) = parse_agent_reply(&response, now_unix())?;
    save_certificate(state, &device.id, &certificate, expire).await?;
    let fresh = state
        .store
        .get_device(&device.id)
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("device {} vanished", device.id))?;
    redistribute(state, &fresh).await;
    Ok(fresh)
}

/// One `modify-tunnel` job for `target` carrying the
/// regenerated parameters of tunnel `num` (which now
/// name the peer's current certificate), with the
/// original's role-dependent `remote-cert-applied`.
/// Offline targets get the job queued; delivery
/// failures queue it too — redistribution must not
/// be lost because a peer was briefly unreachable.
async fn send_modify_tunnel(
    state: &AppState,
    target: &DeviceRecord,
    num: i64,
    remote_cert_applied: bool,
) {
    let generated = match crate::syncgen::generate(&state.store, target).await {
        Ok(generated) => generated,
        Err(err) => {
            eprintln!(
                "[ikev2-cert] modify-tunnel generation for {} failed: {err}",
                target.id
            );
            return;
        }
    };
    let Some(request) = generated.requests.iter().find(|request| {
        request.get("message").and_then(Value::as_str) == Some("add-tunnel")
            && request
                .get("params")
                .and_then(|params| params.get("tunnel-id"))
                .and_then(Value::as_i64)
                == Some(num)
    }) else {
        return;
    };
    let mut params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    if let Some(ikev2) = params.get_mut("ikev2").and_then(Value::as_object_mut) {
        ikev2.insert(
            "remote-cert-applied".to_string(),
            json!(remote_cert_applied),
        );
    }
    let task = json!({
        "entity": "agent",
        "message": "modify-tunnel",
        "params": params,
    });
    let machine_id = target
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let delivered = !machine_id.is_empty()
        && state.channels.is_connected(&machine_id)
        && matches!(
            state
                .channels
                .send_job(&machine_id, task.clone(), crate::device_api::DeviceTimeout::QueuedResend.duration(&state.config, &task))
                .await,
            Ok(response) if matches!(response.get("ok"),
                Some(Value::Bool(true)))
                || matches!(response.get("ok"),
                    Some(Value::Number(n)) if n.as_i64() == Some(1))
        );
    if !delivered {
        let job = DocRecord {
            collection: "jobs".to_string(),
            id: auth::new_id(),
            org_id: target.org_id.clone(),
            account_id: String::new(),
            payload: json!({
                "title": "Modify tunnel (IKEv2 certificate)",
                "device": target.id,
                "method": "modify-tunnel",
                "status": "pending",
                "task": task,
            }),
        };
        let _ = state.store.insert_doc(&job).await;
    }
}

/// Redistributes `device`'s (new) public certificate
/// to its IKEv2 peers, two-stage as the original:
/// responder peers first (they must trust the new
/// certificate before it is presented), then
/// initiator peers, then the device itself (its
/// modify reloads the local key/certificate and
/// resumes initiation). Peers are deduplicated per
/// tunnel; a device with no IKEv2 tunnels
/// redistributes nothing.
pub async fn redistribute(state: &AppState, device: &DeviceRecord) {
    let tunnels = match state.store.list_docs("tunnels", &device.org_id, "").await {
        Ok(tunnels) => tunnels,
        Err(err) => {
            eprintln!("[ikev2-cert] list tunnels for {}: {err}", device.id);
            return;
        }
    };
    let mine = ikev2_tunnels_for(&tunnels, device);
    if mine.is_empty() {
        return;
    }
    // (peer device id, tunnel num, peer is responder)
    let mut peers: Vec<(String, i64, bool)> = Vec::new();
    for (tunnel, side_a) in &mine {
        let peer_ref = if *side_a {
            tunnel.get("deviceB")
        } else {
            tunnel.get("deviceA")
        };
        let Some(peer_id) = ref_id(peer_ref) else {
            continue;
        };
        let num = tunnel.get("num").and_then(Value::as_i64).unwrap_or(0);
        // The peer is the responder when this device
        // is deviceA (the initiator side).
        peers.push((peer_id, num, *side_a));
    }
    peers.sort_by_key(|(_, _, peer_responder)| !peer_responder);
    for (peer_id, num, peer_responder) in &peers {
        if let Ok(Some(peer)) = state.store.get_device(peer_id).await {
            send_modify_tunnel(state, &peer, *num, *peer_responder).await;
        }
    }
    // Finally the device itself, per tunnel, so its
    // local key/certificate reload and initiation
    // resume after the peers trust the new pair.
    for (tunnel, side_a) in &mine {
        let num = tunnel.get("num").and_then(Value::as_i64).unwrap_or(0);
        send_modify_tunnel(state, device, num, !side_a).await;
    }
}

/// The apply-time trigger: when `device` holds IKEv2
/// tunnels, ensure its own and each peer's
/// certificate is provisioned and outside the
/// rotation window — requesting generation from
/// connected devices, queueing it for offline ones.
/// A device (or peer) with no usable certificate and
/// no channel fails the apply by name instead of
/// generating a tunnel that cannot authenticate; a
/// usable certificate inside the rotation window
/// proceeds while rotation queues. Answers the
/// freshest device document.
pub async fn ensure_certificates(
    state: &AppState,
    device: &DeviceRecord,
) -> Result<DeviceRecord, String> {
    let tunnels = state
        .store
        .list_docs("tunnels", &device.org_id, "")
        .await
        .map_err(|err| format!("apply: list tunnels for IKEv2 certificates: {err}"))?;
    let mine = ikev2_tunnels_for(&tunnels, device);
    if mine.is_empty() {
        return Ok(device.clone());
    }
    let mut involved: Vec<String> = vec![device.id.clone()];
    for (tunnel, side_a) in &mine {
        let peer_ref = if *side_a {
            tunnel.get("deviceB")
        } else {
            tunnel.get("deviceA")
        };
        if let Some(peer_id) = ref_id(peer_ref) {
            if !involved.contains(&peer_id) {
                involved.push(peer_id);
            }
        }
    }
    let now = now_unix();
    for id in &involved {
        let Some(current) = state
            .store
            .get_device(id)
            .await
            .map_err(|err| err.to_string())?
        else {
            continue;
        };
        if !needs_renewal(&current.payload, now) {
            continue;
        }
        let machine_id = current
            .payload
            .get("machineId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !machine_id.is_empty() && state.channels.is_connected(&machine_id) {
            request_certificate(state, &current).await?;
        } else {
            queue_generation(state, &current).await;
            if !has_usable_certificate(&current.payload, now) {
                return Err(format!(
                    "apply: IKEv2 certificate for device {id} is not provisioned and the device is offline; a get-device-certificate job is queued for its next connection"
                ));
            }
        }
    }
    state
        .store
        .get_device(&device.id)
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("device {} vanished", device.id))
}

/// One rotation sweep over every device: those with
/// IKEv2 tunnels whose certificate is missing or
/// inside the rotation window get generation
/// requested (connected) or queued (offline).
/// Best-effort: failures are logged, the next sweep
/// retries.
pub async fn rotation_sweep(state: &AppState) {
    let devices = match state.store.list_all_devices().await {
        Ok(devices) => devices,
        Err(err) => {
            eprintln!("[ikev2-cert] rotation sweep list devices: {err}");
            return;
        }
    };
    let now = now_unix();
    for device in &devices {
        if !needs_renewal(&device.payload, now) {
            continue;
        }
        let tunnels = match state.store.list_docs("tunnels", &device.org_id, "").await {
            Ok(tunnels) => tunnels,
            Err(_) => continue,
        };
        if ikev2_tunnels_for(&tunnels, device).is_empty() {
            continue;
        }
        let machine_id = device
            .payload
            .get("machineId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !machine_id.is_empty() && state.channels.is_connected(&machine_id) {
            if let Err(err) = request_certificate(state, device).await {
                eprintln!("[ikev2-cert] rotation for {}: {err}", device.id);
                set_job_queued(state, &device.id, false).await;
            }
        } else {
            queue_generation(state, device).await;
        }
    }
}

/// Spawns the periodic rotation check: one sweep at
/// startup, then hourly (the rotation window is 30
/// days; hourly is ample and matches the catalogue
/// poller's cadence).
pub fn spawn_rotation_poller(state: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            rotation_sweep(&state).await;
            tokio::time::sleep(Duration::from_secs(3_600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, machine: &str, ikev2: Value) -> DeviceRecord {
        DeviceRecord {
            id: id.into(),
            org_id: "org1".into(),
            name: id.into(),
            payload: json!({ "machineId": machine, "IKEv2": ikev2 }),
        }
    }

    #[test]
    fn expire_time_accepts_producer_forms() {
        assert_eq!(
            parse_expire_time(&json!(1_829_368_800u64)),
            Some(1_829_368_800)
        );
        assert_eq!(
            parse_expire_time(&json!(1_829_368_800_000u64)),
            Some(1_829_368_800)
        );
        assert_eq!(parse_expire_time(&json!("1829368800")), Some(1_829_368_800));
        assert_eq!(
            parse_expire_time(&json!("2027-12-21T06:00:00.000Z")),
            Some(1_829_368_800)
        );
        assert_eq!(parse_expire_time(&json!("soon")), None);
        assert_eq!(parse_expire_time(&json!(null)), None);
    }

    #[test]
    fn renewal_window_is_thirty_days() {
        let now = 1_800_000_000;
        let payload = |expire: u64| {
            json!({ "IKEv2": {
                "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n",
                "expireTime": expire,
            }})
        };
        assert!(!needs_renewal(&payload(now + 31 * 86_400), now));
        assert!(needs_renewal(&payload(now + 30 * 86_400), now));
        assert!(needs_renewal(&payload(now - 1), now));
        assert!(needs_renewal(&json!({}), now));
        assert!(has_usable_certificate(&payload(now + 86_400), now));
        assert!(!has_usable_certificate(&payload(now - 1), now));
    }

    #[test]
    fn generation_task_is_the_original_shape() {
        let task = generation_task();
        assert_eq!(task["entity"], "agent");
        assert_eq!(task["message"], "get-device-certificate");
        assert_eq!(task["params"]["days"], 360);
        assert_eq!(task["params"]["type"], "ikev2");
        assert_eq!(task["params"]["new"], true);
    }

    #[test]
    fn agent_reply_validation_and_redaction() {
        let now = 1_800_000_000;
        let good = json!({ "ok": 1, "message": {
            "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n",
            "expireTime": now + 360 * 86_400,
        }});
        let (cert, expire) = parse_agent_reply(&good, now).unwrap();
        assert!(cert.contains("BEGIN CERTIFICATE"));
        assert_eq!(expire, now + 360 * 86_400);
        // Private-key material anywhere in the reply
        // is refused, and the error does not echo it.
        let leaked = json!({ "ok": 1, "message": {
            "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n",
            "expireTime": now + 86_400,
            "key": "-----BEGIN PRIVATE KEY-----\nSECRET\n-----END PRIVATE KEY-----",
        }});
        let err = parse_agent_reply(&leaked, now).unwrap_err();
        assert!(err.contains("private-key"), "{err}");
        assert!(!err.contains("SECRET"), "{err}");
        // Refusals and expired replies fail by name.
        let refused = json!({ "ok": 0, "message": "openssl missing" });
        assert_eq!(
            parse_agent_reply(&refused, now).unwrap_err(),
            "openssl missing"
        );
        let expired = json!({ "ok": 1, "message": {
            "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n",
            "expireTime": now - 1,
        }});
        assert!(parse_agent_reply(&expired, now)
            .unwrap_err()
            .contains("already-expired"));
    }

    #[test]
    fn ikev2_tunnels_for_matches_sides_and_skips_peers() {
        let me = device("dev-a", "machine-a", json!({}));
        let doc = |id: &str, payload: Value| DocRecord {
            collection: "tunnels".into(),
            id: id.into(),
            org_id: "org1".into(),
            account_id: String::new(),
            payload,
        };
        let tunnels = vec![
            doc(
                "t1",
                json!({ "num": 1, "isActive": true, "encryptionMethod": "ikev2",
                        "deviceA": "dev-a", "deviceB": "dev-b" }),
            ),
            doc(
                "t2",
                json!({ "num": 2, "isActive": true, "encryptionMethod": "ikev2",
                        "deviceA": "dev-b", "deviceB": "machine-a" }),
            ),
            doc(
                "t3",
                json!({ "num": 3, "isActive": true, "encryptionMethod": "ikev2",
                        "peer": "peer-1", "deviceA": "dev-a" }),
            ),
            doc(
                "t4",
                json!({ "num": 4, "isActive": false, "encryptionMethod": "ikev2",
                        "deviceA": "dev-a", "deviceB": "dev-b" }),
            ),
            doc(
                "t5",
                json!({ "num": 5, "isActive": true, "encryptionMethod": "psk",
                        "deviceA": "dev-a", "deviceB": "dev-b" }),
            ),
        ];
        let mine = ikev2_tunnels_for(&tunnels, &me);
        assert_eq!(mine.len(), 2);
        assert!(mine[0].1);
        assert!(!mine[1].1);
    }
}
