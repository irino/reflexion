// SPDX-License-Identifier: Apache-2.0
//! The HTTP client and its transport.
//!
//! The transport is hand-written (see the crate-level docs for why)
//! and encodes the backends' measured behaviour:
//!
//! - the JWT travels in the `Refresh-JWT` response header, and a
//!   rotated token returned by *any* response is adopted for the
//!   following requests; an empty header value means "no rotation"
//!   and is ignored (adopting it would erase the session);
//! - an empty 2xx body is decoded as JSON `null`, because successful
//!   responses — notably DELETEs — may have no body even where the
//!   golden master declares a schema;
//! - non-success bodies are decoded into [`ApiError::Http`] with
//!   the backend's own error message.

use crate::error::{backend_message, ApiError};
use crate::models::{
    Device, LoginRequest, LoginResponse, PublicConfig, RegisterRequest, VerifyAccountRequest,
};
use serde::de::DeserializeOwned;
use serde::Serialize;

pub mod apps;
pub mod device_network;
pub mod devices;
pub mod jobs_tokens;
pub mod members_accounts;
pub mod misc;
pub mod network_services;
pub mod notifications;
pub mod orgs_billing;
pub mod policies;
pub mod qos;
pub mod stats_tunnels_peers;

/// Pushes `value` into a query-pair list when it is `Some`.
///
/// Group endpoint methods build their query string with this
/// helper so the wire encoding stays uniform: parameters the
/// caller left as `None` are omitted entirely.
pub(crate) fn push_opt<'a>(
    query: &mut Vec<(&'a str, String)>,
    name: &'a str,
    value: Option<impl ToString>,
) {
    if let Some(value) = value {
        query.push((name, value.to_string()));
    }
}

/// Client for one backend, holding the JWT after a successful login
/// and an optional API key.
#[derive(Debug, Clone)]
pub struct Client {
    base_url: String,
    token: Option<String>,
    api_key: Option<String>,
    allow_invalid_certs: bool,
    http: reqwest::Client,
}

/// Extracts a rotated JWT from a `Refresh-JWT` response header.
///
/// The backend's auth middleware sets the header to an *empty*
/// string on responses that do not rotate the token; adopting that
/// literally would erase the session token and fail every following
/// request with 401, so empty values are ignored.
fn rotated_token(header: Option<&reqwest::header::HeaderValue>) -> Option<String> {
    let value = header?.to_str().ok()?.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

impl Client {
    /// Creates a client for `base_url` (a trailing slash is
    /// optional).
    ///
    /// The client starts unauthenticated; call [`Client::login`] or
    /// [`Client::set_token`] before using the authenticated
    /// endpoints.
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_options(base_url, false)
    }

    /// Creates a client, optionally accepting invalid TLS
    /// certificates.
    ///
    /// `allow_invalid_certs` exists for development against the
    /// backends' self-signed localhost certificates.
    pub fn with_options(base_url: impl Into<String>, allow_invalid_certs: bool) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        Client {
            http: build_http_client(allow_invalid_certs),
            base_url,
            token: None,
            api_key: None,
            allow_invalid_certs,
        }
    }

    /// Returns the backend base URL this client talks to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Whether this client accepts invalid TLS certificates.
    pub fn allows_invalid_certs(&self) -> bool {
        self.allow_invalid_certs
    }

    /// Returns the current JWT, if the client is authenticated.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Sets the JWT directly, for example when resuming a saved
    /// session.
    pub fn set_token(&mut self, token: impl Into<String>) {
        self.token = Some(token.into());
    }

    /// Drops the current JWT, returning the client to the
    /// unauthenticated state.
    pub fn clear_token(&mut self) {
        self.token = None;
    }

    /// Returns the configured API key, if any.
    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }

    /// Sets the API key sent as the `APIKEY` header on every
    /// request.
    ///
    /// Note the golden master's measured behaviour: an API key
    /// alone does not authenticate *user* endpoints (it answers 401,
    /// like an unauthenticated request). The key is still part of
    /// the API surface — some deployments and non-user flows use
    /// it — so the client can send it alongside, or instead of, a
    /// JWT.
    pub fn set_api_key(&mut self, api_key: impl Into<String>) {
        self.api_key = Some(api_key.into());
    }

    /// Drops the configured API key.
    pub fn clear_api_key(&mut self) {
        self.api_key = None;
    }

    /// Logs in with a user name and password
    /// (`POST /api/users/login`).
    ///
    /// On success the JWT from the `Refresh-JWT` response header is
    /// stored in the client and the response body (user name and
    /// status) is returned. Fails with [`ApiError::MissingToken`]
    /// if the backend answers successfully but sends no token.
    pub async fn login(&mut self, request: &LoginRequest) -> Result<LoginResponse, ApiError> {
        let body: LoginResponse = self
            .request_json(reqwest::Method::POST, "/api/users/login", Some(request))
            .await?;
        if self.token.is_none() {
            return Err(ApiError::MissingToken);
        }
        Ok(body)
    }

    /// Registers a new user account (`POST /api/users/register`).
    ///
    /// This endpoint does not need a JWT. The backend answers 200
    /// with an empty body and sends a verification e-mail; the
    /// account becomes usable after [`Client::verify_account`].
    pub async fn register(&mut self, request: &RegisterRequest) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(reqwest::Method::POST, "/api/users/register", Some(request))
            .await?;
        Ok(())
    }

    /// Verifies a registered account with the id and token from the
    /// verification e-mail (`POST /api/users/verify-account`).
    pub async fn verify_account(&mut self, request: &VerifyAccountRequest) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(
                reqwest::Method::POST,
                "/api/users/verify-account",
                Some(request),
            )
            .await?;
        Ok(())
    }

    /// Fetches the public server configuration
    /// (`GET /api/public/config`), which reports whether the
    /// backend enforces a captcha on login and registration.
    ///
    /// The official backend has no such endpoint, so callers treat
    /// an error as "captcha not enforced".
    pub async fn public_config(&mut self) -> Result<PublicConfig, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            "/api/public/config",
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists all devices visible to the logged-in user
    /// (`GET /api/devices`).
    ///
    /// The backend resolves the device list through the user's
    /// default organization and answers HTTP 500 while none is
    /// selected.
    pub async fn list_devices(&mut self) -> Result<Vec<Device>, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            "/api/devices",
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches an arbitrary JSON document (`GET`, full `/api/...`
    /// path) as an untyped [`serde_json::Value`].
    ///
    /// For loosely-typed collections whose schemas are large and
    /// nested (policies, configurations, statistics) and for
    /// callers — the reference frontend's generic screens — that
    /// render documents without modelling every property. Typed
    /// methods remain the preferred surface where they exist.
    pub async fn get_value(&mut self, path: &str) -> Result<serde_json::Value, ApiError> {
        self.request_json(reqwest::Method::GET, path, None::<&serde_json::Value>)
            .await
    }

    /// Fetches a JSON array of loosely-typed documents (`GET`,
    /// full `/api/...` path); see [`Client::get_value`].
    ///
    /// Fails with [`ApiError::Decode`] when the response is not a
    /// JSON array.
    pub async fn list_values(&mut self, path: &str) -> Result<Vec<serde_json::Value>, ApiError> {
        let value = self.get_value(path).await?;
        match value {
            serde_json::Value::Array(items) => Ok(items),
            other => Err(ApiError::Decode(format!(
                "expected a JSON array, got {other}"
            ))),
        }
    }

    /// Creates a loosely-typed document (`POST`, full `/api/...`
    /// path) and returns the stored document; see
    /// [`Client::get_value`]. The reference frontend's per-field
    /// editors send the whole edited draft through here so fields
    /// the editor does not model survive the round-trip verbatim.
    pub async fn create_value(
        &mut self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ApiError> {
        self.request_json(reqwest::Method::POST, path, Some(body))
            .await
    }

    /// Updates a loosely-typed document (`PUT`, full `/api/...`
    /// path) and returns the stored document; see
    /// [`Client::create_value`].
    pub async fn update_value(
        &mut self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ApiError> {
        self.request_json(reqwest::Method::PUT, path, Some(body))
            .await
    }

    /// Sends a DELETE request (full `/api/...` path) and discards
    /// the JSON body, if any; see [`Client::get_value`].
    pub async fn delete_value(&mut self, path: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(reqwest::Method::DELETE, path, None::<&serde_json::Value>)
            .await?;
        Ok(())
    }

    /// Joins a path onto the base URL. `path` must start with `/`.
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    /// Performs a request with an optional JSON body and decodes the
    /// JSON response.
    ///
    /// Sends the JWT as `Authorization: Bearer …` and the API key
    /// as the `APIKEY` header when configured. Adopts a rotated JWT
    /// from the response's `Refresh-JWT` header (see
    /// [`rotated_token`]).
    async fn request_json<B, T>(
        &mut self,
        method: reqwest::Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ApiError>
    where
        B: Serialize + ?Sized,
        T: DeserializeOwned,
    {
        self.request_with_query(method, path, &[], body).await
    }

    /// Like [`Client::request_json`], with query parameters.
    ///
    /// `query` holds already-filtered name/value pairs (see
    /// [`push_opt`]); the pairs are URL-encoded by the transport.
    pub(crate) async fn request_with_query<B, T>(
        &mut self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&B>,
    ) -> Result<T, ApiError>
    where
        B: Serialize + ?Sized,
        T: DeserializeOwned,
    {
        let mut request = self.http.request(method, self.url(path));
        if !query.is_empty() {
            request = request.query(query);
        }
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some(api_key) = &self.api_key {
            request = request.header("APIKEY", api_key.clone());
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;
        let status = response.status();
        if let Some(token) = rotated_token(response.headers().get("refresh-jwt")) {
            self.token = Some(token);
        }
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::Http {
                status: status.as_u16(),
                message: backend_message(&text),
            });
        }
        // Some endpoints answer with an empty body on success;
        // treat that as a JSON null instead of a decode error.
        let text = if text.trim().is_empty() {
            "null"
        } else {
            &text
        };
        serde_json::from_str(text).map_err(|error| ApiError::Decode(error.to_string()))
    }
}

/// Builds the underlying HTTP client for the current platform.
///
/// `danger_accept_invalid_certs` does not exist on wasm32
/// reqwest's builder (the browser enforces certificate validity
/// there), so the option is cfg-gated exactly as the frontend's
/// own client gated it before the frontend moved onto this
/// crate.
fn build_http_client(allow_invalid_certs: bool) -> reqwest::Client {
    let builder = reqwest::Client::builder();
    #[cfg(not(target_arch = "wasm32"))]
    let builder = if allow_invalid_certs {
        builder.danger_accept_invalid_certs(true)
    } else {
        builder
    };
    #[cfg(target_arch = "wasm32")]
    let _ = allow_invalid_certs;
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_trailing_slash_is_trimmed() {
        let client = Client::new("https://localhost:3443/");
        assert_eq!(client.base_url(), "https://localhost:3443");
        assert_eq!(
            client.url("/api/devices"),
            "https://localhost:3443/api/devices"
        );
    }

    #[test]
    fn new_client_is_unauthenticated_and_keyless() {
        let mut client = Client::new("https://localhost:3443");
        assert_eq!(client.token(), None);
        assert_eq!(client.api_key(), None);
        client.set_token("jwt");
        client.set_api_key("key");
        assert_eq!(client.token(), Some("jwt"));
        assert_eq!(client.api_key(), Some("key"));
        client.clear_token();
        client.clear_api_key();
        assert_eq!(client.token(), None);
        assert_eq!(client.api_key(), None);
    }

    #[test]
    fn rotated_token_ignores_empty_header() {
        use reqwest::header::HeaderValue;
        assert_eq!(rotated_token(None), None);
        assert_eq!(rotated_token(Some(&HeaderValue::from_static(""))), None);
        assert_eq!(rotated_token(Some(&HeaderValue::from_static("  "))), None);
        assert_eq!(
            rotated_token(Some(&HeaderValue::from_static("a.b.c"))),
            Some("a.b.c".to_string())
        );
    }
}
