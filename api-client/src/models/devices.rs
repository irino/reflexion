// SPDX-License-Identifier: Apache-2.0
//! Models for the `Devices` operation group.
//!
//! The `Device` schema family is the largest in the golden master
//! (51 schemas in this group's closure). Following the sparse
//! precedent set by [`super::Device`], resource structs keep the
//! required, identifying and principal state fields; peripheral
//! nested structures the backend treats as opaque documents
//! (interface `configuration`, firewall classification endpoints,
//! send-job `params`, …) are kept as [`serde_json::Value`] and
//! noted as partially typed in the group's coverage fragment.

use serde::{Deserialize, Serialize};

use super::device_network::{DhcpRequest, StaticRoute};
use super::network_services::PathLabel;
use super::notifications::Filter;
use super::policies::FirewallRuleRequest;

/// Accepts a JSON string or an integer and normalizes it to a
/// string (several golden master fields — `localASN`, `remoteASN`,
/// the BGP timers — are declared `string` but the spec's own
/// examples carry numbers).
fn de_opt_digit_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StrOrInt {
        Str(String),
        Int(i64),
    }
    Ok(
        Option::<StrOrInt>::deserialize(deserializer)?.map(|value| match value {
            StrOrInt::Str(text) => text,
            StrOrInt::Int(number) => number.to_string(),
        }),
    )
}

/// Accepts an array whose items are strings or integers and
/// normalizes every item to a string (the golden master declares
/// `ApplyJobsResponse.ids` as integers; this backend's job ids are
/// strings).
fn de_id_strings<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StrOrInt {
        Str(String),
        Int(i64),
    }
    Ok(Vec::<StrOrInt>::deserialize(deserializer)?
        .into_iter()
        .map(|value| match value {
            StrOrInt::Str(text) => text,
            StrOrInt::Int(number) => number.to_string(),
        })
        .collect())
}

/// Body of `DELETE /api/devices` (bulk delete).
///
/// Golden master schema: `DevicesDeleteRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DevicesDeleteRequest {
    /// Identifiers of the devices to delete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    /// Selection filters, as an alternative to explicit ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<Filter>>,
    /// Whether VRRP configuration is removed along with the
    /// devices.
    #[serde(
        rename = "removeVrrp",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remove_vrrp: Option<bool>,
}

/// A command applied to one or more devices
/// (`POST /api/devices/apply`, `POST /api/devices/{id}/apply`).
///
/// Golden master schema: `DeviceCommand`. The `devices` and
/// `meta` properties are bare objects in the schema, so they stay
/// untyped here. This backend implements the `sync` method (with
/// `devices` shaped as `{"ids": [...]}`) and the `tunnels`
/// creation method (finding F8).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DeviceCommand {
    /// Command name (`sync` or `tunnels`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Target selection (a bare object in the schema).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<serde_json::Value>,
    /// Command metadata (a bare object in the schema).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Value>,
}

/// Result of an apply command.
///
/// Golden master schema: `ApplyJobsResponse`. The schema declares
/// `ids` as integers; this backend records job ids as strings, so
/// the field accepts both and normalizes to strings. This backend
/// additionally returns an `errorCodes` array, kept here.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ApplyJobsResponse {
    /// Job identifiers created by the apply.
    #[serde(default, deserialize_with = "de_id_strings")]
    pub ids: Vec<String>,
    /// Aggregate status: `completed`, `partially completed` or
    /// `unknown`.
    #[serde(default)]
    pub status: Option<String>,
    /// Human-readable status message.
    #[serde(default)]
    pub message: Option<String>,
    /// Per-job error codes (returned by this backend, not in the
    /// golden master schema).
    #[serde(rename = "errorCodes", default)]
    pub error_codes: Option<Vec<serde_json::Value>>,
}

/// Body of `POST /api/devices/upgdSched` (bulk upgrade schedule).
///
/// Golden master schema: `DevicesUpgradeRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DevicesUpgradeRequest {
    /// Identifiers of the devices to upgrade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<String>>,
    /// Scheduled upgrade time (ISO-8601 string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// Body of `POST /api/devices/{id}/upgdSched`.
///
/// Golden master schema: `DeviceUpgradeRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeviceUpgradeRequest {
    /// Scheduled upgrade time (ISO-8601 string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// Component versions of a device (or of the latest release).
///
/// Golden master schema: `DeviceVersion`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeviceVersion {
    /// Agent version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Device (firmware) version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Router version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router: Option<String>,
    /// VPP version (present in some device documents).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vpp: Option<String>,
    /// FRR version (present in some device documents).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frr: Option<String>,
}

/// Latest available component versions
/// (`GET /api/devices/latestVersions`).
///
/// Golden master schema: `DeviceLatestVersion`: a `versions`
/// object plus a deadline (the schema misspells the property
/// `versionDeadLite`; its example uses `versionDeadline`). This
/// backend instead answers the flat `DeviceVersion` shape
/// (`{agent, device, router}`) with no wrapper and no deadline;
/// the deserializer accepts both shapes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceLatestVersion {
    /// Latest component versions.
    pub versions: Option<DeviceVersion>,
    /// Deadline by which devices should be upgraded, when the
    /// backend reports one.
    pub version_deadline: Option<String>,
}

impl<'de> Deserialize<'de> for DeviceLatestVersion {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            versions: Option<DeviceVersion>,
            #[serde(rename = "versionDeadLite", alias = "versionDeadline", default)]
            version_deadline: Option<String>,
            #[serde(flatten)]
            flat: DeviceVersion,
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(DeviceLatestVersion {
            versions: wire.versions.or(Some(wire.flat)),
            version_deadline: wire.version_deadline,
        })
    }
}

/// A scheduled device upgrade.
///
/// Golden master schema: `UpgradeSchedule`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UpgradeSchedule {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Scheduled time (ISO-8601 string), when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// Whether an upgrade job is queued.
    #[serde(rename = "jobQueued", default, skip_serializing_if = "Option::is_none")]
    pub job_queued: Option<bool>,
}

/// Organization details embedded in a device document.
///
/// Golden master schema: `OrganizationInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OrganizationInfo {
    /// VXLAN port of the organization, when set.
    #[serde(rename = "vxlanPort", default)]
    pub vxlan_port: Option<String>,
}

/// Per-direction bandwidth of an interface, in Mbps.
///
/// Inline object in the golden master `Interface` schema
/// (`bandwidthMbps`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BandwidthMbps {
    /// Transmit bandwidth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx: Option<f64>,
    /// Receive bandwidth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx: Option<f64>,
}

/// One Edge Loopback entry (ED-16): an always-available
/// local IP for the device, independent of its LAN/WAN
/// interfaces' state. The shape is the fork's device
/// document field (`edgeLoopbacks[]` in its device
/// model: `name` required, at most 50 characters; `ip`
/// required, a valid IPv4 address). The golden master
/// does not declare the field — a fork extension — and
/// the backend's generic device update carries it
/// verbatim; on the device, each entry becomes an
/// `add-interface` request with dev_id `loopback:<n>`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EdgeLoopback {
    /// Operator-chosen name for the loopback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The loopback's IPv4 address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
}

/// A network interface of a device.
///
/// Golden master schema: `Interface`. The schema declares no
/// required fields; the wire names keep the schema's casing
/// (`IPv4`, `PublicIP`, `MAC`, …). The `configuration` property is
/// a one-of LTE/Wi-Fi/empty union and the `ospf` property is an
/// inline object; both stay untyped here (partially typed).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Interface {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Bus address of the underlying device (`devId`).
    #[serde(rename = "devId", default, skip_serializing_if = "Option::is_none")]
    pub dev_id: Option<String>,
    /// Bus address of the parent device, for VLAN sub-interfaces.
    #[serde(
        rename = "parentDevId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub parent_dev_id: Option<String>,
    /// VLAN tag, when this is a VLAN sub-interface.
    #[serde(rename = "vlanTag", default, skip_serializing_if = "Option::is_none")]
    pub vlan_tag: Option<String>,
    /// Kernel driver name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    /// Whether addresses come from DHCP: `yes` or `no` (a
    /// string on the wire; the fork validates it as yes/no).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dhcp: Option<String>,
    /// IPv4 address.
    #[serde(rename = "IPv4", default, skip_serializing_if = "Option::is_none")]
    pub ipv4: Option<String>,
    /// IPv6 address.
    #[serde(rename = "IPv6", default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<String>,
    /// Public IPv4 address seen through NAT, when known.
    #[serde(rename = "PublicIP", default, skip_serializing_if = "Option::is_none")]
    pub public_ip: Option<String>,
    /// Public port seen through NAT, when known.
    #[serde(
        rename = "PublicPort",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub public_port: Option<String>,
    /// NAT type, when known.
    #[serde(rename = "NatType", default, skip_serializing_if = "Option::is_none")]
    pub nat_type: Option<String>,
    /// Whether STUN is used to discover the public address.
    #[serde(rename = "useStun", default, skip_serializing_if = "Option::is_none")]
    pub use_stun: Option<bool>,
    /// Whether a fixed public port is used.
    #[serde(
        rename = "useFixedPublicPort",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub use_fixed_public_port: Option<bool>,
    /// Whether internet reachability is monitored on this
    /// interface.
    #[serde(
        rename = "monitorInternet",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub monitor_internet: Option<bool>,
    /// Internet access state: `""`, `yes` or `no` (a string on
    /// the wire; the fork's model enum).
    #[serde(
        rename = "internetAccess",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internet_access: Option<String>,
    /// Link state: `""`, `up` or `down`.
    #[serde(
        rename = "linkStatus",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub link_status: Option<String>,
    /// Default gateway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    /// IPv6 default gateway (F57 extension beyond the
    /// golden master, which declares no such field):
    /// optional bare IPv6 literal, valid only on a WAN
    /// interface carrying `addr6`; absent in existing
    /// documents and omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway6: Option<String>,
    /// Route metric. Declared a string in the schema but numeric
    /// in the spec's examples, so it stays untyped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<serde_json::Value>,
    /// Interface MTU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<i64>,
    /// Whether the interface is assigned to the device
    /// configuration.
    #[serde(
        rename = "isAssigned",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_assigned: Option<bool>,
    /// Routing protocols enabled: `OSPF`, `BGP`, `OSPF,BGP` or
    /// `NONE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<String>,
    /// Interface role: `WAN`, `LAN`, `TRUNK` or `NONE`.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub interface_type: Option<String>,
    /// IPv4 prefix length / mask.
    #[serde(rename = "IPv4Mask", default, skip_serializing_if = "Option::is_none")]
    pub ipv4_mask: Option<String>,
    /// MAC address.
    #[serde(rename = "MAC", default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// Interface name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// IPv6 prefix length / mask.
    #[serde(rename = "IPv6Mask", default, skip_serializing_if = "Option::is_none")]
    pub ipv6_mask: Option<String>,
    /// Path labels attached to the interface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pathlabels: Option<Vec<PathLabel>>,
    /// Modem/Wi-Fi configuration (one-of union in the schema;
    /// untyped here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<serde_json::Value>,
    /// DNS servers configured on the interface.
    #[serde(
        rename = "dnsServers",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub dns_servers: Option<Vec<String>>,
    /// DNS search domains configured on the interface.
    #[serde(
        rename = "dnsDomains",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub dns_domains: Option<Vec<String>>,
    /// Whether DNS info from the DHCP server is used.
    #[serde(
        rename = "useDhcpDnsServers",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub use_dhcp_dns_servers: Option<bool>,
    /// OSPF settings (inline object in the schema; untyped here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ospf: Option<serde_json::Value>,
    /// Whether the public address/port changes at a high rate.
    #[serde(
        rename = "isPublicAddressRateLimited",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_public_address_rate_limited: Option<bool>,
    /// Configured bandwidth limits.
    #[serde(
        rename = "bandwidthMbps",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub bandwidth_mbps: Option<BandwidthMbps>,
    /// QoS policy name, when one is attached.
    #[serde(rename = "qosPolicy", default, skip_serializing_if = "Option::is_none")]
    pub qos_policy: Option<String>,
}

/// One rule of a routing filter.
///
/// Golden master schema: `RoutingFilterRule` (`action` is `allow`
/// or `deny`; `custom` is a `RoutingCommandsCLI` value — declared
/// a string in the schema but an array of `{command}` objects in
/// the spec's examples, so it stays untyped).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RoutingFilterRule {
    /// Route prefix the rule matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Rule action: `allow` or `deny`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Next hop to set for matching routes.
    #[serde(rename = "nextHop", default, skip_serializing_if = "Option::is_none")]
    pub next_hop: Option<String>,
    /// Rule priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    /// Custom CLI commands (untyped, see the type docs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<serde_json::Value>,
}

/// A named routing filter of a device.
///
/// Golden master schema: `RoutingFilter`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RoutingFilter {
    /// Filter name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Filter description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Rules of the filter, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<RoutingFilterRule>>,
}

/// A BGP neighbour of a device.
///
/// Golden master schema: `BgpNeighbor`. `remoteASN` is declared
/// a string but numeric in the spec's examples; it is normalized
/// to a string here. `sendCommunity` is one of `all`, `both`,
/// `extended`, `large`, `standard` or `""`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BgpNeighbor {
    /// Neighbour interface IP and mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    /// AS number of the remote neighbour.
    #[serde(
        rename = "remoteASN",
        default,
        deserialize_with = "de_opt_digit_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_asn: Option<String>,
    /// MD5 password for the peer connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Routing filter applied to incoming routes.
    #[serde(
        rename = "inboundFilter",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub inbound_filter: Option<String>,
    /// Routing filter applied to exposed routes.
    #[serde(
        rename = "outboundFilter",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub outbound_filter: Option<String>,
    /// Community attribute to attach: `all`, `both`, `extended`,
    /// `large`, `standard` or `""`.
    #[serde(
        rename = "sendCommunity",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub send_community: Option<String>,
    /// Multi-hop TTL (1–255).
    #[serde(rename = "multiHop", default, skip_serializing_if = "Option::is_none")]
    pub multi_hop: Option<f64>,
    /// Custom CLI commands (`RoutingCommandsCLI`; untyped, see
    /// [`RoutingFilterRule`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<serde_json::Value>,
}

/// BGP configuration of a device.
///
/// Golden master schema: `BgpConfigs`. `localASN` and the timers
/// are declared strings but numeric in the spec's examples; they
/// are normalized to strings here.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BgpConfigs {
    /// Whether BGP is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable: Option<bool>,
    /// Local AS number.
    #[serde(
        rename = "localASN",
        default,
        deserialize_with = "de_opt_digit_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub local_asn: Option<String>,
    /// Keepalive interval in seconds.
    #[serde(
        rename = "keepaliveInterval",
        default,
        deserialize_with = "de_opt_digit_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub keepalive_interval: Option<String>,
    /// Hold interval in seconds.
    #[serde(
        rename = "holdInterval",
        default,
        deserialize_with = "de_opt_digit_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub hold_interval: Option<String>,
    /// Router ID.
    #[serde(rename = "routerId", default, skip_serializing_if = "Option::is_none")]
    pub router_id: Option<String>,
    /// Whether OSPF routes are redistributed into BGP.
    #[serde(
        rename = "redistributeOspf",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub redistribute_ospf: Option<bool>,
    /// BGP neighbours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbors: Option<Vec<BgpNeighbor>>,
    /// Custom CLI commands (`RoutingCommandsCLI`; untyped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<serde_json::Value>,
}

/// CPU core allocation and power settings of a device.
///
/// Golden master schema: `DeviceCpuInfo` (core counts are
/// numbers, 1–65535).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DeviceCpuInfo {
    /// Hardware cores.
    #[serde(rename = "hwCores", default, skip_serializing_if = "Option::is_none")]
    pub hw_cores: Option<f64>,
    /// Cores configured in GRUB.
    #[serde(rename = "grubCores", default, skip_serializing_if = "Option::is_none")]
    pub grub_cores: Option<f64>,
    /// Cores assigned to VPP.
    #[serde(rename = "vppCores", default, skip_serializing_if = "Option::is_none")]
    pub vpp_cores: Option<f64>,
    /// Whether power saving is enabled.
    #[serde(
        rename = "powerSaving",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub power_saving: Option<bool>,
}

/// OS distribution of a device.
///
/// Golden master schema: `DeviceDistro`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeviceDistro {
    /// Distribution version (for example `20.04`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Distribution codename (for example `focal`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codename: Option<String>,
}

/// Body of `PUT /api/devices/{id}`.
///
/// Golden master schema: `DeviceRequest`. Like the schema, every
/// field is optional — the backend merges the body into the
/// stored device document, so callers send only the fields they
/// change (approval, for example, is `{isApproved: true}`). The
/// `deviceStatus` and `advancedRouting` properties are bare /
/// inline objects and stay untyped (partially typed).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DeviceRequest {
    /// Machine identifier of the device agent.
    #[serde(rename = "machineId", default, skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    /// Device name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Free-form description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Site the device belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// Whether an administrator has approved the device.
    #[serde(
        rename = "isApproved",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_approved: Option<bool>,
    /// Whether the device currently holds a connection.
    #[serde(
        rename = "isConnected",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_connected: Option<bool>,
    /// Host name reported by the device agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// Device status object (bare object in the schema; untyped).
    #[serde(
        rename = "deviceStatus",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub device_status: Option<serde_json::Value>,
    /// Device token.
    #[serde(
        rename = "deviceToken",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub device_token: Option<String>,
    /// Token the device was created from.
    #[serde(rename = "fromToken", default, skip_serializing_if = "Option::is_none")]
    pub from_token: Option<String>,
    /// Owning account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Owning organization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    /// IP list document reference.
    #[serde(rename = "ipList", default, skip_serializing_if = "Option::is_none")]
    pub ip_list: Option<String>,
    /// Static routes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staticroutes: Option<Vec<StaticRoute>>,
    /// DHCP server configurations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dhcp: Option<Vec<DhcpRequest>>,
    /// Geographic coordinates `[latitude, longitude]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coords: Option<Vec<f64>>,
    /// BGP configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bgp: Option<BgpConfigs>,
    /// Advanced routing settings (inline object in the schema;
    /// untyped).
    #[serde(
        rename = "advancedRouting",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub advanced_routing: Option<serde_json::Value>,
    /// Routing filters.
    #[serde(
        rename = "routingFilters",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub routing_filters: Option<Vec<RoutingFilter>>,
    /// Scheduled upgrade, when one is set.
    #[serde(
        rename = "upgradeSchedule",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub upgrade_schedule: Option<UpgradeSchedule>,
    /// Labels attached to the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    /// Network interfaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interfaces: Option<Vec<Interface>>,
    /// Edge Loopbacks (ED-16): always-available local
    /// IPs for the device. A fork extension the golden
    /// master does not declare; the backend's generic
    /// device update carries the field verbatim.
    #[serde(
        rename = "edgeLoopbacks",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub edge_loopbacks: Option<Vec<EdgeLoopback>>,
    /// Whether device-specific firewall rules are enabled.
    #[serde(
        rename = "deviceSpecificRulesEnabled",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub device_specific_rules_enabled: Option<bool>,
    /// Firewall rules.
    #[serde(
        rename = "firewallRules",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub firewall_rules: Option<Vec<FirewallRuleRequest>>,
    /// Component versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions: Option<DeviceVersion>,
    /// CPU core allocation.
    #[serde(rename = "cpuInfo", default, skip_serializing_if = "Option::is_none")]
    pub cpu_info: Option<DeviceCpuInfo>,
    /// OS distribution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distro: Option<DeviceDistro>,
}

/// Geographic coordinates of a device
/// (`PUT /api/devices/{id}/coords`, request and response).
///
/// Golden master schema: `CoordsConfigs`. This backend answers
/// the update with the full device document; the `coords` field
/// is extracted from it, so this type still parses.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CoordsConfigs {
    /// Coordinates `[latitude, longitude]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coords: Option<Vec<f64>>,
}

/// Hardware summary inside a [`CpuOptimization`] report.
///
/// Inline object in the golden master `CpuOptimization` schema
/// (`hardwareInfo`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct CpuOptimizationHardwareInfo {
    /// Total CPU cores available.
    #[serde(rename = "totalCores", default)]
    pub total_cores: Option<i64>,
    /// Whether QoS policies are configured.
    #[serde(rename = "hasQos", default)]
    pub has_qos: Option<bool>,
    /// Number of WAN interfaces.
    #[serde(rename = "wanInterfaces", default)]
    pub wan_interfaces: Option<i64>,
}

/// CPU optimization report of a device
/// (`GET /api/devices/{id}/cpu-optimization`).
///
/// Golden master schema: `CpuOptimization`. This backend answers
/// with the device document's stored `cpuOptimization` value (or
/// `{"enabled": false}`), which does not follow this schema; all
/// fields are therefore optional, and the backend's `enabled`
/// flag is kept as an extra field.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct CpuOptimization {
    /// Whether the device already uses the optimal VPP core
    /// configuration.
    #[serde(rename = "isOptimized", default)]
    pub is_optimized: Option<bool>,
    /// Current number of VPP cores in use.
    #[serde(rename = "currentVppCores", default)]
    pub current_vpp_cores: Option<i64>,
    /// Recommended number of VPP cores.
    #[serde(rename = "recommendedVppCores", default)]
    pub recommended_vpp_cores: Option<i64>,
    /// Expected throughput in Gbps with the recommended
    /// configuration.
    #[serde(rename = "expectedThroughput", default)]
    pub expected_throughput: Option<f64>,
    /// Expected performance improvement (for example `+300%`).
    #[serde(rename = "expectedImprovement", default)]
    pub expected_improvement: Option<String>,
    /// Explanation for the recommendation.
    #[serde(default)]
    pub reason: Option<String>,
    /// Hardware summary the recommendation is based on.
    #[serde(rename = "hardwareInfo", default)]
    pub hardware_info: Option<CpuOptimizationHardwareInfo>,
    /// Step-by-step guide to apply the optimization.
    #[serde(rename = "optimizationSteps", default)]
    pub optimization_steps: Option<Vec<String>>,
    /// Backend-specific flag: this backend's fallback answer is
    /// `{"enabled": false}` (not in the golden master schema).
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// One item of a device's applied configuration.
///
/// Golden master schema: `DeviceConfigurationItem`. The `params`
/// property is declared an object but the spec's example carries
/// an array, so it stays untyped.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceConfigurationItem {
    /// Configuration message name.
    #[serde(default)]
    pub message: Option<String>,
    /// Message parameters (untyped, see the type docs).
    #[serde(default)]
    pub params: Option<serde_json::Value>,
}

/// The applied configuration of a device
/// (`GET /api/devices/{id}/configuration`).
///
/// Golden master schema: `DeviceConfiguration`. `error` is the
/// `DeviceResponseStatus` enum (`timeout`, or null) and
/// `deviceStatus` is the `DeviceConnectionStatus` enum
/// (`connected`, `disconnected`, `unknown`); both are kept as
/// strings. This backend answers with the device's last applied
/// configuration document instead of this shape, so every field
/// is optional (partially typed against this backend).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct DeviceConfiguration {
    /// Error status of the configuration fetch (`timeout`, or
    /// null).
    #[serde(default)]
    pub error: Option<String>,
    /// Connection status of the device.
    #[serde(rename = "deviceStatus", default)]
    pub device_status: Option<String>,
    /// Applied configuration items.
    #[serde(default)]
    pub configuration: Option<Vec<DeviceConfigurationItem>>,
}

/// Synchronization state of a device.
///
/// Golden master schema: `DeviceSyncStatus` (all three fields
/// required; `state` is `synced`, `syncing`, `not-synced` or
/// `unknown`; `autoSync` is the string `on` or `off` — the
/// fork's model enum, restored in the golden master by the
/// PP-04 cleanup after a YAML 1.1 round-trip had turned the
/// unquoted values into booleans).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceSyncStatus {
    /// Sync state.
    pub state: String,
    /// Whether automatic sync is enabled (`on` / `off`).
    #[serde(rename = "autoSync")]
    pub auto_sync: String,
    /// Remaining automatic sync trials (0–3).
    pub trials: f64,
}

/// Status of a device (`GET /api/devices/{id}/status`).
///
/// Golden master schema: `DeviceStatus` (`sync`, `connection`
/// and `isApproved` are required there; `connection` is the
/// `DeviceConnectionStatus` enum — `connected`, `disconnected`,
/// `unknown`). This backend answers a different shape —
/// `{isConnected, state, running}` — so the spec fields are
/// optional here and the backend's fields are kept alongside
/// (partially typed against this backend).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct DeviceStatus {
    /// Synchronization state (spec shape).
    #[serde(default)]
    pub sync: Option<DeviceSyncStatus>,
    /// Connection status (spec shape).
    #[serde(default)]
    pub connection: Option<String>,
    /// Whether an administrator has approved the device (spec
    /// shape).
    #[serde(rename = "isApproved", default)]
    pub is_approved: Option<bool>,
    /// LTE status object (bare object in the schema; untyped).
    #[serde(rename = "lteStatus", default)]
    pub lte_status: Option<serde_json::Value>,
    /// Wi-Fi status object (bare object in the schema; untyped).
    #[serde(rename = "wifiStatus", default)]
    pub wifi_status: Option<serde_json::Value>,
    /// Whether the device is connected (this backend's shape).
    #[serde(rename = "isConnected", default)]
    pub is_connected: Option<bool>,
    /// Agent state string (this backend's shape).
    #[serde(default)]
    pub state: Option<String>,
    /// Whether the device agent is running (this backend's
    /// shape).
    #[serde(default)]
    pub running: Option<bool>,
}

/// Recovery information of a device
/// (`GET /api/devices/{id}/recoveryInfo`).
///
/// Golden master schema: `DeviceRecoveryInfo`. This backend
/// names the token field `deviceToken` instead of the schema's
/// `token`; both names are accepted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceRecoveryInfo {
    /// Device token used for recovery.
    #[serde(default, alias = "deviceToken")]
    pub token: Option<String>,
    /// Management server the device should connect to.
    #[serde(default)]
    pub server: Option<String>,
}

/// Body of `PUT /api/devices/{id}/hardware`.
///
/// Inline object in the golden master operation, with declared
/// properties `powerSaving` and `vRouterCores`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeviceHardwareRequest {
    /// Whether power saving is enabled.
    #[serde(
        rename = "powerSaving",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub power_saving: Option<bool>,
    /// Number of cores assigned to the vRouter.
    #[serde(
        rename = "vRouterCores",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub v_router_cores: Option<i64>,
}

/// Result of `PUT /api/devices/{id}/hardware`.
///
/// Inline object in the golden master operation, with declared
/// properties `jobId` and `message`. This backend instead answers
/// with the full updated device document, so both fields are
/// optional and come back `None` against it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceHardwareResponse {
    /// Identifier of the job applying the change.
    #[serde(rename = "jobId", default)]
    pub job_id: Option<String>,
    /// Human-readable result message.
    #[serde(default)]
    pub message: Option<String>,
}

/// Body of `POST /api/devices/{id}/send` — a raw job forwarded
/// to the device agent.
///
/// Golden master schema: `DeviceSendRequest`. The `params`
/// property is a one-of object/string/array union and stays
/// untyped.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DeviceSendRequest {
    /// Target entity on the device (for example `agent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// API to invoke on the entity (for example `exec_timeout`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
    /// Job parameters (one-of union in the schema; untyped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
}

/// Answer of a device to a `POST /api/devices/{id}/send` job.
///
/// Golden master schema: `DeviceSendResponse`. The `message`
/// property is a one-of object/string/array union and stays
/// untyped. This backend returns only the inner `message`
/// payload of the device's answer, so the envelope fields come
/// back `None` against it.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct DeviceSendResponse {
    /// Hash of the router configuration on the device.
    #[serde(rename = "router-cfg-hash", default)]
    pub router_cfg_hash: Option<String>,
    /// Answer payload (one-of union in the schema; untyped).
    #[serde(default)]
    pub message: Option<serde_json::Value>,
    /// Device success flag (`1` on success).
    #[serde(default)]
    pub ok: Option<i64>,
    /// Answering entity (for example `osReply`).
    #[serde(default)]
    pub entity: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_delete_request_uses_wire_names() {
        let value = serde_json::to_value(DevicesDeleteRequest {
            ids: Some(vec!["d1".to_string(), "d2".to_string()]),
            filters: None,
            remove_vrrp: Some(true),
        })
        .unwrap();
        assert_eq!(value["ids"], serde_json::json!(["d1", "d2"]));
        assert_eq!(value["removeVrrp"], true);
        assert!(value.get("filters").is_none());
        assert!(value.get("remove_vrrp").is_none());
    }

    #[test]
    fn device_command_serializes_method_and_devices() {
        let value = serde_json::to_value(DeviceCommand {
            method: Some("sync".to_string()),
            devices: Some(serde_json::json!({"ids": ["d1"]})),
            meta: None,
        })
        .unwrap();
        assert_eq!(value["method"], "sync");
        assert_eq!(value["devices"]["ids"], serde_json::json!(["d1"]));
        assert!(value.get("meta").is_none());
    }

    #[test]
    fn apply_jobs_response_accepts_integer_and_string_ids() {
        let spec: ApplyJobsResponse =
            serde_json::from_str(r#"{"ids":[101,102],"status":"completed","message":""}"#).unwrap();
        assert_eq!(spec.ids, vec!["101".to_string(), "102".to_string()]);

        let backend: ApplyJobsResponse = serde_json::from_str(
            r#"{"ids":["job-1"],"status":"completed","message":"","errorCodes":[]}"#,
        )
        .unwrap();
        assert_eq!(backend.ids, vec!["job-1".to_string()]);
        assert_eq!(backend.error_codes, Some(vec![]));
    }

    #[test]
    fn latest_version_accepts_spec_and_backend_shapes() {
        let spec: DeviceLatestVersion = serde_json::from_str(
            r#"{"versions":{"device":"1.1.51","agent":"1.0.39"},"versionDeadline":"2020-03-15T00:00:00.000Z"}"#,
        )
        .unwrap();
        assert_eq!(
            spec.versions.as_ref().and_then(|v| v.device.as_deref()),
            Some("1.1.51")
        );
        assert_eq!(
            spec.version_deadline.as_deref(),
            Some("2020-03-15T00:00:00.000Z")
        );

        // This backend's flat shape.
        let backend: DeviceLatestVersion =
            serde_json::from_str(r#"{"agent":"6.5.1","device":"6.5.1","router":"6.5.1"}"#).unwrap();
        assert_eq!(
            backend.versions.as_ref().and_then(|v| v.agent.as_deref()),
            Some("6.5.1")
        );
        assert_eq!(backend.version_deadline, None);
    }

    #[test]
    fn device_request_uses_wire_names_and_tolerates_numeric_asn() {
        let request: DeviceRequest = serde_json::from_str(
            r#"{
                "name": "edge-1",
                "isApproved": true,
                "bgp": {"enable": true, "localASN": 65001, "keepaliveInterval": 30,
                        "neighbors": [{"ip": "192.168.1.250", "remoteASN": 65002}]},
                "cpuInfo": {"powerSaving": true, "vppCores": 3},
                "interfaces": [{"name": "eth0", "type": "WAN", "IPv4": "10.0.0.1",
                                "IPv4Mask": "24", "metric": 0, "mtu": 1500}],
                "edgeLoopbacks": [{"name": "mgmt", "ip": "10.100.0.1"}]
            }"#,
        )
        .unwrap();
        let bgp = request.bgp.as_ref().unwrap();
        assert_eq!(bgp.local_asn.as_deref(), Some("65001"));
        assert_eq!(bgp.keepalive_interval.as_deref(), Some("30"));
        assert_eq!(
            bgp.neighbors.as_ref().unwrap()[0].remote_asn.as_deref(),
            Some("65002")
        );
        let iface = &request.interfaces.as_ref().unwrap()[0];
        assert_eq!(iface.interface_type.as_deref(), Some("WAN"));
        assert_eq!(iface.ipv4.as_deref(), Some("10.0.0.1"));
        assert_eq!(iface.metric, Some(serde_json::json!(0)));

        let loopbacks = request.edge_loopbacks.as_ref().unwrap();
        assert_eq!(loopbacks[0].name.as_deref(), Some("mgmt"));
        assert_eq!(loopbacks[0].ip.as_deref(), Some("10.100.0.1"));

        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["isApproved"], true);
        assert_eq!(value["bgp"]["localASN"], "65001");
        assert_eq!(value["cpuInfo"]["vppCores"], 3.0);
        assert_eq!(value["interfaces"][0]["IPv4Mask"], "24");
        assert_eq!(value["edgeLoopbacks"][0]["ip"], "10.100.0.1");
        assert!(value.get("is_approved").is_none());
    }

    #[test]
    fn interface_gateway6_extension_round_trips_and_stays_optional() {
        // F57: gateway6 is absent from the golden master;
        // existing documents omit it and stay byte-shape
        // compatible, a set value round-trips.
        let bare: Interface =
            serde_json::from_str(r#"{"type":"WAN","gateway":"192.168.1.1"}"#).unwrap();
        assert_eq!(bare.gateway6, None);
        assert!(serde_json::to_value(&bare)
            .unwrap()
            .get("gateway6")
            .is_none());
        let dual: Interface =
            serde_json::from_str(r#"{"type":"WAN","gateway":"192.168.1.1","gateway6":"fe80::1"}"#)
                .unwrap();
        assert_eq!(dual.gateway6.as_deref(), Some("fe80::1"));
        assert_eq!(serde_json::to_value(&dual).unwrap()["gateway6"], "fe80::1");
    }

    #[test]
    fn coords_configs_round_trip() {
        let value = serde_json::to_value(CoordsConfigs {
            coords: Some(vec![40.4, 5.7]),
        })
        .unwrap();
        assert_eq!(value["coords"], serde_json::json!([40.4, 5.7]));
        // The backend answers with the full device document; the
        // coords field is still extracted.
        let parsed: CoordsConfigs =
            serde_json::from_str(r#"{"_id":"d1","name":"edge-1","coords":[46.5,3.6]}"#).unwrap();
        assert_eq!(parsed.coords, Some(vec![46.5, 3.6]));
    }

    #[test]
    fn hardware_request_uses_wire_names() {
        let value = serde_json::to_value(DeviceHardwareRequest {
            power_saving: Some(true),
            v_router_cores: Some(4),
        })
        .unwrap();
        assert_eq!(value["powerSaving"], true);
        assert_eq!(value["vRouterCores"], 4);
    }

    #[test]
    fn recovery_info_accepts_backend_device_token_name() {
        let parsed: DeviceRecoveryInfo =
            serde_json::from_str(r#"{"deviceToken":"tok-1","server":"https://m.example.com"}"#)
                .unwrap();
        assert_eq!(parsed.token.as_deref(), Some("tok-1"));
        let spec: DeviceRecoveryInfo =
            serde_json::from_str(r#"{"token":"tok-2","server":"https://m.example.com"}"#).unwrap();
        assert_eq!(spec.token.as_deref(), Some("tok-2"));
    }

    #[test]
    fn send_request_and_response_shapes() {
        let value = serde_json::to_value(DeviceSendRequest {
            entity: Some("agent".to_string()),
            api: Some("exec_timeout".to_string()),
            params: Some(serde_json::json!({"cmd": "date", "timeout": 60})),
        })
        .unwrap();
        assert_eq!(value["entity"], "agent");
        assert_eq!(value["api"], "exec_timeout");
        assert_eq!(value["params"]["cmd"], "date");

        let parsed: DeviceSendResponse = serde_json::from_str(
            r#"{"router-cfg-hash":"abc","message":{"output":"x","returncode":0},"ok":1,"entity":"osReply"}"#,
        )
        .unwrap();
        assert_eq!(parsed.router_cfg_hash.as_deref(), Some("abc"));
        assert_eq!(parsed.ok, Some(1));
    }

    #[test]
    fn upgrade_requests_serialize() {
        let value = serde_json::to_value(DevicesUpgradeRequest {
            devices: Some(vec!["d1".to_string()]),
            date: Some("2027-01-01T00:00:00.000Z".to_string()),
        })
        .unwrap();
        assert_eq!(value["devices"], serde_json::json!(["d1"]));
        assert_eq!(value["date"], "2027-01-01T00:00:00.000Z");

        let value = serde_json::to_value(DeviceUpgradeRequest {
            date: Some("2027-01-01T00:00:00.000Z".to_string()),
        })
        .unwrap();
        assert_eq!(value["date"], "2027-01-01T00:00:00.000Z");
    }

    /// PP-04: the fork's yes/no and on/off string enums were
    /// once read through the golden master's YAML-contaminated
    /// `[true, false]` forms. Pin the real wire values: the
    /// fork's device model validates `dhcp` as yes/no and
    /// `internetAccess` as `""`/yes/no, and its sync model
    /// enumerates `autoSync` as on/off.
    #[test]
    fn yes_no_and_on_off_enums_use_the_forks_string_values() {
        let iface: Interface =
            serde_json::from_str(r#"{"dhcp":"yes","internetAccess":"no"}"#).unwrap();
        assert_eq!(iface.dhcp.as_deref(), Some("yes"));
        assert_eq!(iface.internet_access.as_deref(), Some("no"));

        let sync: DeviceSyncStatus =
            serde_json::from_str(r#"{"state":"synced","autoSync":"on","trials":0}"#).unwrap();
        assert_eq!(sync.auto_sync, "on");

        let sync: DeviceSyncStatus =
            serde_json::from_str(r#"{"state":"not-synced","autoSync":"off","trials":2}"#).unwrap();
        assert_eq!(sync.auto_sync, "off");
    }
}
