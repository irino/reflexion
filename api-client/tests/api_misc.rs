// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Version` and `Configuration`
//! endpoints against the shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::Client;

#[tokio::test]
async fn get_version_parses() {
    let server = start(|_| json_response(200, r#"{"version":"6.5.1"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let version = client.get_version().await.unwrap();
    assert_eq!(version.version, "6.5.1");

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/version");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_rest_servers_parses_url_list() {
    let server = start(|_| {
        json_response(
            200,
            r#"["https://manage.example.com","https://org.example.com"]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let servers = client.get_rest_servers().await.unwrap();
    assert_eq!(
        servers,
        vec![
            "https://manage.example.com".to_string(),
            "https://org.example.com".to_string(),
        ]
    );

    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/configuration/restServers");
}
