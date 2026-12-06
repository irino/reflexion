// SPDX-License-Identifier: Apache-2.0
//! Models for the `Members` and `Accounts` operation groups.

use serde::{Deserialize, Serialize};

/// A membership of an organization, in the backends' flattened
/// join shape (member document plus user, account and
/// organization fields).
///
/// Golden master schema: `Member`. The schema declares no
/// `required` list, and the backend's member documents are
/// sparse — `GET /api/members/{id}` returns the stored payload,
/// which may carry only a few of these fields — so every field
/// is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Member {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Identifier of the member's user (`user__id` in the API).
    #[serde(rename = "user__id", default)]
    pub user_id: Option<String>,
    /// Display name of the member's user.
    #[serde(rename = "user_name", default)]
    pub user_name: Option<String>,
    /// E-mail address of the member's user.
    #[serde(rename = "user_email", default)]
    pub user_email: Option<String>,
    /// Invitation/notification recipient recorded on the member.
    #[serde(default)]
    pub to: Option<String>,
    /// Name of the account the membership belongs to.
    #[serde(rename = "account_name", default)]
    pub account_name: Option<String>,
    /// Identifier of the account the membership belongs to
    /// (`account__id` in the API).
    #[serde(rename = "account__id", default)]
    pub account_id: Option<String>,
    /// Group within the organization, if any.
    #[serde(default)]
    pub group: Option<String>,
    /// Name of the organization the membership belongs to.
    #[serde(rename = "organization_name", default)]
    pub organization_name: Option<String>,
    /// Identifier of the organization the membership belongs to
    /// (`organization__id` in the API).
    #[serde(rename = "organization__id", default)]
    pub organization_id: Option<String>,
    /// Role of the member. Golden master schema: `Role`, a string
    /// enum with known values `owner`, `manager` and `viewer`;
    /// kept as a plain string because the backend also stores
    /// values outside that set (it defaults a new member's role
    /// to `"user"`).
    #[serde(default)]
    pub role: Option<String>,
    /// Whether the member's user has MFA enabled.
    #[serde(rename = "user_mfa_enabled", default)]
    pub user_mfa_enabled: Option<bool>,
}

/// Body of `POST /api/members` and `PUT /api/members/{id}`.
///
/// Golden master schema: `MemberRequest`. The schema declares
/// no `required` list, so every field is optional and omitted
/// from the wire when unset.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemberRequest {
    /// E-mail address of the user to add or update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Identifier of an existing user to link, when known.
    #[serde(rename = "userId", default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// First name of the user.
    #[serde(
        rename = "userFirstName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_first_name: Option<String>,
    /// Last name of the user.
    #[serde(
        rename = "userLastName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_last_name: Option<String>,
    /// Job title of the user.
    #[serde(
        rename = "userJobTitle",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_job_title: Option<String>,
    /// What the permission applies to; known values are
    /// `account`, `group` and `organization`.
    #[serde(
        rename = "userPermissionTo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_permission_to: Option<String>,
    /// Identifier of the entity (account, group or organization)
    /// the permission applies to.
    #[serde(
        rename = "userEntity",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_entity: Option<String>,
    /// Role to grant; known values are `viewer`, `manager` and
    /// `owner`.
    #[serde(rename = "userRole", default, skip_serializing_if = "Option::is_none")]
    pub user_role: Option<String>,
}

/// An account (company) known to the backend.
///
/// Golden master schema: `Account`. The schema declares no
/// `required` list, and
/// `GET /api/accounts/{id}/subscription-status` answers with
/// only `isSubscriptionValid`, so every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Account {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Account (company) name.
    #[serde(default)]
    pub name: Option<String>,
    /// Country of the account as a 2-letter code.
    #[serde(default)]
    pub country: Option<String>,
    /// Company type, if set.
    #[serde(rename = "companyType", default)]
    pub company_type: Option<String>,
    /// Company description, if set.
    #[serde(rename = "companyDesc", default)]
    pub company_desc: Option<String>,
    /// Whether the account's subscription is currently valid.
    #[serde(rename = "isSubscriptionValid", default)]
    pub is_subscription_valid: Option<bool>,
    /// End of the trial period as a Unix timestamp, if the
    /// account is on a trial.
    #[serde(rename = "trial_end", default)]
    pub trial_end: Option<i64>,
    /// Whether the account forces MFA for its users.
    #[serde(rename = "forceMfa", default)]
    pub force_mfa: Option<bool>,
}

/// Body of `PUT /api/accounts/{id}`.
///
/// Golden master schema: `AccountRequest`. The schema declares
/// no `required` list, so every field is optional and omitted
/// from the wire when unset.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AccountRequest {
    /// Account (company) name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Country of the account as a 2-letter code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Company type.
    #[serde(
        rename = "companyType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub company_type: Option<String>,
    /// Company description.
    #[serde(
        rename = "companyDesc",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub company_desc: Option<String>,
    /// Whether the account forces MFA for its users.
    #[serde(rename = "forceMfa", default, skip_serializing_if = "Option::is_none")]
    pub force_mfa: Option<bool>,
}

/// Body of `POST /api/accounts/select`.
///
/// Golden master schema: `AccountSelectRequest`. The backend's
/// select handler requires the `account` field, so it is a
/// plain (required) field here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSelectRequest {
    /// Identifier of the account to make the active one.
    pub account: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_parses_backend_list_shape() {
        // Shape emitted by the backend's `GET /api/members`.
        let raw = r#"{
            "_id": "65f0000000000000000000aa",
            "user__id": "65f0000000000000000000bb",
            "user_name": "A B",
            "user_email": "a@example.com",
            "to": "a@example.com",
            "role": "owner",
            "group": null,
            "organization__id": "65f0000000000000000000cc",
            "organization_name": "Org",
            "user_mfa_enabled": true
        }"#;
        let member: Member = serde_json::from_str(raw).unwrap();
        assert_eq!(member.id.as_deref(), Some("65f0000000000000000000aa"));
        assert_eq!(member.user_id.as_deref(), Some("65f0000000000000000000bb"));
        assert_eq!(member.user_email.as_deref(), Some("a@example.com"));
        assert_eq!(member.role.as_deref(), Some("owner"));
        assert_eq!(member.group, None);
        assert_eq!(
            member.organization_id.as_deref(),
            Some("65f0000000000000000000cc")
        );
        assert_eq!(member.user_mfa_enabled, Some(true));
    }

    #[test]
    fn member_parses_sparse_payload() {
        // `GET /api/members/{id}` returns the stored payload,
        // which for an invited member carries only a few fields.
        let member: Member =
            serde_json::from_str(r#"{"_id":"m1","role":"user","group":"default"}"#).unwrap();
        assert_eq!(member.id.as_deref(), Some("m1"));
        assert_eq!(member.role.as_deref(), Some("user"));
        assert_eq!(member.user_email, None);
    }

    #[test]
    fn account_parses_full_and_status_only_shapes() {
        let raw = r#"{
            "_id": "65f0000000000000000000dd",
            "name": "Co",
            "country": "JP",
            "companyType": null,
            "companyDesc": "network services",
            "isSubscriptionValid": true,
            "trial_end": 1676591999,
            "forceMfa": false
        }"#;
        let account: Account = serde_json::from_str(raw).unwrap();
        assert_eq!(account.id.as_deref(), Some("65f0000000000000000000dd"));
        assert_eq!(account.company_type, None);
        assert_eq!(account.trial_end, Some(1676591999));
        assert_eq!(account.is_subscription_valid, Some(true));
        assert_eq!(account.force_mfa, Some(false));

        // The subscription-status endpoint answers with this
        // field alone.
        let status: Account = serde_json::from_str(r#"{"isSubscriptionValid":false}"#).unwrap();
        assert_eq!(status.is_subscription_valid, Some(false));
        assert_eq!(status.id, None);
        assert_eq!(status.name, None);
    }

    #[test]
    fn account_select_request_uses_account_field() {
        let value = serde_json::to_value(AccountSelectRequest {
            account: "12345678890".to_string(),
        })
        .unwrap();
        assert_eq!(value["account"], "12345678890");
    }
}
