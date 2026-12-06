// SPDX-License-Identifier: Apache-2.0
//! Device network sub-resource endpoints: static routes, DHCP,
//! routes, OSPF routing, interface actions/status, logs, packet
//! traces and BGP status.

use super::{push_opt, Client};
use crate::error::ApiError;
// NOTE: this module imports its types through the explicit
// module path for clarity; the flat `crate::models` re-exports
// are unambiguous since the BE-02 dedupe.
use crate::models::device_network::{
    DeviceBgpStatus, DeviceLog, DevicePacketTraces, DeviceRouteInformation, Dhcp, DhcpRequest,
    InterfaceOperationReq, InterfaceOperationResponse, InterfaceStatus, OspfConfigs, StaticRoute,
    StaticRouteRequest,
};

impl Client {
    /// Fetches the routing tables of a device
    /// (`GET /api/devices/{id}/routes`).
    ///
    /// Golden master operation: `devicesIdRoutesGET`, response
    /// schema `DeviceRouteInformation`.
    pub async fn get_device_routes(
        &mut self,
        id: &str,
        offset: Option<i64>,
        limit: Option<i64>,
    ) -> Result<DeviceRouteInformation, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/routes"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches the OSPF configuration of a device
    /// (`GET /api/devices/{id}/routing/ospf`).
    ///
    /// Golden master operation: `devicesIdRoutingOSPFGET`,
    /// response schema `OspfConfigs`.
    pub async fn get_device_ospf(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<OspfConfigs, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/routing/ospf"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the OSPF configuration of a device
    /// (`PUT /api/devices/{id}/routing/ospf`).
    ///
    /// Golden master operation: `devicesIdRoutingOSPFPUT`,
    /// request and response schema `OspfConfigs`. The `org`
    /// query parameter is required by the golden master.
    pub async fn update_device_ospf(
        &mut self,
        id: &str,
        request: &OspfConfigs,
        org: &str,
    ) -> Result<OspfConfigs, ApiError> {
        let query = vec![("org", org.to_string())];
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/devices/{id}/routing/ospf"),
            &query,
            Some(request),
        )
        .await
    }

    /// Runs an operation on a device interface
    /// (`POST /api/devices/{id}/interfaces/{interfaceId}/action`).
    ///
    /// Golden master operation: `devicesIdInterfacesIdActionPOST`,
    /// request schema `InterfaceOperationReq`, response schema
    /// `InterfaceOperationResponse`.
    pub async fn run_interface_action(
        &mut self,
        id: &str,
        interface_id: &str,
        request: &InterfaceOperationReq,
    ) -> Result<InterfaceOperationResponse, ApiError> {
        self.request_json(
            reqwest::Method::POST,
            &format!("/api/devices/{id}/interfaces/{interface_id}/action"),
            Some(request),
        )
        .await
    }

    /// Fetches the status of a device interface
    /// (`GET /api/devices/{id}/interfaces/{interfaceId}/status`).
    ///
    /// Golden master operation: `devicesIdInterfacesIdStatusGET`,
    /// response schema `InterfaceStatus`. With `get_edge_data`
    /// set, the backend asks the device live instead of answering
    /// from its cache.
    pub async fn get_interface_status(
        &mut self,
        id: &str,
        interface_id: &str,
        org: Option<&str>,
        get_edge_data: Option<bool>,
    ) -> Result<InterfaceStatus, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "getEdgeData", get_edge_data);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/interfaces/{interface_id}/status"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches log lines of a device
    /// (`GET /api/devices/{id}/logs`).
    ///
    /// Golden master operation: `devicesIdLogsGET`, response
    /// schema `DeviceLog`. `filter` selects the log source (the
    /// backend defaults to `"all"`).
    pub async fn get_device_logs(
        &mut self,
        id: &str,
        offset: Option<i64>,
        limit: Option<i64>,
        filter: Option<&str>,
    ) -> Result<DeviceLog, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "filter", filter);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/logs"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches packet traces of a device
    /// (`GET /api/devices/{id}/traces`).
    ///
    /// Golden master operation: `devicesIdPacketTracesGET`,
    /// response schema `DevicePacketTraces`. The backend defaults
    /// `packets` to 100 and `timeout` to 5 when omitted.
    pub async fn get_device_packet_traces(
        &mut self,
        id: &str,
        packets: Option<i64>,
        timeout: Option<i64>,
    ) -> Result<DevicePacketTraces, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "packets", packets);
        push_opt(&mut query, "timeout", timeout);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/traces"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches the BGP status of a device
    /// (`GET /api/devices/{id}/bgp/status`).
    ///
    /// Golden master operation: `devicesIdBgpStatusGET`, response
    /// schema `DeviceBgpStatus`. With `get_edge_data` set, the
    /// backend asks the device live instead of answering from its
    /// cache.
    pub async fn get_device_bgp_status(
        &mut self,
        id: &str,
        get_edge_data: Option<bool>,
    ) -> Result<DeviceBgpStatus, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "getEdgeData", get_edge_data);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/bgp/status"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists the static routes of a device
    /// (`GET /api/devices/{id}/staticroutes`).
    ///
    /// Golden master operation: `devicesIdStaticroutesGET`,
    /// response schema `[StaticRoute]`.
    pub async fn list_device_static_routes(
        &mut self,
        id: &str,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<StaticRoute>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/staticroutes"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a static route on a device
    /// (`POST /api/devices/{id}/staticroutes`).
    ///
    /// Golden master operation: `devicesIdStaticroutesPOST`,
    /// request schema `StaticRouteRequest`, response schema
    /// `StaticRoute`. The `org` query parameter is required by
    /// the golden master.
    pub async fn create_device_static_route(
        &mut self,
        id: &str,
        request: &StaticRouteRequest,
        org: &str,
    ) -> Result<StaticRoute, ApiError> {
        let query = vec![("org", org.to_string())];
        self.request_with_query(
            reqwest::Method::POST,
            &format!("/api/devices/{id}/staticroutes"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a static route of a device
    /// (`DELETE /api/devices/{id}/staticroutes/{route}`).
    ///
    /// Golden master operation:
    /// `devicesIdStaticroutesRouteDELETE` (204 no content).
    pub async fn delete_device_static_route(
        &mut self,
        id: &str,
        route: &str,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/devices/{id}/staticroutes/{route}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Updates a static route of a device
    /// (`PATCH /api/devices/{id}/staticroutes/{route}`).
    ///
    /// Golden master operation: `devicesIdStaticroutesRoutePATCH`,
    /// request schema `StaticRouteRequest`, response schema
    /// `StaticRoute`.
    pub async fn update_device_static_route(
        &mut self,
        id: &str,
        route: &str,
        request: &StaticRouteRequest,
        org: Option<&str>,
    ) -> Result<StaticRoute, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PATCH,
            &format!("/api/devices/{id}/staticroutes/{route}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Lists the DHCP server configurations of a device
    /// (`GET /api/devices/{id}/dhcp`).
    ///
    /// Golden master operation: `devicesIdDhcpGET`, response
    /// schema `[Dhcp]`.
    pub async fn list_device_dhcp(
        &mut self,
        id: &str,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<Dhcp>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/dhcp"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a DHCP server configuration on a device
    /// (`POST /api/devices/{id}/dhcp`).
    ///
    /// Golden master operation: `devicesIdDhcpPOST`, request
    /// schema `DhcpRequest`, response schema `Dhcp`.
    pub async fn create_device_dhcp(
        &mut self,
        id: &str,
        request: &DhcpRequest,
        org: Option<&str>,
    ) -> Result<Dhcp, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            &format!("/api/devices/{id}/dhcp"),
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one DHCP server configuration of a device
    /// (`GET /api/devices/{id}/dhcp/{dhcpId}`).
    ///
    /// Golden master operation: `devicesIdDhcpDhcpIdGET`,
    /// response schema `Dhcp`.
    pub async fn get_device_dhcp(
        &mut self,
        id: &str,
        dhcp_id: &str,
        org: Option<&str>,
    ) -> Result<Dhcp, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/dhcp/{dhcp_id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces one DHCP server configuration of a device
    /// (`PUT /api/devices/{id}/dhcp/{dhcpId}`).
    ///
    /// Golden master operation: `devicesIdDhcpDhcpIdPUT`,
    /// request schema `DhcpRequest`, response schema `Dhcp`.
    pub async fn update_device_dhcp(
        &mut self,
        id: &str,
        dhcp_id: &str,
        request: &DhcpRequest,
        org: Option<&str>,
    ) -> Result<Dhcp, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/devices/{id}/dhcp/{dhcp_id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes one DHCP server configuration of a device
    /// (`DELETE /api/devices/{id}/dhcp/{dhcpId}`).
    ///
    /// Golden master operation: `devicesIdDhcpDhcpIdDELETE`
    /// (202 no content). `force` is passed through as the
    /// golden master's string query parameter.
    pub async fn delete_device_dhcp(
        &mut self,
        id: &str,
        dhcp_id: &str,
        force: Option<&str>,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "force", force);
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/devices/{id}/dhcp/{dhcp_id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Re-applies one DHCP server configuration of a device
    /// (`PATCH /api/devices/{id}/dhcp/{dhcpId}`).
    ///
    /// Golden master operation: `devicesIdDhcpDhcpIdPATCH`,
    /// response schema `Dhcp`. The golden master declares no
    /// request body for this operation, so none is sent; the
    /// backend's handler merges a JSON body when one is present
    /// (see the BE-02 coverage notes).
    pub async fn patch_device_dhcp(
        &mut self,
        id: &str,
        dhcp_id: &str,
        org: Option<&str>,
    ) -> Result<Dhcp, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PATCH,
            &format!("/api/devices/{id}/dhcp/{dhcp_id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }
}
