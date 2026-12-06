// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Organizations`, `Invoices` and
//! `Coupons` endpoints against the shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::{CouponRequest, OrganizationRequest, OrganizationSelectRequest};
use reflexion_api_client::Client;

const ORG_BODY: &str = r#"{
    "_id": "65f0000000000000000000aa",
    "name": "hq",
    "description": "headquarters",
    "group": "admins",
    "account": "65f0000000000000000000bb",
    "encryptionMethod": "ikev2",
    "vxlanPort": "4789",
    "tunnelRange": "10.100.0.0"
}"#;

fn org_request() -> OrganizationRequest {
    OrganizationRequest {
        name: "hq".to_string(),
        description: Some("headquarters".to_string()),
        group: "admins".to_string(),
        encryption_method: Some("ikev2".to_string()),
        vxlan_port: Some("4789".to_string()),
        tunnel_range: Some("10.100.0.0".to_string()),
    }
}

#[tokio::test]
async fn list_organizations_sends_pagination_and_parses() {
    let server = start(|_| json_response(200, &format!("[{ORG_BODY}]"))).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let orgs = client.list_organizations(Some(5), Some(20)).await.unwrap();
    assert_eq!(orgs.len(), 1);
    assert_eq!(orgs[0].id, "65f0000000000000000000aa");
    assert_eq!(orgs[0].name, "hq");
    assert_eq!(orgs[0].encryption_method.as_deref(), Some("ikev2"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/organizations?offset=5&limit=20");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_organizations_omits_unset_pagination() {
    let server = start(|_| json_response(200, "[]")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let orgs = client.list_organizations(None, None).await.unwrap();
    assert!(orgs.is_empty());

    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/organizations");
}

#[tokio::test]
async fn create_organization_posts_body_and_parses() {
    let server = start(|_| json_response(201, ORG_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let org = client.create_organization(&org_request()).await.unwrap();
    assert_eq!(org.id, "65f0000000000000000000aa");
    assert_eq!(org.account.as_deref(), Some("65f0000000000000000000bb"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/organizations");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "hq");
    assert_eq!(body["description"], "headquarters");
    assert_eq!(body["group"], "admins");
    assert_eq!(body["encryptionMethod"], "ikev2");
    assert_eq!(body["vxlanPort"], "4789");
    assert_eq!(body["tunnelRange"], "10.100.0.0");
}

#[tokio::test]
async fn select_organization_posts_org_and_parses() {
    let server = start(|_| json_response(201, ORG_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let org = client
        .select_organization(&OrganizationSelectRequest {
            org: "65f0000000000000000000aa".to_string(),
        })
        .await
        .unwrap();
    assert_eq!(org.name, "hq");

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/organizations/select");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body, serde_json::json!({"org": "65f0000000000000000000aa"}));
}

#[tokio::test]
async fn get_organization_uses_id_path() {
    let server = start(|_| json_response(200, ORG_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let org = client
        .get_organization("65f0000000000000000000aa")
        .await
        .unwrap();
    assert_eq!(org.id, "65f0000000000000000000aa");
    assert_eq!(org.vxlan_port.as_deref(), Some("4789"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/organizations/65f0000000000000000000aa"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_organization_puts_body() {
    let server = start(|_| json_response(200, ORG_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let org = client
        .update_organization("65f0000000000000000000aa", &org_request())
        .await
        .unwrap();
    assert_eq!(org.name, "hq");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/organizations/65f0000000000000000000aa"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "hq");
    assert_eq!(body["group"], "admins");
    assert_eq!(body["encryptionMethod"], "ikev2");
}

#[tokio::test]
async fn delete_organization_accepts_empty_success_body() {
    // This backend answers 200 with an empty body (the golden
    // master declares 204); both decode as success for `()`.
    let server = start(|_| json_response(200, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_organization("65f0000000000000000000aa")
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/organizations/65f0000000000000000000aa"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_organization_summary_sends_org_query_and_parses() {
    let body = r#"{
        "_id": "65f0000000000000000000aa",
        "devices": {"connected": 1, "approved": 2, "running": 1, "warning": 0, "total": 2},
        "tunnels": {"connected": 4, "warning": 1, "unknown": 1, "total": 7},
        "traffic": [{"month": 1646085600000, "bytes": 128114, "deviceCount": 1}]
    }"#;
    let server = start(move |_| json_response(200, body)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let summary = client
        .get_organization_summary(Some("65f0000000000000000000aa"))
        .await
        .unwrap();
    assert_eq!(summary.id.as_deref(), Some("65f0000000000000000000aa"));
    assert_eq!(
        summary.devices,
        Some(
            serde_json::json!({"connected": 1, "approved": 2, "running": 1, "warning": 0, "total": 2})
        )
    );
    let traffic = summary.traffic.unwrap();
    assert_eq!(traffic[0].device_count, Some(1));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/organizations/summary?org=65f0000000000000000000aa"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_invoices_sends_offset_pos_string_and_parses_billing() {
    let body = r#"{
        "invoices": [{
            "id": "inv-1", "type": "subscription",
            "payment_method": "card", "amount": 42.5,
            "base_currency_code": "USD", "status": "paid",
            "date": 1646085600000.0
        }],
        "summary": {"_id": "65f0000000000000000000dd", "current": 3, "max": 10, "account": "acc-1"},
        "subscription": "pro"
    }"#;
    let server = start(move |_| json_response(200, body)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let billing = client.list_invoices(Some("pos-9"), Some(10)).await.unwrap();
    let invoices = billing.invoices.unwrap();
    assert_eq!(invoices[0].id.as_deref(), Some("inv-1"));
    assert_eq!(invoices[0].amount, Some(42.5));
    assert_eq!(billing.summary.unwrap().max, Some(10));
    assert_eq!(billing.subscription.as_deref(), Some("pro"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/invoices?offsetPos=pos-9&limit=10");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_coupon_posts_body_and_parses_name() {
    let server = start(|_| json_response(201, r#"{"name":"WELCOME10"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let coupon = client
        .create_coupon(&CouponRequest {
            name: Some("WELCOME10".to_string()),
        })
        .await
        .unwrap();
    assert_eq!(coupon.name.as_deref(), Some("WELCOME10"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/coupons");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body, serde_json::json!({"name": "WELCOME10"}));
}
