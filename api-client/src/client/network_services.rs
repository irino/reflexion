// SPDX-License-Identifier: Apache-2.0
//! `Path Labels`, `Link Monitors` and `VRRP` endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::network_services::{
    LinkMonitor, LinkMonitorRequest, PathLabel, PathLabelRequest, VrrpDeviceInterfacesResponse,
    VrrpGroup, VrrpGroupListItem, VrrpGroupResponse, VrrpStatusEntry,
};

impl Client {
    // -------------------------------------------------------------
    // Path labels
    // -------------------------------------------------------------

    /// Lists path labels (`GET /api/pathlabels`).
    pub async fn list_path_labels(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<PathLabel>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/pathlabels",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a path label (`POST /api/pathlabels`).
    pub async fn create_path_label(
        &mut self,
        request: &PathLabelRequest,
        org: Option<&str>,
    ) -> Result<PathLabel, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/pathlabels",
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one path label (`GET /api/pathlabels/{id}`).
    pub async fn get_path_label(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<PathLabel, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/pathlabels/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a path label (`PUT /api/pathlabels/{id}`).
    pub async fn update_path_label(
        &mut self,
        id: &str,
        request: &PathLabelRequest,
        org: Option<&str>,
    ) -> Result<PathLabel, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/pathlabels/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a path label (`DELETE /api/pathlabels/{id}`).
    pub async fn delete_path_label(&mut self, id: &str, org: Option<&str>) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/pathlabels/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    // -------------------------------------------------------------
    // Link monitors
    // -------------------------------------------------------------

    /// Lists link monitors (`GET /api/linkmonitors`).
    pub async fn list_link_monitors(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<LinkMonitor>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/linkmonitors",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a link monitor (`POST /api/linkmonitors`).
    pub async fn create_link_monitor(
        &mut self,
        request: &LinkMonitorRequest,
        org: Option<&str>,
    ) -> Result<LinkMonitor, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/linkmonitors",
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one link monitor (`GET /api/linkmonitors/{id}`).
    pub async fn get_link_monitor(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<LinkMonitor, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/linkmonitors/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a link monitor (`PUT /api/linkmonitors/{id}`).
    pub async fn update_link_monitor(
        &mut self,
        id: &str,
        request: &LinkMonitorRequest,
        org: Option<&str>,
    ) -> Result<LinkMonitor, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/linkmonitors/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a link monitor (`DELETE /api/linkmonitors/{id}`).
    pub async fn delete_link_monitor(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/linkmonitors/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    // -------------------------------------------------------------
    // VRRP
    // -------------------------------------------------------------

    /// Lists VRRP groups (`GET /api/vrrp`), optionally filtered
    /// to one device.
    pub async fn list_vrrp_groups(
        &mut self,
        org: Option<&str>,
        device_id: Option<&str>,
    ) -> Result<Vec<VrrpGroupListItem>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "deviceId", device_id);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/vrrp",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a VRRP group (`POST /api/vrrp`).
    pub async fn create_vrrp_group(
        &mut self,
        request: &VrrpGroup,
        org: Option<&str>,
    ) -> Result<VrrpGroupResponse, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(reqwest::Method::POST, "/api/vrrp", &query, Some(request))
            .await
    }

    /// Fetches the runtime status of all VRRP groups
    /// (`GET /api/vrrp/status`). This operation takes no
    /// parameters in the golden master.
    pub async fn get_vrrp_status(&mut self) -> Result<Vec<VrrpStatusEntry>, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            "/api/vrrp/status",
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches one VRRP group (`GET /api/vrrp/{id}`).
    pub async fn get_vrrp_group(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<VrrpGroup, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/vrrp/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a VRRP group (`PUT /api/vrrp/{id}`).
    pub async fn update_vrrp_group(
        &mut self,
        id: &str,
        request: &VrrpGroup,
        org: Option<&str>,
    ) -> Result<VrrpGroupResponse, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/vrrp/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a VRRP group (`DELETE /api/vrrp/{id}`).
    pub async fn delete_vrrp_group(&mut self, id: &str, org: Option<&str>) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/vrrp/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Lists the devices and interfaces that overlap a VRRP
    /// virtual IP (`GET /api/vrrp/deviceVrrpInterfaces`). The
    /// `virtual_ip` query parameter is required by the golden
    /// master.
    pub async fn list_vrrp_device_interfaces(
        &mut self,
        org: Option<&str>,
        virtual_ip: &str,
    ) -> Result<Vec<VrrpDeviceInterfacesResponse>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        query.push(("virtualIp", virtual_ip.to_string()));
        self.request_with_query(
            reqwest::Method::GET,
            "/api/vrrp/deviceVrrpInterfaces",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }
}
