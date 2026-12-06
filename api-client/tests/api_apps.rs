// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Applications` (app store) and
//! `App Identifications` endpoints against the shared mock
//! server.

mod common;

use common::{json_response, start, MockServer};
use reflexion_api_client::models::{
    AppIdentImpCustReq, AppIdentification, AppIdentificationRules, ApplicationOperationReq,
};
use reflexion_api_client::Client;

fn authed_client(server: &MockServer) -> Client {
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
}

const PURCHASED: &str =
    r#"{"_id":"p1","app":"a1","org":"o1","installedVersion":"1.2.3.5","configuration":{"k":"v"}}"#;
const APP_IDENT: &str = r#"{"_id":"i1","name":"custom:app-name","category":"internet","serviceClass":"oam","importance":"high","rules":[{"ip":"127.0.0.1","ports":"42","protocol":"tcp"}]}"#;

fn sample_identification() -> AppIdentification {
    AppIdentification {
        name: Some("custom:mine".to_string()),
        category: Some("internet".to_string()),
        service_class: Some("oam".to_string()),
        importance: Some("high".to_string()),
        rules: Some(vec![AppIdentificationRules {
            ip: Some("127.0.0.1".to_string()),
            ports: Some("42".to_string()),
            protocol: Some("tcp".to_string()),
        }]),
        ..Default::default()
    }
}

#[tokio::test]
async fn list_appstore_applications_sends_filters_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"a1","name":"flexiMonitor","cost":12.5,"versions":[{"version":"1.0","components":{"agent":{}}}]}]"#,
        )
    })
    .await;
    let mut client = authed_client(&server);
    let apps = client
        .list_appstore_applications(Some("free"))
        .await
        .unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].id, "a1");
    assert_eq!(apps[0].name, "flexiMonitor");
    assert_eq!(apps[0].cost, Some(12.5));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/appstore?filters=free");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_appstore_applications_without_filters_omits_query() {
    let server = start(|_| json_response(200, "[]")).await;
    let mut client = authed_client(&server);
    let apps = client.list_appstore_applications(None).await.unwrap();
    assert!(apps.is_empty());
    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/appstore");
}

#[tokio::test]
async fn purchase_application_posts_without_body() {
    let server = start(|_| json_response(201, PURCHASED)).await;
    let mut client = authed_client(&server);
    let purchased = client.purchase_application("a1").await.unwrap();
    assert_eq!(purchased.id, "p1");
    assert_eq!(purchased.installed_version.as_deref(), Some("1.2.3.5"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/appstore/purchase/a1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    assert_eq!(requests[0].body, "");
}

#[tokio::test]
async fn list_purchased_applications_sends_all_query_params() {
    let server = start(|_| json_response(200, &format!("[{PURCHASED}]"))).await;
    let mut client = authed_client(&server);
    let purchased = client
        .list_purchased_applications(Some("o1"), Some("full"), Some("active"))
        .await
        .unwrap();
    assert_eq!(purchased.len(), 1);
    assert_eq!(purchased[0].app.as_deref(), Some("a1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/appstore/purchased?org=o1&responseType=full&filters=active"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_purchased_application_parses() {
    let server = start(|_| json_response(200, PURCHASED)).await;
    let mut client = authed_client(&server);
    let purchased = client.get_purchased_application("p1").await.unwrap();
    assert_eq!(purchased.org.as_deref(), Some("o1"));
    assert_eq!(purchased.configuration.as_ref().unwrap()["k"], "v");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/appstore/purchased/p1");
}

#[tokio::test]
async fn update_purchased_application_puts_untyped_body() {
    let server = start(|_| json_response(200, PURCHASED)).await;
    let mut client = authed_client(&server);
    let body = serde_json::json!({"configuration": {"mode": "auto"}});
    let purchased = client
        .update_purchased_application("p1", &body)
        .await
        .unwrap();
    assert_eq!(purchased.id, "p1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/appstore/purchased/p1");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["configuration"]["mode"], "auto");
}

#[tokio::test]
async fn delete_purchased_application_sends_delete() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = authed_client(&server);
    client.delete_purchased_application("p1").await.unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/appstore/purchased/p1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_purchased_application_status_returns_untyped_object() {
    let server = start(|_| json_response(200, r#"{"status":"installed"}"#)).await;
    let mut client = authed_client(&server);
    let status = client.get_purchased_application_status("p1").await.unwrap();
    assert_eq!(status["status"], "installed");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/appstore/purchased/p1/status");
}

#[tokio::test]
async fn run_purchased_application_action_posts_body() {
    let server = start(|_| json_response(200, PURCHASED)).await;
    let mut client = authed_client(&server);
    let request = ApplicationOperationReq {
        action: "install".to_string(),
        params: serde_json::json!({"version": "1.2.3.5"}),
    };
    let purchased = client
        .run_purchased_application_action("p1", &request)
        .await
        .unwrap();
    assert_eq!(purchased.id, "p1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/appstore/purchased/p1/action");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["action"], "install");
    assert_eq!(sent["params"]["version"], "1.2.3.5");
}

#[tokio::test]
async fn list_app_identifications_sends_paging_and_parses_array() {
    let server = start(|_| json_response(200, &format!("[{APP_IDENT}]"))).await;
    let mut client = authed_client(&server);
    let idents = client
        .list_app_identifications(Some(0), Some(10), Some("o1"))
        .await
        .unwrap();
    assert_eq!(idents.len(), 1);
    assert_eq!(idents[0].id.as_deref(), Some("i1"));
    assert_eq!(
        idents[0].rules.as_ref().unwrap()[0].protocol.as_deref(),
        Some("tcp")
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/appidentifications?offset=0&limit=10&org=o1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_app_identification_posts_body_and_org() {
    let server = start(|_| json_response(201, APP_IDENT)).await;
    let mut client = authed_client(&server);
    let created = client
        .create_app_identification(&sample_identification(), Some("o1"))
        .await
        .unwrap();
    assert_eq!(created.name.as_deref(), Some("custom:app-name"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/appidentifications?org=o1");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["name"], "custom:mine");
    assert_eq!(sent["serviceClass"], "oam");
    assert_eq!(sent["rules"][0]["ports"], "42");
    assert!(sent.get("_id").is_none());
}

#[tokio::test]
async fn delete_app_identification_sends_delete_and_org() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = authed_client(&server);
    client
        .delete_app_identification("i1", Some("o1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/appidentifications/i1?org=o1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_imported_app_identification_parses() {
    let server = start(|_| json_response(200, APP_IDENT)).await;
    let mut client = authed_client(&server);
    let ident = client
        .get_imported_app_identification("i1", Some("o1"))
        .await
        .unwrap();
    assert_eq!(ident.importance.as_deref(), Some("high"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/appidentifications/imported/i1?org=o1"
    );
}

#[tokio::test]
async fn update_imported_app_identification_puts_cust_req_body() {
    let server = start(|_| json_response(200, APP_IDENT)).await;
    let mut client = authed_client(&server);
    let request = AppIdentImpCustReq {
        category: Some("internet".to_string()),
        service_class: Some("oam".to_string()),
        importance: Some("low".to_string()),
    };
    let updated = client
        .update_imported_app_identification("i1", &request, Some("o1"))
        .await
        .unwrap();
    assert_eq!(updated.id.as_deref(), Some("i1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/appidentifications/imported/i1?org=o1"
    );
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["serviceClass"], "oam");
    assert_eq!(sent["importance"], "low");
}

#[tokio::test]
async fn get_custom_app_identification_parses() {
    let server = start(|_| json_response(200, APP_IDENT)).await;
    let mut client = authed_client(&server);
    let ident = client
        .get_custom_app_identification("i1", None)
        .await
        .unwrap();
    assert_eq!(ident.name.as_deref(), Some("custom:app-name"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/appidentifications/custom/i1");
}

#[tokio::test]
async fn update_custom_app_identification_puts_body() {
    let server = start(|_| json_response(200, APP_IDENT)).await;
    let mut client = authed_client(&server);
    let updated = client
        .update_custom_app_identification("i1", &sample_identification(), Some("o1"))
        .await
        .unwrap();
    assert_eq!(updated.id.as_deref(), Some("i1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/appidentifications/custom/i1?org=o1");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["name"], "custom:mine");
}

#[tokio::test]
async fn reset_imported_app_identification_puts_body() {
    let server = start(|_| json_response(200, APP_IDENT)).await;
    let mut client = authed_client(&server);
    let reset = client
        .reset_imported_app_identification("i1", &sample_identification(), Some("o1"))
        .await
        .unwrap();
    assert_eq!(reset.id.as_deref(), Some("i1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/appidentifications/imported/i1/reset?org=o1"
    );
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["name"], "custom:mine");
}

#[tokio::test]
async fn list_installed_app_identifications_parses_summary() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"totalNotUpdated":3,"devices":[{"_id":"d1","updatedAt":"2026-11-28T00:00:00Z","clients":["c1"],"status":"ok"}]}"#,
        )
    })
    .await;
    let mut client = authed_client(&server);
    let installed = client
        .list_installed_app_identifications(Some(0), Some(5), Some("o1"))
        .await
        .unwrap();
    assert_eq!(installed.total_not_updated, Some(3));
    assert_eq!(
        installed.devices.as_ref().unwrap()[0].status.as_deref(),
        Some("ok")
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/appidentifications/installed?offset=0&limit=5&org=o1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[test]
fn model_app_identification_keeps_id_and_legacy_id_separate() {
    let parsed: AppIdentification =
        serde_json::from_str(r#"{"_id":"i1","id":"legacy","name":"custom:x"}"#).unwrap();
    assert_eq!(parsed.id.as_deref(), Some("i1"));
    assert_eq!(parsed.legacy_id.as_deref(), Some("legacy"));
}

#[test]
fn model_application_operation_req_serializes() {
    let value = serde_json::to_value(ApplicationOperationReq {
        action: "uninstall".to_string(),
        params: serde_json::json!({}),
    })
    .unwrap();
    assert_eq!(value["action"], "uninstall");
    assert_eq!(value["params"], serde_json::json!({}));
}
