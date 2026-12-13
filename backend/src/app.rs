// SPDX-License-Identifier: Apache-2.0
//! HTTP API (axum). This slice implements the auth surface of the
//! golden master — registration, account verification, login, the
//! public configuration and the version endpoint — plus one
//! authenticated read (`GET /api/accounts`) as the contract-test
//! anchor. Error bodies follow the backends' `{"error": message}`
//! shape.

use crate::auth::{self, Claims};
use crate::captcha::{verify_captcha, CaptchaOutcome};
use crate::config::Config;
use crate::mail::{Mail, Mailer};
use crate::store::{AccountRecord, Store, UserRecord};
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// Shared application state.
pub struct AppState {
    /// Merged configuration (configs.js-compatible).
    pub config: Config,
    /// Storage.
    pub store: Store,
    /// Mail delivery for verification links.
    pub mailer: Arc<dyn Mailer>,
    /// Live device channels (Phase 4).
    pub channels: Arc<crate::device_api::ChannelRegistry>,
}

impl AppState {
    /// Builds the state with the configuration's mailer
    /// (SMTP when so configured, the log mailer otherwise).
    pub fn new(config: Config, store: Store) -> Arc<AppState> {
        let mailer = crate::mail::mailer_from_config(&config);
        Arc::new(AppState {
            config,
            store,
            mailer,
            channels: Arc::new(crate::device_api::ChannelRegistry::default()),
        })
    }
}

/// Response headers the fork's CORS layer always exposes
/// (routes/cors.js), so browser clients can read the rotated
/// `Refresh-JWT` and the pagination counters.
const CORS_EXPOSED_HEADERS: &str =
    "Refresh-JWT, refresh-token, records-total, X-Total-Count, X-Offset, X-Limit";

/// The configured CORS whitelist (`corsWhiteList`).
fn cors_whitelist(config: &Config) -> Vec<String> {
    match config.get("corsWhiteList") {
        Some(Value::Array(entries)) => entries
            .iter()
            .filter_map(|entry| entry.as_str().map(str::to_string))
            .collect(),
        Some(Value::String(raw)) => raw
            .split(',')
            .map(|entry| entry.trim().to_string())
            .collect(),
        _ => Vec::new(),
    }
}

/// CORS middleware mirroring the fork's routes/cors.js: an
/// `Origin` on the whitelist is reflected in
/// `Access-Control-Allow-Origin`, preflights are answered
/// directly, and every other request passes through
/// untouched (non-browser clients are unaffected).
async fn cors_middleware(
    State(state): State<Arc<AppState>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let allowed = origin
        .as_deref()
        .map(|origin| {
            cors_whitelist(&state.config)
                .iter()
                .any(|entry| entry == origin)
        })
        .unwrap_or(false);
    let is_preflight = request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    if is_preflight {
        let mut response = Response::new(axum::body::Body::empty());
        *response.status_mut() = StatusCode::NO_CONTENT;
        if allowed {
            let headers = response.headers_mut();
            if let Some(origin) = origin
                .as_deref()
                .and_then(|origin| HeaderValue::from_str(origin).ok())
            {
                headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
            }
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET,HEAD,PUT,PATCH,POST,DELETE"),
            );
            if let Some(requested) = request
                .headers()
                .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
                .cloned()
            {
                headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, requested);
            }
            headers.insert(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                HeaderValue::from_static(CORS_EXPOSED_HEADERS),
            );
            headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        }
        return response;
    }
    let mut response = next.run(request).await;
    if allowed {
        let headers = response.headers_mut();
        if let Some(origin) = origin
            .as_deref()
            .and_then(|origin| HeaderValue::from_str(origin).ok())
        {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        }
        headers.insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(CORS_EXPOSED_HEADERS),
        );
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    response
}

/// Builds the full router.
pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/version", get(version))
        .route("/api/public/config", get(public_config))
        .route("/api/users/register", post(register))
        .route("/api/users/verify-account", post(verify_account))
        .route("/api/users/login", post(login))
        .route("/api/accounts", get(list_accounts))
        .route(
            "/api/accounts/select",
            post(crate::resources::select_account),
        )
        .route(
            "/api/organizations",
            get(crate::resources::list_organizations).post(crate::resources::create_organization),
        )
        .route(
            "/api/organizations/select",
            post(crate::resources::select_organization),
        )
        .route(
            "/api/organizations/summary",
            get(crate::resources::organization_summary),
        )
        .route(
            "/api/organizations/{id}",
            get(crate::resources::get_organization)
                .put(crate::resources::update_organization)
                .delete(crate::resources::delete_organization),
        )
        .route(
            "/api/members",
            get(crate::resources::list_members).post(crate::resources::create_member),
        )
        .route(
            "/api/tokens",
            get(crate::resources::list_tokens).post(crate::resources::create_token),
        )
        .route(
            "/api/devices",
            get(crate::resources::list_devices).delete(crate::generic::delete_devices_bulk),
        )
        .route(
            "/api/connect/register",
            post(crate::device_api::connect_device),
        )
        .route("/{machine_id}", get(crate::device_api::device_channel))
        .route(
            "/api/devices/{id}",
            get(crate::resources::get_device)
                .put(crate::resources::update_device)
                .delete(crate::resources::delete_device),
        )
        .route(
            "/api/devices/{id}/apply",
            post(crate::resources::apply_device),
        )
        .route(
            "/api/devices/{id}/rotate-token",
            post(crate::resources::rotate_device_token),
        )
        // Phase 3 completion: the golden master's remaining
        // resources (crate::generic).
        .route(
            "/api/accounts/{id}",
            get(crate::generic::get_account).put(crate::generic::update_account),
        )
        .route(
            "/api/accounts/{id}/subscription-status",
            get(crate::generic::account_subscription_status),
        )
        .route(
            "/api/members/{id}",
            get(crate::generic::get_member)
                .put(crate::generic::update_member)
                .delete(crate::resources::delete_member),
        )
        .route(
            "/api/members/options/{type}",
            get(crate::generic::member_options),
        )
        .route(
            "/api/members/{id}/resetMfa",
            get(crate::generic::reset_member_mfa),
        )
        .route(
            "/api/tokens/{id}",
            get(crate::generic::get_token)
                .put(crate::generic::update_token)
                .delete(crate::resources::delete_token),
        )
        .route(
            "/api/accesstokens",
            get(crate::generic::list_accesstokens).post(crate::generic::create_accesstoken),
        )
        .route(
            "/api/accesstokens/{id}",
            axum::routing::delete(crate::generic::delete_accesstoken),
        )
        .route(
            "/api/pathlabels",
            get(crate::generic::list_pathlabels).post(crate::generic::create_pathlabel),
        )
        .route(
            "/api/pathlabels/{id}",
            get(crate::generic::get_pathlabel)
                .put(crate::generic::update_pathlabel)
                .delete(crate::generic::delete_pathlabel),
        )
        .route(
            "/api/peers",
            get(crate::generic::list_peers).post(crate::generic::create_peer),
        )
        .route(
            "/api/peers/{id}",
            axum::routing::put(crate::generic::update_peer).delete(crate::generic::delete_peer),
        )
        .route(
            "/api/linkmonitors",
            get(crate::generic::list_linkmonitors).post(crate::generic::create_linkmonitor),
        )
        .route(
            "/api/linkmonitors/{id}",
            get(crate::generic::get_linkmonitor)
                .put(crate::generic::update_linkmonitor)
                .delete(crate::generic::delete_linkmonitor),
        )
        .route(
            "/api/vrrp",
            get(crate::generic::list_vrrp).post(crate::generic::create_vrrp),
        )
        .route(
            "/api/vrrp/deviceVrrpInterfaces",
            get(crate::generic::vrrp_device_interfaces),
        )
        .route("/api/vrrp/status", get(crate::generic::vrrp_status))
        .route(
            "/api/vrrp/{id}",
            get(crate::generic::get_vrrp)
                .put(crate::generic::update_vrrp)
                .delete(crate::generic::delete_vrrp),
        )
        .route(
            "/api/firewallpolicies",
            get(crate::generic::list_firewallpolicies).post(crate::generic::create_firewallpolicy),
        )
        .route(
            "/api/firewallpolicies/list",
            get(crate::generic::list_firewallpolicies_view),
        )
        .route(
            "/api/firewallpolicies/meta",
            get(crate::generic::meta_firewallpolicies),
        )
        .route(
            "/api/firewallpolicies/{id}",
            get(crate::generic::get_firewallpolicy)
                .put(crate::generic::update_firewallpolicy)
                .delete(crate::generic::delete_firewallpolicy),
        )
        .route(
            "/api/mlpolicies",
            get(crate::generic::list_mlpolicies).post(crate::generic::create_mlpolicy),
        )
        .route(
            "/api/mlpolicies/list",
            get(crate::generic::list_mlpolicies_view),
        )
        .route("/api/mlpolicies/meta", get(crate::generic::meta_mlpolicies))
        .route(
            "/api/mlpolicies/{id}",
            get(crate::generic::get_mlpolicy)
                .put(crate::generic::update_mlpolicy)
                .delete(crate::generic::delete_mlpolicy),
        )
        .route(
            "/api/qosPolicies",
            get(crate::generic::list_qospolicies).post(crate::generic::create_qospolicy),
        )
        .route(
            "/api/qosPolicies/list",
            get(crate::generic::list_qospolicies_view),
        )
        .route(
            "/api/qosPolicies/meta",
            get(crate::generic::meta_qospolicies),
        )
        .route(
            "/api/qosPolicies/{id}",
            get(crate::generic::get_qospolicy)
                .put(crate::generic::update_qospolicy)
                .delete(crate::generic::delete_qospolicy),
        )
        .route(
            "/api/qosTrafficMap",
            get(crate::generic::get_qos_traffic_map).put(crate::generic::put_qos_traffic_map),
        )
        .route(
            "/api/notifications",
            get(crate::generic::list_notifications)
                .put(crate::generic::update_notifications)
                .delete(crate::generic::clear_notifications),
        )
        .route(
            "/api/notifications/{id}",
            axum::routing::put(crate::generic::update_notification),
        )
        .route(
            "/api/notificationsConf",
            get(crate::generic::get_notifications_conf).put(crate::generic::put_notifications_conf),
        )
        .route(
            "/api/notificationsConf/default",
            get(crate::generic::get_notifications_default)
                .put(crate::generic::put_notifications_default),
        )
        .route(
            "/api/notificationsConf/emails",
            get(crate::generic::get_notifications_emails)
                .put(crate::generic::put_notifications_emails),
        )
        .route(
            "/api/notificationsConf/webhooks",
            get(crate::generic::get_notifications_webhooks)
                .put(crate::generic::put_notifications_webhooks),
        )
        .route("/api/invoices", get(crate::generic::list_invoices))
        .route("/api/coupons", post(crate::generic::create_coupon))
        .route(
            "/api/jobs",
            get(crate::generic::list_jobs).delete(crate::generic::clear_jobs),
        )
        .route(
            "/api/jobs/{id}",
            get(crate::generic::get_job).delete(crate::generic::delete_job),
        )
        .route("/api/tunnels", get(crate::generic::list_tunnels))
        .route(
            "/api/tunnels/notifications",
            axum::routing::put(crate::generic::put_tunnel_notifications),
        )
        .route(
            "/api/tunnels/{tunnelId}",
            axum::routing::delete(crate::generic::delete_tunnel),
        )
        .route("/api/appstore", get(crate::generic::list_appstore))
        .route(
            "/api/appstore/purchase/{id}",
            post(crate::generic::purchase_app),
        )
        .route(
            "/api/appstore/purchased",
            get(crate::generic::list_purchased),
        )
        .route(
            "/api/appstore/purchased/{id}",
            get(crate::generic::get_purchased)
                .put(crate::generic::update_purchased)
                .delete(crate::generic::delete_purchased),
        )
        .route(
            "/api/appstore/purchased/{id}/action",
            post(crate::generic::purchased_action),
        )
        .route(
            "/api/appstore/purchased/{id}/status",
            get(crate::generic::purchased_status),
        )
        .route(
            "/api/appidentifications",
            get(crate::generic::list_appidentifications)
                .post(crate::generic::create_appidentification),
        )
        .route(
            "/api/appidentifications/installed",
            get(crate::generic::list_appid_installed),
        )
        .route(
            "/api/appidentifications/custom/{id}",
            get(crate::generic::get_appid_custom).put(crate::generic::update_appid_custom),
        )
        .route(
            "/api/appidentifications/imported/{id}",
            get(crate::generic::get_appid_imported).put(crate::generic::update_appid_imported),
        )
        .route(
            "/api/appidentifications/imported/{id}/reset",
            axum::routing::put(crate::generic::reset_appid_imported),
        )
        .route(
            "/api/appidentifications/{id}",
            axum::routing::delete(crate::generic::delete_appidentification),
        )
        .route(
            "/api/configuration/restServers",
            get(crate::generic::list_rest_servers),
        )
        .route(
            "/api/devices/apply",
            post(crate::generic::apply_devices_bulk),
        )
        .route(
            "/api/devices/latestVersions",
            get(crate::generic::latest_versions),
        )
        .route(
            "/api/devices/statistics",
            get(crate::generic::devices_statistics),
        )
        .route(
            "/api/devices/upgdSched",
            post(crate::generic::create_upgrade_schedule),
        )
        .route(
            "/api/devices/{id}/coords",
            axum::routing::put(crate::generic::update_device_coords),
        )
        .route(
            "/api/devices/{id}/hardware",
            axum::routing::put(crate::generic::update_device_hardware),
        )
        .route(
            "/api/devices/{id}/configuration",
            get(crate::generic::get_device_configuration),
        )
        .route(
            "/api/devices/{id}/cpu-optimization",
            get(crate::generic::get_device_cpu_optimization),
        )
        .route(
            "/api/devices/{id}/staticroutes",
            get(crate::generic::list_staticroutes).post(crate::generic::create_staticroute),
        )
        .route(
            "/api/devices/{id}/staticroutes/{route}",
            axum::routing::delete(crate::generic::delete_staticroute)
                .patch(crate::generic::update_staticroute),
        )
        .route(
            "/api/devices/{id}/dhcp",
            get(crate::generic::list_dhcp).post(crate::generic::create_dhcp),
        )
        .route(
            "/api/devices/{id}/dhcp/{dhcpId}",
            get(crate::generic::get_dhcp)
                .put(crate::generic::update_dhcp)
                .patch(crate::generic::patch_dhcp)
                .delete(crate::generic::delete_dhcp),
        )
        .route(
            "/api/devices/{id}/routing/ospf",
            get(crate::generic::get_ospf).put(crate::generic::put_ospf),
        )
        .route(
            "/api/devices/{id}/tunnels",
            get(crate::generic::list_device_tunnels),
        )
        .route(
            "/api/devices/{id}/upgdSched",
            post(crate::generic::create_device_upgrade_schedule),
        )
        .route(
            "/api/devices/{id}/send",
            post(crate::generic::send_device_job),
        )
        .route(
            "/api/devices/{id}/status",
            get(crate::generic::device_status),
        )
        .route(
            "/api/devices/{id}/statistics",
            get(crate::generic::device_statistics),
        )
        .route(
            "/api/devices/{id}/health",
            get(crate::generic::device_health),
        )
        .route(
            "/api/devices/{id}/routes",
            get(crate::generic::device_routes),
        )
        .route("/api/devices/{id}/logs", get(crate::generic::device_logs))
        .route(
            "/api/devices/{id}/traces",
            get(crate::generic::device_traces),
        )
        .route(
            "/api/devices/{id}/tunnelstats",
            get(crate::generic::device_tunnelstats),
        )
        .route(
            "/api/devices/{id}/bgp/status",
            get(crate::generic::device_bgp_status),
        )
        .route(
            "/api/devices/{id}/recoveryInfo",
            get(crate::generic::device_recovery_info),
        )
        .route(
            "/api/devices/{id}/interfaces/{interfaceId}/status",
            get(crate::generic::device_interface_status),
        )
        .route(
            "/api/devices/{id}/interfaces/{interfaceId}/action",
            post(crate::generic::device_interface_action),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            cors_middleware,
        ))
        .with_state(state)
}

type ApiResult<T> = Result<T, (StatusCode, Json<Value>)>;

pub(crate) fn api_error(status: StatusCode, message: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": message })))
}

pub(crate) fn internal_error<E: std::fmt::Display>(err: E) -> (StatusCode, Json<Value>) {
    eprintln!("internal error: {err}");
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
}

#[utoipa::path(
    get,
    path = "/version",
    tag = "public",
    responses(
        (status = 200, description = "The backend's compatibility version string", body = crate::openapi::VersionResponse),
    ),
)]
pub(crate) async fn version() -> Json<Value> {
    Json(json!({ "version": "6.5.1-reflexion.1" }))
}

#[utoipa::path(
    get,
    path = "/public/config",
    tag = "public",
    responses(
        (status = 200, description = "Public client configuration (captcha policy)", body = crate::openapi::PublicConfigResponse),
    ),
)]
pub(crate) async fn public_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "captchaSiteKey": state.config.captcha_site_key(),
        "captchaEnforced": state.config.captcha_enforced(),
    }))
}

/// Accepts a JSON string or a non-negative integer and normalizes
/// it to a string. The fork's register route reads the wire field
/// `numberSites` (its OpenAPI declares an integer) while the account
/// model stores the digit string `numSites`; both shapes occur.
fn de_digit_string_option<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StrOrInt {
        Str(String),
        Int(u64),
    }
    Ok(
        Option::<StrOrInt>::deserialize(deserializer)?.map(|value| match value {
            StrOrInt::Str(text) => text,
            StrOrInt::Int(number) => number.to_string(),
        }),
    )
}

/// Registration payload (golden master `RegisterRequest`, with the
/// fork's validation adopted in full).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RegisterBody {
    /// Login e-mail address.
    pub email: Option<String>,
    /// Initial password.
    pub password: Option<String>,
    /// First name.
    #[serde(rename = "userFirstName")]
    pub user_first_name: Option<String>,
    /// Last name.
    #[serde(rename = "userLastName")]
    pub user_last_name: Option<String>,
    /// Job title.
    #[serde(rename = "userJobTitle")]
    pub user_job_title: Option<String>,
    /// Phone number (optional).
    #[serde(rename = "userPhoneNumber")]
    pub user_phone_number: Option<String>,
    /// Account (company) name.
    #[serde(rename = "accountName")]
    pub account_name: Option<String>,
    /// 2-letter country code.
    pub country: Option<String>,
    /// Company size.
    #[serde(rename = "companySize")]
    pub company_size: Option<String>,
    /// Service type.
    #[serde(rename = "serviceType")]
    pub service_type: Option<String>,
    /// Number of sites. The wire name is `numberSites` (the fork's
    /// register route reads `req.body.numberSites` and maps it to
    /// the account model field `numSites`); the legacy name
    /// `numSites` is still accepted, and an integer value is
    /// normalized to the model's digit string.
    #[serde(
        rename = "numberSites",
        alias = "numSites",
        default,
        deserialize_with = "de_digit_string_option"
    )]
    pub num_sites: Option<String>,
    /// Turnstile token, when the server enforces a captcha.
    pub captcha: Option<String>,
}

/// Validates the registration payload with the fork's account
/// model rules; returns the first violation message.
fn validate_registration(body: &RegisterBody) -> Result<(), String> {
    let required: [(&str, &Option<String>); 10] = [
        ("email", &body.email),
        ("password", &body.password),
        ("userFirstName", &body.user_first_name),
        ("userLastName", &body.user_last_name),
        ("userJobTitle", &body.user_job_title),
        ("accountName", &body.account_name),
        ("country", &body.country),
        ("companySize", &body.company_size),
        ("serviceType", &body.service_type),
        ("numberSites", &body.num_sites),
    ];
    for (name, value) in required {
        match value {
            Some(text) if !text.trim().is_empty() => {}
            _ => return Err(format!("{name} is required")),
        }
    }
    let country = body.country.as_deref().unwrap_or_default();
    if country.len() != 2 || !country.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err("country must be a 2-letter code".to_string());
    }
    let company_size = body.company_size.as_deref().unwrap_or_default();
    if !(2..=15).contains(&company_size.len())
        || !company_size
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '+' | '-'))
    {
        return Err("companySize is invalid".to_string());
    }
    let service_type = body.service_type.as_deref().unwrap_or_default();
    if !(2..=20).contains(&service_type.len())
        || !service_type
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-'))
    {
        return Err("serviceType is invalid".to_string());
    }
    let num_sites = body.num_sites.as_deref().unwrap_or_default();
    if num_sites.is_empty()
        || num_sites.len() > 10
        || !num_sites.chars().all(|c| c.is_ascii_digit())
    {
        return Err("numberSites is invalid".to_string());
    }
    let email = body.email.as_deref().unwrap_or_default();
    if !email.contains('@') {
        return Err("email is invalid".to_string());
    }
    Ok(())
}

#[utoipa::path(
    post,
    path = "/users/register",
    tag = "users",
    request_body = RegisterBody,
    responses(
        (status = 200, description = "Registration accepted; a verification e-mail is sent", body = crate::openapi::RegisterResponse),
        (status = 400, description = "Validation failed, or the user is already registered", body = crate::openapi::ErrorBody),
        (status = 401, description = "Wrong captcha", body = crate::openapi::ErrorBody),
    ),
)]
pub(crate) async fn register(
    State(state): State<Arc<AppState>>,
    Json(body): Json<RegisterBody>,
) -> ApiResult<Response> {
    if verify_captcha(&state.config, body.captcha.as_deref()).await == CaptchaOutcome::WrongCaptcha
    {
        return Err(api_error(StatusCode::UNAUTHORIZED, "Wrong Captcha"));
    }
    if let Err(message) = validate_registration(&body) {
        return Err(api_error(StatusCode::BAD_REQUEST, &message));
    }
    let email = body.email.clone().unwrap_or_default();
    if state
        .store
        .get_user_by_username(&email)
        .await
        .map_err(internal_error)?
        .is_some()
    {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "A user with the given username is already registered",
        ));
    }

    let account_id = auth::new_id();
    let account_name = body.account_name.clone().unwrap_or_default();
    let account_payload = json!({
        "name": account_name,
        "country": body.country,
        "companySize": body.company_size,
        "serviceType": body.service_type,
        "numSites": body.num_sites,
    });
    state
        .store
        .insert_account(&AccountRecord {
            id: account_id.clone(),
            name: account_name,
            payload: account_payload,
        })
        .await
        .map_err(internal_error)?;

    let (hash, salt) = auth::hash_password(body.password.as_deref().unwrap_or_default());
    let user_id = auth::new_id();
    let verification_token = auth::new_verification_token();
    let user_payload = json!({
        "firstName": body.user_first_name,
        "lastName": body.user_last_name,
        "jobTitle": body.user_job_title,
        "phoneNumber": body.user_phone_number,
        "hash": hash,
        "salt": salt,
        "verificationToken": verification_token,
        "admin": false,
        "defaultAccount": account_id,
    });
    state
        .store
        .insert_user(&UserRecord {
            id: user_id.clone(),
            username: email.clone(),
            account_id: account_id.clone(),
            state: "unverified".to_string(),
            payload: user_payload,
        })
        .await
        .map_err(internal_error)?;

    let base = state
        .config
        .get_string("uiServerUrl")
        .unwrap_or_else(|| "https://localhost:3443".to_string());
    let link = format!("{base}/verify-account?id={user_id}&t={verification_token}");
    let _ = state.mailer.send(Mail {
        to: email,
        subject: "Verify your flexiWAN account".to_string(),
        body: format!("Welcome. Verify your account by opening this link:\n{link}\n"),
    });

    Ok((StatusCode::OK, Json(json!({ "status": "registered" }))).into_response())
}

/// Account-verification payload (golden master
/// `VerifyAccountRequest`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct VerifyBody {
    /// User id from the verification link.
    pub id: String,
    /// Token from the verification link.
    pub token: String,
}

#[utoipa::path(
    post,
    path = "/users/verify-account",
    tag = "users",
    request_body = VerifyBody,
    responses(
        (status = 200, description = "Account verified (or already verified)", body = crate::openapi::VerifyAccountResponse),
        (status = 400, description = "Invalid verification link", body = crate::openapi::ErrorBody),
    ),
)]
pub(crate) async fn verify_account(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VerifyBody>,
) -> ApiResult<Response> {
    let Some(mut user) = state
        .store
        .get_user_by_id(&body.id)
        .await
        .map_err(internal_error)?
    else {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Invalid verification link",
        ));
    };
    if user.state == "verified" {
        return Ok((
            StatusCode::OK,
            Json(json!({ "status": "account already verified" })),
        )
            .into_response());
    }
    let stored = user
        .payload
        .get("verificationToken")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if stored.is_empty() || stored != body.token {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Invalid verification link",
        ));
    }
    user.state = "verified".to_string();
    if let Some(obj) = user.payload.as_object_mut() {
        obj.remove("verificationToken");
    }
    state
        .store
        .update_user(&user)
        .await
        .map_err(internal_error)?;
    Ok((
        StatusCode::OK,
        Json(json!({ "status": "account verified" })),
    )
        .into_response())
}

/// Login payload (golden master `LoginRequest`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct LoginBody {
    /// Login name (e-mail address).
    pub username: String,
    /// Password.
    pub password: String,
    /// Turnstile token, when the server enforces a captcha.
    pub captcha: Option<String>,
}

#[utoipa::path(
    post,
    path = "/users/login",
    tag = "users",
    request_body = LoginBody,
    responses(
        (status = 200, description = "Logged in; the JWT is returned in the Refresh-JWT response header", body = crate::openapi::LoginResponse),
        (status = 401, description = "Wrong captcha, bad credentials, or unverified account", body = crate::openapi::ErrorBody),
    ),
)]
pub(crate) async fn login(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LoginBody>,
) -> ApiResult<Response> {
    if verify_captcha(&state.config, body.captcha.as_deref()).await == CaptchaOutcome::WrongCaptcha
    {
        return Err(api_error(StatusCode::UNAUTHORIZED, "Wrong Captcha"));
    }
    let user = state
        .store
        .get_user_by_username(&body.username)
        .await
        .map_err(internal_error)?;
    let Some(user) = user else {
        return Err(api_error(
            StatusCode::UNAUTHORIZED,
            "Incorrect username or password",
        ));
    };
    let hash = user
        .payload
        .get("hash")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let salt = user
        .payload
        .get("salt")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !auth::verify_password(&body.password, hash, salt) {
        return Err(api_error(
            StatusCode::UNAUTHORIZED,
            "Incorrect username or password",
        ));
    }
    if user.state != "verified" {
        return Err(api_error(
            StatusCode::UNAUTHORIZED,
            "Account not verified, check your e-mail and verify",
        ));
    }
    let admin = user
        .payload
        .get("admin")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let token = auth::issue_refresh_token(
        &state.config.user_token_secret(),
        &user.id,
        &user.username,
        admin,
        state.config.user_refresh_token_expiration(),
    )
    .map_err(internal_error)?;
    let first = user
        .payload
        .get("firstName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let last = user
        .payload
        .get("lastName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let name = format!("{first} {last}").trim().to_string();
    let mut response = (
        StatusCode::OK,
        Json(json!({ "name": name, "status": "ok" })),
    )
        .into_response();
    if let Ok(value) = token.parse() {
        response.headers_mut().insert("Refresh-JWT", value);
    }
    Ok(response)
}

/// Authenticates a request from its `Authorization: Bearer` header.
/// The `APIKEY` header alone is not sufficient (measured behaviour
/// of both Node backends).
pub(crate) fn authenticate(state: &AppState, headers: &HeaderMap) -> ApiResult<Claims> {
    let Some(raw) = headers.get("authorization").and_then(|v| v.to_str().ok()) else {
        return Err(api_error(StatusCode::UNAUTHORIZED, "No auth token"));
    };
    let Some(token) = raw.strip_prefix("Bearer ") else {
        return Err(api_error(StatusCode::UNAUTHORIZED, "No auth token"));
    };
    auth::verify_token_with_previous(
        &state.config.user_token_secret(),
        state.config.user_token_secret_previous().as_deref(),
        token,
    )
    .map_err(|_| api_error(StatusCode::UNAUTHORIZED, "Invalid token"))
}

#[utoipa::path(
    get,
    path = "/accounts",
    tag = "accounts",
    security(("bearerAuth" = [])),
    responses(
        (status = 200, description = "The caller's accounts (free-form account documents)", body = serde_json::Value),
        (status = 401, description = "No or invalid auth token", body = crate::openapi::ErrorBody),
    ),
)]
pub(crate) async fn list_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let claims = authenticate(&state, &headers)?;
    let Some(user) = state
        .store
        .get_user_by_id(&claims.user_id)
        .await
        .map_err(internal_error)?
    else {
        return Err(api_error(StatusCode::UNAUTHORIZED, "Invalid token"));
    };
    let Some(account) = state
        .store
        .get_account(&user.account_id)
        .await
        .map_err(internal_error)?
    else {
        return Ok(Json(json!([])).into_response());
    };
    let mut doc = account.payload.clone();
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("_id".to_string(), json!(account.id));
        obj.insert("name".to_string(), json!(account.name));
    }
    Ok(Json(json!([doc])).into_response())
}
