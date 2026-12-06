// SPDX-License-Identifier: Apache-2.0
//! `Notifications` endpoints: the notifications list and the
//! notification configuration (`/api/notificationsConf…`, note
//! the camelCase path segment).

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::notifications::{
    EmailNotificationsConf, EmailNotificationsConfPut, Notification, NotificationsConfDefaultPut,
    NotificationsConfPut, NotificationsDeleteRequest, NotificationsIDPutRequest,
    NotificationsPutRequest, WebhookSettingsPut,
};

impl Client {
    /// Lists notifications (`GET /api/notifications`,
    /// operationId `notificationsGET`).
    ///
    /// All parameters are optional query parameters; `None`
    /// values are omitted from the wire.
    #[allow(clippy::too_many_arguments)]
    pub async fn list_notifications(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        sort_field: Option<&str>,
        sort_order: Option<&str>,
        filters: Option<&str>,
        org: Option<&str>,
        op: Option<&str>,
        status: Option<&str>,
    ) -> Result<Vec<Notification>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "sortField", sort_field);
        push_opt(&mut query, "sortOrder", sort_order);
        push_opt(&mut query, "filters", filters);
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "op", op);
        push_opt(&mut query, "status", status);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/notifications",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Bulk-updates notifications (`PUT /api/notifications`,
    /// operationId `notificationsPUT`), for example marking them
    /// read.
    pub async fn update_notifications(
        &mut self,
        request: &NotificationsPutRequest,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::PUT,
                "/api/notifications",
                &query,
                Some(request),
            )
            .await?;
        Ok(())
    }

    /// Deletes notifications selected by the request body's
    /// filters (`DELETE /api/notifications`, operationId
    /// `notificationsDELETE`). This DELETE carries a body.
    pub async fn delete_notifications(
        &mut self,
        request: &NotificationsDeleteRequest,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                "/api/notifications",
                &query,
                Some(request),
            )
            .await?;
        Ok(())
    }

    /// Updates one notification (`PUT /api/notifications/{id}`,
    /// operationId `notificationsIdPUT`) and returns the updated
    /// notification.
    pub async fn update_notification(
        &mut self,
        id: &str,
        request: &NotificationsIDPutRequest,
        org: Option<&str>,
    ) -> Result<Notification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/notifications/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches the notification configuration
    /// (`GET /api/notificationsConf`, operationId
    /// `notificationsConfGET`).
    ///
    /// Untyped by spec: the golden master declares a free-form
    /// object response with no properties, so the body is
    /// returned as raw JSON.
    pub async fn get_notifications_conf(
        &mut self,
        org: Option<&str>,
        account: Option<&str>,
        group: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "account", account);
        push_opt(&mut query, "group", group);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/notificationsConf",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the notification configuration
    /// (`PUT /api/notificationsConf`, operationId
    /// `notificationsConfPUT`).
    ///
    /// Dual response in the golden master: `202` with an
    /// `ApplyJobsResponse` body or `204` with no body. An empty
    /// body decodes as `None`. `ApplyJobsResponse` belongs to the
    /// devices group and was not yet available when this group
    /// was implemented, so the body is returned as raw JSON
    /// (`Option<serde_json::Value>`) for the coordinator to
    /// reconcile.
    pub async fn update_notifications_conf(
        &mut self,
        request: &NotificationsConfPut,
    ) -> Result<Option<serde_json::Value>, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            "/api/notificationsConf",
            Some(request),
        )
        .await
    }

    /// Lists the e-mail notification configuration entries
    /// (`GET /api/notificationsConf/emails`, operationId
    /// `notificationsConfEmailsGET`).
    pub async fn list_email_notifications_conf(
        &mut self,
        org: Option<&str>,
        account: Option<&str>,
        group: Option<&str>,
    ) -> Result<Vec<EmailNotificationsConf>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "account", account);
        push_opt(&mut query, "group", group);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/notificationsConf/emails",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the e-mail notification configuration
    /// (`PUT /api/notificationsConf/emails`, operationId
    /// `notificationsConfEmailsPUT`).
    pub async fn update_email_notifications_conf(
        &mut self,
        request: &EmailNotificationsConfPut,
    ) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(
                reqwest::Method::PUT,
                "/api/notificationsConf/emails",
                Some(request),
            )
            .await?;
        Ok(())
    }

    /// Fetches the webhook notification configuration
    /// (`GET /api/notificationsConf/webhooks`, operationId
    /// `notificationsConfWebhookGET`).
    ///
    /// Untyped by spec: the golden master declares a free-form
    /// object response with no properties, so the body is
    /// returned as raw JSON.
    pub async fn get_webhook_notifications_conf(
        &mut self,
        org: Option<&str>,
        account: Option<&str>,
        group: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "account", account);
        push_opt(&mut query, "group", group);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/notificationsConf/webhooks",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the webhook notification configuration
    /// (`PUT /api/notificationsConf/webhooks`, operationId
    /// `notificationsConfWebhookPUT`) and returns the stored
    /// settings.
    ///
    /// Untyped by spec: the golden master declares a free-form
    /// object response with no properties, so the body is
    /// returned as raw JSON.
    pub async fn update_webhook_notifications_conf(
        &mut self,
        request: &WebhookSettingsPut,
    ) -> Result<serde_json::Value, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            "/api/notificationsConf/webhooks",
            Some(request),
        )
        .await
    }

    /// Fetches the account-level default notification
    /// configuration (`GET /api/notificationsConf/default`,
    /// operationId `notificationsConfDefaultGET`).
    ///
    /// Untyped by spec: the golden master declares a free-form
    /// object response with no properties, so the body is
    /// returned as raw JSON.
    pub async fn get_default_notifications_conf(
        &mut self,
        account: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "account", account);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/notificationsConf/default",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the account-level default notification
    /// configuration (`PUT /api/notificationsConf/default`,
    /// operationId `notificationsConfDefaultPUT`).
    ///
    /// Dual response in the golden master: `202` with an
    /// `ApplyJobsResponse` body or `204` with no body. An empty
    /// body decodes as `None`. `ApplyJobsResponse` belongs to the
    /// devices group and was not yet available when this group
    /// was implemented, so the body is returned as raw JSON
    /// (`Option<serde_json::Value>`) for the coordinator to
    /// reconcile.
    pub async fn update_default_notifications_conf(
        &mut self,
        request: &NotificationsConfDefaultPut,
    ) -> Result<Option<serde_json::Value>, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            "/api/notificationsConf/default",
            Some(request),
        )
        .await
    }
}
