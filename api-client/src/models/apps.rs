// SPDX-License-Identifier: Apache-2.0
//! Models for the `Applications` (app store) and
//! `App Identifications` operation groups.

use serde::{Deserialize, Serialize};

/// One rule of an application identification: an IP address,
/// port range and/or protocol to match.
///
/// Golden master schema: `AppIdentificationRules`. The schema
/// declares no required fields, so every field is optional.
/// `protocol` is an enum (`tcp` / `udp`) in the spec and is kept
/// as a plain string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentificationRules {
    /// IP address or range to match, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// Port or port range (for example `"42"` or `"128-129"`),
    /// if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<String>,
    /// Protocol to match (`tcp` or `udp`), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
}

/// An application identification: a named set of traffic rules
/// used to classify application traffic.
///
/// Golden master schema: `AppIdentification`. The schema
/// declares no required fields, so every field is optional; the
/// type doubles as the request body of the create/update
/// operations, where `_id` is normally absent. The schema
/// declares both `_id` and a separate `id` property: `_id` maps
/// to [`AppIdentification::id`] per the crate convention, and
/// the plain `id` property is kept as
/// [`AppIdentification::legacy_id`] so the two never collide.
/// Per the PP-04 mapping recorded in the golden-master
/// decisions: on the wire, `_id` is the (sub)document ObjectId
/// and plain `id` is the identification's own identifier (the
/// fork's lookup key; equal to `_id` for custom entries).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentification {
    /// Backend-assigned identifier (`_id` in the API), if known.
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Plain `id` property declared alongside `_id` by the
    /// schema, if present: the identification's own identifier
    /// (see the type-level note on the PP-04 mapping).
    #[serde(rename = "id", default, skip_serializing_if = "Option::is_none")]
    pub legacy_id: Option<String>,
    /// Identification name (for example `custom:app-name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Free-form description, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Traffic category (for example `internet`), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Service class (for example `oam`), if set.
    #[serde(
        rename = "serviceClass",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub service_class: Option<String>,
    /// Importance (`high` / `medium` / `low` in the spec enum),
    /// if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importance: Option<String>,
    /// Traffic matching rules, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<AppIdentificationRules>>,
}

/// Body of `PUT /appidentifications/imported/{id}`: the fields of
/// an imported identification the caller may customize.
///
/// Golden master schema: `AppIdentImpCustReq`. The schema
/// declares no required fields, so every field is optional.
/// `importance` is an enum (`high` / `medium` / `low`) in the
/// spec and is kept as a plain string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentImpCustReq {
    /// Traffic category (for example `internet`), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Service class (for example `oam`), if set.
    #[serde(
        rename = "serviceClass",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub service_class: Option<String>,
    /// Importance (`high` / `medium` / `low` in the spec enum),
    /// if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importance: Option<String>,
}

/// One version of a catalog application.
///
/// Golden master schema: `ApplicationVersion`. The `components`
/// property is an inline object whose `agent` / `manage`
/// sub-objects declare no properties, so it is carried as an
/// untyped JSON value (partially typed).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ApplicationVersion {
    /// Version string, if set.
    #[serde(default)]
    pub version: Option<String>,
    /// Per-component payloads (`agent`, `manage`, …), untyped
    /// by spec, if set.
    #[serde(default)]
    pub components: Option<serde_json::Value>,
}

/// An application in the app-store catalog.
///
/// Golden master schema: `Application`. The schema declares no
/// required list; the identifier and name follow the crate
/// convention for catalog documents and the remaining fields
/// are optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Application {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Application name.
    pub name: String,
    /// Creator of the application, if set.
    #[serde(default)]
    pub creator: Option<String>,
    /// Cost of the application, if set.
    #[serde(default)]
    pub cost: Option<f64>,
    /// Free-form description, if set.
    #[serde(default)]
    pub description: Option<String>,
    /// Stable application identifier, if set.
    #[serde(default)]
    pub identifier: Option<String>,
    /// Available versions of the application, if set.
    #[serde(default)]
    pub versions: Option<Vec<ApplicationVersion>>,
}

/// Body of `POST /appstore/purchased/{id}/action`: a lifecycle
/// action to run on a purchased application.
///
/// Golden master schema: `ApplicationOperationReq` (a different
/// schema from `InterfaceOperationReq`). Both fields are
/// required by the schema; `params` is declared as a plain
/// object with no properties, so it is carried as an untyped
/// JSON value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApplicationOperationReq {
    /// Action to run (for example `install` or `uninstall`).
    pub action: String,
    /// Action parameters (untyped by spec).
    pub params: serde_json::Value,
}

/// A purchased application in an organization.
///
/// Golden master schema: `PurchasedApplication`. The schema
/// declares no required list; the identifier follows the crate
/// convention and the remaining fields are optional. The
/// `configuration` property is declared as a plain object with
/// no properties, so it is carried as an untyped JSON value
/// (partially typed).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PurchasedApplication {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Identifier of the catalog application, if set. (The
    /// schema declares it as a string even though its example
    /// calls it a "library object".)
    #[serde(default)]
    pub app: Option<String>,
    /// Identifier of the owning organization, if set.
    #[serde(default)]
    pub org: Option<String>,
    /// Installed version string, if set.
    #[serde(rename = "installedVersion", default)]
    pub installed_version: Option<String>,
    /// Application configuration (untyped by spec), if set.
    #[serde(default)]
    pub configuration: Option<serde_json::Value>,
}

/// One device entry of the installed-identifications summary.
///
/// Golden master schema: `InstalledApplication`. The schema
/// declares no required list; the identifier follows the crate
/// convention and the remaining fields are optional. `status`
/// is an enum (`ok` / `install` / `uninstall`) in the spec and
/// is kept as a plain string.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InstalledApplication {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Last update time as reported by the backend, if set.
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Option<String>,
    /// Clients the application is installed on, if set.
    #[serde(default)]
    pub clients: Option<Vec<String>>,
    /// Installation status (`ok` / `install` / `uninstall`),
    /// if set.
    #[serde(default)]
    pub status: Option<String>,
}

/// Summary of the application identifications installed on the
/// organization's devices, from
/// `GET /appidentifications/installed`.
///
/// Golden master schema: `InstalledAppIdentifications`. The
/// schema declares no required fields, so both fields are
/// optional.
///
/// The Rust backend's handler for this endpoint is currently a
/// stub that answers a bare `[]`; the hand-written deserializer
/// below accepts that shape as an empty summary so the client
/// keeps working against it, while the declared object shape
/// parses as specified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledAppIdentifications {
    /// Number of devices whose identifications are not updated,
    /// if reported.
    pub total_not_updated: Option<i64>,
    /// Per-device installation entries, if reported.
    pub devices: Option<Vec<InstalledApplication>>,
}

impl<'de> Deserialize<'de> for InstalledAppIdentifications {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Object {
                #[serde(rename = "totalNotUpdated", default)]
                total_not_updated: Option<i64>,
                #[serde(default)]
                devices: Option<Vec<InstalledApplication>>,
            },
            /// The backend stub's bare-array answer.
            Empty(#[allow(dead_code)] Vec<serde_json::Value>),
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Object {
                total_not_updated,
                devices,
            } => InstalledAppIdentifications {
                total_not_updated,
                devices,
            },
            Wire::Empty(_) => InstalledAppIdentifications {
                total_not_updated: None,
                devices: None,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_app_identifications_accepts_object_and_stub_array() {
        let parsed: InstalledAppIdentifications =
            serde_json::from_str(r#"{"totalNotUpdated":2,"devices":[]}"#).unwrap();
        assert_eq!(parsed.total_not_updated, Some(2));
        assert_eq!(parsed.devices, Some(Vec::new()));

        // The Rust backend's stub handler answers a bare array.
        let stub: InstalledAppIdentifications = serde_json::from_str("[]").unwrap();
        assert_eq!(
            stub,
            InstalledAppIdentifications {
                total_not_updated: None,
                devices: None,
            }
        );
    }

    #[test]
    fn app_identification_parses_spec_example_shape() {
        let raw = r#"{
            "_id": "65f0000000000000000000aa",
            "name": "custom:app-name",
            "description": "app identification description",
            "category": "internet",
            "serviceClass": "oam",
            "importance": "high",
            "rules": [
                {"ip": "127.0.0.1"},
                {"ports": "42"},
                {"ports": "128-129"},
                {"ip": "127.0.0.1", "ports": "42", "protocol": "tcp"}
            ]
        }"#;
        let parsed: AppIdentification = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.id.as_deref(), Some("65f0000000000000000000aa"));
        assert_eq!(parsed.legacy_id, None);
        assert_eq!(parsed.name.as_deref(), Some("custom:app-name"));
        assert_eq!(parsed.service_class.as_deref(), Some("oam"));
        assert_eq!(parsed.importance.as_deref(), Some("high"));
        let rules = parsed.rules.unwrap();
        assert_eq!(rules.len(), 4);
        assert_eq!(rules[3].protocol.as_deref(), Some("tcp"));
        assert_eq!(rules[1].ports.as_deref(), Some("42"));
    }

    #[test]
    fn app_identification_serializes_wire_names_and_omits_unset() {
        let request = AppIdentification {
            name: Some("custom:mine".to_string()),
            category: Some("internet".to_string()),
            ..Default::default()
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["name"], "custom:mine");
        assert!(value.get("_id").is_none());
        assert!(value.get("serviceClass").is_none());
    }

    #[test]
    fn app_ident_imp_cust_req_uses_spec_wire_names() {
        let request = AppIdentImpCustReq {
            category: Some("internet".to_string()),
            service_class: Some("oam".to_string()),
            importance: Some("high".to_string()),
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["serviceClass"], "oam");
        assert_eq!(value["importance"], "high");
    }

    #[test]
    fn application_parses_catalog_shape() {
        let raw = r#"{
            "_id": "65f0000000000000000000bb",
            "name": "flexiMonitor",
            "creator": "flexiWAN",
            "cost": 12.5,
            "identifier": "fleximonitor",
            "versions": [
                {"version": "1.2.3",
                 "components": {"agent": {"image": "a"}, "manage": {}}}
            ]
        }"#;
        let parsed: Application = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.id, "65f0000000000000000000bb");
        assert_eq!(parsed.cost, Some(12.5));
        let versions = parsed.versions.unwrap();
        assert_eq!(versions[0].version.as_deref(), Some("1.2.3"));
        assert_eq!(
            versions[0].components.as_ref().unwrap()["agent"]["image"],
            "a"
        );
    }

    #[test]
    fn application_operation_req_requires_action_and_params() {
        let request = ApplicationOperationReq {
            action: "install".to_string(),
            params: serde_json::json!({"version": "1.2.3"}),
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["action"], "install");
        assert_eq!(value["params"]["version"], "1.2.3");
        let parsed: ApplicationOperationReq =
            serde_json::from_str(r#"{"action":"uninstall","params":{}}"#).unwrap();
        assert_eq!(
            parsed,
            ApplicationOperationReq {
                action: "uninstall".to_string(),
                params: serde_json::json!({}),
            }
        );
    }

    #[test]
    fn purchased_application_parses_shape() {
        let raw = r#"{
            "_id": "65f0000000000000000000cc",
            "app": "65f0000000000000000000bb",
            "org": "65f0000000000000000000dd",
            "installedVersion": "1.2.3.5",
            "configuration": {"key": "value"}
        }"#;
        let parsed: PurchasedApplication = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.installed_version.as_deref(), Some("1.2.3.5"));
        assert_eq!(parsed.configuration.as_ref().unwrap()["key"], "value");
    }

    #[test]
    fn installed_app_identifications_parse_shape() {
        let raw = r#"{
            "totalNotUpdated": 3,
            "devices": [
                {"_id": "65f0000000000000000000ee",
                 "updatedAt": "2026-11-28T00:00:00Z",
                 "clients": ["client-1"],
                 "status": "ok"}
            ]
        }"#;
        let parsed: InstalledAppIdentifications = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.total_not_updated, Some(3));
        let devices = parsed.devices.unwrap();
        assert_eq!(devices[0].status.as_deref(), Some("ok"));
        assert_eq!(
            devices[0].clients.as_deref(),
            Some(&["client-1".to_string()][..])
        );
    }
}
