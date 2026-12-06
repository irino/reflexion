// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Jobs`, `Tokens` and `Access
//! Tokens` endpoints against the shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::jobs_tokens::{
    AccessTokenRequest, JobsDeleteRequest, TokenRequest,
};
use reflexion_api_client::models::notifications::Filter;
use reflexion_api_client::Client;

const TOKEN_JSON: &str = r#"{
    "_id": "65f0000000000000000000aa",
    "org": "65f0000000000000000000bb",
    "name": "branch installer",
    "token": "signed-token-value",
    "createdAt": "2026-12-01T00:00:00Z"
}"#;

const ACCESS_TOKEN_JSON: &str = r#"{
    "_id": "65f0000000000000000000cc",
    "name": "ci",
    "token": "access-token-value",
    "group": "",
    "to": "account",
    "role": "owner",
    "isValid": true
}"#;

#[tokio::test]
async fn list_jobs_sends_required_status_and_paging() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":7,"type":"apply","state":"complete","priority":6}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let jobs = client
        .list_jobs(
            "complete",
            Some(10),
            Some(5),
            Some("title-filter"),
            Some("7"),
            Some("org1"),
        )
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, Some(7));
    assert_eq!(jobs[0].state.as_deref(), Some("complete"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/jobs?status=complete&offset=10&limit=5&filters=title-filter&ids=7&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_jobs_omits_unset_optional_params() {
    let server = start(|_| json_response(200, "[]")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let jobs = client
        .list_jobs("all", None, None, None, None, None)
        .await
        .unwrap();
    assert!(jobs.is_empty());

    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/jobs?status=all");
}

#[tokio::test]
async fn delete_jobs_sends_body_with_delete() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = JobsDeleteRequest {
        ids: Some(vec![1, 2]),
        filters: Some(vec![Filter {
            key: "name".to_string(),
            op: "==".to_string(),
            val: "upgrade".to_string(),
        }]),
    };
    client.delete_jobs(&request, Some("org1")).await.unwrap();

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/jobs?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["ids"], serde_json::json!([1, 2]));
    assert_eq!(body["filters"][0]["key"], "name");
    assert_eq!(body["filters"][0]["op"], "==");
    assert_eq!(body["filters"][0]["val"], "upgrade");
}

#[tokio::test]
async fn get_job_uses_integer_path_id() {
    let server =
        start(|_| json_response(200, r#"{"_id":42,"type":"apply","state":"active"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let job = client.get_job(42, Some("org1")).await.unwrap();
    assert_eq!(job.id, Some(42));
    assert_eq!(job.job_type.as_deref(), Some("apply"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/jobs/42?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn delete_job_uses_integer_path_id() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client.delete_job(42, None).await.unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/jobs/42");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_tokens_uses_literal_underscore_t_wire_name() {
    let server = start(move |_| json_response(200, &format!("[{TOKEN_JSON}]"))).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let tokens = client
        .list_tokens(Some(0), Some(10), Some("cache-buster"), Some("org1"))
        .await
        .unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].name.as_deref(), Some("branch installer"));
    assert_eq!(
        tokens[0].created_at.as_deref(),
        Some("2026-12-01T00:00:00Z")
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/tokens?offset=0&limit=10&_t=cache-buster&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_token_posts_body() {
    let server = start(move |_| json_response(201, TOKEN_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = TokenRequest {
        name: Some("branch installer".to_string()),
        description: None,
        server: None,
        org: Some("65f0000000000000000000bb".to_string()),
    };
    let token = client.create_token(&request, Some("org1")).await.unwrap();
    assert_eq!(token.id.as_deref(), Some("65f0000000000000000000aa"));
    assert_eq!(token.token.as_deref(), Some("signed-token-value"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/tokens?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "branch installer");
    assert_eq!(body["org"], "65f0000000000000000000bb");
    // Unset optional fields are omitted, not sent as null.
    assert!(body.get("description").is_none());
    assert!(body.get("server").is_none());
}

#[tokio::test]
async fn get_token_fetches_by_id() {
    let server = start(move |_| json_response(200, TOKEN_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let token = client
        .get_token("65f0000000000000000000aa", None)
        .await
        .unwrap();
    assert_eq!(token.org.as_deref(), Some("65f0000000000000000000bb"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/tokens/65f0000000000000000000aa");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_token_puts_body() {
    let server = start(move |_| json_response(201, TOKEN_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = TokenRequest {
        name: Some("renamed".to_string()),
        description: Some("branch office".to_string()),
        server: Some("https://manage.example.com".to_string()),
        org: None,
    };
    let token = client
        .update_token("65f0000000000000000000aa", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(token.name.as_deref(), Some("branch installer"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/tokens/65f0000000000000000000aa?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "renamed");
    assert_eq!(body["description"], "branch office");
    assert_eq!(body["server"], "https://manage.example.com");
    assert!(body.get("org").is_none());
}

#[tokio::test]
async fn delete_token_by_id() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_token("65f0000000000000000000aa", Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/tokens/65f0000000000000000000aa?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_access_tokens_sends_paging() {
    let server = start(move |_| json_response(200, &format!("[{ACCESS_TOKEN_JSON}]"))).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let tokens = client
        .list_access_tokens(Some(0), Some(10), Some("org1"))
        .await
        .unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].role.as_deref(), Some("owner"));
    assert_eq!(tokens[0].is_valid, Some(true));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/accesstokens?offset=0&limit=10&org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn create_access_token_posts_body() {
    let server = start(move |_| json_response(201, ACCESS_TOKEN_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = AccessTokenRequest {
        name: Some("ci".to_string()),
        access_key_permission_to: "account".to_string(),
        access_key_entity: "5deaeae628e84b2bac6a4e37".to_string(),
        access_key_role: "viewer".to_string(),
        validity_entity: Some("Default".to_string()),
    };
    let token = client
        .create_access_token(&request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(token.token.as_deref(), Some("access-token-value"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/accesstokens?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "ci");
    assert_eq!(body["accessKeyPermissionTo"], "account");
    assert_eq!(body["accessKeyEntity"], "5deaeae628e84b2bac6a4e37");
    assert_eq!(body["accessKeyRole"], "viewer");
    assert_eq!(body["validityEntity"], "Default");
}

#[tokio::test]
async fn delete_access_token_by_id() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_access_token("65f0000000000000000000cc", None)
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].path,
        "/api/accesstokens/65f0000000000000000000cc"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[test]
fn token_request_uses_spec_wire_names() {
    let request = TokenRequest {
        name: Some("branch installer".to_string()),
        description: Some("branch office".to_string()),
        server: Some("https://manage.example.com".to_string()),
        org: Some("65f0000000000000000000bb".to_string()),
    };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["name"], "branch installer");
    assert_eq!(value["description"], "branch office");
    assert_eq!(value["server"], "https://manage.example.com");
    // Backend-required extra field (not in the golden master
    // schema); see the TokenRequest documentation.
    assert_eq!(value["org"], "65f0000000000000000000bb");

    let empty = TokenRequest {
        name: None,
        description: None,
        server: None,
        org: None,
    };
    let value = serde_json::to_value(&empty).unwrap();
    assert_eq!(value, serde_json::json!({}));

    let parsed: TokenRequest = serde_json::from_value(value).unwrap();
    assert_eq!(parsed, empty);
}

#[test]
fn access_token_request_uses_spec_wire_names() {
    let request = AccessTokenRequest {
        name: None,
        access_key_permission_to: "account".to_string(),
        access_key_entity: "5deaeae628e84b2bac6a4e37".to_string(),
        access_key_role: "viewer".to_string(),
        validity_entity: None,
    };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["accessKeyPermissionTo"], "account");
    assert_eq!(value["accessKeyEntity"], "5deaeae628e84b2bac6a4e37");
    assert_eq!(value["accessKeyRole"], "viewer");
    // Unset optional fields are omitted, not sent as null.
    assert!(value.get("name").is_none());
    assert!(value.get("validityEntity").is_none());

    let parsed: AccessTokenRequest = serde_json::from_value(value).unwrap();
    assert_eq!(parsed, request);
}

#[test]
fn jobs_delete_request_uses_spec_wire_names() {
    let request = JobsDeleteRequest {
        ids: Some(vec![3, 4]),
        filters: Some(vec![Filter {
            key: "data.message.title".to_string(),
            op: "contains".to_string(),
            val: "upgrade".to_string(),
        }]),
    };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["ids"], serde_json::json!([3, 4]));
    assert_eq!(value["filters"][0]["key"], "data.message.title");
    assert_eq!(value["filters"][0]["op"], "contains");
    assert_eq!(value["filters"][0]["val"], "upgrade");

    let empty = JobsDeleteRequest {
        ids: None,
        filters: None,
    };
    let value = serde_json::to_value(&empty).unwrap();
    assert_eq!(value, serde_json::json!({}));

    let parsed: JobsDeleteRequest = serde_json::from_value(value).unwrap();
    assert_eq!(parsed, empty);
}
