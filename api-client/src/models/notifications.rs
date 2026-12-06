// SPDX-License-Identifier: Apache-2.0
//! Models for the `Notifications` operation group: notifications
//! themselves and the notification configuration endpoints
//! (`/api/notificationsConf…`).

use serde::{Deserialize, Serialize};

/// One notification as returned by `GET /api/notifications` and
/// `PUT /api/notifications/{id}`.
///
/// Golden master schema: `Notification`. The schema declares no
/// `required` list, so every field is optional; unmodelled
/// properties from the schema example (`eventType`, `targets`,
/// `resolved`, `severity`, `count`, `emailSent`, `isInfo`, `org`,
/// `account`, timestamps) are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Notification {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Notification title.
    #[serde(default)]
    pub title: Option<String>,
    /// Read state: `"read"` or `"unread"` (kept as a string).
    #[serde(default)]
    pub status: Option<String>,
    /// Event time as reported by the backend.
    #[serde(default)]
    pub time: Option<String>,
    /// Device the notification refers to, if any.
    #[serde(default)]
    pub device: Option<String>,
    /// Identifier of the device the notification refers to.
    #[serde(rename = "deviceId", default)]
    pub device_id: Option<String>,
    /// Machine identifier of the device, if known.
    #[serde(rename = "machineId", default)]
    pub machine_id: Option<String>,
    /// Human-readable details text.
    #[serde(default)]
    pub details: Option<String>,
}

/// One list filter, used by [`NotificationsDeleteRequest`].
///
/// Golden master schema: `Filter`. All three fields are required
/// by the schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    /// Field name to filter on.
    pub key: String,
    /// Comparison operator (for example `"=="`).
    pub op: String,
    /// Value to compare against.
    pub val: String,
}

/// Body of `PUT /api/notifications` (bulk update, for example
/// marking notifications read).
///
/// Golden master schema: `NotificationsPutRequest`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotificationsPutRequest {
    /// New read state: `"read"` or `"unread"` (kept as a string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Whether to resolve the notifications.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve: Option<bool>,
    /// Identifiers of the notifications to update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
}

/// Body of `DELETE /api/notifications` (the endpoint takes a
/// body).
///
/// Golden master schema: `NotificationsDeleteRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotificationsDeleteRequest {
    /// Filters selecting the notifications to delete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<Filter>>,
}

/// Body of `PUT /api/notifications/{id}`.
///
/// Golden master schema: `NotificationsIDPutRequest`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotificationsIDPutRequest {
    /// New read state: `"read"` or `"unread"` (kept as a string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Whether to resolve the notification (the schema restricts
    /// this to `true` when present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve: Option<bool>,
}

/// Per-rule notification settings inside the `rules` object of
/// the notification configuration.
///
/// Golden master schema: `notificationSettingsSchema`. The
/// `sendWebHook` field is not among the schema's declared
/// properties but appears in every rule of the configuration
/// schemas' examples, so it is modelled as well.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotificationSettingsSchema {
    /// Warning threshold value.
    #[serde(
        rename = "warningThreshold",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub warning_threshold: Option<f64>,
    /// Critical threshold value.
    #[serde(
        rename = "criticalThreshold",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub critical_threshold: Option<f64>,
    /// Unit of the thresholds (for example `"ms"` or `"%"`).
    #[serde(
        rename = "thresholdUnit",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub threshold_unit: Option<String>,
    /// Severity of the generated notification (kept as a string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    /// Whether to send an e-mail immediately.
    #[serde(
        rename = "immediateEmail",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub immediate_email: Option<bool>,
    /// Whether to notify when the alert resolves.
    #[serde(
        rename = "resolvedAlert",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub resolved_alert: Option<bool>,
    /// Whether to send the alert to the configured webhook.
    #[serde(
        rename = "sendWebHook",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub send_web_hook: Option<bool>,
    /// Kind of entity the rule applies to (`"device"`,
    /// `"interface"` or `"tunnel"`; kept as a string). The wire
    /// name is `type`.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub rule_type: Option<String>,
}

/// The named rule set of a notification configuration: one
/// optional [`NotificationSettingsSchema`] per event type.
///
/// This is the inline `rules` object declared by the golden
/// master schemas `NotificationsConfPut` and
/// `NotificationsConfDefaultPut`; the wire keys contain spaces
/// and slashes and are reproduced exactly.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotificationsConfRules {
    /// Rule for the `Device connection` event.
    #[serde(
        rename = "Device connection",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub device_connection: Option<NotificationSettingsSchema>,
    /// Rule for the `Running router` event.
    #[serde(
        rename = "Running router",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub running_router: Option<NotificationSettingsSchema>,
    /// Rule for the `Link/Tunnel round trip time` event.
    #[serde(
        rename = "Link/Tunnel round trip time",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub link_tunnel_round_trip_time: Option<NotificationSettingsSchema>,
    /// Rule for the `Link/Tunnel default drop rate` event.
    #[serde(
        rename = "Link/Tunnel default drop rate",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub link_tunnel_default_drop_rate: Option<NotificationSettingsSchema>,
    /// Rule for the `Device memory usage` event.
    #[serde(
        rename = "Device memory usage",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub device_memory_usage: Option<NotificationSettingsSchema>,
    /// Rule for the `Hard drive usage` event.
    #[serde(
        rename = "Hard drive usage",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub hard_drive_usage: Option<NotificationSettingsSchema>,
    /// Rule for the `Temperature` event.
    #[serde(
        rename = "Temperature",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub temperature: Option<NotificationSettingsSchema>,
    /// Rule for the `Software update` event.
    #[serde(
        rename = "Software update",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub software_update: Option<NotificationSettingsSchema>,
    /// Rule for the `Link status` event.
    #[serde(
        rename = "Link status",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub link_status: Option<NotificationSettingsSchema>,
    /// Rule for the `Missing interface ip` event.
    #[serde(
        rename = "Missing interface ip",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub missing_interface_ip: Option<NotificationSettingsSchema>,
    /// Rule for the `Pending tunnel` event.
    #[serde(
        rename = "Pending tunnel",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pending_tunnel: Option<NotificationSettingsSchema>,
    /// Rule for the `Tunnel connection` event.
    #[serde(
        rename = "Tunnel connection",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tunnel_connection: Option<NotificationSettingsSchema>,
    /// Rule for the `Internet connection` event.
    #[serde(
        rename = "Internet connection",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internet_connection: Option<NotificationSettingsSchema>,
    /// Rule for the `Static route state` event.
    #[serde(
        rename = "Static route state",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub static_route_state: Option<NotificationSettingsSchema>,
    /// Rule for the `Failed self-healing` event.
    #[serde(
        rename = "Failed self-healing",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub failed_self_healing: Option<NotificationSettingsSchema>,
}

/// Body of `PUT /api/notificationsConf`.
///
/// Golden master schema: `NotificationsConfPut`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotificationsConfPut {
    /// Identifier of the organization the configuration belongs
    /// to.
    #[serde(
        rename = "organizationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub organization_id: Option<String>,
    /// Identifier of the account the configuration belongs to.
    #[serde(rename = "accountId", default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Device group the configuration applies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The notification rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<NotificationsConfRules>,
}

/// Body of `PUT /api/notificationsConf/default`.
///
/// Golden master schema: `NotificationsConfDefaultPut`. The
/// schema declares no `required` list, so every field is
/// optional.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotificationsConfDefaultPut {
    /// Identifier of the account the defaults belong to.
    #[serde(rename = "accountId", default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// The default notification rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<NotificationsConfRules>,
}

/// One e-mail notification configuration entry as returned by
/// `GET /api/notificationsConf/emails`.
///
/// Golden master schema: `EmailNotificationsConf`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct EmailNotificationsConf {
    /// Identifier of the organization.
    #[serde(rename = "organizationId", default)]
    pub organization_id: Option<String>,
    /// Identifier of the account.
    #[serde(rename = "accountId", default)]
    pub account_id: Option<String>,
    /// Device group the entry applies to.
    #[serde(default)]
    pub group: Option<String>,
}

/// One e-mail signing entry inside [`EmailNotificationsConfPut`].
///
/// The golden master declares `emailsSigning` as an untyped
/// array; the entry shape follows the schema's example.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EmailSigning {
    /// Identifier of the signed-up e-mail entry (`_id` in the
    /// API).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Whether critical alerts are signed to this entry.
    #[serde(
        rename = "signedToCritical",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub signed_to_critical: Option<bool>,
    /// Whether warning alerts are signed to this entry.
    #[serde(
        rename = "signedToWarning",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub signed_to_warning: Option<bool>,
    /// Whether the daily digest is signed to this entry.
    #[serde(
        rename = "signedToDaily",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub signed_to_daily: Option<bool>,
}

/// Body of `PUT /api/notificationsConf/emails`.
///
/// Golden master schema: `EmailNotificationsConfPut`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EmailNotificationsConfPut {
    /// Identifier of the organization.
    #[serde(
        rename = "organizationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub organization_id: Option<String>,
    /// Identifier of the account.
    #[serde(rename = "accountId", default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Device group the configuration applies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// E-mail signing entries (`emailsSigning` in the API; the
    /// schema declares the array without an item schema, so the
    /// entry shape follows the schema example — see
    /// [`EmailSigning`]).
    #[serde(
        rename = "emailsSigning",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub emails_signing: Option<Vec<EmailSigning>>,
}

/// The webhook settings object inside [`WebhookSettingsPut`].
///
/// This is the inline `webHookSettings` object declared by the
/// golden master schema `WebhookSettingsPut`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WebhookSettingsPutSettings {
    /// URL the backend posts alerts to (`webhookURL` in the API).
    #[serde(
        rename = "webhookURL",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub webhook_url: Option<String>,
    /// Whether critical alerts are sent to the webhook.
    #[serde(
        rename = "sendCriticalAlerts",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub send_critical_alerts: Option<bool>,
    /// Whether warning alerts are sent to the webhook.
    #[serde(
        rename = "sendWarningAlerts",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub send_warning_alerts: Option<bool>,
}

/// Body of `PUT /api/notificationsConf/webhooks`.
///
/// Golden master schema: `WebhookSettingsPut`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WebhookSettingsPut {
    /// Identifier of the organization.
    #[serde(
        rename = "organizationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub organization_id: Option<String>,
    /// Identifier of the account.
    #[serde(rename = "accountId", default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Device group the settings apply to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The webhook settings (`webHookSettings` in the API).
    #[serde(
        rename = "webHookSettings",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub web_hook_settings: Option<WebhookSettingsPutSettings>,
}
