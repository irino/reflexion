// SPDX-License-Identifier: Apache-2.0
//! Tunnel creation (Phase 6 finding F8): the fork has no
//! `POST /api/tunnels`; tunnels are created through
//! `POST /api/devices/apply` with `method: "tunnels"` and a
//! `meta` object (`deviceLogic/tunnels.js`
//! `applyTunnelAdd` in the aikonlee fork), which constructs
//! tunnel documents from the selected devices' WAN
//! interfaces and path labels, then queues add-tunnel jobs.
//! Reflexion previously implemented only the `sync` apply
//! method, so no management-workflow path could create the
//! tunnel documents `crate::syncgen` generates from.
//!
//! This module implements the fork's creation shape:
//! `devices` selects devices (an object keyed by device id,
//! `{"ids": [...]}`, or an array), and `meta` carries
//! `tunnelType` (`"peer"` or absent for site-to-site),
//! `peers`, `pathLabels`, `advancedOptions`, `topology`
//! (`fullMesh` / `hubAndSpoke`) and `hub`. Site-to-site
//! encryption comes from the organization's
//! `encryptionMethod`; peer tunnels are IKEv2 in the fork.
//! Two documented extensions, needed for plain-peer lab
//! legs the fork cannot express: `meta.encryptionMethod`
//! overrides the per-tunnel method (`none` / `psk` /
//! `ikev2`), and `advancedOptions.routing: "static"` is
//! accepted (syncgen already generates it). Created
//! tunnels are applied to every involved device through
//! the normal full-sync apply core, and the answer is the
//! fork's `{ids, status, message}` plus the created tunnel
//! document ids under `tunnels`.

use crate::app::{api_error, internal_error, AppState};
use crate::auth;
use crate::resources::{default_org, visible_device};
use crate::store::{DeviceRecord, DocRecord, UserRecord};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::collections::HashSet;

type ApiResult<T> = Result<T, (StatusCode, Json<Value>)>;

fn bad(message: &str) -> (StatusCode, Json<Value>) {
    api_error(StatusCode::BAD_REQUEST, message)
}

fn str_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text.clone()),
                    other => other
                        .get("_id")
                        .or_else(|| other.get("id"))
                        .or_else(|| other.get("name"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Device ids from the fork's `devices` selection shapes.
pub(crate) fn selected_device_ids(body: &Value) -> Vec<String> {
    match body.get("devices") {
        Some(Value::Object(devices)) => match devices.get("ids") {
            Some(ids) => str_list(Some(ids)),
            // The fork's frontend sends an object keyed by
            // device id.
            None => devices.keys().cloned().collect(),
        },
        Some(Value::Array(_)) => str_list(body.get("devices")),
        _ => Vec::new(),
    }
}

fn iface_labels(iface: &Value) -> Vec<String> {
    str_list(iface.get("pathlabels").or_else(|| iface.get("pathLabels")))
}

fn iface_ref(iface: &Value) -> Option<String> {
    ["_id", "id", "devId", "name"]
        .iter()
        .find_map(|key| iface.get(key).and_then(Value::as_str).map(str::to_string))
}

/// Assigned WAN interfaces with an IPv4 address — the
/// fork's `getInterfacesWithPathLabels` eligibility, with
/// the type inference syncgen applies (gateway implies
/// WAN when the type is empty).
fn wan_interfaces(device: &DeviceRecord) -> Vec<Value> {
    device
        .payload
        .get("interfaces")
        .and_then(Value::as_array)
        .map(|ifaces| {
            ifaces
                .iter()
                .filter(|iface| {
                    let assigned = iface.get("isAssigned").and_then(Value::as_bool) == Some(true);
                    let kind = iface.get("type").and_then(Value::as_str).unwrap_or("");
                    let is_wan = kind == "WAN"
                        || (kind.is_empty()
                            && (iface.get("gateway").is_some()
                                || iface
                                    .get("gateway6")
                                    .and_then(Value::as_str)
                                    .is_some_and(|g| !g.is_empty())));
                    let has_ipv4 = iface.get("IPv4").and_then(Value::as_str).is_some()
                        || iface.get("addr").and_then(Value::as_str).is_some();
                    assigned && is_wan && has_ipv4
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Labels a tunnel may be created for between two label
/// sets, following the fork: no labels specified means
/// only label-less interfaces pair up (one `None` tunnel);
/// otherwise the common labels, restricted to the
/// specified set unless it contains `FFFFFF` (all labels).
fn pairing_labels(
    specified: &[String],
    labels_a: &[String],
    labels_b: Option<&[String]>,
) -> Vec<Option<String>> {
    if specified.is_empty() {
        let b_empty = labels_b.map(|labels| labels.is_empty()).unwrap_or(true);
        return if labels_a.is_empty() && b_empty {
            vec![None]
        } else {
            Vec::new()
        };
    }
    let all = specified.iter().any(|label| label == "FFFFFF");
    labels_a
        .iter()
        .filter(|label| {
            (all || specified.contains(label))
                && labels_b
                    .map(|labels| labels.contains(label))
                    .unwrap_or(true)
        })
        .map(|label| Some(label.clone()))
        .collect()
}

fn validate_advanced(meta: &Value) -> ApiResult<Value> {
    let mut adv = meta
        .get("advancedOptions")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !adv.is_object() {
        return Err(bad("advancedOptions must be an object"));
    }
    if let Some(mtu) = adv.get("mtu") {
        let value = mtu
            .as_i64()
            .or_else(|| mtu.as_str().and_then(|text| text.parse().ok()));
        match value {
            Some(value) if (500..=1500).contains(&value) => {}
            _ => return Err(bad("MTU value must be between 500 and 1500")),
        }
    }
    if let Some(clamp) = adv.get("mssClamp").and_then(Value::as_str) {
        if clamp != "yes" && clamp != "no" && !clamp.is_empty() {
            return Err(bad("MSS Clamping must be \"yes\" or \"no\""));
        }
    }
    if let Some(cost) = adv.get("ospfCost") {
        let value = cost
            .as_i64()
            .or_else(|| cost.as_str().and_then(|text| text.parse().ok()));
        match value {
            Some(value) if value > 0 => {}
            _ => return Err(bad("OSPF cost must be a positive numeric value or empty")),
        }
    }
    if let Some(routing) = adv.get("routing").and_then(Value::as_str) {
        if routing != "ospf" && routing != "bgp" && routing != "static" {
            return Err(bad("routing must be \"ospf\", \"bgp\" or \"static\""));
        }
    }
    if adv.get("routing").is_none() {
        adv["routing"] = json!("ospf");
    }
    Ok(adv)
}

/// `POST /api/devices/apply` with `method: "tunnels"`.
pub(crate) async fn create_tunnels(
    state: &AppState,
    user: &UserRecord,
    body: &Value,
) -> ApiResult<Response> {
    let org_id = default_org(user).ok_or_else(|| {
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Organization not selected",
        )
    })?;
    let meta = body.get("meta").cloned().unwrap_or_else(|| json!({}));
    let is_peer = meta.get("tunnelType").and_then(Value::as_str) == Some("peer");
    let peer_ids = str_list(meta.get("peers"));
    if is_peer && peer_ids.is_empty() {
        return Err(bad("Peers identifiers were not specified"));
    }
    let topology = meta
        .get("topology")
        .and_then(Value::as_str)
        .unwrap_or("fullMesh");
    if topology != "hubAndSpoke" && topology != "fullMesh" {
        return Err(bad("Unknown topology when creating tunnels"));
    }
    let advanced = validate_advanced(&meta)?;
    let specified_labels = str_list(meta.get("pathLabels"));
    let encryption_override = meta.get("encryptionMethod").and_then(Value::as_str);
    if let Some(method) = encryption_override {
        if method != "none" && method != "psk" && method != "ikev2" {
            return Err(bad("Not supported key exchange method"));
        }
    }

    let ids = selected_device_ids(body);
    let mut devices = Vec::new();
    for id in &ids {
        let device = visible_device(state, user, id).await?;
        if device.org_id != org_id {
            return Err(bad("Device is not in the selected organization"));
        }
        devices.push(device);
    }
    if devices.is_empty() {
        return Err(bad("No devices were selected to create tunnels"));
    }
    if !is_peer && devices.len() < 2 {
        return Err(bad("At least 2 devices must be selected to create tunnels"));
    }
    let hub = meta.get("hub").and_then(Value::as_str).unwrap_or("");
    if topology == "hubAndSpoke" && !is_peer {
        if hub.is_empty() {
            return Err(bad("Hub must be specified for hub and spoke topology"));
        }
        if devices.iter().all(|device| device.id != hub) {
            return Err(bad("Hub device not found"));
        }
    }

    let org = state
        .store
        .get_organization(&org_id)
        .await
        .map_err(internal_error)?;
    let org_encryption = org
        .as_ref()
        .and_then(|org| org.payload.get("encryptionMethod"))
        .and_then(Value::as_str)
        .unwrap_or("psk")
        .to_string();
    if org_encryption != "none" && org_encryption != "psk" && org_encryption != "ikev2" {
        return Err(bad("Not supported key exchange method"));
    }
    let encryption = encryption_override.map(str::to_string).unwrap_or_else(|| {
        if is_peer {
            "ikev2".to_string()
        } else {
            org_encryption.clone()
        }
    });

    let existing = state
        .store
        .list_docs("tunnels", &org_id, &user.account_id)
        .await
        .map_err(internal_error)?;
    let mut next_num = existing
        .iter()
        .filter_map(|doc| doc.payload.get("num").and_then(Value::as_i64))
        .max()
        .unwrap_or(0)
        + 1;
    // Existing active pairings, for the fork's dedupe.
    let mut existing_keys: HashSet<String> = HashSet::new();
    for doc in &existing {
        let p = &doc.payload;
        if p.get("isActive").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let label = p.get("pathlabel").and_then(Value::as_str).unwrap_or("");
        if let Some(peer) = p.get("peer").and_then(Value::as_str) {
            let device_a = p.get("deviceA").and_then(Value::as_str).unwrap_or("");
            existing_keys.insert(format!("peer:{device_a}:{peer}:{label}"));
        } else {
            let a = p.get("interfaceA").and_then(Value::as_str).unwrap_or("");
            let b = p.get("interfaceB").and_then(Value::as_str).unwrap_or("");
            existing_keys.insert(format!("if:{a}:{b}:{label}"));
            existing_keys.insert(format!("if:{b}:{a}:{label}"));
        }
    }

    // (deviceA, interfaceA, deviceB, interfaceB, peer, label)
    type Pairing = (
        DeviceRecord,
        Value,
        Option<DeviceRecord>,
        Option<Value>,
        Option<String>,
        Option<String>,
    );
    let mut pairings: Vec<Pairing> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    let note = |reasons: &mut Vec<String>, text: &str| {
        if reasons.iter().all(|reason| reason != text) {
            reasons.push(text.to_string());
        }
    };

    if is_peer {
        for peer_id in &peer_ids {
            let peer = state
                .store
                .get_doc("peers", peer_id)
                .await
                .map_err(internal_error)?;
            match peer {
                Some(doc) if doc.org_id == org_id => {}
                _ => return Err(bad("Peer not found in the selected organization")),
            }
        }
        for device in &devices {
            let ifaces = wan_interfaces(device);
            if ifaces.is_empty() {
                note(&mut reasons, "Some devices have no valid WAN interfaces.");
                continue;
            }
            for iface in &ifaces {
                for label in pairing_labels(&specified_labels, &iface_labels(iface), None) {
                    for peer_id in &peer_ids {
                        let key = format!(
                            "peer:{}:{}:{}",
                            device.id,
                            peer_id,
                            label.as_deref().unwrap_or("")
                        );
                        if existing_keys.contains(&key) {
                            note(&mut reasons, "Some tunnels exist already.");
                            continue;
                        }
                        existing_keys.insert(key);
                        pairings.push((
                            device.clone(),
                            iface.clone(),
                            None,
                            None,
                            Some(peer_id.clone()),
                            label.clone(),
                        ));
                    }
                }
            }
        }
    } else {
        let pairs: Vec<(usize, usize)> = if topology == "hubAndSpoke" {
            let hub_idx = devices.iter().position(|device| device.id == hub).unwrap();
            (0..devices.len())
                .filter(|idx| *idx != hub_idx)
                .map(|idx| (hub_idx, idx))
                .collect()
        } else {
            let mut pairs = Vec::new();
            for a in 0..devices.len() {
                for b in (a + 1)..devices.len() {
                    pairs.push((a, b));
                }
            }
            pairs
        };
        for (idx_a, idx_b) in pairs {
            let device_a = &devices[idx_a];
            let device_b = &devices[idx_b];
            let ifaces_a = wan_interfaces(device_a);
            let ifaces_b = wan_interfaces(device_b);
            if ifaces_a.is_empty() || ifaces_b.is_empty() {
                note(&mut reasons, "Some devices have no valid WAN interfaces.");
                continue;
            }
            for iface_a in &ifaces_a {
                for iface_b in &ifaces_b {
                    let labels = pairing_labels(
                        &specified_labels,
                        &iface_labels(iface_a),
                        Some(&iface_labels(iface_b)),
                    );
                    if labels.is_empty() && specified_labels.is_empty() {
                        note(
                            &mut reasons,
                            "No Path Labels specified but some devices have \
                             interfaces with Path Labels.",
                        );
                    }
                    for label in labels {
                        let key = format!(
                            "if:{}:{}:{}",
                            iface_ref(iface_a).unwrap_or_default(),
                            iface_ref(iface_b).unwrap_or_default(),
                            label.as_deref().unwrap_or("")
                        );
                        if existing_keys.contains(&key) {
                            note(&mut reasons, "Some tunnels exist already.");
                            continue;
                        }
                        existing_keys.insert(key);
                        pairings.push((
                            device_a.clone(),
                            iface_a.clone(),
                            Some(device_b.clone()),
                            Some(iface_b.clone()),
                            None,
                            label,
                        ));
                    }
                }
            }
        }
    }

    let mut created_ids = Vec::new();
    let mut involved: Vec<DeviceRecord> = Vec::new();
    for (device_a, iface_a, device_b, iface_b, peer, label) in pairings {
        let mut payload = json!({
            "num": next_num,
            "isActive": true,
            "isPending": false,
            "encryptionMethod": encryption,
            "deviceA": device_a.id,
            "interfaceA": iface_ref(&iface_a),
            "deviceAconf": false,
            "deviceBconf": false,
            "advancedOptions": advanced,
        });
        next_num += 1;
        if let Some(device_b) = &device_b {
            payload["deviceB"] = json!(device_b.id);
        }
        if let Some(iface_b) = &iface_b {
            payload["interfaceB"] = json!(iface_ref(iface_b));
        }
        if let Some(peer) = &peer {
            payload["peer"] = json!(peer);
        }
        if let Some(label) = &label {
            payload["pathlabel"] = json!(label);
        }
        if let Some(notifications) = meta.get("notificationsSettings") {
            payload["notificationsSettings"] = notifications.clone();
        }
        let doc = DocRecord {
            id: auth::new_id(),
            collection: "tunnels".to_string(),
            org_id: org_id.clone(),
            account_id: user.account_id.clone(),
            payload,
        };
        state.store.insert_doc(&doc).await.map_err(internal_error)?;
        created_ids.push(doc.id);
        for device in std::iter::once(device_a).chain(device_b) {
            if involved.iter().all(|seen| seen.id != device.id) {
                involved.push(device);
            }
        }
    }

    // Apply every involved device through the normal
    // full-sync core (the fork queues add-tunnel jobs; the
    // generated set now includes the new tunnels).
    let mut job_ids = Vec::new();
    let mut failures = 0usize;
    for device in involved {
        match crate::resources::apply_device_core(state, user, device).await {
            Ok((job_id, _)) => job_ids.push(job_id),
            Err((_, Json(error))) => {
                failures += 1;
                if let Some(message) = error.get("error").and_then(Value::as_str) {
                    note(&mut reasons, message);
                }
            }
        }
    }

    let kind = if is_peer { "peer " } else { "" };
    let mut message = if created_ids.is_empty() {
        format!("No {kind}tunnel creation jobs added.")
    } else {
        format!("{} {kind}tunnel creation jobs added.", created_ids.len())
    };
    if !reasons.is_empty() {
        message = format!("{message} {}", reasons.join(" "));
    }
    let status = if failures > 0 {
        "partially completed"
    } else {
        "completed"
    };
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "ids": job_ids,
            "status": status,
            "message": message,
            "errorCodes": [],
            "tunnels": created_ids,
        })),
    )
        .into_response())
}
