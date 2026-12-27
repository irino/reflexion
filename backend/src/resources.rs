// SPDX-License-Identifier: Apache-2.0
//! Resource endpoints: organizations, members, registration
//! tokens and the (still empty) device list — the post-login
//! surface the Phase 2 frontend exercises first.
//!
//! Behavioural notes, from the measured Node backends:
//! - Organization creation and selection answer **201** and return
//!   a rotated JWT in the `Refresh-JWT` header; creation also makes
//!   the organization the user's default.
//! - `GET /api/devices`, `GET /api/members` and friends fail with
//!   HTTP 500 while the user has no default organization.
//! - Organization creation on the Node backend depends on a seeded
//!   `Default notifications settings` document (a missing seed is
//!   the measured `reading 'rules'` 500). That dependency is an
//!   artifact of the Node implementation, not of the API contract,
//!   so this backend creates organizations atomically without it.

use crate::app::{api_error, authenticate, internal_error, AppState};
use crate::auth;
use crate::store::{MemberRecord, OrganizationRecord, TokenRecord, UserRecord};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type ApiResult<T> = Result<T, (StatusCode, Json<Value>)>;

/// Loads the caller's user record.
pub(crate) async fn current_user(state: &AppState, headers: &HeaderMap) -> ApiResult<UserRecord> {
    let claims = authenticate(state, headers)?;
    state
        .store
        .get_user_by_id(&claims.user_id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::UNAUTHORIZED, "Invalid token"))
}

/// The user's default organization id, if one is selected.
pub(crate) fn default_org(user: &UserRecord) -> Option<String> {
    user.payload
        .get("defaultOrg")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The organizations a read may aggregate over, mirroring the
/// fork's membership resolution (utils/membershipUtils): the
/// selected organization when there is one, otherwise every
/// organization the user is a member of (possibly none, in
/// which case reads return empty results rather than an
/// error). Writes keep requiring a selected organization.
pub(crate) async fn read_org_ids(state: &AppState, user: &UserRecord) -> Vec<String> {
    if let Some(org_id) = default_org(user) {
        return vec![org_id];
    }
    state
        .store
        .member_org_ids(&user.id)
        .await
        .unwrap_or_default()
}

/// Sets the user's default organization and persists it.
async fn set_default_org(
    state: &AppState,
    user: &mut UserRecord,
    org_id: Option<&str>,
) -> ApiResult<()> {
    if let Some(obj) = user.payload.as_object_mut() {
        match org_id {
            Some(id) => {
                obj.insert("defaultOrg".to_string(), json!(id));
            }
            None => {
                obj.remove("defaultOrg");
            }
        }
    }
    state.store.update_user(user).await.map_err(internal_error)
}

/// Renders an organization document (`_id`, `name`, payload fields).
fn org_doc(org: &OrganizationRecord) -> Value {
    let mut doc = org.payload.clone();
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("_id".to_string(), json!(org.id));
        obj.insert("name".to_string(), json!(org.name));
        obj.insert("account".to_string(), json!(org.account_id));
    }
    doc
}

/// Issues the rotated access token returned by organization
/// creation/selection and attaches it to the response.
fn with_rotated_token(state: &AppState, user: &UserRecord, org: &OrganizationRecord) -> Response {
    let mut response = (StatusCode::CREATED, Json(org_doc(org))).into_response();
    let account_name = String::new();
    if let Ok(token) = auth::issue_access_token(
        &state.config.user_token_secret(),
        &user.id,
        &user.username,
        user.payload
            .get("admin")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        Some(org.id.clone()),
        Some(org.name.clone()),
        Some(user.account_id.clone()),
        Some(account_name).filter(|name| !name.is_empty()),
        state.config.user_token_expiration(),
    ) {
        if let Ok(value) = token.parse() {
            response.headers_mut().insert("Refresh-JWT", value);
        }
    }
    response
}

/// `GET /api/organizations` — the account's organizations.
pub async fn list_organizations(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let orgs = state
        .store
        .list_organizations(&user.account_id)
        .await
        .map_err(internal_error)?;
    let docs: Vec<Value> = orgs.iter().map(org_doc).collect();
    Ok(Json(json!(docs)).into_response())
}

/// Organization creation payload (golden master
/// `OrganizationRequest`; `group` is required by the backend).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateOrgBody {
    /// Organization name.
    pub name: String,
    /// Group name.
    pub group: String,
}

/// `POST /api/organizations` — creates an organization, makes the
/// caller a member and the organization their default.
#[utoipa::path(
    post,
    path = "/organizations",
    tag = "organizations",
    security(("bearerAuth" = [])),
    request_body = CreateOrgBody,
    responses(
        (status = 201, description = "The created organization document (free-form document)", body = serde_json::Value),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn create_organization(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateOrgBody>,
) -> ApiResult<Response> {
    let mut user = current_user(&state, &headers).await?;
    let org = OrganizationRecord {
        id: auth::new_id(),
        account_id: user.account_id.clone(),
        name: body.name.clone(),
        payload: json!({ "name": body.name, "group": body.group }),
    };
    state
        .store
        .insert_organization(&org)
        .await
        .map_err(internal_error)?;
    state
        .store
        .insert_member(&MemberRecord {
            id: auth::new_id(),
            org_id: org.id.clone(),
            user_id: user.id.clone(),
            payload: json!({ "role": "admin", "group": body.group }),
        })
        .await
        .map_err(internal_error)?;
    set_default_org(&state, &mut user, Some(&org.id)).await?;
    Ok(with_rotated_token(&state, &user, &org))
}

/// Organization selection payload.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SelectOrgBody {
    /// Organization id to make the default.
    pub org: String,
}

/// `POST /api/organizations/select` — makes an existing
/// organization the caller's default.
#[utoipa::path(
    post,
    path = "/organizations/select",
    tag = "organizations",
    security(("bearerAuth" = [])),
    request_body = SelectOrgBody,
    responses(
        (status = 201, description = "The selected organization document, with a rotated JWT in the Refresh-JWT header", body = serde_json::Value),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
        (status = 404, description = "Organization not found", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn select_organization(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SelectOrgBody>,
) -> ApiResult<Response> {
    let mut user = current_user(&state, &headers).await?;
    let org = state
        .store
        .get_organization(&body.org)
        .await
        .map_err(internal_error)?
        .filter(|org| org.account_id == user.account_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Organization not found"))?;
    set_default_org(&state, &mut user, Some(&org.id)).await?;
    Ok(with_rotated_token(&state, &user, &org))
}

/// `GET /api/organizations/summary` — dashboard counters for the
/// default organization.
#[utoipa::path(
    get,
    path = "/organizations/summary",
    tag = "organizations",
    security(("bearerAuth" = [])),
    responses(
        (status = 200, description = "Device/tunnel counters across the caller's organizations", body = crate::openapi::OrganizationSummaryResponse),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn organization_summary(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let org_ids = read_org_ids(&state, &user).await;
    let mut devices = Vec::new();
    for org_id in &org_ids {
        devices.extend(
            state
                .store
                .list_devices(org_id)
                .await
                .map_err(internal_error)?,
        );
    }
    let total = devices.len();
    let approved = devices
        .iter()
        .filter(|d| d.payload.get("isApproved").and_then(Value::as_bool) == Some(true))
        .count();
    let connected_ids: std::collections::HashSet<&str> = devices
        .iter()
        .filter(|d| d.payload.get("isConnected").and_then(Value::as_bool) == Some(true))
        .map(|d| d.id.as_str())
        .collect();
    let connected = connected_ids.len();
    // Running: the router state the statistics poll
    // mirrors onto the device document
    // (`deviceStatus.state`, F7) — the fork counts the
    // same field. Before patch 90 this was a fixed 0.
    let running = devices
        .iter()
        .filter(|d| {
            d.payload
                .get("deviceStatus")
                .and_then(|status| status.get("state"))
                .and_then(Value::as_str)
                == Some("running")
        })
        .count();
    // Tunnels: the fork's classification over active
    // tunnels — unknown when an endpoint device is not
    // connected, pending while the tunnel is pending,
    // connected when its reported status is `up`,
    // notConnected otherwise. `warning` (this backend's
    // older field name) carries the notConnected count.
    let (mut t_connected, mut t_not_connected, mut t_pending, mut t_unknown) = (0, 0, 0, 0);
    let mut t_total = 0usize;
    for org_id in &org_ids {
        let tunnels = state
            .store
            .list_docs("tunnels", org_id, "")
            .await
            .map_err(internal_error)?;
        for tunnel in tunnels
            .iter()
            .filter(|t| t.payload.get("isActive").and_then(Value::as_bool) == Some(true))
        {
            t_total += 1;
            let endpoint_id = |key: &str| -> Option<String> {
                let value = tunnel.payload.get(key)?;
                value
                    .as_str()
                    .or_else(|| value.get("_id").and_then(Value::as_str))
                    .or_else(|| value.get("id").and_then(Value::as_str))
                    .map(str::to_string)
            };
            let endpoints: Vec<String> = ["deviceA", "deviceB"]
                .iter()
                .filter_map(|key| endpoint_id(key))
                .collect();
            if endpoints
                .iter()
                .any(|id| !connected_ids.contains(id.as_str()))
            {
                t_unknown += 1;
            } else if tunnel.payload.get("isPending").and_then(Value::as_bool) == Some(true) {
                t_pending += 1;
            } else if tunnel.payload.get("status").and_then(Value::as_str) == Some("up") {
                t_connected += 1;
            } else {
                t_not_connected += 1;
            }
        }
    }
    // Traffic: monthly byte totals integrated from the
    // stored per-interface rates (the golden master's
    // `OrganizationTraffic` shape). Each entry's summed
    // rx+tx byte rate is integrated over the gap to the
    // next entry, capped at ten poll periods so a
    // long-offline device does not accrue phantom
    // traffic; the retention cap (1000 entries) bounds
    // how far back this can see, so older months are
    // absent rather than estimated.
    let poll_secs = state.config.stats_poll_period().as_secs_f64();
    let mut months: std::collections::BTreeMap<i64, (f64, std::collections::HashSet<String>)> =
        std::collections::BTreeMap::new();
    for org_id in &org_ids {
        let docs = state
            .store
            .list_docs("devicestats", org_id, "")
            .await
            .map_err(internal_error)?;
        for doc in &docs {
            let Some(entries) = doc.payload.get("entries").and_then(Value::as_array) else {
                continue;
            };
            for pair in entries.windows(2) {
                let (entry, next) = (&pair[0], &pair[1]);
                let (Some(time), Some(next_time)) = (
                    entry.get("time").and_then(Value::as_i64),
                    next.get("time").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                let gap = (next_time - time) as f64;
                if gap <= 0.0 {
                    continue;
                }
                let rate: f64 = entry
                    .get("stats")
                    .and_then(Value::as_object)
                    .map(|ifaces| {
                        ifaces
                            .values()
                            .map(|counters| {
                                counters
                                    .get("rx_bps")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.0)
                                    + counters
                                        .get("tx_bps")
                                        .and_then(Value::as_f64)
                                        .unwrap_or(0.0)
                            })
                            .sum()
                    })
                    .unwrap_or(0.0);
                if rate <= 0.0 {
                    continue;
                }
                let slot = months.entry(month_start_ms(time)).or_default();
                slot.0 += rate * gap.min(poll_secs * 10.0);
                slot.1.insert(doc.id.clone());
            }
        }
    }
    let traffic: Vec<Value> = months
        .into_iter()
        .map(|(month, (bytes, device_ids))| {
            json!({
                "month": month,
                "bytes": bytes.round() as i64,
                "deviceCount": device_ids.len(),
            })
        })
        .collect();
    Ok(Json(json!({
        "devices": { "connected": connected, "approved": approved, "running": running, "warning": 0, "total": total },
        "tunnels": {
            "connected": t_connected,
            "notConnected": t_not_connected,
            "pending": t_pending,
            "warning": t_not_connected,
            "unknown": t_unknown,
            "active": t_total,
            "total": t_total,
        },
        "traffic": traffic,
    }))
    .into_response())
}

/// The UTC month start (unix milliseconds) containing
/// `time` (unix seconds), for the summary's monthly
/// traffic buckets. Civil-date conversion after Howard
/// Hinnant's algorithm; no timezone database involved.
fn month_start_ms(time: i64) -> i64 {
    let days = time.div_euclid(86_400);
    // Civil from days (epoch 1970-01-01).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    // Days from civil for (year, month, 1).
    let y_adj = if month <= 2 { year - 1 } else { year };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400_000
}

/// `GET /api/organizations/{id}`.
pub async fn get_organization(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let org = state
        .store
        .get_organization(&id)
        .await
        .map_err(internal_error)?
        .filter(|org| org.account_id == user.account_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Organization not found"))?;
    Ok(Json(org_doc(&org)).into_response())
}

/// `DELETE /api/organizations/{id}`.
pub async fn delete_organization(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let mut user = current_user(&state, &headers).await?;
    let org = state
        .store
        .get_organization(&id)
        .await
        .map_err(internal_error)?
        .filter(|org| org.account_id == user.account_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Organization not found"))?;
    state
        .store
        .delete_organization(&org.id)
        .await
        .map_err(internal_error)?;
    if default_org(&user).as_deref() == Some(org.id.as_str()) {
        set_default_org(&state, &mut user, None).await?;
    }
    Ok(StatusCode::OK.into_response())
}

/// `PUT /api/organizations/{id}`.
pub async fn update_organization(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let mut org = state
        .store
        .get_organization(&id)
        .await
        .map_err(internal_error)?
        .filter(|org| org.account_id == user.account_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Organization not found"))?;
    if let Some(name) = body.get("name").and_then(Value::as_str) {
        org.name = name.to_string();
    }
    if let Some(obj) = org.payload.as_object_mut() {
        if let Some(fields) = body.as_object() {
            for (key, value) in fields {
                if key != "_id" {
                    obj.insert(key.clone(), value.clone());
                }
            }
        }
    }
    state
        .store
        .update_organization(&org)
        .await
        .map_err(internal_error)?;
    Ok(Json(org_doc(&org)).into_response())
}

/// Role grantable by a member invitation (the fork's
/// `MemberRequest.userRole` enum). Schema-only type: the
/// wire value is carried as a string and validated and
/// mapped by `resolve_invitation`, so an invalid value
/// earns the fork's own 400 message instead of a bare
/// deserialization error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MemberRole {
    /// Account owner (account scope only).
    Owner,
    /// Manager.
    Manager,
    /// Viewer.
    Viewer,
}

/// What an invitation's role applies to (the fork's
/// `MemberRequest.userPermissionTo` enum); see
/// [`MemberRole`] for why this is a schema-only type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MemberPermissionTo {
    /// The whole account.
    Account,
    /// One group of organizations.
    Group,
    /// One organization.
    Organization,
}

/// Member creation (invite) payload: the fork's
/// `MemberRequest` invitation shape (adopted by the
/// maintainer decision recorded in
/// `docs/golden-master-decisions.md`, patch 50), plus the
/// backend's legacy fields. The address is the fork's
/// `email`; `username` and `user_email` remain accepted as
/// aliases. The free-form `role`/`group` predate the
/// invitation shape and are still honoured when no
/// invitation fields are sent (the pre-patch-50 contract);
/// when invitation fields are sent, they win, as in the
/// fork.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct CreateMemberBody {
    /// Invited user's e-mail address.
    #[serde(default, rename = "email", alias = "username", alias = "user_email")]
    pub email: Option<String>,
    /// Identifier of an existing user to link when the
    /// address itself is unknown (the fork's `userId`; the
    /// fork's POST resolves by address and carries the
    /// field for its PUT — this backend also honours it
    /// as a link hint).
    #[serde(default, rename = "userId")]
    pub user_id: Option<String>,
    /// Invited user's first name.
    #[serde(default, rename = "userFirstName")]
    pub user_first_name: Option<String>,
    /// Invited user's last name.
    #[serde(default, rename = "userLastName")]
    pub user_last_name: Option<String>,
    /// Invited user's job title.
    #[serde(default, rename = "userJobTitle")]
    pub user_job_title: Option<String>,
    /// What the granted role applies to.
    #[serde(default, rename = "userPermissionTo")]
    #[schema(value_type = MemberPermissionTo)]
    pub user_permission_to: Option<String>,
    /// The entity the granted role applies to: an
    /// organization id, a group name, or the account id,
    /// per `userPermissionTo`.
    #[serde(default, rename = "userEntity")]
    pub user_entity: Option<String>,
    /// Role to grant; validated and mapped onto the stored
    /// member role by `resolve_invitation`.
    #[serde(default, rename = "userRole")]
    #[schema(value_type = MemberRole)]
    pub user_role: Option<String>,
    /// Legacy free-form role (pre-invitation contract).
    #[serde(default)]
    pub role: Option<Value>,
    /// Legacy free-form group (pre-invitation contract).
    #[serde(default)]
    pub group: Option<Value>,
}

/// A validated invitation grant: the permission target,
/// the role as stored on the membership, and the entity
/// the grant applies to.
struct Invitation {
    /// `account`, `group` or `organization`.
    to: &'static str,
    /// The stored member role: `owner`, `manager` or
    /// `viewer`.
    role: &'static str,
    /// The entity the grant applies to.
    entity: String,
}

/// Validates the invitation fields of a member creation
/// request the way the fork does (`checkMemberParameters`
/// and `validatePermissionCombination` in the fork's
/// `MembersService.js` / `models/membership.js`). Returns
/// `Ok(None)` for a legacy-shaped request (neither
/// `userRole` nor `userPermissionTo` given — empty strings
/// count as absent, as the fork's truthiness checks do)
/// and `Ok(Some(..))` for a complete, valid invitation;
/// a partially given or invalid invitation is a 400 with
/// the fork's own message, never a silent default.
///
/// The role mapping is the identity on the fork's role
/// names: this backend stores member roles as plain
/// strings (its own values are `admin` for an
/// organization's creator and `user` for the legacy
/// default), so invitation-created memberships carry the
/// fork's `owner` / `manager` / `viewer` verbatim. The
/// fork's per-target permission bitmasks
/// (`preDefinedPermissions`) have no equivalent here —
/// this backend does not derive authorization from member
/// roles — so no permission set is stored.
fn resolve_invitation(body: &CreateMemberBody) -> ApiResult<Option<Invitation>> {
    /// The field's value when given and non-empty (the
    /// fork's truthiness checks treat an empty string as
    /// absent).
    fn present(value: &Option<String>) -> Option<&str> {
        value.as_deref().filter(|v| !v.is_empty())
    }
    let role = present(&body.user_role);
    let to = present(&body.user_permission_to);
    if role.is_none() && to.is_none() {
        return Ok(None);
    }
    let entity = present(&body.user_entity);
    let (Some(role), Some(to), Some(entity)) = (role, to, entity) else {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Invitation Fields Error",
        ));
    };
    let role = match role {
        "owner" => "owner",
        "manager" => "manager",
        "viewer" => "viewer",
        _ => return Err(api_error(StatusCode::BAD_REQUEST, "Illegal role")),
    };
    let to = match to {
        "account" => "account",
        "group" => "group",
        "organization" => "organization",
        _ => {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Invalid permission target",
            ))
        }
    };
    if to != "account" && role == "owner" {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Illegal permission combination",
        ));
    }
    Ok(Some(Invitation {
        to,
        role,
        entity: entity.to_string(),
    }))
}

/// `firstName lastName` from a user-shaped payload (empty
/// when neither is recorded).
fn payload_display_name(payload: &Value) -> String {
    let first = payload
        .get("firstName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let last = payload
        .get("lastName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    format!("{first} {last}").trim().to_string()
}

/// `POST /api/members` — adds a member, in the fork's
/// invitation shape or the backend's legacy shape. An
/// existing account user is linked; an unknown address
/// creates an invited membership (the fork sends an
/// invitation e-mail, which the log mailer records).
#[utoipa::path(
    post,
    path = "/members",
    tag = "members",
    security(("bearerAuth" = [])),
    request_body = CreateMemberBody,
    responses(
        (status = 201, description = "The created membership, in the backends' flattened join shape (free-form document)", body = serde_json::Value),
        (status = 400, description = "User email is required, or the invitation fields are invalid (the fork's invitation validation)", body = crate::openapi::ErrorBody),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn create_member(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateMemberBody>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let Some(default_org_id) = default_org(&user) else {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Organization not selected",
        ));
    };
    let username = body.email.clone().unwrap_or_default();
    if username.is_empty() {
        return Err(api_error(StatusCode::BAD_REQUEST, "User email is required"));
    }
    let invitation = resolve_invitation(&body)?;
    if invitation.is_some() && user.username == username {
        // The fork rejects inviting yourself (with a 500;
        // a 400 is this backend's validation status).
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "You can not add yourself",
        ));
    }
    // Resolve the membership's organization and group from
    // the grant, as the fork's getMembershipQueryParams
    // does: an organization grant names its organization,
    // a group grant names its group; an account grant and
    // the legacy shape live on the caller's default
    // organization.
    let (org_id, group): (String, Value) = match &invitation {
        Some(grant) if grant.to == "organization" => {
            let org = state
                .store
                .get_organization(&grant.entity)
                .await
                .map_err(internal_error)?
                .filter(|org| org.account_id == user.account_id)
                .ok_or_else(|| {
                    api_error(
                        StatusCode::BAD_REQUEST,
                        "No sufficient permissions for this operation",
                    )
                })?;
            (org.id, json!(""))
        }
        Some(grant) if grant.to == "group" => (default_org_id.clone(), json!(grant.entity)),
        Some(_) => (default_org_id.clone(), json!("")),
        None => (
            default_org_id.clone(),
            body.group.clone().unwrap_or(json!("default")),
        ),
    };
    // Resolve the member's user: by address first (the
    // fork's order), then by the `userId` link hint; an
    // address nobody owns becomes an invited membership.
    let existing = state
        .store
        .get_user_by_username(&username)
        .await
        .map_err(internal_error)?;
    let linked = match existing {
        Some(found) => Some(found),
        None => match body.user_id.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => state
                .store
                .get_user_by_id(id)
                .await
                .map_err(internal_error)?
                .filter(|found| found.account_id == user.account_id),
            None => None,
        },
    };
    let (member_user_id, invited) = match &linked {
        Some(found) => (found.id.clone(), false),
        None => (auth::new_id(), true),
    };
    if let Some(grant) = &invitation {
        // The fork refuses a second role for the same user
        // at the same resource level. A member row without
        // a recorded target is a legacy organization
        // membership of this organization; an invited row
        // is matched by its recorded address.
        let members = state
            .store
            .list_members(&org_id)
            .await
            .map_err(internal_error)?;
        let duplicate = members.iter().any(|member| {
            let same_person = member.user_id == member_user_id
                || member.payload.get("email").and_then(Value::as_str) == Some(username.as_str());
            if !same_person {
                return false;
            }
            let member_to = member
                .payload
                .get("to")
                .and_then(Value::as_str)
                .unwrap_or("organization");
            match grant.to {
                "organization" => member_to == "organization",
                "group" => {
                    member_to == "group"
                        && member.payload.get("group").and_then(Value::as_str)
                            == Some(grant.entity.as_str())
                }
                _ => member_to == "account",
            }
        });
        if duplicate {
            // The fork's message, with the target filled in.
            let message = match grant.to {
                "account" => {
                    "This user already has a role in this account, please delete or edit the existing role."
                }
                "group" => {
                    "This user already has a role in this group, please delete or edit the existing role."
                }
                _ => {
                    "This user already has a role in this organization, please delete or edit the existing role."
                }
            };
            return Err(api_error(StatusCode::BAD_REQUEST, message));
        }
    }
    let mut payload = serde_json::Map::new();
    payload.insert(
        "role".to_string(),
        match &invitation {
            Some(grant) => json!(grant.role),
            None => body.role.clone().unwrap_or(json!("user")),
        },
    );
    payload.insert("group".to_string(), group);
    payload.insert("invited".to_string(), json!(invited));
    if let Some(grant) = &invitation {
        payload.insert("to".to_string(), json!(grant.to));
    }
    if invited {
        // An invited member has no user row to carry the
        // profile the invitation supplied; keep it on the
        // membership, under the user document's own key
        // names, so the member list can render it. (The
        // fork instead creates an unverified user with
        // these fields; this backend's invited membership
        // stays user-less until the address registers.)
        payload.insert("email".to_string(), json!(username));
        for (key, value) in [
            ("firstName", &body.user_first_name),
            ("lastName", &body.user_last_name),
            ("jobTitle", &body.user_job_title),
        ] {
            if let Some(value) = value.as_deref().filter(|v| !v.is_empty()) {
                payload.insert(key.to_string(), json!(value));
            }
        }
    }
    let member = crate::store::MemberRecord {
        id: auth::new_id(),
        org_id: org_id.clone(),
        user_id: member_user_id,
        payload: Value::Object(payload),
    };
    state
        .store
        .insert_member(&member)
        .await
        .map_err(internal_error)?;
    let org = state
        .store
        .get_organization(&org_id)
        .await
        .map_err(internal_error)?;
    let user_name = match &linked {
        Some(found) => payload_display_name(&found.payload),
        None => payload_display_name(&member.payload),
    };
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "_id": member.id,
            "user__id": member.user_id,
            "user_name": user_name,
            "user_email": username,
            "to": username,
            "role": member.payload.get("role").cloned().unwrap_or(Value::Null),
            "group": member.payload.get("group").cloned().unwrap_or(Value::Null),
            "organization__id": org_id,
            "organization_name": org.map(|o| o.name).unwrap_or_default(),
        })),
    )
        .into_response())
}

/// `GET /api/members` — memberships of the default organization,
/// in the backends' flattened join shape.
pub async fn list_members(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let org_ids = read_org_ids(&state, &user).await;
    let mut docs = Vec::new();
    for org_id in &org_ids {
        let org = state
            .store
            .get_organization(org_id)
            .await
            .map_err(internal_error)?;
        let members = state
            .store
            .list_members(org_id)
            .await
            .map_err(internal_error)?;
        for member in &members {
            let member_user = state
                .store
                .get_user_by_id(&member.user_id)
                .await
                .map_err(internal_error)?;
            let (name, email) = match &member_user {
                Some(u) => (payload_display_name(&u.payload), u.username.clone()),
                // An invited member has no user row; its
                // payload carries the profile and address
                // the invitation supplied (see create_member).
                None => (
                    payload_display_name(&member.payload),
                    member
                        .payload
                        .get("email")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                ),
            };
            docs.push(json!({
                "_id": member.id,
                "user__id": member.user_id,
                "user_name": name,
                "user_email": email,
                "to": email,
                "role": member.payload.get("role").cloned().unwrap_or(Value::Null),
                "group": member.payload.get("group").cloned().unwrap_or(Value::Null),
                "organization__id": org_id,
                "organization_name": org.as_ref().map(|o| o.name.clone()).unwrap_or_default(),
            }));
        }
    }
    Ok(Json(json!(docs)).into_response())
}

/// `DELETE /api/members/{id}`.
pub async fn delete_member(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let _user = current_user(&state, &headers).await?;
    state
        .store
        .delete_member(&id)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::OK.into_response())
}

/// The device-token signing secret from the configuration.
pub(crate) fn device_secret(config: &crate::config::Config) -> String {
    config.device_token_secret()
}

/// The broker address advertised in registration tokens and
/// `/api/connect` answers: the first `agentBroker` entry, in
/// `https://host:port` form as the fork stores it on tokens.
pub(crate) fn broker_server(config: &crate::config::Config) -> String {
    let raw = match config.get("agentBroker") {
        Some(Value::Array(entries)) => entries
            .first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        Some(Value::String(entry)) => entry.clone(),
        _ => String::new(),
    };
    if raw.is_empty() || raw.starts_with("http") {
        raw
    } else {
        format!("https://{raw}")
    }
}

/// The first `agentBroker` entry, verbatim — this is what
/// `/api/connect` returns as `server` and what the agent builds
/// the channel URL from (`host:port` in production, where the
/// agent implies `wss://`; a full `ws://`/`wss://` base is also
/// accepted by the agent).
pub(crate) fn broker_entry(config: &crate::config::Config) -> String {
    match config.get("agentBroker") {
        Some(Value::Array(entries)) => entries
            .first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        Some(Value::String(entry)) => entry.clone(),
        _ => String::new(),
    }
}

/// Renders a registration-token document.
fn token_doc(token: &TokenRecord) -> Value {
    let mut doc = token.payload.clone();
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("_id".to_string(), json!(token.id));
        obj.insert("name".to_string(), json!(token.name));
        obj.insert("org".to_string(), json!(token.org_id));
    }
    doc
}

/// `GET /api/tokens` — the account's device registration tokens.
pub async fn list_tokens(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let tokens = state
        .store
        .list_tokens(&user.account_id)
        .await
        .map_err(internal_error)?;
    let docs: Vec<Value> = tokens.iter().map(token_doc).collect();
    Ok(Json(json!(docs)).into_response())
}

/// Token creation payload; the token value is server-generated.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateTokenBody {
    /// Token name.
    pub name: String,
    /// Organization id.
    pub org: String,
}

/// `POST /api/tokens`.
#[utoipa::path(
    post,
    path = "/tokens",
    tag = "tokens",
    security(("bearerAuth" = [])),
    request_body = CreateTokenBody,
    responses(
        (status = 201, description = "The created registration token document (free-form document)", body = serde_json::Value),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
        (status = 404, description = "Organization not found", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn create_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateTokenBody>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let org = state
        .store
        .get_organization(&body.org)
        .await
        .map_err(internal_error)?
        .filter(|org| org.account_id == user.account_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Organization not found"))?;
    // The token value is a JWT signed with the device-token
    // secret, carrying {org, account, server} — the shape
    // POST /api/connect verifies (TokensService in the fork).
    let server = broker_server(&state.config);
    let claims = json!({
        "org": org.id,
        "account": user.account_id,
        "server": server,
    });
    let value = auth::sign_device_claims(&device_secret(&state.config), &claims)
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "Token signing failed"))?;
    let token = TokenRecord {
        id: auth::new_id(),
        account_id: user.account_id.clone(),
        org_id: org.id.clone(),
        name: body.name.clone(),
        payload: json!({
            "name": body.name,
            "token": value,
            "org": org.id,
            "server": server,
            "createdAt": iso_now(),
        }),
    };
    state
        .store
        .insert_token(&token)
        .await
        .map_err(internal_error)?;
    Ok((StatusCode::CREATED, Json(token_doc(&token))).into_response())
}

/// `DELETE /api/tokens/{id}`.
pub async fn delete_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let _user = current_user(&state, &headers).await?;
    state
        .store
        .delete_token(&id)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::OK.into_response())
}

/// Removes credential material from a device payload
/// before it leaves through the management API (F10): the
/// current `deviceToken` and any pending rotation token.
/// The fork returns `deviceToken` in device documents;
/// reflexion deliberately does not — the token's only
/// management-side appearance is the explicit
/// `recoveryInfo` endpoint, and a rotation's new token
/// travels only over the device channel. Rotation
/// metadata (id, status, timestamps) stays visible.
pub(crate) fn scrub_device_credentials(doc: &mut Value) {
    if let Some(obj) = doc.as_object_mut() {
        obj.remove("deviceToken");
        if let Some(rotation) = obj.get_mut("tokenRotation").and_then(Value::as_object_mut) {
            rotation.remove("pendingToken");
        }
    }
}

/// Renders a device document (`_id`, `name`, `org`, payload).
fn device_doc(device: &crate::store::DeviceRecord) -> Value {
    let mut doc = device.payload.clone();
    scrub_device_credentials(&mut doc);
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("_id".to_string(), json!(device.id));
        obj.insert("name".to_string(), json!(device.name));
        obj.insert("org".to_string(), json!(device.org_id));
    }
    doc
}

/// `GET /api/devices` — the default organization's devices.
/// Fails with HTTP 500 while no default organization is selected
/// (measured Node behaviour).
pub async fn list_devices(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let mut devices = Vec::new();
    for org_id in read_org_ids(&state, &user).await {
        devices.extend(
            state
                .store
                .list_devices(&org_id)
                .await
                .map_err(internal_error)?,
        );
    }
    let docs: Vec<Value> = devices.iter().map(device_doc).collect();
    Ok(Json(json!(docs)).into_response())
}

/// Loads a device of the caller's account by id.
pub(crate) async fn visible_device(
    state: &AppState,
    user: &UserRecord,
    id: &str,
) -> ApiResult<crate::store::DeviceRecord> {
    let device = state
        .store
        .get_device(id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Device not found"))?;
    let org = state
        .store
        .get_organization(&device.org_id)
        .await
        .map_err(internal_error)?;
    match org {
        Some(org) if org.account_id == user.account_id => Ok(device),
        _ => Err(api_error(StatusCode::NOT_FOUND, "Device not found")),
    }
}

/// `GET /api/devices/{id}`.
pub async fn get_device(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let device = visible_device(&state, &user, &id).await?;
    Ok(Json(device_doc(&device)).into_response())
}

/// `PUT /api/devices/{id}` — merges the request body into the
/// device document (approval sends `{isApproved: true}`).
pub async fn update_device(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let device = visible_device(&state, &user, &id).await?;
    // F57 gateway6 extension: reject a malformed or
    // unpaired value at save time, by interface name,
    // instead of storing a shape apply must refuse.
    if let Some(interfaces) = body.get("interfaces") {
        crate::syncgen::validate_gateway6_interfaces(interfaces)
            .map_err(|message| api_error(StatusCode::BAD_REQUEST, &message))?;
        crate::syncgen::validate_metric_interfaces(interfaces)
            .map_err(|message| api_error(StatusCode::BAD_REQUEST, &message))?;
    }
    for key in ["staticRoutes", "staticroutes"] {
        if let Some(routes) = body.get(key) {
            crate::syncgen::validate_metric_static_routes(routes)
                .map_err(|message| api_error(StatusCode::BAD_REQUEST, &message))?;
        }
    }
    // Atomic read-modify-write: merging onto the snapshot
    // above and writing it back whole would resurrect
    // fields a concurrent transition changed (above all a
    // token-rotation promotion, patch 106).
    let device = state
        .store
        .mutate_device(&device.id, |device| {
            if let (Some(doc), Some(patch)) = (device.payload.as_object_mut(), body.as_object()) {
                for (key, value) in patch {
                    // Credential fields are server-owned (the fork
                    // deletes `deviceToken` from PUT bodies too):
                    // rotation goes through
                    // `POST /api/devices/{id}/rotate-token`, never a
                    // generic merge (F10).
                    if matches!(
                        key.as_str(),
                        "deviceToken" | "tokenRotation" | "tokenRotationLast"
                    ) {
                        continue;
                    }
                    doc.insert(key.clone(), value.clone());
                }
            }
            if let Some(name) = device.payload.get("name").and_then(Value::as_str) {
                device.name = name.to_string();
            }
            true
        })
        .await
        .map_err(internal_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Device not found"))?;
    Ok(Json(device_doc(&device)).into_response())
}

/// `DELETE /api/devices/{id}`.
pub async fn delete_device(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let device = visible_device(&state, &user, &id).await?;
    // Finding F54: an active tunnel naming this device
    // refuses the deletion (400) instead of dangling.
    crate::generic::guard_device_delete(&state, &device).await?;
    state
        .store
        .delete_device(&device.id)
        .await
        .map_err(internal_error)?;
    Ok(StatusCode::OK.into_response())
}

/// `POST /api/devices/{id}/apply` — generates the full
/// sync-device request set from the stored configuration
/// (`crate::syncgen`, Phase 6 finding F1), pushes it over the
/// device channel and waits for the agent's answer. The
/// configuration version is bumped on every successful apply
/// and persisted on the device. While the device is offline
/// the document is returned unchanged and a pending job is
/// recorded (the fork queues the job itself; queueing the
/// generated set lands with the job store).
/// The apply core shared by the single-device and bulk
/// handlers: forwards the sync job when the device is
/// connected, bumps the stored configuration version,
/// remembers the applied configuration, and records the
/// operation as a job document (`pending` while the device
/// is offline, `completed` once applied, `failed` when the
/// device rejects it). Answers the job id and the device.
/// The agent's plan disclosure notes from a sync-device
/// job response (F81): `message.sync.notes`, an array of
/// strings -- the producer's exact shape
/// (`sync_report_json` in the agent). Absent (an older
/// agent, or a response without a sync report) defaults
/// to none; present but unparseable is a named error,
/// never a silent drop of the disclosure.
fn agent_sync_notes(response: &Value) -> Result<Vec<String>, String> {
    match response
        .get("message")
        .and_then(|message| message.get("sync"))
        .and_then(|sync| sync.get("notes"))
    {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_string).ok_or_else(|| {
                    "apply: agent sync notes are not an array of strings".to_string()
                })
            })
            .collect(),
        Some(_) => Err("apply: agent sync notes are not an array of strings".to_string()),
    }
}

pub(crate) async fn apply_device_core(
    state: &AppState,
    user: &UserRecord,
    device: crate::store::DeviceRecord,
) -> ApiResult<(String, crate::store::DeviceRecord)> {
    let machine_id = device
        .payload
        .get("machineId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    // F1: refresh the stored inventory from the live device
    // first, so apply generates against the real interfaces
    // even when the registration record still carries
    // placeholders. A refresh failure fails the apply loudly
    // rather than configuring placeholder devIds.
    let device = if !machine_id.is_empty() && state.channels.is_connected(&machine_id) {
        match crate::device_api::refresh_device_interfaces(state, &device).await {
            Ok(device) => device,
            Err(message) => {
                crate::generic::record_job(
                    state,
                    user,
                    &device.org_id,
                    &device.id,
                    "sync",
                    "failed",
                )
                .await;
                return Err(api_error(StatusCode::BAD_GATEWAY, &message));
            }
        }
    } else {
        device
    };
    // IKEv2 certificates (ED-02a.1, P6-13b): when the
    // device holds IKEv2 tunnels, its own and each
    // peer's certificate is provisioned (or rotation
    // queued) before generation, so the generated
    // tunnel parameters name a real peer certificate
    // and the agent can render its local pair. A
    // missing certificate on an offline device fails
    // the apply by name.
    let mut device = match crate::ikev2cert::ensure_certificates(state, &device).await {
        Ok(device) => device,
        Err(message) => {
            crate::generic::record_job(state, user, &device.org_id, &device.id, "sync", "failed")
                .await;
            return Err(api_error(StatusCode::BAD_GATEWAY, &message));
        }
    };
    // F1: a management apply generates the full sync-device
    // request set from the stored configuration (the fork's
    // deviceLogic sync handlers). Generation runs before the
    // connectivity check so untranslatable stored configuration
    // fails loudly even while the device is offline, instead of
    // queueing a job that can never succeed.
    let generated = match crate::syncgen::generate(&state.store, &device).await {
        Ok(generated) => generated,
        Err(message) => {
            crate::generic::record_job(state, user, &device.org_id, &device.id, "sync", "failed")
                .await;
            return Err(api_error(StatusCode::BAD_REQUEST, &message));
        }
    };
    // Persist tunnel keys generated during this apply so the
    // other end derives the same SAs (fork write-back).
    for (tunnel_id, payload) in &generated.tunnel_key_updates {
        if let Ok(Some(mut doc)) = state.store.get_doc("tunnels", tunnel_id).await {
            doc.payload = payload.clone();
            if let Err(err) = state.store.replace_doc(&doc).await {
                return Err(internal_error(err));
            }
        }
    }
    if machine_id.is_empty() || !state.channels.is_connected(&machine_id) {
        let job_id =
            crate::generic::record_job(state, user, &device.org_id, &device.id, "sync", "pending")
                .await;
        return Ok((job_id, device));
    }
    let current_version = device
        .payload
        .get("configVersion")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let new_version = current_version + 1;
    let config = json!({
        "version": new_version,
        "device": device.name,
        "interfaces": device.payload.get("interfaces").cloned().unwrap_or(Value::Null),
        "type": "full-sync",
        "requests": generated.requests,
        "notes": generated.notes,
    });
    // The real dispatcher shape: {entity, message, params}.
    let job = json!({ "entity": "agent", "message": "sync-device", "params": config.clone() });
    // Job-class budget (F55): the original's jobTimeout
    // (180 s), so an apply that waits out the agent's
    // bounded convergence (interface readiness, FRR,
    // FIB) still answers success instead of 502.
    let timeout = crate::device_api::DeviceTimeout::Job.duration(&state.config, &job);
    let response = state
        .channels
        .send_job(&machine_id, job, timeout)
        .await
        .map_err(|err| api_error(StatusCode::BAD_GATEWAY, &err))?;
    // The channel layer accepts ok === true or ok === 1; the
    // agent answers with the integer form.
    let ok = match response.get("ok") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    };
    if !ok {
        let message = response
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("device rejected the configuration")
            .to_string();
        crate::generic::record_job(state, user, &device.org_id, &device.id, "sync", "failed").await;
        return Err(api_error(StatusCode::BAD_GATEWAY, &message));
    }
    // F81: merge the agent's plan disclosure notes
    // (syncgen's counted degradations first, then the
    // agent's) into `lastAppliedConfig.notes`, the
    // surface the apply response and
    // `GET /api/devices/{id}/configuration` already
    // carry. A present-but-unparseable notes field
    // fails the apply by name (see `agent_sync_notes`).
    let agent_notes = match agent_sync_notes(&response) {
        Ok(notes) => notes,
        Err(message) => {
            crate::generic::record_job(state, user, &device.org_id, &device.id, "sync", "failed")
                .await;
            return Err(api_error(StatusCode::BAD_GATEWAY, &message));
        }
    };
    let mut config = config;
    if let Some(obj) = config.as_object_mut() {
        let mut merged: Vec<String> = obj
            .get("notes")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        merged.extend(agent_notes);
        obj.insert("notes".to_string(), json!(merged));
    }
    // Record the applied version atomically on the
    // freshest record: `device` predates the channel
    // round trip, and writing it back whole would
    // resurrect concurrent transitions (patch 106).
    if let Some(fresh) = state
        .store
        .mutate_device(&device.id, |fresh| {
            if let Some(obj) = fresh.payload.as_object_mut() {
                obj.insert("configVersion".to_string(), json!(new_version));
                obj.insert("lastAppliedConfig".to_string(), config.clone());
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
    let job_id =
        crate::generic::record_job(state, user, &device.org_id, &device.id, "sync", "completed")
            .await;
    Ok((job_id, device))
}

/// `POST /api/devices/{id}/apply`.
pub async fn apply_device(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let device = visible_device(&state, &user, &id).await?;
    let (_job_id, device) = apply_device_core(&state, &user, device).await?;
    Ok(Json(device_doc(&device)).into_response())
}

/// `POST /api/devices/{id}/rotate-token` — rotates the
/// device's channel token (F10; a reflexion-native
/// operation, the fork has none). The new token is
/// generated server-side and delivered only over the
/// authenticated device channel; this response carries
/// rotation metadata, never a token value. Answers 202:
/// `pending` while the device has not acknowledged (an
/// offline device keeps its old token until it reconnects
/// and receives the rotation), `delivered` once the agent
/// persisted the new token and is reconnecting with it,
/// `completed` when that reconnect already landed. See
/// `crate::device_api::request_token_rotation` for the
/// full semantics.
pub async fn rotate_device_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let device = visible_device(&state, &user, &id).await?;
    let outcome = crate::device_api::request_token_rotation(&state, &user, &device)
        .await
        .map_err(|message| api_error(StatusCode::CONFLICT, &message))?;
    let message = match outcome.status.as_str() {
        "completed" => "Device token rotated; the old token no longer works.",
        "delivered" => {
            "New device token delivered; the agent is reconnecting with it, \
             after which the old token stops working."
        }
        _ if outcome.connected => {
            "Token rotation is pending; delivery did not complete and will \
             retry on the next connection. The old token still works."
        }
        _ => {
            "Token rotation is pending until the device next connects. \
             The old token still works until then; unapprove or delete \
             the device to cut it off immediately."
        }
    };
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "deviceId": device.id,
            "rotationId": outcome.id,
            "status": outcome.status,
            "connected": outcome.connected,
            "deliveryError": outcome.delivery_error,
            "message": message,
        })),
    )
        .into_response())
}

/// Current UTC time as an ISO-8601 string (seconds precision).
pub(crate) fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Days-from-epoch → (year, month, day), Howard Hinnant's
/// algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Account selection payload.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SelectAccountBody {
    /// Account id to make the active one.
    pub account: String,
}

/// `POST /api/accounts/select` — makes an account the caller's
/// active account; answers 201 with a rotated JWT, like
/// organization selection.
#[utoipa::path(
    post,
    path = "/accounts/select",
    tag = "accounts",
    security(("bearerAuth" = [])),
    request_body = SelectAccountBody,
    responses(
        (status = 201, description = "The selected account document, with a rotated JWT in the Refresh-JWT header", body = serde_json::Value),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
        (status = 404, description = "Account not found", body = crate::openapi::ErrorBody),
    ),
)]
pub async fn select_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SelectAccountBody>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    let account = state
        .store
        .get_account(&body.account)
        .await
        .map_err(internal_error)?
        .filter(|account| account.id == user.account_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Account not found"))?;
    let mut doc = account.payload.clone();
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("_id".to_string(), json!(account.id));
        obj.insert("name".to_string(), json!(account.name));
    }
    let mut response = (StatusCode::CREATED, Json(doc)).into_response();
    // Carry the current default organization into the new token
    // when it belongs to this account.
    let (org_id, org_name) = match default_org(&user) {
        Some(id) => match state.store.get_organization(&id).await {
            Ok(Some(org)) if org.account_id == account.id => (Some(org.id), Some(org.name)),
            _ => (None, None),
        },
        None => (None, None),
    };
    if let Ok(token) = auth::issue_access_token(
        &state.config.user_token_secret(),
        &user.id,
        &user.username,
        user.payload
            .get("admin")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        org_id,
        org_name,
        Some(account.id.clone()),
        Some(account.name.clone()),
        state.config.user_token_expiration(),
    ) {
        if let Ok(value) = token.parse() {
            response.headers_mut().insert("Refresh-JWT", value);
        }
    }
    Ok(response)
}

#[cfg(test)]
mod summary_tests {
    use super::{agent_sync_notes, month_start_ms};
    use serde_json::json;

    #[test]
    fn month_start_buckets_utc_months() {
        // 2026-12-13T09:00:00Z -> 2026-12-01T00:00:00Z.
        assert_eq!(month_start_ms(1_797_145_200), 1_796_083_200_000);
        // 2024-02-29T12:00:00Z (leap day) -> 2024-02-01.
        assert_eq!(month_start_ms(1_709_208_000), 1_706_745_600_000);
        // 1970-01-01T00:00:00Z -> itself.
        assert_eq!(month_start_ms(0), 0);
        // 2027-01-01T00:00:01Z -> 2027-01-01.
        assert_eq!(month_start_ms(1_798_761_601), 1_798_761_600_000);
    }

    #[test]
    fn agent_sync_notes_exact_shape_absent_and_unparseable() {
        // F81 producer exact shape: message.sync.notes is
        // an array of strings (agent sync_report_json).
        let response = json!({"ok": 1, "message": {"version": 3, "sync": {
            "mode": "full", "added": 1, "removed": 0, "modified": 0,
            "recovered": false,
            "notes": ["WAN NAT: cradle data plane: disclosed", "second note"]
        }}});
        assert_eq!(
            agent_sync_notes(&response).unwrap(),
            vec![
                "WAN NAT: cradle data plane: disclosed".to_string(),
                "second note".to_string()
            ]
        );
        // Absent (older agent) defaults to none.
        let old = json!({"ok": 1, "message": {"version": 3, "sync": {"mode": "noop"}}});
        assert!(agent_sync_notes(&old).unwrap().is_empty());
        assert!(agent_sync_notes(&json!({"ok": 1})).unwrap().is_empty());
        // Present but unparseable fails by name.
        for bad in [
            json!({"message": {"sync": {"notes": "one note"}}}),
            json!({"message": {"sync": {"notes": [42]}}}),
            json!({"message": {"sync": {"notes": null}}}),
        ] {
            let err = agent_sync_notes(&bad).unwrap_err();
            assert!(err.contains("agent sync notes"), "{err}");
        }
    }
}
