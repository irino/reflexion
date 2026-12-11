// SPDX-License-Identifier: Apache-2.0
//! Models for the `Statistics`, `Tunnels` and `Peers` operation
//! groups.

use serde::{Deserialize, Serialize};

/// One row of device statistics, as returned by
/// `GET /api/devices/statistics` and
/// `GET /api/devices/{id}/statistics`.
///
/// Golden master schema: `DeviceStatistics`. The schema declares a
/// single property, `status`, as a free-form object and no
/// `required` list; the per-device statistics rows the backend
/// actually serves (`queryDeviceStats`) additionally carry the
/// rate fields below — the same shape the golden master's
/// `TunnelStatistics` example documents — so those are typed here
/// for the traffic dashboard, all optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceStatistics {
    /// Free-form status object reported for the device.
    #[serde(default)]
    pub status: Option<serde_json::Value>,
    /// Sample time (Unix seconds), on rate rows.
    #[serde(default)]
    pub time: Option<i64>,
    /// Interface the row aggregates (`"All"` when summed).
    #[serde(default)]
    pub interface: Option<String>,
    /// Received bytes per second, on rate rows.
    #[serde(default)]
    pub rx_bps: Option<f64>,
    /// Transmitted bytes per second, on rate rows.
    #[serde(default)]
    pub tx_bps: Option<f64>,
    /// Received packets per second, on rate rows.
    #[serde(default)]
    pub rx_pps: Option<f64>,
    /// Transmitted packets per second, on rate rows.
    #[serde(default)]
    pub tx_pps: Option<f64>,
}

/// A tunnel between two devices, as returned by
/// `GET /api/tunnels` and `GET /api/devices/{id}/tunnels`.
///
/// Golden master schema: `Tunnel`. The schema declares no
/// `required` list and models the device/interface/status
/// endpoints as free-form objects; those are kept as untyped JSON
/// while the scalar state fields are typed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tunnel {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id")]
    pub id: String,
    /// Tunnel number on the devices.
    #[serde(default)]
    pub num: Option<i64>,
    /// Whether the tunnel is active.
    #[serde(default, rename = "isActive")]
    pub is_active: Option<bool>,
    /// Whether the tunnel configuration was applied on device A.
    #[serde(default, rename = "deviceAconf")]
    pub device_a_conf: Option<bool>,
    /// Whether the tunnel configuration was applied on device B.
    #[serde(default, rename = "deviceBconf")]
    pub device_b_conf: Option<bool>,
    /// Document version (`__v` in the API).
    #[serde(default, rename = "__v")]
    pub version: Option<i64>,
    /// Device A endpoint document (free-form object).
    #[serde(default, rename = "deviceA")]
    pub device_a: Option<serde_json::Value>,
    /// Device B endpoint document (free-form object, nullable).
    #[serde(default, rename = "deviceB")]
    pub device_b: Option<serde_json::Value>,
    /// Interface A endpoint document (free-form object).
    #[serde(default, rename = "interfaceA")]
    pub interface_a: Option<serde_json::Value>,
    /// Interface B endpoint document (free-form object, nullable).
    #[serde(default, rename = "interfaceB")]
    pub interface_b: Option<serde_json::Value>,
    /// Interface A details (free-form object).
    #[serde(default, rename = "interfaceADetails")]
    pub interface_a_details: Option<serde_json::Value>,
    /// Interface B details (free-form object, nullable).
    #[serde(default, rename = "interfaceBDetails")]
    pub interface_b_details: Option<serde_json::Value>,
    /// Tunnel status as seen from side A (free-form object).
    #[serde(default, rename = "tunnelStatusA")]
    pub tunnel_status_a: Option<serde_json::Value>,
    /// Tunnel status as seen from side B (free-form object,
    /// nullable).
    #[serde(default, rename = "tunnelStatusB")]
    pub tunnel_status_b: Option<serde_json::Value>,
    /// Overall tunnel status (`Connected`, `Not Connected`,
    /// `Pending` or `N/A` in the golden master; kept as a string).
    #[serde(default, rename = "tunnelStatus")]
    pub tunnel_status: Option<String>,
    /// Whether the tunnel is waiting to be applied.
    #[serde(default, rename = "isPending")]
    pub is_pending: Option<bool>,
    /// Why the tunnel is pending, when it is.
    #[serde(default, rename = "pendingReason")]
    pub pending_reason: Option<String>,
}

/// Threshold pair for one tunnel notification kind.
///
/// Golden master schema: `tunnelNotificationsSchema`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelNotificationsSchema {
    /// Warning threshold.
    #[serde(
        rename = "warningThreshold",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub warning_threshold: Option<f64>,
    /// Critical threshold.
    #[serde(
        rename = "criticalThreshold",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub critical_threshold: Option<f64>,
}

/// The `notifications` object of [`TunnelsNotificationsPut`]: one
/// threshold pair per notification kind.
///
/// This is an inline object of the golden master schema
/// `TunnelsNotificationsPut` (it has no schema name of its own).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TunnelNotifications {
    /// Thresholds for the "Link/Tunnel round trip time"
    /// notification.
    #[serde(
        rename = "Link/Tunnel round trip time",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub round_trip_time: Option<TunnelNotificationsSchema>,
    /// Thresholds for the "Link/Tunnel default drop rate"
    /// notification.
    #[serde(
        rename = "Link/Tunnel default drop rate",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub default_drop_rate: Option<TunnelNotificationsSchema>,
}

/// Body of `PUT /api/tunnels/notifications`.
///
/// Golden master schema: `TunnelsNotificationsPut`. The schema
/// declares no `required` list, so every field is optional.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TunnelsNotificationsPut {
    /// Identifier of the organization the settings belong to.
    #[serde(
        rename = "organizationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub organization_id: Option<String>,
    /// Identifiers of the tunnels the settings apply to.
    #[serde(
        rename = "tunnelsList",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tunnels_list: Option<Vec<String>>,
    /// Per-kind notification thresholds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notifications: Option<TunnelNotifications>,
}

/// An IPsec peer (cloud provider) definition, used as the request
/// body of `POST /api/peers` and `PUT /api/peers/{id}` and returned
/// by the peer endpoints.
///
/// Golden master schema: `Peer`. The schema declares no `required`
/// list, so every field is optional. The enum-typed properties
/// (`PeerDhGroup`, `PeerCryptoAlg`, `PeerKeySize`, `PeerIntegAlg`,
/// `PeerProtocol` in the golden master) are kept as strings.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Peer {
    /// Backend-assigned identifier (`_id` in the API).
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Display name of the peer (cloud provider).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Type of the local identifier (`fqdn`, `ip4-addr` or
    /// `email`).
    #[serde(rename = "idType", default, skip_serializing_if = "Option::is_none")]
    pub id_type: Option<String>,
    /// Type of the remote identifier (`fqdn`, `ip4-addr` or
    /// `email`).
    #[serde(
        rename = "remoteIdType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_id_type: Option<String>,
    /// Local identifier value.
    #[serde(rename = "localId", default, skip_serializing_if = "Option::is_none")]
    pub local_id: Option<String>,
    /// Remote identifier value.
    #[serde(rename = "remoteId", default, skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    /// Pre-shared key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psk: Option<String>,
    /// Remote (public) IP address of the peer.
    #[serde(rename = "remoteIP", default, skip_serializing_if = "Option::is_none")]
    pub remote_ip: Option<String>,
    /// Additional IP addresses of the peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ips: Option<Vec<String>>,
    /// Monitoring URLs of the peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urls: Option<Vec<String>>,
    /// IKE Diffie-Hellman group (golden master schema
    /// `PeerDhGroup`).
    #[serde(
        rename = "ikeDhGroup",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ike_dh_group: Option<String>,
    /// IKE encryption algorithm (golden master schema
    /// `PeerCryptoAlg`).
    #[serde(
        rename = "ikeCryptoAlg",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ike_crypto_alg: Option<String>,
    /// IKE key size (golden master schema `PeerKeySize`; the enum
    /// values are the strings `"128"` and `"256"`).
    #[serde(
        rename = "ikeKeySize",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ike_key_size: Option<String>,
    /// IKE integrity algorithm (golden master schema
    /// `PeerIntegAlg`).
    #[serde(
        rename = "ikeIntegAlg",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ike_integ_alg: Option<String>,
    /// ESP Diffie-Hellman group (golden master schema
    /// `PeerDhGroup`).
    #[serde(
        rename = "espDhGroup",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub esp_dh_group: Option<String>,
    /// ESP encryption algorithm (golden master schema
    /// `PeerCryptoAlg`).
    #[serde(
        rename = "espCryptoAlg",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub esp_crypto_alg: Option<String>,
    /// ESP key size (golden master schema `PeerKeySize`).
    #[serde(
        rename = "espKeySize",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub esp_key_size: Option<String>,
    /// ESP integrity algorithm (golden master schema
    /// `PeerIntegAlg`).
    #[serde(
        rename = "espIntegAlg",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub esp_integ_alg: Option<String>,
    /// Session (child SA) lifetime, in seconds, as a string.
    #[serde(
        rename = "sessionLifeTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub session_life_time: Option<String>,
    /// Whether perfect forward secrecy is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pfs: Option<bool>,
    /// IKE SA lifetime, in seconds, as a string.
    #[serde(
        rename = "ikeLifeTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ike_life_time: Option<String>,
    /// Start of the local traffic-selector IP range.
    #[serde(
        rename = "localIpRangeStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_ip_range_start: Option<String>,
    /// End of the local traffic-selector IP range.
    #[serde(
        rename = "localIpRangeEnd",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_ip_range_end: Option<String>,
    /// Start of the local traffic-selector port range, as a
    /// string.
    #[serde(
        rename = "localPortRangeStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_port_range_start: Option<String>,
    /// End of the local traffic-selector port range, as a string.
    #[serde(
        rename = "localPortRangeEnd",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_port_range_end: Option<String>,
    /// Local traffic-selector protocol (golden master schema
    /// `PeerProtocol`).
    #[serde(
        rename = "localProtocol",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub local_protocol: Option<String>,
    /// Start of the remote traffic-selector IP range.
    #[serde(
        rename = "remoteIpRangeStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_ip_range_start: Option<String>,
    /// End of the remote traffic-selector IP range.
    #[serde(
        rename = "remoteIpRangeEnd",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_ip_range_end: Option<String>,
    /// Start of the remote traffic-selector port range, as a
    /// string.
    #[serde(
        rename = "remotePortRangeStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_port_range_start: Option<String>,
    /// End of the remote traffic-selector port range, as a string.
    #[serde(
        rename = "remotePortRangeEnd",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_port_range_end: Option<String>,
    /// Remote traffic-selector protocol (golden master schema
    /// `PeerProtocol`).
    #[serde(
        rename = "remoteProtocol",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_protocol: Option<String>,
}

/// Response of `PUT /api/peers/{id}`.
///
/// Golden master schema: `PeersIdPUTResponse`. Both properties are
/// required by the schema.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PeersIdPUTResponse {
    /// The peer document after the update.
    #[serde(rename = "updatedPeer")]
    pub updated_peer: Peer,
    /// Number of tunnels reconstructed as a result of the update.
    #[serde(rename = "reconstructedTunnels")]
    pub reconstructed_tunnels: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_statistics_parses_status_object() {
        let parsed: DeviceStatistics =
            serde_json::from_str(r#"{"status":{"connected":3}}"#).unwrap();
        assert_eq!(parsed.status, Some(serde_json::json!({"connected": 3})));

        let empty: DeviceStatistics = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.status, None);
        assert_eq!(empty.rx_bps, None);
    }

    #[test]
    fn device_statistics_parses_backend_rate_row() {
        // The row shape the backend's per-device statistics
        // aggregation serves (the traffic dashboard's input).
        let parsed: DeviceStatistics = serde_json::from_str(
            r#"{"time":1596904500,"interface":"All","rx_bps":1102.5,
                "tx_bps":1319.25,"rx_pps":6.0,"tx_pps":7.5}"#,
        )
        .unwrap();
        assert_eq!(parsed.time, Some(1596904500));
        assert_eq!(parsed.interface.as_deref(), Some("All"));
        assert_eq!(parsed.rx_bps, Some(1102.5));
        assert_eq!(parsed.tx_pps, Some(7.5));
    }

    #[test]
    fn tunnel_parses_full_and_sparse_shapes() {
        let full = r#"{
            "_id": "65f0000000000000000000aa",
            "num": 1,
            "isActive": true,
            "deviceAconf": true,
            "deviceBconf": false,
            "__v": 6,
            "deviceA": {"_id": "dev-a"},
            "deviceB": null,
            "interfaceA": {"name": "eth1"},
            "tunnelStatus": "Connected",
            "isPending": false,
            "pendingReason": ""
        }"#;
        let tunnel: Tunnel = serde_json::from_str(full).unwrap();
        assert_eq!(tunnel.id, "65f0000000000000000000aa");
        assert_eq!(tunnel.num, Some(1));
        assert_eq!(tunnel.is_active, Some(true));
        assert_eq!(tunnel.device_b_conf, Some(false));
        assert_eq!(tunnel.version, Some(6));
        assert_eq!(tunnel.device_a, Some(serde_json::json!({"_id": "dev-a"})));
        assert_eq!(tunnel.device_b, None);
        assert_eq!(tunnel.tunnel_status.as_deref(), Some("Connected"));

        let sparse: Tunnel = serde_json::from_str(r#"{"_id":"65f0000000000000000000bb"}"#).unwrap();
        assert_eq!(sparse.num, None);
        assert_eq!(sparse.tunnel_status, None);
    }

    #[test]
    fn tunnels_notifications_put_serializes_wire_names() {
        let request = TunnelsNotificationsPut {
            organization_id: Some("65f0000000000000000000cc".to_string()),
            tunnels_list: Some(vec!["65f0000000000000000000aa".to_string()]),
            notifications: Some(TunnelNotifications {
                round_trip_time: Some(TunnelNotificationsSchema {
                    warning_threshold: Some(100.0),
                    critical_threshold: Some(250.0),
                }),
                default_drop_rate: None,
            }),
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["organizationId"], "65f0000000000000000000cc");
        assert_eq!(value["tunnelsList"][0], "65f0000000000000000000aa");
        assert_eq!(
            value["notifications"]["Link/Tunnel round trip time"]["warningThreshold"],
            100.0
        );
        assert!(value["notifications"]
            .get("Link/Tunnel default drop rate")
            .is_none());

        let parsed: TunnelsNotificationsPut = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, request);
    }

    #[test]
    fn peer_round_trips_and_omits_unset_fields() {
        let peer = Peer {
            name: Some("Cloud Provider Name".to_string()),
            remote_ip: Some("100.100.100.100".to_string()),
            ike_dh_group: Some("modp-2048".to_string()),
            ike_key_size: Some("256".to_string()),
            pfs: Some(false),
            ..Peer::default()
        };
        let value = serde_json::to_value(&peer).unwrap();
        assert_eq!(value["name"], "Cloud Provider Name");
        assert_eq!(value["remoteIP"], "100.100.100.100");
        assert_eq!(value["ikeDhGroup"], "modp-2048");
        assert_eq!(value["ikeKeySize"], "256");
        assert_eq!(value["pfs"], false);
        assert!(value.get("_id").is_none());
        assert!(value.get("psk").is_none());

        let parsed: Peer = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, peer);
    }

    #[test]
    fn peer_parses_golden_master_example_shape() {
        let raw = r#"{
            "_id": "65f0000000000000000000dd",
            "name": "Cloud Provider Name",
            "idType": "fqdn",
            "remoteIdType": "fqdn",
            "localId": "a4bbd424b1",
            "remoteId": "100.100.100.100",
            "remoteIP": "100.100.100.100",
            "ips": ["1.1.1.1", "8.8.8.8"],
            "sessionLifeTime": "3600",
            "localPortRangeStart": "0",
            "localPortRangeEnd": "65535",
            "localProtocol": "any"
        }"#;
        let peer: Peer = serde_json::from_str(raw).unwrap();
        assert_eq!(peer.id.as_deref(), Some("65f0000000000000000000dd"));
        assert_eq!(
            peer.ips,
            Some(vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()])
        );
        assert_eq!(peer.session_life_time.as_deref(), Some("3600"));
        assert_eq!(peer.local_port_range_end.as_deref(), Some("65535"));
    }

    #[test]
    fn peers_id_put_response_parses() {
        let raw = r#"{
            "updatedPeer": {"_id": "65f0000000000000000000dd", "name": "P"},
            "reconstructedTunnels": 2
        }"#;
        let parsed: PeersIdPUTResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.updated_peer.name.as_deref(), Some("P"));
        assert_eq!(parsed.reconstructed_tunnels, 2);
    }
}
