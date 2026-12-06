// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Path Labels`, `Link Monitors` and
//! `VRRP` endpoints against the shared mock server, plus model
//! unit tests for the group's main request types.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::network_services::{
    LinkMonitor, LinkMonitorRequest, PathLabelRequest, VrrpGroup, VrrpGroupDevice,
    VrrpGroupResponse,
};
use reflexion_api_client::Client;

const ID: &str = "65f0000000000000000000aa";
const ORG: &str = "65f0000000000000000000bb";

fn path_label_request() -> PathLabelRequest {
    PathLabelRequest {
        name: "branch-dia".to_string(),
        description: "Branch DIA path".to_string(),
        color: "#ff0000".to_string(),
        label_type: Some("DIA".to_string()),
    }
}

fn link_monitor_request() -> LinkMonitorRequest {
    LinkMonitorRequest {
        name: "wan-probe".to_string(),
        monitor_type: "icmp".to_string(),
        servers: Some(vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()]),
        urls: None,
        timeout: Some(2000.0),
        threshold: Some(60.0),
        attempts: Some(3.0),
    }
}

fn vrrp_group() -> VrrpGroup {
    VrrpGroup {
        id: None,
        name: Some("site-1".to_string()),
        virtual_router_id: Some(1.0),
        virtual_ip: Some("172.16.1.100".to_string()),
        preemption: Some(true),
        accept_mode: Some(false),
        devices: Some(vec![VrrpGroupDevice {
            device: Some("dev-1".to_string()),
            interface: Some("if-1".to_string()),
            priority: Some(100.0),
            track_interfaces_mandatory: Some(vec!["if-2".to_string()]),
            track_interfaces_optional: None,
        }]),
    }
}

// -----------------------------------------------------------------
// Path labels
// -----------------------------------------------------------------

#[tokio::test]
async fn list_path_labels_sends_paging_and_org_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r##"[{"_id":"65f0000000000000000000aa","name":"branch-dia","description":"Branch DIA path","color":"#ff0000","type":"DIA"}]"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let labels = client
        .list_path_labels(Some(5), Some(10), Some(ORG))
        .await
        .unwrap();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].id.as_deref(), Some(ID));
    assert_eq!(labels[0].name, "branch-dia");
    assert_eq!(labels[0].label_type, "DIA");

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        format!("/api/pathlabels?offset=5&limit=10&org={ORG}")
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_path_label_posts_body_and_parses() {
    let server = start(|_| {
        json_response(
            201,
            r##"{"_id":"65f0000000000000000000aa","name":"branch-dia","description":"Branch DIA path","color":"#ff0000","type":"DIA"}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let label = client
        .create_path_label(&path_label_request(), Some(ORG))
        .await
        .unwrap();
    assert_eq!(label.id.as_deref(), Some(ID));
    assert_eq!(label.color, "#ff0000");

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, format!("/api/pathlabels?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "branch-dia");
    assert_eq!(body["description"], "Branch DIA path");
    assert_eq!(body["color"], "#ff0000");
    assert_eq!(body["type"], "DIA");
}

#[tokio::test]
async fn get_path_label_uses_id_path_and_org() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"_id":"65f0000000000000000000aa","name":"tun","description":"Tunnel path","color":"#00ff00","type":"Tunnel"}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let label = client.get_path_label(ID, Some(ORG)).await.unwrap();
    assert_eq!(label.label_type, "Tunnel");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, format!("/api/pathlabels/{ID}?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_path_label_puts_body() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"_id":"65f0000000000000000000aa","name":"branch-dia","description":"Branch DIA path","color":"#0000ff","type":"DIA"}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let mut request = path_label_request();
    request.color = "#0000ff".to_string();
    let label = client
        .update_path_label(ID, &request, Some(ORG))
        .await
        .unwrap();
    assert_eq!(label.color, "#0000ff");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, format!("/api/pathlabels/{ID}?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["color"], "#0000ff");
    assert_eq!(body["name"], "branch-dia");
}

#[tokio::test]
async fn delete_path_label_accepts_no_content() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client.delete_path_label(ID, None).await.unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, format!("/api/pathlabels/{ID}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

// -----------------------------------------------------------------
// Link monitors
// -----------------------------------------------------------------

#[tokio::test]
async fn list_link_monitors_sends_paging_and_org_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r##"[{"_id":"65f0000000000000000000aa","name":"wan-probe","type":"icmp","servers":["1.1.1.1","8.8.8.8"],"urls":[],"timeout":2000,"threshold":60,"attempts":3}]"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let monitors = client
        .list_link_monitors(Some(0), Some(20), Some(ORG))
        .await
        .unwrap();
    assert_eq!(monitors.len(), 1);
    assert_eq!(monitors[0].monitor_type, "icmp");
    assert_eq!(
        monitors[0].servers,
        Some(vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()])
    );
    assert_eq!(monitors[0].timeout, Some(2000.0));
    assert_eq!(monitors[0].attempts, Some(3.0));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        format!("/api/linkmonitors?offset=0&limit=20&org={ORG}")
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_link_monitor_posts_body_and_parses() {
    let server = start(|_| {
        json_response(
            201,
            r##"{"_id":"65f0000000000000000000aa","name":"wan-probe","type":"icmp","servers":["1.1.1.1","8.8.8.8"],"timeout":2000,"threshold":60,"attempts":3}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let monitor = client
        .create_link_monitor(&link_monitor_request(), Some(ORG))
        .await
        .unwrap();
    assert_eq!(monitor.id.as_deref(), Some(ID));
    assert_eq!(monitor.threshold, Some(60.0));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, format!("/api/linkmonitors?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "wan-probe");
    assert_eq!(body["type"], "icmp");
    assert_eq!(body["servers"], serde_json::json!(["1.1.1.1", "8.8.8.8"]));
    assert_eq!(body["timeout"], serde_json::json!(2000.0));
    assert!(body.get("urls").is_none());
}

#[tokio::test]
async fn get_link_monitor_uses_id_path_and_org() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"_id":"65f0000000000000000000aa","name":"web-probe","type":"http","urls":["https://example.com/health"]}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let monitor = client.get_link_monitor(ID, Some(ORG)).await.unwrap();
    assert_eq!(monitor.monitor_type, "http");
    assert_eq!(
        monitor.urls,
        Some(vec!["https://example.com/health".to_string()])
    );
    assert_eq!(monitor.servers, None);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        format!("/api/linkmonitors/{ID}?org={ORG}")
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_link_monitor_puts_body() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"_id":"65f0000000000000000000aa","name":"wan-probe","type":"icmp","servers":["1.1.1.1"],"timeout":3000,"threshold":50,"attempts":5}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let mut request = link_monitor_request();
    request.timeout = Some(3000.0);
    let monitor = client
        .update_link_monitor(ID, &request, None)
        .await
        .unwrap();
    assert_eq!(monitor.timeout, Some(3000.0));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, format!("/api/linkmonitors/{ID}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["timeout"], serde_json::json!(3000.0));
    assert_eq!(body["attempts"], serde_json::json!(3.0));
}

#[tokio::test]
async fn delete_link_monitor_accepts_no_content() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client.delete_link_monitor(ID, Some(ORG)).await.unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        format!("/api/linkmonitors/{ID}?org={ORG}")
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

// -----------------------------------------------------------------
// VRRP
// -----------------------------------------------------------------

#[tokio::test]
async fn list_vrrp_groups_sends_org_and_device_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r##"[{"_id":"65f0000000000000000000aa","name":"VRRP group for Site 1","virtualRouterId":1,"virtualIp":"172.16.1.100","devices":[{"name":"Paris-1","_id":"dev-1","jobStatus":"done","status":{"state":"Master"},"interface":"eth1"}]}]"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let groups = client
        .list_vrrp_groups(Some(ORG), Some("dev-1"))
        .await
        .unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].virtual_router_id, Some(1.0));
    assert_eq!(groups[0].virtual_ip.as_deref(), Some("172.16.1.100"));
    let devices = groups[0].devices.as_ref().unwrap();
    assert_eq!(devices[0].name.as_deref(), Some("Paris-1"));
    assert_eq!(devices[0].id.as_deref(), Some("dev-1"));
    assert_eq!(devices[0].job_status.as_deref(), Some("done"));
    assert_eq!(devices[0].status.as_ref().unwrap()["state"], "Master");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        format!("/api/vrrp?org={ORG}&deviceId=dev-1")
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_vrrp_group_posts_body_and_parses_wrapper() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"vrrpGroup":{"name":"site-1","virtualRouterId":1,"virtualIp":"172.16.1.100","preemption":true,"acceptMode":false,"devices":[{"device":"dev-1","interface":"if-1","priority":100}]},"metadata":{"jobs":2,"reasons":["initial sync"]}}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let response = client
        .create_vrrp_group(&vrrp_group(), Some(ORG))
        .await
        .unwrap();
    let group = response.vrrp_group.as_ref().unwrap();
    assert_eq!(group.name.as_deref(), Some("site-1"));
    assert_eq!(group.devices.as_ref().unwrap()[0].priority, Some(100.0));
    let metadata = response.metadata.as_ref().unwrap();
    assert_eq!(metadata.jobs, Some(2.0));
    assert_eq!(metadata.reasons, Some(vec!["initial sync".to_string()]));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, format!("/api/vrrp?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "site-1");
    assert_eq!(body["virtualRouterId"], serde_json::json!(1.0));
    assert_eq!(body["virtualIp"], "172.16.1.100");
    assert_eq!(body["preemption"], true);
    assert_eq!(body["devices"][0]["device"], "dev-1");
    assert_eq!(
        body["devices"][0]["trackInterfacesMandatory"],
        serde_json::json!(["if-2"])
    );
    assert!(body.get("_id").is_none());
}

#[tokio::test]
async fn get_vrrp_status_parses_nested_device_status() {
    let server = start(|_| {
        json_response(
            200,
            r##"[{"_id":"65f0000000000000000000aa","name":"site-1","virtualIp":"172.16.1.100","virtualRouterId":1,"devices":[{"_id":"dev-1","name":"Paris-1","priority":100,"status":{"state":"Master","time":1700000000,"adjusted_priority":90}}]}]"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let status = client.get_vrrp_status().await.unwrap();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].id.as_deref(), Some(ID));
    assert_eq!(status[0].virtual_router_id, Some(1.0));
    let device = &status[0].devices.as_ref().unwrap()[0];
    assert_eq!(device.id.as_deref(), Some("dev-1"));
    assert_eq!(device.priority, Some(100.0));
    let device_status = device.status.as_ref().unwrap();
    assert_eq!(device_status.state.as_deref(), Some("Master"));
    assert_eq!(device_status.time, Some(1_700_000_000.0));
    assert_eq!(device_status.adjusted_priority, Some(90.0));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/vrrp/status");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_vrrp_group_uses_id_path_and_org() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"_id":"65f0000000000000000000aa","name":"site-1","virtualRouterId":1,"virtualIp":"172.16.1.100","preemption":false,"acceptMode":true,"devices":[]}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let group = client.get_vrrp_group(ID, Some(ORG)).await.unwrap();
    assert_eq!(group.id.as_deref(), Some(ID));
    assert_eq!(group.accept_mode, Some(true));
    assert_eq!(group.devices, Some(vec![]));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, format!("/api/vrrp/{ID}?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_vrrp_group_puts_body_and_parses_wrapper() {
    let server = start(|_| {
        json_response(
            200,
            r##"{"vrrpGroup":{"name":"site-1","virtualRouterId":2,"virtualIp":"172.16.1.100"},"metadata":{"jobs":1,"reasons":[]}}"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let mut request = vrrp_group();
    request.virtual_router_id = Some(2.0);
    let response = client
        .update_vrrp_group(ID, &request, Some(ORG))
        .await
        .unwrap();
    assert_eq!(
        response.vrrp_group.as_ref().unwrap().virtual_router_id,
        Some(2.0)
    );
    assert_eq!(response.metadata.as_ref().unwrap().jobs, Some(1.0));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, format!("/api/vrrp/{ID}?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["virtualRouterId"], serde_json::json!(2.0));
    assert_eq!(body["name"], "site-1");
}

#[tokio::test]
async fn delete_vrrp_group_accepts_no_content() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client.delete_vrrp_group(ID, Some(ORG)).await.unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, format!("/api/vrrp/{ID}?org={ORG}"));
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_vrrp_device_interfaces_sends_required_virtual_ip() {
    let server = start(|_| {
        json_response(
            200,
            r##"[{"_id":"dev-1","name":"Berlin","interfaces":{"eth1":{"_id":"if-1","name":"eth1","IPv4":"172.16.1.1/24","dhcp":"disabled","type":"LAN"}}}]"##,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let devices = client
        .list_vrrp_device_interfaces(Some(ORG), "172.16.1.100")
        .await
        .unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name.as_deref(), Some("Berlin"));
    let interfaces = devices[0].interfaces.as_ref().unwrap();
    let eth1 = &interfaces["eth1"];
    assert_eq!(eth1.ipv4.as_deref(), Some("172.16.1.1/24"));
    assert_eq!(eth1.interface_type.as_deref(), Some("LAN"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        format!("/api/vrrp/deviceVrrpInterfaces?org={ORG}&virtualIp=172.16.1.100")
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

// -----------------------------------------------------------------
// Model unit tests
// -----------------------------------------------------------------

#[test]
fn path_label_request_serializes_type_only_when_set() {
    let value = serde_json::to_value(path_label_request()).unwrap();
    assert_eq!(value["name"], "branch-dia");
    assert_eq!(value["type"], "DIA");

    let mut request = path_label_request();
    request.label_type = None;
    let value = serde_json::to_value(&request).unwrap();
    assert!(value.get("type").is_none());
    assert_eq!(value["color"], "#ff0000");
}

#[test]
fn link_monitor_request_omits_unset_optionals() {
    let value = serde_json::to_value(link_monitor_request()).unwrap();
    assert_eq!(value["type"], "icmp");
    assert_eq!(value["servers"], serde_json::json!(["1.1.1.1", "8.8.8.8"]));
    assert_eq!(value["timeout"], serde_json::json!(2000.0));
    assert!(value.get("urls").is_none());
}

#[test]
fn link_monitor_parses_spec_example() {
    let parsed: LinkMonitor = serde_json::from_str(
        r##"{"_id":"65f0000000000000000000aa","name":"name","type":"icmp","servers":["1.1.1.1","8.8.8.8"],"urls":[],"timeout":2000,"threshold":60,"attempts":3}"##,
    )
    .unwrap();
    assert_eq!(parsed.name, "name");
    assert_eq!(parsed.urls, Some(vec![]));
    assert_eq!(parsed.threshold, Some(60.0));
}

#[test]
fn vrrp_group_serializes_with_wire_names() {
    let value = serde_json::to_value(vrrp_group()).unwrap();
    assert_eq!(value["virtualRouterId"], serde_json::json!(1.0));
    assert_eq!(value["virtualIp"], "172.16.1.100");
    assert_eq!(value["acceptMode"], false);
    assert_eq!(
        value["devices"][0]["trackInterfacesMandatory"],
        serde_json::json!(["if-2"])
    );
    assert!(value["devices"][0].get("trackInterfacesOptional").is_none());
    assert!(value.get("_id").is_none());
}

#[test]
fn vrrp_group_response_parses_wrapper_and_metadata() {
    let parsed: VrrpGroupResponse = serde_json::from_str(
        r##"{"vrrpGroup":{"name":"g","virtualRouterId":3},"metadata":{"jobs":4,"reasons":["a","b"]}}"##,
    )
    .unwrap();
    assert_eq!(
        parsed.vrrp_group.as_ref().unwrap().virtual_router_id,
        Some(3.0)
    );
    let metadata = parsed.metadata.as_ref().unwrap();
    assert_eq!(metadata.jobs, Some(4.0));
    assert_eq!(
        metadata.reasons,
        Some(vec!["a".to_string(), "b".to_string()])
    );

    let empty: VrrpGroupResponse = serde_json::from_str("{}").unwrap();
    assert_eq!(empty.vrrp_group, None);
    assert_eq!(empty.metadata, None);
}
