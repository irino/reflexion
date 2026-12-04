// SPDX-License-Identifier: Apache-2.0
//! Integration tests against a tiny hand-rolled HTTP/1.1 mock
//! server (tokio only; no extra test dependencies).
//!
//! The mock records every request and answers through a per-test
//! handler closure, which lets the tests pin the client's wire
//! behaviour: the `Refresh-JWT` login flow, the `Authorization:
//! Bearer` and `APIKEY` headers, and error surfacing.

use reflexion_api_client::{ApiError, Client, LoginRequest, RegisterRequest, VerifyAccountRequest};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// One request as received by the mock server.
#[derive(Debug)]
struct Recorded {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Recorded {
    /// Case-insensitive header lookup.
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A canned response: status, extra headers, body.
type Response = (u16, Vec<(String, String)>, String);

/// The running mock server.
struct MockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

impl MockServer {
    /// All requests received so far, in order.
    fn requests(&self) -> Vec<Recorded> {
        let guard = self.requests.lock().unwrap();
        guard
            .iter()
            .map(|r| Recorded {
                method: r.method.clone(),
                path: r.path.clone(),
                headers: r.headers.clone(),
                body: r.body.clone(),
            })
            .collect()
    }
}

/// Starts a mock server answering through `handler`.
async fn start<F>(handler: F) -> MockServer
where
    F: Fn(&Recorded) -> Response + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let handler = Arc::new(handler);
    let recorded = Arc::clone(&requests);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = match listener.accept().await {
                Ok(pair) => pair,
                Err(_) => break,
            };
            let handler = Arc::clone(&handler);
            let recorded = Arc::clone(&recorded);
            tokio::spawn(async move {
                if let Some(request) = read_request(&mut socket).await {
                    let (status, headers, body) = handler(&request);
                    recorded.lock().unwrap().push(request);
                    let mut response = format!(
                        "HTTP/1.1 {status} Mock\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                        body.len()
                    );
                    for (name, value) in headers {
                        response.push_str(&format!("{name}: {value}\r\n"));
                    }
                    response.push_str("\r\n");
                    response.push_str(&body);
                    let _ = socket.write_all(response.as_bytes()).await;
                }
            });
        }
    });
    MockServer {
        base_url: format!("http://{addr}"),
        requests,
    }
}

/// Reads one HTTP/1.1 request (request line, headers, and a
/// `content-length` body — all the client ever sends).
async fn read_request(socket: &mut TcpStream) -> Option<Recorded> {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end = loop {
        if let Some(pos) = find(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = Vec::new();
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim().to_string();
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.parse().unwrap_or(0);
            }
            headers.push((name.trim().to_string(), value));
        }
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Some(Recorded {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// First index of `needle` in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn json_response(status: u16, body: &str) -> Response {
    (status, Vec::new(), body.to_string())
}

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
