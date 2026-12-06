// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the device network sub-resource
//! endpoints (static routes, DHCP, routes, OSPF, interface
//! actions/status, logs, traces, BGP) against the shared mock
//! server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::device_network::{
    DhcpMacAssign, DhcpOptionItem, DhcpRequest, InterfaceOperationParams, InterfaceOperationReq,
    OspfConfigs, StaticRouteRequest,
};
use reflexion_api_client::Client;

/// Builds an authenticated client for `server`.
fn client_for(server: &common::MockServer) -> Client {
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
}

/// A minimal static-route request body.
fn static_route_request() -> StaticRouteRequest {
    StaticRouteRequest {
        destination: Some("10.0.0.0/24".to_string()),
        gateway: Some("192.168.1.1".to_string()),
        ..Default::default()
    }
}

/// A minimal DHCP request body.
fn dhcp_request() -> DhcpRequest {
    DhcpRequest {
        interface: "0000:00:08.00".to_string(),
        range_start: "20.20.20.2".to_string(),
        range_end: "20.20.20.255".to_string(),
        dns: None,
        options: None,
        mac_assign: None,
        default_lease_time: None,
        max_lease_time: None,
    }
}

#[tokio::test]
async fn get_device_routes_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{
                "error": null, "deviceStatus": "connected",
                "osRoutes": [{"metric": 0, "destination": "10.0.0.0/24",
                              "protocol": "static", "interface": "eth0",
                              "gateway": "192.168.1.1"}],
                "vppRoutes": [{"metric": 6}]
            }"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let routes = client
        .get_device_routes("dev1", Some(0), Some(10))
        .await
        .unwrap();
    assert_eq!(routes.device_status.as_deref(), Some("connected"));
    assert_eq!(
        routes.os_routes.unwrap()[0].destination.as_deref(),
        Some("10.0.0.0/24")
    );
    assert_eq!(routes.vpp_routes.unwrap()[0].metric, Some(6));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/routes?offset=0&limit=10"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_ospf_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"helloInterval": 10, "deadInterval": 40,
                "routerId": "1.2.3.4", "redistributeBgp": true}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let ospf = client.get_device_ospf("dev1", Some("org1")).await.unwrap();
    assert_eq!(ospf.hello_interval, Some(10));
    assert_eq!(ospf.router_id.as_deref(), Some("1.2.3.4"));
    assert_eq!(ospf.redistribute_bgp, Some(true));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/dev1/routing/ospf?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_device_ospf_sends_body_and_required_org() {
    let server =
        start(|_| json_response(200, r#"{"helloInterval": 5, "routerId": "1.2.3.4"}"#)).await;
    let mut client = client_for(&server);
    let request = OspfConfigs {
        hello_interval: Some(5),
        router_id: Some("1.2.3.4".to_string()),
        ..Default::default()
    };
    let ospf = client
        .update_device_ospf("dev1", &request, "org1")
        .await
        .unwrap();
    assert_eq!(ospf.hello_interval, Some(5));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/devices/dev1/routing/ospf?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["helloInterval"], 5);
    assert_eq!(body["routerId"], "1.2.3.4");
}

#[tokio::test]
async fn run_interface_action_pin_sends_body() {
    let server =
        start(|_| json_response(200, r#"{"error": null, "deviceStatus": "connected"}"#)).await;
    let mut client = client_for(&server);
    let request = InterfaceOperationReq {
        op: "pin".to_string(),
        params: Some(InterfaceOperationParams {
            current_pin: "1234".to_string(),
            enable: true,
            new_pin: "5678".to_string(),
            puk: "12345678".to_string(),
        }),
    };
    let response = client
        .run_interface_action("dev1", "if1", &request)
        .await
        .unwrap();
    assert_eq!(response.device_status.as_deref(), Some("connected"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/dev1/interfaces/if1/action");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["op"], "pin");
    assert_eq!(body["params"]["currentPin"], "1234");
    assert_eq!(body["params"]["newPin"], "5678");
    assert_eq!(body["params"]["puk"], "12345678");
}

#[tokio::test]
async fn run_interface_action_reset_parses_backend_shape() {
    let server = start(|_| {
        json_response(
            202,
            r#"{"method": "reset-lte",
                "data": {"device": "dev1", "org": "org1",
                         "shouldUpdateTunnel": false}}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let request = InterfaceOperationReq {
        op: "reset".to_string(),
        params: None,
    };
    let response = client
        .run_interface_action("dev1", "if1", &request)
        .await
        .unwrap();
    assert_eq!(response.method.as_deref(), Some("reset-lte"));
    let data = response.data.unwrap();
    assert_eq!(data.device.as_deref(), Some("dev1"));
    assert_eq!(data.should_update_tunnel, Some(false));

    let requests = server.requests();
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["op"], "reset");
    assert!(body.get("params").is_none());
}

#[tokio::test]
async fn get_interface_status_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"error": null, "deviceStatus": "connected",
                "status": {"clients": [], "accessPointStatus": true}}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let status = client
        .get_interface_status("dev1", "if1", Some("org1"), Some(true))
        .await
        .unwrap();
    assert_eq!(status.device_status, "connected");
    assert_eq!(status.status["accessPointStatus"], true);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/interfaces/if1/status?org=org1&getEdgeData=true"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_logs_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"error": null, "deviceStatus": "connected",
                "logs": ["line1", "line2"]}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let logs = client
        .get_device_logs("dev1", Some(0), Some(50), Some("vpp"))
        .await
        .unwrap();
    assert_eq!(
        logs.logs.as_deref(),
        Some(&["line1".to_string(), "line2".to_string()][..])
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/logs?offset=0&limit=50&filter=vpp"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_packet_traces_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"error": null, "deviceStatus": "connected",
                "traces": ["trace1"]}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let traces = client
        .get_device_packet_traces("dev1", Some(100), Some(5))
        .await
        .unwrap();
    assert_eq!(traces.traces.as_deref(), Some(&["trace1".to_string()][..]));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/traces?packets=100&timeout=5"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_bgp_status_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"error": null, "deviceStatus": "connected",
                "status": {"time": 12.5, "neighbors": ["10.0.0.1"]}}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let bgp = client
        .get_device_bgp_status("dev1", Some(true))
        .await
        .unwrap();
    assert_eq!(bgp.device_status.as_deref(), Some("connected"));
    let status = bgp.status.unwrap();
    assert_eq!(status["neighbors"][0], "10.0.0.1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/bgp/status?getEdgeData=true"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_device_static_routes_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id": "r1", "destination": "10.0.0.0/24",
                 "gateway": "192.168.1.1", "status": "completed"}]"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let routes = client
        .list_device_static_routes("dev1", Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].id.as_deref(), Some("r1"));
    assert_eq!(routes[0].destination.as_deref(), Some("10.0.0.0/24"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/staticroutes?offset=0&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_device_static_route_sends_body_and_required_org() {
    let server = start(|_| {
        json_response(
            201,
            r#"{"_id": "r1", "destination": "10.0.0.0/24",
                "gateway": "192.168.1.1"}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let route = client
        .create_device_static_route("dev1", &static_route_request(), "org1")
        .await
        .unwrap();
    assert_eq!(route.id.as_deref(), Some("r1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/dev1/staticroutes?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["destination"], "10.0.0.0/24");
    assert_eq!(body["gateway"], "192.168.1.1");
}

#[tokio::test]
async fn delete_device_static_route_sends_delete() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = client_for(&server);
    client
        .delete_device_static_route("dev1", "r1", Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/staticroutes/r1?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_device_static_route_sends_patch() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"_id": "r1", "destination": "10.0.0.0/24",
                "gateway": "192.168.1.254"}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let route = client
        .update_device_static_route("dev1", "r1", &static_route_request(), Some("org1"))
        .await
        .unwrap();
    assert_eq!(route.gateway.as_deref(), Some("192.168.1.254"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/staticroutes/r1?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["destination"], "10.0.0.0/24");
}

#[tokio::test]
async fn list_device_dhcp_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id": "d1", "interface": "0000:00:08.00",
                 "rangeStart": "20.20.20.2", "rangeEnd": "20.20.20.255",
                 "status": "completed"}]"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let list = client
        .list_device_dhcp("dev1", Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].range_start.as_deref(), Some("20.20.20.2"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/dhcp?offset=0&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_device_dhcp_sends_body() {
    let server = start(|_| {
        json_response(
            202,
            r#"{"_id": "d1", "interface": "0000:00:08.00",
                "rangeStart": "20.20.20.2", "rangeEnd": "20.20.20.255"}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let mut request = dhcp_request();
    request.dns = Some(vec!["8.8.8.8".to_string()]);
    request.options = Some(vec![DhcpOptionItem {
        option: Some("routers".to_string()),
        code: Some("3".to_string()),
        value: Some("20.20.20.100".to_string()),
    }]);
    request.mac_assign = Some(vec![DhcpMacAssign {
        host: "host1".to_string(),
        mac: "08:00:27:fd:00:00".to_string(),
        ipv4: "20.20.20.20".to_string(),
        use_host_name_as_dhcp_option: None,
    }]);
    let dhcp = client
        .create_device_dhcp("dev1", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(dhcp.id.as_deref(), Some("d1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/dev1/dhcp?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["interface"], "0000:00:08.00");
    assert_eq!(body["rangeStart"], "20.20.20.2");
    assert_eq!(body["rangeEnd"], "20.20.20.255");
    assert_eq!(body["dns"][0], "8.8.8.8");
    assert_eq!(body["options"][0]["code"], "3");
    assert_eq!(body["macAssign"][0]["mac"], "08:00:27:fd:00:00");
}

#[tokio::test]
async fn get_device_dhcp_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"_id": "d1", "interface": "0000:00:08.00",
                "rangeStart": "20.20.20.2", "rangeEnd": "20.20.20.255",
                "maxLeaseTime": 7200}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let dhcp = client
        .get_device_dhcp("dev1", "d1", Some("org1"))
        .await
        .unwrap();
    assert_eq!(dhcp.max_lease_time, Some(7200.0));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/dev1/dhcp/d1?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_device_dhcp_sends_body() {
    let server = start(|_| {
        json_response(
            202,
            r#"{"_id": "d1", "interface": "0000:00:08.00",
                "rangeStart": "20.20.20.10", "rangeEnd": "20.20.20.255"}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let mut request = dhcp_request();
    request.range_start = "20.20.20.10".to_string();
    let dhcp = client
        .update_device_dhcp("dev1", "d1", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(dhcp.range_start.as_deref(), Some("20.20.20.10"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/devices/dev1/dhcp/d1?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["rangeStart"], "20.20.20.10");
}

#[tokio::test]
async fn delete_device_dhcp_sends_delete_with_force() {
    let server = start(|_| json_response(202, "")).await;
    let mut client = client_for(&server);
    client
        .delete_device_dhcp("dev1", "d1", Some("true"), Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/dhcp/d1?force=true&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn patch_device_dhcp_sends_patch_without_body() {
    let server = start(|_| {
        json_response(
            202,
            r#"{"_id": "d1", "interface": "0000:00:08.00",
                "rangeStart": "20.20.20.2", "rangeEnd": "20.20.20.255",
                "status": "completed"}"#,
        )
    })
    .await;
    let mut client = client_for(&server);
    let dhcp = client
        .patch_device_dhcp("dev1", "d1", Some("org1"))
        .await
        .unwrap();
    assert_eq!(dhcp.status.as_deref(), Some("completed"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].path, "/api/devices/dev1/dhcp/d1?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    assert_eq!(requests[0].body, "");
}
