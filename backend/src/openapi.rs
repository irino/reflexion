// SPDX-License-Identifier: Apache-2.0
//! The backend's own OpenAPI document, generated from the
//! handlers with utoipa (BE-03; PLAN §6 step 2).
//!
//! Two kinds of operations appear in the generated document:
//!
//! - **Annotated operations** — handlers whose request or
//!   response bodies have real Rust types (the auth surface in
//!   [`crate::app`], the typed create/select handlers in
//!   [`crate::resources`], device registration in
//!   [`crate::device_api`], and the fixed-shape responses
//!   modelled by the DTOs below). Their schemas in the
//!   generated document are precise, and
//!   `tests/openapi_diff.rs` compares them against the golden
//!   master.
//! - **Free-form operations** — the document collections in
//!   [`crate::generic`] (and the document-shaped handlers
//!   elsewhere). Their handlers take and return
//!   `serde_json::Value` documents by design: the store holds
//!   schemaless JSON payloads, so there is no Rust type to
//!   derive a schema from. They are listed in
//!   `FREE_FORM_OPERATIONS` with an intentionally empty
//!   (free-form) schema — no precision is faked. The diff
//!   test checks their paths and methods against the golden
//!   master and against the router in `app.rs`, so the table
//!   cannot drift silently.
//!
//! Paths are relative to the `/api` server root, the golden
//! master's own convention; the one exception is the device
//! channel (`GET /{machine_id}`), which lives at the server
//! root and carries a per-path `servers` override.
//!
//! Regenerate the committed artifact (`backend/openapi.json`)
//! with:
//!
//! ```text
//! cargo run --bin gen-openapi -- openapi.json
//! ```
//!
//! (run from the `backend/` directory). The diff test fails
//! when the committed artifact no longer matches generation.

use serde::Serialize;
use serde_json::{json, Map, Value};
use utoipa::OpenApi;

/// The standard error body: every error answer of the user
/// API is `{"error": message}` (see `crate::app::api_error`).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ErrorBody {
    /// Human-readable error message.
    pub error: String,
}

/// `GET /api/version` response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VersionResponse {
    /// Compatibility version string
    /// (`6.5.1-reflexion.1`).
    pub version: String,
}

/// `GET /api/public/config` response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PublicConfigResponse {
    /// Cloudflare Turnstile site key for the login/register
    /// forms (empty when no key is configured).
    #[serde(rename = "captchaSiteKey")]
    pub captcha_site_key: String,
    /// Whether the server enforces a captcha token on login
    /// and registration.
    #[serde(rename = "captchaEnforced")]
    pub captcha_enforced: bool,
}

/// `POST /api/users/register` response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RegisterResponse {
    /// `registered`.
    pub status: String,
}

/// `POST /api/users/verify-account` response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VerifyAccountResponse {
    /// `account verified` (or `account already verified`).
    pub status: String,
}

/// `POST /api/users/login` response body. The JWT itself is
/// returned in the `Refresh-JWT` response header, as in the
/// Node backends.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LoginResponse {
    /// The user's display name (`firstName lastName`).
    pub name: String,
    /// `ok`.
    pub status: String,
}

/// Device counters in the organization summary.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OrganizationSummaryDevices {
    /// Devices currently connected.
    pub connected: u64,
    /// Approved devices.
    pub approved: u64,
    /// Devices whose router the statistics poll last
    /// reported running (`deviceStatus.state`).
    pub running: u64,
    /// Devices in warning state (the fork model has no
    /// device warning state; always 0, kept for shape
    /// compatibility).
    pub warning: u64,
    /// Total devices across the caller's organizations.
    pub total: u64,
}

/// Tunnel counters in the organization summary: the
/// fork's classification over active tunnels.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OrganizationSummaryTunnels {
    /// Active tunnels whose endpoints are connected,
    /// not pending, and reported `up`.
    pub connected: u64,
    /// Active tunnels with connected endpoints that are
    /// not pending and not reported `up`.
    #[serde(rename = "notConnected")]
    pub not_connected: u64,
    /// Active tunnels still pending with connected
    /// endpoints.
    pub pending: u64,
    /// The notConnected count under this backend's
    /// older field name.
    pub warning: u64,
    /// Active tunnels with a disconnected endpoint.
    pub unknown: u64,
    /// Active tunnels (equals `total`: inactive tunnels
    /// are not counted).
    pub active: u64,
    /// Total active tunnels.
    pub total: u64,
}

/// `GET /api/organizations/summary` response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OrganizationSummaryResponse {
    /// Device counters.
    pub devices: OrganizationSummaryDevices,
    /// Tunnel counters.
    pub tunnels: OrganizationSummaryTunnels,
    /// Monthly traffic totals integrated from the
    /// stored statistics rates (`month` start in unix
    /// milliseconds, `bytes`, `deviceCount`).
    pub traffic: Vec<Value>,
}

/// The annotated half of the API. The free-form operations
/// are merged in by [`build_document`].
#[derive(OpenApi)]
#[openapi(
    servers((url = "/api", description = "User API root")),
    paths(
        crate::app::version,
        crate::app::public_config,
        crate::app::register,
        crate::app::verify_account,
        crate::app::login,
        crate::app::list_accounts,
        crate::resources::select_account,
        crate::resources::create_organization,
        crate::resources::select_organization,
        crate::resources::organization_summary,
        crate::resources::create_member,
        crate::resources::create_token,
        crate::device_api::connect_device,
        crate::device_api::device_channel,
    ),
    components(schemas(
        crate::app::RegisterBody,
        crate::app::VerifyBody,
        crate::app::LoginBody,
        crate::resources::CreateOrgBody,
        crate::resources::SelectOrgBody,
        crate::resources::CreateMemberBody,
        crate::resources::MemberRole,
        crate::resources::MemberPermissionTo,
        crate::resources::CreateTokenBody,
        crate::resources::SelectAccountBody,
        crate::device_api::ConnectBody,
        ErrorBody,
        VersionResponse,
        PublicConfigResponse,
        RegisterResponse,
        VerifyAccountResponse,
        LoginResponse,
        OrganizationSummaryResponse,
        OrganizationSummaryDevices,
        OrganizationSummaryTunnels,
    )),
)]
pub struct ApiDoc;

/// One free-form operation: an HTTP method on a path
/// (relative to `/api`), whether the handler reads a JSON
/// request body, and the success status it answers.
struct FreeFormOp {
    /// HTTP method, upper-case.
    method: &'static str,
    /// Path relative to `/api`, axum/OpenAPI brace form.
    path: &'static str,
    /// Whether the handler extracts a JSON body.
    body: bool,
    /// Success status code.
    status: u16,
}

const fn op(method: &'static str, path: &'static str, body: bool, status: u16) -> FreeFormOp {
    FreeFormOp {
        method,
        path,
        body,
        status,
    }
}

/// Every backend operation that is not annotated with real
/// schemas, in route-table order. Guarded by
/// `tests/openapi_diff.rs`, which compares the generated
/// document's operation set against both the golden master
/// and the literal router in `app.rs`.
static FREE_FORM_OPERATIONS: &[FreeFormOp] = &[
    op("GET", "/organizations", false, 200),
    op("GET", "/organizations/{id}", false, 200),
    op("PUT", "/organizations/{id}", true, 200),
    op("DELETE", "/organizations/{id}", false, 200),
    op("GET", "/members", false, 200),
    op("GET", "/tokens", false, 200),
    op("GET", "/devices", false, 200),
    op("DELETE", "/devices", true, 200),
    op("GET", "/devices/{id}", false, 200),
    op("PUT", "/devices/{id}", true, 200),
    op("DELETE", "/devices/{id}", false, 200),
    op("POST", "/devices/{id}/apply", false, 200),
    op("POST", "/devices/{id}/rotate-token", false, 202),
    op("GET", "/accounts/{id}", false, 200),
    op("PUT", "/accounts/{id}", true, 200),
    op("GET", "/accounts/{id}/subscription-status", false, 200),
    op("GET", "/members/{id}", false, 200),
    op("PUT", "/members/{id}", true, 200),
    op("DELETE", "/members/{id}", false, 200),
    op("GET", "/members/options/{type}", false, 200),
    op("GET", "/members/{id}/resetMfa", false, 200),
    op("GET", "/tokens/{id}", false, 200),
    op("PUT", "/tokens/{id}", true, 200),
    op("DELETE", "/tokens/{id}", false, 200),
    op("GET", "/accesstokens", false, 200),
    op("POST", "/accesstokens", true, 201),
    op("DELETE", "/accesstokens/{id}", false, 200),
    op("GET", "/pathlabels", false, 200),
    op("POST", "/pathlabels", true, 201),
    op("GET", "/pathlabels/{id}", false, 200),
    op("PUT", "/pathlabels/{id}", true, 200),
    op("DELETE", "/pathlabels/{id}", false, 200),
    op("GET", "/peers", false, 200),
    op("POST", "/peers", true, 201),
    op("PUT", "/peers/{id}", true, 200),
    op("DELETE", "/peers/{id}", false, 200),
    op("GET", "/linkmonitors", false, 200),
    op("POST", "/linkmonitors", true, 201),
    op("GET", "/linkmonitors/{id}", false, 200),
    op("PUT", "/linkmonitors/{id}", true, 200),
    op("DELETE", "/linkmonitors/{id}", false, 200),
    op("GET", "/vrrp", false, 200),
    op("POST", "/vrrp", true, 201),
    op("GET", "/vrrp/deviceVrrpInterfaces", false, 200),
    op("GET", "/vrrp/status", false, 200),
    op("GET", "/vrrp/{id}", false, 200),
    op("PUT", "/vrrp/{id}", true, 200),
    op("DELETE", "/vrrp/{id}", false, 200),
    op("GET", "/firewallpolicies", false, 200),
    op("POST", "/firewallpolicies", true, 201),
    op("GET", "/firewallpolicies/list", false, 200),
    op("GET", "/firewallpolicies/meta", false, 200),
    op("GET", "/firewallpolicies/{id}", false, 200),
    op("PUT", "/firewallpolicies/{id}", true, 200),
    op("DELETE", "/firewallpolicies/{id}", false, 200),
    op("GET", "/mlpolicies", false, 200),
    op("POST", "/mlpolicies", true, 201),
    op("GET", "/mlpolicies/list", false, 200),
    op("GET", "/mlpolicies/meta", false, 200),
    op("GET", "/mlpolicies/{id}", false, 200),
    op("PUT", "/mlpolicies/{id}", true, 200),
    op("DELETE", "/mlpolicies/{id}", false, 200),
    op("GET", "/qosPolicies", false, 200),
    op("POST", "/qosPolicies", true, 201),
    op("GET", "/qosPolicies/list", false, 200),
    op("GET", "/qosPolicies/meta", false, 200),
    op("GET", "/qosPolicies/{id}", false, 200),
    op("PUT", "/qosPolicies/{id}", true, 200),
    op("DELETE", "/qosPolicies/{id}", false, 200),
    op("GET", "/qosTrafficMap", false, 200),
    op("PUT", "/qosTrafficMap", true, 200),
    op("GET", "/notifications", false, 200),
    op("PUT", "/notifications", true, 200),
    op("DELETE", "/notifications", false, 200),
    op("PUT", "/notifications/{id}", true, 200),
    op("GET", "/notificationsConf", false, 200),
    op("PUT", "/notificationsConf", true, 200),
    op("GET", "/notificationsConf/default", false, 200),
    op("PUT", "/notificationsConf/default", true, 200),
    op("GET", "/notificationsConf/emails", false, 200),
    op("PUT", "/notificationsConf/emails", true, 200),
    op("GET", "/notificationsConf/webhooks", false, 200),
    op("PUT", "/notificationsConf/webhooks", true, 200),
    op("GET", "/invoices", false, 200),
    op("POST", "/coupons", true, 201),
    op("GET", "/jobs", false, 200),
    op("DELETE", "/jobs", false, 200),
    op("GET", "/jobs/{id}", false, 200),
    op("DELETE", "/jobs/{id}", false, 200),
    op("GET", "/tunnels", false, 200),
    op("PUT", "/tunnels/notifications", true, 200),
    op("DELETE", "/tunnels/{tunnelId}", false, 200),
    op("GET", "/appstore", false, 200),
    op("POST", "/appstore/purchase/{id}", false, 200),
    op("GET", "/appstore/purchased", false, 200),
    op("GET", "/appstore/purchased/{id}", false, 200),
    op("PUT", "/appstore/purchased/{id}", true, 200),
    op("DELETE", "/appstore/purchased/{id}", false, 200),
    op("POST", "/appstore/purchased/{id}/action", true, 200),
    op("GET", "/appstore/purchased/{id}/status", false, 200),
    op("GET", "/appidentifications", false, 200),
    op("POST", "/appidentifications", true, 201),
    op("GET", "/appidentifications/installed", false, 200),
    op("GET", "/appidentifications/custom/{id}", false, 200),
    op("PUT", "/appidentifications/custom/{id}", true, 200),
    op("GET", "/appidentifications/imported/{id}", false, 200),
    op("PUT", "/appidentifications/imported/{id}", true, 200),
    op("PUT", "/appidentifications/imported/{id}/reset", false, 200),
    op("DELETE", "/appidentifications/{id}", false, 200),
    op("GET", "/configuration/restServers", false, 200),
    op("POST", "/devices/apply", true, 200),
    op("GET", "/devices/latestVersions", false, 200),
    op("GET", "/devices/statistics", false, 200),
    op("POST", "/devices/upgdSched", true, 202),
    op("PUT", "/devices/{id}/coords", true, 200),
    op("PUT", "/devices/{id}/hardware", true, 200),
    op("GET", "/devices/{id}/configuration", false, 200),
    op("GET", "/devices/{id}/cpu-optimization", false, 200),
    op("GET", "/devices/{id}/staticroutes", false, 200),
    op("POST", "/devices/{id}/staticroutes", true, 200),
    op("DELETE", "/devices/{id}/staticroutes/{route}", false, 200),
    op("PATCH", "/devices/{id}/staticroutes/{route}", true, 200),
    op("GET", "/devices/{id}/dhcp", false, 200),
    op("POST", "/devices/{id}/dhcp", true, 200),
    op("GET", "/devices/{id}/dhcp/{dhcpId}", false, 200),
    op("PUT", "/devices/{id}/dhcp/{dhcpId}", true, 200),
    op("PATCH", "/devices/{id}/dhcp/{dhcpId}", true, 200),
    op("DELETE", "/devices/{id}/dhcp/{dhcpId}", false, 200),
    op("GET", "/devices/{id}/routing/ospf", false, 200),
    op("PUT", "/devices/{id}/routing/ospf", true, 200),
    op("GET", "/devices/{id}/tunnels", false, 200),
    op("POST", "/devices/{id}/upgdSched", true, 202),
    op("POST", "/devices/{id}/send", true, 200),
    op("GET", "/devices/{id}/status", false, 200),
    op("GET", "/devices/{id}/statistics", false, 200),
    op("GET", "/devices/{id}/health", false, 200),
    op("GET", "/devices/{id}/routes", false, 200),
    op("GET", "/devices/{id}/logs", false, 200),
    op("GET", "/devices/{id}/traces", false, 200),
    op("GET", "/devices/{id}/tunnelstats", false, 200),
    op("GET", "/devices/{id}/bgp/status", false, 200),
    op("GET", "/devices/{id}/recoveryInfo", false, 200),
    op(
        "GET",
        "/devices/{id}/interfaces/{interfaceId}/status",
        false,
        200,
    ),
    op(
        "POST",
        "/devices/{id}/interfaces/{interfaceId}/action",
        true,
        200,
    ),
];

/// The tag for a free-form operation: the first path
/// segment, as in the golden master's grouping.
fn free_form_tag(path: &str) -> &str {
    path.trim_start_matches('/').split('/').next().unwrap_or("")
}

/// The OpenAPI operation object for one free-form
/// operation: path parameters, the bearer requirement, an
/// intentionally empty (free-form) body schema where the
/// handler reads one, and a free-form success response.
fn free_form_operation(operation: &FreeFormOp) -> Value {
    let mut object = Map::new();
    object.insert("tags".to_string(), json!([free_form_tag(operation.path)]));
    object.insert(
        "summary".to_string(),
        json!("Free-form document operation (see src/openapi.rs)"),
    );
    object.insert("security".to_string(), json!([{ "bearerAuth": [] }]));
    let parameters: Vec<Value> = operation
        .path
        .split('/')
        .filter_map(|segment| {
            segment
                .strip_prefix('{')
                .and_then(|segment| segment.strip_suffix('}'))
                .map(|name| {
                    json!({
                        "name": name,
                        "in": "path",
                        "required": true,
                        "schema": { "type": "string" },
                    })
                })
        })
        .collect();
    if !parameters.is_empty() {
        object.insert("parameters".to_string(), json!(parameters));
    }
    if operation.body {
        object.insert(
            "requestBody".to_string(),
            json!({
                "content": { "application/json": { "schema": {} } },
                "required": true,
            }),
        );
    }
    object.insert(
        "responses".to_string(),
        json!({
            operation.status.to_string(): {
                "description": "Free-form JSON document (see src/openapi.rs)",
                "content": { "application/json": { "schema": {} } },
            },
            "401": {
                "description": "No or invalid auth token",
                "content": {
                    "application/json": {
                        "schema": { "$ref": "#/components/schemas/ErrorBody" },
                    },
                },
            },
        }),
    );
    Value::Object(object)
}

/// Builds the complete OpenAPI document as a JSON value:
/// the utoipa-generated annotated half, the free-form
/// operations merged in, the `info` block, the bearer
/// security scheme, and the device channel's server-root
/// override.
pub fn build_document() -> Value {
    let mut document =
        serde_json::to_value(ApiDoc::openapi()).expect("the generated OpenAPI document serializes");
    document["info"] = json!({
        "title": "reflexion backend",
        "version": "6.5.1-reflexion.1",
        "description": "The Rust backend's own OpenAPI document, generated from its handlers \
            (BE-03). Paths are relative to the /api server root; the device channel \
            (GET /{machine_id}) is relative to the server root. Operations whose schemas \
            are empty objects are free-form document operations: their handlers exchange \
            schemaless JSON documents, and no schema is claimed for them. Error answers \
            follow the {\"error\": message} shape (ErrorBody).",
        "license": { "name": "Apache-2.0" },
    });
    document["components"]["securitySchemes"] = json!({
        "bearerAuth": {
            "type": "http",
            "scheme": "bearer",
            "bearerFormat": "JWT",
        },
    });
    // The device channel is mounted at the server root, not
    // under the /api server entry.
    document["paths"]["/{machine_id}"]["servers"] = json!([{ "url": "/" }]);
    let paths = document["paths"]
        .as_object_mut()
        .expect("the generated document has a paths object");
    for operation in FREE_FORM_OPERATIONS {
        let path_item = paths
            .entry(operation.path.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        path_item[operation.method.to_lowercase()] = free_form_operation(operation);
    }
    document
}

/// Recursively sorts every object's keys, so the rendered
/// artifact is byte-stable regardless of map internals.
fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: Map<String, Value> = map
                .iter()
                .map(|(key, value)| (key.clone(), sort_keys(value)))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

/// Renders the committed artifact form of the document:
/// key-sorted, pretty-printed JSON with a trailing
/// newline. Deterministic for a given source tree.
pub fn render() -> String {
    let mut rendered =
        serde_json::to_string_pretty(&sort_keys(&build_document())).expect("rendering cannot fail");
    rendered.push('\n');
    rendered
}
