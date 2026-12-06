// SPDX-License-Identifier: Apache-2.0
//! `MultiLink Policies` and `Firewall Policies` endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::policies::{
    FirewallPolicy, FirewallPolicyList, FirewallPolicyMetaData, FirewallPolicyRequest, MLPolicy,
    MLPolicyList, MLPolicyMetaData, MLPolicyRequest,
};

impl Client {
    /// Lists MultiLink policies (`GET /api/mlpolicies`).
    ///
    /// Golden master operation: `mlpoliciesGET`.
    pub async fn list_ml_policies(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<MLPolicy>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/mlpolicies",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a MultiLink policy (`POST /api/mlpolicies`).
    ///
    /// Golden master operation: `mlpoliciesPOST`.
    pub async fn create_ml_policy(
        &mut self,
        request: &MLPolicyRequest,
        org: Option<&str>,
    ) -> Result<MLPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/mlpolicies",
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one MultiLink policy (`GET /api/mlpolicies/{id}`).
    ///
    /// Golden master operation: `mlpoliciesIdGET`.
    pub async fn get_ml_policy(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<MLPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/mlpolicies/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a MultiLink policy (`PUT /api/mlpolicies/{id}`).
    ///
    /// Golden master operation: `mlpoliciesIdPUT`.
    pub async fn update_ml_policy(
        &mut self,
        id: &str,
        request: &MLPolicyRequest,
        org: Option<&str>,
    ) -> Result<MLPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/mlpolicies/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a MultiLink policy (`DELETE /api/mlpolicies/{id}`).
    ///
    /// Golden master operation: `mlpoliciesIdDELETE`.
    pub async fn delete_ml_policy(&mut self, id: &str, org: Option<&str>) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/mlpolicies/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Lists MultiLink policy summaries
    /// (`GET /api/mlpolicies/list`).
    ///
    /// Golden master operation: `mlpoliciesListGET`.
    pub async fn list_ml_policy_summaries(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<MLPolicyList>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/mlpolicies/list",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists MultiLink policies with install metadata
    /// (`GET /api/mlpolicies/meta`).
    ///
    /// Golden master operation: `mlpoliciesMetaGET`.
    pub async fn list_ml_policy_meta(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<MLPolicyMetaData>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/mlpolicies/meta",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists firewall policies (`GET /api/firewallpolicies`).
    ///
    /// Golden master operation: `firewallPoliciesGET`.
    pub async fn list_firewall_policies(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<FirewallPolicy>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/firewallpolicies",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a firewall policy (`POST /api/firewallpolicies`).
    ///
    /// Golden master operation: `firewallPoliciesPOST`.
    pub async fn create_firewall_policy(
        &mut self,
        request: &FirewallPolicyRequest,
        org: Option<&str>,
    ) -> Result<FirewallPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/firewallpolicies",
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one firewall policy
    /// (`GET /api/firewallpolicies/{id}`).
    ///
    /// Golden master operation: `firewallPoliciesIdGET`.
    pub async fn get_firewall_policy(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<FirewallPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/firewallpolicies/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a firewall policy (`PUT /api/firewallpolicies/{id}`).
    ///
    /// Golden master operation: `firewallPoliciesIdPUT`.
    pub async fn update_firewall_policy(
        &mut self,
        id: &str,
        request: &FirewallPolicyRequest,
        org: Option<&str>,
    ) -> Result<FirewallPolicy, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/firewallpolicies/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes a firewall policy
    /// (`DELETE /api/firewallpolicies/{id}`).
    ///
    /// Golden master operation: `firewallPoliciesIdDELETE`.
    pub async fn delete_firewall_policy(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/firewallpolicies/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Lists firewall policy summaries
    /// (`GET /api/firewallpolicies/list`).
    ///
    /// Golden master operation: `firewallPoliciesListGET`.
    pub async fn list_firewall_policy_summaries(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<FirewallPolicyList>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/firewallpolicies/list",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists firewall policies with install metadata
    /// (`GET /api/firewallpolicies/meta`).
    ///
    /// Golden master operation: `firewallPoliciesMetaGET`.
    pub async fn list_firewall_policy_meta(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<FirewallPolicyMetaData>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/firewallpolicies/meta",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }
}
