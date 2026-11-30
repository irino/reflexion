//! Contract tests: the Phase 1b API client crate drives the
//! Phase 3 backend's auth slice end to end — register, verify,
//! login, an authenticated read — exactly as the Phase 2 frontend
//! will. This is the Phase 3 acceptance pattern in miniature.

use reflexion_api_client::{ApiError, Client, LoginRequest, RegisterRequest, VerifyAccountRequest};
use reflexion_backend::app::{build_router, AppState};
use reflexion_backend::config::Config;
use reflexion_backend::mail::LogMailer;
use reflexion_backend::store::Store;
use std::collections::HashMap;
use std::sync::Arc;

/// Starts the backend on an ephemeral port with an in-memory
/// store, captcha disabled and a log mailer; returns the base URL
/// and the mailer so tests can read the verification link.
async fn start() -> (String, Arc<LogMailer>, Arc<AppState>) {
    let env: HashMap<String, String> = [("CAPTCHA_ENFORCED".to_string(), "false".to_string())]
        .into_iter()
        .collect();
    let config = Config::from_sources(None, &env);
    let store = Store::connect("sqlite::memory:").await.unwrap();
    store.init_schema().await.unwrap();
    store.init_resource_schema().await.unwrap();
    store.init_device_schema().await.unwrap();
    let mailer = Arc::new(LogMailer::default());
    let state = Arc::new(AppState {
        config,
        store,
        mailer: mailer.clone(),
        channels: Arc::new(reflexion_backend::device_api::ChannelRegistry::default()),
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_state = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, build_router(server_state))
            .await
            .unwrap();
    });
    (format!("http://127.0.0.1:{port}"), mailer, state)
}

fn registration(email: &str) -> RegisterRequest {
    RegisterRequest {
        email: email.to_string(),
        password: "correct horse battery staple".to_string(),
        user_first_name: "Ada".to_string(),
        user_last_name: "Lovelace".to_string(),
        user_job_title: "Engineer".to_string(),
        user_phone_number: None,
        account_name: "Analytical Engines Ltd".to_string(),
        country: "GB".to_string(),
        company_size: "1-10".to_string(),
        service_type: "Network services".to_string(),
        num_sites: "3".to_string(),
        captcha: None,
    }
}

/// Extracts the `id` and `t` parameters from the verification link
/// in the first recorded mail.
fn verification_link_params(mailer: &LogMailer) -> (String, String) {
    let outbox = mailer.outbox();
    assert_eq!(outbox.len(), 1, "exactly one verification mail");
    let body = &outbox[0].body;
    let link = body
        .lines()
        .find(|line| line.contains("verify-account?"))
        .expect("mail carries the verification link");
    let query = link.split('?').nth(1).expect("link has a query");
    let mut id = String::new();
    let mut token = String::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').expect("query pair");
        match key {
            "id" => id = value.to_string(),
            "t" => token = value.to_string(),
            _ => {}
        }
    }
    (id, token)
}

#[tokio::test]
async fn register_verify_login_and_read_flow() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url);

    // Public config: captcha disabled in this test configuration.
    let public = client.public_config().await.unwrap();
    assert_eq!(public.captcha_enforced, Some(false));

    // Register, then login must fail while unverified (fork parity:
    // 401 "Account not verified, ...").
    client
        .register(&registration("ada@example.com"))
        .await
        .unwrap();
    let login = LoginRequest {
        username: "ada@example.com".to_string(),
        password: "correct horse battery staple".to_string(),
        captcha: None,
    };
    let err = client.login(&login).await.unwrap_err();
    assert!(
        matches!(err, ApiError::Http { status: 401, ref message } if message.contains("Account not verified")),
        "unexpected error: {err}"
    );

    // Verify through the mailed link, then login succeeds and the
    // client holds the Refresh-JWT token.
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    let response = client.login(&login).await.unwrap();
    assert_eq!(response.name, "Ada Lovelace");
    assert!(client.token().is_some(), "login stored the header token");

    // Authenticated read with the issued token.
    let http = reqwest::Client::new();
    let accounts: serde_json::Value = http
        .get(format!("{}/api/accounts", client.base_url()))
        .bearer_auth(client.token().unwrap())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(accounts[0]["name"], "Analytical Engines Ltd");
    assert_eq!(accounts[0]["country"], "GB");
}

#[tokio::test]
async fn duplicate_registration_and_wrong_password_are_rejected() {
    let (base_url, _mailer, _state) = start().await;
    let mut client = Client::new(base_url);
    client
        .register(&registration("bob@example.com"))
        .await
        .unwrap();
    let err = client
        .register(&registration("bob@example.com"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::Http { status: 400, .. }),
        "unexpected error: {err}"
    );

    let login = LoginRequest {
        username: "bob@example.com".to_string(),
        password: "wrong password".to_string(),
        captcha: None,
    };
    let err = client.login(&login).await.unwrap_err();
    assert!(
        matches!(err, ApiError::Http { status: 401, .. }),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn accounts_require_authentication() {
    let (base_url, _mailer, _state) = start().await;
    let http = reqwest::Client::new();
    let status = http
        .get(format!("{base_url}/api/accounts"))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn organization_members_tokens_and_devices_flow() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("carol@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "carol@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let authed = |request: reqwest::RequestBuilder| request.bearer_auth(&jwt);

    // Devices fail with 500 while no default organization exists
    // (measured Node behaviour).
    let status = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::INTERNAL_SERVER_ERROR);

    // Create an organization: 201, a rotated Refresh-JWT and the
    // organization document.
    let response = authed(http.post(format!("{base_url}/api/organizations")))
        .json(&serde_json::json!({ "name": "Branch Offices", "group": "default" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    assert!(response.headers().contains_key("refresh-jwt"));
    let org: serde_json::Value = response.json().await.unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();
    assert_eq!(org["name"], "Branch Offices");
    assert_eq!(org["group"], "default");

    // It is listed, summarized, and the creator is a member.
    let orgs: serde_json::Value = authed(http.get(format!("{base_url}/api/organizations")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(orgs.as_array().unwrap().len(), 1);
    let summary: serde_json::Value =
        authed(http.get(format!("{base_url}/api/organizations/summary")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(summary["devices"]["total"], 0);
    let members: serde_json::Value = authed(http.get(format!("{base_url}/api/members")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(members.as_array().unwrap().len(), 1);
    assert_eq!(members[0]["user_email"], "carol@example.com");
    assert_eq!(members[0]["organization_name"], "Branch Offices");

    // Registration tokens are server-generated.
    let created: serde_json::Value = authed(http.post(format!("{base_url}/api/tokens")))
        .json(&serde_json::json!({ "name": "site-a", "org": org_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!created["token"].as_str().unwrap().is_empty());
    let token_id = created["_id"].as_str().unwrap().to_string();
    let tokens: serde_json::Value = authed(http.get(format!("{base_url}/api/tokens")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tokens.as_array().unwrap().len(), 1);

    // With a default organization the device list answers (empty).
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices, serde_json::json!([]));

    // Selection also answers 201 with a rotated token.
    let response = authed(http.post(format!("{base_url}/api/organizations/select")))
        .json(&serde_json::json!({ "org": org_id }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    assert!(response.headers().contains_key("refresh-jwt"));

    // Account selection answers 201 with a rotated token too.
    let accounts: serde_json::Value = authed(http.get(format!("{base_url}/api/accounts")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let account_id = accounts[0]["_id"].as_str().unwrap().to_string();
    let response = authed(http.post(format!("{base_url}/api/accounts/select")))
        .json(&serde_json::json!({ "account": account_id }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    assert!(response.headers().contains_key("refresh-jwt"));

    // Deletes work; after the organization is gone the device list
    // is back to the no-default-organization 500.
    let status = authed(http.delete(format!("{base_url}/api/tokens/{token_id}")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let status = authed(http.delete(format!("{base_url}/api/organizations/{org_id}")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let status = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn device_lifecycle_and_summary_counts() {
    let (base_url, mailer, state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("dave@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "dave@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let org: serde_json::Value = http
        .post(format!("{base_url}/api/organizations"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "name": "Sites", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();

    // Seed a device the way the agent channel will (Phase 4):
    // directly through the store.
    let device_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_device(&reflexion_backend::store::DeviceRecord {
            id: device_id.clone(),
            org_id: org_id.clone(),
            name: "edge-1".to_string(),
            payload: serde_json::json!({
                "name": "edge-1",
                "hostname": "edge-1",
                "isApproved": false,
                "isConnected": false,
            }),
        })
        .await
        .unwrap();

    let devices: serde_json::Value = http
        .get(format!("{base_url}/api/devices"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices.as_array().unwrap().len(), 1);
    assert_eq!(devices[0]["name"], "edge-1");
    assert_eq!(devices[0]["isApproved"], false);

    // Approve it through the frontend's call shape.
    let approved: serde_json::Value = http
        .put(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "isApproved": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(approved["isApproved"], true);

    // The summary counts it.
    let summary: serde_json::Value = http
        .get(format!("{base_url}/api/organizations/summary"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(summary["devices"]["total"], 1);
    assert_eq!(summary["devices"]["approved"], 1);

    // Apply answers with the document; delete removes it.
    let applied: serde_json::Value = http
        .post(format!("{base_url}/api/devices/{device_id}/apply"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(applied["_id"], device_id);
    let status = http
        .delete(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let status = http
        .get(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn registration_tokens_are_jwts_and_connect_registers_a_device() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("erin@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "erin@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let org: serde_json::Value = http
        .post(format!("{base_url}/api/organizations"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "name": "Fleet", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();
    let created: serde_json::Value = http
        .post(format!("{base_url}/api/tokens"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "name": "fleet", "org": org_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let registration_token = created["token"].as_str().unwrap().to_string();
    assert_eq!(
        registration_token.split('.').count(),
        3,
        "registration tokens are JWTs"
    );

    // A bad token is a 401.
    let status = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": "not-a-token",
            "agent_version": "6.5.1",
            "machine_id": "m-1",
            "machine_name": "edge-x",
            "interfaces": "[{\"devId\":\"0000:00:00.0\"}]",
        }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);

    // No interfaces is the fork's 500.
    let status = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": registration_token,
            "agent_version": "6.5.1",
            "machine_id": "m-1",
            "machine_name": "edge-x",
            "interfaces": "[]",
        }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::INTERNAL_SERVER_ERROR);

    // The happy path issues a device token and creates an
    // unapproved device.
    let connected: serde_json::Value = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": registration_token,
            "agent_version": "6.5.1",
            "machine_id": "m-1",
            "machine_name": "edge-x",
            "interfaces": "[{\"devId\":\"0000:00:00.0\"}]",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        connected["deviceToken"]
            .as_str()
            .unwrap()
            .split('.')
            .count(),
        3
    );
    let devices: serde_json::Value = http
        .get(format!("{base_url}/api/devices"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices.as_array().unwrap().len(), 1);
    assert_eq!(devices[0]["name"], "edge-x");
    assert_eq!(devices[0]["isApproved"], false);
    assert_eq!(devices[0]["machineId"], "m-1");

    // The version window (agentApiVersion 6.0.0): major 5 or 6
    // passes the gate, 0.1.0 is too low (403), 7.0.0 too high
    // (400), and a missing version is invalid (400). The gate
    // runs before token verification, so these use a fresh
    // machine id and the valid token but fail at the gate.
    for (version, want) in [
        ("0.1.0", reqwest::StatusCode::FORBIDDEN),
        ("7.0.0", reqwest::StatusCode::BAD_REQUEST),
    ] {
        let status = http
            .post(format!("{base_url}/api/connect/register"))
            .json(&serde_json::json!({
                "token": registration_token,
                "agent_version": version,
                "machine_id": "m-2",
                "machine_name": "edge-y",
                "interfaces": "[{\"devId\":\"0000:00:00.0\"}]",
            }))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, want, "agent_version {version}");
    }
    let status = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": registration_token,
            "machine_id": "m-2",
            "machine_name": "edge-y",
            "interfaces": "[{\"devId\":\"0000:00:00.0\"}]",
        }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);
}
