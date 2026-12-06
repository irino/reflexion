// SPDX-License-Identifier: Apache-2.0
//! Models for the `Jobs`, `Tokens` and `Access Tokens` operation
//! groups: background job records, device registration tokens and
//! user API access tokens.

use serde::{Deserialize, Serialize};

use super::notifications::Filter;

/// A background job record, as returned by `GET /api/jobs` and
/// `GET /api/jobs/{id}`.
///
/// Golden master schema: `Job`. The schema declares no `required`
/// list, so every field is optional here. The payload fields
/// (`data`, `result`, `error`, `attempts`) are declared as plain
/// objects with no properties, so they are carried as untyped
/// JSON values (partially typed). Note the schema's own example
/// shows `state` and `progress` as numbers, but the declared
/// property types are strings, and the declared types win.
///
/// The golden master declares `_id` (and the `/jobs/{id}` path
/// parameter) as an integer; the reflexion backend instead keys
/// its job documents by generated string ids, so job documents
/// produced by that backend do not parse into this model — see
/// the BE-02 coverage notes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Job {
    /// Backend-assigned job identifier (`_id` in the API), an
    /// integer per the golden master.
    #[serde(rename = "_id", default)]
    pub id: Option<i64>,
    /// Job type name, if reported.
    #[serde(rename = "type", default)]
    pub job_type: Option<String>,
    /// Job input payload (untyped by spec), if reported.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// Job result payload (untyped by spec), if reported.
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    /// Scheduling priority, if reported.
    #[serde(default)]
    pub priority: Option<i64>,
    /// Error payload (untyped by spec), if the job failed.
    #[serde(default)]
    pub error: Option<serde_json::Value>,
    /// Progress text, if reported.
    #[serde(default)]
    pub progress: Option<String>,
    /// Job state (for example `"complete"` or `"failed"`), if
    /// reported.
    #[serde(default)]
    pub state: Option<String>,
    /// Creation timestamp text, if reported.
    #[serde(rename = "created_at", default)]
    pub created_at: Option<String>,
    /// Attempt counters (untyped by spec; the schema's example
    /// shows `max` / `made` / `remaining` counters), if reported.
    #[serde(default)]
    pub attempts: Option<serde_json::Value>,
}

/// Body of `DELETE /api/jobs`: delete the listed job ids, or the
/// jobs matching the given filters.
///
/// Golden master schema: `JobsDeleteRequest`. The schema declares
/// no `required` list, so both selectors are optional. Note the
/// reflexion backend ignores this body entirely and clears all of
/// the organization's jobs; see the BE-02 coverage notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobsDeleteRequest {
    /// Job ids to delete, if selecting by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<i64>>,
    /// Filters selecting the jobs to delete, if selecting by
    /// match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<Filter>>,
}

/// A device registration token, as returned by `GET /api/tokens`,
/// `POST /api/tokens`, `GET /api/tokens/{id}` and
/// `PUT /api/tokens/{id}`.
///
/// Golden master schema: `Token`. The schema declares no
/// `required` list, so every field is optional here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Token {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Identifier of the organization the token registers devices
    /// into, if reported.
    #[serde(default)]
    pub org: Option<String>,
    /// Token name, if set.
    #[serde(default)]
    pub name: Option<String>,
    /// The registration token value itself, if reported.
    #[serde(default)]
    pub token: Option<String>,
    /// Creation timestamp text, if reported.
    #[serde(rename = "createdAt", default)]
    pub created_at: Option<String>,
}

/// Body of `POST /api/tokens` and `PUT /api/tokens/{id}`.
///
/// Golden master schema: `TokenRequest`. The schema declares no
/// `required` list, so the spec fields are all optional here.
///
/// The `org` field is *not* part of the golden master schema: the
/// reflexion backend's `POST /api/tokens` handler requires `name`
/// and `org` in the body (its `CreateTokenBody`) and rejects the
/// request when either is missing, so the field is modelled to
/// let callers satisfy the backend. The backend does not read
/// `description` or `server` on create (the server value is
/// derived from its own configuration); on update it applies
/// `name` and merges the remaining body fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRequest {
    /// Token name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Free-form description, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Server address the token points devices at, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Organization id the token registers devices into
    /// (backend-required on create; not in the golden master
    /// schema — see the type documentation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
}

/// A user API access token, as returned by `GET /api/accesstokens`
/// and `POST /api/accesstokens`.
///
/// Golden master schema: `AccessToken`. The schema declares no
/// `required` list, so every field is optional here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccessToken {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Access token name, if set.
    #[serde(default)]
    pub name: Option<String>,
    /// The access token value itself, if reported.
    #[serde(default)]
    pub token: Option<String>,
    /// Group the token belongs to, if set.
    #[serde(default)]
    pub group: Option<String>,
    /// Entity kind the token grants access to (for example
    /// `"account"`), if set.
    #[serde(default)]
    pub to: Option<String>,
    /// Role the token grants (for example `"owner"` or
    /// `"viewer"`), if set.
    #[serde(default)]
    pub role: Option<String>,
    /// Whether the token is currently valid, if reported.
    #[serde(rename = "isValid", default)]
    pub is_valid: Option<bool>,
}

/// Body of `POST /api/accesstokens`: create a user API access
/// token.
///
/// Golden master schema: `AccessTokenRequest`. The permission
/// target, entity and role are required by the schema; the name
/// and the validity entity are optional.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessTokenRequest {
    /// Access token name, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Entity kind the key grants access to (for example
    /// `"account"`).
    #[serde(rename = "accessKeyPermissionTo")]
    pub access_key_permission_to: String,
    /// Identifier of the entity the key grants access to.
    #[serde(rename = "accessKeyEntity")]
    pub access_key_entity: String,
    /// Role the key grants (for example `"viewer"`).
    #[serde(rename = "accessKeyRole")]
    pub access_key_role: String,
    /// Validity scope entity (for example `"Default"`), if set.
    #[serde(
        rename = "validityEntity",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub validity_entity: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_parses_spec_shape() {
        let raw = r#"{
            "_id": 7,
            "type": "apply",
            "data": {"device": "edge-1"},
            "priority": 6,
            "progress": "50",
            "state": "active",
            "created_at": "2026-12-01T00:00:00Z",
            "attempts": {"max": 7, "made": 5, "remaining": 2}
        }"#;
        let job: Job = serde_json::from_str(raw).unwrap();
        assert_eq!(job.id, Some(7));
        assert_eq!(job.job_type.as_deref(), Some("apply"));
        assert_eq!(job.data, Some(serde_json::json!({"device": "edge-1"})));
        assert_eq!(job.priority, Some(6));
        assert_eq!(job.progress.as_deref(), Some("50"));
        assert_eq!(job.state.as_deref(), Some("active"));
        assert_eq!(job.created_at.as_deref(), Some("2026-12-01T00:00:00Z"));
        assert_eq!(
            job.attempts,
            Some(serde_json::json!({"max": 7, "made": 5, "remaining": 2}))
        );
        assert_eq!(job.result, None);
        assert_eq!(job.error, None);

        let sparse: Job = serde_json::from_str("{}").unwrap();
        assert_eq!(sparse.id, None);
        assert_eq!(sparse.state, None);
    }

    #[test]
    fn token_parses_full_and_sparse_shapes() {
        let full = r#"{
            "_id": "65f0000000000000000000aa",
            "org": "65f0000000000000000000bb",
            "name": "branch installer",
            "token": "signed-token-value",
            "createdAt": "2026-12-01T00:00:00Z"
        }"#;
        let token: Token = serde_json::from_str(full).unwrap();
        assert_eq!(token.id.as_deref(), Some("65f0000000000000000000aa"));
        assert_eq!(token.org.as_deref(), Some("65f0000000000000000000bb"));
        assert_eq!(token.name.as_deref(), Some("branch installer"));
        assert_eq!(token.token.as_deref(), Some("signed-token-value"));
        assert_eq!(token.created_at.as_deref(), Some("2026-12-01T00:00:00Z"));

        let sparse: Token = serde_json::from_str(r#"{"_id":"x"}"#).unwrap();
        assert_eq!(sparse.name, None);
        assert_eq!(sparse.created_at, None);
    }

    #[test]
    fn access_token_parses_spec_shape() {
        let raw = r#"{
            "_id": "65f0000000000000000000cc",
            "name": "ci",
            "token": "access-token-value",
            "group": "",
            "to": "account",
            "role": "owner",
            "isValid": true
        }"#;
        let token: AccessToken = serde_json::from_str(raw).unwrap();
        assert_eq!(token.id.as_deref(), Some("65f0000000000000000000cc"));
        assert_eq!(token.name.as_deref(), Some("ci"));
        assert_eq!(token.to.as_deref(), Some("account"));
        assert_eq!(token.role.as_deref(), Some("owner"));
        assert_eq!(token.is_valid, Some(true));
    }
}
