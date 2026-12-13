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
    let total = devices.len();
    let approved = devices
        .iter()
        .filter(|d| d.payload.get("isApproved").and_then(Value::as_bool) == Some(true))
        .count();
    let connected = devices
        .iter()
        .filter(|d| d.payload.get("isConnected").and_then(Value::as_bool) == Some(true))
        .count();
    Ok(Json(json!({
        "devices": { "connected": connected, "approved": approved, "running": 0, "warning": 0, "total": total },
        "tunnels": { "connected": 0, "warning": 0, "unknown": 0, "total": 0 },
        "traffic": [],
    }))
    .into_response())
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

/// Renders a device document (`_id`, `name`, `org`, payload).
fn device_doc(device: &crate::store::DeviceRecord) -> Value {
    let mut doc = device.payload.clone();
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
    let mut device = visible_device(&state, &user, &id).await?;
    if let (Some(doc), Some(patch)) = (device.payload.as_object_mut(), body.as_object()) {
        for (key, value) in patch {
            doc.insert(key.clone(), value.clone());
        }
    }
    if let Some(name) = device.payload.get("name").and_then(Value::as_str) {
        device.name = name.to_string();
    }
    state
        .store
        .update_device(&device)
        .await
        .map_err(internal_error)?;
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
    let mut device = if !machine_id.is_empty() && state.channels.is_connected(&machine_id) {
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
    let response = state
        .channels
        .send_job(&machine_id, job, std::time::Duration::from_secs(10))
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
    if let Some(obj) = device.payload.as_object_mut() {
        obj.insert("configVersion".to_string(), json!(new_version));
        obj.insert("lastAppliedConfig".to_string(), config);
    }
    state
        .store
        .update_device(&device)
        .await
        .map_err(internal_error)?;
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

/// Current UTC time as an ISO-8601 string (seconds precision).
fn iso_now() -> String {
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
