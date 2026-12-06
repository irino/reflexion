// SPDX-License-Identifier: Apache-2.0
//! `Version` and `Configuration` endpoints.

use super::Client;
use crate::error::ApiError;
use crate::models::Version;

impl Client {
    /// Fetches the backend version (`GET /api/version`).
    ///
    /// This operation has no `operationId` in the golden master.
    pub async fn get_version(&mut self) -> Result<Version, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            "/api/version",
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists the REST servers of the deployment
    /// (`GET /api/configuration/restServers`).
    ///
    /// Golden master schema: `RestServers` (an array of URL
    /// strings), returned directly.
    pub async fn get_rest_servers(&mut self) -> Result<Vec<String>, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            "/api/configuration/restServers",
            None::<&serde_json::Value>,
        )
        .await
    }
}
