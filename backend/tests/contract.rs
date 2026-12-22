// SPDX-License-Identifier: Apache-2.0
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
/// Connects the store for a test: in-memory SQLite by
/// default, or a throwaway PostgreSQL database when
/// REFLEXION_TEST_DATABASE_URL points at a PG server (its
/// path names a maintenance database, e.g.
/// postgres://postgres@127.0.0.1:5432/postgres). Each
/// caller gets its own database, so parallel tests stay
/// isolated exactly like separate in-memory SQLite stores.
async fn test_store() -> Store {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let base = std::env::var("REFLEXION_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite::memory:".to_string());
    if !(base.starts_with("postgres://") || base.starts_with("postgresql://")) {
        return Store::connect(&base).await.unwrap();
    }
    let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
    let name = format!("reflexion_test_{}_{seq}", std::process::id());
    let admin = sqlx::PgPool::connect(&base).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE \"{name}\""))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
    let root = base.split('?').next().unwrap();
    let root = root.rsplit_once('/').map(|(head, _)| head).unwrap();
    Store::connect(&format!("{root}/{name}")).await.unwrap()
}

async fn start() -> (String, Arc<LogMailer>, Arc<AppState>) {
    let env: HashMap<String, String> = [("CAPTCHA_ENFORCED".to_string(), "false".to_string())]
        .into_iter()
        .collect();
    let config = Config::from_sources(None, &env);
    let store = test_store().await;
    store.init_schema().await.unwrap();
    store.init_resource_schema().await.unwrap();
    store.init_device_schema().await.unwrap();
    store.init_doc_schema().await.unwrap();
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

    // Devices read fine while no default organization exists:
    // the fork's devicesGET resolves the caller's memberships
    // (orgIdRequired=false), so a user without memberships
    // gets an empty list. (An earlier revision of this test
    // asserted a 500 here; the fork source does not produce
    // one for UI tokens.)
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices, serde_json::json!([]));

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

    // Deletes work; after the organization is gone the device
    // list is empty again (no memberships left to read over).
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
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices, serde_json::json!([]));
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

    // F7: running devices, tunnel classification and
    // monthly traffic come from the mirrored poll state
    // and stored statistics, not fixed zeros. Seed a
    // connected running peer, an up tunnel between the
    // two, and two statistics entries 30 s apart at a
    // summed 300 B/s (9000 bytes integrated).
    let peer_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_device(&reflexion_backend::store::DeviceRecord {
            id: peer_id.clone(),
            org_id: org_id.clone(),
            name: "edge-2".to_string(),
            payload: serde_json::json!({
                "name": "edge-2",
                "isApproved": true,
                "isConnected": true,
                "deviceStatus": { "state": "running" },
            }),
        })
        .await
        .unwrap();
    // edge-1 must also be connected for the tunnel to
    // classify as connected.
    let mut edge1 = state.store.get_device(&device_id).await.unwrap().unwrap();
    edge1.payload["isConnected"] = serde_json::json!(true);
    edge1.payload["deviceStatus"] = serde_json::json!({ "state": "running" });
    state.store.update_device(&edge1).await.unwrap();
    let tunnel_doc_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_doc(&reflexion_backend::store::DocRecord {
            collection: "tunnels".to_string(),
            id: tunnel_doc_id.clone(),
            org_id: org_id.clone(),
            account_id: String::new(),
            payload: serde_json::json!({
                "num": 1,
                "isActive": true,
                "isPending": false,
                "status": "up",
                "deviceA": device_id,
                "deviceB": peer_id,
            }),
        })
        .await
        .unwrap();
    state
        .store
        .insert_doc(&reflexion_backend::store::DocRecord {
            collection: "devicestats".to_string(),
            id: device_id.clone(),
            org_id: org_id.clone(),
            account_id: String::new(),
            payload: serde_json::json!({
                "entries": [
                    { "time": 1797145200, "stats": { "pci:0000:00:08:0": {
                        "rx_bps": 100.0, "tx_bps": 200.0, "rx_pps": 1.0, "tx_pps": 2.0 } },
                      "tunnels": {} },
                    { "time": 1797145230, "stats": { "pci:0000:00:08:0": {
                        "rx_bps": 100.0, "tx_bps": 200.0, "rx_pps": 1.0, "tx_pps": 2.0 } },
                      "tunnels": {} },
                ],
                "lastRaw": null,
            }),
        })
        .await
        .unwrap();
    let summary: serde_json::Value = http
        .get(format!("{base_url}/api/organizations/summary"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(summary["devices"]["total"], 2);
    assert_eq!(summary["devices"]["connected"], 2);
    assert_eq!(summary["devices"]["running"], 2);
    assert_eq!(summary["tunnels"]["total"], 1);
    assert_eq!(summary["tunnels"]["connected"], 1);
    assert_eq!(summary["tunnels"]["unknown"], 0);
    assert_eq!(summary["traffic"][0]["month"], 1796083200000i64);
    assert_eq!(summary["traffic"][0]["bytes"], 9000);
    assert_eq!(summary["traffic"][0]["deviceCount"], 1);

    // Remove the seeded tunnel so the apply below is
    // the plain device apply this test originally
    // exercised (a tunnel apply needs full endpoint
    // documents, covered by the syncgen tests).
    state
        .store
        .delete_doc("tunnels", &tunnel_doc_id)
        .await
        .unwrap();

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
    // unapproved device carrying the normalised real
    // inventory (F1: management defaults, WAN classification
    // from the gateway, auto metric).
    let connected: serde_json::Value = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": registration_token,
            "agent_version": "6.5.1",
            "machine_id": "m-1",
            "machine_name": "edge-x",
            "ip_list": "192.168.1.78",
            "interfaces": serde_json::json!([
                {"devId": "pci:0000:00:08.00", "name": "enp0s8",
                 "driver": "virtio_net", "MAC": "52:54:00:12:34:56",
                 "mtu": 1500, "link": "up", "IPv4": "192.168.1.78",
                 "IPv4Mask": "24", "gateway": "192.168.1.1",
                 "deviceType": "dpdk"},
                {"devId": "pci:0000:00:09.00", "name": "enp0s9",
                 "driver": "virtio_net", "MAC": "52:54:00:12:34:57",
                 "mtu": 1500, "link": "down", "deviceType": "dpdk"},
            ]).to_string(),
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
    let interfaces = devices[0]["interfaces"].as_array().unwrap();
    assert_eq!(interfaces.len(), 2);
    assert_eq!(interfaces[0]["name"], "enp0s8");
    assert_eq!(interfaces[0]["type"], "WAN");
    assert_eq!(interfaces[0]["isAssigned"], false);
    assert_eq!(interfaces[0]["metric"], 100);
    assert_eq!(interfaces[1]["type"], "LAN");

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

/// F10: device-token rotation requested while the device is
/// offline stays pending, leaks no token value, is
/// idempotent, and cannot be bypassed through the generic
/// device update.
#[tokio::test]
async fn device_token_rotation_offline_pending_and_auth() {
    let (base_url, mailer, state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("rotate@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "rotate@example.com".to_string(),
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
    let created: serde_json::Value = http
        .post(format!("{base_url}/api/tokens"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "name": "fleet", "org": org["_id"] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let connected: serde_json::Value = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": created["token"],
            "agent_version": "6.5.1",
            "machine_id": "m-rotate",
            "machine_name": "edge-rotate",
            "interfaces": "[{\"devId\":\"pci:0000:00:08.00\",\"name\":\"enp0s8\"}]",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let old_token = connected["deviceToken"].as_str().unwrap().to_string();
    let devices: serde_json::Value = http
        .get(format!("{base_url}/api/devices"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_id = devices[0]["_id"].as_str().unwrap().to_string();
    // Device documents no longer carry the credential.
    assert!(devices[0].get("deviceToken").is_none(), "{devices}");

    // Unauthenticated rotation is refused.
    let status = http
        .post(format!("{base_url}/api/devices/{device_id}/rotate-token"))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    // Unknown device is a 404, not a rotation.
    let status = http
        .post(format!("{base_url}/api/devices/nope/rotate-token"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);

    // Offline: 202 pending, and neither token value appears.
    let response = http
        .post(format!("{base_url}/api/devices/{device_id}/rotate-token"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::ACCEPTED);
    let body = response.text().await.unwrap();
    let outcome: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(outcome["status"], "pending");
    assert_eq!(outcome["connected"], false);
    let stored = state.store.get_device(&device_id).await.unwrap().unwrap();
    let pending_token = stored.payload["tokenRotation"]["pendingToken"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(pending_token, old_token);
    assert!(!body.contains(&old_token), "old token leaked: {body}");
    assert!(!body.contains(&pending_token), "new token leaked: {body}");
    // The current token is untouched while pending.
    assert_eq!(stored.payload["deviceToken"], old_token);

    // A repeat request reuses the same pending rotation.
    let again: serde_json::Value = http
        .post(format!("{base_url}/api/devices/{device_id}/rotate-token"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(again["rotationId"], outcome["rotationId"]);
    assert_eq!(again["status"], "pending");

    // The device document shows rotation metadata only.
    let device: serde_json::Value = http
        .get(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(device.get("deviceToken").is_none(), "{device}");
    assert_eq!(device["tokenRotation"]["status"], "pending");
    assert!(device["tokenRotation"].get("pendingToken").is_none());

    // The generic update cannot set credential fields (the
    // old undocumented PUT rotation is closed).
    http.put(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "deviceToken": "attacker-chosen" }))
        .send()
        .await
        .unwrap();
    let stored = state.store.get_device(&device_id).await.unwrap().unwrap();
    assert_eq!(stored.payload["deviceToken"], old_token);
    assert_eq!(
        stored.payload["tokenRotation"]["pendingToken"], pending_token,
        "pending rotation survives a generic update"
    );
}

#[tokio::test]
async fn remaining_resources_flow() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("frank@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "frank@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let authed = |request: reqwest::RequestBuilder| request.bearer_auth(&jwt);

    let org: serde_json::Value = authed(http.post(format!("{base_url}/api/organizations")))
        .json(&serde_json::json!({ "name": "Fleet", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();

    // Path labels: full CRUD round-trip.
    let created: serde_json::Value = authed(http.post(format!("{base_url}/api/pathlabels")))
        .json(&serde_json::json!({ "name": "voice", "color": "red" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let label_id = created["_id"].as_str().unwrap().to_string();
    assert_eq!(created["org"], org_id);
    let labels: serde_json::Value = authed(http.get(format!("{base_url}/api/pathlabels")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(labels.as_array().unwrap().len(), 1);
    let updated: serde_json::Value =
        authed(http.put(format!("{base_url}/api/pathlabels/{label_id}")))
            .json(&serde_json::json!({ "color": "blue" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(updated["color"], "blue");
    assert_eq!(updated["name"], "voice");
    let status = authed(http.delete(format!("{base_url}/api/pathlabels/{label_id}")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let labels: serde_json::Value = authed(http.get(format!("{base_url}/api/pathlabels")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(labels.as_array().unwrap().len(), 0);

    // Another account's scope is invisible: an unauthenticated
    // call is a 401.
    let status = http
        .get(format!("{base_url}/api/pathlabels"))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);

    // Policies: create, the /list view and /meta.
    let policy: serde_json::Value = authed(http.post(format!("{base_url}/api/firewallpolicies")))
        .json(&serde_json::json!({ "name": "allow-web" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let listed: serde_json::Value =
        authed(http.get(format!("{base_url}/api/firewallpolicies/list")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["_id"], policy["_id"]);
    let status = authed(http.get(format!("{base_url}/api/firewallpolicies/meta")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);

    // Notification settings: singleton round-trip and the
    // emails field.
    authed(http.put(format!("{base_url}/api/notificationsConf")))
        .json(&serde_json::json!({ "notifyOnDeviceStatusChange": true }))
        .send()
        .await
        .unwrap();
    let conf: serde_json::Value = authed(http.get(format!("{base_url}/api/notificationsConf")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(conf["notifyOnDeviceStatusChange"], true);
    authed(http.put(format!("{base_url}/api/notificationsConf/emails")))
        .json(&serde_json::json!({ "enabled": true, "to": ["ops@example.com"] }))
        .send()
        .await
        .unwrap();
    let emails: serde_json::Value =
        authed(http.get(format!("{base_url}/api/notificationsConf/emails")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(emails["enabled"], true);

    // Access tokens carry a server-generated value.
    let access: serde_json::Value = authed(http.post(format!("{base_url}/api/accesstokens")))
        .json(&serde_json::json!({ "name": "ci" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(access["token"].as_str().unwrap().len(), 48);

    // QoS traffic map singleton.
    authed(http.put(format!("{base_url}/api/qosTrafficMap")))
        .json(&serde_json::json!({ "map": { "voice": 5 } }))
        .send()
        .await
        .unwrap();
    let map: serde_json::Value = authed(http.get(format!("{base_url}/api/qosTrafficMap")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(map["map"]["voice"], 5);

    // VRRP: create, then the status view reports the group.
    let vrrp: serde_json::Value = authed(http.post(format!("{base_url}/api/vrrp")))
        .json(&serde_json::json!({ "name": "gw", "virtualIp": "10.0.0.1" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let vrrp_status: serde_json::Value = authed(http.get(format!("{base_url}/api/vrrp/status")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(vrrp_status.as_array().unwrap().len(), 1);
    assert_eq!(vrrp_status[0]["_id"], vrrp["_id"]);
    assert_eq!(vrrp_status[0]["name"], "gw");
    assert_eq!(vrrp_status[0]["virtualIp"], "10.0.0.1");
    assert_eq!(vrrp_status[0]["devices"], serde_json::json!([]));

    // Members: the creator's membership answers GET {id} and
    // resetMfa.
    let members: serde_json::Value = authed(http.get(format!("{base_url}/api/members")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let member_id = members[0]["_id"].as_str().unwrap().to_string();
    let member: serde_json::Value = authed(http.get(format!("{base_url}/api/members/{member_id}")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(member["_id"], member_id);
    let status = authed(http.get(format!("{base_url}/api/members/{member_id}/resetMfa")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);

    // Accounts: GET {id} and the subscription status.
    let accounts: serde_json::Value = authed(http.get(format!("{base_url}/api/accounts")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let account_id = accounts[0]["_id"].as_str().unwrap().to_string();
    let subscription: serde_json::Value = authed(http.get(format!(
        "{base_url}/api/accounts/{account_id}/subscription-status"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(subscription["isSubscriptionValid"], true);

    // A device, registered through the connect flow, for the
    // job and sub-resource checks.
    let reg_token: serde_json::Value = authed(http.post(format!("{base_url}/api/tokens")))
        .json(&serde_json::json!({ "name": "fleet", "org": org_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    http.post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": reg_token["token"],
            "agent_version": "6.5.1",
            "machine_id": "m-9",
            "machine_name": "edge-9",
            "interfaces": "[{\"devId\":\"pci:0000:00:00.00\"},{\"devId\":\"pci:0000:00:01.00\"}]",
        }))
        .send()
        .await
        .unwrap();
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_id = devices[0]["_id"].as_str().unwrap().to_string();

    // Jobs start empty; an offline apply records a pending
    // job; the bulk apply answers the fork's shape.
    let jobs: serde_json::Value = authed(http.get(format!("{base_url}/api/jobs")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(jobs.as_array().unwrap().len(), 0);
    let status = authed(http.post(format!("{base_url}/api/devices/{device_id}/apply")))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let jobs: serde_json::Value = authed(http.get(format!("{base_url}/api/jobs")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(jobs.as_array().unwrap().len(), 1);
    assert_eq!(jobs[0]["status"], "pending");
    let bulk: serde_json::Value = authed(http.post(format!("{base_url}/api/devices/apply")))
        .json(&serde_json::json!({
            "method": "sync",
            "devices": { "ids": [device_id] },
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bulk["status"], "completed");
    assert_eq!(bulk["ids"].as_array().unwrap().len(), 1);
    let status = authed(http.post(format!("{base_url}/api/devices/apply")))
        .json(&serde_json::json!({ "method": "bogus", "devices": { "ids": [] } }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::INTERNAL_SERVER_ERROR);

    // Static routes live on the device document.
    authed(http.post(format!("{base_url}/api/devices/{device_id}/staticroutes")))
        .json(&serde_json::json!({ "destination": "10.1.0.0/24", "gateway": "10.0.0.254" }))
        .send()
        .await
        .unwrap();
    let routes: serde_json::Value =
        authed(http.get(format!("{base_url}/api/devices/{device_id}/staticroutes")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(routes.as_array().unwrap().len(), 1);
    let route_id = routes[0]["id"].as_str().unwrap().to_string();
    authed(http.delete(format!(
        "{base_url}/api/devices/{device_id}/staticroutes/{route_id}"
    )))
    .send()
    .await
    .unwrap();
    let routes: serde_json::Value =
        authed(http.get(format!("{base_url}/api/devices/{device_id}/staticroutes")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(routes.as_array().unwrap().len(), 0);

    // Aggregate statistics and the offline status document.
    let stats: serde_json::Value = authed(http.get(format!("{base_url}/api/devices/statistics")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats["total"], 1);
    assert_eq!(stats["connected"], 0);
    let device_status: serde_json::Value =
        authed(http.get(format!("{base_url}/api/devices/{device_id}/status")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(device_status["isConnected"], false);
    assert_eq!(device_status["state"], "disconnected");

    // Tunnels list and the latest versions answer.
    let tunnels: serde_json::Value = authed(http.get(format!("{base_url}/api/tunnels")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tunnels.as_array().unwrap().len(), 0);
    let versions: serde_json::Value =
        authed(http.get(format!("{base_url}/api/devices/latestVersions")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(versions["agent"], "6.5.1");
}

#[tokio::test]
async fn core_resource_completion_flow() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("heidi@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "heidi@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let authed = |request: reqwest::RequestBuilder| request.bearer_auth(&jwt);

    let org: serde_json::Value = authed(http.post(format!("{base_url}/api/organizations")))
        .json(&serde_json::json!({ "name": "Ops", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();

    // Organization update renames and merges fields.
    let updated: serde_json::Value =
        authed(http.put(format!("{base_url}/api/organizations/{org_id}")))
            .json(&serde_json::json!({ "name": "Operations", "description": "field ops" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(updated["name"], "Operations");
    assert_eq!(updated["description"], "field ops");

    // Member invite creates an invited membership for an
    // unknown address and links an existing user.
    let invited: serde_json::Value = authed(http.post(format!("{base_url}/api/members")))
        .json(&serde_json::json!({ "username": "ivan@example.com", "role": "user" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(invited["user_email"], "ivan@example.com");
    let members: serde_json::Value = authed(http.get(format!("{base_url}/api/members")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(members.as_array().unwrap().len(), 2);

    // Registration token: GET {id} answers the document.
    let reg: serde_json::Value = authed(http.post(format!("{base_url}/api/tokens")))
        .json(&serde_json::json!({ "name": "fleet", "org": org_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token_id = reg["_id"].as_str().unwrap().to_string();
    let fetched: serde_json::Value = authed(http.get(format!("{base_url}/api/tokens/{token_id}")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fetched["token"], reg["token"]);

    // Bulk device delete removes the addressed devices.
    http.post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": reg["token"],
            "agent_version": "6.5.1",
            "machine_id": "m-11",
            "machine_name": "edge-11",
            "interfaces": "[{\"devId\":\"pci:0000:00:00.00\"},{\"devId\":\"pci:0000:00:01.00\"}]",
        }))
        .send()
        .await
        .unwrap();
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_id = devices[0]["_id"].as_str().unwrap().to_string();
    let status = authed(http.delete(format!("{base_url}/api/devices")))
        .json(&serde_json::json!({ "ids": [device_id] }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn cors_matches_the_fork_whitelist_behaviour() {
    let (base_url, _mailer, _state) = start().await;
    let http = reqwest::Client::new();

    // A preflight from a whitelisted origin (the fork's
    // default list) is answered with the reflected origin,
    // the requested headers and the exposed response headers
    // the login flow depends on (Refresh-JWT).
    let response = http
        .request(
            reqwest::Method::OPTIONS,
            format!("{base_url}/api/users/login"),
        )
        .header("Origin", "https://localhost:3443")
        .header("Access-Control-Request-Method", "POST")
        .header(
            "Access-Control-Request-Headers",
            "content-type,authorization",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);
    assert_eq!(
        response.headers()["access-control-allow-origin"],
        "https://localhost:3443"
    );
    assert!(response.headers()["access-control-allow-headers"]
        .to_str()
        .unwrap()
        .contains("authorization"));
    assert!(response.headers()["access-control-expose-headers"]
        .to_str()
        .unwrap()
        .contains("Refresh-JWT"));

    // A plain request from a whitelisted origin carries the
    // allow-origin and expose headers.
    let response = http
        .get(format!("{base_url}/api/version"))
        .header("Origin", "https://localhost:3443")
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.headers()["access-control-allow-origin"],
        "https://localhost:3443"
    );

    // An origin outside the whitelist gets no allow-origin,
    // on plain requests or preflights.
    let response = http
        .get(format!("{base_url}/api/version"))
        .header("Origin", "https://evil.example.com")
        .send()
        .await
        .unwrap();
    assert!(!response
        .headers()
        .contains_key("access-control-allow-origin"));

    // The fork's default also whitelists its vendor's hosted
    // management UI (manage.miwide.com); reflexion's default
    // drops it, so that origin is treated like any other
    // unlisted one.
    let response = http
        .get(format!("{base_url}/api/version"))
        .header("Origin", "https://manage.miwide.com:3443")
        .send()
        .await
        .unwrap();
    assert!(!response
        .headers()
        .contains_key("access-control-allow-origin"));
    let response = http
        .request(
            reqwest::Method::OPTIONS,
            format!("{base_url}/api/users/login"),
        )
        .header("Origin", "https://evil.example.com")
        .header("Access-Control-Request-Method", "POST")
        .send()
        .await
        .unwrap();
    assert!(!response
        .headers()
        .contains_key("access-control-allow-origin"));

    // Requests without an Origin are untouched.
    let response = http
        .get(format!("{base_url}/api/version"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert!(!response
        .headers()
        .contains_key("access-control-allow-origin"));
}

#[tokio::test]
async fn reads_without_a_selected_organization_return_empty_results() {
    // Fork parity (utils/membershipUtils): with no organization
    // selected, UI reads aggregate over the caller's
    // memberships — a user with none gets empty lists and zero
    // counters, not a 500. (The Phase 2 frontend lands on the
    // devices screen right after login.)
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("noorg@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    let login = LoginRequest {
        username: "noorg@example.com".to_string(),
        password: "correct horse battery staple".to_string(),
        captcha: None,
    };
    client.login(&login).await.unwrap();
    let http = reqwest::Client::new();
    let authed = |req: reqwest::RequestBuilder| req.bearer_auth(client.token().unwrap());

    for path in [
        "/api/devices",
        "/api/members",
        "/api/tunnels",
        "/api/pathlabels",
        "/api/devices/statistics",
    ] {
        let response = authed(http.get(format!("{base_url}{path}")))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::OK,
            "GET {path} without an organization"
        );
    }
    let devices: serde_json::Value = authed(http.get(format!("{base_url}/api/devices")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devices, serde_json::json!([]));
    let summary: serde_json::Value =
        authed(http.get(format!("{base_url}/api/organizations/summary")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(summary["devices"]["total"], 0);
}

/// The device runtime sub-resources against a device that
/// never connects: the fork's disconnected shapes, the
/// database-backed statistics, and the interface rules.
#[tokio::test]
async fn device_runtime_endpoints_offline() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("frank@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "frank@example.com".to_string(),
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
        .json(&serde_json::json!({ "name": "Runtime", "group": "default" }))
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
        .json(&serde_json::json!({ "name": "runtime", "org": org_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let registration_token = created["token"].as_str().unwrap().to_string();
    let connected: serde_json::Value = http
        .post(format!("{base_url}/api/connect/register"))
        .json(&serde_json::json!({
            "token": registration_token,
            "agent_version": "6.5.1",
            "machine_id": "m-runtime",
            "machine_name": "edge-runtime",
            "interfaces": "[{\"devId\":\"pci:0000:00:08.00\"},{\"devId\":\"pci:0000:00:09.00\",\"deviceType\":\"lte\"}]",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_token = connected["deviceToken"].as_str().unwrap().to_string();
    let devices: serde_json::Value = http
        .get(format!("{base_url}/api/devices"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_id = devices[0]["_id"].as_str().unwrap().to_string();
    let get = |path: &str| {
        http.get(format!("{base_url}{path}"))
            .bearer_auth(&jwt)
            .send()
    };

    // The proxied reads answer the disconnected envelope.
    for (path, key) in [
        (format!("/api/devices/{device_id}/routes"), "osRoutes"),
        (format!("/api/devices/{device_id}/logs"), "logs"),
        (format!("/api/devices/{device_id}/traces"), "traces"),
    ] {
        let body: serde_json::Value = get(&path).await.unwrap().json().await.unwrap();
        assert_eq!(body["deviceStatus"], "disconnected", "{path}");
        assert_eq!(body["error"], serde_json::Value::Null, "{path}");
        assert_eq!(body[key], serde_json::json!([]), "{path}");
    }

    // The database-backed statistics start empty.
    for path in [
        format!("/api/devices/{device_id}/statistics"),
        format!("/api/devices/{device_id}/tunnelstats"),
    ] {
        let body: serde_json::Value = get(&path).await.unwrap().json().await.unwrap();
        assert_eq!(body, serde_json::json!([]), "{path}");
    }

    // BGP status serves the (empty) cache by default and
    // refuses a live read from a disconnected device.
    let bgp: serde_json::Value = get(&format!("/api/devices/{device_id}/bgp/status"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bgp["deviceStatus"], "unknown");
    assert_eq!(bgp["status"], serde_json::Value::Null);
    let status = get(&format!(
        "/api/devices/{device_id}/bgp/status?getEdgeData=true"
    ))
    .await
    .unwrap()
    .status();
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);

    // Recovery info comes from stored data.
    let recovery: serde_json::Value = get(&format!("/api/devices/{device_id}/recoveryInfo"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(recovery["deviceToken"], device_token);
    assert!(!recovery["server"].as_str().unwrap().is_empty());

    // Interface status: unknown interface 404s, a non-LTE /
    // WiFi interface is the fork's 500, and an LTE interface
    // answers its cache / disconnected default.
    let status = get(&format!("/api/devices/{device_id}/interfaces/nope/status"))
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
    let plain: serde_json::Value = get(&format!(
        "/api/devices/{device_id}/interfaces/pci:0000:00:08.00/status"
    ))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(
        plain["error"],
        "Status request is supported for WiFi or LTE interfaces"
    );
    let lte: serde_json::Value = get(&format!(
        "/api/devices/{device_id}/interfaces/pci:0000:00:09.00/status?getEdgeData=true"
    ))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(lte["deviceStatus"], "disconnected");
    assert_eq!(lte["status"]["connectivity"], false);

    // Interface actions: validation failures are 500s, an
    // LTE pin change on a disconnected device answers the
    // disconnected envelope.
    let action = |interface: &str, body: serde_json::Value| {
        http.post(format!(
            "{base_url}/api/devices/{device_id}/interfaces/{interface}/action"
        ))
        .bearer_auth(&jwt)
        .json(&body)
        .send()
    };
    let status = action("nope", serde_json::json!({ "op": "reset" }))
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
    let refused: serde_json::Value =
        action("pci:0000:00:08.00", serde_json::json!({ "op": "reset" }))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(
        refused["error"],
        "You can't perform requested operation for this interface"
    );
    let pin: serde_json::Value = action(
        "pci:0000:00:09.00",
        serde_json::json!({ "op": "pin", "params": {} }),
    )
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(pin["deviceStatus"], "disconnected");

    // An LTE reset is queued, not dispatched: the caller is
    // answered with the plain connected envelope (BE-04 (f))
    // and the job record waits, task and all, for the
    // device's next connection.
    let reset_response = action(
        "pci:0000:00:09.00",
        serde_json::json!({ "op": "reset", "params": {} }),
    )
    .await
    .unwrap();
    assert_eq!(reset_response.status(), reqwest::StatusCode::OK);
    let reset: serde_json::Value = reset_response.json().await.unwrap();
    assert_eq!(reset["deviceStatus"], "connected");
    assert_eq!(reset["error"], serde_json::Value::Null);
    let jobs: serde_json::Value = get("/api/jobs").await.unwrap().json().await.unwrap();
    let job = jobs
        .as_array()
        .unwrap()
        .iter()
        .find(|job| job["method"] == "reset-lte")
        .expect("the reset job was recorded");
    assert_eq!(job["title"], "Reset LTE modem");
    assert_eq!(job["status"], "pending");
    assert_eq!(job["task"]["entity"], "agent");
    assert_eq!(job["task"]["message"], "reset-lte");
    assert_eq!(job["task"]["params"]["dev_id"], "pci:0000:00:09.00");
}

/// The BE-04 parity closures: policy `/meta` install counts
/// (a), the polled application catalogue behind the app
/// store (b), the computed members options (c), the VRRP
/// status view fed by the statistics poll (d), and the
/// device-logs filter's installed-app resolution (e).
#[tokio::test]
async fn be04_parity_flow() {
    use reflexion_backend::store::{DeviceRecord, DocRecord};

    let (base_url, mailer, state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("frank@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    let pw: String = ["correct", "horse", "battery", "staple"].join(" ");
    client
        .login(&LoginRequest {
            username: "frank@example.com".to_string(),
            password: pw,
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let authed = |request: reqwest::RequestBuilder| request.bearer_auth(&jwt);

    let org: serde_json::Value = authed(http.post(format!("{base_url}/api/organizations")))
        .json(&serde_json::json!({ "name": "Fleet", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();
    let account_id = org["account"].as_str().unwrap().to_string();

    // (c) Members options are computed from the caller's
    // account and memberships, as {id, value} pairs.
    let options: serde_json::Value =
        authed(http.get(format!("{base_url}/api/members/options/account")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(
        options,
        serde_json::json!([{ "id": account_id, "value": "Analytical Engines Ltd" }])
    );
    let options: serde_json::Value =
        authed(http.get(format!("{base_url}/api/members/options/organization")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(
        options,
        serde_json::json!([{ "id": org_id, "value": "Fleet" }])
    );
    let options: serde_json::Value =
        authed(http.get(format!("{base_url}/api/members/options/group")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(
        options,
        serde_json::json!([{ "id": "default", "value": "default" }])
    );
    // An unsupported type reproduces the fork's degenerate
    // single entry (its option field stays empty).
    let options: serde_json::Value =
        authed(http.get(format!("{base_url}/api/members/options/roles")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(options, serde_json::json!([{ "id": "undefined" }]));

    // Policies for the /meta tallies.
    let ml: serde_json::Value = authed(http.post(format!("{base_url}/api/mlpolicies")))
        .json(&serde_json::json!({ "name": "ml-one", "description": "first" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ml_id = ml["_id"].as_str().unwrap().to_string();
    let fw: serde_json::Value = authed(http.post(format!("{base_url}/api/firewallpolicies")))
        .json(&serde_json::json!({
            "name": "fw-one", "description": "wall",
            "rules": [{ "name": "allow-web", "action": "allow" }],
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fw_id = fw["_id"].as_str().unwrap().to_string();
    let qos: serde_json::Value = authed(http.post(format!("{base_url}/api/qosPolicies")))
        .json(&serde_json::json!({ "name": "qos-one", "description": "voice" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let qos_id = qos["_id"].as_str().unwrap().to_string();

    // Devices carrying policy slots, seeded straight into
    // the store (the tallies read stored device documents).
    let seed_device = |id: String, payload: serde_json::Value| {
        let state = state.clone();
        let org_id = org_id.clone();
        async move {
            state
                .store
                .insert_device(&DeviceRecord {
                    name: format!("edge-{id}"),
                    id,
                    org_id,
                    payload,
                })
                .await
                .unwrap();
        }
    };
    seed_device(
        "111111111111111111111111".to_string(),
        serde_json::json!({
            "machineId": "m-be04-1",
            "interfaces": [{ "devId": "eth0" }],
            "policies": {
                "multilink": { "policy": ml_id, "status": "installed" },
                "firewall": { "policy": fw_id, "status": "installing" },
                "qos": { "policy": qos_id, "status": "installation failed" },
            },
        }),
    )
    .await;
    seed_device(
        "222222222222222222222222".to_string(),
        serde_json::json!({
            "machineId": "m-be04-2",
            "interfaces": [{ "devId": "eth0" }],
            "policies": {
                "multilink": { "policy": ml_id, "status": "job deleted" },
            },
        }),
    )
    .await;
    // A QoS reference through an interface only: the device
    // matches, but it carries no qos status, so nothing is
    // tallied for it.
    seed_device(
        "333333333333333333333333".to_string(),
        serde_json::json!({
            "machineId": "m-be04-3",
            "interfaces": [{ "devId": "eth0", "qosPolicy": qos_id }],
            "policies": {},
        }),
    )
    .await;
    // A QoS slot on a device with no interfaces is never
    // counted (the fork's pipeline unwinds interfaces).
    seed_device(
        "444444444444444444444444".to_string(),
        serde_json::json!({
            "machineId": "m-be04-4",
            "interfaces": [],
            "policies": {
                "qos": { "policy": qos_id, "status": "installed" },
            },
        }),
    )
    .await;

    // (a) The /meta views tally the referencing devices.
    let meta: serde_json::Value = authed(http.get(format!("{base_url}/api/mlpolicies/meta")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(meta.as_array().unwrap().len(), 1);
    assert_eq!(meta[0]["_id"], ml_id);
    assert_eq!(meta[0]["name"], "ml-one");
    assert_eq!(meta[0]["description"], "first");
    assert_eq!(
        meta[0]["installCount"],
        serde_json::json!({ "installed": 1, "pending": 0, "failed": 0, "deleted": 1 })
    );
    let meta: serde_json::Value = authed(http.get(format!("{base_url}/api/firewallpolicies/meta")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(meta[0]["installCount"]["pending"], 1);
    // The fork sends the firewall rules along (its schema
    // does not declare them).
    assert_eq!(meta[0]["rules"][0]["name"], "allow-web");
    let meta: serde_json::Value = authed(http.get(format!("{base_url}/api/qosPolicies/meta")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        meta[0]["installCount"],
        serde_json::json!({ "installed": 0, "pending": 0, "failed": 1, "deleted": 0 })
    );
    // The `org` parameter narrows the read; an organization
    // the caller cannot see is an error, as in the fork.
    let meta: serde_json::Value =
        authed(http.get(format!("{base_url}/api/mlpolicies/meta?org={org_id}")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(meta.as_array().unwrap().len(), 1);
    let status = authed(http.get(format!(
        "{base_url}/api/mlpolicies/meta?org=999999999999999999999999"
    )))
    .send()
    .await
    .unwrap()
    .status();
    assert_eq!(status, reqwest::StatusCode::INTERNAL_SERVER_ERROR);

    // (d) VRRP status: the group view with per-device
    // status objects from the statistics store.
    let vrrp: serde_json::Value = authed(http.post(format!("{base_url}/api/vrrp")))
        .json(&serde_json::json!({
            "name": "gw", "virtualIp": "10.0.0.1", "virtualRouterId": 51,
            "devices": [{ "device": "111111111111111111111111", "priority": 100 }],
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    state
        .store
        .insert_doc(&DocRecord {
            id: "111111111111111111111111".to_string(),
            collection: "devicestats".to_string(),
            org_id: org_id.clone(),
            account_id: String::new(),
            payload: serde_json::json!({
                "entries": [],
                "lastRaw": {
                    "time": 1234,
                    "vrrp": { "51": { "state": "Master", "adjusted_priority": 105 } },
                },
            }),
        })
        .await
        .unwrap();
    let status: serde_json::Value = authed(http.get(format!("{base_url}/api/vrrp/status")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let group = status
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["_id"] == vrrp["_id"])
        .expect("the group is reported");
    assert_eq!(group["name"], "gw");
    assert_eq!(group["virtualRouterId"], 51);
    assert_eq!(group["devices"][0]["_id"], "111111111111111111111111");
    assert_eq!(group["devices"][0]["priority"], 100);
    assert_eq!(group["devices"][0]["status"]["state"], "Master");
    assert_eq!(group["devices"][0]["status"]["adjusted_priority"], 105);
    assert_eq!(group["devices"][0]["status"]["time"], 1234);

    // (b) The catalogue is global: a document maintained
    // by the feed (seeded here) is listed for the caller,
    // and purchasing it works against the global entry.
    state
        .store
        .insert_doc(&DocRecord {
            id: "555555555555555555555555".to_string(),
            collection: "appstoreCatalog".to_string(),
            org_id: String::new(),
            account_id: String::new(),
            payload: serde_json::json!({
                "name": "Remote VPN",
                "description": "Remote access VPN",
                "identifier": "com.flexiwan.remotevpn",
                "versions": [{ "version": "1.2", "components": { "agent": {} } }],
                "creator": "flexiWAN",
                "repositoryTime": 100,
            }),
        })
        .await
        .unwrap();
    let catalogue: serde_json::Value = authed(http.get(format!("{base_url}/api/appstore")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(catalogue.as_array().unwrap().len(), 1);
    assert_eq!(catalogue[0]["identifier"], "com.flexiwan.remotevpn");

    // (e) The logs filter resolves a catalogue identifier
    // through the installed-app lookup: not installed is a
    // 404 before the (disconnected) device is contacted.
    let logs_status = authed(http.get(format!(
        "{base_url}/api/devices/111111111111111111111111/logs?filter=com.flexiwan.remotevpn"
    )))
    .send()
    .await
    .unwrap()
    .status();
    assert_eq!(logs_status, reqwest::StatusCode::NOT_FOUND);
    // A built-in filter passes straight through to the
    // disconnected envelope.
    let logs: serde_json::Value = authed(http.get(format!(
        "{base_url}/api/devices/111111111111111111111111/logs?filter=fwagent"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(logs["deviceStatus"], "disconnected");
    // Purchase installs the application in the
    // organization; the same filter now passes the lookup
    // and reaches the disconnected envelope.
    let purchased_response = authed(http.post(format!(
        "{base_url}/api/appstore/purchase/555555555555555555555555"
    )))
    .send()
    .await
    .unwrap();
    assert_eq!(purchased_response.status(), reqwest::StatusCode::CREATED);
    let logs: serde_json::Value = authed(http.get(format!(
        "{base_url}/api/devices/111111111111111111111111/logs?filter=com.flexiwan.remotevpn"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(logs["deviceStatus"], "disconnected");
    assert_eq!(logs["logs"], serde_json::json!([]));
}

/// Patch 50: `POST /api/members` adopts the fork's
/// invitation payload (the BE-03 undecided item). A
/// golden-shaped invitation creates the membership with
/// the mapped role and target; the legacy shape keeps
/// working; invalid invitation fields are rejected with
/// 400s, never silently defaulted.
#[tokio::test]
async fn member_invitation_fork_shape_and_legacy() {
    let (base_url, mailer, _state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("heidi@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "heidi@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let authed = |request: reqwest::RequestBuilder| request.bearer_auth(&jwt);

    let org: serde_json::Value = authed(http.post(format!("{base_url}/api/organizations")))
        .json(&serde_json::json!({ "name": "Ops", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();

    let post_member =
        |body: serde_json::Value| authed(http.post(format!("{base_url}/api/members"))).json(&body);

    // (a) Golden-shaped invitation for an unknown address:
    // the mapped role and the named organization land on
    // the membership, and the supplied profile is kept.
    let response = post_member(serde_json::json!({
        "email": "ivan@example.com",
        "userFirstName": "Ivan",
        "userLastName": "Petrov",
        "userJobTitle": "Operator",
        "userPermissionTo": "organization",
        "userEntity": org_id,
        "userRole": "manager",
    }))
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let invited: serde_json::Value = response.json().await.unwrap();
    assert_eq!(invited["role"], "manager");
    assert_eq!(invited["organization__id"], org_id);
    assert_eq!(invited["organization_name"], "Ops");
    assert_eq!(invited["user_email"], "ivan@example.com");
    assert_eq!(invited["user_name"], "Ivan Petrov");
    let invited_id = invited["_id"].as_str().unwrap().to_string();

    let member: serde_json::Value =
        authed(http.get(format!("{base_url}/api/members/{invited_id}")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(member["role"], "manager");
    assert_eq!(member["to"], "organization");
    assert_eq!(member["firstName"], "Ivan");
    assert_eq!(member["invited"], true);

    // The member list renders the invited profile (the
    // fork's list shows the invited user's name/address).
    let members: serde_json::Value = authed(http.get(format!("{base_url}/api/members")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ivan = members
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["_id"] == invited_id)
        .expect("invited member is listed");
    assert_eq!(ivan["user_name"], "Ivan Petrov");
    assert_eq!(ivan["user_email"], "ivan@example.com");
    assert_eq!(ivan["role"], "manager");

    // (b) The same invitation again is a duplicate at the
    // same resource level (the fork's refusal).
    let response = post_member(serde_json::json!({
        "email": "ivan@example.com",
        "userPermissionTo": "organization",
        "userEntity": org_id,
        "userRole": "viewer",
    }))
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);

    // (c) A group-scoped invitation: the group name is the
    // entity, the membership lives on the default org.
    let response = post_member(serde_json::json!({
        "email": "leo@example.com",
        "userPermissionTo": "group",
        "userEntity": "field-ops",
        "userRole": "manager",
    }))
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let leo: serde_json::Value = response.json().await.unwrap();
    assert_eq!(leo["role"], "manager");
    assert_eq!(leo["group"], "field-ops");
    let leo_id = leo["_id"].as_str().unwrap().to_string();
    let member: serde_json::Value = authed(http.get(format!("{base_url}/api/members/{leo_id}")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(member["to"], "group");
    assert_eq!(member["group"], "field-ops");

    // (d) An existing user is linked (not invited), with
    // the mapped role; their registered profile names
    // them in the list.
    let mut other = Client::new(base_url.clone());
    other
        .register(&registration("kate@example.com"))
        .await
        .unwrap();
    let response = post_member(serde_json::json!({
        "email": "kate@example.com",
        "userPermissionTo": "organization",
        "userEntity": org_id,
        "userRole": "viewer",
    }))
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let kate: serde_json::Value = response.json().await.unwrap();
    assert_eq!(kate["role"], "viewer");
    assert_eq!(kate["user_name"], "Ada Lovelace");
    let kate_id = kate["_id"].as_str().unwrap().to_string();
    let member: serde_json::Value = authed(http.get(format!("{base_url}/api/members/{kate_id}")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(member["invited"], false);

    // (e) The legacy shape still works: address alias and
    // the free-form role, with the legacy defaults.
    let response = post_member(serde_json::json!({ "user_email": "judy@example.com" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let judy: serde_json::Value = response.json().await.unwrap();
    assert_eq!(judy["role"], "user");
    assert_eq!(judy["group"], "default");
    assert_eq!(judy["user_email"], "judy@example.com");

    // (f) Invalid invitation fields are explicit 400s:
    // an unknown role, the owner-outside-account
    // combination, a partial invitation, and an
    // organization the caller does not own.
    for body in [
        serde_json::json!({
            "email": "x@example.com",
            "userPermissionTo": "organization",
            "userEntity": org_id,
            "userRole": "superuser",
        }),
        serde_json::json!({
            "email": "x@example.com",
            "userPermissionTo": "organization",
            "userEntity": org_id,
            "userRole": "owner",
        }),
        serde_json::json!({
            "email": "x@example.com",
            "userPermissionTo": "organization",
            "userRole": "viewer",
        }),
        serde_json::json!({
            "email": "x@example.com",
            "userPermissionTo": "organization",
            "userEntity": "65f0000000000000000000ff",
            "userRole": "viewer",
        }),
        serde_json::json!({
            "email": "heidi@example.com",
            "userPermissionTo": "account",
            "userEntity": "account",
            "userRole": "owner",
        }),
    ] {
        let response = post_member(body).send().await.unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "body must be rejected"
        );
    }
}

/// OP-09: an upgrade schedule carrying the reflexion
/// extension fields (`version` + `sha256`) queues the
/// original's `upgrade-device-sw` job with the checksum
/// pinned over the authenticated channel; a bare-date
/// schedule keeps the historical stored-document behaviour;
/// a half-specified instruction is refused.
#[tokio::test]
async fn upgrade_schedule_queues_self_upgrade_job() {
    let (base_url, mailer, state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("upg@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "upg@example.com".to_string(),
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
    let device_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_device(&reflexion_backend::store::DeviceRecord {
            id: device_id.clone(),
            org_id: org_id.clone(),
            name: "edge-upg".to_string(),
            payload: serde_json::json!({
                "name": "edge-upg",
                "machineId": "m-upg",
                "isApproved": true,
                "isConnected": false,
            }),
        })
        .await
        .unwrap();

    // Half an instruction (version without checksum): 400.
    let status = http
        .post(format!("{base_url}/api/devices/{device_id}/upgdSched"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "version": "0.2.0" }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);

    // The full instruction queues the job.
    let sha = "a".repeat(64);
    let status = http
        .post(format!("{base_url}/api/devices/{device_id}/upgdSched"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "date": "2026-12-20T03:00:00Z",
            "version": "0.2.0",
            "sha256": sha,
        }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::ACCEPTED);
    let jobs = state.store.list_docs("jobs", &org_id, "").await.unwrap();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0].payload;
    assert_eq!(job["status"], "pending");
    assert_eq!(job["device"], device_id);
    assert_eq!(job["task"]["entity"], "agent");
    assert_eq!(job["task"]["message"], "upgrade-device-sw");
    assert_eq!(job["task"]["params"]["version"], "0.2.0");
    assert_eq!(job["task"]["params"]["sha256"], sha);
    assert_eq!(
        job["task"]["params"]["scheduleTime"],
        "2026-12-20T03:00:00Z"
    );
    let device = state.store.get_device(&device_id).await.unwrap().unwrap();
    assert_eq!(device.payload["upgradeSchedule"]["jobQueued"], true);

    // A bare-date schedule stores the document and queues
    // nothing (the fork's historical shape).
    let status = http
        .post(format!("{base_url}/api/devices/{device_id}/upgdSched"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "date": "2026-12-21T03:00:00Z" }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::ACCEPTED);
    let jobs = state.store.list_docs("jobs", &org_id, "").await.unwrap();
    assert_eq!(jobs.len(), 1, "bare date must not queue a job");
}

/// F8: tunnel creation through the fork's apply shape —
/// `POST /api/devices/apply` with `method: "tunnels"` —
/// creates tunnel documents (peer and site-to-site) that
/// apply generation then turns into `add-tunnel` requests;
/// repeats dedupe instead of duplicating.
#[tokio::test]
async fn tunnel_creation_via_apply_method() {
    use reflexion_backend::store::DeviceRecord;
    let (base_url, mailer, state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("tunnels@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "tunnels@example.com".to_string(),
            password: "correct horse battery staple".to_string(),
            captcha: None,
        })
        .await
        .unwrap();
    let mut jwt = client.token().unwrap().to_string();
    let http = reqwest::Client::new();
    let org: serde_json::Value = http
        .post(format!("{base_url}/api/organizations"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "name": "Tunnels", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();
    let response = http
        .post(format!("{base_url}/api/organizations/select"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "org": org_id }))
        .send()
        .await
        .unwrap();
    if let Some(rotated) = response.headers().get("refresh-jwt") {
        jwt = rotated.to_str().unwrap().to_string();
    }

    let device = |id: &str, wan: &str, gateway: &str| DeviceRecord {
        id: id.to_string(),
        org_id: org_id.clone(),
        name: id.to_string(),
        payload: serde_json::json!({
            "name": id, "machineId": format!("machine-{id}"),
            "isApproved": true,
            "interfaces": [{
                "_id": format!("if-{id}"), "devId": "pci:0000:00:08.00",
                "name": "enp0s8", "type": "WAN", "isAssigned": true,
                "IPv4": wan, "IPv4Mask": "30", "gateway": gateway,
                "metric": 100, "useStun": false, "deviceType": "dpdk",
            }],
        }),
    };
    let dev_a = device("dev-a", "10.10.1.1", "10.10.1.2");
    state.store.insert_device(&dev_a).await.unwrap();
    state
        .store
        .insert_device(&device("dev-b", "10.10.2.2", "10.10.2.1"))
        .await
        .unwrap();

    let peer: serde_json::Value = http
        .post(format!("{base_url}/api/peers"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "name": "plain-peer", "remoteIP": "10.10.1.2",
            "ips": [], "urls": [],
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let peer_id = peer["_id"].as_str().unwrap().to_string();

    // Peer tunnel (VXLAN form via the encryption override).
    let created: serde_json::Value = http
        .post(format!("{base_url}/api/devices/apply"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "method": "tunnels",
            "devices": { "dev-a": true },
            "meta": {
                "tunnelType": "peer",
                "peers": [peer_id],
                "pathLabels": [],
                "encryptionMethod": "none",
                "advancedOptions": { "routing": "static", "mtu": 1450 },
            },
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created["status"], "completed", "{created}");
    assert_eq!(created["tunnels"].as_array().unwrap().len(), 1);

    // The stored tunnel generates an add-tunnel request.
    let generated = reflexion_backend::syncgen::generate(&state.store, &dev_a)
        .await
        .unwrap();
    let tunnel = generated
        .requests
        .iter()
        .find(|request| request["message"] == "add-tunnel")
        .expect("generated set carries add-tunnel");
    assert_eq!(tunnel["params"]["dst"], "10.10.1.2");
    assert_eq!(tunnel["params"]["encryption-mode"], "none");

    // Repeating the same creation dedupes.
    let again: serde_json::Value = http
        .post(format!("{base_url}/api/devices/apply"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "method": "tunnels",
            "devices": { "ids": ["dev-a"] },
            "meta": {
                "tunnelType": "peer", "peers": [peer_id],
                "encryptionMethod": "none",
                "advancedOptions": { "routing": "static" },
            },
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(again["tunnels"].as_array().unwrap().len(), 0, "{again}");

    // Site-to-site between the two devices.
    let site: serde_json::Value = http
        .post(format!("{base_url}/api/devices/apply"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "method": "tunnels",
            "devices": { "ids": ["dev-a", "dev-b"] },
            "meta": {
                "topology": "fullMesh", "pathLabels": [],
                "advancedOptions": { "routing": "static" },
            },
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(site["tunnels"].as_array().unwrap().len(), 1, "{site}");

    let tunnels: serde_json::Value = http
        .get(format!("{base_url}/api/tunnels"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tunnels.as_array().unwrap().len(), 2, "{tunnels}");

    // Site-to-site with one device is refused.
    let status = http
        .post(format!("{base_url}/api/devices/apply"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "method": "tunnels",
            "devices": { "ids": ["dev-a"] },
            "meta": { "topology": "fullMesh" },
        }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);
}

/// Finding F54: deleting a still-referenced path label
/// (or peer, link monitor, installed policy, application
/// identification, or tunnelled device) is refused with
/// 400 naming the usage, and succeeds once the
/// references are removed. A path label type change is
/// refused the same way while in use.
#[tokio::test]
async fn referenced_resources_cannot_be_deleted() {
    let (base_url, mailer, state) = start().await;
    let mut client = Client::new(base_url.clone());
    client
        .register(&registration("guard@example.com"))
        .await
        .unwrap();
    let (id, token) = verification_link_params(&mailer);
    client
        .verify_account(&VerifyAccountRequest { id, token })
        .await
        .unwrap();
    client
        .login(&LoginRequest {
            username: "guard@example.com".to_string(),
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
        .json(&serde_json::json!({ "name": "Guarded", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let org_id = org["_id"].as_str().unwrap().to_string();

    // Create one of each guarded resource. The ML policy
    // names the label by name in a rule link (the stored
    // form) and the application identification by
    // trafficId.
    async fn create(
        http: &reqwest::Client,
        base_url: &str,
        jwt: &str,
        path: &str,
        body: serde_json::Value,
    ) -> String {
        let created: serde_json::Value = http
            .post(format!("{base_url}{path}"))
            .bearer_auth(jwt)
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        created["_id"].as_str().unwrap().to_string()
    }
    let label_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/pathlabels",
        serde_json::json!({ "name": "voice", "type": "DIA" }),
    )
    .await;
    let peer_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/peers",
        serde_json::json!({ "name": "peer-1" }),
    )
    .await;
    let monitor_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/linkmonitors",
        serde_json::json!({ "name": "mon-1" }),
    )
    .await;
    let app_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/appidentifications",
        serde_json::json!({ "name": "voice-app" }),
    )
    .await;
    let ml_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/mlpolicies",
        serde_json::json!({
            "name": "ml-1",
            "rules": [{
                "classification": { "source": { "trafficId": app_id } },
                "action": { "links": [{ "pathlabels": ["voice"] }] },
            }],
        }),
    )
    .await;
    let fw_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/firewallpolicies",
        serde_json::json!({ "name": "fw-1" }),
    )
    .await;
    let qos_id = create(
        &http,
        &base_url,
        &jwt,
        "/api/qosPolicies",
        serde_json::json!({ "name": "qos-1" }),
    )
    .await;

    // Seed a device referencing the label (by id), the
    // monitor and the QoS policy on its interface, with
    // all three policies installed in their slots; a
    // second, unreferenced device for the bulk check;
    // and an active tunnel naming the peer, the label
    // and the first device.
    let device_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_device(&reflexion_backend::store::DeviceRecord {
            id: device_id.clone(),
            org_id: org_id.clone(),
            name: "edge-1".to_string(),
            payload: serde_json::json!({
                "name": "edge-1",
                "interfaces": [{
                    "devId": "wan0",
                    "pathlabels": [label_id],
                    "monitorInternet": monitor_id,
                    "qosPolicy": qos_id,
                }],
                "policies": {
                    "multilink": { "policy": ml_id, "status": "installed" },
                    "firewall": { "policy": fw_id, "status": "installed" },
                    "qos": { "policy": qos_id, "status": "installed" },
                },
            }),
        })
        .await
        .unwrap();
    let free_device_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_device(&reflexion_backend::store::DeviceRecord {
            id: free_device_id.clone(),
            org_id: org_id.clone(),
            name: "edge-2".to_string(),
            payload: serde_json::json!({ "name": "edge-2", "interfaces": [] }),
        })
        .await
        .unwrap();
    let account_id = state
        .store
        .get_user_by_username("guard@example.com")
        .await
        .unwrap()
        .unwrap()
        .account_id;
    let tunnel_id = reflexion_backend::auth::new_id();
    state
        .store
        .insert_doc(&reflexion_backend::store::DocRecord {
            id: tunnel_id.clone(),
            collection: "tunnels".to_string(),
            org_id: org_id.clone(),
            account_id,
            payload: serde_json::json!({
                "isActive": true,
                "peer": peer_id,
                "deviceA": device_id,
                "pathlabel": label_id,
            }),
        })
        .await
        .unwrap();

    // Every guarded delete is refused by name.
    for (path, message) in [
        (
            format!("/api/pathlabels/{label_id}"),
            "Path label is used by 1 devices, 1 tunnels, 1 policies",
        ),
        (format!("/api/peers/{peer_id}"), "Peer is used by 1 tunnels"),
        (
            format!("/api/linkmonitors/{monitor_id}"),
            "Link monitor is used by 1 devices",
        ),
        (
            format!("/api/mlpolicies/{ml_id}"),
            "Multilink policy is used by 1 devices",
        ),
        (
            format!("/api/firewallpolicies/{fw_id}"),
            "Firewall policy is used by 1 devices",
        ),
        (
            format!("/api/qosPolicies/{qos_id}"),
            "QoS policy is used by 1 devices",
        ),
        (
            format!("/api/appidentifications/{app_id}"),
            "Application identification is used by 1 policies",
        ),
        (
            format!("/api/devices/{device_id}"),
            "Device is used by 1 tunnels",
        ),
    ] {
        let response = http
            .delete(format!("{base_url}{path}"))
            .bearer_auth(&jwt)
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "{path}"
        );
        let body: serde_json::Value = response.json().await.unwrap();
        assert_eq!(body["error"], message, "{path}");
    }
    // The label still exists, its type cannot change
    // while in use, but an unrelated field still merges.
    let status = http
        .get(format!("{base_url}/api/pathlabels/{label_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);
    let response = http
        .put(format!("{base_url}/api/pathlabels/{label_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "type": "MPLS" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(
        body["error"],
        "Path label is used by 1 devices, 1 tunnels, 1 policies"
    );
    let status = http
        .put(format!("{base_url}/api/pathlabels/{label_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "color": "blue" }))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);

    // Bulk device delete validates first: the free
    // device listed before the guarded one survives the
    // refused bulk delete.
    let response = http
        .delete(format!("{base_url}/api/devices"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "ids": [free_device_id, device_id] }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    let status = http
        .get(format!("{base_url}/api/devices/{free_device_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);

    // Remove every reference: clear the device, empty
    // the ML rules, delete the tunnel.
    http.put(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "interfaces": [], "policies": {} }))
        .send()
        .await
        .unwrap();
    http.put(format!("{base_url}/api/mlpolicies/{ml_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "rules": [] }))
        .send()
        .await
        .unwrap();
    let status = http
        .delete(format!("{base_url}/api/tunnels/{tunnel_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::OK);

    // Now every delete succeeds with the contract's 200.
    for path in [
        format!("/api/pathlabels/{label_id}"),
        format!("/api/peers/{peer_id}"),
        format!("/api/linkmonitors/{monitor_id}"),
        format!("/api/mlpolicies/{ml_id}"),
        format!("/api/firewallpolicies/{fw_id}"),
        format!("/api/qosPolicies/{qos_id}"),
        format!("/api/appidentifications/{app_id}"),
        format!("/api/devices/{device_id}"),
    ] {
        let status = http
            .delete(format!("{base_url}{path}"))
            .bearer_auth(&jwt)
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, reqwest::StatusCode::OK, "{path}");
    }
    let labels: serde_json::Value = http
        .get(format!("{base_url}/api/pathlabels"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(labels.as_array().unwrap().len(), 0);
}
