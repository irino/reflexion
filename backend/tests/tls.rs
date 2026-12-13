// SPDX-License-Identifier: Apache-2.0
//! End-to-end for the native TLS listener (BE-06): the same
//! application serves over HTTPS on `httpsPort`, the device
//! channel completes a WSS handshake against it, and the
//! HTTP listener follows the fork's redirect switch.
//!
//! The certificates are the checked-in throwaway fixture
//! CA and server pair (tests/fixtures/tls/, see its README).
//! The REST client skips verification (it only needs *a*
//! TLS handshake); the WebSocket client verifies properly,
//! trusting the fixture CA as its root — the same
//! verification a real agent performs against system roots.

use reflexion_backend::app::{build_router, AppState};
use reflexion_backend::config::Config;
use reflexion_backend::mail::LogMailer;
use reflexion_backend::store::Store;
use reflexion_backend::tls::{redirect_router, TlsSettings};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

const CERT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/cert.pem");
const KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/key.pem");
const CA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/ca.pem");

/// Connects the store for a test: in-memory SQLite by
/// default, or a throwaway PostgreSQL database when
/// REFLEXION_TEST_DATABASE_URL points at a PG server (same
/// helper as tests/agent_e2e.rs).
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

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct TestServer {
    http_url: String,
    https_url: String,
    https_port: u16,
    mailer: Arc<LogMailer>,
}

/// Starts the backend the way main() does — TLS resolved
/// from the configuration, the same router on the HTTPS
/// listener, and either the redirect router or the
/// application on the HTTP listener — on loopback ports.
async fn start(redirect: bool) -> TestServer {
    let https_port = free_port();
    let http_port = free_port();
    let env: HashMap<String, String> = [
        ("CAPTCHA_ENFORCED".to_string(), "false".to_string()),
        (
            "AGENT_BROKER_URL".to_string(),
            format!("wss://127.0.0.1:{https_port}"),
        ),
        ("HTTPS_CERT".to_string(), CERT.to_string()),
        ("HTTPS_CERT_KEY".to_string(), KEY.to_string()),
        ("SHOULD_REDIRECT_HTTPS".to_string(), redirect.to_string()),
        ("REDIRECT_HTTPS_PORT".to_string(), https_port.to_string()),
    ]
    .into_iter()
    .collect();
    let config = Config::from_sources(None, &env);
    let tls = TlsSettings::resolve(&config)
        .await
        .unwrap()
        .expect("the fixture pair configures TLS");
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

    let https_addr = SocketAddr::from(([127, 0, 0, 1], https_port));
    let https_state = state.clone();
    tokio::spawn(async move {
        tls.serve(https_addr, build_router(https_state))
            .await
            .unwrap();
    });
    let http_app = if redirect {
        redirect_router(https_port)
    } else {
        build_router(state.clone())
    };
    let http_listener = tokio::net::TcpListener::bind(("127.0.0.1", http_port))
        .await
        .unwrap();
    tokio::spawn(async move {
        axum::serve(http_listener, http_app).await.unwrap();
    });

    let server = TestServer {
        http_url: format!("http://127.0.0.1:{http_port}"),
        https_url: format!("https://127.0.0.1:{https_port}"),
        https_port,
        mailer,
    };
    // Wait until the HTTPS listener accepts and answers.
    let client = https_client();
    for _ in 0..50 {
        if let Ok(response) = client
            .get(format!("{}/api/version", server.https_url))
            .send()
            .await
        {
            if response.status().is_success() {
                return server;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("the HTTPS listener did not come up");
}

/// REST client for the fixture certificate: the handshake is
/// what is under test, so verification is skipped here (the
/// WebSocket test below verifies properly).
fn https_client() -> reqwest::Client {
    reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

#[tokio::test]
async fn https_serves_the_app_and_http_redirects() {
    let server = start(true).await;
    let http = https_client();

    // The same application answers over TLS.
    let version: serde_json::Value = http
        .get(format!("{}/api/version", server.https_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(version["version"], "6.5.1-reflexion.1");
    let public: serde_json::Value = http
        .get(format!("{}/api/public/config", server.https_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(public["captchaEnforced"], false);
    // Auth middleware runs over TLS too: no token, no list.
    let accounts = http
        .get(format!("{}/api/accounts", server.https_url))
        .send()
        .await
        .unwrap();
    assert_eq!(accounts.status(), reqwest::StatusCode::UNAUTHORIZED);

    // With the fork's redirect switch on, the HTTP listener
    // only redirects: 307 to the HTTPS port, path and query
    // preserved, the Host's own port replaced.
    let redirected = http
        .get(format!("{}/api/version?org=1", server.http_url))
        .send()
        .await
        .unwrap();
    assert_eq!(redirected.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(
        redirected.headers().get("location").unwrap(),
        &format!("https://127.0.0.1:{}/api/version?org=1", server.https_port)
    );

    // The ACME challenge prefix is exempt from the redirect
    // (and unserved, like in the application itself).
    let acme = http
        .get(format!(
            "{}/.well-known/acme-challenge/some-token",
            server.http_url
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(acme.status(), reqwest::StatusCode::NOT_FOUND);
    assert!(acme.headers().get("location").is_none());
}

#[tokio::test]
async fn both_listeners_serve_when_redirect_is_disabled() {
    // The fork's production-profile behaviour: no redirect,
    // the application on both ports.
    let server = start(false).await;
    let http = https_client();
    for base in [&server.http_url, &server.https_url] {
        let version: serde_json::Value = http
            .get(format!("{base}/api/version"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(version["version"], "6.5.1-reflexion.1");
    }
}

/// Registers + verifies + logs in a user over HTTPS and
/// creates an organization; returns (JWT, org id). Mirrors
/// tests/agent_e2e.rs, over the TLS listener.
async fn user_and_org(
    http: &reqwest::Client,
    base_url: &str,
    mailer: &LogMailer,
) -> (String, String) {
    http.post(format!("{base_url}/api/users/register"))
        .json(&serde_json::json!({
            "email": "tls@example.com",
            "password": "correct horse battery staple",
            "userFirstName": "Tessa",
            "userLastName": "Ellis",
            "userJobTitle": "Engineer",
            "accountName": "TLS Co",
            "country": "DE",
            "companySize": "1-10",
            "serviceType": "Network services",
            "numberSites": "2",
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
            "username": "tls@example.com",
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
        .json(&serde_json::json!({ "name": "TLS Fleet", "group": "default" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    (jwt, org["_id"].as_str().unwrap().to_string())
}

/// A rustls client configuration that verifies the server
/// against the fixture CA as its only root — the real
/// verification path, with a test root.
fn ws_client_config() -> Arc<rustls::ClientConfig> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::CertificateDer;

    let cert_pem = std::fs::read(CA).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(&cert_pem) {
        roots.add(cert.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

#[tokio::test]
async fn device_channel_runs_over_wss() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let server = start(false).await;
    let http = https_client();
    let (jwt, org_id) = user_and_org(&http, &server.https_url, &server.mailer).await;

    let created: serde_json::Value = http
        .post(format!("{}/api/tokens", server.https_url))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "name": "tls-fleet", "org": org_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let registration_token = created["token"].as_str().unwrap().to_string();

    // Register a device over HTTPS; the advertised broker is
    // the wss:// address of the TLS listener.
    let machine_id = "tls-e2e-machine";
    let registered: serde_json::Value = http
        .post(format!("{}/api/connect/register", server.https_url))
        .json(&serde_json::json!({
            "token": registration_token,
            "machine_id": machine_id,
            "machine_name": "tls-e2e",
            "interfaces": "[{\"devId\":\"pci:0000:00:08.00\",\"name\":\"eth0\"}]",
            "agent_version": "6.5.1",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_token = registered["deviceToken"].as_str().unwrap().to_string();
    assert_eq!(
        registered["server"],
        format!("wss://127.0.0.1:{}", server.https_port)
    );

    let devices: serde_json::Value = http
        .get(format!("{}/api/devices", server.https_url))
        .bearer_auth(&jwt)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let device_id = devices[0]["_id"].as_str().unwrap().to_string();
    http.put(format!("{}/api/devices/{device_id}", server.https_url))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "isApproved": true }))
        .send()
        .await
        .unwrap();

    // The channel handshake over TLS, with the headers the
    // real agent sends.
    let url = format!(
        "wss://127.0.0.1:{}/{machine_id}?token={device_token}",
        server.https_port
    );
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("User-Agent", "reflexion-agent/6.5.1".parse().unwrap());
    request.headers_mut().insert(
        "Origin",
        format!("https://127.0.0.1:{}", server.https_port)
            .parse()
            .unwrap(),
    );
    let connector = tokio_tungstenite::Connector::Rustls(ws_client_config());
    let (mut socket, response) =
        tokio_tungstenite::connect_async_tls_with_config(request, None, false, Some(connector))
            .await
            .expect("the WSS handshake completes over TLS");
    assert_eq!(response.status(), 101);

    // The backend marks the device connected.
    let mut connected = false;
    for _ in 0..50 {
        let device: serde_json::Value = http
            .get(format!("{}/api/devices/{device_id}", server.https_url))
            .bearer_auth(&jwt)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if device["isConnected"] == true {
            connected = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(connected, "the device shows connected over WSS");
    socket.close(None).await.unwrap();
}
