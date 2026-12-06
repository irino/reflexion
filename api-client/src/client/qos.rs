// SPDX-License-Identifier: Apache-2.0
//! `QOS Policies` endpoints: QoS policies and the QoS traffic
//! map.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::{QOSPolicy, QOSPolicyList, QOSPolicyMetaData, QosPolicyRequest};

impl Client {
    /// Lists the QoS policies of an organization
    /// (`GET /api/qosPolicies`).
    ///
    /// Golden master operation: `qosPoliciesGET`.
    pub async fn list_qos_policies(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<QOSPolicy>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/qosPolicies",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a QoS policy (`POST /api/qosPolicies`).
    ///
    /// Golden master operation: `qosPoliciesPOST`.
    pub async fn create_qos_policy(
        &mut self,
        request: &QosPolicyRequest,
        org: Option<&str>,
    ) -> Result<QOSPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/qosPolicies",
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one QoS policy (`GET /api/qosPolicies/{id}`).
    ///
    /// Golden master operation: `qosPoliciesIdGET`.
    pub async fn get_qos_policy(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<QOSPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/qosPolicies/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a QoS policy (`PUT /api/qosPolicies/{id}`).
    ///
    /// Golden master operation: `qosPoliciesIdPUT`.
    pub async fn update_qos_policy(
        &mut self,
        id: &str,
        request: &QosPolicyRequest,
        org: Option<&str>,
    ) -> Result<QOSPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/qosPolicies/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a QoS policy (`DELETE /api/qosPolicies/{id}`).
    ///
    /// Golden master operation: `qosPoliciesIdDELETE`.
    pub async fn delete_qos_policy(&mut self, id: &str, org: Option<&str>) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/qosPolicies/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Lists QoS policy summaries — ids and names only
    /// (`GET /api/qosPolicies/list`).
    ///
    /// Golden master operation: `qosPoliciesListGET`.
    pub async fn list_qos_policy_summaries(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<QOSPolicyList>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/qosPolicies/list",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists QoS policy metadata, including install counters
    /// (`GET /api/qosPolicies/meta`).
    ///
    /// Golden master operation: `qosPoliciesMetaGET`. This
    /// operation takes only the `org` query parameter (no
    /// offset/limit).
    pub async fn list_qos_policy_meta(
        &mut self,
        org: Option<&str>,
    ) -> Result<Vec<QOSPolicyMetaData>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/qosPolicies/meta",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches the organization's QoS traffic map
    /// (`GET /api/qosTrafficMap`).
    ///
    /// Golden master operation: `qosTrafficMapGET`. The
    /// `QOSTrafficMap` schema declares no properties (it is a
    /// free-form map, shown by example only), so the map is
    /// returned as an untyped JSON value.
    pub async fn get_qos_traffic_map(
        &mut self,
        org: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/qosTrafficMap",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Replaces the organization's QoS traffic map
    /// (`PUT /api/qosTrafficMap`).
    ///
    /// Golden master operation: `qosTrafficMapPUT`. The
    /// `QosTrafficMapRequest` schema declares no properties (it is
    /// a free-form map, shown by example only), so the map is sent
    /// and returned as an untyped JSON value.
    pub async fn update_qos_traffic_map(
        &mut self,
        map: &serde_json::Value,
        org: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            "/api/qosTrafficMap",
            &query,
            Some(map),
        )
        .await
    }
}
