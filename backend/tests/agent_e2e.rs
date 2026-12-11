// SPDX-License-Identifier: Apache-2.0
//! End-to-end: the real Phase 4 agent crate against the Rust
//! backend — register a user, create an organization and a
//! registration token, let the agent register a device, approve
//! it, watch it connect over the WebSocket channel, and push a
//! configuration apply through the channel.

use reflexion_agent::config::AgentConfig;
use reflexion_agent::sync::SyncEngine;
use reflexion_backend::app::{build_router, AppState};
use reflexion_backend::config::Config;
use reflexion_backend::mail::LogMailer;
use reflexion_backend::store::Store;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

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
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let env: HashMap<String, String> = [
        ("CAPTCHA_ENFORCED".to_string(), "false".to_string()),
        (
            "AGENT_BROKER_URL".to_string(),
            format!("ws://127.0.0.1:{port}"),
        ),
    ]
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
    let server_state = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, build_router(server_state))
            .await
            .unwrap();
    });
    (format!("http://127.0.0.1:{port}"), mailer, state)
}

/// Registers + verifies + logs in a user and creates an
/// organization; returns (JWT, org id).
async fn user_and_org(
    http: &reqwest::Client,
    base_url: &str,
    mailer: &LogMailer,
) -> (String, String) {
    http.post(format!("{base_url}/api/users/register"))
        .json(&serde_json::json!({
            "email": "frank@example.com",
            "password": "correct horse battery staple",
            "userFirstName": "Frank",
            "userLastName": "Furter",
            "userJobTitle": "Engineer",
            "accountName": "Fleet Co",
            "country": "DE",
            "companySize": "1-10",
            "serviceType": "Network services",
            // Legacy alias on purpose: the backend must keep
            // accepting `numSites` alongside the wire name
            // `numberSites`.
            "numSites": "2",
        }))
        .send()
        .await
        .unwrap();
    let outbox = mailer.outbox();
    let body = &outbox[0].body;
    let link = body
        .lines()
        .find(|line| line.contains("verify-account?"))
        .expect("verification mail");
    let query = link.split('?').nth(1).unwrap();
    let mut id = String::new();
    let mut token = String::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap();
        match key {
            "id" => id = value.to_string(),
            "t" => token = value.to_string(),
            _ => {}
        }
    }
    http.post(format!("{base_url}/api/users/verify-account"))
        .json(&serde_json::json!({ "id": id, "token": token }))
        .send()
        .await
        .unwrap();
    let login = http
        .post(format!("{base_url}/api/users/login"))
        .json(&serde_json::json!({
            "username": "frank@example.com",
            "password": "correct horse battery staple",
        }))
        .send()
        .await
        .unwrap();
    let jwt = login
        .headers()
        .get("refresh-jwt")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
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
    (jwt, org["_id"].as_str().unwrap().to_string())
}

async fn wait_for_device_flag(
    http: &reqwest::Client,
    base_url: &str,
    jwt: &str,
    device_id: &str,
    flag: &str,
    want: bool,
) {
    for _ in 0..50 {
        let device: serde_json::Value = http
            .get(format!("{base_url}/api/devices/{device_id}"))
            .bearer_auth(jwt)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if device[flag] == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("device flag {flag} did not become {want}");
}

#[tokio::test]
async fn agent_registers_connects_and_applies() {
    let (base_url, mailer, _state) = start().await;
    let http = reqwest::Client::new();
    let (jwt, org_id) = user_and_org(&http, &base_url, &mailer).await;

    // A registration token for the organization.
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

    // The agent registers.
    let state_dir = tempfile::tempdir().unwrap();
    let agent_config = AgentConfig {
        server: base_url.clone(),
        machine_name: "e2e-edge".to_string(),
        state_dir: state_dir.path().to_path_buf(),
        machine_id_override: None,
    };
    let identity = reflexion_agent::client::register(&agent_config, &registration_token)
        .await
        .expect("agent registration succeeds");
    assert_eq!(identity.device_token.split('.').count(), 3);
    assert!(identity.server.starts_with("ws://127.0.0.1:"));

    // The device shows up, unapproved, under the agent's
    // machine id.
    let machine_id = agent_config.machine_id().unwrap();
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
    assert_eq!(devices[0]["machineId"], machine_id);
    assert_eq!(devices[0]["isApproved"], false);
    let device_id = devices[0]["_id"].as_str().unwrap().to_string();

    // Before approval the channel refuses the agent.
    let engine = SyncEngine::new(state_dir.path()).unwrap();
    let refused = reflexion_agent::client::run(&agent_config, &identity, &engine, None, None).await;
    assert!(refused.is_err(), "unapproved devices cannot connect");

    // Approve, then the agent connects and stays connected.
    http.put(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "isApproved": true }))
        .send()
        .await
        .unwrap();
    let run_config = agent_config.clone();
    let run_identity = identity.clone();
    let run_engine = SyncEngine::new(state_dir.path()).unwrap();
    let agent_task = tokio::spawn(async move {
        reflexion_agent::client::run(&run_config, &run_identity, &run_engine, None, None).await
    });
    wait_for_device_flag(&http, &base_url, &jwt, &device_id, "isConnected", true).await;

    // Apply pushes a configuration over the channel; the agent
    // applies version 1 transactionally.
    let applied: serde_json::Value = http
        .post(format!("{base_url}/api/devices/{device_id}/apply"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(applied["configVersion"], 1);
    assert_eq!(engine.applier().current_version().unwrap(), Some(1));

    // The runtime reads proxy through the channel while the
    // device is connected, in the fork's envelope shapes.
    let logs: serde_json::Value = http
        .get(format!("{base_url}/api/devices/{device_id}/logs"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(logs["deviceStatus"], "connected");
    // AG-09: the agent collects the host journal for the
    // default ("all") filter, so the content is host-dependent;
    // the pinned shape is an array of log-line strings.
    let log_lines = logs["logs"].as_array().expect("logs is an array");
    assert!(log_lines.iter().all(|line| line.is_string()));
    let routes: serde_json::Value = http
        .get(format!("{base_url}/api/devices/{device_id}/routes"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(routes["deviceStatus"], "connected");
    // AG-09: the agent passes the host's `ip -json route`
    // entries through; the content is host-dependent, the
    // pinned shape is an array.
    assert!(routes["osRoutes"].is_array());
    // A statistics read polls once and stores the answer, so
    // it answers aggregated rows (not the raw entries).
    let statistics: serde_json::Value = http
        .get(format!("{base_url}/api/devices/{device_id}/statistics"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let rows = statistics.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["interface"], "All");
    assert_eq!(rows[0]["rx_bps"], 0.0);

    // Disconnect marks the device offline again.
    agent_task.abort();
    wait_for_device_flag(&http, &base_url, &jwt, &device_id, "isConnected", false).await;
}

/// A reset queued while the device is disconnected is
/// delivered when the agent connects (BE-04 (f): the fork's
/// broker-queued LTE reset).
#[tokio::test]
async fn queued_lte_reset_is_delivered_on_connect() {
    let (base_url, mailer, _state) = start().await;
    let http = reqwest::Client::new();
    let (jwt, org_id) = user_and_org(&http, &base_url, &mailer).await;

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

    let state_dir = tempfile::tempdir().unwrap();
    let agent_config = AgentConfig {
        server: base_url.clone(),
        machine_name: "e2e-lte".to_string(),
        state_dir: state_dir.path().to_path_buf(),
        machine_id_override: None,
    };
    let identity = reflexion_agent::client::register(&agent_config, &registration_token)
        .await
        .expect("agent registration succeeds");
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

    // Approve the device and give it an LTE interface.
    http.put(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({
            "isApproved": true,
            "interfaces": [{ "devId": "usb0", "deviceType": "lte", "name": "lte0" }],
        }))
        .send()
        .await
        .unwrap();

    // Queue the reset while the agent is not connected: the
    // caller is answered at once and the job waits, pending.
    let reset: serde_json::Value = http
        .post(format!(
            "{base_url}/api/devices/{device_id}/interfaces/usb0/action"
        ))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "op": "reset", "params": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reset["deviceStatus"], "connected");
    assert_eq!(reset["error"], serde_json::Value::Null);
    let jobs: serde_json::Value = http
        .get(format!("{base_url}/api/jobs"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let job = jobs
        .as_array()
        .unwrap()
        .iter()
        .find(|job| job["method"] == "reset-lte")
        .expect("the reset job was recorded");
    assert_eq!(job["status"], "pending");
    let job_id = job["_id"].as_str().unwrap().to_string();

    // The agent connects; the queued job is dispatched over
    // the channel. The agent has no LTE modem, so since
    // AG-09 it answers the reset with an honest error and
    // the record fails — delivery is what this test proves;
    // the old "completed" expectation pinned the agent's
    // fake-success stub.
    let run_config = agent_config.clone();
    let run_identity = identity.clone();
    let run_engine = SyncEngine::new(state_dir.path()).unwrap();
    let agent_task = tokio::spawn(async move {
        reflexion_agent::client::run(&run_config, &run_identity, &run_engine, None, None).await
    });
    wait_for_device_flag(&http, &base_url, &jwt, &device_id, "isConnected", true).await;
    let mut status = String::new();
    for _ in 0..50 {
        let jobs: serde_json::Value = http
            .get(format!("{base_url}/api/jobs"))
            .bearer_auth(&jwt)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(job) = jobs
            .as_array()
            .unwrap()
            .iter()
            .find(|job| job["_id"] == job_id)
        {
            status = job["status"].as_str().unwrap_or_default().to_string();
            if status == "completed" || status == "failed" {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(
        status, "failed",
        "the queued reset was delivered and honestly refused (no LTE modem)"
    );
    agent_task.abort();
}
