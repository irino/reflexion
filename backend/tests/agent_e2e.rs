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

/// F10 end to end: rotation while connected (delivery over
/// the live channel, agent persists + reconnects, old token
/// refused afterwards) and rotation while offline (pending
/// until the next connection, then delivered the same way).
#[tokio::test]
async fn device_token_rotation_connected_and_offline() {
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
        machine_name: "e2e-rotate".to_string(),
        state_dir: state_dir.path().to_path_buf(),
        machine_id_override: None,
    };
    let identity = reflexion_agent::client::register(&agent_config, &registration_token)
        .await
        .expect("agent registration succeeds");
    let old_token = identity.device_token.clone();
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
    assert!(
        devices[0].get("deviceToken").is_none(),
        "credential scrubbed"
    );
    http.put(format!("{base_url}/api/devices/{device_id}"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "isApproved": true }))
        .send()
        .await
        .unwrap();

    // The daemon loop in miniature: reconnect, reloading
    // the identity from disk after a rotation.
    fn spawn_agent(
        config: AgentConfig,
        mut identity: reflexion_agent::config::Identity,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let engine = SyncEngine::new(&config.state_dir).unwrap();
            loop {
                match reflexion_agent::client::run(&config, &identity, &engine, None, None).await {
                    Err(err) if err.to_string() == reflexion_agent::client::TOKEN_ROTATED => {
                        identity = reflexion_agent::config::Identity::load(&config.state_dir)
                            .unwrap()
                            .expect("rotated identity persisted");
                    }
                    _ => break,
                }
            }
        })
    }
    async fn wait_rotation_completed(
        http: &reqwest::Client,
        base_url: &str,
        jwt: &str,
        device_id: &str,
        rotation_id: &str,
    ) {
        let mut last = serde_json::Value::Null;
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
            last = device.clone();
            if device["tokenRotationLast"]["id"] == rotation_id
                && device["tokenRotationLast"]["status"] == "completed"
                && device["isConnected"] == true
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!("rotation {rotation_id} did not complete: {last}");
    }

    let agent_task = spawn_agent(agent_config.clone(), identity.clone());
    wait_for_device_flag(&http, &base_url, &jwt, &device_id, "isConnected", true).await;

    // Rotate while connected.
    let response = http
        .post(format!("{base_url}/api/devices/{device_id}/rotate-token"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::ACCEPTED);
    let body = response.text().await.unwrap();
    let outcome: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        matches!(outcome["status"].as_str(), Some("delivered" | "completed")),
        "{outcome}"
    );
    let rotation_id = outcome["rotationId"].as_str().unwrap().to_string();
    wait_rotation_completed(&http, &base_url, &jwt, &device_id, &rotation_id).await;
    let rotated = reflexion_agent::config::Identity::load(state_dir.path())
        .unwrap()
        .unwrap();
    assert_ne!(rotated.device_token, old_token);
    assert!(!body.contains(&old_token), "old token leaked");
    assert!(!body.contains(&rotated.device_token), "new token leaked");

    // The old token no longer opens the channel.
    let engine = SyncEngine::new(state_dir.path()).unwrap();
    let refused = reflexion_agent::client::run(&agent_config, &identity, &engine, None, None).await;
    assert!(refused.is_err(), "old token must be refused after rotation");

    // The channel still works for management operations.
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

    // Rotate while offline: pending, old (current) token
    // untouched until the device reconnects.
    agent_task.abort();
    wait_for_device_flag(&http, &base_url, &jwt, &device_id, "isConnected", false).await;
    let outcome: serde_json::Value = http
        .post(format!("{base_url}/api/devices/{device_id}/rotate-token"))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(outcome["status"], "pending");
    assert_eq!(outcome["connected"], false);
    let rotation_id = outcome["rotationId"].as_str().unwrap().to_string();
    let before = reflexion_agent::config::Identity::load(state_dir.path())
        .unwrap()
        .unwrap();
    assert_eq!(before.device_token, rotated.device_token);

    // Reconnecting with the current token delivers the
    // pending rotation; the agent reconnects with the new
    // token and the previous one is refused from then on.
    let agent_task = spawn_agent(agent_config.clone(), before.clone());
    wait_rotation_completed(&http, &base_url, &jwt, &device_id, &rotation_id).await;
    let rotated_again = reflexion_agent::config::Identity::load(state_dir.path())
        .unwrap()
        .unwrap();
    assert_ne!(rotated_again.device_token, before.device_token);
    let refused = reflexion_agent::client::run(&agent_config, &before, &engine, None, None).await;
    assert!(refused.is_err(), "superseded token must be refused");
    agent_task.abort();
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

/// F1 acceptance: the request set the backend generates for a
/// representative stored configuration (interface addressing,
/// a PSK tunnel, a firewall policy) is accepted by the real
/// agent's sync handling and translation layer.
#[tokio::test]
async fn generated_apply_set_is_accepted_by_the_agent() {
    use reflexion_backend::store::{DeviceRecord, DocRecord, OrganizationRecord};

    let store = test_store().await;
    store.init_schema().await.unwrap();
    store.init_resource_schema().await.unwrap();
    store.init_device_schema().await.unwrap();
    store.init_doc_schema().await.unwrap();
    store
        .insert_organization(&OrganizationRecord {
            id: "org1".into(),
            account_id: "acct1".into(),
            name: "Fleet".into(),
            payload: serde_json::json!({
                "name": "Fleet", "vxlanPort": "4789",
                "tunnelRange": "10.100.0.0", "encryptionMethod": "psk",
            }),
        })
        .await
        .unwrap();
    let device = DeviceRecord {
        id: "dev-a".into(),
        org_id: "org1".into(),
        name: "edge-a".into(),
        payload: serde_json::json!({
            "name": "edge-a", "machineId": "machine-a",
            "interfaces": [
                {"_id": "if-wan-a", "devId": "pci:0000:00:08.00",
                 "name": "enp0s8", "type": "WAN", "isAssigned": true,
                 "IPv4": "192.168.1.78", "IPv4Mask": "24",
                 "gateway": "192.168.1.1", "metric": 100,
                 "deviceType": "dpdk", "mtu": 1500},
                {"_id": "if-lan-a", "devId": "pci:0000:00:09.00",
                 "name": "enp0s9", "type": "LAN", "isAssigned": true,
                 "IPv4": "192.168.50.1", "IPv4Mask": "24",
                 "deviceType": "dpdk", "mtu": 1500},
            ],
            "policies": {"firewall": {"policy": "fw1", "status": "installed"}},
        }),
    };
    store.insert_device(&device).await.unwrap();
    store
        .insert_device(&DeviceRecord {
            id: "dev-b".into(),
            org_id: "org1".into(),
            name: "edge-b".into(),
            payload: serde_json::json!({
                "name": "edge-b", "machineId": "machine-b",
                "interfaces": [
                    {"_id": "if-wan-b", "devId": "pci:0000:00:08.00",
                     "name": "enp0s8", "type": "WAN", "isAssigned": true,
                     "IPv4": "198.51.100.2", "IPv4Mask": "24",
                     "gateway": "198.51.100.1", "deviceType": "dpdk"},
                ],
            }),
        })
        .await
        .unwrap();
    for (collection, id, payload) in [
        (
            "tunnels",
            "tun1",
            serde_json::json!({
                "num": 1, "isActive": true, "isPending": false,
                "deviceA": "dev-a", "deviceB": "dev-b",
                "interfaceA": "if-wan-a", "interfaceB": "if-wan-b",
                "encryptionMethod": "psk",
                "advancedOptions": {"routing": "ospf"},
            }),
        ),
        (
            "firewallpolicies",
            "fw1",
            serde_json::json!({
                "name": "fw",
                "rules": [{
                    "_id": "r1", "priority": 1, "enabled": true,
                    "direction": "outbound", "action": "deny",
                    "classification": {"destination":
                        {"ipProtoPort": {"ip": "203.0.113.0/24"}}},
                }],
            }),
        ),
    ] {
        store
            .insert_doc(&DocRecord {
                collection: collection.into(),
                id: id.into(),
                org_id: "org1".into(),
                account_id: String::new(),
                payload,
            })
            .await
            .unwrap();
    }

    let generated = reflexion_backend::syncgen::generate(&store, &device)
        .await
        .unwrap();
    let verbs: Vec<&str> = generated
        .requests
        .iter()
        .map(|r| r["message"].as_str().unwrap())
        .collect();
    for expected in ["add-interface", "add-tunnel", "add-firewall-policy"] {
        assert!(verbs.contains(&expected), "missing {expected} in {verbs:?}");
    }

    let dir = tempfile::tempdir().unwrap();
    let engine = SyncEngine::new(dir.path()).unwrap();
    let request = reflexion_agent::protocol::Request {
        seq: serde_json::json!(1),
        msg: serde_json::json!({
            "entity": "agent",
            "message": "sync-device",
            "params": {
                "version": 1,
                "type": "full-sync",
                "requests": generated.requests,
                "notes": generated.notes,
            },
        }),
        host_id: None,
        jobid: None,
    };
    let response = reflexion_agent::client::handle_request(&request, &engine, 30);
    assert_eq!(
        response.msg.ok, 1,
        "agent rejected the generated set: {:?}",
        response.msg.message
    );
}
