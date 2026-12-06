// SPDX-License-Identifier: Apache-2.0
//! Models for the device network sub-resources: static routes,
//! DHCP, routes, OSPF routing, interface actions/status, logs,
//! packet traces and BGP status.

use serde::{Deserialize, Serialize};

/// Routing table information of a device, from
/// `GET /api/devices/{id}/routes`.
///
/// Golden master schema: `DeviceRouteInformation`. All fields are
/// optional in the schema; the backend always sends `error`
/// (`null` on success), `deviceStatus` and both route lists.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceRouteInformation {
    /// Device-side error (`"timeout"` or `null`), if any.
    /// Golden master schema: `DeviceResponseStatus`.
    #[serde(default)]
    pub error: Option<String>,
    /// Connection state of the device. Known values:
    /// `"connected"`, `"disconnected"`, `"unknown"`.
    /// Golden master schema: `DeviceConnectionStatus`.
    #[serde(rename = "deviceStatus", default)]
    pub device_status: Option<String>,
    /// Routes of the device operating system.
    #[serde(rename = "osRoutes", default)]
    pub os_routes: Option<Vec<DeviceRouteOs>>,
    /// Routes known to VPP.
    #[serde(rename = "vppRoutes", default)]
    pub vpp_routes: Option<Vec<DeviceRouteVpp>>,
}

/// One operating-system route of a device.
///
/// Golden master schema: `DeviceRouteOs`. The golden master's
/// `DeviceRouteInformation` example also carries `flags` and
/// `mask` on each entry although `DeviceRouteOs` does not declare
/// them; both are modelled so real payloads keep them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceRouteOs {
    /// Route metric.
    #[serde(default)]
    pub metric: Option<f64>,
    /// Destination network.
    #[serde(default)]
    pub destination: Option<String>,
    /// Routing protocol that installed the route (for example
    /// `"static"`).
    #[serde(default)]
    pub protocol: Option<String>,
    /// Outgoing interface name.
    #[serde(default)]
    pub interface: Option<String>,
    /// Gateway address, or `null` for directly connected routes.
    #[serde(default)]
    pub gateway: Option<String>,
    /// Route flags (present in the golden master example, not
    /// declared by the schema).
    #[serde(default)]
    pub flags: Option<String>,
    /// Destination mask (present in the golden master example,
    /// not declared by the schema).
    #[serde(default)]
    pub mask: Option<String>,
}

/// One VPP route of a device.
///
/// Golden master schema: `DeviceRouteVpp`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceRouteVpp {
    /// Route metric.
    #[serde(default)]
    pub metric: Option<i64>,
}

/// OSPF configuration of a device, used as both the request body
/// of `PUT /api/devices/{id}/routing/ospf` and its response.
///
/// Golden master schema: `OspfConfigs`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OspfConfigs {
    /// Hello interval in seconds.
    #[serde(
        rename = "helloInterval",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub hello_interval: Option<i64>,
    /// Router dead interval in seconds.
    #[serde(
        rename = "deadInterval",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub dead_interval: Option<i64>,
    /// Router ID of the router originating the LSA.
    #[serde(rename = "routerId", default, skip_serializing_if = "Option::is_none")]
    pub router_id: Option<String>,
    /// Whether routes learned by BGP are redistributed into OSPF.
    #[serde(
        rename = "redistributeBgp",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub redistribute_bgp: Option<bool>,
    /// Free-form CLI commands. Golden master schema:
    /// `RoutingCommandsCLI` (a plain string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

/// Request body of `POST /api/devices/{id}/interfaces/{interfaceId}/action`.
///
/// Golden master schema: `InterfaceOperationReq`, a `oneOf`:
/// `op = "reset"` with no parameters, or `op = "pin"` with
/// `params` (see [`InterfaceOperationParams`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterfaceOperationReq {
    /// Operation name. Known values: `"reset"`, `"pin"`.
    pub op: String,
    /// Operation parameters; required for `op = "pin"`, absent
    /// for `op = "reset"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<InterfaceOperationParams>,
}

/// Parameters of the `pin` branch of [`InterfaceOperationReq`].
///
/// The properties are declared inline in the `pin` branch of the
/// golden master's `InterfaceOperationReq` `oneOf`; all four are
/// required there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterfaceOperationParams {
    /// Current PIN code (4 or 8 digits, or empty).
    #[serde(rename = "currentPin")]
    pub current_pin: String,
    /// Whether the PIN check is enabled.
    pub enable: bool,
    /// New PIN code (4 or 8 digits, or empty).
    #[serde(rename = "newPin")]
    pub new_pin: String,
    /// PUK code (8 digits, or empty).
    pub puk: String,
}

/// Response of `POST /api/devices/{id}/interfaces/{interfaceId}/action`.
///
/// Golden master schema: `InterfaceOperationResponse`. The
/// backend's `reset` branch instead answers 202 with `method` and
/// `data` (and no `deviceStatus`/`error`); both shapes are
/// modelled.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InterfaceOperationResponse {
    /// Device-side error (`"timeout"` or `null`), if any.
    /// Golden master schema: `DeviceResponseStatus`.
    #[serde(default)]
    pub error: Option<String>,
    /// Connection state of the device. Known values:
    /// `"connected"`, `"disconnected"`, `"unknown"`.
    /// Golden master schema: `DeviceConnectionStatus`.
    #[serde(rename = "deviceStatus", default)]
    pub device_status: Option<String>,
    /// Agent method queued by the backend's `reset` branch
    /// (for example `"reset-lte"`); not declared by the schema.
    #[serde(default)]
    pub method: Option<String>,
    /// Payload of the backend's `reset` branch; not declared by
    /// the schema.
    #[serde(default)]
    pub data: Option<InterfaceOperationData>,
}

/// The `data` object of the backend's `reset` action response.
///
/// This shape is not declared in the golden master; it is what
/// the backend returns for `op = "reset"` (see
/// [`InterfaceOperationResponse`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InterfaceOperationData {
    /// Identifier of the device the action was queued for.
    #[serde(default)]
    pub device: Option<String>,
    /// Identifier of the organization owning the device.
    #[serde(default)]
    pub org: Option<String>,
    /// Whether tunnels should be updated after the action.
    #[serde(rename = "shouldUpdateTunnel", default)]
    pub should_update_tunnel: Option<bool>,
}

/// Status of one device interface, from
/// `GET /api/devices/{id}/interfaces/{interfaceId}/status`.
///
/// Golden master schema: `InterfaceStatus`. Its `status` is a
/// `oneOf` of `LteStatus`, `WifiStatus` and the empty object, so
/// it is kept as untyped JSON; [`LteStatus`] and [`WifiStatus`]
/// model the two named branches for callers that know the
/// interface type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InterfaceStatus {
    /// Device-side error (`"timeout"` or `null`), if any.
    /// Golden master schema: `DeviceResponseStatus`.
    #[serde(default)]
    pub error: Option<String>,
    /// Interface status payload (`LteStatus`, `WifiStatus` or
    /// the empty object, depending on the interface type).
    pub status: serde_json::Value,
    /// Connection state of the device. Known values:
    /// `"connected"`, `"disconnected"`, `"unknown"`.
    /// Golden master schema: `DeviceConnectionStatus`.
    #[serde(rename = "deviceStatus")]
    pub device_status: String,
}

/// LTE interface status; one branch of the `status` payload of
/// [`InterfaceStatus`].
///
/// Golden master schema: `LteStatus`. The scalar fields are
/// typed; the nested status objects are declared inline in the
/// schema without named types and are kept as untyped JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LteStatus {
    /// Signal measurements (`rssi`, `rsrp`, `rsrq`, `sinr`,
    /// `snr`), as untyped JSON.
    pub signals: serde_json::Value,
    /// Whether the modem is connected.
    pub connectivity: bool,
    /// Packet service state (`uplinkSpeed`, `downlinkSpeed`), as
    /// untyped JSON.
    #[serde(rename = "packetServiceState")]
    pub packet_service_state: serde_json::Value,
    /// Hardware information (`vendor`, `model`, `imei`), as
    /// untyped JSON.
    #[serde(rename = "hardwareInfo")]
    pub hardware_info: serde_json::Value,
    /// System information (`cellId`, `operatorName`, `mcc`,
    /// `mnc`), as untyped JSON.
    #[serde(rename = "systemInfo")]
    pub system_info: serde_json::Value,
    /// SIM state text.
    #[serde(rename = "simStatus")]
    pub sim_status: String,
    /// Default connection settings (`apn`, `userName`,
    /// `password`, `auth`), as untyped JSON.
    #[serde(rename = "defaultSettings")]
    pub default_settings: serde_json::Value,
    /// Phone number of the SIM.
    #[serde(rename = "phoneNumber")]
    pub phone_number: String,
    /// PIN state (`pin1Status`, `pin1Retries`, `puk1Retries`),
    /// as untyped JSON.
    #[serde(rename = "pinState")]
    pub pin_state: serde_json::Value,
    /// Connection state text.
    #[serde(rename = "connectionState")]
    pub connection_state: String,
    /// Network registration state (`registerState`,
    /// `networkError`), as untyped JSON.
    #[serde(rename = "registrationNetworkState")]
    pub registration_network_state: serde_json::Value,
    /// SIM identifiers (`iccid`, `imsi`), as untyped JSON.
    #[serde(default)]
    pub sim: Option<serde_json::Value>,
}

/// WiFi interface status; one branch of the `status` payload of
/// [`InterfaceStatus`].
///
/// Golden master schema: `WifiStatus`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WifiStatus {
    /// Clients currently connected to the access point.
    pub clients: Vec<WifiClient>,
    /// Whether the access point is up.
    #[serde(rename = "accessPointStatus")]
    pub access_point_status: bool,
}

/// One WiFi client of a device access point.
///
/// Golden master schema: `WifiClient`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WifiClient {
    /// Client MAC address.
    pub mac: String,
    /// Signal strength text.
    pub signal: String,
    /// Client IP address.
    pub ip: String,
}

/// Log lines of a device, from `GET /api/devices/{id}/logs`.
///
/// Golden master schema: `DeviceLog`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceLog {
    /// Device-side error (`"timeout"` or `null`), if any.
    /// Golden master schema: `DeviceResponseStatus`.
    #[serde(default)]
    pub error: Option<String>,
    /// Connection state of the device. Known values:
    /// `"connected"`, `"disconnected"`, `"unknown"`.
    /// Golden master schema: `DeviceConnectionStatus`.
    #[serde(rename = "deviceStatus", default)]
    pub device_status: Option<String>,
    /// Log lines returned by the device.
    #[serde(default)]
    pub logs: Option<Vec<String>>,
}

/// Packet traces of a device, from `GET /api/devices/{id}/traces`.
///
/// Golden master schema: `DevicePacketTraces`. The schema
/// declares the trace lines under `logs` and `deviceStatus` as a
/// `DeviceStatus` object; the backend instead sends the lines
/// under `traces` and `deviceStatus` as a plain connection-state
/// string, and the backend shape is what is modelled here
/// (`logs` is accepted as an alias for spec-shaped payloads).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DevicePacketTraces {
    /// Device-side error (`"timeout"` or `null`), if any.
    /// Golden master schema: `DeviceResponseStatus`.
    #[serde(default)]
    pub error: Option<String>,
    /// Connection state of the device. Known values:
    /// `"connected"`, `"disconnected"`, `"unknown"`.
    #[serde(rename = "deviceStatus", default)]
    pub device_status: Option<String>,
    /// Packet trace lines returned by the device.
    #[serde(default, alias = "logs")]
    pub traces: Option<Vec<String>>,
}

/// BGP status of a device, from `GET /api/devices/{id}/bgp/status`.
///
/// Golden master schema: `DeviceBgpStatus`. The schema declares
/// the `status` payload inline (`time`, `neighbors`), but the
/// backend returns the agent's cached/live message whose shape
/// is not fixed, so `status` is kept as untyped JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceBgpStatus {
    /// Device-side error (`"timeout"` or `null`), if any.
    /// Golden master schema: `DeviceResponseStatus`.
    #[serde(default)]
    pub error: Option<String>,
    /// Connection state of the device. Known values:
    /// `"connected"`, `"disconnected"`, `"unknown"`.
    /// Golden master schema: `DeviceConnectionStatus`.
    #[serde(rename = "deviceStatus", default)]
    pub device_status: Option<String>,
    /// BGP status payload, as untyped JSON.
    #[serde(default)]
    pub status: Option<serde_json::Value>,
}

/// A static route of a device.
///
/// Golden master schema: `StaticRoute`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StaticRoute {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Destination network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Gateway to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    /// Interface name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifname: Option<String>,
    /// Route metric (a string in the schema).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    /// Route status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Whether the route is redistributed via OSPF.
    #[serde(
        rename = "redistributeViaOSPF",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub redistribute_via_ospf: Option<bool>,
    /// Whether the route is redistributed via BGP.
    #[serde(
        rename = "redistributeViaBGP",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub redistribute_via_bgp: Option<bool>,
    /// Route conditions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Vec<StaticRouteCondition>>,
}

/// One condition of a [`StaticRoute`]; declared inline in the
/// golden master's `StaticRoute` schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaticRouteCondition {
    /// Destination the condition watches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Next hop of the condition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<StaticRouteVia>,
}

/// Next hop of a static-route condition; declared inline in the
/// golden master's `StaticRoute` and `StaticRouteRequest`
/// schemas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaticRouteVia {
    /// Device identifier of the next hop interface.
    #[serde(rename = "devId", default, skip_serializing_if = "Option::is_none")]
    pub dev_id: Option<String>,
    /// Tunnel identifier of the next hop.
    #[serde(rename = "tunnelId", default, skip_serializing_if = "Option::is_none")]
    pub tunnel_id: Option<f64>,
}

/// Request body for creating and updating a static route.
///
/// Golden master schema: `StaticRouteRequest`. Unlike
/// [`StaticRoute`], its `conditions` is a single object.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StaticRouteRequest {
    /// Identifier of the route (sent back on updates).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Destination network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Gateway to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    /// Interface device identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifname: Option<String>,
    /// Route metric (a string in the schema).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    /// Whether the route is redistributed via OSPF.
    #[serde(
        rename = "redistributeViaOSPF",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub redistribute_via_ospf: Option<bool>,
    /// Whether the route is redistributed via BGP.
    #[serde(
        rename = "redistributeViaBGP",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub redistribute_via_bgp: Option<bool>,
    /// Route condition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<StaticRouteRequestCondition>,
}

/// The `conditions` object of a [`StaticRouteRequest`]; declared
/// inline in the golden master's `StaticRouteRequest` schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaticRouteRequestCondition {
    /// Destination the condition watches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Condition type. Known values: `""`, `"route-exist"`,
    /// `"route-not-exist"`.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub condition_type: Option<String>,
    /// Next hop of the condition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<StaticRouteVia>,
}

/// A DHCP server configuration of a device.
///
/// Golden master schema: `Dhcp`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct Dhcp {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default)]
    pub id: Option<String>,
    /// Interface bus address.
    #[serde(default)]
    pub interface: Option<String>,
    /// Start of the address range.
    #[serde(rename = "rangeStart", default)]
    pub range_start: Option<String>,
    /// End of the address range.
    #[serde(rename = "rangeEnd", default)]
    pub range_end: Option<String>,
    /// DNS server addresses.
    #[serde(default)]
    pub dns: Option<Vec<String>>,
    /// DHCP options.
    #[serde(default)]
    pub options: Option<Vec<DhcpOptionItem>>,
    /// Static MAC assignments.
    #[serde(rename = "macAssign", default)]
    pub mac_assign: Option<Vec<DhcpMacAssign>>,
    /// Configuration status.
    #[serde(default)]
    pub status: Option<String>,
    /// Default lease time in seconds.
    #[serde(rename = "defaultLeaseTime", default)]
    pub default_lease_time: Option<f64>,
    /// Maximum lease time in seconds.
    #[serde(rename = "maxLeaseTime", default)]
    pub max_lease_time: Option<f64>,
}

/// Request body for creating and updating a DHCP server
/// configuration.
///
/// Golden master schema: `DhcpRequest`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DhcpRequest {
    /// Interface bus address.
    pub interface: String,
    /// Start of the address range.
    #[serde(rename = "rangeStart")]
    pub range_start: String,
    /// End of the address range.
    #[serde(rename = "rangeEnd")]
    pub range_end: String,
    /// DNS server addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns: Option<Vec<String>>,
    /// DHCP options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<DhcpOptionItem>>,
    /// Static MAC assignments.
    #[serde(rename = "macAssign", default, skip_serializing_if = "Option::is_none")]
    pub mac_assign: Option<Vec<DhcpMacAssign>>,
    /// Default lease time in seconds.
    #[serde(
        rename = "defaultLeaseTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub default_lease_time: Option<f64>,
    /// Maximum lease time in seconds.
    #[serde(
        rename = "maxLeaseTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_lease_time: Option<f64>,
}

/// One DHCP option of a [`Dhcp`] configuration.
///
/// Golden master schema: `DhcpOptionItem`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DhcpOptionItem {
    /// Option name. Known values: `"routers"`,
    /// `"tftp-server-name"`, `"ntp-servers"`, `"interface-mtu"`,
    /// `"time-offset"`, `"domain-name"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    /// Option code. Known values: `"3"`, `"66"`, `"42"`, `"26"`,
    /// `"2"`, `"15"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Option value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// One static MAC assignment of a [`Dhcp`] configuration.
///
/// Golden master schema: `DhcpMacAssign`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DhcpMacAssign {
    /// Device hostname.
    pub host: String,
    /// MAC address.
    pub mac: String,
    /// IPv4 address assigned to the MAC.
    pub ipv4: String,
    /// Whether the host name is used as a DHCP option.
    #[serde(
        rename = "useHostNameAsDhcpOption",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub use_host_name_as_dhcp_option: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ospf_configs_uses_wire_names() {
        let value = serde_json::to_value(OspfConfigs {
            hello_interval: Some(10),
            dead_interval: Some(40),
            router_id: Some("1.2.3.4".to_string()),
            redistribute_bgp: Some(true),
            custom: None,
        })
        .unwrap();
        assert_eq!(value["helloInterval"], 10);
        assert_eq!(value["deadInterval"], 40);
        assert_eq!(value["routerId"], "1.2.3.4");
        assert_eq!(value["redistributeBgp"], true);
        assert!(value.get("custom").is_none());
    }

    #[test]
    fn interface_operation_req_reset_has_no_params() {
        let value = serde_json::to_value(InterfaceOperationReq {
            op: "reset".to_string(),
            params: None,
        })
        .unwrap();
        assert_eq!(value["op"], "reset");
        assert!(value.get("params").is_none());
    }

    #[test]
    fn interface_operation_req_pin_uses_wire_names() {
        let value = serde_json::to_value(InterfaceOperationReq {
            op: "pin".to_string(),
            params: Some(InterfaceOperationParams {
                current_pin: "1234".to_string(),
                enable: true,
                new_pin: "5678".to_string(),
                puk: "12345678".to_string(),
            }),
        })
        .unwrap();
        assert_eq!(value["op"], "pin");
        assert_eq!(value["params"]["currentPin"], "1234");
        assert_eq!(value["params"]["enable"], true);
        assert_eq!(value["params"]["newPin"], "5678");
        assert_eq!(value["params"]["puk"], "12345678");
    }

    #[test]
    fn static_route_request_uses_wire_names() {
        let value = serde_json::to_value(StaticRouteRequest {
            id: None,
            destination: Some("10.0.0.0/24".to_string()),
            gateway: Some("192.168.1.1".to_string()),
            ifname: Some("pci:0000:00:03.00".to_string()),
            metric: Some("1".to_string()),
            redistribute_via_ospf: Some(true),
            redistribute_via_bgp: Some(false),
            conditions: Some(StaticRouteRequestCondition {
                destination: Some("5.5.5.5/5".to_string()),
                condition_type: Some("route-exist".to_string()),
                via: Some(StaticRouteVia {
                    dev_id: Some("pci:0000:00:03.00".to_string()),
                    tunnel_id: None,
                }),
            }),
        })
        .unwrap();
        assert_eq!(value["destination"], "10.0.0.0/24");
        assert_eq!(value["redistributeViaOSPF"], true);
        assert_eq!(value["redistributeViaBGP"], false);
        assert_eq!(value["conditions"]["type"], "route-exist");
        assert_eq!(value["conditions"]["via"]["devId"], "pci:0000:00:03.00");
        assert!(value.get("_id").is_none());
    }

    #[test]
    fn dhcp_request_uses_wire_names() {
        let value = serde_json::to_value(DhcpRequest {
            interface: "0000:00:08.00".to_string(),
            range_start: "20.20.20.2".to_string(),
            range_end: "20.20.20.255".to_string(),
            dns: Some(vec!["8.8.8.8".to_string()]),
            options: Some(vec![DhcpOptionItem {
                option: Some("routers".to_string()),
                code: Some("3".to_string()),
                value: Some("20.20.20.100".to_string()),
            }]),
            mac_assign: Some(vec![DhcpMacAssign {
                host: "host1".to_string(),
                mac: "08:00:27:fd:00:00".to_string(),
                ipv4: "20.20.20.20".to_string(),
                use_host_name_as_dhcp_option: Some(true),
            }]),
            default_lease_time: Some(600.0),
            max_lease_time: None,
        })
        .unwrap();
        assert_eq!(value["interface"], "0000:00:08.00");
        assert_eq!(value["rangeStart"], "20.20.20.2");
        assert_eq!(value["rangeEnd"], "20.20.20.255");
        assert_eq!(value["macAssign"][0]["ipv4"], "20.20.20.20");
        assert_eq!(value["macAssign"][0]["useHostNameAsDhcpOption"], true);
        assert_eq!(value["defaultLeaseTime"], 600.0);
        assert!(value.get("maxLeaseTime").is_none());
    }

    #[test]
    fn static_route_parses_example_shape() {
        let parsed: StaticRoute = serde_json::from_str(
            r#"{
                "_id": "65f0000000000000000000aa",
                "destination": "10.0.0.0/24",
                "gateway": "192.168.1.1",
                "ifname": "eth0",
                "metric": "1",
                "status": "completed",
                "redistributeViaOSPF": true,
                "redistributeViaBGP": false,
                "conditions": [
                    {"destination": "5.5.5.5/5",
                     "via": {"devId": "pci:0000:00:03.00", "tunnelId": 7}}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(parsed.id.as_deref(), Some("65f0000000000000000000aa"));
        assert_eq!(parsed.redistribute_via_ospf, Some(true));
        let conditions = parsed.conditions.unwrap();
        assert_eq!(conditions[0].via.as_ref().unwrap().tunnel_id, Some(7.0));
    }

    #[test]
    fn dhcp_parses_example_shape() {
        let parsed: Dhcp = serde_json::from_str(
            r#"{
                "_id": "5e5f662f1b0eba50742b6223",
                "interface": "0000:00:08.00",
                "rangeStart": "20.20.20.2",
                "rangeEnd": "20.20.20.255",
                "dns": ["8.8.8.8", "8.8.8.4"],
                "status": "completed",
                "maxLeaseTime": 7200,
                "defaultLeaseTime": 600
            }"#,
        )
        .unwrap();
        assert_eq!(parsed.id.as_deref(), Some("5e5f662f1b0eba50742b6223"));
        assert_eq!(parsed.range_start.as_deref(), Some("20.20.20.2"));
        assert_eq!(parsed.max_lease_time, Some(7200.0));
    }

    #[test]
    fn device_routes_parse_backend_shape() {
        let parsed: DeviceRouteInformation = serde_json::from_str(
            r#"{
                "error": null,
                "deviceStatus": "connected",
                "osRoutes": [
                    {"metric": 0, "destination": "10.0.0.0/24",
                     "protocol": "static", "interface": "eth0",
                     "gateway": null, "flags": "U", "mask": "255.255.255.0"}
                ],
                "vppRoutes": [{"metric": 6}]
            }"#,
        )
        .unwrap();
        assert_eq!(parsed.device_status.as_deref(), Some("connected"));
        let os_routes = parsed.os_routes.unwrap();
        assert_eq!(os_routes[0].gateway, None);
        assert_eq!(os_routes[0].flags.as_deref(), Some("U"));
        assert_eq!(parsed.vpp_routes.unwrap()[0].metric, Some(6));
    }

    #[test]
    fn packet_traces_parse_backend_and_spec_keys() {
        // Backend shape: `traces` lines, string `deviceStatus`.
        let parsed: DevicePacketTraces = serde_json::from_str(
            r#"{"error": null, "deviceStatus": "connected", "traces": ["t1"]}"#,
        )
        .unwrap();
        assert_eq!(parsed.traces.as_deref(), Some(&["t1".to_string()][..]));
        // Spec shape: lines under `logs`.
        let parsed: DevicePacketTraces =
            serde_json::from_str(r#"{"deviceStatus": "connected", "logs": ["t2"]}"#).unwrap();
        assert_eq!(parsed.traces.as_deref(), Some(&["t2".to_string()][..]));
    }

    #[test]
    fn interface_status_parses_lte_branch() {
        let parsed: InterfaceStatus = serde_json::from_str(
            r#"{
                "error": null,
                "deviceStatus": "connected",
                "status": {"connectivity": true, "simStatus": "ready"}
            }"#,
        )
        .unwrap();
        assert_eq!(parsed.device_status, "connected");
        let lte: LteStatus = serde_json::from_value(serde_json::json!({
            "signals": {"rssi": "-70"},
            "connectivity": true,
            "packetServiceState": {},
            "hardwareInfo": {},
            "systemInfo": {},
            "simStatus": "ready",
            "defaultSettings": {},
            "phoneNumber": "",
            "pinState": {},
            "connectionState": "connected",
            "registrationNetworkState": {}
        }))
        .unwrap();
        assert!(lte.connectivity);
        assert_eq!(lte.sim_status, "ready");
        assert_eq!(parsed.status["simStatus"], "ready");
    }
}
