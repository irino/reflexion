// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Devices` endpoints against the
//! shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::{
    CoordsConfigs, DeviceCommand, DeviceHardwareRequest, DeviceRequest, DeviceSendRequest,
    DeviceUpgradeRequest, DevicesDeleteRequest, DevicesUpgradeRequest,
};
use reflexion_api_client::Client;

#[tokio::test]
async fn delete_devices_sends_body_and_org() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = DevicesDeleteRequest {
        ids: Some(vec!["d1".to_string(), "d2".to_string()]),
        filters: None,
        remove_vrrp: Some(true),
    };
    client.delete_devices(&request, Some("org1")).await.unwrap();

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/devices?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["ids"], serde_json::json!(["d1", "d2"]));
    assert_eq!(body["removeVrrp"], true);
}

#[tokio::test]
async fn get_device_latest_versions_parses_backend_flat_shape() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"agent":"6.5.1","device":"6.5.1","router":"6.5.1"}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let latest = client.get_device_latest_versions().await.unwrap();
    let versions = latest.versions.unwrap();
    assert_eq!(versions.agent.as_deref(), Some("6.5.1"));
    assert_eq!(versions.device.as_deref(), Some("6.5.1"));
    assert_eq!(latest.version_deadline, None);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/latestVersions");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn apply_devices_posts_command_and_parses_job_ids() {
    let server = start(|_| {
        json_response(
            202,
            r#"{"ids":[101,102],"status":"completed","message":"","errorCodes":[]}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let command = DeviceCommand {
        method: Some("sync".to_string()),
        devices: Some(serde_json::json!({"ids": ["d1", "d2"]})),
        meta: None,
    };
    let response = client.apply_devices(&command, Some("org1")).await.unwrap();
    assert_eq!(response.ids, vec!["101".to_string(), "102".to_string()]);
    assert_eq!(response.status.as_deref(), Some("completed"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/apply?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "sync");
    assert_eq!(body["devices"]["ids"], serde_json::json!(["d1", "d2"]));
}

#[tokio::test]
async fn schedule_devices_upgrade_returns_untyped_body() {
    let server = start(|_| json_response(201, r#"{"scheduled":true}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = DevicesUpgradeRequest {
        devices: Some(vec!["d1".to_string()]),
        date: Some("2027-01-01T00:00:00.000Z".to_string()),
    };
    let response = client
        .schedule_devices_upgrade(&request, None)
        .await
        .unwrap();
    assert_eq!(response["scheduled"], true);

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/upgdSched");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["devices"], serde_json::json!(["d1"]));
    assert_eq!(body["date"], "2027-01-01T00:00:00.000Z");
}

#[tokio::test]
async fn get_device_parses_single_device_document() {
    // The backend answers a single device document even though
    // the golden master declares an array.
    let server = start(|_| {
        json_response(
            200,
            r#"{"_id":"d1","name":"edge-1","hostname":"edge-1.local","isApproved":true,"isConnected":false}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let device = client.get_device("d1", Some("org1")).await.unwrap();
    assert_eq!(device.id, "d1");
    assert_eq!(device.name, "edge-1");
    assert_eq!(device.is_approved, Some(true));
    assert_eq!(device.is_connected, Some(false));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/d1?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_device_sends_patch_and_query_params() {
    let server =
        start(|_| json_response(200, r#"{"_id":"d1","name":"edge-1","isApproved":true}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = DeviceRequest {
        is_approved: Some(true),
        ..Default::default()
    };
    let device = client
        .update_device("d1", &request, Some("org1"), Some(true))
        .await
        .unwrap();
    assert_eq!(device.is_approved, Some(true));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/devices/d1?org=org1&allowOverlapping=true"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["isApproved"], true);
}

#[tokio::test]
async fn delete_device_sends_query_params() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_device("d1", Some("org1"), Some("keep"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/devices/d1?org=org1&removeVrrp=keep");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn schedule_device_upgrade_returns_untyped_body() {
    let server = start(|_| json_response(201, r#"{"scheduled":true}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = DeviceUpgradeRequest {
        date: Some("2027-01-01T00:00:00.000Z".to_string()),
    };
    let response = client
        .schedule_device_upgrade("d1", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(response["scheduled"], true);

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/d1/upgdSched?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["date"], "2027-01-01T00:00:00.000Z");
}

#[tokio::test]
async fn get_device_configuration_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"deviceStatus":"connected","configuration":[{"message":"get-config","params":{"a":1}}]}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let config = client.get_device_configuration("d1", None).await.unwrap();
    assert_eq!(config.device_status.as_deref(), Some("connected"));
    let items = config.configuration.unwrap();
    assert_eq!(items[0].message.as_deref(), Some("get-config"));
    assert_eq!(items[0].params, Some(serde_json::json!({"a": 1})));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/d1/configuration");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_status_parses_backend_shape() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"isConnected":true,"state":"running","running":true}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let status = client.get_device_status("d1", Some("org1")).await.unwrap();
    assert_eq!(status.is_connected, Some(true));
    assert_eq!(status.state.as_deref(), Some("running"));
    assert_eq!(status.running, Some(true));
    assert_eq!(status.sync, None);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/d1/status?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_recovery_info_accepts_backend_token_name() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"deviceToken":"tok-1","server":"https://manage.example.com:443"}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let info = client.get_device_recovery_info("d1", None).await.unwrap();
    assert_eq!(info.token.as_deref(), Some("tok-1"));
    assert_eq!(
        info.server.as_deref(),
        Some("https://manage.example.com:443")
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/d1/recoveryInfo");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_device_coords_sends_required_org() {
    let server = start(|_| json_response(200, r#"{"coords":[40.4,5.7]}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = CoordsConfigs {
        coords: Some(vec![40.4, 5.7]),
    };
    let updated = client
        .update_device_coords("d1", &request, "org1")
        .await
        .unwrap();
    assert_eq!(updated.coords, Some(vec![40.4, 5.7]));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/devices/d1/coords?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["coords"], serde_json::json!([40.4, 5.7]));
}

#[tokio::test]
async fn get_device_cpu_optimization_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"isOptimized":false,"currentVppCores":1,"recommendedVppCores":4,"expectedThroughput":9.6,"expectedImprovement":"+300%","reason":"8-core device with QoS enabled","hardwareInfo":{"totalCores":8,"hasQos":true,"wanInterfaces":2},"optimizationSteps":["Navigate to General tab"]}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let report = client
        .get_device_cpu_optimization("d1", None)
        .await
        .unwrap();
    assert_eq!(report.is_optimized, Some(false));
    assert_eq!(report.recommended_vpp_cores, Some(4));
    assert_eq!(report.expected_throughput, Some(9.6));
    let hardware = report.hardware_info.unwrap();
    assert_eq!(hardware.total_cores, Some(8));
    assert_eq!(hardware.has_qos, Some(true));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/d1/cpu-optimization");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_device_hardware_sends_settings() {
    let server = start(|_| json_response(200, r#"{"jobId":"job-1","message":"queued"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = DeviceHardwareRequest {
        power_saving: Some(true),
        v_router_cores: Some(4),
    };
    let response = client
        .update_device_hardware("d1", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(response.job_id.as_deref(), Some("job-1"));
    assert_eq!(response.message.as_deref(), Some("queued"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/devices/d1/hardware?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["powerSaving"], true);
    assert_eq!(body["vRouterCores"], 4);
}

#[tokio::test]
async fn apply_device_parses_backend_device_document() {
    // The backend answers the updated device document, not the
    // golden master's ApplyJobsResponse.
    let server =
        start(|_| json_response(200, r#"{"_id":"d1","name":"edge-1","isConnected":true}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let command = DeviceCommand {
        method: Some("sync".to_string()),
        devices: None,
        meta: None,
    };
    let device = client.apply_device("d1", &command, None).await.unwrap();
    assert_eq!(device.id, "d1");
    assert_eq!(device.is_connected, Some(true));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/d1/apply");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "sync");
}

#[tokio::test]
async fn send_device_message_posts_job_and_parses_reply() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"router-cfg-hash":"abc123","message":{"output":"Mon Feb  8","returncode":0},"ok":1,"entity":"osReply"}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = DeviceSendRequest {
        entity: Some("agent".to_string()),
        api: Some("exec_timeout".to_string()),
        params: Some(serde_json::json!({"cmd": "date", "timeout": 60})),
    };
    let response = client
        .send_device_message("d1", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(response.router_cfg_hash.as_deref(), Some("abc123"));
    assert_eq!(response.ok, Some(1));
    assert_eq!(response.entity.as_deref(), Some("osReply"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/devices/d1/send?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["entity"], "agent");
    assert_eq!(body["api"], "exec_timeout");
    assert_eq!(body["params"]["cmd"], "date");
}
