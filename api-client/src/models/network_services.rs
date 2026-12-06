// SPDX-License-Identifier: Apache-2.0
//! Models for the `Path Labels`, `Link Monitors` and `VRRP`
//! operation groups.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// -----------------------------------------------------------------
// Path labels
// -----------------------------------------------------------------

/// A path label, as returned by the `/pathlabels` endpoints.
///
/// Golden master schema: `PathLabel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathLabel {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Label name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Display colour of the label.
    pub color: String,
    /// Label kind (`DIA` or `Tunnel` in the golden master).
    #[serde(rename = "type")]
    pub label_type: String,
}

/// Body of `POST /pathlabels` and `PUT /pathlabels/{id}`.
///
/// Golden master schema: `PathLabelRequest`. The schema's
/// `required` list also names `type`, but no such property is
/// declared and the schema's own example omits it; it is modelled
/// as optional here (see the group's coverage notes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathLabelRequest {
    /// Label name.
    pub name: String,
    /// Free-form description.
    pub description: String,
    /// Display colour of the label.
    pub color: String,
    /// Label kind (`DIA` or `Tunnel` in the golden master), when
    /// the caller sets it.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub label_type: Option<String>,
}

// -----------------------------------------------------------------
// Link monitors
// -----------------------------------------------------------------

/// A link monitor, as returned by the `/linkmonitors` endpoints.
///
/// Golden master schema: `LinkMonitor`. The numeric fields are
/// declared as `number` in the golden master, so they are `f64`
/// even though the observed values are integral.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LinkMonitor {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Monitor name.
    pub name: String,
    /// Monitor kind (`icmp` or `http` in the golden master).
    #[serde(rename = "type")]
    pub monitor_type: String,
    /// Server addresses probed by an `icmp` monitor, if set.
    #[serde(default)]
    pub servers: Option<Vec<String>>,
    /// URLs probed by an `http` monitor, if set.
    #[serde(default)]
    pub urls: Option<Vec<String>>,
    /// Probe timeout, if set.
    #[serde(default)]
    pub timeout: Option<f64>,
    /// Failure threshold, if set.
    #[serde(default)]
    pub threshold: Option<f64>,
    /// Probe attempts before a failure is declared, if set.
    #[serde(default)]
    pub attempts: Option<f64>,
}

/// Body of `POST /linkmonitors` and `PUT /linkmonitors/{id}`.
///
/// Golden master schema: `LinkMonitorRequest`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkMonitorRequest {
    /// Monitor name.
    pub name: String,
    /// Monitor kind (`icmp` or `http` in the golden master).
    #[serde(rename = "type")]
    pub monitor_type: String,
    /// Server addresses probed by an `icmp` monitor, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servers: Option<Vec<String>>,
    /// URLs probed by an `http` monitor, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urls: Option<Vec<String>>,
    /// Probe timeout, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<f64>,
    /// Failure threshold, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    /// Probe attempts before a failure is declared, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempts: Option<f64>,
}

// -----------------------------------------------------------------
// VRRP
// -----------------------------------------------------------------

/// One device/interface assignment inside a [`VrrpGroup`].
///
/// Inline item schema of `VrrpGroup.devices` in the golden master.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VrrpGroupDevice {
    /// Identifier of the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Identifier of the interface on the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    /// VRRP priority of this device (1–255), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<f64>,
    /// Interfaces whose failure must lower the priority, if set.
    #[serde(
        rename = "trackInterfacesMandatory",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub track_interfaces_mandatory: Option<Vec<String>>,
    /// Interfaces whose failure may lower the priority, if set.
    #[serde(
        rename = "trackInterfacesOptional",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub track_interfaces_optional: Option<Vec<String>>,
}

/// A VRRP group, as sent to and returned by the `/vrrp`
/// endpoints.
///
/// Golden master schema: `VrrpGroup`. The schema declares no
/// `required` fields and no `_id`; the backend's stored documents
/// do carry `_id`, so it is modelled as an optional read-back
/// field that is omitted when serializing a fresh group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VrrpGroup {
    /// Backend-assigned identifier (`_id` in the API), present on
    /// documents read back from the backend.
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Group name, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Virtual router identifier (1–255), if set.
    #[serde(
        rename = "virtualRouterId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub virtual_router_id: Option<f64>,
    /// Virtual IPv4 address of the group, if set.
    #[serde(rename = "virtualIp", default, skip_serializing_if = "Option::is_none")]
    pub virtual_ip: Option<String>,
    /// Whether a higher-priority backup may preempt the master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preemption: Option<bool>,
    /// Whether the master accepts packets addressed to the
    /// virtual IP.
    #[serde(
        rename = "acceptMode",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub accept_mode: Option<bool>,
    /// Device/interface assignments of the group, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<VrrpGroupDevice>>,
}

/// One device entry of a [`VrrpGroupListItem`].
///
/// Inline item schema of `VrrpGroupListItem.devices` in the golden
/// master. Its `status` property is declared as a bare `object`
/// with no properties, so it is untyped by spec and kept as a
/// [`serde_json::Value`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpGroupListItemDevice {
    /// Device name, if reported.
    #[serde(default)]
    pub name: Option<String>,
    /// Device identifier (`_id` in the API), if reported.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Status of the last configuration job for this device, if
    /// reported.
    #[serde(rename = "jobStatus", default)]
    pub job_status: Option<String>,
    /// Runtime status object; untyped by spec.
    #[serde(default)]
    pub status: Option<serde_json::Value>,
    /// Interface name on the device, if reported.
    #[serde(default)]
    pub interface: Option<String>,
}

/// A VRRP group as listed by `GET /vrrp`.
///
/// Golden master schema: `VrrpGroupListItem`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpGroupListItem {
    /// Backend-assigned identifier (`_id` in the API), present on
    /// documents read back from the backend.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Group name, if set.
    #[serde(default)]
    pub name: Option<String>,
    /// Virtual router identifier (1–255), if set.
    #[serde(rename = "virtualRouterId", default)]
    pub virtual_router_id: Option<f64>,
    /// Virtual IPv4 address of the group, if set.
    #[serde(rename = "virtualIp", default)]
    pub virtual_ip: Option<String>,
    /// Devices of the group with their list-view fields, if set.
    #[serde(default)]
    pub devices: Option<Vec<VrrpGroupListItemDevice>>,
}

/// Job metadata of a VRRP create/update answer.
///
/// Golden master schema: `VrrpGroupPutPostResponse`; the
/// `metadata` property of the inline `POST /vrrp` and
/// `PUT /vrrp/{id}` response objects.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpGroupPutPostResponse {
    /// Number of configuration jobs created, if reported.
    #[serde(default)]
    pub jobs: Option<f64>,
    /// Reasons reported alongside the jobs, if any.
    #[serde(default)]
    pub reasons: Option<Vec<String>>,
}

/// Answer of `POST /vrrp` and `PUT /vrrp/{id}`.
///
/// This object is declared inline in the golden master (there is
/// no named response schema): `{vrrpGroup, metadata}` with no
/// `required` list. Note the spec types `vrrpGroup` as
/// `VrrpGroupListItem` for POST but as `VrrpGroup` for PUT; the
/// single shared struct uses `VrrpGroup`, whose fields are all
/// optional, so both shapes parse (see the group's coverage
/// notes).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpGroupResponse {
    /// The created or updated group.
    #[serde(rename = "vrrpGroup", default)]
    pub vrrp_group: Option<VrrpGroup>,
    /// Job metadata for the change.
    #[serde(default)]
    pub metadata: Option<VrrpGroupPutPostResponse>,
}

/// Runtime status of one device inside a [`VrrpStatusEntry`].
///
/// Inline `status` object of the `VrrpStatus` item's `devices`
/// items in the golden master. Note the wire name of the adjusted
/// priority is literally `adjusted_priority`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpStatusDeviceStatus {
    /// VRRP state (`Master`, `Backup`, `Initialize` or
    /// `Interface Down` in the golden master).
    #[serde(default)]
    pub state: Option<String>,
    /// Time of the status report, if reported.
    #[serde(default)]
    pub time: Option<f64>,
    /// Priority after tracking adjustments, if reported.
    #[serde(default)]
    pub adjusted_priority: Option<f64>,
}

/// One device entry of a [`VrrpStatusEntry`].
///
/// Inline item schema of the `VrrpStatus` item's `devices` array
/// in the golden master.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpStatusDevice {
    /// Device identifier (`_id` in the API), if reported.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Device name, if reported.
    #[serde(default)]
    pub name: Option<String>,
    /// Configured VRRP priority, if reported.
    #[serde(default)]
    pub priority: Option<f64>,
    /// Runtime status of the device, if reported.
    #[serde(default)]
    pub status: Option<VrrpStatusDeviceStatus>,
}

/// Runtime status of one VRRP group, from `GET /vrrp/status`.
///
/// Golden master schema: `VrrpStatus` (an array of these items;
/// the item object is declared inline).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrrpStatusEntry {
    /// Group identifier (`_id` in the API), if reported.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Group name, if reported.
    #[serde(default)]
    pub name: Option<String>,
    /// Virtual IPv4 address of the group, if reported.
    #[serde(rename = "virtualIp", default)]
    pub virtual_ip: Option<String>,
    /// Virtual router identifier, if reported.
    #[serde(rename = "virtualRouterId", default)]
    pub virtual_router_id: Option<f64>,
    /// Per-device runtime status, if reported.
    #[serde(default)]
    pub devices: Option<Vec<VrrpStatusDevice>>,
}

/// One interface entry of a [`VrrpDeviceInterfacesResponse`].
///
/// Inline `additionalProperties` object of
/// `VrrpDeviceInterfacesResponse.interfaces` in the golden master.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VrrpDeviceInterface {
    /// Interface identifier (`_id` in the API), if reported.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Interface name, if reported.
    #[serde(default)]
    pub name: Option<String>,
    /// IPv4 address/prefix of the interface, if reported.
    #[serde(rename = "IPv4", default)]
    pub ipv4: Option<String>,
    /// DHCP mode of the interface, if reported.
    #[serde(default)]
    pub dhcp: Option<String>,
    /// Interface kind (for example `LAN`), if reported.
    #[serde(rename = "type", default)]
    pub interface_type: Option<String>,
}

/// A device whose interfaces overlap a VRRP virtual IP, from
/// `GET /vrrp/deviceVrrpInterfaces`.
///
/// Golden master schema: `VrrpDeviceInterfacesResponse`. Its
/// `interfaces` property is declared as an object keyed by
/// interface name; the schema's own example instead shows an
/// array (see the group's coverage notes).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VrrpDeviceInterfacesResponse {
    /// Device name, if reported.
    #[serde(default)]
    pub name: Option<String>,
    /// Device identifier (`_id` in the API), if reported.
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Interfaces of the device, keyed by interface name.
    #[serde(default)]
    pub interfaces: Option<BTreeMap<String, VrrpDeviceInterface>>,
}
