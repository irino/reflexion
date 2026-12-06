// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Members` and `Accounts` endpoints
//! against the shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::{AccountRequest, AccountSelectRequest, MemberRequest};
use reflexion_api_client::Client;

const MEMBER_JSON: &str = r#"{
    "_id": "65f0000000000000000000aa",
    "user__id": "65f0000000000000000000bb",
    "user_name": "A B",
    "user_email": "a@example.com",
    "to": "a@example.com",
    "role": "owner",
    "group": "default",
    "organization__id": "65f0000000000000000000cc",
    "organization_name": "Org"
}"#;

const ACCOUNT_JSON: &str = r#"{
    "_id": "65f0000000000000000000dd",
    "name": "Co",
    "country": "JP",
    "companyType": "llc",
    "companyDesc": "network services",
    "isSubscriptionValid": true,
    "trial_end": 1676591999,
    "forceMfa": false
}"#;

#[tokio::test]
async fn list_members_sends_query_and_parses() {
    let body = format!("[{MEMBER_JSON}]");
    let server = start(move |_| json_response(200, &body)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let members = client
        .list_members(Some(0), Some(10), Some("ali"), Some("active"), Some("name"))
        .await
        .unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].id.as_deref(), Some("65f0000000000000000000aa"));
    assert_eq!(members[0].user_email.as_deref(), Some("a@example.com"));
    assert_eq!(members[0].role.as_deref(), Some("owner"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/members?offset=0&limit=10&q=ali&state=active&sort=name"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_members_omits_unset_query_params() {
    let server = start(|_| json_response(200, "[]")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let members = client
        .list_members(None, None, None, None, None)
        .await
        .unwrap();
    assert!(members.is_empty());

    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/members");
}

#[tokio::test]
async fn create_member_posts_body_and_parses() {
    let server = start(|_| json_response(201, MEMBER_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = MemberRequest {
        email: Some("a@example.com".to_string()),
        user_role: Some("owner".to_string()),
        user_permission_to: Some("account".to_string()),
        ..MemberRequest::default()
    };
    let member = client.create_member(&request).await.unwrap();
    assert_eq!(member.id.as_deref(), Some("65f0000000000000000000aa"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/members");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["email"], "a@example.com");
    assert_eq!(body["userRole"], "owner");
    assert_eq!(body["userPermissionTo"], "account");
    assert!(body.get("userId").is_none());
}

#[tokio::test]
async fn get_member_parses_single_object() {
    // The backend returns one member object, not the array the
    // golden master declares.
    let server = start(|_| json_response(200, MEMBER_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let member = client.get_member("65f0000000000000000000aa").await.unwrap();
    assert_eq!(member.user_name.as_deref(), Some("A B"));
    assert_eq!(
        member.organization_id.as_deref(),
        Some("65f0000000000000000000cc")
    );

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/members/65f0000000000000000000aa");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_member_puts_body_and_parses() {
    let server = start(|_| json_response(200, MEMBER_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = MemberRequest {
        user_first_name: Some("A".to_string()),
        user_last_name: Some("B".to_string()),
        ..MemberRequest::default()
    };
    let member = client
        .update_member("65f0000000000000000000aa", &request)
        .await
        .unwrap();
    assert_eq!(member.role.as_deref(), Some("owner"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/members/65f0000000000000000000aa");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["userFirstName"], "A");
    assert_eq!(body["userLastName"], "B");
}

#[tokio::test]
async fn delete_member_sends_delete() {
    // The backend answers 200 with an empty body.
    let server = start(|_| json_response(200, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .delete_member("65f0000000000000000000aa")
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/members/65f0000000000000000000aa");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn reset_member_mfa_sends_get() {
    // The backend answers 200 with an empty JSON object (the
    // golden master declares 204 no-content).
    let server = start(|_| json_response(200, "{}")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    client
        .reset_member_mfa("65f0000000000000000000aa")
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/members/65f0000000000000000000aa/resetMfa"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn get_member_options_parses_option_list() {
    // The backend answers with {"value", "label"} option
    // objects, not the [Member] the golden master declares.
    let server = start(|_| {
        json_response(
            200,
            r#"[{"value":"admin","label":"Admin"},{"value":"user","label":"User"}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let options = client.get_member_options("roles").await.unwrap();
    assert_eq!(options.len(), 2);
    assert_eq!(options[0]["value"], "admin");
    assert_eq!(options[0]["label"], "Admin");
    assert_eq!(options[1]["value"], "user");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/members/options/roles");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn list_accounts_sends_query_and_parses() {
    let body = format!("[{ACCOUNT_JSON}]");
    let server = start(move |_| json_response(200, &body)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let accounts = client.list_accounts(Some(5), Some(20)).await.unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].name.as_deref(), Some("Co"));
    assert_eq!(accounts[0].trial_end, Some(1676591999));
    assert_eq!(accounts[0].is_subscription_valid, Some(true));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/accounts?offset=5&limit=20");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn select_account_posts_body_and_parses() {
    let server = start(|_| json_response(201, ACCOUNT_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = AccountSelectRequest {
        account: "65f0000000000000000000dd".to_string(),
    };
    let account = client.select_account(&request).await.unwrap();
    assert_eq!(account.id.as_deref(), Some("65f0000000000000000000dd"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/accounts/select");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["account"], "65f0000000000000000000dd");
}

#[tokio::test]
async fn get_account_parses() {
    let server = start(|_| json_response(200, ACCOUNT_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let account = client
        .get_account("65f0000000000000000000dd")
        .await
        .unwrap();
    assert_eq!(account.country.as_deref(), Some("JP"));
    assert_eq!(account.company_type.as_deref(), Some("llc"));
    assert_eq!(account.force_mfa, Some(false));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/accounts/65f0000000000000000000dd");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_account_puts_body_and_parses() {
    let server = start(|_| json_response(200, ACCOUNT_JSON)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = AccountRequest {
        name: Some("Co".to_string()),
        country: Some("JP".to_string()),
        force_mfa: Some(true),
        ..AccountRequest::default()
    };
    let account = client
        .update_account("65f0000000000000000000dd", &request)
        .await
        .unwrap();
    assert_eq!(account.name.as_deref(), Some("Co"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/accounts/65f0000000000000000000dd");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["name"], "Co");
    assert_eq!(body["country"], "JP");
    assert_eq!(body["forceMfa"], true);
    assert!(body.get("companyType").is_none());
}

#[tokio::test]
async fn get_account_subscription_status_parses_partial_account() {
    // The backend answers with only `isSubscriptionValid`.
    let server = start(|_| json_response(200, r#"{"isSubscriptionValid":false}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let account = client
        .get_account_subscription_status("65f0000000000000000000dd")
        .await
        .unwrap();
    assert_eq!(account.is_subscription_valid, Some(false));
    assert_eq!(account.id, None);

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/accounts/65f0000000000000000000dd/subscription-status"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[test]
fn member_request_uses_wire_names() {
    let request = MemberRequest {
        email: Some("a@example.com".to_string()),
        user_id: Some("u1".to_string()),
        user_first_name: Some("A".to_string()),
        user_last_name: Some("B".to_string()),
        user_job_title: Some("Engineer".to_string()),
        user_permission_to: Some("organization".to_string()),
        user_entity: Some("o1".to_string()),
        user_role: Some("manager".to_string()),
    };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["email"], "a@example.com");
    assert_eq!(value["userId"], "u1");
    assert_eq!(value["userFirstName"], "A");
    assert_eq!(value["userLastName"], "B");
    assert_eq!(value["userJobTitle"], "Engineer");
    assert_eq!(value["userPermissionTo"], "organization");
    assert_eq!(value["userEntity"], "o1");
    assert_eq!(value["userRole"], "manager");

    let empty = serde_json::to_value(MemberRequest::default()).unwrap();
    assert_eq!(empty, serde_json::json!({}));
}

#[test]
fn account_request_uses_wire_names() {
    let request = AccountRequest {
        name: Some("Co".to_string()),
        country: Some("JP".to_string()),
        company_type: Some("llc".to_string()),
        company_desc: Some("network services".to_string()),
        force_mfa: Some(false),
    };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["name"], "Co");
    assert_eq!(value["country"], "JP");
    assert_eq!(value["companyType"], "llc");
    assert_eq!(value["companyDesc"], "network services");
    assert_eq!(value["forceMfa"], false);

    let empty = serde_json::to_value(AccountRequest::default()).unwrap();
    assert_eq!(empty, serde_json::json!({}));
}
