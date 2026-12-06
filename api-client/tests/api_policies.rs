// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `MultiLink Policies` and
//! `Firewall Policies` endpoints against the shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::policies::{
    FirewallClassIpPort, FirewallClassIpProtoPort, FirewallClassTrafficTags,
    FirewallDestinationClass, FirewallIpPort, FirewallIpProtoPort, FirewallPolicyRequest,
    FirewallRuleClassification, FirewallRuleRequest, FirewallSourceClass, FirewallTrafficTags,
    Links, LinksRequest, MLAction, MLClassPrefix, MLClassification, MLPolicyRequest, MLPrefix,
    MLRuleRequest,
};
use reflexion_api_client::Client;

const ML_POLICY: &str = r#"{
    "_id": "65f000000000000000000001",
    "name": "ml-1",
    "description": "branch multilink",
    "applyOnWan": true,
    "overrideDefaultRoute": false,
    "rules": [{
        "_id": "65f000000000000000000002",
        "name": "web-first",
        "priority": 10,
        "enabled": true,
        "classification": {"prefix": {"ip": "10.0.0.0/24", "ports": "80", "protocol": "tcp"}},
        "action": {
            "links": [{
                "pathlabels": [{
                    "_id": "65f000000000000000000003",
                    "name": "pl-1",
                    "description": "primary",
                    "color": "red",
                    "type": "DIA"
                }],
                "order": "priority"
            }],
            "order": "priority",
            "fallback": "drop"
        }
    }]
}"#;

const FW_POLICY: &str = r#"{
    "_id": "65f000000000000000000011",
    "name": "fw-1",
    "description": "edge firewall",
    "isDefault": true,
    "rules": [{
        "_id": "65f000000000000000000012",
        "description": "allow web",
        "priority": 5,
        "enabled": true,
        "direction": "inbound",
        "inbound": "edgeAccess",
        "classification": {
            "source": {"ipPort": {"ip": "0.0.0.0/0", "ports": ""}},
            "destination": {"ipProtoPort": {
                "ip": "10.0.0.5", "ports": "443",
                "protocols": ["tcp"], "interface": "eth0"
            }}
        },
        "action": "allow",
        "interfaces": ["eth0"]
    }]
}"#;

/// A MultiLink policy request with a prefix classification and a
/// by-name link selection.
fn ml_request() -> MLPolicyRequest {
    MLPolicyRequest {
        name: "ml-1".to_string(),
        description: "branch multilink".to_string(),
        apply_on_wan: Some(true),
        override_default_route: None,
        rules: vec![MLRuleRequest {
            name: "web-first".to_string(),
            priority: 10,
            enabled: true,
            classification: MLClassification::Prefix(MLClassPrefix {
                prefix: MLPrefix {
                    ip: "10.0.0.0/24".to_string(),
                    ports: "80".to_string(),
                    protocol: "tcp".to_string(),
                },
            }),
            action: MLAction {
                links: vec![Links::Request(LinksRequest {
                    pathlabels: vec!["pl-1".to_string()],
                    order: "priority".to_string(),
                })],
                order: "priority".to_string(),
                fallback: "drop".to_string(),
            },
        }],
    }
}

/// A firewall policy request with ipPort source and traffic-tag
/// destination classifications.
fn fw_request() -> FirewallPolicyRequest {
    FirewallPolicyRequest {
        name: "fw-1".to_string(),
        description: Some("edge firewall".to_string()),
        is_default: Some(false),
        rules: vec![FirewallRuleRequest {
            description: None,
            priority: 5,
            enabled: true,
            direction: "inbound".to_string(),
            inbound: Some("edgeAccess".to_string()),
            classification: FirewallRuleClassification {
                source: Some(FirewallSourceClass::IpPort(FirewallClassIpPort {
                    ip_port: FirewallIpPort {
                        ip: Some("0.0.0.0/0".to_string()),
                        ports: Some(String::new()),
                    },
                })),
                destination: Some(FirewallDestinationClass::TrafficTags(
                    FirewallClassTrafficTags {
                        traffic_tags: FirewallTrafficTags {
                            category: "web".to_string(),
                            service_class: "gold".to_string(),
                            importance: "high".to_string(),
                        },
                    },
                )),
            },
            action: "allow".to_string(),
            interfaces: Some(vec!["eth0".to_string()]),
        }],
    }
}

#[tokio::test]
async fn list_ml_policies_parses_nested_rules() {
    let body = format!("[{ML_POLICY}]");
    let server = start(move |_| json_response(200, &body)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policies = client
        .list_ml_policies(Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(policies.len(), 1);
    let policy = &policies[0];
    assert_eq!(policy.id, "65f000000000000000000001");
    assert_eq!(policy.apply_on_wan, Some(true));
    assert_eq!(policy.override_default_route, Some(false));
    let rule = &policy.rules[0];
    assert!(matches!(
        rule.classification,
        MLClassification::Prefix(ref class)
            if class.prefix.ip == "10.0.0.0/24" && class.prefix.protocol == "tcp"
    ));
    assert!(matches!(
        rule.action.links[0],
        Links::Response(ref links)
            if links.pathlabels[0].name == "pl-1" && links.pathlabels[0].label_type == "DIA"
    ));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/mlpolicies?offset=0&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_ml_policy_posts_body_and_org() {
    let server = start(|_| json_response(201, ML_POLICY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let created = client
        .create_ml_policy(&ml_request(), Some("org1"))
        .await
        .unwrap();
    assert_eq!(created.name, "ml-1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/mlpolicies?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "ml-1");
    assert_eq!(body["applyOnWan"], true);
    assert!(body.get("overrideDefaultRoute").is_none());
    assert_eq!(
        body["rules"][0]["classification"]["prefix"]["ip"],
        "10.0.0.0/24"
    );
    assert_eq!(
        body["rules"][0]["action"]["links"][0]["pathlabels"][0],
        "pl-1"
    );
}

#[tokio::test]
async fn get_ml_policy_uses_id_path() {
    let server = start(|_| json_response(200, ML_POLICY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policy = client
        .get_ml_policy("65f000000000000000000001", None)
        .await
        .unwrap();
    assert_eq!(policy.description, "branch multilink");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/mlpolicies/65f000000000000000000001");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_ml_policy_puts_body() {
    let server = start(|_| json_response(200, ML_POLICY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let updated = client
        .update_ml_policy("65f000000000000000000001", &ml_request(), Some("org1"))
        .await
        .unwrap();
    assert_eq!(updated.id, "65f000000000000000000001");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/mlpolicies/65f000000000000000000001?org=org1"
    );
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["rules"][0]["name"], "web-first");
    assert_eq!(body["rules"][0]["priority"], 10);
}

#[tokio::test]
async fn delete_ml_policy_sends_delete() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_ml_policy("65f000000000000000000001", Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/mlpolicies/65f000000000000000000001?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_ml_policy_summaries_parses() {
    let server =
        start(|_| json_response(200, r#"[{"_id":"65f000000000000000000001","name":"ml-1"}]"#))
            .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let summaries = client
        .list_ml_policy_summaries(Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].name, "ml-1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/mlpolicies/list?offset=0&limit=10&org=org1"
    );
}

#[tokio::test]
async fn list_ml_policy_meta_parses_install_count() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"65f000000000000000000001","name":"ml-1","description":"d",
                 "installCount":{"installed":3,"pending":1,"failed":0,"deleted":2}}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let meta = client.list_ml_policy_meta(None, None, None).await.unwrap();
    assert_eq!(meta[0].install_count.installed, 3);
    assert_eq!(meta[0].install_count.deleted, 2);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/mlpolicies/meta");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_firewall_policies_parses_classification() {
    let body = format!("[{FW_POLICY}]");
    let server = start(move |_| json_response(200, &body)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policies = client
        .list_firewall_policies(Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    let rule = &policies[0].rules[0];
    assert_eq!(policies[0].is_default, Some(true));
    assert!(matches!(
        rule.classification.source,
        Some(FirewallSourceClass::IpPort(ref class)) if class.ip_port.ip.as_deref() == Some("0.0.0.0/0")
    ));
    assert!(matches!(
        rule.classification.destination,
        Some(FirewallDestinationClass::IpProtoPort(ref class))
            if class.ip_proto_port.protocols.as_deref() == Some(&["tcp".to_string()][..])
    ));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/firewallpolicies?offset=0&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_firewall_policy_posts_body_and_org() {
    let server = start(|_| json_response(201, FW_POLICY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let created = client
        .create_firewall_policy(&fw_request(), Some("org1"))
        .await
        .unwrap();
    assert_eq!(created.name, "fw-1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/firewallpolicies?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "fw-1");
    assert_eq!(body["isDefault"], false);
    assert_eq!(
        body["rules"][0]["classification"]["source"]["ipPort"]["ip"],
        "0.0.0.0/0"
    );
    assert_eq!(
        body["rules"][0]["classification"]["destination"]["trafficTags"]["serviceClass"],
        "gold"
    );
}

#[tokio::test]
async fn get_firewall_policy_uses_id_path() {
    let server = start(|_| json_response(200, FW_POLICY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let policy = client
        .get_firewall_policy("65f000000000000000000011", Some("org1"))
        .await
        .unwrap();
    assert_eq!(policy.rules[0].action, "allow");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/firewallpolicies/65f000000000000000000011?org=org1"
    );
}

#[tokio::test]
async fn update_firewall_policy_puts_body() {
    let server = start(|_| json_response(200, FW_POLICY)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let updated = client
        .update_firewall_policy("65f000000000000000000011", &fw_request(), None)
        .await
        .unwrap();
    assert_eq!(updated.id, "65f000000000000000000011");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/firewallpolicies/65f000000000000000000011"
    );
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["rules"][0]["direction"], "inbound");
    assert_eq!(body["rules"][0]["action"], "allow");
}

#[tokio::test]
async fn delete_firewall_policy_sends_delete() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_firewall_policy("65f000000000000000000011", None)
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/firewallpolicies/65f000000000000000000011"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_firewall_policy_summaries_parses() {
    let server =
        start(|_| json_response(200, r#"[{"_id":"65f000000000000000000011","name":"fw-1"}]"#))
            .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let summaries = client
        .list_firewall_policy_summaries(Some(5), Some(20), None)
        .await
        .unwrap();
    assert_eq!(summaries[0].id, "65f000000000000000000011");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/firewallpolicies/list?offset=5&limit=20"
    );
}

#[tokio::test]
async fn list_firewall_policy_meta_parses_install_count() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"65f000000000000000000011","name":"fw-1","description":"d",
                 "installCount":{"installed":0,"pending":0,"failed":1,"deleted":0}}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let meta = client
        .list_firewall_policy_meta(Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(meta[0].install_count.failed, 1);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/firewallpolicies/meta?offset=0&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[test]
fn ml_policy_request_uses_wire_names() {
    let value = serde_json::to_value(ml_request()).unwrap();
    assert_eq!(value["applyOnWan"], true);
    assert!(value.get("overrideDefaultRoute").is_none());
    let rule = &value["rules"][0];
    assert_eq!(rule["classification"]["prefix"]["ports"], "80");
    assert_eq!(rule["classification"]["prefix"]["protocol"], "tcp");
    assert_eq!(
        rule["action"]["links"][0]["pathlabels"],
        serde_json::json!(["pl-1"])
    );
    assert_eq!(rule["action"]["fallback"], "drop");
}

#[test]
fn ml_classification_variants_parse() {
    let app: MLClassification =
        serde_json::from_str(r#"{"application":{"appId":"app-9"}}"#).unwrap();
    assert!(matches!(app, MLClassification::App(ref class) if class.application.app_id == "app-9"));

    let category: MLClassification = serde_json::from_str(
        r#"{"application":{"category":"web","serviceClass":"gold","importance":"low"}}"#,
    )
    .unwrap();
    assert!(matches!(
        category,
        MLClassification::Category(ref class) if class.application.importance == "low"
    ));
}

#[test]
fn firewall_policy_request_uses_wire_names() {
    let value = serde_json::to_value(fw_request()).unwrap();
    assert_eq!(value["isDefault"], false);
    let classification = &value["rules"][0]["classification"];
    assert_eq!(classification["source"]["ipPort"]["ports"], "");
    assert_eq!(
        classification["destination"]["trafficTags"]["importance"],
        "high"
    );
    assert!(value["rules"][0].get("description").is_none());
}

#[test]
fn firewall_classification_variants_parse() {
    let parsed: FirewallRuleClassification = serde_json::from_str(
        r#"{"source":{"trafficId":"tid-1"},
            "destination":{"ipProtoPort":{"ip":"10.0.0.0/8","protocols":["udp","icmp"]}}}"#,
    )
    .unwrap();
    assert!(matches!(
        parsed.source,
        Some(FirewallSourceClass::TrafficId(ref class)) if class.traffic_id == "tid-1"
    ));
    assert!(matches!(
        parsed.destination,
        Some(FirewallDestinationClass::IpProtoPort(ref class))
            if class.ip_proto_port.interface.is_none()
    ));

    // The ipProtoPort wrapper also round-trips through the typed
    // struct used to build it.
    let built = FirewallRuleClassification {
        source: None,
        destination: Some(FirewallDestinationClass::IpProtoPort(
            FirewallClassIpProtoPort {
                ip_proto_port: FirewallIpProtoPort {
                    ip: Some("10.0.0.0/8".to_string()),
                    ports: None,
                    protocols: Some(vec!["udp".to_string()]),
                    interface: None,
                },
            },
        )),
    };
    let value = serde_json::to_value(&built).unwrap();
    assert_eq!(
        value["destination"]["ipProtoPort"]["protocols"],
        serde_json::json!(["udp"])
    );
    assert!(value.get("source").is_none());
}
