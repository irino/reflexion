// SPDX-License-Identifier: Apache-2.0
//! `Organizations`, `Invoices` and `Coupons` endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::{
    Billing, CouponRequest, CouponResponse, Organization, OrganizationRequest,
    OrganizationSelectRequest, OrganizationSummary,
};

impl Client {
    /// Lists the account's organizations
    /// (`GET /api/organizations`).
    ///
    /// Golden master operation: `organizationsGET`.
    pub async fn list_organizations(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<Organization>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/organizations",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates an organization (`POST /api/organizations`).
    ///
    /// Golden master operation: `organizationsPOST`. On success
    /// the backend also makes the new organization the caller's
    /// default and returns a rotated JWT, which the transport
    /// adopts automatically.
    pub async fn create_organization(
        &mut self,
        request: &OrganizationRequest,
    ) -> Result<Organization, ApiError> {
        self.request_json(reqwest::Method::POST, "/api/organizations", Some(request))
            .await
    }

    /// Selects an organization as the caller's default
    /// (`POST /api/organizations/select`).
    ///
    /// Golden master operation: `organizationsSelectPOST`.
    pub async fn select_organization(
        &mut self,
        request: &OrganizationSelectRequest,
    ) -> Result<Organization, ApiError> {
        self.request_json(
            reqwest::Method::POST,
            "/api/organizations/select",
            Some(request),
        )
        .await
    }

    /// Fetches one organization (`GET /api/organizations/{id}`).
    ///
    /// Golden master operation: `organizationsIdGET`.
    pub async fn get_organization(&mut self, id: &str) -> Result<Organization, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/organizations/{id}"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates an organization (`PUT /api/organizations/{id}`).
    ///
    /// Golden master operation: `organizationsIdPUT`.
    pub async fn update_organization(
        &mut self,
        id: &str,
        request: &OrganizationRequest,
    ) -> Result<Organization, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            &format!("/api/organizations/{id}"),
            Some(request),
        )
        .await
    }

    /// Deletes an organization (`DELETE /api/organizations/{id}`).
    ///
    /// Golden master operation: `organizationsIdDELETE`. The
    /// golden master declares 204; this backend answers 200 with
    /// an empty body. Both are accepted (the transport decodes an
    /// empty body as JSON `null`).
    pub async fn delete_organization(&mut self, id: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(
                reqwest::Method::DELETE,
                &format!("/api/organizations/{id}"),
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Fetches the organization summary (dashboard counters)
    /// (`GET /api/organizations/summary`).
    ///
    /// Golden master operation: `organizationsSummaryGET`.
    pub async fn get_organization_summary(
        &mut self,
        org: Option<&str>,
    ) -> Result<OrganizationSummary, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/organizations/summary",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches the account's billing document, with its invoices
    /// (`GET /api/invoices`).
    ///
    /// Golden master operation: `invoicesGET`. The `offsetPos`
    /// query parameter is a string per the golden master (an
    /// opaque continuation position, unlike the integer `offset`
    /// used elsewhere).
    pub async fn list_invoices(
        &mut self,
        offset_pos: Option<&str>,
        limit: Option<i64>,
    ) -> Result<Billing, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offsetPos", offset_pos);
        push_opt(&mut query, "limit", limit);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/invoices",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a coupon (`POST /api/coupons`).
    ///
    /// Golden master operation: `couponsPOST`. The response is
    /// the golden master's inline object with a single declared
    /// property, `name` ([`CouponResponse`]).
    pub async fn create_coupon(
        &mut self,
        request: &CouponRequest,
    ) -> Result<CouponResponse, ApiError> {
        self.request_json(reqwest::Method::POST, "/api/coupons", Some(request))
            .await
    }
}
