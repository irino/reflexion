// SPDX-License-Identifier: Apache-2.0
//! Hand-written data models for the golden master API.
//!
//! Each type mirrors one schema of the golden master
//! (`components/schemas/...`), named in its doc comment. The field
//! decisions — which fields are optional, how `_id` is renamed, when
//! `captcha` is omitted — follow the Dioxus reference frontend, whose
//! models were verified against the official v6.3.37 and aikonlee
//! v6.5.1 backends on 2026-11-28/29. Models are deliberately
//! tolerant: fields the client does not model are ignored, and
//! optional fields default to `None` when the backend omits them.

use serde::{Deserialize, Serialize};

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

pub use apps::*;
pub use device_network::*;
pub use devices::*;
pub use jobs_tokens::*;
pub use members_accounts::*;
pub use misc::*;
pub use network_services::*;
pub use notifications::*;
pub use orgs_billing::*;
pub use policies::*;
pub use qos::*;
pub use stats_tunnels_peers::*;

/// Credentials sent to `POST /api/users/login`.
///
/// Golden master schema: `LoginRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoginRequest {
    /// Login name (the account e-mail address).
    pub username: String,
    /// Account password.
    pub password: String,
    /// Cloudflare Turnstile token. Sent only when the backend
    /// enforces a captcha (see [`PublicConfig`]); omitted otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captcha: Option<String>,
}

/// Body of a successful login response.
///
/// Golden master schema: `LoginResponse`. The JWT itself is *not*
/// part of the body; the backend returns it in the `Refresh-JWT`
/// response header (see [`crate::Client::login`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LoginResponse {
    /// Display name of the logged-in user.
    pub name: String,
    /// Status text reported by the backend (for example
    /// `"logged in"`).
    pub status: String,
}

/// Public server configuration from `GET /api/public/config`.
///
/// The golden master declares this shape inline in the operation
/// (there is no named `PublicConfig` schema). Served without
/// authentication so login and registration forms can learn whether
/// the backend enforces a captcha. The official backend has no such
/// endpoint; callers treat a failed fetch as "captcha not enforced".
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct PublicConfig {
    /// Turnstile site key, when the backend has one configured.
    #[serde(rename = "captchaSiteKey", default)]
    pub captcha_site_key: Option<String>,
    /// Whether login and registration require a captcha token.
    #[serde(rename = "captchaEnforced", default)]
    pub captcha_enforced: Option<bool>,
}

/// Accepts a JSON string or a non-negative integer and normalizes
/// it to a string (the fork's OpenAPI declares `numberSites` as an
/// integer; its account model stores a digit string).
fn de_digit_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StrOrInt {
        Str(String),
        Int(u64),
    }
    Ok(match StrOrInt::deserialize(deserializer)? {
        StrOrInt::Str(text) => text,
        StrOrInt::Int(number) => number.to_string(),
    })
}

/// Body of `POST /api/users/register`.
///
/// Golden master schema: `RegisterRequest`. Field names follow the
/// backend's register handler, which mixes plain names (`email`,
/// `password`) with prefixed ones (`userFirstName`, `accountName`).
/// The required set and the field patterns follow the aikonlee fork
/// account model (golden master decision 2026-11-29); the patterns
/// are enforced by the backend and are deliberately *not*
/// re-validated here — the hand-written client keeps plain strings
/// so the backend stays the single authority on validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    /// Login e-mail address; also becomes the user name.
    pub email: String,
    /// Initial password (validated by the backend's password
    /// policy).
    pub password: String,
    /// First name of the user.
    #[serde(rename = "userFirstName")]
    pub user_first_name: String,
    /// Last name of the user.
    #[serde(rename = "userLastName")]
    pub user_last_name: String,
    /// Job title of the user (required by the backend).
    #[serde(rename = "userJobTitle")]
    pub user_job_title: String,
    /// Phone number of the user, if provided.
    #[serde(
        rename = "userPhoneNumber",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_phone_number: Option<String>,
    /// Name of the account (company) to create.
    #[serde(rename = "accountName")]
    pub account_name: String,
    /// Country of the account as a 2-letter code (required by the
    /// backend).
    pub country: String,
    /// Company size, digits/dash/plus (required by the backend).
    #[serde(rename = "companySize")]
    pub company_size: String,
    /// Service type of the company (required by the backend).
    #[serde(rename = "serviceType")]
    pub service_type: String,
    /// Number of sites planned (required by the backend). The wire
    /// name is `numberSites`: the fork's register route reads
    /// `req.body.numberSites` and maps it to the account model field
    /// `numSites`. The legacy name `numSites` is still accepted on
    /// input, and an integer value is normalized to a digit string.
    #[serde(
        rename = "numberSites",
        alias = "numSites",
        deserialize_with = "de_digit_string"
    )]
    pub num_sites: String,
    /// Cloudflare Turnstile token. Sent only when the backend
    /// enforces a captcha (see [`PublicConfig`]); omitted otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captcha: Option<String>,
}

/// Body of `POST /api/users/verify-account`.
///
/// Golden master schema: `VerifyAccountRequest`. The verification
/// e-mail links to `verify-account?id=<userId>&t=<token>`; the
/// client posts those two values here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyAccountRequest {
    /// Identifier of the user to verify (the `id` link parameter).
    pub id: String,
    /// Verification token (the `t` link parameter).
    pub token: String,
}

/// A network device managed by the backend, as returned by
/// `GET /api/devices`.
///
/// Golden master schema: `Device`. That schema declares dozens of
/// properties (interfaces, DHCP leases, firewall rules, …) and no
/// `required` list; list responses are sparse documents. This model
/// keeps the identifying and state fields a client typically lists,
/// with the same tolerance decisions as the reference frontend;
/// unmodelled properties are ignored.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Device {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Device name.
    pub name: String,
    /// Free-form description, if set.
    #[serde(default)]
    pub description: Option<String>,
    /// Host name reported by the device agent, once known.
    #[serde(default)]
    pub hostname: Option<String>,
    /// Site the device belongs to, if assigned.
    #[serde(default)]
    pub site: Option<String>,
    /// Identifier of the organization that owns the device.
    #[serde(default)]
    pub org: Option<String>,
    /// Whether an administrator has approved the device.
    #[serde(default, rename = "isApproved")]
    pub is_approved: Option<bool>,
    /// Whether the device currently holds a connection to the
    /// backend.
    #[serde(default, rename = "isConnected")]
    pub is_connected: Option<bool>,
    /// Geographic coordinates `[latitude, longitude]`, if set
    /// (the world-map dashboard plots these). The fork seeds them
    /// from GeoIP at registration and the operator can replace
    /// them through `PUT /api/devices/{id}/coords`.
    #[serde(default)]
    pub coords: Option<Vec<f64>>,
    /// The last configuration the backend applied,
    /// including its disclosure `notes` (F81: syncgen
    /// counted degradations plus the agent's plan notes,
    /// merged by the backend). Present on apply responses
    /// and device reads after a successful apply.
    #[serde(default, rename = "lastAppliedConfig")]
    pub last_applied_config: Option<serde_json::Value>,
}

impl Device {
    /// The apply disclosure notes from
    /// `lastAppliedConfig.notes`, verbatim. Absent
    /// config or notes is empty; a present non-string
    /// entry is skipped here because the backend
    /// validates the producer shape by name before
    /// storing it (F81).
    pub fn apply_notes(&self) -> Vec<String> {
        self.last_applied_config
            .as_ref()
            .and_then(|config| config.get("notes"))
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_request_omits_captcha_when_unset() {
        let value = serde_json::to_value(LoginRequest {
            username: "a@example.com".to_string(),
            password: "secret".to_string(),
            captcha: None,
        })
        .unwrap();
        assert_eq!(value["username"], "a@example.com");
        assert!(value.get("captcha").is_none());

        let value = serde_json::to_value(LoginRequest {
            username: "a@example.com".to_string(),
            password: "secret".to_string(),
            captcha: Some("turnstile-token".to_string()),
        })
        .unwrap();
        assert_eq!(value["captcha"], "turnstile-token");
    }

    #[test]
    fn login_response_parses_observed_body() {
        // Body shape observed from the official backend on
        // 2026-11-28.
        let parsed: LoginResponse =
            serde_json::from_str(r#"{"name":"Ansible","status":"logged in"}"#).unwrap();
        assert_eq!(parsed.name, "Ansible");
        assert_eq!(parsed.status, "logged in");
    }

    #[test]
    fn public_config_parses_fork_shape() {
        let parsed: PublicConfig =
            serde_json::from_str(r#"{"captchaSiteKey":"0x4AAA","captchaEnforced":true}"#).unwrap();
        assert_eq!(parsed.captcha_site_key.as_deref(), Some("0x4AAA"));
        assert_eq!(parsed.captcha_enforced, Some(true));

        let empty: PublicConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, PublicConfig::default());
    }

    #[test]
    fn register_request_uses_backend_field_names() {
        let request = RegisterRequest {
            email: "a@example.com".to_string(),
            password: "secret".to_string(),
            user_first_name: "A".to_string(),
            user_last_name: "B".to_string(),
            user_job_title: "Engineer".to_string(),
            user_phone_number: None,
            account_name: "Co".to_string(),
            country: "JP".to_string(),
            company_size: "1-10".to_string(),
            service_type: "Network services".to_string(),
            num_sites: "3".to_string(),
            captcha: None,
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["userFirstName"], "A");
        assert_eq!(value["userJobTitle"], "Engineer");
        assert_eq!(value["accountName"], "Co");
        assert_eq!(value["companySize"], "1-10");
        assert_eq!(value["serviceType"], "Network services");
        assert_eq!(value["numberSites"], "3");
        assert!(value.get("numSites").is_none());
        assert!(value.get("userPhoneNumber").is_none());
        assert!(value.get("captcha").is_none());
    }

    #[test]
    fn register_request_accepts_number_sites_shapes() {
        // The fork's OpenAPI shape: integer under the wire name.
        let raw = r#"{
            "email": "a@example.com", "password": "secret-password",
            "userFirstName": "A", "userLastName": "B",
            "userJobTitle": "Engineer", "accountName": "Co",
            "country": "JP", "companySize": "1-10",
            "serviceType": "Network services", "numberSites": 3
        }"#;
        let parsed: RegisterRequest = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.num_sites, "3");
        // The legacy reflexion shape: digit string under `numSites`.
        let legacy = raw.replace("\"numberSites\": 3", "\"numSites\": \"4\"");
        let parsed: RegisterRequest = serde_json::from_str(&legacy).unwrap();
        assert_eq!(parsed.num_sites, "4");
    }

    #[test]
    fn verify_account_request_serializes_id_and_token() {
        let value = serde_json::to_value(VerifyAccountRequest {
            id: "65f0000000000000000000cc".to_string(),
            token: "mail-token".to_string(),
        })
        .unwrap();
        assert_eq!(value["id"], "65f0000000000000000000cc");
        assert_eq!(value["token"], "mail-token");
    }

    #[test]
    fn device_parses_sparse_and_full_shapes() {
        let sparse: Device = serde_json::from_str(r#"{"_id":"1","name":"edge-2"}"#).unwrap();
        assert_eq!(sparse.description, None);
        assert_eq!(sparse.is_approved, None);

        let full = r#"{
            "_id": "65f0000000000000000000aa",
            "name": "edge-1",
            "description": "branch router",
            "hostname": "edge-1.local",
            "site": "tokyo",
            "org": "65f0000000000000000000bb",
            "isApproved": true,
            "isConnected": false,
            "coords": [35.68, 139.69],
            "deviceToken": "not-modelled",
            "versions": {"agent": "6.5.1"}
        }"#;
        let device: Device = serde_json::from_str(full).unwrap();
        assert_eq!(device.id, "65f0000000000000000000aa");
        assert_eq!(device.name, "edge-1");
        assert_eq!(device.is_approved, Some(true));
        assert_eq!(device.is_connected, Some(false));
        assert_eq!(device.coords, Some(vec![35.68, 139.69]));
        assert_eq!(sparse.coords, None);
    }
}
