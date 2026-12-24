// SPDX-License-Identifier: Apache-2.0
//! Generic document resources (Phase 3 completion): the
//! golden master's long tail of organization- and
//! account-scoped document collections — path labels, peers,
//! link monitors, VRRP groups, the policy families,
//! notifications and their configuration, access tokens,
//! invoices, jobs, tunnels, the app store and application
//! identifications — backed by the store's generic documents
//! table.
//!
//! Conventions follow the shapes measured on the fork: list
//! answers are arrays of the caller's scope, a create answers
//! 201 with the stored document, documents carry `_id` (and
//! `org` for organization-scoped ones), updates merge the
//! request body's fields into the stored document, and a
//! delete answers 200 with an empty body.
//!
//! Remaining deliberate approximations, recorded in
//! PLAN.md: jobs are the records this backend persists for
//! its own apply operations (its job queue is in-memory),
//! and runtime device sub-resources that the fork proxies
//! to the device answer through the Phase 4 channel only
//! where a direct mapping exists. (The policy `/meta`
//! views, the members options, the VRRP status view, the
//! logs filter's application resolution, the LTE reset's
//! job queueing and the mailer's well-known-service
//! shorthand — the Phase 3 approximations closed by
//! BE-04 — are implemented in their handlers below and in
//! [`crate::mail`].)

use crate::app::{api_error, internal_error, AppState};
use crate::auth;
use crate::resources::{broker_entry, current_user, default_org};
use crate::store::{DocRecord, UserRecord};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

type ApiResult<T> = Result<T, (StatusCode, Json<Value>)>;

/// Which scope a collection belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    /// Documents of the caller's default organization.
    Org,
    /// Documents of the caller's account.
    Account,
}

/// Renders a stored document with its `_id` (and `org`).
fn doc_json(doc: &DocRecord) -> Value {
    let mut out = doc.payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("_id".to_string(), json!(doc.id));
        if !doc.org_id.is_empty() {
            obj.insert("org".to_string(), json!(doc.org_id));
        }
    }
    out
}

/// Resolves the caller and the scope key for a collection.
async fn scoped(
    state: &AppState,
    headers: &HeaderMap,
    scope: Scope,
) -> ApiResult<(UserRecord, String, String)> {
    let user = current_user(state, headers).await?;
    match scope {
        Scope::Org => {
            let org_id = default_org(&user).ok_or_else(|| {
                api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Organization not selected",
                )
            })?;
            Ok((user.clone(), org_id, user.account_id.clone()))
        }
        Scope::Account => {
            let account_id = user.account_id.clone();
            Ok((user, String::new(), account_id))
        }
    }
}

/// Lists one collection in the caller's scope.
async fn list_coll(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
) -> ApiResult<Response> {
    let user = current_user(state, headers).await?;
    // Reads aggregate over the caller's organizations when
    // none is selected (see resources::read_org_ids); the
    // account scope reads as before.
    let org_ids = match scope {
        Scope::Org => crate::resources::read_org_ids(state, &user).await,
        Scope::Account => vec![String::new()],
    };
    let mut docs = Vec::new();
    for org_id in &org_ids {
        docs.extend(
            state
                .store
                .list_docs(collection, org_id, &user.account_id)
                .await
                .map_err(internal_error)?,
        );
    }
    let out: Vec<Value> = docs.iter().map(doc_json).collect();
    Ok(Json(json!(out)).into_response())
}

/// Creates a document in one collection; answers 201.
async fn create_coll(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
    mut body: Value,
) -> ApiResult<Response> {
    let (_user, org_id, account_id) = scoped(state, headers, scope).await?;
    if !body.is_object() {
        body = json!({ "value": body });
    }
    let doc = DocRecord {
        id: auth::new_id(),
        collection: collection.to_string(),
        org_id,
        account_id,
        payload: body,
    };
    state.store.insert_doc(&doc).await.map_err(internal_error)?;
    Ok((StatusCode::CREATED, Json(doc_json(&doc))).into_response())
}

/// Loads one document of a collection, checking the scope.
async fn load_coll(
    state: &AppState,
    user: &UserRecord,
    collection: &str,
    scope: Scope,
    id: &str,
) -> ApiResult<DocRecord> {
    let doc = state
        .store
        .get_doc(collection, id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Document not found"))?;
    let visible = match scope {
        Scope::Org => {
            default_org(user)
                .map(|org| org == doc.org_id)
                .unwrap_or(false)
                && doc.account_id == user.account_id
        }
        Scope::Account => doc.account_id == user.account_id,
    };
    if !visible {
        return Err(api_error(StatusCode::NOT_FOUND, "Document not found"));
    }
    Ok(doc)
}

/// Answers one document of a collection.
async fn get_coll(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
    id: &str,
) -> ApiResult<Response> {
    let user = current_user(state, headers).await?;
    let doc = load_coll(state, &user, collection, scope, id).await?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// Merges the body's fields into one document; answers it.
async fn update_coll(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
    id: &str,
    body: Value,
) -> ApiResult<Response> {
    let user = current_user(state, headers).await?;
    let mut doc = load_coll(state, &user, collection, scope, id).await?;
    merge(&mut doc.payload, &body);
    state
        .store
        .replace_doc(&doc)
        .await
        .map_err(internal_error)?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// Deletes one document; answers 200 with an empty body.
/// Referenced documents of the guarded collections are
/// refused first (finding F54, see `guard_delete`).
async fn delete_coll(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
    id: &str,
) -> ApiResult<Response> {
    let user = current_user(state, headers).await?;
    let doc = load_coll(state, &user, collection, scope, id).await?;
    guard_delete(state, collection, &doc).await?;
    state
        .store
        .delete_doc(collection, &doc.id)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::OK.into_response())
}

// ----------------------------------------------------------------
// Deletion reference guards (finding F54)
//
// The generic delete used to remove any document, so
// deleting a path label that interfaces, tunnels or ML
// policies still named left a dangling reference behind
// and every later apply failed with
// `pathlabel <id> not found` until the stored
// configuration was repaired by hand. The original
// flexiWAN refuses such a deletion (and a path label
// type change) while the label is in use, answering 400
// `Path label is used by N devices, N tunnels, N
// policies` with zero terms omitted; that wording and
// status are kept here. The same-shape audit in this
// patch guards the sibling collections whose deletion
// would dangle the same way: peers named by active
// tunnels, link monitors named by interfaces, the
// ML/firewall/QoS policies installed in a device's
// policy slot (QoS also via interface `qosPolicy`),
// application identifications named by policy
// `trafficId`/`appId` references, and devices named by
// active tunnels. Where the original answers 500 for a
// refused deletion, reflexion deliberately answers 400
// uniformly: the request is well-formed but conflicts
// with stored state, and a 500 reads as a server fault.
// A successful delete still answers 200 with an empty
// body (the contract the clients already use).
//
// Operational consequence: cleanup order now matters.
// References must be removed first (unassign the label
// from interfaces, delete or deactivate the tunnels,
// uninstall the policy, drop the ML rule), and only
// then does the delete succeed; a bulk teardown that
// deletes labels or policies before the devices and
// tunnels naming them will be refused part-way.
//
// All counts are organization-scoped: only devices and
// documents of the deleted document's organization are
// consulted, so another organization's references never
// block (or leak into) the answer.
// ----------------------------------------------------------------

/// Every string a stored reference can carry: a bare
/// string, a populated object (`_id` / `id` / `name` /
/// `label`, the label value itself possibly a nested
/// reference), or an array of either. Empty strings
/// carry no reference and are dropped.
fn ref_strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) if !text.is_empty() => vec![text.clone()],
        Value::Array(items) => items.iter().flat_map(ref_strings).collect(),
        Value::Object(_) => {
            let mut out = Vec::new();
            for key in ["_id", "id", "name"] {
                if let Some(text) = value.get(key).and_then(Value::as_str) {
                    if !text.is_empty() {
                        out.push(text.to_string());
                    }
                }
            }
            if let Some(label) = value.get("label") {
                out.extend(ref_strings(label));
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Whether a stored reference names any of `needles`.
fn ref_matches(value: Option<&Value>, needles: &[&str]) -> bool {
    value
        .map(ref_strings)
        .unwrap_or_default()
        .iter()
        .any(|text| needles.contains(&text.as_str()))
}

/// A stored boolean in any producer form (JSON bool, the
/// string spellings, 1/0), as in syncgen.
fn stored_bool(value: &Value, key: &str) -> Option<bool> {
    match value.get(key)? {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        },
        Value::Number(number) => match number.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// An active tunnel: `isActive` and not pending (the
/// syncgen definition of a tunnel that generates).
fn tunnel_active(tunnel: &Value) -> bool {
    stored_bool(tunnel, "isActive") == Some(true) && stored_bool(tunnel, "isPending") != Some(true)
}

/// The interfaces of a stored device payload.
fn device_interfaces(device: &Value) -> &[Value] {
    device
        .get("interfaces")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Whether one interface names a path label (by id or by
/// name: interfaces carry ids, but stored shapes also
/// carry names). The reference list lives under
/// `pathlabels` / `pathLabels`, the legacy `labels`
/// key, or a flat `label`; each entry is a bare string
/// or an object (`_id` / `id` / `name` / `{label}`).
fn interface_names_label(interface: &Value, id: &str, name: &str) -> bool {
    ["pathlabels", "pathLabels", "labels", "label"]
        .iter()
        .any(|key| ref_matches(interface.get(key), &[id, name]))
}

/// Whether one ML policy names a path label in a rule's
/// `action.links[].pathlabels` (legacy `labels` too).
/// Links carry label names; ids are matched as well so
/// either stored form guards.
fn mlpolicy_names_label(policy: &Value, id: &str, name: &str) -> bool {
    let rules = policy
        .get("rules")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    rules.iter().any(|rule| {
        let links = rule
            .get("action")
            .and_then(|action| action.get("links"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        links.iter().any(|link| {
            ["pathlabels", "pathLabels", "labels", "label"]
                .iter()
                .any(|key| ref_matches(link.get(key), &[id, name]))
        })
    })
}

/// Path label usage as `(devices, tunnels, policies)`:
/// devices with an interface naming the label, active
/// tunnels naming it, ML policies naming it in a rule.
fn pathlabel_usage(
    id: &str,
    name: &str,
    devices: &[Value],
    tunnels: &[Value],
    mlpolicies: &[Value],
) -> (usize, usize, usize) {
    let devices = devices
        .iter()
        .filter(|device| {
            device_interfaces(device)
                .iter()
                .any(|interface| interface_names_label(interface, id, name))
        })
        .count();
    let tunnels = tunnels
        .iter()
        .filter(|tunnel| tunnel_active(tunnel) && ref_matches(tunnel.get("pathlabel"), &[id, name]))
        .count();
    let policies = mlpolicies
        .iter()
        .filter(|policy| mlpolicy_names_label(policy, id, name))
        .count();
    (devices, tunnels, policies)
}

/// The original's refusal wording, zero terms omitted;
/// `None` when the label is unused.
fn pathlabel_used_message(usage: (usize, usize, usize)) -> Option<String> {
    let mut terms = Vec::new();
    for (count, noun) in [
        (usage.0, "devices"),
        (usage.1, "tunnels"),
        (usage.2, "policies"),
    ] {
        if count > 0 {
            terms.push(format!("{count} {noun}"));
        }
    }
    if terms.is_empty() {
        None
    } else {
        Some(format!("Path label is used by {}", terms.join(", ")))
    }
}

/// Active tunnels naming a peer.
fn peer_usage(id: &str, tunnels: &[Value]) -> usize {
    tunnels
        .iter()
        .filter(|tunnel| tunnel_active(tunnel) && ref_matches(tunnel.get("peer"), &[id]))
        .count()
}

/// Devices with an interface naming a link monitor
/// (`interfaces[].monitorInternet`).
fn linkmonitor_usage(id: &str, devices: &[Value]) -> usize {
    devices
        .iter()
        .filter(|device| {
            device_interfaces(device)
                .iter()
                .any(|interface| ref_matches(interface.get("monitorInternet"), &[id]))
        })
        .count()
}

/// Whether a device's policy slot (`policies.<family>`
/// = `{policy, status}`) installs the given policy: the
/// slot names it and the status is an `install*` state
/// (the syncgen generation condition).
fn slot_installs(device: &Value, family: &str, id: &str) -> bool {
    let Some(slot) = device
        .get("policies")
        .and_then(|policies| policies.get(family))
    else {
        return false;
    };
    let installing = slot
        .get("status")
        .and_then(Value::as_str)
        .map(|status| status.starts_with("install"))
        .unwrap_or(false);
    installing && ref_matches(slot.get("policy"), &[id])
}

/// Devices installing a policy of one family in their
/// policy slot.
fn policy_slot_usage(family: &str, id: &str, devices: &[Value]) -> usize {
    devices
        .iter()
        .filter(|device| slot_installs(device, family, id))
        .count()
}

/// Devices using a QoS policy: installed in the `qos`
/// slot, or named by an interface's `qosPolicy` (the
/// form syncgen actually generates from). A device
/// counts once.
fn qospolicy_usage(id: &str, devices: &[Value]) -> usize {
    devices
        .iter()
        .filter(|device| {
            slot_installs(device, "qos", id)
                || device_interfaces(device)
                    .iter()
                    .any(|interface| ref_matches(interface.get("qosPolicy"), &[id]))
        })
        .count()
}

/// Whether a stored document names an application
/// identification anywhere under a `trafficId` / `appId`
/// key (policy classification shapes nest these).
fn names_appidentification(value: &Value, needles: &[&str]) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, entry)| {
            (matches!(key.as_str(), "trafficId" | "appId") && ref_matches(Some(entry), needles))
                || names_appidentification(entry, needles)
        }),
        Value::Array(items) => items
            .iter()
            .any(|item| names_appidentification(item, needles)),
        _ => false,
    }
}

/// Policies (ML / firewall / QoS) naming an application
/// identification by `trafficId` / `appId`. The stored
/// identification's own `id` field is a needle beside
/// the document id: syncgen generates that form.
fn appidentification_usage(id: &str, stored_id: &str, policies: &[Value]) -> usize {
    policies
        .iter()
        .filter(|policy| names_appidentification(policy, &[id, stored_id]))
        .count()
}

/// Active tunnels naming a device as either end
/// (`deviceA` / `deviceB`, by document id or machine
/// id, as syncgen resolves them).
fn device_tunnel_usage(id: &str, machine_id: &str, tunnels: &[Value]) -> usize {
    tunnels
        .iter()
        .filter(|tunnel| {
            tunnel_active(tunnel)
                && ["deviceA", "deviceB"]
                    .iter()
                    .any(|key| ref_matches(tunnel.get(key), &[id, machine_id]))
        })
        .count()
}

/// The payloads of one collection in one organization.
async fn org_payloads(
    state: &AppState,
    collection: &str,
    doc: &DocRecord,
) -> ApiResult<Vec<Value>> {
    Ok(state
        .store
        .list_docs(collection, &doc.org_id, &doc.account_id)
        .await
        .map_err(internal_error)?
        .into_iter()
        .map(|doc| doc.payload)
        .collect())
}

/// The payloads of the devices of one organization.
async fn org_device_payloads(state: &AppState, org_id: &str) -> ApiResult<Vec<Value>> {
    Ok(state
        .store
        .list_devices(org_id)
        .await
        .map_err(internal_error)?
        .into_iter()
        .map(|device| device.payload)
        .collect())
}

/// Refuses deleting a still-referenced document of a
/// guarded collection with 400 (finding F54); every
/// other collection deletes as before.
async fn guard_delete(state: &AppState, collection: &str, doc: &DocRecord) -> ApiResult<()> {
    let refusal = match collection {
        "pathlabels" => {
            let name = doc
                .payload
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let devices = org_device_payloads(state, &doc.org_id).await?;
            let tunnels = org_payloads(state, "tunnels", doc).await?;
            let mlpolicies = org_payloads(state, "mlpolicies", doc).await?;
            pathlabel_used_message(pathlabel_usage(
                &doc.id,
                name,
                &devices,
                &tunnels,
                &mlpolicies,
            ))
        }
        "peers" => {
            let tunnels = org_payloads(state, "tunnels", doc).await?;
            let count = peer_usage(&doc.id, &tunnels);
            (count > 0).then(|| format!("Peer is used by {count} tunnels"))
        }
        "linkmonitors" => {
            let devices = org_device_payloads(state, &doc.org_id).await?;
            let count = linkmonitor_usage(&doc.id, &devices);
            (count > 0).then(|| format!("Link monitor is used by {count} devices"))
        }
        "mlpolicies" => {
            let devices = org_device_payloads(state, &doc.org_id).await?;
            let count = policy_slot_usage("multilink", &doc.id, &devices);
            (count > 0).then(|| format!("Multilink policy is used by {count} devices"))
        }
        "firewallpolicies" => {
            let devices = org_device_payloads(state, &doc.org_id).await?;
            let count = policy_slot_usage("firewall", &doc.id, &devices);
            (count > 0).then(|| format!("Firewall policy is used by {count} devices"))
        }
        "qospolicies" => {
            let devices = org_device_payloads(state, &doc.org_id).await?;
            let count = qospolicy_usage(&doc.id, &devices);
            (count > 0).then(|| format!("QoS policy is used by {count} devices"))
        }
        "appidentifications" => {
            let stored_id = doc
                .payload
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut policies = org_payloads(state, "mlpolicies", doc).await?;
            policies.extend(org_payloads(state, "firewallpolicies", doc).await?);
            policies.extend(org_payloads(state, "qospolicies", doc).await?);
            let count = appidentification_usage(&doc.id, stored_id, &policies);
            (count > 0).then(|| format!("Application identification is used by {count} policies"))
        }
        _ => None,
    };
    match refusal {
        Some(message) => Err(api_error(StatusCode::BAD_REQUEST, &message)),
        None => Ok(()),
    }
}

/// Refuses deleting a device an active tunnel still
/// names (finding F54, the device arm of the same
/// guard); shared by the single and bulk device
/// deletes.
pub(crate) async fn guard_device_delete(
    state: &AppState,
    device: &crate::store::DeviceRecord,
) -> ApiResult<()> {
    let tunnels: Vec<Value> = state
        .store
        .list_docs("tunnels", &device.org_id, "")
        .await
        .map_err(internal_error)?
        .into_iter()
        .map(|doc| doc.payload)
        .collect();
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let count = device_tunnel_usage(&device.id, machine_id, &tunnels);
    if count > 0 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            &format!("Device is used by {count} tunnels"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod delete_guard_tests {
    use super::*;

    #[test]
    fn pathlabel_usage_counts_every_reference_shape() {
        // Interfaces carry ids (bare, populated, legacy
        // `labels`, flat `label`, `{label}`); ML links
        // carry names (and the legacy `labels` key).
        let devices = vec![
            json!({"interfaces": [{"pathlabels": ["label-id"]}]}),
            json!({"interfaces": [{"pathlabels": [{"_id": "label-id"}]}]}),
            json!({"interfaces": [{"labels": [{"name": "voice"}]}]}),
            json!({"interfaces": [{"label": {"label": "voice"}}]}),
            json!({"interfaces": [{"pathlabels": ["other"]}]}),
            json!({"interfaces": []}),
        ];
        let tunnels = vec![
            json!({"isActive": true, "pathlabel": "label-id"}),
            json!({"isActive": true, "pathlabel": {"name": "voice"}}),
            // Inactive and pending tunnels do not guard.
            json!({"isActive": false, "pathlabel": "label-id"}),
            json!({"isActive": true, "isPending": true, "pathlabel": "label-id"}),
        ];
        let mlpolicies = vec![
            json!({"rules": [{"action": {"links": [{"pathlabels": ["voice"]}]}}]}),
            json!({"rules": [{"action": {"links": [{"labels": ["label-id"]}]}}]}),
            json!({"rules": [{"action": {"links": [{"pathlabels": ["other"]}]}}]}),
        ];
        assert_eq!(
            pathlabel_usage("label-id", "voice", &devices, &tunnels, &mlpolicies),
            (4, 2, 2)
        );
        assert_eq!(
            pathlabel_used_message((4, 2, 2)).as_deref(),
            Some("Path label is used by 4 devices, 2 tunnels, 2 policies")
        );
        // Zero terms are omitted (the original wording).
        assert_eq!(
            pathlabel_used_message((0, 1, 0)).as_deref(),
            Some("Path label is used by 1 tunnels")
        );
        assert_eq!(pathlabel_used_message((0, 0, 0)), None);
    }

    #[test]
    fn sibling_usage_counts() {
        let tunnels = vec![
            json!({"isActive": true, "peer": "peer-1", "deviceA": "dev-1"}),
            json!({"isActive": "true", "peer": {"_id": "peer-1"}, "deviceB": "machine-1"}),
            json!({"isActive": false, "peer": "peer-1", "deviceA": "dev-1"}),
        ];
        assert_eq!(peer_usage("peer-1", &tunnels), 2);
        assert_eq!(device_tunnel_usage("dev-1", "machine-1", &tunnels), 2);
        assert_eq!(device_tunnel_usage("dev-2", "", &tunnels), 0);

        let devices = vec![
            json!({
                "interfaces": [{"monitorInternet": "mon-1", "qosPolicy": "qos-1"}],
                "policies": {
                    "multilink": {"policy": "ml-1", "status": "installed"},
                    "firewall": {"policy": "fw-1", "status": "installing"},
                    "qos": {"policy": "qos-1", "status": "installed"},
                },
            }),
            json!({
                "interfaces": [{"monitorInternet": {"_id": "mon-1"}}],
                "policies": {
                    "multilink": {"policy": "ml-1", "status": "deleted"},
                    "qos": {"policy": "qos-2", "status": "installed"},
                },
            }),
            json!({"interfaces": [], "policies": {}}),
        ];
        assert_eq!(linkmonitor_usage("mon-1", &devices), 2);
        // Only install* slots guard; a deleted slot is free.
        assert_eq!(policy_slot_usage("multilink", "ml-1", &devices), 1);
        assert_eq!(policy_slot_usage("firewall", "fw-1", &devices), 1);
        // QoS counts a device once across slot + interface.
        assert_eq!(qospolicy_usage("qos-1", &devices), 1);
        assert_eq!(qospolicy_usage("qos-2", &devices), 1);
    }

    #[test]
    fn appidentification_usage_matches_traffic_and_app_ids() {
        let policies = vec![
            json!({"rules": [{"classification": {"source": {"trafficId": "app-1"}}}]}),
            json!({"rules": [{"classification": {"destination": {"appId": "stored-1"}}}]}),
            json!({"rules": [{"classification": {"source": {"trafficId": "other"}}}]}),
        ];
        assert_eq!(appidentification_usage("app-1", "stored-1", &policies), 2);
        assert_eq!(appidentification_usage("app-2", "", &policies), 0);
    }
}

/// Shallow-merges `body`'s fields into `target`.
fn merge(target: &mut Value, body: &Value) {
    if let (Some(t), Some(b)) = (target.as_object_mut(), body.as_object()) {
        for (key, value) in b {
            if key != "_id" && key != "org" {
                t.insert(key.clone(), value.clone());
            }
        }
    }
}

/// Reads a singleton document (the first of its collection in
/// scope), answering `default` when none is stored.
async fn singleton_get(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
    default: Value,
) -> ApiResult<Response> {
    let (_user, org_id, account_id) = scoped(state, headers, scope).await?;
    let docs = state
        .store
        .list_docs(collection, &org_id, &account_id)
        .await
        .map_err(internal_error)?;
    match docs.into_iter().next() {
        Some(doc) => Ok(Json(doc_json(&doc)).into_response()),
        None => Ok(Json(default).into_response()),
    }
}

/// Replaces a singleton document with the request body.
async fn singleton_put(
    state: &AppState,
    headers: &HeaderMap,
    collection: &str,
    scope: Scope,
    body: Value,
) -> ApiResult<Response> {
    let (_user, org_id, account_id) = scoped(state, headers, scope).await?;
    let docs = state
        .store
        .list_docs(collection, &org_id, &account_id)
        .await
        .map_err(internal_error)?;
    let doc = match docs.into_iter().next() {
        Some(mut doc) => {
            doc.payload = body;
            state
                .store
                .replace_doc(&doc)
                .await
                .map_err(internal_error)?;
            doc
        }
        None => {
            let doc = DocRecord {
                id: auth::new_id(),
                collection: collection.to_string(),
                org_id,
                account_id,
                payload: body,
            };
            state.store.insert_doc(&doc).await.map_err(internal_error)?;
            doc
        }
    };
    Ok(Json(doc_json(&doc)).into_response())
}

// ----------------------------------------------------------------
// Path labels
// ----------------------------------------------------------------

/// `GET /api/pathlabels`.
pub async fn list_pathlabels(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "pathlabels", Scope::Org).await
}

/// `POST /api/pathlabels`.
pub async fn create_pathlabel(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    create_coll(&s, &h, "pathlabels", Scope::Org, b).await
}

/// `GET /api/pathlabels/{id}`.
pub async fn get_pathlabel(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    get_coll(&s, &h, "pathlabels", Scope::Org, &id).await
}

/// `PUT /api/pathlabels/{id}`. Changing the `type` of a
/// label still in use is refused with the deletion
/// guard's wording (finding F54, the original's PUT
/// guard): interfaces and ML rules were written against
/// the old kind, and syncgen filters DIA labels by it,
/// so a silent kind flip would rewire applies. Other
/// field updates merge as before.
pub async fn update_pathlabel(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut doc = load_coll(&s, &user, "pathlabels", Scope::Org, &id).await?;
    if let Some(new_type) = b.get("type").and_then(Value::as_str) {
        let old_type = doc.payload.get("type").and_then(Value::as_str);
        if old_type != Some(new_type) {
            guard_delete(&s, "pathlabels", &doc).await?;
        }
    }
    merge(&mut doc.payload, &b);
    s.store.replace_doc(&doc).await.map_err(internal_error)?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `DELETE /api/pathlabels/{id}`.
pub async fn delete_pathlabel(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "pathlabels", Scope::Org, &id).await
}

// ----------------------------------------------------------------
// Peers
// ----------------------------------------------------------------

/// `GET /api/peers`.
pub async fn list_peers(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "peers", Scope::Org).await
}

/// `POST /api/peers`.
pub async fn create_peer(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    create_coll(&s, &h, "peers", Scope::Org, b).await
}

/// `PUT /api/peers/{id}`.
pub async fn update_peer(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    update_coll(&s, &h, "peers", Scope::Org, &id, b).await
}

/// `DELETE /api/peers/{id}`.
pub async fn delete_peer(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "peers", Scope::Org, &id).await
}

// ----------------------------------------------------------------
// Link monitors (the fork's addition over upstream)
// ----------------------------------------------------------------

/// `GET /api/linkmonitors`.
pub async fn list_linkmonitors(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    list_coll(&s, &h, "linkmonitors", Scope::Org).await
}

/// `POST /api/linkmonitors`.
pub async fn create_linkmonitor(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    create_coll(&s, &h, "linkmonitors", Scope::Org, b).await
}

/// `GET /api/linkmonitors/{id}`.
pub async fn get_linkmonitor(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    get_coll(&s, &h, "linkmonitors", Scope::Org, &id).await
}

/// `PUT /api/linkmonitors/{id}`.
pub async fn update_linkmonitor(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    update_coll(&s, &h, "linkmonitors", Scope::Org, &id, b).await
}

/// `DELETE /api/linkmonitors/{id}`.
pub async fn delete_linkmonitor(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "linkmonitors", Scope::Org, &id).await
}

// ----------------------------------------------------------------
// VRRP groups
// ----------------------------------------------------------------

/// `GET /api/vrrp`.
pub async fn list_vrrp(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "vrrp", Scope::Org).await
}

/// `POST /api/vrrp`.
pub async fn create_vrrp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    create_coll(&s, &h, "vrrp", Scope::Org, b).await
}

/// `GET /api/vrrp/{id}`.
pub async fn get_vrrp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    get_coll(&s, &h, "vrrp", Scope::Org, &id).await
}

/// `PUT /api/vrrp/{id}`.
pub async fn update_vrrp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    update_coll(&s, &h, "vrrp", Scope::Org, &id, b).await
}

/// `DELETE /api/vrrp/{id}`.
pub async fn delete_vrrp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "vrrp", Scope::Org, &id).await
}

/// `GET /api/vrrp/deviceVrrpInterfaces` — the interfaces of
/// the caller's devices that can carry VRRP. With no device
/// runtime state this is the stored groups' interfaces.
pub async fn vrrp_device_interfaces(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let (_u, org_id, account_id) = scoped(&s, &h, Scope::Org).await?;
    let docs = s
        .store
        .list_docs("vrrp", &org_id, &account_id)
        .await
        .map_err(internal_error)?;
    let mut out = Vec::new();
    for doc in &docs {
        if let Some(interfaces) = doc.payload.get("interfaces").and_then(Value::as_array) {
            out.extend(interfaces.iter().cloned());
        }
    }
    Ok(Json(json!(out)).into_response())
}

/// One device's VRRP status for one virtual router id,
/// from the raw statistics entry the poll last stored for
/// the device (the fork's `deviceStatus` cache, filled by
/// the same `get-device-stats` polling this backend runs):
/// the entry's `vrrp[<vrid>]` object, stamped with the
/// entry's time when it carries none. Empty when the device
/// was never polled or reported no VRRP state — the fork
/// answers `{}` in that case, not a default state.
fn vrrp_device_status(last_raw: Option<&Value>, vrid: &str) -> Value {
    let Some(status) = last_raw
        .and_then(|raw| raw.get("vrrp"))
        .and_then(|vrrp| vrrp.get(vrid))
        .and_then(Value::as_object)
    else {
        return json!({});
    };
    let mut out = status.clone();
    if !out.contains_key("time") {
        if let Some(time) = last_raw.and_then(|raw| raw.get("time")) {
            out.insert("time".to_string(), time.clone());
        }
    }
    Value::Object(out)
}

/// `GET /api/vrrp/status` — per-group runtime status, in
/// the fork's `VrrpService.vrrpStatusGET` shape: each group
/// with its member devices, and each device's last polled
/// VRRP status object for the group's virtual router id
/// (see `vrrp_device_status`).
pub async fn vrrp_status(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    let (_u, org_id, account_id) = scoped(&s, &h, Scope::Org).await?;
    let docs = s
        .store
        .list_docs("vrrp", &org_id, &account_id)
        .await
        .map_err(internal_error)?;
    let mut out: Vec<Value> = Vec::new();
    for doc in &docs {
        let vrid = match doc.payload.get("virtualRouterId") {
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        let mut devices_out: Vec<Value> = Vec::new();
        if let Some(members) = doc.payload.get("devices").and_then(Value::as_array) {
            for member in members {
                let device_id = member
                    .get("device")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let device = s
                    .store
                    .get_device(&device_id)
                    .await
                    .map_err(internal_error)?;
                let (name, status) = match &device {
                    Some(device) => {
                        let stats = s
                            .store
                            .get_doc(STATS_COLLECTION, &device.id)
                            .await
                            .map_err(internal_error)?;
                        let last_raw = stats
                            .as_ref()
                            .and_then(|doc| doc.payload.get("lastRaw"))
                            .filter(|value| !value.is_null());
                        (device.name.clone(), vrrp_device_status(last_raw, &vrid))
                    }
                    None => (String::new(), json!({})),
                };
                devices_out.push(json!({
                    "_id": device_id,
                    "priority": member.get("priority").cloned().unwrap_or(Value::Null),
                    "name": name,
                    "status": status,
                }));
            }
        }
        let mut group = serde_json::Map::new();
        group.insert("_id".to_string(), json!(doc.id));
        for key in ["name", "virtualRouterId", "virtualIp"] {
            if let Some(value) = doc.payload.get(key) {
                group.insert(key.to_string(), value.clone());
            }
        }
        group.insert("devices".to_string(), json!(devices_out));
        out.push(Value::Object(group));
    }
    Ok(Json(json!(out)).into_response())
}

// ----------------------------------------------------------------
// Policy families (firewall / ML / QoS): CRUD plus the fork's
// /list and /meta companions.
// ----------------------------------------------------------------

macro_rules! policy_family {
    ($collection:literal, $family:literal, $meta_rules:expr,
     $list:ident, $create:ident, $get:ident, $update:ident, $delete:ident,
     $list_view:ident, $meta:ident) => {
        /// Lists the family's policies.
        pub async fn $list(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
            list_coll(&s, &h, $collection, Scope::Org).await
        }
        /// Creates one policy.
        pub async fn $create(
            State(s): State<Arc<AppState>>,
            h: HeaderMap,
            Json(b): Json<Value>,
        ) -> ApiResult<Response> {
            create_coll(&s, &h, $collection, Scope::Org, b).await
        }
        /// Answers one policy.
        pub async fn $get(
            State(s): State<Arc<AppState>>,
            h: HeaderMap,
            Path(id): Path<String>,
        ) -> ApiResult<Response> {
            get_coll(&s, &h, $collection, Scope::Org, &id).await
        }
        /// Updates one policy.
        pub async fn $update(
            State(s): State<Arc<AppState>>,
            h: HeaderMap,
            Path(id): Path<String>,
            Json(b): Json<Value>,
        ) -> ApiResult<Response> {
            update_coll(&s, &h, $collection, Scope::Org, &id, b).await
        }
        /// Deletes one policy.
        pub async fn $delete(
            State(s): State<Arc<AppState>>,
            h: HeaderMap,
            Path(id): Path<String>,
        ) -> ApiResult<Response> {
            delete_coll(&s, &h, $collection, Scope::Org, &id).await
        }
        /// The fork's `/list` view: the same documents.
        pub async fn $list_view(
            State(s): State<Arc<AppState>>,
            h: HeaderMap,
        ) -> ApiResult<Response> {
            list_coll(&s, &h, $collection, Scope::Org).await
        }
        /// The fork's `/meta` view: per-policy metadata
        /// with device install counts (see `policy_meta`).
        pub async fn $meta(
            State(s): State<Arc<AppState>>,
            h: HeaderMap,
            Query(q): Query<HashMap<String, String>>,
        ) -> ApiResult<Response> {
            policy_meta(&s, &h, &q, $collection, $family, $meta_rules).await
        }
    };
}

policy_family!(
    "firewallpolicies",
    "firewall",
    true,
    list_firewallpolicies,
    create_firewallpolicy,
    get_firewallpolicy,
    update_firewallpolicy,
    delete_firewallpolicy,
    list_firewallpolicies_view,
    meta_firewallpolicies
);
policy_family!(
    "mlpolicies",
    "multilink",
    false,
    list_mlpolicies,
    create_mlpolicy,
    get_mlpolicy,
    update_mlpolicy,
    delete_mlpolicy,
    list_mlpolicies_view,
    meta_mlpolicies
);
policy_family!(
    "qospolicies",
    "qos",
    false,
    list_qospolicies,
    create_qospolicy,
    get_qospolicy,
    update_qospolicy,
    delete_qospolicy,
    list_qospolicies_view,
    meta_qospolicies
);

/// Buckets one device policy status into an install count
/// (installed / pending / failed / deleted), the fork's
/// tally in the `*PoliciesService.*MetaGET` functions:
/// `installing` and `uninstalling` count as pending, a
/// status containing `fail` as failed, one containing
/// `deleted` as deleted; anything else (including the empty
/// default) counts nowhere.
fn bucket_install_status(counts: &mut (i64, i64, i64, i64), status: Option<&str>) {
    match status {
        Some("installed") => counts.0 += 1,
        Some("installing") | Some("uninstalling") => counts.1 += 1,
        Some(text) if text.contains("fail") => counts.2 += 1,
        Some(text) if text.contains("deleted") => counts.3 += 1,
        _ => {}
    }
}

/// The policy families' `/meta` view (the fork's
/// `*PoliciesService.*MetaGET`): every policy of the
/// caller's organizations — the `org` query parameter
/// narrows the read to that one organization, as in the
/// fork — in stored order, each with the number of devices
/// that reference it, tallied from the devices' stored
/// `policies.<family>` slots. The fork aggregates with a
/// `$lookup` that carries no organization filter, so the
/// device side is read unscoped. Two family quirks of the
/// fork are kept: firewall entries also carry the policy's
/// `rules` verbatim (the golden master's
/// `FirewallPolicyMetaData` schema does not declare them,
/// but the fork sends them), and the QoS tally also matches
/// a device whose interface names the policy
/// (`interfaces[].qosPolicy`), counts such a device once,
/// and never counts a device with no interfaces (the fork's
/// pipeline unwinds the interfaces array).
async fn policy_meta(
    state: &AppState,
    headers: &HeaderMap,
    query: &HashMap<String, String>,
    collection: &str,
    family: &str,
    include_rules: bool,
) -> ApiResult<Response> {
    let user = current_user(state, headers).await?;
    let mut org_ids = crate::resources::read_org_ids(state, &user).await;
    if let Some(org) = query.get("org") {
        if org_ids.iter().any(|id| id == org) {
            org_ids = vec![org.clone()];
        } else {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Organization not found",
            ));
        }
    }
    let mut policies = Vec::new();
    for org_id in &org_ids {
        policies.extend(
            state
                .store
                .list_docs(collection, org_id, &user.account_id)
                .await
                .map_err(internal_error)?,
        );
    }
    let devices = state
        .store
        .list_all_devices()
        .await
        .map_err(internal_error)?;
    let out: Vec<Value> = policies
        .iter()
        .map(|policy| {
            let mut counts = (0i64, 0i64, 0i64, 0i64);
            for device in &devices {
                let slot = device
                    .payload
                    .get("policies")
                    .and_then(|policies| policies.get(family));
                let references = slot
                    .and_then(|slot| slot.get("policy"))
                    .and_then(Value::as_str)
                    == Some(policy.id.as_str());
                let matched = if family == "qos" {
                    match device.payload.get("interfaces").and_then(Value::as_array) {
                        Some(interfaces) if !interfaces.is_empty() => {
                            references
                                || interfaces.iter().any(|iface| {
                                    iface.get("qosPolicy").and_then(Value::as_str)
                                        == Some(policy.id.as_str())
                                })
                        }
                        _ => false,
                    }
                } else {
                    references
                };
                if matched {
                    bucket_install_status(
                        &mut counts,
                        slot.and_then(|slot| slot.get("status"))
                            .and_then(Value::as_str),
                    );
                }
            }
            let mut entry = serde_json::Map::new();
            entry.insert("_id".to_string(), json!(policy.id));
            if let Some(name) = policy.payload.get("name") {
                entry.insert("name".to_string(), name.clone());
            }
            if let Some(description) = policy.payload.get("description") {
                entry.insert("description".to_string(), description.clone());
            }
            if include_rules {
                if let Some(rules) = policy.payload.get("rules") {
                    entry.insert("rules".to_string(), rules.clone());
                }
            }
            entry.insert(
                "installCount".to_string(),
                json!({
                    "installed": counts.0,
                    "pending": counts.1,
                    "failed": counts.2,
                    "deleted": counts.3,
                }),
            );
            Value::Object(entry)
        })
        .collect();
    Ok(Json(json!(out)).into_response())
}

/// `GET /api/qosTrafficMap` — the organization's QoS traffic
/// map singleton (empty until first written).
pub async fn get_qos_traffic_map(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    singleton_get(&s, &h, "qosTrafficMap", Scope::Org, json!({})).await
}

/// `PUT /api/qosTrafficMap`.
pub async fn put_qos_traffic_map(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    singleton_put(&s, &h, "qosTrafficMap", Scope::Org, b).await
}

// ----------------------------------------------------------------
// Notifications and their configuration
// ----------------------------------------------------------------

/// `GET /api/notifications`.
pub async fn list_notifications(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    list_coll(&s, &h, "notifications", Scope::Org).await
}

/// `PUT /api/notifications` — merges each given notification
/// (an array of `{_id, ...}` updates, as the UI sends when
/// marking notifications read).
pub async fn update_notifications(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let items: Vec<Value> = match &b {
        Value::Array(items) => items.clone(),
        Value::Object(_) => vec![b.clone()],
        _ => Vec::new(),
    };
    for item in &items {
        if let Some(id) = item.get("_id").and_then(Value::as_str) {
            if let Ok(mut doc) = load_coll(&s, &user, "notifications", Scope::Org, id).await {
                merge(&mut doc.payload, item);
                s.store.replace_doc(&doc).await.map_err(internal_error)?;
            }
        }
    }
    list_coll(&s, &h, "notifications", Scope::Org).await
}

/// `DELETE /api/notifications` — clears the organization's
/// notifications.
pub async fn clear_notifications(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let (_u, org_id, _a) = scoped(&s, &h, Scope::Org).await?;
    s.store
        .delete_docs("notifications", &org_id)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::OK.into_response())
}

/// `PUT /api/notifications/{id}`.
pub async fn update_notification(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    update_coll(&s, &h, "notifications", Scope::Org, &id, b).await
}

/// `GET /api/notificationsConf` — the organization's
/// notification settings singleton.
pub async fn get_notifications_conf(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    singleton_get(&s, &h, "notificationsConf", Scope::Org, json!({})).await
}

/// `PUT /api/notificationsConf`.
pub async fn put_notifications_conf(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    singleton_put(&s, &h, "notificationsConf", Scope::Org, b).await
}

/// Reads one field of the notifications configuration
/// singleton (`emails` / `webhooks`).
async fn notifications_conf_field(
    state: &AppState,
    headers: &HeaderMap,
    field: &str,
) -> ApiResult<Response> {
    let (_u, org_id, account_id) = scoped(state, headers, Scope::Org).await?;
    let docs = state
        .store
        .list_docs("notificationsConf", &org_id, &account_id)
        .await
        .map_err(internal_error)?;
    let value = docs
        .into_iter()
        .next()
        .and_then(|doc| doc.payload.get(field).cloned())
        .unwrap_or(json!({}));
    Ok(Json(value).into_response())
}

/// Writes one field of the notifications configuration
/// singleton.
async fn put_notifications_conf_field(
    state: &AppState,
    headers: &HeaderMap,
    field: &str,
    body: Value,
) -> ApiResult<Response> {
    let (_u, org_id, account_id) = scoped(state, headers, Scope::Org).await?;
    let docs = state
        .store
        .list_docs("notificationsConf", &org_id, &account_id)
        .await
        .map_err(internal_error)?;
    let mut doc = match docs.into_iter().next() {
        Some(doc) => doc,
        None => DocRecord {
            id: auth::new_id(),
            collection: "notificationsConf".to_string(),
            org_id,
            account_id,
            payload: json!({}),
        },
    };
    if let Some(obj) = doc.payload.as_object_mut() {
        obj.insert(field.to_string(), body);
    }
    if state
        .store
        .get_doc("notificationsConf", &doc.id)
        .await
        .map_err(internal_error)?
        .is_some()
    {
        state
            .store
            .replace_doc(&doc)
            .await
            .map_err(internal_error)?;
    } else {
        state.store.insert_doc(&doc).await.map_err(internal_error)?;
    }
    let value = doc.payload.get(field).cloned().unwrap_or(json!({}));
    Ok(Json(value).into_response())
}

/// `GET /api/notificationsConf/emails`.
pub async fn get_notifications_emails(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    notifications_conf_field(&s, &h, "emails").await
}

/// `PUT /api/notificationsConf/emails`.
pub async fn put_notifications_emails(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    put_notifications_conf_field(&s, &h, "emails", b).await
}

/// `GET /api/notificationsConf/webhooks`.
pub async fn get_notifications_webhooks(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    notifications_conf_field(&s, &h, "webhooks").await
}

/// `PUT /api/notificationsConf/webhooks`.
pub async fn put_notifications_webhooks(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    put_notifications_conf_field(&s, &h, "webhooks", b).await
}

/// `GET /api/notificationsConf/default` — the account-level
/// default notification settings.
pub async fn get_notifications_default(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    singleton_get(
        &s,
        &h,
        "notificationsConfDefault",
        Scope::Account,
        json!({}),
    )
    .await
}

/// `PUT /api/notificationsConf/default`.
pub async fn put_notifications_default(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    singleton_put(&s, &h, "notificationsConfDefault", Scope::Account, b).await
}

// ----------------------------------------------------------------
// Access tokens (user API keys), invoices, coupons
// ----------------------------------------------------------------

/// `GET /api/accesstokens`.
pub async fn list_accesstokens(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    list_coll(&s, &h, "accesstokens", Scope::Account).await
}

/// `POST /api/accesstokens` — creates an API access token;
/// the value is generated here, as the fork does.
pub async fn create_accesstoken(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let mut body = if b.is_object() { b } else { json!({}) };
    let value = format!("{}{}", auth::new_id(), auth::new_id());
    if let Some(obj) = body.as_object_mut() {
        obj.insert("token".to_string(), json!(value));
    }
    create_coll(&s, &h, "accesstokens", Scope::Account, body).await
}

/// `DELETE /api/accesstokens/{id}`.
pub async fn delete_accesstoken(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "accesstokens", Scope::Account, &id).await
}

/// `GET /api/invoices`.
pub async fn list_invoices(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "invoices", Scope::Account).await
}

/// `POST /api/coupons`.
pub async fn create_coupon(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    create_coll(&s, &h, "coupons", Scope::Account, b).await
}

// ----------------------------------------------------------------
// Jobs (records of this backend's own apply operations)
// ----------------------------------------------------------------

/// `GET /api/jobs`.
pub async fn list_jobs(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "jobs", Scope::Org).await
}

/// `GET /api/jobs/{id}`.
pub async fn get_job(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    get_coll(&s, &h, "jobs", Scope::Org, &id).await
}

/// `DELETE /api/jobs/{id}`.
pub async fn delete_job(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "jobs", Scope::Org, &id).await
}

/// Records a finished apply operation as a job document, so
/// `GET /api/jobs` reflects the backend's own work. Called by
/// the device apply handlers.
pub(crate) async fn record_job(
    state: &AppState,
    user: &UserRecord,
    org_id: &str,
    device_id: &str,
    method: &str,
    status: &str,
) -> String {
    let doc = DocRecord {
        id: auth::new_id(),
        collection: "jobs".to_string(),
        org_id: org_id.to_string(),
        account_id: user.account_id.clone(),
        payload: json!({
            "device": device_id,
            "method": method,
            "status": status,
        }),
    };
    let id = doc.id.clone();
    let _ = state.store.insert_doc(&doc).await;
    id
}

// ----------------------------------------------------------------
// Tunnels (organization level)
// ----------------------------------------------------------------

/// `GET /api/tunnels`.
pub async fn list_tunnels(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "tunnels", Scope::Org).await
}

/// `DELETE /api/tunnels/{tunnelId}`.
pub async fn delete_tunnel(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "tunnels", Scope::Org, &id).await
}

/// `PUT /api/tunnels/notifications` — tunnel notification
/// settings (organization singleton).
pub async fn put_tunnel_notifications(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    singleton_put(&s, &h, "tunnelNotifications", Scope::Org, b).await
}

// ----------------------------------------------------------------
// App store
// ----------------------------------------------------------------

/// `GET /api/appstore` — the application catalogue. The
/// fork's catalogue is global (its handler reads the whole
/// store with no account or organization scope) and is
/// maintained by the periodic feed in
/// [`crate::applications`]; until the first successful poll
/// it is simply empty, as in the fork.
pub async fn list_appstore(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    let _ = current_user(&s, &h).await?;
    let docs = s
        .store
        .list_docs(crate::applications::CATALOG_COLLECTION, "", "")
        .await
        .map_err(internal_error)?;
    let out: Vec<Value> = docs.iter().map(doc_json).collect();
    Ok(Json(json!(out)).into_response())
}

/// Loads one catalogue entry by id (the catalogue is
/// global, so there is no scope check beyond existence).
async fn load_catalog_app(state: &AppState, id: &str) -> ApiResult<DocRecord> {
    state
        .store
        .get_doc(crate::applications::CATALOG_COLLECTION, id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Application not found"))
}

/// `GET /api/appstore/purchased`.
pub async fn list_purchased(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    list_coll(&s, &h, "appstorePurchased", Scope::Org).await
}

/// `POST /api/appstore/purchase/{id}` — purchases a catalog
/// application into the organization.
pub async fn purchase_app(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let app = load_catalog_app(&s, &id).await?;
    let org_id = default_org(&user).ok_or_else(|| {
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Organization not selected",
        )
    })?;
    let mut payload = app.payload.clone();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("appId".to_string(), json!(id));
        obj.insert("state".to_string(), json!("purchased"));
    }
    let doc = DocRecord {
        id: auth::new_id(),
        collection: "appstorePurchased".to_string(),
        org_id,
        account_id: user.account_id.clone(),
        payload,
    };
    s.store.insert_doc(&doc).await.map_err(internal_error)?;
    Ok((StatusCode::CREATED, Json(doc_json(&doc))).into_response())
}

/// `GET /api/appstore/purchased/{id}`.
pub async fn get_purchased(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    get_coll(&s, &h, "appstorePurchased", Scope::Org, &id).await
}

/// `PUT /api/appstore/purchased/{id}`.
pub async fn update_purchased(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    update_coll(&s, &h, "appstorePurchased", Scope::Org, &id, b).await
}

/// `DELETE /api/appstore/purchased/{id}`.
pub async fn delete_purchased(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "appstorePurchased", Scope::Org, &id).await
}

/// `POST /api/appstore/purchased/{id}/action` — applies a
/// lifecycle action (`install`, `uninstall`, ...) by storing
/// it as the application's state.
pub async fn purchased_action(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut doc = load_coll(&s, &user, "appstorePurchased", Scope::Org, &id).await?;
    let action = b
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if let Some(obj) = doc.payload.as_object_mut() {
        obj.insert("state".to_string(), json!(action));
    }
    s.store.replace_doc(&doc).await.map_err(internal_error)?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `GET /api/appstore/purchased/{id}/status`.
pub async fn purchased_status(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let doc = load_coll(&s, &user, "appstorePurchased", Scope::Org, &id).await?;
    let status = doc
        .payload
        .get("state")
        .cloned()
        .unwrap_or(json!("unknown"));
    Ok(Json(json!({ "status": status })).into_response())
}

// ----------------------------------------------------------------
// Application identifications
// ----------------------------------------------------------------

/// `GET /api/appidentifications` — custom and imported
/// application identifications of the organization.
pub async fn list_appidentifications(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    list_coll(&s, &h, "appidentifications", Scope::Org).await
}

/// `POST /api/appidentifications` — creates a custom
/// identification.
pub async fn create_appidentification(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(mut b): Json<Value>,
) -> ApiResult<Response> {
    if let Some(obj) = b.as_object_mut() {
        obj.entry("kind".to_string()).or_insert(json!("custom"));
    }
    create_coll(&s, &h, "appidentifications", Scope::Org, b).await
}

/// Loads an application identification of one kind.
async fn load_appid(
    state: &AppState,
    user: &UserRecord,
    id: &str,
    kind: &str,
) -> ApiResult<DocRecord> {
    let doc = load_coll(state, user, "appidentifications", Scope::Org, id).await?;
    let doc_kind = doc
        .payload
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("custom");
    if doc_kind != kind {
        return Err(api_error(StatusCode::NOT_FOUND, "Document not found"));
    }
    Ok(doc)
}

/// `GET /api/appidentifications/custom/{id}`.
pub async fn get_appid_custom(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let doc = load_appid(&s, &user, &id, "custom").await?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `PUT /api/appidentifications/custom/{id}`.
pub async fn update_appid_custom(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut doc = load_appid(&s, &user, &id, "custom").await?;
    merge(&mut doc.payload, &b);
    s.store.replace_doc(&doc).await.map_err(internal_error)?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `GET /api/appidentifications/imported/{id}`.
pub async fn get_appid_imported(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let doc = load_appid(&s, &user, &id, "imported").await?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `PUT /api/appidentifications/imported/{id}`.
pub async fn update_appid_imported(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut doc = load_appid(&s, &user, &id, "imported").await?;
    merge(&mut doc.payload, &b);
    s.store.replace_doc(&doc).await.map_err(internal_error)?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `PUT /api/appidentifications/imported/{id}/reset` —
/// marks an imported identification as back at its defaults.
pub async fn reset_appid_imported(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut doc = load_appid(&s, &user, &id, "imported").await?;
    if let Some(obj) = doc.payload.as_object_mut() {
        obj.insert("modified".to_string(), json!(false));
    }
    s.store.replace_doc(&doc).await.map_err(internal_error)?;
    Ok(Json(doc_json(&doc)).into_response())
}

/// `GET /api/appidentifications/installed` — applications
/// installed on the caller's devices; no runtime state is
/// kept, so this answers an empty list.
pub async fn list_appid_installed(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let _ = current_user(&s, &h).await?;
    Ok(Json(json!([])).into_response())
}

/// `DELETE /api/appidentifications/{id}`.
pub async fn delete_appidentification(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    delete_coll(&s, &h, "appidentifications", Scope::Org, &id).await
}

// ----------------------------------------------------------------
// Configuration, accounts, members, tokens (remaining verbs)
// ----------------------------------------------------------------

/// `GET /api/configuration/restServers` — the REST servers
/// this backend is configured with.
pub async fn list_rest_servers(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let _ = current_user(&s, &h).await?;
    let url = s.config.get_string("restServerUrl").unwrap_or_default();
    let out = if url.is_empty() {
        json!([])
    } else {
        json!([{ "name": "default", "url": url }])
    };
    Ok(Json(out).into_response())
}

/// Renders an account document.
fn account_json(account: &crate::store::AccountRecord) -> Value {
    let mut out = account.payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("_id".to_string(), json!(account.id));
        obj.insert("name".to_string(), json!(account.name));
    }
    out
}

/// Loads the caller's own account by id.
async fn own_account(
    state: &AppState,
    user: &UserRecord,
    id: &str,
) -> ApiResult<crate::store::AccountRecord> {
    if id != user.account_id {
        return Err(api_error(StatusCode::NOT_FOUND, "Account not found"));
    }
    state
        .store
        .get_account(id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Account not found"))
}

/// `GET /api/accounts/{id}`.
pub async fn get_account(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let account = own_account(&s, &user, &id).await?;
    Ok(Json(account_json(&account)).into_response())
}

/// `PUT /api/accounts/{id}`.
pub async fn update_account(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut account = own_account(&s, &user, &id).await?;
    if let Some(name) = b.get("name").and_then(Value::as_str) {
        account.name = name.to_string();
    }
    merge(&mut account.payload, &b);
    s.store
        .update_account(&account)
        .await
        .map_err(internal_error)?;
    Ok(Json(account_json(&account)).into_response())
}

/// `GET /api/accounts/{id}/subscription-status`.
pub async fn account_subscription_status(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let account = own_account(&s, &user, &id).await?;
    let valid = account
        .payload
        .get("isSubscriptionValid")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Ok(Json(json!({ "isSubscriptionValid": valid })).into_response())
}

/// Loads a member of the caller's account by id.
async fn visible_member(
    state: &AppState,
    user: &UserRecord,
    id: &str,
) -> ApiResult<crate::store::MemberRecord> {
    let member = state
        .store
        .get_member(id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Member not found"))?;
    let org = state
        .store
        .get_organization(&member.org_id)
        .await
        .map_err(internal_error)?;
    match org {
        Some(org) if org.account_id == user.account_id => Ok(member),
        _ => Err(api_error(StatusCode::NOT_FOUND, "Member not found")),
    }
}

/// Renders a member document.
fn member_json(member: &crate::store::MemberRecord) -> Value {
    let mut out = member.payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("_id".to_string(), json!(member.id));
        obj.insert("org".to_string(), json!(member.org_id));
    }
    out
}

/// `GET /api/members/{id}`.
pub async fn get_member(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let member = visible_member(&s, &user, &id).await?;
    Ok(Json(member_json(&member)).into_response())
}

/// `PUT /api/members/{id}`.
pub async fn update_member(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut member = visible_member(&s, &user, &id).await?;
    merge(&mut member.payload, &b);
    s.store
        .update_member(&member)
        .await
        .map_err(internal_error)?;
    Ok(Json(member_json(&member)).into_response())
}

/// `GET /api/members/{id}/resetMfa` — clears the member's
/// MFA enrollment, as the fork's endpoint does.
pub async fn reset_member_mfa(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut member = visible_member(&s, &user, &id).await?;
    if let Some(obj) = member.payload.as_object_mut() {
        obj.insert("mfaEnabled".to_string(), json!(false));
        obj.remove("mfaSecret");
    }
    s.store
        .update_member(&member)
        .await
        .map_err(internal_error)?;
    Ok(Json(json!({})).into_response())
}

/// `GET /api/members/options/{type}` — the fork's
/// `MembersService.membersOptionsTypeGET`: computed option
/// lists of `{id, value}` pairs, not static tables. `account`
/// answers the caller's own account; `group` and
/// `organization` answer the distinct groups / the
/// organizations of the account that are visible to the
/// caller. The fork resolves visibility through its three
/// membership tiers (account, group, organization); this
/// backend keeps per-organization memberships only, so
/// visibility is the caller's membership organizations —
/// the same source `crate::resources::read_org_ids` reads.
/// Any other `type` reproduces the fork's degenerate result:
/// its option field stays empty, every visible organization
/// collapses into a single `{"id": "undefined"}` entry (and
/// the answer is empty when no organization is visible).
pub async fn member_options(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(kind): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    if kind == "account" {
        let account = s
            .store
            .get_account(&user.account_id)
            .await
            .map_err(internal_error)?
            .ok_or_else(|| api_error(StatusCode::INTERNAL_SERVER_ERROR, "Account not found"))?;
        return Ok(Json(json!([{ "id": account.id, "value": account.name }])).into_response());
    }
    let visible: std::collections::HashSet<String> = s
        .store
        .member_org_ids(&user.id)
        .await
        .map_err(internal_error)?
        .into_iter()
        .collect();
    let orgs = s
        .store
        .list_organizations(&user.account_id)
        .await
        .map_err(internal_error)?;
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for org in orgs.iter().filter(|org| visible.contains(&org.id)) {
        let (key, value) = match kind.as_str() {
            "group" => {
                let group = org
                    .payload
                    .get("group")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                (group.clone(), json!(group))
            }
            "organization" => (org.id.clone(), json!(org.name)),
            _ => ("undefined".to_string(), Value::Null),
        };
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        let mut entry = serde_json::Map::new();
        entry.insert("id".to_string(), json!(key));
        if !value.is_null() {
            entry.insert("value".to_string(), value);
        }
        out.push(Value::Object(entry));
    }
    Ok(Json(json!(out)).into_response())
}

/// `PUT /api/tokens/{id}` — updates a registration token's
/// editable fields (name).
pub async fn update_token(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut token = s
        .store
        .list_tokens(&user.account_id)
        .await
        .map_err(internal_error)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Token not found"))?;
    if let Some(name) = b.get("name").and_then(Value::as_str) {
        token.name = name.to_string();
    }
    merge(&mut token.payload, &b);
    s.store.update_token(&token).await.map_err(internal_error)?;
    let mut out = token.payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("_id".to_string(), json!(token.id));
        obj.insert("org".to_string(), json!(token.org_id));
    }
    Ok(Json(out).into_response())
}

// ----------------------------------------------------------------
// Device sub-resources and bulk operations. Document-shaped
// sub-resources live on the device document (as in the fork,
// where static routes, DHCP servers and OSPF settings are
// part of the device and reach the edge through sync);
// runtime reads go through the Phase 4 channel.
// ----------------------------------------------------------------

use crate::resources::visible_device;

/// Answers the device document after a sub-resource write.
fn device_response(device: &crate::store::DeviceRecord) -> Response {
    let mut out = device.payload.clone();
    crate::resources::scrub_device_credentials(&mut out);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("_id".to_string(), json!(device.id));
        obj.insert("name".to_string(), json!(device.name));
        obj.insert("org".to_string(), json!(device.org_id));
    }
    Json(out).into_response()
}

/// Mutates a visible device's payload atomically and
/// answers the resulting document. The mutation runs on
/// the freshest record inside the store transaction:
/// loading, editing, and writing the whole payload back
/// would resurrect fields a concurrent transition changed
/// (above all a token-rotation promotion, patch 106).
/// The closure returns whether anything changed; handlers
/// that can miss their target capture that in a flag and
/// answer 404 themselves.
async fn save_device(
    state: &AppState,
    user: &UserRecord,
    id: &str,
    mutate: impl FnOnce(&mut crate::store::DeviceRecord) -> bool,
) -> ApiResult<Response> {
    let device = visible_device(state, user, id).await?;
    let device = state
        .store
        .mutate_device(&device.id, mutate)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Device not found"))?;
    Ok(device_response(&device))
}

/// `PUT /api/devices/{id}/coords`.
pub async fn update_device_coords(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let coords = b.get("coords").cloned().unwrap_or(b);
    save_device(&s, &user, &id, |device| {
        if let Some(obj) = device.payload.as_object_mut() {
            obj.insert("coords".to_string(), coords);
            true
        } else {
            false
        }
    })
    .await
}

/// `PUT /api/devices/{id}/hardware`.
pub async fn update_device_hardware(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    save_device(&s, &user, &id, |device| {
        if let Some(obj) = device.payload.as_object_mut() {
            let entry = obj.entry("hardware".to_string()).or_insert(json!({}));
            merge(entry, &b);
            true
        } else {
            false
        }
    })
    .await
}

/// `GET /api/devices/{id}/configuration` — the last
/// configuration this backend applied to the device.
pub async fn get_device_configuration(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let config = device
        .payload
        .get("lastAppliedConfig")
        .cloned()
        .unwrap_or(json!({}));
    Ok(Json(config).into_response())
}

/// `GET /api/devices/{id}/cpu-optimization`.
pub async fn get_device_cpu_optimization(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let value = device
        .payload
        .get("cpuOptimization")
        .cloned()
        .unwrap_or(json!({ "enabled": false }));
    Ok(Json(value).into_response())
}

/// Reads a list field of the device document.
fn device_list(device: &crate::store::DeviceRecord, field: &str) -> Vec<Value> {
    device
        .payload
        .get(field)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Writes a list field of the device document.
fn set_device_list(device: &mut crate::store::DeviceRecord, field: &str, list: Vec<Value>) {
    if let Some(obj) = device.payload.as_object_mut() {
        obj.insert(field.to_string(), json!(list));
    }
}

/// Finds an entry of a device list by its `id` field or by
/// numeric index (the fork addresses static routes by id).
fn entry_index(list: &[Value], key: &str) -> Option<usize> {
    if let Ok(index) = key.parse::<usize>() {
        if index < list.len() {
            return Some(index);
        }
    }
    list.iter()
        .position(|entry| entry.get("id").and_then(Value::as_str) == Some(key))
}

/// `GET /api/devices/{id}/staticroutes`.
pub async fn list_staticroutes(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    Ok(Json(json!(device_list(&device, "staticRoutes"))).into_response())
}

/// `POST /api/devices/{id}/staticroutes`.
pub async fn create_staticroute(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(mut b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    crate::syncgen::validate_metric_static_routes(&json!([b]))
        .map_err(|message| api_error(StatusCode::BAD_REQUEST, &message))?;
    if let Some(obj) = b.as_object_mut() {
        obj.entry("id".to_string()).or_insert(json!(auth::new_id()));
    }
    save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "staticRoutes");
        list.push(b);
        set_device_list(device, "staticRoutes", list);
        true
    })
    .await
}

/// `DELETE /api/devices/{id}/staticroutes/{route}`.
pub async fn delete_staticroute(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, route)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut found = false;
    let response = save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "staticRoutes");
        match entry_index(&list, &route) {
            Some(index) => {
                list.remove(index);
                found = true;
                set_device_list(device, "staticRoutes", list);
                true
            }
            None => false,
        }
    })
    .await?;
    if found {
        Ok(response)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "Route not found"))
    }
}

/// `PATCH /api/devices/{id}/staticroutes/{route}`.
pub async fn update_staticroute(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, route)): Path<(String, String)>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    // Validate the merged entry before saving (F60):
    // a patch that only flips `pending` off a route
    // with a bad stored metric is refused by name too.
    {
        let device = visible_device(&s, &user, &id).await?;
        let list = device_list(&device, "staticRoutes");
        match entry_index(&list, &route) {
            Some(index) => {
                let mut merged = list[index].clone();
                merge(&mut merged, &b);
                crate::syncgen::validate_metric_static_routes(&json!([merged]))
                    .map_err(|message| api_error(StatusCode::BAD_REQUEST, &message))?;
            }
            None => return Err(api_error(StatusCode::NOT_FOUND, "Route not found")),
        }
    }
    let mut found = false;
    let response = save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "staticRoutes");
        match entry_index(&list, &route) {
            Some(index) => {
                merge(&mut list[index], &b);
                found = true;
                set_device_list(device, "staticRoutes", list);
                true
            }
            None => false,
        }
    })
    .await?;
    if found {
        Ok(response)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "Route not found"))
    }
}

/// `GET /api/devices/{id}/dhcp`.
pub async fn list_dhcp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    Ok(Json(json!(device_list(&device, "dhcp"))).into_response())
}

/// `POST /api/devices/{id}/dhcp`.
pub async fn create_dhcp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(mut b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    if let Some(obj) = b.as_object_mut() {
        obj.entry("id".to_string()).or_insert(json!(auth::new_id()));
    }
    save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "dhcp");
        list.push(b);
        set_device_list(device, "dhcp", list);
        true
    })
    .await
}

/// Loads one DHCP entry of a device.
async fn load_dhcp(
    state: &AppState,
    user: &UserRecord,
    id: &str,
    dhcp_id: &str,
) -> ApiResult<(crate::store::DeviceRecord, Vec<Value>, usize)> {
    let device = visible_device(state, user, id).await?;
    let list = device_list(&device, "dhcp");
    let index = entry_index(&list, dhcp_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "DHCP server not found"))?;
    Ok((device, list, index))
}

/// `GET /api/devices/{id}/dhcp/{dhcpId}`.
pub async fn get_dhcp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, dhcp_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let (_device, list, index) = load_dhcp(&s, &user, &id, &dhcp_id).await?;
    Ok(Json(list[index].clone()).into_response())
}

/// `PUT /api/devices/{id}/dhcp/{dhcpId}`.
pub async fn update_dhcp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, dhcp_id)): Path<(String, String)>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut found = false;
    let response = save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "dhcp");
        match entry_index(&list, &dhcp_id) {
            Some(index) => {
                list[index] = b;
                found = true;
                set_device_list(device, "dhcp", list);
                true
            }
            None => false,
        }
    })
    .await?;
    if found {
        Ok(response)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "DHCP server not found"))
    }
}

/// `PATCH /api/devices/{id}/dhcp/{dhcpId}`.
pub async fn patch_dhcp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, dhcp_id)): Path<(String, String)>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut found = false;
    let response = save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "dhcp");
        match entry_index(&list, &dhcp_id) {
            Some(index) => {
                merge(&mut list[index], &b);
                found = true;
                set_device_list(device, "dhcp", list);
                true
            }
            None => false,
        }
    })
    .await?;
    if found {
        Ok(response)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "DHCP server not found"))
    }
}

/// `DELETE /api/devices/{id}/dhcp/{dhcpId}`.
pub async fn delete_dhcp(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, dhcp_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut found = false;
    let response = save_device(&s, &user, &id, |device| {
        let mut list = device_list(device, "dhcp");
        match entry_index(&list, &dhcp_id) {
            Some(index) => {
                list.remove(index);
                found = true;
                set_device_list(device, "dhcp", list);
                true
            }
            None => false,
        }
    })
    .await?;
    if found {
        Ok(response)
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "DHCP server not found"))
    }
}

/// `GET /api/devices/{id}/routing/ospf`.
pub async fn get_ospf(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let ospf = device
        .payload
        .get("routing")
        .and_then(|r| r.get("ospf"))
        .cloned()
        .unwrap_or(json!({}));
    Ok(Json(ospf).into_response())
}

/// `PUT /api/devices/{id}/routing/ospf`.
pub async fn put_ospf(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    save_device(&s, &user, &id, |device| {
        if let Some(obj) = device.payload.as_object_mut() {
            let routing = obj.entry("routing".to_string()).or_insert(json!({}));
            if let Some(routing_obj) = routing.as_object_mut() {
                routing_obj.insert("ospf".to_string(), b);
                return true;
            }
        }
        false
    })
    .await
}

/// `GET /api/devices/{id}/tunnels` — the organization's
/// tunnels that reference this device.
pub async fn list_device_tunnels(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let docs = s
        .store
        .list_docs("tunnels", &device.org_id, &user.account_id)
        .await
        .map_err(internal_error)?;
    let out: Vec<Value> = docs
        .iter()
        .filter(|doc| {
            doc.payload.get("deviceId").and_then(Value::as_str) == Some(id.as_str())
                || doc.payload.get("device").and_then(Value::as_str) == Some(id.as_str())
        })
        .map(doc_json)
        .collect();
    Ok(Json(json!(out)).into_response())
}

/// `GET /api/devices/latestVersions`.
pub async fn latest_versions(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    let _ = current_user(&s, &h).await?;
    // The latest version this backend speaks is the fork's
    // protocol version (see `GET /api/version`).
    Ok(Json(json!({
        "agent": "6.5.1",
        "device": "6.5.1",
        "router": "6.5.1",
    }))
    .into_response())
}

/// `GET /api/devices/statistics` — aggregate counts over the
/// default organization's devices.
pub async fn devices_statistics(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let mut devices = Vec::new();
    for org_id in crate::resources::read_org_ids(&s, &user).await {
        devices.extend(
            s.store
                .list_devices(&org_id)
                .await
                .map_err(internal_error)?,
        );
    }
    let mut connected = 0usize;
    let mut approved = 0usize;
    for device in &devices {
        if device
            .payload
            .get("isApproved")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            approved += 1;
        }
        let machine_id = device
            .payload
            .get("machineId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !machine_id.is_empty() && s.channels.is_connected(machine_id) {
            connected += 1;
        }
    }
    Ok(Json(json!({
        "total": devices.len(),
        "connected": connected,
        "approved": approved,
        "notApproved": devices.len() - approved,
    }))
    .into_response())
}

/// Stores an upgrade schedule on each addressed device.
/// Body: `{devices: [ids], schedule: {...}}` (the schedule is
/// also accepted at the top level).
///
/// OP-09: when the schedule carries the reflexion extension
/// fields `version` + `sha256` (the target reflexion version
/// and the expected SHA-256 of its edge release tarball),
/// the schedule is also queued to each device as the
/// original's own upgrade job — task
/// `{entity: "agent", message: "upgrade-device-sw",
/// params: {version, sha256, force?, scheduleTime?,
/// releaseBase?}}` — through the same job queue the LTE
/// reset uses. The checksum travelling over this
/// authenticated channel is the trust anchor for the
/// download (see the agent's `upgrade` module): the release
/// host only supplies bytes. A schedule without the
/// extension fields keeps the historical behaviour (stored
/// document only, as the fork's route does with a bare
/// date). `date` becomes the job's `scheduleTime`.
async fn store_upgrade_schedule(
    state: &std::sync::Arc<AppState>,
    user: &UserRecord,
    body: &Value,
    only_id: Option<&str>,
) -> ApiResult<()> {
    let mut schedule = body
        .get("schedule")
        .cloned()
        .unwrap_or_else(|| body.clone());
    // The extension fields may sit on the schedule or the
    // top level (the bulk shape puts `devices` beside them).
    let field = |name: &str| schedule.get(name).or_else(|| body.get(name)).cloned();
    let version = field("version");
    let sha256 = field("sha256");
    let instruction = match (&version, &sha256) {
        (Some(version), Some(sha256)) => {
            let version = version.as_str().unwrap_or_default();
            let sha256 = sha256.as_str().unwrap_or_default();
            let version_ok = {
                let core = version.split('-').next().unwrap_or_default();
                let parts: Vec<&str> = core.split('.').collect();
                parts.len() == 3
                    && parts
                        .iter()
                        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            };
            if !version_ok {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "upgrade version must be X.Y.Z",
                ));
            }
            if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "upgrade sha256 must be 64 hex characters",
                ));
            }
            let mut params = json!({
                "version": version,
                "sha256": sha256.to_ascii_lowercase(),
            });
            if let Some(force) = field("force") {
                params["force"] = force;
            }
            if let Some(date) = field("date").or_else(|| field("scheduleTime")) {
                params["scheduleTime"] = date;
            }
            if let Some(base) = field("releaseBase") {
                params["releaseBase"] = base;
            }
            Some(params)
        }
        (None, None) => None,
        _ => {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "upgrade schedule needs both version and sha256",
            ));
        }
    };
    if instruction.is_some() {
        if let Some(obj) = schedule.as_object_mut() {
            obj.insert("jobQueued".to_string(), json!(true));
        }
    }
    let ids: Vec<String> = match only_id {
        Some(id) => vec![id.to_string()],
        None => body
            .get("devices")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        item.as_str()
                            .map(str::to_string)
                            .or_else(|| item.get("id").and_then(Value::as_str).map(str::to_string))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    for id in &ids {
        let device = visible_device(state, user, id).await?;
        let device = state
            .store
            .mutate_device(&device.id, |device| {
                if let Some(obj) = device.payload.as_object_mut() {
                    obj.insert("upgradeSchedule".to_string(), schedule.clone());
                    true
                } else {
                    false
                }
            })
            .await
            .map_err(internal_error)?
            .unwrap_or(device);
        if let Some(params) = &instruction {
            let job = DocRecord {
                collection: "jobs".to_string(),
                id: auth::new_id(),
                org_id: device.org_id.clone(),
                account_id: String::new(),
                payload: json!({
                    "title": format!(
                        "Upgrade device {}",
                        device.payload.get("name").and_then(Value::as_str).unwrap_or(id)
                    ),
                    "device": device.id,
                    "method": "upgrade",
                    "status": "pending",
                    "task": {
                        "entity": "agent",
                        "message": "upgrade-device-sw",
                        "params": params,
                    },
                    "response": {
                        "method": "upgrade",
                        "data": { "device": device.id, "org": device.org_id },
                    },
                }),
            };
            state.store.insert_doc(&job).await.map_err(internal_error)?;
            if device_connected(state, &device) {
                let queue_state = state.clone();
                let queue_device = device.clone();
                tokio::spawn(async move {
                    crate::device_api::dispatch_queued_jobs(&queue_state, &queue_device).await;
                });
            }
        }
    }
    Ok(())
}

/// `POST /api/devices/upgdSched`.
pub async fn create_upgrade_schedule(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    store_upgrade_schedule(&s, &user, &b, None).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({}))).into_response())
}

/// `POST /api/devices/{id}/upgdSched`.
pub async fn create_device_upgrade_schedule(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    store_upgrade_schedule(&s, &user, &b, Some(&id)).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({}))).into_response())
}

/// `POST /api/devices/apply` — bulk apply. The body is the
/// fork's DeviceCommand `{method, devices, meta}`; the
/// `sync` method applies the selected devices and the
/// `tunnels` method creates tunnels between them (or to
/// peers) and applies the result (finding F8, see
/// [`crate::tunnel_create`]). Answers the fork's shape
/// `{ids, status, errorCodes}` with the recorded job ids.
pub async fn apply_devices_bulk(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let method = b
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if method == "tunnels" {
        return crate::tunnel_create::create_tunnels(&s, &user, &b).await;
    }
    if method != "sync" {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Apply method not found",
        ));
    }
    let ids = crate::tunnel_create::selected_device_ids(&b);
    let mut job_ids = Vec::new();
    for id in &ids {
        let device = visible_device(&s, &user, id).await?;
        let (job_id, _device) = crate::resources::apply_device_core(&s, &user, device).await?;
        job_ids.push(job_id);
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "ids": job_ids,
            "status": "completed",
            "message": "",
            "errorCodes": [],
        })),
    )
        .into_response())
}

/// Forwards one job to a connected device through the
/// channel; the fork's offline error when it is not.
async fn forward_job(
    state: &AppState,
    device: &crate::store::DeviceRecord,
    job: Value,
) -> ApiResult<Value> {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if machine_id.is_empty() || !state.channels.is_connected(&machine_id) {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Device is not connected",
        ));
    }
    let timeout = crate::device_api::DeviceTimeout::for_message_duration(&state.config, &job);
    let response = state
        .channels
        .send_job(&machine_id, job, timeout)
        .await
        .map_err(|err| api_error(StatusCode::BAD_GATEWAY, &err))?;
    let ok = match response.get("ok") {
        Some(Value::Bool(v)) => *v,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    };
    if !ok {
        let message = response
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("device rejected the request")
            .to_string();
        return Err(api_error(StatusCode::BAD_GATEWAY, &message));
    }
    Ok(response.get("message").cloned().unwrap_or(json!({})))
}

/// `POST /api/devices/{id}/send` — sends a raw
/// `{entity, message, params}` job to the device.
pub async fn send_device_job(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let message = forward_job(&s, &device, b).await?;
    Ok(Json(message).into_response())
}

/// `GET /api/devices/{id}/status`.
pub async fn device_status(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if machine_id.is_empty() || !s.channels.is_connected(machine_id) {
        return Ok(Json(json!({
            "isConnected": false,
            "state": "disconnected",
        }))
        .into_response());
    }
    let stats = forward_job(
        &s,
        &device,
        json!({ "entity": "agent", "message": "get-device-stats", "params": {} }),
    )
    .await?;
    if let Some(entries) = stats.as_array() {
        store_device_stats(&s, &device, entries).await;
    }
    let first = stats
        .as_array()
        .and_then(|entries| entries.first().cloned())
        .unwrap_or(json!({}));
    Ok(Json(json!({
        "isConnected": true,
        "state": first.get("state").cloned().unwrap_or(json!("running")),
        "running": first.get("running").cloned().unwrap_or(json!(true)),
    }))
    .into_response())
}

/// `GET /api/devices/{id}/statistics` — per-interface rate
/// rows aggregated from the stored statistics, the fork's
/// `queryDeviceStats`. The fork serves this from its stats
/// database (filled by the periodic poll), so a disconnected
/// device still answers with its history; when the device is
/// connected one fresh poll is taken and stored first.
pub async fn device_statistics(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    poll_device_stats(&s, &device).await;
    let entries = load_device_stats(&s, &device).await;
    Ok(Json(aggregate_stats(
        &entries,
        query.get("ifnum").map(String::as_str),
        parse_time_param(query.get("startTime")),
        parse_time_param(query.get("endTime")),
    ))
    .into_response())
}

/// `GET /api/devices/{id}/health` — component versions from
/// the device, shaped as a health document.
pub async fn device_health(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if machine_id.is_empty() || !s.channels.is_connected(machine_id) {
        return Ok(Json(json!({ "status": "unknown", "isConnected": false })).into_response());
    }
    let info = forward_job(
        &s,
        &device,
        json!({ "entity": "agent", "message": "get-device-info", "params": {} }),
    )
    .await?;
    Ok(Json(json!({
        "status": "ok",
        "isConnected": true,
        "components": info.get("components").cloned().unwrap_or(json!({})),
    }))
    .into_response())
}

// ----------------------------------------------------------------
// Device runtime sub-resources: the reads the fork proxies to
// the device over the channel (routes, logs, packet traces,
// BGP status, interface status/actions), the database-backed
// statistics, and the recovery info. Shapes and offline
// behaviour follow the fork's DevicesService: a disconnected
// device answers 200 with `deviceStatus: "disconnected"` and
// empty data for the proxied reads, a device-side failure is
// a 500 with the operation's fixed message, and a channel
// timeout answers the fork's `handleRequestError` fallback
// body.
// ----------------------------------------------------------------

/// Why a channel round trip produced no device message.
enum ChannelFail {
    /// The device answered with `ok` falsy.
    Rejected(String),
    /// No connection, or the device did not answer in time.
    Unavailable,
}

/// Sends one channel job and returns the device's `message`.
async fn channel_message(
    state: &AppState,
    device: &crate::store::DeviceRecord,
    msg: Value,
) -> Result<Value, ChannelFail> {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if machine_id.is_empty() || !state.channels.is_connected(machine_id) {
        return Err(ChannelFail::Unavailable);
    }
    let timeout = crate::device_api::DeviceTimeout::for_message_duration(&state.config, &msg);
    let response = state
        .channels
        .send_job(machine_id, msg, timeout)
        .await
        .map_err(|_| ChannelFail::Unavailable)?;
    let ok = match response.get("ok") {
        Some(Value::Bool(v)) => *v,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    };
    if !ok {
        return Err(ChannelFail::Rejected(
            response
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("device rejected the request")
                .to_string(),
        ));
    }
    Ok(response.get("message").cloned().unwrap_or(Value::Null))
}

fn device_connected(state: &AppState, device: &crate::store::DeviceRecord) -> bool {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    !machine_id.is_empty() && state.channels.is_connected(machine_id)
}

/// `GET /api/devices/{id}/routes` — the device's OS routes.
pub async fn device_routes(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    if !device_connected(&s, &device) {
        return Ok(Json(json!({
            "error": null, "deviceStatus": "disconnected",
            "osRoutes": [], "vppRoutes": [],
        }))
        .into_response());
    }
    match channel_message(
        &s,
        &device,
        json!({ "entity": "agent", "message": "get-device-os-routes" }),
    )
    .await
    {
        Ok(message) => Ok(Json(json!({
            "error": null, "deviceStatus": "connected",
            "osRoutes": message, "vppRoutes": [],
        }))
        .into_response()),
        Err(ChannelFail::Rejected(_)) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to get device routes",
        )),
        Err(ChannelFail::Unavailable) => Ok(Json(json!({
            "deviceStatus": "connected", "osRoutes": [], "vppRoutes": [],
        }))
        .into_response()),
    }
}

/// The fork's per-filter message for a failed logs request.
fn logs_error_message(filter: &str) -> &'static str {
    match filter {
        "fwagent" => "Failed to get flexiEdge agent logs",
        "syslog" => "Failed to get syslog logs",
        "dhcp" => {
            "Failed to get DHCP Server logs. Please verify DHCP Server is enabled on the device"
        }
        "vpp" => "Failed to get VPP logs",
        "ospf" => "Failed to get OSPF logs",
        "hostapd" => "Failed to get Hostapd logs",
        "agentui" => "Failed to get flexiEdge UI logs",
        "application_ids" => "Failed to get Application Identification logs",
        _ => "Failed to get device logs",
    }
}

/// Resolves a device-logs `filter` the way the fork's
/// `devicesIdLogsGET` does before the device is contacted:
/// when the filter names an application in the catalogue,
/// the application must be installed in the device's
/// organization — the fork answers 404 `Application is not
/// installed` otherwise — and the device request is then
/// rewritten (see [`device_logs`]). Returns the identifier
/// for such a filter, or `None` for a built-in log filter.
/// "Installed" is matched against the organization's
/// purchased applications (this backend's installed-app
/// records), by catalogue id or by identifier.
async fn resolve_logs_application(
    state: &AppState,
    user: &UserRecord,
    device: &crate::store::DeviceRecord,
    filter: &str,
) -> ApiResult<Option<String>> {
    let catalogue = state
        .store
        .list_docs(crate::applications::CATALOG_COLLECTION, "", "")
        .await
        .map_err(internal_error)?;
    let Some(app) = catalogue
        .iter()
        .find(|doc| doc.payload.get("identifier").and_then(Value::as_str) == Some(filter))
    else {
        return Ok(None);
    };
    let purchased = state
        .store
        .list_docs("appstorePurchased", &device.org_id, &user.account_id)
        .await
        .map_err(internal_error)?;
    let installed = purchased.iter().any(|doc| {
        doc.payload.get("appId").and_then(Value::as_str) == Some(app.id.as_str())
            || doc.payload.get("identifier").and_then(Value::as_str) == Some(filter)
    });
    if !installed {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Application is not installed",
        ));
    }
    Ok(Some(filter.to_string()))
}

/// `GET /api/devices/{id}/logs` — device log lines. A
/// `filter` naming a catalogue application is resolved
/// through the installed-app lookup first (see
/// `resolve_logs_application`) and reaches the device as
/// `filter: "application"` with the identifier alongside,
/// as in the fork; built-in filters pass through unchanged.
pub async fn device_logs(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let filter = query.get("filter").cloned().unwrap_or_else(|| "all".into());
    let lines = query.get("limit").cloned().unwrap_or_else(|| "100".into());
    let application = resolve_logs_application(&s, &user, &device, &filter).await?;
    if !device_connected(&s, &device) {
        return Ok(Json(json!({
            "error": null, "deviceStatus": "disconnected", "logs": [],
        }))
        .into_response());
    }
    let params = match &application {
        Some(identifier) => json!({
            "lines": lines, "filter": "application",
            "application": { "identifier": identifier },
        }),
        None => json!({ "lines": lines, "filter": filter }),
    };
    match channel_message(
        &s,
        &device,
        json!({
            "entity": "agent", "message": "get-device-logs",
            "params": params,
        }),
    )
    .await
    {
        Ok(message) => Ok(Json(json!({
            "error": null, "deviceStatus": "connected", "logs": message,
        }))
        .into_response()),
        Err(ChannelFail::Rejected(_)) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            logs_error_message(&filter),
        )),
        Err(ChannelFail::Unavailable) => {
            Ok(Json(json!({ "deviceStatus": "connected", "logs": [] })).into_response())
        }
    }
}

/// `GET /api/devices/{id}/traces` — packet traces.
pub async fn device_traces(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    if !device_connected(&s, &device) {
        return Ok(Json(json!({
            "error": null, "deviceStatus": "disconnected", "traces": [],
        }))
        .into_response());
    }
    let packets: u64 = query
        .get("packets")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let timeout: u64 = query
        .get("timeout")
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    match channel_message(
        &s,
        &device,
        json!({
            "entity": "agent", "message": "get-device-packet-traces",
            "params": { "packets": packets, "timeout": timeout },
        }),
    )
    .await
    {
        Ok(message) => Ok(Json(json!({
            "error": null, "deviceStatus": "connected", "traces": message,
        }))
        .into_response()),
        Err(ChannelFail::Rejected(_)) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to get device packet traces",
        )),
        Err(ChannelFail::Unavailable) => {
            Ok(Json(json!({ "deviceStatus": "connected", "traces": [] })).into_response())
        }
    }
}

/// `GET /api/devices/{id}/recoveryInfo` — the device token
/// and the broker it should connect to, from stored data.
pub async fn device_recovery_info(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    Ok(Json(json!({
        "deviceToken": device.payload.get("deviceToken").cloned().unwrap_or(json!("")),
        "server": broker_entry(&s.config),
    }))
    .into_response())
}

// ----------------------------------------------------------------
// Stored device statistics (the fork's analytics database,
// filled by its periodic `get-device-stats` poll).
// ----------------------------------------------------------------

const STATS_COLLECTION: &str = "devicestats";
const CACHE_COLLECTION: &str = "devicecache";

/// One counter delta's rate: the agent reports
/// per-period deltas (`rx_bytes` is the bytes moved
/// during `period`, the original agent's wire shape),
/// and the stored rate is delta / period — the fork
/// backend's conversion (`periodic/deviceStatus.js`).
/// `rx_bps`/`tx_bps` are therefore *byte* rates despite
/// the name; the fork aggregates them as
/// `totalBytesPerSecond` and the frontend labels them
/// B/s. The names are wire compatibility, not units to
/// "fix" silently.
fn stat_rate(delta: f64, period: f64) -> f64 {
    if period > 0.0 && delta.is_finite() {
        delta / period
    } else {
        0.0
    }
}

fn counter(counters: &Value, key: &str) -> f64 {
    counters.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Converts raw agent statistics entries to the stored
/// form (per-interface and per-tunnel rates from the
/// reported deltas, the fork's DeviceStatus field
/// mapping; interface keys carry `:` instead of `.`).
/// The entry-level state the agent rides on the poll —
/// `healing` (ED-17), `wan_monitoring` (ED-15) and
/// `health` — is retained verbatim: before patch 90 the
/// conversion dropped it, so no API read could carry
/// the healing state (the FE-05 caveat).
fn convert_stats_entries(raw: &[Value]) -> Vec<Value> {
    let mut converted = Vec::new();
    for entry in raw {
        let time = entry.get("utc").and_then(Value::as_i64).unwrap_or(0);
        let period = entry
            .get("period")
            .and_then(Value::as_f64)
            .filter(|p| *p > 0.0)
            .unwrap_or(0.0);
        let rates = |counters: &Value| {
            json!({
                "rx_bps": stat_rate(counter(counters, "rx_bytes"), period),
                "tx_bps": stat_rate(counter(counters, "tx_bytes"), period),
                "rx_pps": stat_rate(counter(counters, "rx_pkts"), period),
                "tx_pps": stat_rate(counter(counters, "tx_pkts"), period),
            })
        };
        let mut stats = serde_json::Map::new();
        if let Some(ifaces) = entry.get("stats").and_then(Value::as_object) {
            for (name, counters) in ifaces {
                stats.insert(name.replace('.', ":"), rates(counters));
            }
        }
        let mut tunnels = serde_json::Map::new();
        if let Some(tuns) = entry.get("tunnel_stats").and_then(Value::as_object) {
            for (name, counters) in tuns {
                let mut row = rates(counters);
                if let Some(obj) = row.as_object_mut() {
                    for key in ["status", "rtt", "drop_rate"] {
                        if let Some(value) = counters.get(key) {
                            obj.insert(key.to_string(), value.clone());
                        }
                    }
                }
                tunnels.insert(name.clone(), row);
            }
        }
        let mut stored = json!({ "time": time, "stats": stats, "tunnels": tunnels });
        for key in ["healing", "wan_monitoring", "health"] {
            if let Some(value) = entry.get(key) {
                stored[key] = value.clone();
            }
        }
        converted.push(stored);
    }
    converted
}

/// Stores raw statistics entries for one device (best
/// effort; called by the poll task and by reads that fetch).
/// Bounds concurrent statistics-document rewrites.
///
/// A poll rewrites the device's whole stored statistics
/// document (up to the 1000-entry retention cap), so the
/// parsed document is the unit of memory. The periodic poll
/// tasks and the status/statistics reads can all arrive at
/// once after a fleet-wide reconnect; without a bound, that
/// burst holds one parsed history document per device in
/// memory and queues unbounded writers against SQLite's
/// single writer until the busy timeout drops entries
/// (measured in docs/sqlite-standalone.md: lost entries at
/// a synchronized 100-device round, memory exhaustion at
/// 500). Four permits keep parse parallelism while the
/// writer queue stays far inside the busy timeout; callers
/// beyond that wait with only the small raw entry held.
static STATS_STORE_PERMITS: std::sync::OnceLock<tokio::sync::Semaphore> =
    std::sync::OnceLock::new();

pub(crate) async fn store_device_stats(
    state: &AppState,
    device: &crate::store::DeviceRecord,
    raw_entries: &[Value],
) {
    if raw_entries.is_empty() {
        return;
    }
    let _permit = STATS_STORE_PERMITS
        .get_or_init(|| tokio::sync::Semaphore::new(4))
        .acquire()
        .await
        .expect("statistics store semaphore is never closed");
    let existing = state
        .store
        .get_doc(STATS_COLLECTION, &device.id)
        .await
        .ok()
        .flatten();
    let mut entries = match &existing {
        Some(doc) => doc
            .payload
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        None => Vec::new(),
    };
    // State riding the stats entry is mirrored onto the
    // device document so device reads (and the
    // organization summary) carry it without opening the
    // statistics history: the OP-09 self-upgrade audit
    // record, the ED-17 healing state, and the router
    // running state (`deviceStatus.state`, the fork's
    // field the summary counts as running devices).
    if let Some(latest) = raw_entries.last() {
        // Atomic read-modify-write: mirroring onto a loaded
        // snapshot and writing it back whole would resurrect
        // concurrent transitions (patch 106).
        let _ = state
            .store
            .mutate_device(&device.id, |device| {
                let mut changed = false;
                if let Some(obj) = device.payload.as_object_mut() {
                    for key in ["upgrade", "healing"] {
                        if let Some(value) = latest.get(key) {
                            if obj.get(key) != Some(value) {
                                obj.insert(key.to_string(), value.clone());
                                changed = true;
                            }
                        }
                    }
                    let running = latest
                        .get("state")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| {
                            latest
                                .get("running")
                                .and_then(Value::as_bool)
                                .map(|running| {
                                    if running { "running" } else { "stopped" }.to_string()
                                })
                        });
                    if let Some(running) = running {
                        let status = obj
                            .entry("deviceStatus".to_string())
                            .or_insert_with(|| json!({}));
                        if status.get("state").and_then(Value::as_str) != Some(running.as_str()) {
                            status["state"] = json!(running);
                            changed = true;
                        }
                    }
                }
                changed
            })
            .await;
        // Tunnel status (F7): the agent's per-tunnel
        // `status` report lands on the tunnel document
        // (the fork keeps it in memory and classifies
        // the summary from the document's `status`;
        // writing the report through is the durable
        // equivalent). Only tunnels this device
        // endpoints are touched, matched by tunnel
        // number within the organization.
        if let Some(tunnels) = latest.get("tunnel_stats").and_then(Value::as_object) {
            let reported: Vec<(i64, String)> = tunnels
                .iter()
                .filter_map(|(num, row)| {
                    Some((
                        num.parse::<i64>().ok()?,
                        row.get("status")?.as_str()?.to_string(),
                    ))
                })
                .collect();
            if !reported.is_empty() {
                if let Ok(docs) = state.store.list_docs("tunnels", &device.org_id, "").await {
                    for mut doc in docs {
                        let Some(num) = doc.payload.get("num").and_then(Value::as_i64) else {
                            continue;
                        };
                        let Some((_, status)) = reported
                            .iter()
                            .find(|(reported_num, _)| *reported_num == num)
                        else {
                            continue;
                        };
                        let endpoints = [doc.payload.get("deviceA"), doc.payload.get("deviceB")];
                        let mine = endpoints.iter().any(|endpoint| {
                            endpoint
                                .and_then(|value| {
                                    value
                                        .as_str()
                                        .or_else(|| value.get("_id").and_then(Value::as_str))
                                        .or_else(|| value.get("id").and_then(Value::as_str))
                                })
                                .is_some_and(|id| id == device.id)
                        });
                        if mine
                            && doc.payload.get("status").and_then(Value::as_str)
                                != Some(status.as_str())
                        {
                            doc.payload["status"] = json!(status);
                            let _ = state.store.replace_doc(&doc).await;
                        }
                    }
                }
            }
        }
    }
    entries.extend(convert_stats_entries(raw_entries));
    if entries.len() > 1000 {
        entries.drain(0..entries.len() - 1000);
    }
    let doc = DocRecord {
        collection: STATS_COLLECTION.to_string(),
        id: device.id.clone(),
        org_id: device.org_id.clone(),
        account_id: String::new(),
        payload: json!({
            "entries": entries,
            "lastRaw": raw_entries.last().cloned().unwrap_or(Value::Null),
        }),
    };
    let _ = if existing.is_some() {
        state.store.replace_doc(&doc).await
    } else {
        state.store.insert_doc(&doc).await
    };
}

/// The device's stored statistics entries.
async fn load_device_stats(state: &AppState, device: &crate::store::DeviceRecord) -> Vec<Value> {
    state
        .store
        .get_doc(STATS_COLLECTION, &device.id)
        .await
        .ok()
        .flatten()
        .and_then(|doc| {
            doc.payload
                .get("entries")
                .and_then(Value::as_array)
                .cloned()
        })
        .unwrap_or_default()
}

/// Takes one `get-device-stats` poll when connected and
/// stores the result (the statistics reads' data source).
pub(crate) async fn poll_device_stats(state: &AppState, device: &crate::store::DeviceRecord) {
    if !device_connected(state, device) {
        return;
    }
    if let Ok(message) = channel_message(
        state,
        device,
        json!({ "entity": "agent", "message": "get-device-stats", "params": {} }),
    )
    .await
    {
        if let Some(entries) = message.as_array() {
            store_device_stats(state, device, entries).await;
        }
    }
}

/// A time-range query value: seconds, or milliseconds when
/// the value is too large to be seconds.
fn parse_time_param(value: Option<&String>) -> Option<i64> {
    let parsed: i64 = value?.parse().ok()?;
    Some(if parsed > 100_000_000_000 {
        parsed / 1000
    } else {
        parsed
    })
}

fn stats_in_range(time: i64, start: Option<i64>, end: Option<i64>) -> bool {
    start.is_none_or(|s| time >= s) && end.is_none_or(|e| time <= e)
}

/// The fork's `queryDeviceStats` aggregation: one row per
/// timestamp, rates summed over the selected interfaces.
fn aggregate_stats(
    entries: &[Value],
    ifnum: Option<&str>,
    start: Option<i64>,
    end: Option<i64>,
) -> Value {
    let mut rows = Vec::new();
    for entry in entries {
        let time = entry.get("time").and_then(Value::as_i64).unwrap_or(0);
        if !stats_in_range(time, start, end) {
            continue;
        }
        let Some(stats) = entry.get("stats").and_then(Value::as_object) else {
            continue;
        };
        let selected: Vec<&Value> = match ifnum {
            Some(name) => match stats.get(&name.replace('.', ":")) {
                Some(counters) => vec![counters],
                None => continue,
            },
            None => stats.values().collect(),
        };
        let (mut rx_bps, mut tx_bps, mut rx_pps, mut tx_pps) = (0.0, 0.0, 0.0, 0.0);
        for counters in selected {
            rx_bps += counter(counters, "rx_bps");
            tx_bps += counter(counters, "tx_bps");
            rx_pps += counter(counters, "rx_pps");
            tx_pps += counter(counters, "tx_pps");
        }
        rows.push(json!({
            "time": time,
            "interface": ifnum.unwrap_or("All"),
            "rx_bps": rx_bps, "tx_bps": tx_bps,
            "rx_pps": rx_pps, "tx_pps": tx_pps,
        }));
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.get("time").and_then(Value::as_i64).unwrap_or(0)));
    json!(rows)
}

/// `GET /api/devices/{id}/tunnelstats` — the fork's
/// `queryDeviceTunnelStats` over the stored statistics.
pub async fn device_tunnelstats(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let tunnelnum = query.get("tunnelnum").map(String::as_str);
    let start = parse_time_param(query.get("startTime"));
    let end = parse_time_param(query.get("endTime"));
    let entries = load_device_stats(&s, &device).await;
    let mut rows = Vec::new();
    for entry in &entries {
        let time = entry.get("time").and_then(Value::as_i64).unwrap_or(0);
        if !stats_in_range(time, start, end) {
            continue;
        }
        let Some(tunnels) = entry.get("tunnels").and_then(Value::as_object) else {
            continue;
        };
        let selected: Vec<&Value> = match tunnelnum {
            Some(name) => match tunnels.get(name) {
                Some(counters) => vec![counters],
                None => continue,
            },
            None => tunnels.values().collect(),
        };
        if selected.is_empty() {
            continue;
        }
        let (mut rx_bps, mut tx_bps, mut rx_pps, mut tx_pps) = (0.0, 0.0, 0.0, 0.0);
        let (mut drop_rate, mut rtt) = (0.0_f64, 0.0_f64);
        let mut status: Option<Value> = None;
        for counters in selected {
            rx_bps += counter(counters, "rx_bps");
            tx_bps += counter(counters, "tx_bps");
            rx_pps += counter(counters, "rx_pps");
            tx_pps += counter(counters, "tx_pps");
            drop_rate = drop_rate.max(counter(counters, "drop_rate"));
            rtt = rtt.max(counter(counters, "rtt"));
            if let Some(value) = counters.get("status") {
                status = Some(match (status, value) {
                    (None, v) => v.clone(),
                    (Some(a), v) => {
                        if format!("{v}") < format!("{a}") {
                            v.clone()
                        } else {
                            a
                        }
                    }
                });
            }
        }
        rows.push(json!({
            "time": time,
            "interface": tunnelnum.unwrap_or("All"),
            "rx_bps": rx_bps, "tx_bps": tx_bps,
            "rx_pps": rx_pps, "tx_pps": tx_pps,
            "drop_rate": drop_rate, "rtt": rtt,
            "status": status.unwrap_or(Value::Null),
        }));
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.get("time").and_then(Value::as_i64).unwrap_or(0)));
    Ok(Json(json!(rows)).into_response())
}

// ----------------------------------------------------------------
// Cached live reads (BGP status, interface status): the fork
// keeps the last answer in its device-status cache and
// serves it when `getEdgeData` is not requested.
// ----------------------------------------------------------------

async fn load_cached(state: &AppState, key: &str) -> Option<Value> {
    state
        .store
        .get_doc(CACHE_COLLECTION, key)
        .await
        .ok()
        .flatten()
        .and_then(|doc| doc.payload.get("value").cloned())
}

async fn store_cached(
    state: &AppState,
    device: &crate::store::DeviceRecord,
    key: &str,
    value: &Value,
) {
    let existing = state
        .store
        .get_doc(CACHE_COLLECTION, key)
        .await
        .ok()
        .flatten();
    let doc = DocRecord {
        collection: CACHE_COLLECTION.to_string(),
        id: key.to_string(),
        org_id: device.org_id.clone(),
        account_id: String::new(),
        payload: json!({ "value": value }),
    };
    let _ = if existing.is_some() {
        state.store.replace_doc(&doc).await
    } else {
        state.store.insert_doc(&doc).await
    };
}

/// `GET /api/devices/{id}/bgp/status`.
pub async fn device_bgp_status(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    if let Some(version) = device
        .payload
        .get("versions")
        .and_then(|v| v.get("agent"))
        .and_then(Value::as_str)
    {
        let mut parts = version.split('.');
        let major: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let minor: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        if major < 6 || (major == 6 && minor < 3) {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Devices with a version lower than 6.3.X do not support the BGP status",
            ));
        }
    }
    let cache_key = format!("bgp:{}", device.id);
    if query.get("getEdgeData").map(String::as_str) != Some("true") {
        return Ok(Json(json!({
            "error": null, "deviceStatus": "unknown",
            "status": load_cached(&s, &cache_key).await.unwrap_or(Value::Null),
        }))
        .into_response());
    }
    if !device_connected(&s, &device) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Device must be connected when getEdgeData is set",
        ));
    }
    match channel_message(
        &s,
        &device,
        json!({ "entity": "agent", "message": "get-bgp-status" }),
    )
    .await
    {
        Ok(message) => {
            store_cached(&s, &device, &cache_key, &message).await;
            Ok(Json(json!({
                "error": null, "deviceStatus": "connected", "status": message,
            }))
            .into_response())
        }
        Err(ChannelFail::Rejected(_)) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to get BGP status",
        )),
        Err(ChannelFail::Unavailable) => {
            Ok(Json(json!({ "deviceStatus": "connected", "status": {} })).into_response())
        }
    }
}

/// Finds one interface of a device by the identifiers the
/// API can carry (`_id`, `devId` or `name`).
fn find_interface<'a>(
    device: &'a crate::store::DeviceRecord,
    interface_id: &str,
) -> Option<&'a Value> {
    device
        .payload
        .get("interfaces")
        .and_then(Value::as_array)?
        .iter()
        .find(|iface| {
            ["_id", "devId", "name"]
                .iter()
                .any(|key| iface.get(*key).and_then(Value::as_str) == Some(interface_id))
        })
}

/// The fork's default LTE interface status.
fn lte_default_status() -> Value {
    json!({
        "connectivity": false, "simStatus": "", "signals": {},
        "hardwareInfo": {}, "packetServiceState": {}, "phoneNumber": "",
        "systemInfo": {}, "defaultSettings": {}, "pinState": {},
        "connectionState": "", "registrationNetworkState": {},
        "state": null, "sim": {},
    })
}

/// `GET /api/devices/{id}/interfaces/{interfaceId}/status` —
/// defined by the fork for LTE and WiFi interfaces only.
pub async fn device_interface_status(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, interface_id)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let iface = find_interface(&device, &interface_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Device or Interface not found"))?;
    let (verb, default_status) = match iface.get("deviceType").and_then(Value::as_str) {
        Some("lte") => ("get-lte-info", lte_default_status()),
        Some("wifi") => (
            "get-wifi-info",
            json!({ "clients": [], "accessPointStatus": false }),
        ),
        _ => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Status request is supported for WiFi or LTE interfaces",
            ))
        }
    };
    let cache_key = format!("ifstatus:{}:{}", device.id, interface_id);
    if query.get("getEdgeData").map(String::as_str) != Some("true") {
        return Ok(Json(json!({
            "error": null, "deviceStatus": "unknown",
            "status": load_cached(&s, &cache_key).await.unwrap_or(Value::Null),
        }))
        .into_response());
    }
    if !device_connected(&s, &device) {
        return Ok(Json(json!({
            "error": null, "deviceStatus": "disconnected", "status": default_status,
        }))
        .into_response());
    }
    let dev_id = iface.get("devId").cloned().unwrap_or(json!(""));
    match channel_message(
        &s,
        &device,
        json!({ "entity": "agent", "message": verb, "params": { "dev_id": dev_id } }),
    )
    .await
    {
        Ok(message) => {
            store_cached(&s, &device, &cache_key, &message).await;
            Ok(Json(json!({
                "error": null, "deviceStatus": "connected", "status": message,
            }))
            .into_response())
        }
        Err(ChannelFail::Rejected(_)) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to get interface status",
        )),
        Err(ChannelFail::Unavailable) => Ok(Json(json!({
            "deviceStatus": "connected", "status": default_status,
        }))
        .into_response()),
    }
}

/// `POST /api/devices/{id}/interfaces/{interfaceId}/action` —
/// the fork defines actions for LTE interfaces (`reset`,
/// `pin`); other interface types fail its validation.
pub async fn device_interface_action(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path((id, interface_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let device = visible_device(&s, &user, &id).await?;
    let iface = find_interface(&device, &interface_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Device or Interface not found"))?;
    if iface.get("deviceType").and_then(Value::as_str) != Some("lte") {
        if iface.get("deviceType").and_then(Value::as_str) == Some("wifi") {
            // The fork validates WiFi operations but defines
            // no agent action for them.
            return Ok(Json(json!({ "deviceStatus": "connected", "error": null })).into_response());
        }
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "You can't perform requested operation for this interface",
        ));
    }
    let op = body.get("op").and_then(Value::as_str).unwrap_or("");
    let mut params = body.get("params").cloned().unwrap_or(json!({}));
    if let Some(obj) = params.as_object_mut() {
        obj.insert(
            "dev_id".to_string(),
            iface.get("devId").cloned().unwrap_or(json!("")),
        );
    }
    match op {
        "reset" => {
            // The fork queues a `reset-lte` job in the
            // device's job queue (Kue, consumed by the
            // broker): the job — title, the agent task and
            // the response data the fork keeps on the job —
            // is recorded, the caller is answered at once
            // with the plain connected envelope, and the
            // queue processor
            // (`device_api::dispatch_queued_jobs`) delivers
            // the task when the device is connected:
            // promptly if it already is, on its next
            // connection otherwise.
            let job = DocRecord {
                collection: "jobs".to_string(),
                id: auth::new_id(),
                org_id: device.org_id.clone(),
                account_id: String::new(),
                payload: json!({
                    "title": "Reset LTE modem",
                    "device": device.id,
                    "method": "reset-lte",
                    "status": "pending",
                    "task": {
                        "entity": "agent",
                        "message": "reset-lte",
                        "params": params,
                    },
                    "response": {
                        "method": "reset-lte",
                        "data": {
                            "device": device.id,
                            "org": device.org_id,
                            "shouldUpdateTunnel": false,
                        },
                    },
                }),
            };
            s.store.insert_doc(&job).await.map_err(internal_error)?;
            if device_connected(&s, &device) {
                let queue_state = s.clone();
                let queue_device = device.clone();
                tokio::spawn(async move {
                    crate::device_api::dispatch_queued_jobs(&queue_state, &queue_device).await;
                });
            }
            Ok(Json(json!({ "deviceStatus": "connected", "error": null })).into_response())
        }
        "pin" => {
            if !device_connected(&s, &device) {
                return Ok(
                    Json(json!({ "error": null, "deviceStatus": "disconnected" })).into_response(),
                );
            }
            match channel_message(
                &s,
                &device,
                json!({ "entity": "agent", "message": "modify-lte-pin", "params": params }),
            )
            .await
            {
                Ok(_) => {
                    Ok(Json(json!({ "deviceStatus": "connected", "error": null })).into_response())
                }
                Err(ChannelFail::Rejected(message)) => {
                    Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, &message))
                }
                Err(ChannelFail::Unavailable) => {
                    Ok(Json(json!({ "deviceStatus": "connected" })).into_response())
                }
            }
        }
        _ => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "You can't perform requested operation for this interface",
        )),
    }
}

/// `DELETE /api/jobs` — removes the organization's job
/// records.
pub async fn clear_jobs(State(s): State<Arc<AppState>>, h: HeaderMap) -> ApiResult<Response> {
    let (_u, org_id, _a) = scoped(&s, &h, Scope::Org).await?;
    s.store
        .delete_docs("jobs", &org_id)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::OK.into_response())
}

/// `GET /api/tokens/{id}`.
pub async fn get_token(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let token = s
        .store
        .list_tokens(&user.account_id)
        .await
        .map_err(internal_error)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Token not found"))?;
    let mut out = token.payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.insert("_id".to_string(), json!(token.id));
        obj.insert("org".to_string(), json!(token.org_id));
    }
    Ok(Json(out).into_response())
}

/// `DELETE /api/devices` — bulk delete; the body carries
/// `{ids: [...]}` (a bare array is also accepted).
pub async fn delete_devices_bulk(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    Json(b): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&s, &h).await?;
    let ids: Vec<String> = match &b {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        Value::Object(obj) => obj
            .get("ids")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    // Validate first (finding F54): every named device
    // must exist and be free of active tunnels before
    // any deletion, so a refused bulk delete removes
    // nothing instead of stopping part-way.
    let mut devices = Vec::new();
    for id in &ids {
        let device = visible_device(&s, &user, id).await?;
        guard_device_delete(&s, &device).await?;
        devices.push(device);
    }
    for device in &devices {
        s.store
            .delete_device(&device.id)
            .await
            .map_err(internal_error)?;
    }
    Ok(StatusCode::OK.into_response())
}

#[cfg(test)]
mod stats_conversion_tests {
    use super::*;

    #[test]
    fn deltas_become_rates_and_entry_state_is_retained() {
        // F7: the agent reports per-period deltas; the
        // stored rates are delta / period (byte rates in
        // the `rx_bps` fields), tunnel quality fields
        // ride along, and healing/wan_monitoring/health
        // are retained instead of dropped.
        let raw = vec![json!({
            "utc": 1_700_000_000,
            "period": 30.0,
            "stats": {
                "pci:0000:00:08.0": {
                    "rx_bytes": 3000, "rx_pkts": 30,
                    "tx_bytes": 6000, "tx_pkts": 60,
                }
            },
            "tunnel_stats": {
                "1": {
                    "rx_bytes": 1500, "rx_pkts": 15,
                    "tx_bytes": 3000, "tx_pkts": 30,
                    "status": "up", "rtt": 12.0, "drop_rate": 2.5,
                }
            },
            "healing": { "policies": { "p1": { "attempts": 1 } }, "events": [] },
            "wan_monitoring": { "pci:0000:00:08.0": { "connected": true } },
            "health": { "cpu": 10 },
        })];
        let converted = convert_stats_entries(&raw);
        assert_eq!(converted.len(), 1);
        let entry = &converted[0];
        assert_eq!(entry["time"], json!(1_700_000_000));
        assert_eq!(entry["stats"]["pci:0000:00:08:0"]["rx_bps"], json!(100.0));
        assert_eq!(entry["stats"]["pci:0000:00:08:0"]["tx_pps"], json!(2.0));
        assert_eq!(entry["tunnels"]["1"]["rx_bps"], json!(50.0));
        assert_eq!(entry["tunnels"]["1"]["status"], json!("up"));
        assert_eq!(entry["tunnels"]["1"]["rtt"], json!(12.0));
        assert_eq!(entry["healing"]["policies"]["p1"]["attempts"], json!(1));
        assert_eq!(
            entry["wan_monitoring"]["pci:0000:00:08.0"]["connected"],
            json!(true)
        );
        assert_eq!(entry["health"]["cpu"], json!(10));
    }

    #[test]
    fn zero_period_stores_zero_rates_not_nan() {
        let raw = vec![json!({
            "utc": 10,
            "period": 0,
            "stats": { "eth0": { "rx_bytes": 100, "rx_pkts": 1, "tx_bytes": 100, "tx_pkts": 1 } },
            "tunnel_stats": {},
        })];
        let converted = convert_stats_entries(&raw);
        assert_eq!(converted[0]["stats"]["eth0"]["rx_bps"], json!(0.0));
    }
}
