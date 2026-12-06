// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Statistics`, `Tunnels` and `Peers`
//! endpoints against the shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::{
    Peer, TunnelNotifications, TunnelNotificationsSchema, TunnelsNotificationsPut,
};
use reflexion_api_client::Client;

fn authed_client(base_url: String) -> Client {
    let mut client = Client::new(base_url);
    client.set_token("jwt");
    client
}

#[tokio::test]
async fn get_devices_statistics_sends_query_and_parses() {
    let server =
        start(|_| json_response(200, r#"[{"status":{"connected":2}},{"status":null}]"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let stats = client
        .get_devices_statistics(Some("org1"), Some(100), Some(200))
        .await
        .unwrap();
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].status, Some(serde_json::json!({"connected": 2})));
    assert_eq!(stats[1].status, None);

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/statistics?org=org1&startTime=100&endTime=200"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_statistics_sends_query_and_parses() {
    let server = start(|_| json_response(200, r#"[{"status":{"rx":1}}]"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let stats = client
        .get_device_statistics("dev1", Some("org1"), Some("2"), None, Some(200))
        .await
        .unwrap();
    assert_eq!(stats.len(), 1);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/statistics?org=org1&ifnum=2&endTime=200"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_device_tunnel_statistics_returns_untyped_rows() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"time":1596904500,"interface":"All","rx_bps":1102.33,"status":"up"}]"#,
        )
    })
    .await;
    let mut client = authed_client(server.base_url.clone());
    let rows = client
        .get_device_tunnel_statistics("dev1", None, Some("3"), Some(100), None)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["rx_bps"], 1102.33);
    assert_eq!(rows[0]["status"], "up");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/tunnelstats?tunnelnum=3&startTime=100"
    );
}

#[tokio::test]
async fn get_device_health_returns_untyped_rows() {
    let server =
        start(|_| json_response(200, r#"[{"time":1596904500,"cpu":[2.4,1.4],"mem":65.3}]"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let rows = client
        .get_device_health("dev1", Some("org1"), Some(100), Some(200))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["mem"], 65.3);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/devices/dev1/health?org=org1&startTime=100&endTime=200"
    );
}

#[tokio::test]
async fn list_tunnels_sends_all_query_params() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"tun1","num":1,"tunnelStatus":"Connected","isActive":true}]"#,
        )
    })
    .await;
    let mut client = authed_client(server.base_url.clone());
    let tunnels = client
        .list_tunnels(
            Some(0),
            Some(10),
            Some("num"),
            Some("asc"),
            Some("active"),
            Some("full"),
            Some("org1"),
        )
        .await
        .unwrap();
    assert_eq!(tunnels.len(), 1);
    assert_eq!(tunnels[0].id, "tun1");
    assert_eq!(tunnels[0].tunnel_status.as_deref(), Some("Connected"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/tunnels?offset=0&limit=10&sortField=num&sortOrder=asc&filters=active&response=full&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn delete_tunnel_returns_deleted_tunnel() {
    let server =
        start(|_| json_response(200, r#"{"_id":"tun1","num":1,"tunnelStatus":"Pending"}"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let tunnel = client
        .delete_tunnel("tun1", Some("org1"))
        .await
        .unwrap()
        .expect("spec-shaped body yields the deleted tunnel");
    assert_eq!(tunnel.id, "tun1");
    assert_eq!(tunnel.tunnel_status.as_deref(), Some("Pending"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/tunnels/tun1?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn delete_tunnel_empty_body_decodes_as_none() {
    // The Rust backend answers this DELETE with an empty 200 body.
    let server = start(|_| json_response(200, "")).await;
    let mut client = authed_client(server.base_url.clone());
    let tunnel = client.delete_tunnel("tun1", None).await.unwrap();
    assert_eq!(tunnel, None);

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/tunnels/tun1");
}

#[tokio::test]
async fn update_tunnels_notifications_empty_body_decodes_as_none() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = authed_client(server.base_url.clone());
    let request = TunnelsNotificationsPut {
        organization_id: Some("org1".to_string()),
        tunnels_list: Some(vec!["tun1".to_string()]),
        notifications: Some(TunnelNotifications {
            round_trip_time: Some(TunnelNotificationsSchema {
                warning_threshold: Some(100.0),
                critical_threshold: Some(250.0),
            }),
            default_drop_rate: None,
        }),
    };
    let result = client.update_tunnels_notifications(&request).await.unwrap();
    assert_eq!(result, None);

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/tunnels/notifications");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["organizationId"], "org1");
    assert_eq!(body["tunnelsList"][0], "tun1");
    assert_eq!(
        body["notifications"]["Link/Tunnel round trip time"]["criticalThreshold"],
        250.0
    );
}

#[tokio::test]
async fn update_tunnels_notifications_accepted_body_decodes_as_some() {
    let server =
        start(|_| json_response(202, r#"{"ids":[1,2],"status":"completed","message":"ok"}"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let result = client
        .update_tunnels_notifications(&TunnelsNotificationsPut::default())
        .await
        .unwrap();
    let body = result.expect("202 body should decode as Some");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["ids"][1], 2);

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/tunnels/notifications");
}

#[tokio::test]
async fn list_device_tunnels_parses() {
    let server = start(|_| json_response(200, r#"[{"_id":"tun9","num":9}]"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let tunnels = client
        .list_device_tunnels("dev1", Some("org1"))
        .await
        .unwrap();
    assert_eq!(tunnels.len(), 1);
    assert_eq!(tunnels[0].num, Some(9));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/devices/dev1/tunnels?org=org1");
}

#[tokio::test]
async fn list_peers_sends_query_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"peer1","name":"AWS","remoteIP":"100.100.100.100"}]"#,
        )
    })
    .await;
    let mut client = authed_client(server.base_url.clone());
    let peers = client
        .list_peers(Some(0), Some(5), Some("org1"))
        .await
        .unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].id.as_deref(), Some("peer1"));
    assert_eq!(peers[0].remote_ip.as_deref(), Some("100.100.100.100"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/peers?offset=0&limit=5&org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_peer_sends_body_and_parses() {
    let server =
        start(|_| json_response(200, r#"{"_id":"peer1","name":"AWS","psk":"secret"}"#)).await;
    let mut client = authed_client(server.base_url.clone());
    let peer = Peer {
        name: Some("AWS".to_string()),
        psk: Some("secret".to_string()),
        ike_dh_group: Some("modp-2048".to_string()),
        ..Peer::default()
    };
    let created = client.create_peer(&peer, Some("org1")).await.unwrap();
    assert_eq!(created.id.as_deref(), Some("peer1"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/peers?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "AWS");
    assert_eq!(body["psk"], "secret");
    assert_eq!(body["ikeDhGroup"], "modp-2048");
    assert!(body.get("_id").is_none());
}

#[tokio::test]
async fn update_peer_sends_body_and_parses_response() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"updatedPeer":{"_id":"peer1","name":"AWS2"},"reconstructedTunnels":3}"#,
        )
    })
    .await;
    let mut client = authed_client(server.base_url.clone());
    let peer = Peer {
        name: Some("AWS2".to_string()),
        ..Peer::default()
    };
    let response = client.update_peer("peer1", &peer, None).await.unwrap();
    assert_eq!(response.updated_peer.name.as_deref(), Some("AWS2"));
    assert_eq!(response.reconstructed_tunnels, 3);

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/peers/peer1");
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "AWS2");
}

#[tokio::test]
async fn delete_peer_sends_peer_body_with_delete() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = authed_client(server.base_url.clone());
    let peer = Peer {
        id: Some("peer1".to_string()),
        name: Some("AWS".to_string()),
        ..Peer::default()
    };
    client
        .delete_peer("peer1", &peer, Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/peers/peer1?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    // The golden master declares a Peer request body on this
    // DELETE; the client sends it as declared.
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["_id"], "peer1");
    assert_eq!(body["name"], "AWS");
}
