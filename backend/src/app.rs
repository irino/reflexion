//! HTTP API (axum). This slice implements the auth surface of the
//! golden master — registration, account verification, login, the
//! public configuration and the version endpoint — plus one
//! authenticated read (`GET /api/accounts`) as the contract-test
//! anchor. Error bodies follow the backends' `{"error": message}`
//! shape.

use crate::auth::{self, Claims};
use crate::captcha::{verify_captcha, CaptchaOutcome};
use crate::config::Config;
use crate::mail::{LogMailer, Mail, Mailer};
use crate::store::{AccountRecord, Store, UserRecord};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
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
    /// Builds the state with the log mailer (development default).
    pub fn new(config: Config, store: Store) -> Arc<AppState> {
        Arc::new(AppState {
            config,
            store,
            mailer: Arc::new(LogMailer::default()),
            channels: Arc::new(crate::device_api::ChannelRegistry::default()),
        })
    }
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
            get(crate::resources::get_organization).delete(crate::resources::delete_organization),
        )
        .route("/api/members", get(crate::resources::list_members))
        .route(
            "/api/members/{id}",
            axum::routing::delete(crate::resources::delete_member),
        )
        .route(
            "/api/tokens",
            get(crate::resources::list_tokens).post(crate::resources::create_token),
        )
        .route(
            "/api/tokens/{id}",
            axum::routing::delete(crate::resources::delete_token),
        )
        .route("/api/devices", get(crate::resources::list_devices))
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

async fn version() -> Json<Value> {
    Json(json!({ "version": "6.5.1-reflexion.1" }))
}

async fn public_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "captchaSiteKey": state.config.captcha_site_key(),
        "captchaEnforced": state.config.captcha_enforced(),
    }))
}

/// Registration payload (golden master `RegisterRequest`, with the
/// fork's validation adopted in full).
#[derive(Debug, Deserialize)]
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
    /// Number of sites (digit string).
    #[serde(rename = "numSites")]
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
        ("numSites", &body.num_sites),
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
        return Err("numSites is invalid".to_string());
    }
    let email = body.email.as_deref().unwrap_or_default();
    if !email.contains('@') {
        return Err("email is invalid".to_string());
    }
    Ok(())
}

async fn register(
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
#[derive(Debug, Deserialize)]
pub struct VerifyBody {
    /// User id from the verification link.
    pub id: String,
    /// Token from the verification link.
    pub token: String,
}

async fn verify_account(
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
#[derive(Debug, Deserialize)]
pub struct LoginBody {
    /// Login name (e-mail address).
    pub username: String,
    /// Password.
    pub password: String,
    /// Turnstile token, when the server enforces a captcha.
    pub captcha: Option<String>,
}

async fn login(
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
    auth::verify_token(&state.config.user_token_secret(), token)
        .map_err(|_| api_error(StatusCode::UNAUTHORIZED, "Invalid token"))
}

async fn list_accounts(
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
