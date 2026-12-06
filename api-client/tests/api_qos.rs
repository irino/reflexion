// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `QOS Policies` endpoints (QoS
//! policies and the QoS traffic map) against the shared mock
//! server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::QosPolicyRequest;
use reflexion_api_client::Client;

const POLICY_BODY: &str = r#"{
    "_id": "65f0000000000000000000aa",
    "name": "voice",
    "description": "voice traffic",
    "advanced": false,
    "outbound": {"rules": [{"dscp": 46}]},
    "inbound": null
}"#;

fn sample_request() -> QosPolicyRequest {
    QosPolicyRequest {
        name: "voice".to_string(),
        description: Some("voice traffic".to_string()),
        advanced: Some(false),
        outbound: Some(serde_json::json!({"rules": [{"dscp": 46}]})),
        inbound: None,
    }
}

#[tokio::test]
async fn list_qos_policies_sends_pagination_and_org_and_parses() {
    let server = start(|_| json_response(200, &format!("[{POLICY_BODY}]"))).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policies = client
        .list_qos_policies(Some(5), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(policies.len(), 1);
    assert_eq!(policies[0].id, "65f0000000000000000000aa");
    assert_eq!(policies[0].name, "voice");
    assert_eq!(
        policies[0].outbound,
        Some(serde_json::json!({"rules": [{"dscp": 46}]}))
    );
    assert_eq!(policies[0].inbound, None);

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/qosPolicies?offset=5&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_qos_policies_omits_unset_query_params() {
    let server = start(|_| json_response(200, "[]")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policies = client.list_qos_policies(None, None, None).await.unwrap();
    assert!(policies.is_empty());

    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/qosPolicies");
}

#[tokio::test]
async fn create_qos_policy_posts_body_and_parses_201() {
    let server = start(|_| json_response(201, POLICY_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policy = client
        .create_qos_policy(&sample_request(), Some("org1"))
        .await
        .unwrap();
    assert_eq!(policy.id, "65f0000000000000000000aa");
    assert_eq!(policy.name, "voice");

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/qosPolicies?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "voice");
    assert_eq!(body["description"], "voice traffic");
    assert_eq!(body["advanced"], false);
    assert_eq!(
        body["outbound"],
        serde_json::json!({"rules": [{"dscp": 46}]})
    );
    assert!(body.get("inbound").is_none());
}

#[tokio::test]
async fn get_qos_policy_fetches_by_id() {
    let server = start(|_| json_response(200, POLICY_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policy = client
        .get_qos_policy("65f0000000000000000000aa", Some("org1"))
        .await
        .unwrap();
    assert_eq!(policy.name, "voice");
    assert_eq!(policy.description.as_deref(), Some("voice traffic"));
    assert_eq!(policy.advanced, Some(false));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/qosPolicies/65f0000000000000000000aa?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_qos_policy_puts_body_and_parses() {
    let server = start(|_| json_response(200, POLICY_BODY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policy = client
        .update_qos_policy("65f0000000000000000000aa", &sample_request(), None)
        .await
        .unwrap();
    assert_eq!(policy.id, "65f0000000000000000000aa");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/qosPolicies/65f0000000000000000000aa"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "voice");
    assert_eq!(body["advanced"], false);
}

#[tokio::test]
async fn delete_qos_policy_sends_delete_and_accepts_empty_body() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_qos_policy("65f0000000000000000000aa", Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/qosPolicies/65f0000000000000000000aa?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_qos_policy_summaries_parses_id_and_name() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"65f0000000000000000000aa","name":"voice"},
                {"_id":"65f0000000000000000000bb","name":"bulk"}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let summaries = client
        .list_qos_policy_summaries(Some(0), Some(20), Some("org1"))
        .await
        .unwrap();
    assert_eq!(summaries.len(), 2);
    assert_eq!(summaries[0].id, "65f0000000000000000000aa");
    assert_eq!(summaries[0].name, "voice");
    assert_eq!(summaries[1].name, "bulk");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/qosPolicies/list?offset=0&limit=20&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_qos_policy_meta_sends_only_org_and_parses_install_counts() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"65f0000000000000000000aa","name":"voice",
                 "description":"voice traffic",
                 "installCount":{"installed":3,"pending":1,"failed":0,"deleted":2}}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let meta = client.list_qos_policy_meta(Some("org1")).await.unwrap();
    assert_eq!(meta.len(), 1);
    assert_eq!(meta[0].name, "voice");
    assert_eq!(meta[0].description, "voice traffic");
    assert_eq!(meta[0].install_count.installed, 3);
    assert_eq!(meta[0].install_count.pending, 1);
    assert_eq!(meta[0].install_count.failed, 0);
    assert_eq!(meta[0].install_count.deleted, 2);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/qosPolicies/meta?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_qos_traffic_map_round_trips_value() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"oam":{"high":"realtime"},"signaling":{"medium":"best-effort"}}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let map = client.get_qos_traffic_map(Some("org1")).await.unwrap();
    assert_eq!(
        map,
        serde_json::json!({"oam": {"high": "realtime"}, "signaling": {"medium": "best-effort"}})
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/qosTrafficMap?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_qos_traffic_map_puts_value_and_round_trips() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"oam":{"high":"realtime"},"signaling":{"medium":"best-effort"}}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let sent =
        serde_json::json!({"oam": {"high": "realtime"}, "signaling": {"medium": "best-effort"}});
    let returned = client
        .update_qos_traffic_map(&sent, Some("org1"))
        .await
        .unwrap();
    assert_eq!(returned, sent);

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/qosTrafficMap?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body, sent);
}
