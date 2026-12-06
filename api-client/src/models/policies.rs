// SPDX-License-Identifier: Apache-2.0
//! Models for the `MultiLink Policies` and `Firewall Policies`
//! operation groups.
//!
//! The nested rule and classification structures are the substance
//! of these resources, so the named nested schemas are modelled as
//! typed structs. The classification schemas are `anyOf` unions
//! whose variants are distinguished by their wrapper key (and, for
//! the application variants, by disjoint required fields), so they
//! are modelled as serde untagged enums.

use serde::{Deserialize, Serialize};

use super::network_services::PathLabel;

// ----------------------------------------------------------------
// Shared
// ----------------------------------------------------------------

/// Per-state install counters of a policy.
///
/// Golden master schema: `PolicyInstallCount`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PolicyInstallCount {
    /// Devices the policy is installed on.
    pub installed: i64,
    /// Devices whose install is still pending.
    pub pending: i64,
    /// Devices whose install failed.
    pub failed: i64,
    /// Devices whose install was deleted.
    pub deleted: i64,
}

/// Link selection as sent in a request: path labels by name.
///
/// Golden master schema: `LinksRequest`. The `order` field is a
/// string enum with known values `priority`, `load-balancing` and
/// `link-quality`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinksRequest {
    /// Names of the path labels to use, in order.
    pub pathlabels: Vec<String>,
    /// Selection strategy: `priority`, `load-balancing` or
    /// `link-quality`.
    pub order: String,
}

/// Link selection as returned by the backend: resolved path
/// labels.
///
/// Golden master schema: `LinksResponse`. The `order` field is a
/// string enum with known values `priority`, `load-balancing` and
/// `link-quality`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinksResponse {
    /// The resolved path labels, in order.
    pub pathlabels: Vec<PathLabel>,
    /// Selection strategy: `priority`, `load-balancing` or
    /// `link-quality`.
    pub order: String,
}

/// One link selection inside an [`MLAction`]: either the request
/// shape ([`LinksRequest`], labels by name) or the response shape
/// ([`LinksResponse`], resolved labels). The two shapes are
/// distinguishable because `pathlabels` holds strings in one and
/// objects in the other, so the untagged representation is
/// unambiguous.
///
/// Golden master: the inline `anyOf` of `LinksRequest` /
/// `LinksResponse` in `MLAction.links`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Links {
    /// Request shape: path labels referenced by name.
    Request(LinksRequest),
    /// Response shape: resolved path label documents.
    Response(LinksResponse),
}

// ----------------------------------------------------------------
// MultiLink policies
// ----------------------------------------------------------------

/// The `prefix` body of an [`MLClassPrefix`]: an IP prefix with
/// optional port and protocol qualifiers.
///
/// Golden master: the inline object under `MLClassPrefix.prefix`.
/// The `protocol` field is a string enum with known values `""`
/// (any), `tcp` and `udp`; `ports` follows the golden master's
/// port/range pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLPrefix {
    /// IP address or prefix the rule matches.
    pub ip: String,
    /// Port or port range the rule matches (may be empty).
    pub ports: String,
    /// Protocol the rule matches: `""`, `tcp` or `udp`.
    pub protocol: String,
}

/// MultiLink classification matching a traffic prefix.
///
/// Golden master schema: `MLClassPrefix`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLClassPrefix {
    /// The prefix to match. The wrapper key is the variant
    /// discriminator of [`MLClassification`], so it is always
    /// present on the wire.
    pub prefix: MLPrefix,
}

/// The `application` body of an [`MLClassApp`]: a reference to one
/// known application.
///
/// Golden master: the inline object under `MLClassApp.application`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLApplicationRef {
    /// Identifier of the application to match.
    #[serde(rename = "appId")]
    pub app_id: String,
}

/// MultiLink classification matching one application by id.
///
/// Golden master schema: `MLClassApp`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLClassApp {
    /// The application reference. The wrapper key is the variant
    /// discriminator of [`MLClassification`], so it is always
    /// present on the wire.
    pub application: MLApplicationRef,
}

/// The `application` body of an [`MLClassCategory`]: an application
/// category / service-class / importance triple.
///
/// Golden master: the inline object under
/// `MLClassCategory.application`. The `importance` field is a
/// string enum with known values `""`, `high`, `medium` and `low`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLApplicationCategory {
    /// Application category to match.
    pub category: String,
    /// Service class to match.
    #[serde(rename = "serviceClass")]
    pub service_class: String,
    /// Importance to match: `""`, `high`, `medium` or `low`.
    pub importance: String,
}

/// MultiLink classification matching an application category.
///
/// Golden master schema: `MLClassCategory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLClassCategory {
    /// The category triple. The wrapper key is the variant
    /// discriminator of [`MLClassification`], so it is always
    /// present on the wire.
    pub application: MLApplicationCategory,
}

/// How a MultiLink rule classifies traffic: by prefix, by
/// application id, or by application category. The variants are
/// distinguished by their wrapper key (`prefix` vs `application`)
/// and, within `application`, by disjoint required fields
/// (`appId` vs the category triple), so the untagged
/// representation is unambiguous.
///
/// Golden master schema: `MLClassification`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MLClassification {
    /// Match an IP prefix / ports / protocol triple.
    Prefix(MLClassPrefix),
    /// Match one application by id.
    App(MLClassApp),
    /// Match an application category triple.
    Category(MLClassCategory),
}

/// The action of a MultiLink rule: which links to use, in which
/// selection mode, and what to do when none is usable.
///
/// Golden master schema: `MLAction`. The `order` field is a string
/// enum with known values `priority` and `load-balancing`; the
/// `fallback` field is a string enum with known values `drop` and
/// `by-destination`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLAction {
    /// Link selections available to the rule.
    pub links: Vec<Links>,
    /// Selection strategy: `priority` or `load-balancing`.
    pub order: String,
    /// Fallback behaviour: `drop` or `by-destination`.
    pub fallback: String,
}

/// One rule of a MultiLink policy, as returned by the backend.
///
/// Golden master schema: `MLRule`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MLRule {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Rule name.
    pub name: String,
    /// Rule priority (0–1000; lower wins).
    pub priority: i64,
    /// Whether the rule is active.
    pub enabled: bool,
    /// Traffic classification of the rule.
    pub classification: MLClassification,
    /// Action taken for matching traffic.
    pub action: MLAction,
}

/// One rule of a MultiLink policy, as sent in a create/update
/// request.
///
/// Golden master schema: `MLRuleRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLRuleRequest {
    /// Rule name.
    pub name: String,
    /// Rule priority (0–1000; lower wins).
    pub priority: i64,
    /// Whether the rule is active.
    pub enabled: bool,
    /// Traffic classification of the rule.
    pub classification: MLClassification,
    /// Action taken for matching traffic.
    pub action: MLAction,
}

/// A MultiLink policy, as returned by the backend.
///
/// Golden master schema: `MLPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MLPolicy {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Whether the policy also applies on WAN interfaces.
    #[serde(rename = "applyOnWan", default)]
    pub apply_on_wan: Option<bool>,
    /// Whether the policy may override the default route.
    #[serde(rename = "overrideDefaultRoute", default)]
    pub override_default_route: Option<bool>,
    /// The policy's rules, in evaluation order.
    pub rules: Vec<MLRule>,
}

/// A MultiLink policy, as sent in a create/update request.
///
/// Golden master schema: `MLPolicyRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MLPolicyRequest {
    /// Policy name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Whether the policy also applies on WAN interfaces.
    #[serde(
        rename = "applyOnWan",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub apply_on_wan: Option<bool>,
    /// Whether the policy may override the default route.
    #[serde(
        rename = "overrideDefaultRoute",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub override_default_route: Option<bool>,
    /// The policy's rules, in evaluation order.
    pub rules: Vec<MLRuleRequest>,
}

/// Summary of a MultiLink policy, from `GET /api/mlpolicies/list`.
///
/// Golden master schema: `MLPolicyList`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MLPolicyList {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
}

/// A MultiLink policy with its install counters, from
/// `GET /api/mlpolicies/meta`.
///
/// Golden master schema: `MLPolicyMetaData`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MLPolicyMetaData {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Per-state install counters.
    #[serde(rename = "installCount")]
    pub install_count: PolicyInstallCount,
}

// ----------------------------------------------------------------
// Firewall policies
// ----------------------------------------------------------------

/// The `ipPort` body of a [`FirewallClassIpPort`].
///
/// Golden master: the inline object under
/// `FirewallClassIpPort.ipPort`. The `ports` field follows the
/// golden master's port/range pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallIpPort {
    /// IP address or prefix to match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// Port or port range to match (may be empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<String>,
}

/// Firewall classification matching an IP address and ports.
///
/// Golden master schema: `FirewallClassIpPort`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallClassIpPort {
    /// The IP/ports pair. The wrapper key is the variant
    /// discriminator of the classification unions, so it is
    /// always present on the wire.
    #[serde(rename = "ipPort")]
    pub ip_port: FirewallIpPort,
}

/// The `ipProtoPort` body of a [`FirewallClassIpProtoPort`].
///
/// Golden master: the inline object under
/// `FirewallClassIpProtoPort.ipProtoPort`. The `protocols` entries
/// follow the golden master schema `Protocol`, a string enum with
/// known values `tcp`, `udp` and `icmp`; `ports` follows the
/// golden master's port/range pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallIpProtoPort {
    /// IP address or prefix to match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// Port or port range to match (may be empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<String>,
    /// Protocols to match (`tcp`, `udp`, `icmp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocols: Option<Vec<String>>,
    /// Interface name the match is restricted to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
}

/// Firewall classification matching an IP address, protocols and
/// ports.
///
/// Golden master schema: `FirewallClassIpProtoPort`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallClassIpProtoPort {
    /// The IP/protocol/ports triple. The wrapper key is the
    /// variant discriminator of the classification unions, so it
    /// is always present on the wire.
    #[serde(rename = "ipProtoPort")]
    pub ip_proto_port: FirewallIpProtoPort,
}

/// Firewall classification matching a traffic identifier.
///
/// Golden master schema: `FirewallClassTrafficId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallClassTrafficId {
    /// The traffic identifier to match. The wrapper key is the
    /// variant discriminator of the classification unions, so it
    /// is always present on the wire.
    #[serde(rename = "trafficId")]
    pub traffic_id: String,
}

/// The `trafficTags` body of a [`FirewallClassTrafficTags`].
///
/// Golden master: the inline object under
/// `FirewallClassTrafficTags.trafficTags`. The `importance` field
/// is a string enum with known values `""`, `high`, `medium` and
/// `low`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallTrafficTags {
    /// Traffic category to match.
    pub category: String,
    /// Service class to match.
    #[serde(rename = "serviceClass")]
    pub service_class: String,
    /// Importance to match: `""`, `high`, `medium` or `low`.
    pub importance: String,
}

/// Firewall classification matching traffic tags.
///
/// Golden master schema: `FirewallClassTrafficTags`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallClassTrafficTags {
    /// The tag triple. The wrapper key is the variant
    /// discriminator of the classification unions, so it is always
    /// present on the wire.
    #[serde(rename = "trafficTags")]
    pub traffic_tags: FirewallTrafficTags,
}

/// The source side of a [`FirewallRuleClassification`]: an
/// IP/ports pair, a traffic id, or traffic tags. The variants are
/// distinguished by their wrapper key (`ipPort`, `trafficId`,
/// `trafficTags`), so the untagged representation is unambiguous.
///
/// Golden master: the inline `anyOf` under
/// `FirewallRuleClassification.source`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FirewallSourceClass {
    /// Match by IP address and ports.
    IpPort(FirewallClassIpPort),
    /// Match by traffic identifier.
    TrafficId(FirewallClassTrafficId),
    /// Match by traffic tags.
    TrafficTags(FirewallClassTrafficTags),
}

/// The destination side of a [`FirewallRuleClassification`]: an
/// IP/protocol/ports triple, a traffic id, or traffic tags. The
/// variants are distinguished by their wrapper key (`ipProtoPort`,
/// `trafficId`, `trafficTags`), so the untagged representation is
/// unambiguous.
///
/// Golden master: the inline `anyOf` under
/// `FirewallRuleClassification.destination`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FirewallDestinationClass {
    /// Match by IP address, protocols and ports.
    IpProtoPort(FirewallClassIpProtoPort),
    /// Match by traffic identifier.
    TrafficId(FirewallClassTrafficId),
    /// Match by traffic tags.
    TrafficTags(FirewallClassTrafficTags),
}

/// How a firewall rule classifies traffic, by source and
/// destination matchers.
///
/// Golden master schema: `FirewallRuleClassification`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallRuleClassification {
    /// Matcher for the traffic source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<FirewallSourceClass>,
    /// Matcher for the traffic destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<FirewallDestinationClass>,
}

/// One rule of a firewall policy, as returned by the backend.
///
/// Golden master schema: `FirewallRule`. The `direction` field is
/// a string enum with known values `inbound`, `outbound` and
/// `lanNat`; `inbound` is a string enum with known values
/// `edgeAccess`, `portForward` and `nat1to1`; `action` is a string
/// enum with known values `allow` and `deny`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FirewallRule {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Free-form description of the rule.
    #[serde(default)]
    pub description: Option<String>,
    /// Rule priority (0–1000; lower wins).
    pub priority: i64,
    /// Whether the rule is active.
    pub enabled: bool,
    /// Traffic direction: `inbound`, `outbound` or `lanNat`.
    pub direction: String,
    /// Inbound handling: `edgeAccess`, `portForward` or `nat1to1`.
    #[serde(default)]
    pub inbound: Option<String>,
    /// Traffic classification of the rule.
    pub classification: FirewallRuleClassification,
    /// Action taken for matching traffic: `allow` or `deny`.
    pub action: String,
    /// Internal IP for NAT-style inbound rules.
    #[serde(rename = "internalIP", default)]
    pub internal_ip: Option<String>,
    /// First internal port for port-forwarding rules.
    #[serde(rename = "internalPortStart", default)]
    pub internal_port_start: Option<String>,
    /// Interfaces the rule applies to.
    #[serde(default)]
    pub interfaces: Option<Vec<String>>,
}

/// One rule of a firewall policy, as sent in a create/update
/// request.
///
/// Golden master schema: `FirewallRuleRequest`. The enum-valued
/// string fields take the same known values as on [`FirewallRule`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallRuleRequest {
    /// Free-form description of the rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Rule priority (0–1000; lower wins).
    pub priority: i64,
    /// Whether the rule is active.
    pub enabled: bool,
    /// Traffic direction: `inbound`, `outbound` or `lanNat`.
    pub direction: String,
    /// Inbound handling: `edgeAccess`, `portForward` or `nat1to1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound: Option<String>,
    /// Traffic classification of the rule.
    pub classification: FirewallRuleClassification,
    /// Action taken for matching traffic: `allow` or `deny`.
    pub action: String,
    /// Interfaces the rule applies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interfaces: Option<Vec<String>>,
}

/// A firewall policy, as returned by the backend.
///
/// Golden master schema: `FirewallPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FirewallPolicy {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Whether this is the default firewall policy.
    #[serde(rename = "isDefault", default)]
    pub is_default: Option<bool>,
    /// The policy's rules, in evaluation order.
    pub rules: Vec<FirewallRule>,
}

/// A firewall policy, as sent in a create/update request.
///
/// Golden master schema: `FirewallPolicyRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallPolicyRequest {
    /// Policy name.
    pub name: String,
    /// Free-form description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Whether this is the default firewall policy.
    #[serde(rename = "isDefault", default, skip_serializing_if = "Option::is_none")]
    pub is_default: Option<bool>,
    /// The policy's rules, in evaluation order.
    pub rules: Vec<FirewallRuleRequest>,
}

/// Summary of a firewall policy, from
/// `GET /api/firewallpolicies/list`.
///
/// Golden master schema: `FirewallPolicyList`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FirewallPolicyList {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
}

/// A firewall policy with its install counters, from
/// `GET /api/firewallpolicies/meta`.
///
/// Golden master schema: `FirewallPolicyMetaData`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FirewallPolicyMetaData {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Policy name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Per-state install counters.
    #[serde(rename = "installCount")]
    pub install_count: PolicyInstallCount,
}
