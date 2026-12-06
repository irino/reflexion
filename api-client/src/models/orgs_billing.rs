// SPDX-License-Identifier: Apache-2.0
//! Models for the `Organizations`, `Invoices` and `Coupons`
//! operation groups.

use serde::{Deserialize, Serialize};

/// An organization, as returned by `GET /api/organizations`.
///
/// Golden master schema: `Organization`. The schema declares no
/// `required` list; the identifying fields follow the reference
/// model style (plain), and every other field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Organization {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Organization name.
    pub name: String,
    /// Free-form description, if set.
    #[serde(default)]
    pub description: Option<String>,
    /// Group the organization belongs to, if set.
    #[serde(default)]
    pub group: Option<String>,
    /// Identifier of the account that owns the organization.
    #[serde(default)]
    pub account: Option<String>,
    /// Tunnel encryption method (`none`, `psk` or `ikev2`), if set.
    #[serde(rename = "encryptionMethod", default)]
    pub encryption_method: Option<String>,
    /// VXLAN port, as a string per the golden master, if set.
    #[serde(rename = "vxlanPort", default)]
    pub vxlan_port: Option<String>,
    /// Tunnel address range, if set.
    #[serde(rename = "tunnelRange", default)]
    pub tunnel_range: Option<String>,
}

/// Body of `POST /api/organizations` and
/// `PUT /api/organizations/{id}`.
///
/// Golden master schema: `OrganizationRequest`. The schema lists
/// `encryptionMethod` as required, but the backend's creation
/// payload (`CreateOrgBody` in `backend/src/resources.rs`)
/// requires only `name` and `group` and does not store an
/// encryption method, so `encryption_method` is optional here;
/// see the BE-02 coverage notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganizationRequest {
    /// Organization name.
    pub name: String,
    /// Free-form description, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Group the organization belongs to.
    pub group: String,
    /// Tunnel encryption method (`none`, `psk` or `ikev2`), if set.
    #[serde(
        rename = "encryptionMethod",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub encryption_method: Option<String>,
    /// VXLAN port, as a string per the golden master, if set.
    #[serde(rename = "vxlanPort", default, skip_serializing_if = "Option::is_none")]
    pub vxlan_port: Option<String>,
    /// Tunnel address range, if set.
    #[serde(
        rename = "tunnelRange",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tunnel_range: Option<String>,
}

/// Body of `POST /api/organizations/select`.
///
/// Golden master schema: `OrganizationSelectRequest`. The schema
/// declares no `required` list, but the backend's selection
/// payload (`SelectOrgBody` in `backend/src/resources.rs`)
/// requires `org`, so it is plain here; see the BE-02 coverage
/// notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganizationSelectRequest {
    /// Identifier of the organization to make the caller's
    /// default.
    pub org: String,
}

/// One month of traffic counters in an [`OrganizationSummary`].
///
/// Golden master schema: `OrganizationTraffic`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OrganizationTraffic {
    /// Month start, as a Unix timestamp in milliseconds.
    #[serde(default)]
    pub month: Option<i64>,
    /// Bytes transferred in the month.
    #[serde(default)]
    pub bytes: Option<i64>,
    /// Number of devices that produced the traffic.
    #[serde(rename = "deviceCount", default)]
    pub device_count: Option<i64>,
}

/// Dashboard counters from `GET /api/organizations/summary`.
///
/// Golden master schema: `OrganizationSummary`. The `devices` and
/// `tunnels` properties are declared as plain objects with no
/// properties, so they are carried as untyped JSON values
/// (partially typed). The backend's summary response carries no
/// `_id`, so `id` is optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OrganizationSummary {
    /// Backend-assigned identifier (`_id` in the API), if sent.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Device counters (untyped by spec), if sent.
    #[serde(default)]
    pub devices: Option<serde_json::Value>,
    /// Tunnel counters (untyped by spec), if sent.
    #[serde(default)]
    pub tunnels: Option<serde_json::Value>,
    /// Monthly traffic counters, if sent.
    #[serde(default)]
    pub traffic: Option<Vec<OrganizationTraffic>>,
}

/// One invoice in a [`Billing`] document.
///
/// Golden master schema: `Invoice`. The schema declares no
/// `required` list, so every field is optional. The wire names
/// `payment_method` and `base_currency_code` are snake_case in
/// the golden master itself and are kept verbatim.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Invoice {
    /// Invoice identifier.
    #[serde(default)]
    pub id: Option<String>,
    /// Invoice type, if set.
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    /// Payment method, if set.
    #[serde(default)]
    pub payment_method: Option<String>,
    /// Invoice amount, if set.
    #[serde(default)]
    pub amount: Option<f64>,
    /// Currency code the amount is based on, if set.
    #[serde(default)]
    pub base_currency_code: Option<String>,
    /// Invoice status, if set.
    #[serde(default)]
    pub status: Option<String>,
    /// Invoice date, as a number per the golden master, if set.
    #[serde(default)]
    pub date: Option<f64>,
}

/// Billing summary counters in a [`Billing`] document.
///
/// Golden master schema: `BillingSummary`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BillingSummary {
    /// Backend-assigned identifier (`_id` in the API), if sent.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Current usage counter, if set.
    #[serde(default)]
    pub current: Option<i64>,
    /// Maximum usage counter, if set.
    #[serde(default)]
    pub max: Option<i64>,
    /// Identifier of the account the summary belongs to, if set.
    #[serde(default)]
    pub account: Option<String>,
}

/// Billing document from `GET /api/invoices`.
///
/// Golden master schema: `Billing`. The schema declares no
/// `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Billing {
    /// The account's invoices, if sent.
    #[serde(default)]
    pub invoices: Option<Vec<Invoice>>,
    /// Billing summary counters, if sent.
    #[serde(default)]
    pub summary: Option<BillingSummary>,
    /// Subscription description, if set.
    #[serde(default)]
    pub subscription: Option<String>,
}

/// Body of `POST /api/coupons`.
///
/// Golden master schema: `CouponRequest`. The schema declares no
/// `required` list, so `name` is optional.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CouponRequest {
    /// Coupon name, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Response of `POST /api/coupons`.
///
/// The golden master declares this response inline in the
/// `couponsPOST` operation as an object with a single declared
/// property, `name`; there is no named schema for it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CouponResponse {
    /// Name of the created coupon, if sent.
    #[serde(default)]
    pub name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organization_request_uses_spec_wire_names() {
        let request = OrganizationRequest {
            name: "hq".to_string(),
            description: Some("headquarters".to_string()),
            group: "admins".to_string(),
            encryption_method: Some("ikev2".to_string()),
            vxlan_port: Some("4789".to_string()),
            tunnel_range: Some("10.100.0.0".to_string()),
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["name"], "hq");
        assert_eq!(value["description"], "headquarters");
        assert_eq!(value["group"], "admins");
        assert_eq!(value["encryptionMethod"], "ikev2");
        assert_eq!(value["vxlanPort"], "4789");
        assert_eq!(value["tunnelRange"], "10.100.0.0");

        let parsed: OrganizationRequest = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, request);
    }

    #[test]
    fn organization_request_minimal_body_omits_optional_fields() {
        // The backend requires only `name` and `group`.
        let request = OrganizationRequest {
            name: "hq".to_string(),
            description: None,
            group: "admins".to_string(),
            encryption_method: None,
            vxlan_port: None,
            tunnel_range: None,
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value, serde_json::json!({"name": "hq", "group": "admins"}));
    }

    #[test]
    fn organization_select_request_uses_spec_wire_names() {
        let request = OrganizationSelectRequest {
            org: "65f0000000000000000000aa".to_string(),
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"org": "65f0000000000000000000aa"})
        );

        let parsed: OrganizationSelectRequest = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, request);
    }

    #[test]
    fn coupon_request_uses_spec_wire_names() {
        let request = CouponRequest {
            name: Some("WELCOME10".to_string()),
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value, serde_json::json!({"name": "WELCOME10"}));

        let parsed: CouponRequest = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, request);

        let empty = serde_json::to_value(CouponRequest { name: None }).unwrap();
        assert_eq!(empty, serde_json::json!({}));
    }

    #[test]
    fn organization_parses_full_and_sparse_shapes() {
        let full = r#"{
            "_id": "65f0000000000000000000aa",
            "name": "hq",
            "description": "headquarters",
            "group": "admins",
            "account": "65f0000000000000000000bb",
            "encryptionMethod": "ikev2",
            "vxlanPort": "4789",
            "tunnelRange": "10.100.0.0"
        }"#;
        let org: Organization = serde_json::from_str(full).unwrap();
        assert_eq!(org.id, "65f0000000000000000000aa");
        assert_eq!(org.name, "hq");
        assert_eq!(org.encryption_method.as_deref(), Some("ikev2"));
        assert_eq!(org.vxlan_port.as_deref(), Some("4789"));
        assert_eq!(org.tunnel_range.as_deref(), Some("10.100.0.0"));

        let sparse: Organization =
            serde_json::from_str(r#"{"_id":"65f0000000000000000000cc","name":"branch"}"#).unwrap();
        assert_eq!(sparse.description, None);
        assert_eq!(sparse.account, None);
    }

    #[test]
    fn organization_summary_parses_backend_shape_without_id() {
        // Shape answered by this backend's summary handler: no
        // `_id`, structured counter objects, empty traffic.
        let raw = r#"{
            "devices": {"connected": 1, "approved": 2, "running": 1, "warning": 0, "total": 2},
            "tunnels": {"connected": 4, "warning": 1, "unknown": 1, "total": 7},
            "traffic": [{"month": 1646085600000, "bytes": 128114, "deviceCount": 1}]
        }"#;
        let summary: OrganizationSummary = serde_json::from_str(raw).unwrap();
        assert_eq!(summary.id, None);
        assert_eq!(
            summary.devices,
            Some(
                serde_json::json!({"connected": 1, "approved": 2, "running": 1, "warning": 0, "total": 2})
            )
        );
        let traffic = summary.traffic.unwrap();
        assert_eq!(traffic.len(), 1);
        assert_eq!(traffic[0].month, Some(1646085600000));
        assert_eq!(traffic[0].bytes, Some(128114));
        assert_eq!(traffic[0].device_count, Some(1));
    }

    #[test]
    fn billing_parses_invoices_and_summary() {
        let raw = r#"{
            "invoices": [{
                "id": "inv-1", "type": "subscription",
                "payment_method": "card", "amount": 42.5,
                "base_currency_code": "USD", "status": "paid",
                "date": 1646085600000.0
            }],
            "summary": {"_id": "65f0000000000000000000dd", "current": 3, "max": 10, "account": "acc-1"},
            "subscription": "pro"
        }"#;
        let billing: Billing = serde_json::from_str(raw).unwrap();
        let invoices = billing.invoices.unwrap();
        assert_eq!(invoices.len(), 1);
        assert_eq!(invoices[0].id.as_deref(), Some("inv-1"));
        assert_eq!(invoices[0].kind.as_deref(), Some("subscription"));
        assert_eq!(invoices[0].payment_method.as_deref(), Some("card"));
        assert_eq!(invoices[0].amount, Some(42.5));
        assert_eq!(invoices[0].base_currency_code.as_deref(), Some("USD"));
        assert_eq!(invoices[0].date, Some(1646085600000.0));
        let summary = billing.summary.unwrap();
        assert_eq!(summary.id.as_deref(), Some("65f0000000000000000000dd"));
        assert_eq!(summary.current, Some(3));
        assert_eq!(summary.max, Some(10));
        assert_eq!(billing.subscription.as_deref(), Some("pro"));
    }

    #[test]
    fn coupon_response_parses_name() {
        let parsed: CouponResponse = serde_json::from_str(r#"{"name":"WELCOME10"}"#).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("WELCOME10"));
    }
}
