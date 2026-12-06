// SPDX-License-Identifier: Apache-2.0
//! Models for the `QOS Policies` operation group: QoS policies
//! and the QoS traffic map.

use serde::{Deserialize, Serialize};

// `PolicyInstallCount` is shared by all three policy families
// (firewall / MultiLink / QoS); it is defined once in
// `super::policies` and reused here.
use super::policies::PolicyInstallCount;

/// A QoS policy, as returned by `GET /api/qosPolicies`.
///
/// Golden master schema: `QOSPolicy`. The `outbound` and
/// `inbound` rule sets are declared as plain objects with no
/// properties in the golden master, so they are carried as
/// untyped JSON values (partially typed).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct QOSPolicy {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
    /// Free-form description, if set.
    #[serde(default)]
    pub description: Option<String>,
    /// Whether the policy uses the advanced rule editor, if set.
    #[serde(default)]
    pub advanced: Option<bool>,
    /// Outbound rule set (untyped by spec; nullable), if set.
    #[serde(default)]
    pub outbound: Option<serde_json::Value>,
    /// Inbound rule set (untyped by spec; nullable), if set.
    #[serde(default)]
    pub inbound: Option<serde_json::Value>,
}

/// Body of `POST /api/qosPolicies` and `PUT /api/qosPolicies/{id}`.
///
/// Golden master schema: `QosPolicyRequest`. The schema also
/// lists a `rules` field as required, but declares no such
/// property and its example omits it (the backend stores the body
/// verbatim and does not enforce it), so `rules` is not modelled;
/// see the BE-02 coverage notes. The `outbound` and `inbound`
/// rule sets are declared as plain objects with no properties,
/// so they are carried as untyped JSON values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QosPolicyRequest {
    /// Policy name.
    pub name: String,
    /// Free-form description, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Whether the policy uses the advanced rule editor, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<bool>,
    /// Outbound rule set (untyped by spec), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<serde_json::Value>,
    /// Inbound rule set (untyped by spec), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound: Option<serde_json::Value>,
}

/// One entry of `GET /api/qosPolicies/list`: a policy's id and
/// name only.
///
/// Golden master schema: `QOSPolicyList`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QOSPolicyList {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
}

/// One entry of `GET /api/qosPolicies/meta`: a policy plus its
/// install counters.
///
/// Golden master schema: `QOSPolicyMetaData`. All fields are
/// required by the schema.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QOSPolicyMetaData {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Per-state install counters.
    #[serde(rename = "installCount")]
    pub install_count: PolicyInstallCount,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qos_policy_request_uses_spec_wire_names() {
        let request = QosPolicyRequest {
            name: "voice".to_string(),
            description: Some("voice traffic".to_string()),
            advanced: Some(true),
            outbound: Some(serde_json::json!({"rules": [{"dscp": 46}]})),
            inbound: None,
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["name"], "voice");
        assert_eq!(value["description"], "voice traffic");
        assert_eq!(value["advanced"], true);
        assert_eq!(
            value["outbound"],
            serde_json::json!({"rules": [{"dscp": 46}]})
        );
        // Unset optional fields are omitted, not sent as null.
        assert!(value.get("inbound").is_none());

        let parsed: QosPolicyRequest = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, request);
    }

    #[test]
    fn qos_policy_request_minimal_body_is_name_only() {
        let request = QosPolicyRequest {
            name: "voice".to_string(),
            description: None,
            advanced: None,
            outbound: None,
            inbound: None,
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value, serde_json::json!({"name": "voice"}));
    }

    #[test]
    fn qos_policy_parses_full_and_sparse_shapes() {
        let full = r#"{
            "_id": "65f0000000000000000000aa",
            "name": "voice",
            "description": "voice traffic",
            "advanced": false,
            "outbound": {"rules": [{"dscp": 46}]},
            "inbound": null
        }"#;
        let policy: QOSPolicy = serde_json::from_str(full).unwrap();
        assert_eq!(policy.id, "65f0000000000000000000aa");
        assert_eq!(policy.name, "voice");
        assert_eq!(policy.description.as_deref(), Some("voice traffic"));
        assert_eq!(policy.advanced, Some(false));
        assert_eq!(
            policy.outbound,
            Some(serde_json::json!({"rules": [{"dscp": 46}]}))
        );
        assert_eq!(policy.inbound, None);

        let sparse: QOSPolicy =
            serde_json::from_str(r#"{"_id":"65f0000000000000000000bb","name":"bulk"}"#).unwrap();
        assert_eq!(sparse.description, None);
        assert_eq!(sparse.advanced, None);
        assert_eq!(sparse.outbound, None);
    }

    #[test]
    fn qos_policy_meta_data_parses_install_count() {
        let raw = r#"{
            "_id": "65f0000000000000000000aa",
            "name": "voice",
            "description": "voice traffic",
            "installCount": {"installed": 3, "pending": 1, "failed": 0, "deleted": 2}
        }"#;
        let meta: QOSPolicyMetaData = serde_json::from_str(raw).unwrap();
        assert_eq!(meta.id, "65f0000000000000000000aa");
        assert_eq!(meta.install_count.installed, 3);
        assert_eq!(meta.install_count.pending, 1);
        assert_eq!(meta.install_count.failed, 0);
        assert_eq!(meta.install_count.deleted, 2);
    }

    #[test]
    fn qos_policy_list_entry_parses() {
        let entry: QOSPolicyList =
            serde_json::from_str(r#"{"_id":"65f0000000000000000000aa","name":"voice"}"#).unwrap();
        assert_eq!(entry.id, "65f0000000000000000000aa");
        assert_eq!(entry.name, "voice");
    }
}
