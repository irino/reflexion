// SPDX-License-Identifier: Apache-2.0
//! `Statistics`, `Tunnels` and `Peers` endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::{DeviceStatistics, Peer, PeersIdPUTResponse, Tunnel, TunnelsNotificationsPut};

impl Client {
    /// Fetches statistics for all devices of an organization
    /// (`GET /api/devices/statistics`).
    ///
    /// Golden master operation: `devicesStatisticsGET`.
    pub async fn get_devices_statistics(
        &mut self,
        org: Option<&str>,
        start_time: Option<i64>,
        end_time: Option<i64>,
    ) -> Result<Vec<DeviceStatistics>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "startTime", start_time);
        push_opt(&mut query, "endTime", end_time);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/devices/statistics",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches statistics for one device
    /// (`GET /api/devices/{id}/statistics`).
    ///
    /// Golden master operation: `devicesIdStatisticsGET`. `ifnum`
    /// restricts the result to one interface, when given.
    pub async fn get_device_statistics(
        &mut self,
        id: &str,
        org: Option<&str>,
        ifnum: Option<&str>,
        start_time: Option<i64>,
        end_time: Option<i64>,
    ) -> Result<Vec<DeviceStatistics>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "ifnum", ifnum);
        push_opt(&mut query, "startTime", start_time);
        push_opt(&mut query, "endTime", end_time);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/statistics"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches per-tunnel statistics for one device
    /// (`GET /api/devices/{id}/tunnelstats`).
    ///
    /// Golden master operation: `devicesIdTunnelStatisticsGET`.
    /// The `TunnelStatistics` schema declares no properties (it
    /// carries an example only), so the rows are returned untyped.
    /// `tunnelnum` restricts the result to one tunnel, when given.
    pub async fn get_device_tunnel_statistics(
        &mut self,
        id: &str,
        org: Option<&str>,
        tunnelnum: Option<&str>,
        start_time: Option<i64>,
        end_time: Option<i64>,
    ) -> Result<Vec<serde_json::Value>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "tunnelnum", tunnelnum);
        push_opt(&mut query, "startTime", start_time);
        push_opt(&mut query, "endTime", end_time);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/tunnelstats"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches health samples for one device
    /// (`GET /api/devices/{id}/health`).
    ///
    /// Golden master operation: `devicesIdHealthGET`. The
    /// `DeviceHealth` schema declares no properties (it carries an
    /// example only), so the rows are returned untyped.
    pub async fn get_device_health(
        &mut self,
        id: &str,
        org: Option<&str>,
        start_time: Option<i64>,
        end_time: Option<i64>,
    ) -> Result<Vec<serde_json::Value>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "startTime", start_time);
        push_opt(&mut query, "endTime", end_time);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/health"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists the tunnels of an organization
    /// (`GET /api/tunnels`).
    ///
    /// Golden master operation: `tunnelsGET`.
    #[allow(clippy::too_many_arguments)]
    pub async fn list_tunnels(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        sort_field: Option<&str>,
        sort_order: Option<&str>,
        filters: Option<&str>,
        response: Option<&str>,
        org: Option<&str>,
    ) -> Result<Vec<Tunnel>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "sortField", sort_field);
        push_opt(&mut query, "sortOrder", sort_order);
        push_opt(&mut query, "filters", filters);
        push_opt(&mut query, "response", response);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/tunnels",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Deletes one tunnel (`DELETE /api/tunnels/{tunnelId}`).
    ///
    /// Golden master operation: `tunnelsDELETE`. Unlike most
    /// deletes, the golden master declares a 200 response carrying
    /// the deleted `Tunnel`. The Rust backend answers 200 with an
    /// *empty* body instead, and the golden master's global note
    /// says an empty 2xx body must be treated as null — so the
    /// deleted tunnel comes back as an `Option`: `Some` when the
    /// server returns it, `None` when it does not.
    pub async fn delete_tunnel(
        &mut self,
        tunnel_id: &str,
        org: Option<&str>,
    ) -> Result<Option<Tunnel>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::DELETE,
            &format!("/api/tunnels/{tunnel_id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the tunnel notification settings
    /// (`PUT /api/tunnels/notifications`).
    ///
    /// Golden master operation: `tunnelsNotificationsPUT`. The
    /// golden master declares a 202 response with an
    /// `ApplyJobsResponse` body and a 204 response with no body;
    /// an empty body decodes as `None`. The typed
    /// `ApplyJobsResponse` model belongs to the `devices` group and
    /// does not exist in the crate yet, so the 202 body is returned
    /// untyped for now.
    pub async fn update_tunnels_notifications(
        &mut self,
        request: &TunnelsNotificationsPut,
    ) -> Result<Option<serde_json::Value>, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            "/api/tunnels/notifications",
            Some(request),
        )
        .await
    }

    /// Lists the tunnels of one device
    /// (`GET /api/devices/{id}/tunnels`).
    ///
    /// Golden master operation: `devicesIdTunnelsGET`.
    pub async fn list_device_tunnels(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<Vec<Tunnel>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/tunnels"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists the peers of an organization (`GET /api/peers`).
    ///
    /// Golden master operation: `peersGET`.
    pub async fn list_peers(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<Peer>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/peers",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a peer (`POST /api/peers`).
    ///
    /// Golden master operation: `peersPOST`. The golden master uses
    /// the `Peer` schema itself as the request body.
    pub async fn create_peer(&mut self, peer: &Peer, org: Option<&str>) -> Result<Peer, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(reqwest::Method::POST, "/api/peers", &query, Some(peer))
            .await
    }

    /// Updates one peer (`PUT /api/peers/{id}`).
    ///
    /// Golden master operation: `peersIdPUT`.
    pub async fn update_peer(
        &mut self,
        id: &str,
        peer: &Peer,
        org: Option<&str>,
    ) -> Result<PeersIdPUTResponse, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/peers/{id}"),
            &query,
            Some(peer),
        )
        .await
    }

    /// Deletes one peer (`DELETE /api/peers/{id}`).
    ///
    /// Golden master operation: `peersIdDelete`. The golden master
    /// declares a `Peer` request body on this DELETE, and it is
    /// sent as declared; the reflexion backend's handler takes no
    /// body and ignores it (see the group coverage notes).
    pub async fn delete_peer(
        &mut self,
        id: &str,
        peer: &Peer,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/peers/{id}"),
                &query,
                Some(peer),
            )
            .await?;
        Ok(())
    }
}
