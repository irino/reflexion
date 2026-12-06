// SPDX-License-Identifier: Apache-2.0
//! Integration tests for the `Notifications` endpoints
//! (notifications and notification configuration) against the
//! shared mock server.

mod common;

use common::{json_response, start};
use reflexion_api_client::models::notifications::{
    EmailNotificationsConfPut, EmailSigning, Filter, NotificationSettingsSchema,
    NotificationsConfDefaultPut, NotificationsConfPut, NotificationsConfRules,
    NotificationsDeleteRequest, NotificationsIDPutRequest, NotificationsPutRequest,
    WebhookSettingsPut, WebhookSettingsPutSettings,
};
use reflexion_api_client::Client;

#[tokio::test]
async fn list_notifications_sends_query_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"_id":"65f0000000000000000000aa","title":"Router state change","status":"unread","details":"Router state changed","deviceId":"65f0000000000000000000bb"}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let notifications = client
        .list_notifications(
            Some(0),
            Some(10),
            Some("title"),
            Some("asc"),
            Some("active"),
            Some("org1"),
            Some("eq"),
            Some("unread"),
        )
        .await
        .unwrap();
    assert_eq!(notifications.len(), 1);
    assert_eq!(
        notifications[0].id.as_deref(),
        Some("65f0000000000000000000aa")
    );
    assert_eq!(
        notifications[0].title.as_deref(),
        Some("Router state change")
    );
    assert_eq!(notifications[0].status.as_deref(), Some("unread"));
    assert_eq!(
        notifications[0].device_id.as_deref(),
        Some("65f0000000000000000000bb")
    );

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/notifications?offset=0&limit=10&sortField=title&sortOrder=asc&filters=active&org=org1&op=eq&status=unread"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_notifications_sends_body_and_org() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = NotificationsPutRequest {
        status: Some("read".to_string()),
        resolve: Some(true),
        ids: Some(vec!["id1".to_string(), "id2".to_string()]),
    };
    client
        .update_notifications(&request, Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/notifications?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["status"], "read");
    assert_eq!(body["resolve"], true);
    assert_eq!(body["ids"], serde_json::json!(["id1", "id2"]));
}

#[tokio::test]
async fn delete_notifications_sends_body() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = NotificationsDeleteRequest {
        filters: Some(vec![Filter {
            key: "status".to_string(),
            op: "==".to_string(),
            val: "read".to_string(),
        }]),
    };
    client
        .delete_notifications(&request, Some("org1"))
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/api/notifications?org=org1");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(
        body["filters"],
        serde_json::json!([{"key": "status", "op": "==", "val": "read"}])
    );
}

#[tokio::test]
async fn update_notification_puts_by_id_and_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"_id":"65f0000000000000000000aa","title":"Router state change","status":"read"}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = NotificationsIDPutRequest {
        status: Some("read".to_string()),
        resolve: Some(true),
    };
    let notification = client
        .update_notification("65f0000000000000000000aa", &request, Some("org1"))
        .await
        .unwrap();
    assert_eq!(notification.status.as_deref(), Some("read"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(
        requests[0].path,
        "/api/notifications/65f0000000000000000000aa?org=org1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["status"], "read");
    assert_eq!(body["resolve"], true);
}

#[tokio::test]
async fn get_notifications_conf_returns_freeform_value() {
    let server = start(|_| {
        json_response(
            200,
            r#"{"organizationId":"org1","rules":{"Device connection":{"severity":"critical"}}}"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let conf = client
        .get_notifications_conf(Some("org1"), Some("acc1"), Some("default"))
        .await
        .unwrap();
    assert_eq!(conf["organizationId"], "org1");
    assert_eq!(conf["rules"]["Device connection"]["severity"], "critical");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/notificationsConf?org=org1&account=acc1&group=default"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_notifications_conf_parses_apply_jobs_body() {
    let server = start(|_| json_response(202, r#"{"ids":[1,2],"status":"completed"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = NotificationsConfPut {
        organization_id: Some("65f0000000000000000000aa".to_string()),
        account_id: Some("65f0000000000000000000bb".to_string()),
        group: Some("default".to_string()),
        rules: None,
    };
    let result = client.update_notifications_conf(&request).await.unwrap();
    let body = result.expect("202 body should decode as Some");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["ids"], serde_json::json!([1, 2]));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/notificationsConf");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["organizationId"], "65f0000000000000000000aa");
    assert_eq!(sent["group"], "default");
}

#[tokio::test]
async fn update_notifications_conf_empty_body_is_none() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let result = client
        .update_notifications_conf(&NotificationsConfPut::default())
        .await
        .unwrap();
    assert_eq!(result, None);
}

#[tokio::test]
async fn list_email_notifications_conf_parses() {
    let server = start(|_| {
        json_response(
            200,
            r#"[{"organizationId":"65f0000000000000000000aa","accountId":"65f0000000000000000000bb","group":"default"}]"#,
        )
    })
    .await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let entries = client
        .list_email_notifications_conf(Some("org1"), Some("acc1"), Some("default"))
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].organization_id.as_deref(),
        Some("65f0000000000000000000aa")
    );
    assert_eq!(entries[0].group.as_deref(), Some("default"));

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/notificationsConf/emails?org=org1&account=acc1&group=default"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_email_notifications_conf_sends_body() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = EmailNotificationsConfPut {
        organization_id: Some("65f0000000000000000000aa".to_string()),
        account_id: Some("65f0000000000000000000bb".to_string()),
        group: Some("default".to_string()),
        emails_signing: Some(vec![EmailSigning {
            id: Some("64ecbbf8285b366710693965".to_string()),
            signed_to_critical: Some(true),
            signed_to_warning: Some(false),
            signed_to_daily: Some(false),
        }]),
    };
    client
        .update_email_notifications_conf(&request)
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/notificationsConf/emails");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["organizationId"], "65f0000000000000000000aa");
    assert_eq!(
        body["emailsSigning"],
        serde_json::json!([{
            "_id": "64ecbbf8285b366710693965",
            "signedToCritical": true,
            "signedToWarning": false,
            "signedToDaily": false
        }])
    );
}

#[tokio::test]
async fn get_webhook_notifications_conf_returns_freeform_value() {
    let server =
        start(|_| json_response(200, r#"{"webhookURL":"https://localhost:7000/webhook"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let conf = client
        .get_webhook_notifications_conf(Some("org1"), Some("acc1"), Some("default"))
        .await
        .unwrap();
    assert_eq!(conf["webhookURL"], "https://localhost:7000/webhook");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/notificationsConf/webhooks?org=org1&account=acc1&group=default"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_webhook_notifications_conf_sends_body_and_returns_value() {
    let server =
        start(|_| json_response(200, r#"{"webhookURL":"https://localhost:7000/webhook"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = WebhookSettingsPut {
        organization_id: Some("65f0000000000000000000aa".to_string()),
        account_id: Some("65f0000000000000000000bb".to_string()),
        group: Some("default".to_string()),
        web_hook_settings: Some(WebhookSettingsPutSettings {
            webhook_url: Some("https://localhost:7000/webhook".to_string()),
            send_critical_alerts: Some(true),
            send_warning_alerts: Some(false),
        }),
    };
    let returned = client
        .update_webhook_notifications_conf(&request)
        .await
        .unwrap();
    assert_eq!(returned["webhookURL"], "https://localhost:7000/webhook");

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/notificationsConf/webhooks");
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
    let body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(
        body["webHookSettings"],
        serde_json::json!({
            "webhookURL": "https://localhost:7000/webhook",
            "sendCriticalAlerts": true,
            "sendWarningAlerts": false
        })
    );
}

#[tokio::test]
async fn get_default_notifications_conf_returns_freeform_value() {
    let server = start(|_| json_response(200, r#"{"accountId":"acc1","rules":{}}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let conf = client
        .get_default_notifications_conf(Some("acc1"))
        .await
        .unwrap();
    assert_eq!(conf["accountId"], "acc1");

    let requests = server.requests();
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/notificationsConf/default?account=acc1"
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer jwt"));
}

#[tokio::test]
async fn update_default_notifications_conf_parses_apply_jobs_body() {
    let server = start(|_| json_response(202, r#"{"ids":[7],"status":"unknown"}"#)).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let request = NotificationsConfDefaultPut {
        account_id: Some("65f0000000000000000000bb".to_string()),
        rules: None,
    };
    let result = client
        .update_default_notifications_conf(&request)
        .await
        .unwrap();
    let body = result.expect("202 body should decode as Some");
    assert_eq!(body["ids"], serde_json::json!([7]));

    let requests = server.requests();
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, "/api/notificationsConf/default");
    let sent: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["accountId"], "65f0000000000000000000bb");
}

#[tokio::test]
async fn update_default_notifications_conf_empty_body_is_none() {
    let server = start(|_| json_response(204, "")).await;
    let mut client = Client::new(server.base_url.clone());
    client.set_token("jwt");
    let result = client
        .update_default_notifications_conf(&NotificationsConfDefaultPut::default())
        .await
        .unwrap();
    assert_eq!(result, None);
}

// ----------------------------------------------------------------
// Model unit tests for the typed request types.
// ----------------------------------------------------------------

#[test]
fn notifications_conf_put_serializes_rules_with_wire_keys() {
    let request = NotificationsConfPut {
        organization_id: None,
        account_id: None,
        group: None,
        rules: Some(NotificationsConfRules {
            link_tunnel_round_trip_time: Some(NotificationSettingsSchema {
                warning_threshold: Some(300.0),
                critical_threshold: Some(600.0),
                threshold_unit: Some("ms".to_string()),
                severity: None,
                immediate_email: Some(false),
                resolved_alert: Some(false),
                send_web_hook: Some(false),
                rule_type: Some("tunnel".to_string()),
            }),
            ..NotificationsConfRules::default()
        }),
    };
    let value = serde_json::to_value(&request).unwrap();
    let rule = &value["rules"]["Link/Tunnel round trip time"];
    assert_eq!(rule["warningThreshold"], 300.0);
    assert_eq!(rule["criticalThreshold"], 600.0);
    assert_eq!(rule["thresholdUnit"], "ms");
    assert_eq!(rule["type"], "tunnel");
    assert_eq!(rule["sendWebHook"], false);
    assert!(rule.get("severity").is_none());
    assert!(value["rules"].get("Device connection").is_none());
}

#[test]
fn notifications_conf_default_put_round_trips() {
    let raw = r#"{"accountId":"65f0000000000000000000bb","rules":{"Temperature":{"thresholdUnit":"C°","severity":"critical","type":"device"}}}"#;
    let parsed: NotificationsConfDefaultPut = serde_json::from_str(raw).unwrap();
    let rules = parsed.rules.as_ref().unwrap();
    let temperature = rules.temperature.as_ref().unwrap();
    assert_eq!(temperature.threshold_unit.as_deref(), Some("C°"));
    assert_eq!(temperature.rule_type.as_deref(), Some("device"));
    assert_eq!(
        serde_json::to_value(&parsed).unwrap(),
        serde_json::json!({
            "accountId": "65f0000000000000000000bb",
            "rules": {"Temperature": {"thresholdUnit": "C°", "severity": "critical", "type": "device"}}
        })
    );
}

#[test]
fn typed_requests_omit_unset_fields() {
    let value = serde_json::to_value(NotificationsPutRequest::default()).unwrap();
    assert_eq!(value, serde_json::json!({}));
    let value = serde_json::to_value(NotificationsDeleteRequest::default()).unwrap();
    assert_eq!(value, serde_json::json!({}));
    let value = serde_json::to_value(NotificationsIDPutRequest {
        status: Some("read".to_string()),
        resolve: None,
    })
    .unwrap();
    assert_eq!(value, serde_json::json!({"status": "read"}));
    let value = serde_json::to_value(EmailNotificationsConfPut::default()).unwrap();
    assert_eq!(value, serde_json::json!({}));
    let value = serde_json::to_value(WebhookSettingsPut::default()).unwrap();
    assert_eq!(value, serde_json::json!({}));
}
