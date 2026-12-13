// SPDX-License-Identifier: Apache-2.0
//! `Devices` endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::devices::DeviceStatus;
use crate::models::{
    ApplyJobsResponse, CoordsConfigs, CpuOptimization, Device, DeviceCommand, DeviceConfiguration,
    DeviceHardwareRequest, DeviceHardwareResponse, DeviceLatestVersion, DeviceRecoveryInfo,
    DeviceRequest, DeviceSendRequest, DeviceSendResponse, DeviceUpgradeRequest,
    DevicesDeleteRequest, DevicesUpgradeRequest,
};

impl Client {
    /// Deletes devices in bulk (`DELETE /api/devices`).
    ///
    /// The golden master declares 204 No Content; this backend
    /// answers 200 with an empty body. Either way the call returns
    /// `()` on success.
    pub async fn delete_devices(
        &mut self,
        request: &DevicesDeleteRequest,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                "/api/devices",
                &query,
                Some(request),
            )
            .await?;
        Ok(())
    }

    /// Fetches the latest available component versions
    /// (`GET /api/devices/latestVersions`).
    ///
    /// The golden master wraps them in a `DeviceLatestVersion`
    /// object; this backend answers the flat version map instead.
    /// [`DeviceLatestVersion`] accepts both shapes.
    pub async fn get_device_latest_versions(&mut self) -> Result<DeviceLatestVersion, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            "/api/devices/latestVersions",
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Applies a command to a set of devices
    /// (`POST /api/devices/apply`).
    ///
    /// Answers 202 with the created job ids. This backend
    /// implements the `sync` and `tunnels` methods of
    /// [`DeviceCommand`].
    pub async fn apply_devices(
        &mut self,
        command: &DeviceCommand,
        org: Option<&str>,
    ) -> Result<ApplyJobsResponse, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/devices/apply",
            &query,
            Some(command),
        )
        .await
    }

    /// Schedules an upgrade for a set of devices
    /// (`POST /api/devices/upgdSched`).
    ///
    /// The golden master declares the 201 response as a bare
    /// inline object with no named schema, so the body is returned
    /// untyped. This backend answers 202 with an empty object.
    pub async fn schedule_devices_upgrade(
        &mut self,
        request: &DevicesUpgradeRequest,
        org: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/devices/upgdSched",
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one device (`GET /api/devices/{id}`).
    ///
    /// The golden master declares an array of `Device` here, but
    /// this backend's handler answers the single device document;
    /// the client follows the backend.
    pub async fn get_device(&mut self, id: &str, org: Option<&str>) -> Result<Device, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a device (`PUT /api/devices/{id}`).
    ///
    /// The body is merged into the stored device document, so a
    /// [`DeviceRequest`] with only the changed fields is enough
    /// (approval sends `{isApproved: true}`). This backend ignores
    /// the `org` and `allowOverlapping` query parameters; they are
    /// sent for golden master compatibility.
    pub async fn update_device(
        &mut self,
        id: &str,
        request: &DeviceRequest,
        org: Option<&str>,
        allow_overlapping: Option<bool>,
    ) -> Result<Device, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "allowOverlapping", allow_overlapping);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/devices/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes one device (`DELETE /api/devices/{id}`).
    ///
    /// The golden master declares 204 No Content; this backend
    /// answers 200 with an empty body. This backend ignores the
    /// `org` and `removeVrrp` query parameters; they are sent for
    /// golden master compatibility.
    pub async fn delete_device(
        &mut self,
        id: &str,
        org: Option<&str>,
        remove_vrrp: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "removeVrrp", remove_vrrp);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/devices/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Schedules an upgrade for one device
    /// (`POST /api/devices/{id}/upgdSched`).
    ///
    /// The golden master declares the 201 response as a bare
    /// inline object with no named schema, so the body is returned
    /// untyped. This backend answers 202 with an empty object.
    pub async fn schedule_device_upgrade(
        &mut self,
        id: &str,
        request: &DeviceUpgradeRequest,
        org: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            &format!("/api/devices/{id}/upgdSched"),
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches the applied configuration of a device
    /// (`GET /api/devices/{id}/configuration`).
    ///
    /// This backend answers with the device's last applied
    /// configuration document rather than the golden master's
    /// `DeviceConfiguration` shape; see the model docs.
    pub async fn get_device_configuration(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<DeviceConfiguration, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/configuration"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches the status of a device
    /// (`GET /api/devices/{id}/status`).
    ///
    /// This backend answers `{isConnected, state, running}` rather
    /// than the golden master's `DeviceStatus` shape; see the
    /// model docs.
    pub async fn get_device_status(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<DeviceStatus, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/status"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches the recovery information of a device
    /// (`GET /api/devices/{id}/recoveryInfo`).
    ///
    /// This backend names the token field `deviceToken` instead
    /// of the golden master's `token`; [`DeviceRecoveryInfo`]
    /// accepts both.
    pub async fn get_device_recovery_info(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<DeviceRecoveryInfo, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/recoveryInfo"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates the geographic coordinates of a device
    /// (`PUT /api/devices/{id}/coords`).
    ///
    /// The `org` query parameter is required by the golden
    /// master. This backend answers with the full device document;
    /// the returned [`CoordsConfigs`] is extracted from it.
    pub async fn update_device_coords(
        &mut self,
        id: &str,
        request: &CoordsConfigs,
        org: &str,
    ) -> Result<CoordsConfigs, ApiError> {
        let query = vec![("org", org.to_string())];
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/devices/{id}/coords"),
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches the CPU optimization report of a device
    /// (`GET /api/devices/{id}/cpu-optimization`).
    ///
    /// This backend answers with the device document's stored
    /// `cpuOptimization` value rather than the golden master's
    /// `CpuOptimization` shape; see the model docs.
    pub async fn get_device_cpu_optimization(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<CpuOptimization, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/devices/{id}/cpu-optimization"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates the hardware settings of a device
    /// (`PUT /api/devices/{id}/hardware`).
    ///
    /// This backend merges the settings into the device document
    /// and answers with the full updated document rather than the
    /// golden master's `{jobId, message}` object, so both response
    /// fields come back `None` against it.
    pub async fn update_device_hardware(
        &mut self,
        id: &str,
        request: &DeviceHardwareRequest,
        org: Option<&str>,
    ) -> Result<DeviceHardwareResponse, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/devices/{id}/hardware"),
            &query,
            Some(request),
        )
        .await
    }

    /// Applies the stored configuration to one device
    /// (`POST /api/devices/{id}/apply`).
    ///
    /// The golden master declares a 202 `ApplyJobsResponse`, but
    /// this backend's handler takes no body (the command is sent
    /// for golden master compatibility and ignored) and answers
    /// 200 with the updated device document; the client follows
    /// the backend.
    pub async fn apply_device(
        &mut self,
        id: &str,
        command: &DeviceCommand,
        org: Option<&str>,
    ) -> Result<Device, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            &format!("/api/devices/{id}/apply"),
            &query,
            Some(command),
        )
        .await
    }

    /// Sends a raw job to a device agent
    /// (`POST /api/devices/{id}/send`).
    ///
    /// This backend forwards the job and answers with only the
    /// inner `message` payload of the device's reply, so the
    /// envelope fields of [`DeviceSendResponse`] come back `None`
    /// against it.
    pub async fn send_device_message(
        &mut self,
        id: &str,
        request: &DeviceSendRequest,
        org: Option<&str>,
    ) -> Result<DeviceSendResponse, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            &format!("/api/devices/{id}/send"),
            &query,
            Some(request),
        )
        .await
    }
}
