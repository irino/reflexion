//! HTTP client for the flexiWAN-compatible Northbound REST API.
//!
//! The client implements the parts of the API the reference frontend
//! needs: login, devices (list, details, approval), organizations
//! (list, creation, selection), registration tokens (list, creation)
//! and members (list).
//!
//! # Authentication
//!
//! Login is `POST /api/users/login` with a JSON body of
//! `{ "username": ..., "password": ... }`. Unlike the OpenAPI document
//! suggests, the JWT is not in the response body: the backend returns it
//! in the **`Refresh-JWT` response header** (verified against the official
//! backend on 2026-11-28). Authenticated requests then carry it as
//! `Authorization: Bearer <jwt>`. An `APIKEY` header alone does not
//! authenticate user requests.

use crate::models::{
    ApproveDeviceRequest, Device, InviteMemberRequest, InviteMemberResponse, LoginRequest,
    LoginResponse, Member, Organization, OrganizationRequest, SelectOrganizationRequest, Token,
    TokenRequest, Tunnel,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fmt;

/// Base URL used when the user does not configure another backend.
pub const DEFAULT_BASE_URL: &str = "https://localhost:3443";

/// Errors returned by [`ApiClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The backend answered with a non-success HTTP status.
    Http {
        /// HTTP status code.
        status: u16,
        /// Response body text (usually a JSON `{"error": ...}` document).
        message: String,
    },
    /// The request never produced a usable HTTP response.
    Transport(String),
    /// The response body could not be decoded as the expected type.
    Decode(String),
    /// Login succeeded at the HTTP level but carried no JWT header.
    MissingToken,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            ApiError::Transport(detail) => write!(f, "request failed: {detail}"),
            ApiError::Decode(detail) => write!(f, "could not decode the response: {detail}"),
            ApiError::MissingToken => {
                write!(f, "the login response did not include a token")
            }
        }
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    /// Whether the error means the session is no longer authenticated
    /// (HTTP 401), so the UI should drop the session and ask the user
    /// to log in again.
    pub fn is_auth_error(&self) -> bool {
        matches!(self, ApiError::Http { status: 401, .. })
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            ApiError::Http {
                status: status.as_u16(),
                message: error.to_string(),
            }
        } else if error.is_decode() {
            ApiError::Decode(error.to_string())
        } else {
            ApiError::Transport(error.to_string())
        }
    }
}

/// Client for one backend, holding the JWT after a successful login.
#[derive(Debug, Clone)]
pub struct ApiClient {
    base_url: String,
    token: Option<String>,
    allow_invalid_certs: bool,
    http: reqwest::Client,
}

impl ApiClient {
    /// Creates a client for `base_url` (a trailing slash is optional).
    ///
    /// The client starts unauthenticated; call [`ApiClient::login`] or
    /// [`ApiClient::set_token`] before using the authenticated endpoints.
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_options(base_url, false)
    }

    /// Creates a client, optionally accepting invalid TLS certificates.
    ///
    /// `allow_invalid_certs` exists for development against the official
    /// backend's self-signed localhost certificate. It has no effect in
    /// the web build, where the browser enforces certificate validity.
    pub fn with_options(base_url: impl Into<String>, allow_invalid_certs: bool) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        ApiClient {
            http: build_http_client(allow_invalid_certs),
            base_url,
            token: None,
            allow_invalid_certs,
        }
    }

    /// Returns the backend base URL this client talks to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Returns the current JWT, if the client is authenticated.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Sets the JWT directly, for example when resuming a saved session.
    pub fn set_token(&mut self, token: impl Into<String>) {
        self.token = Some(token.into());
    }

    /// Whether this client accepts invalid TLS certificates.
    pub fn allows_invalid_certs(&self) -> bool {
        self.allow_invalid_certs
    }

    /// Logs in with a user name and password.
    ///
    /// On success the JWT from the `Refresh-JWT` response header is stored
    /// in the client and the response body (user name and status) is
    /// returned.
    pub async fn login(
        &mut self,
        username: &str,
        password: &str,
    ) -> Result<LoginResponse, ApiError> {
        let request = LoginRequest {
            username: username.to_string(),
            password: password.to_string(),
        };
        let body: LoginResponse = self
            .request_json(reqwest::Method::POST, "/api/users/login", Some(&request))
            .await?;
        if self.token.is_none() {
            return Err(ApiError::MissingToken);
        }
        Ok(body)
    }

    /// Lists all devices visible to the logged-in user.
    ///
    /// The backend resolves the device list through the user's default
    /// organization and answers HTTP 500 while none is selected.
    pub async fn list_devices(&mut self) -> Result<Vec<Device>, ApiError> {
        self.get_json("/api/devices").await
    }

    /// Fetches one device by its backend identifier.
    pub async fn get_device(&mut self, id: &str) -> Result<Device, ApiError> {
        self.get_json(&format!("/api/devices/{id}")).await
    }

    /// Approves a registered device (`PUT /api/devices/{id}`).
    pub async fn approve_device(&mut self, id: &str) -> Result<Device, ApiError> {
        let request = ApproveDeviceRequest { is_approved: true };
        self.request_json(
            reqwest::Method::PUT,
            &format!("/api/devices/{id}"),
            Some(&request),
        )
        .await
    }

    /// Lists all organizations visible to the logged-in user.
    pub async fn list_organizations(&mut self) -> Result<Vec<Organization>, ApiError> {
        self.get_json("/api/organizations").await
    }

    /// Creates an organization and makes it the user's default.
    ///
    /// `group` is a group *name*; the backend requires it. On success the
    /// backend also returns a rotated JWT, which the client adopts.
    pub async fn create_organization(
        &mut self,
        name: &str,
        group: &str,
    ) -> Result<Organization, ApiError> {
        let request = OrganizationRequest {
            name: name.to_string(),
            group: group.to_string(),
        };
        self.request_json(reqwest::Method::POST, "/api/organizations", Some(&request))
            .await
    }

    /// Selects an existing organization as the user's default.
    ///
    /// Several endpoints (devices, tokens, members) fail on the backend
    /// until a default organization is set. On success the backend
    /// returns the organization and a rotated JWT, which the client
    /// adopts.
    pub async fn select_organization(&mut self, org_id: &str) -> Result<Organization, ApiError> {
        let request = SelectOrganizationRequest {
            org: org_id.to_string(),
        };
        self.request_json(
            reqwest::Method::POST,
            "/api/organizations/select",
            Some(&request),
        )
        .await
    }

    /// Lists the device registration tokens of the current account.
    pub async fn list_tokens(&mut self) -> Result<Vec<Token>, ApiError> {
        self.get_json("/api/tokens").await
    }

    /// Creates a device registration token for an organization.
    ///
    /// The token value is generated by the backend; the request only
    /// carries the token name and the organization identifier.
    pub async fn create_token(&mut self, name: &str, org: &str) -> Result<Token, ApiError> {
        let request = TokenRequest {
            name: name.to_string(),
            org: org.to_string(),
        };
        self.request_json(reqwest::Method::POST, "/api/tokens", Some(&request))
            .await
    }

    /// Lists the memberships visible to the logged-in user.
    pub async fn list_members(&mut self) -> Result<Vec<Member>, ApiError> {
        self.get_json("/api/members").await
    }

    /// Invites a new member (`POST /api/members`).
    ///
    /// The backend creates an unverified user (or reuses an existing
    /// one), attaches the requested membership and mails an invitation.
    /// It requires the inviting user to have a default organization.
    pub async fn invite_member(
        &mut self,
        invite: &InviteMemberRequest,
    ) -> Result<InviteMemberResponse, ApiError> {
        self.request_json(reqwest::Method::POST, "/api/members", Some(invite))
            .await
    }

    /// Lists the active tunnels of the user's default organization.
    ///
    /// Endpoint devices are populated by the backend. Like the device
    /// list, this endpoint answers HTTP 500 while the user has no
    /// default organization.
    pub async fn list_tunnels(&mut self) -> Result<Vec<Tunnel>, ApiError> {
        self.get_json("/api/tunnels").await
    }

    /// Joins a path onto the base URL. `path` must start with `/`.
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    /// Performs an authenticated GET request and decodes the JSON body.
    async fn get_json<T: DeserializeOwned>(&mut self, path: &str) -> Result<T, ApiError> {
        self.request_json(reqwest::Method::GET, path, None::<&serde_json::Value>)
            .await
    }

    /// Performs a request with an optional JSON body and decodes the
    /// JSON response.
    ///
    /// The backend rotates the JWT on some operations (login,
    /// organization creation and selection) by returning a fresh token in
    /// the `Refresh-JWT` response header; any such token is adopted so
    /// subsequent requests keep working.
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
        let mut request = self.http.request(method, self.url(path));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;
        let status = response.status();
        if let Some(token) = response
            .headers()
            .get("refresh-jwt")
            .and_then(|value| value.to_str().ok())
        {
            self.token = Some(token.to_owned());
        }
        if !status.is_success() {
            let message = response.text().await.unwrap_or_default();
            return Err(ApiError::Http {
                status: status.as_u16(),
                message,
            });
        }
        response
            .json()
            .await
            .map_err(|error| ApiError::Decode(error.to_string()))
    }
}

/// Builds the underlying HTTP client for the current platform.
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
        let client = ApiClient::new("https://localhost:3443/");
        assert_eq!(client.base_url(), "https://localhost:3443");
        assert_eq!(
            client.url("/api/devices"),
            "https://localhost:3443/api/devices"
        );
    }

    #[test]
    fn new_client_is_unauthenticated() {
        let mut client = ApiClient::new(DEFAULT_BASE_URL);
        assert_eq!(client.token(), None);
        client.set_token("jwt");
        assert_eq!(client.token(), Some("jwt"));
    }

    #[test]
    fn auth_error_detection_matches_only_401() {
        assert!(ApiError::Http {
            status: 401,
            message: String::new(),
        }
        .is_auth_error());
        assert!(!ApiError::Http {
            status: 500,
            message: String::new(),
        }
        .is_auth_error());
        assert!(!ApiError::MissingToken.is_auth_error());
    }

    #[test]
    fn error_display_is_informative() {
        let error = ApiError::Http {
            status: 401,
            message: "{\"error\":\"No auth token\"}".to_string(),
        };
        assert!(error.to_string().contains("401"));
        assert_eq!(
            ApiError::MissingToken.to_string(),
            "the login response did not include a token"
        );
    }
}
