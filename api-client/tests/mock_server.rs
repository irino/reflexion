// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the core client behaviour (login,
//! token handling, error surfacing) against the shared mock
//! server in `tests/common`.

mod common;

use common::{json_response, start};
use reflexion_api_client::{ApiError, Client, LoginRequest, RegisterRequest, VerifyAccountRequest};

#[tokio::test]
async fn login_stores_refresh_jwt_header_token() {
    let server = start(|request| {
        assert_eq!(request.path, "/api/users/login");
        (
            200,
            vec![("Refresh-JWT".to_string(), "header.jwt.token".to_string())],
            r#"{"name":"Test User","status":"logged in"}"#.to_string(),
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    let response = client
        .login(&LoginRequest {
            username: "a@example.com".to_string(),
            password: "secret".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    assert_eq!(response.name, "Test User");
    assert_eq!(response.status, "logged in");
    assert_eq!(client.token(), Some("header.jwt.token"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["username"], "a@example.com");
    assert_eq!(sent["password"], "secret");
    assert!(sent.get("captcha").is_none());
}

#[tokio::test]
async fn login_without_token_header_is_missing_token() {
    let server = start(|_| json_response(200, r#"{"name":"U","status":"logged in"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    let error = client
        .login(&LoginRequest {
            username: "a@example.com".to_string(),
            password: "secret".to_string(),
            captcha: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error, ApiError::MissingToken);
}

#[tokio::test]
async fn list_devices_sends_bearer_and_parses() {
    let server = start(|request| {
        assert_eq!(request.path, "/api/devices");
        json_response(
            200,
            r#"[{"_id":"65f0000000000000000000aa","name":"edge-1","isApproved":true,"isConnected":false,"deviceToken":"ignored"}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("header.jwt.token");
    let devices = client.list_devices().await.unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, "65f0000000000000000000aa");
    assert_eq!(devices[0].name, "edge-1");
    assert_eq!(devices[0].is_approved, Some(true));
    assert_eq!(devices[0].is_connected, Some(false));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].header("authorization"),
        Some("Bearer header.jwt.token")
    );
}

#[tokio::test]
async fn unauthorized_surfaces_backend_error_message() {
    let server = start(|_| json_response(401, r#"{"error":"No auth token"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    let error = client.list_devices().await.unwrap_err();
    assert_eq!(
        error,
        ApiError::Http {
            status: 401,
            message: "No auth token".to_string(),
        }
    );
    assert!(error.is_auth_error());
    assert_eq!(error.to_string(), "HTTP 401: No auth token");
}

#[tokio::test]
async fn public_config_sends_api_key_header() {
    let server = start(|request| {
        assert_eq!(request.path, "/api/public/config");
        json_response(200, r#"{"captchaSiteKey":"0x4AAA","captchaEnforced":true}"#)
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_api_key("secret-api-key");
    let config = client.public_config().await.unwrap();
    assert_eq!(config.captcha_site_key.as_deref(), Some("0x4AAA"));
    assert_eq!(config.captcha_enforced, Some(true));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].header("apikey"), Some("secret-api-key"));
}

#[tokio::test]
async fn register_and_verify_tolerate_empty_bodies() {
    // Both endpoints answer 200 with an empty body, as the golden
    // master declares (register/verify have no response schema).
    let server = start(|_| json_response(200, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client
        .register(&RegisterRequest {
            email: "a@example.com".to_string(),
            password: "secret".to_string(),
            user_first_name: "A".to_string(),
            user_last_name: "B".to_string(),
            user_job_title: "Engineer".to_string(),
            user_phone_number: None,
            account_name: "Co".to_string(),
            country: "JP".to_string(),
            company_size: "1-10".to_string(),
            service_type: "Network services".to_string(),
            num_sites: "3".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    client
        .verify_account(&VerifyAccountRequest {
            id: "65f0000000000000000000cc".to_string(),
            token: "mail-token".to_string(),
        })
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/api/users/register");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["userFirstName"], "A");
    assert_eq!(sent["accountName"], "Co");
    assert_eq!(sent["numberSites"], "3");
    assert_eq!(requests[1].path, "/api/users/verify-account");
    let sent: serde_json::Value = serde_json::from_str(&requests[1].body).unwrap();
    assert_eq!(sent["id"], "65f0000000000000000000cc");
    assert_eq!(sent["token"], "mail-token");
}
