// SPDX-License-Identifier: Apache-2.0
//! `Applications` (app store) and `App Identifications`
//! endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::{
    AppIdentImpCustReq, AppIdentification, Application, ApplicationOperationReq,
    InstalledAppIdentifications, PurchasedApplication,
};

impl Client {
    /// Lists the applications in the app-store catalog
    /// (`GET /api/appstore`).
    ///
    /// Golden master operation: `appstoreGET`.
    pub async fn list_appstore_applications(
        &mut self,
        filters: Option<&str>,
    ) -> Result<Vec<Application>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "filters", filters);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/appstore",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Purchases a catalog application into the organization
    /// (`POST /api/appstore/purchase/{id}`). This operation has
    /// no request body.
    ///
    /// Golden master operation: `appstorePurchaseIdPOST`.
    pub async fn purchase_application(
        &mut self,
        id: &str,
    ) -> Result<PurchasedApplication, ApiError> {
        self.request_json(
            reqwest::Method::POST,
            &format!("/api/appstore/purchase/{id}"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists the organization's purchased applications
    /// (`GET /api/appstore/purchased`).
    ///
    /// Golden master operation: `appstorePurchasedGET`.
    pub async fn list_purchased_applications(
        &mut self,
        org: Option<&str>,
        response_type: Option<&str>,
        filters: Option<&str>,
    ) -> Result<Vec<PurchasedApplication>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        push_opt(&mut query, "responseType", response_type);
        push_opt(&mut query, "filters", filters);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/appstore/purchased",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Fetches one purchased application
    /// (`GET /api/appstore/purchased/{id}`).
    ///
    /// Golden master operation: `appstorePurchasedIdGET`.
    pub async fn get_purchased_application(
        &mut self,
        id: &str,
    ) -> Result<PurchasedApplication, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/appstore/purchased/{id}"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a purchased application's configuration
    /// (`PUT /api/appstore/purchased/{id}`).
    ///
    /// Golden master operation: `appstorePurchasedIdPUT`. The
    /// request schema `PurchasedApplicationConfigurationRequest`
    /// declares no properties (`{type: object}` only), so the
    /// body is sent as an untyped JSON value.
    pub async fn update_purchased_application(
        &mut self,
        id: &str,
        configuration: &serde_json::Value,
    ) -> Result<PurchasedApplication, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            &format!("/api/appstore/purchased/{id}"),
            Some(configuration),
        )
        .await
    }

    /// Deletes a purchased application
    /// (`DELETE /api/appstore/purchased/{id}`).
    ///
    /// Golden master operation: `appstorePurchasedIdDELETE`.
    pub async fn delete_purchased_application(&mut self, id: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(
                reqwest::Method::DELETE,
                &format!("/api/appstore/purchased/{id}"),
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Fetches the status of a purchased application
    /// (`GET /api/appstore/purchased/{id}/status`).
    ///
    /// Golden master operation: `appstorePurchasedIdStatusGet`.
    /// The response is a bare inline object with no declared
    /// properties, so it is returned as an untyped JSON value
    /// (the backend answers `{"status": …}`).
    pub async fn get_purchased_application_status(
        &mut self,
        id: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/appstore/purchased/{id}/status"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Runs a lifecycle action on a purchased application
    /// (`POST /api/appstore/purchased/{id}/action`).
    ///
    /// Golden master operation: `appstorePurchasedIdActionPOST`.
    pub async fn run_purchased_application_action(
        &mut self,
        id: &str,
        request: &ApplicationOperationReq,
    ) -> Result<PurchasedApplication, ApiError> {
        self.request_json(
            reqwest::Method::POST,
            &format!("/api/appstore/purchased/{id}/action"),
            Some(request),
        )
        .await
    }

    /// Lists the organization's application identifications
    /// (`GET /api/appidentifications`).
    ///
    /// Golden master operation: `appIdentificationsGET`. The
    /// spec's response schema for this operation is malformed
    /// (an object with an `items` key); the backend returns a
    /// plain array of identifications, which is what this
    /// method returns — see the BE-02 coverage notes.
    pub async fn list_app_identifications(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<Vec<AppIdentification>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/appidentifications",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Creates a custom application identification
    /// (`POST /api/appidentifications`).
    ///
    /// Golden master operation: `appIdentificationsPOST`.
    pub async fn create_app_identification(
        &mut self,
        request: &AppIdentification,
        org: Option<&str>,
    ) -> Result<AppIdentification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::POST,
            "/api/appidentifications",
            &query,
            Some(request),
        )
        .await
    }

    /// Deletes an application identification
    /// (`DELETE /api/appidentifications/{id}`).
    ///
    /// Golden master operation: `appIdentificationsIdDELETE`.
    pub async fn delete_app_identification(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        let _: serde_json::Value = self
            .request_with_query(
                reqwest::Method::DELETE,
                &format!("/api/appidentifications/{id}"),
                &query,
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Fetches one imported application identification
    /// (`GET /api/appidentifications/imported/{id}`).
    ///
    /// Golden master operation: `appIdentificationsIdGET`.
    pub async fn get_imported_app_identification(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<AppIdentification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/appidentifications/imported/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates one imported application identification
    /// (`PUT /api/appidentifications/imported/{id}`).
    ///
    /// Golden master operation: `appIdentificationsIdPUT`.
    pub async fn update_imported_app_identification(
        &mut self,
        id: &str,
        request: &AppIdentImpCustReq,
        org: Option<&str>,
    ) -> Result<AppIdentification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/appidentifications/imported/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches one custom application identification
    /// (`GET /api/appidentifications/custom/{id}`).
    ///
    /// Golden master operation: `appIdentificationsCustomIdGET`.
    pub async fn get_custom_app_identification(
        &mut self,
        id: &str,
        org: Option<&str>,
    ) -> Result<AppIdentification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            &format!("/api/appidentifications/custom/{id}"),
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates one custom application identification
    /// (`PUT /api/appidentifications/custom/{id}`).
    ///
    /// Golden master operation: `appIdentificationsCustomIdPUT`.
    pub async fn update_custom_app_identification(
        &mut self,
        id: &str,
        request: &AppIdentification,
        org: Option<&str>,
    ) -> Result<AppIdentification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/appidentifications/custom/{id}"),
            &query,
            Some(request),
        )
        .await
    }

    /// Resets one imported application identification to its
    /// defaults (`PUT /api/appidentifications/imported/{id}/reset`).
    ///
    /// Golden master operation: `appIdentificationsIdResetPUT`.
    /// The backend ignores the request body (it only clears the
    /// document's `modified` flag), but the body is sent as the
    /// spec requires.
    pub async fn reset_imported_app_identification(
        &mut self,
        id: &str,
        request: &AppIdentification,
        org: Option<&str>,
    ) -> Result<AppIdentification, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::PUT,
            &format!("/api/appidentifications/imported/{id}/reset"),
            &query,
            Some(request),
        )
        .await
    }

    /// Fetches the summary of application identifications
    /// installed on the organization's devices
    /// (`GET /api/appidentifications/installed`).
    ///
    /// Golden master operation: `appIdentificationsInstalledGET`.
    pub async fn list_installed_app_identifications(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        org: Option<&str>,
    ) -> Result<InstalledAppIdentifications, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "org", org);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/appidentifications/installed",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }
}
