// SPDX-License-Identifier: Apache-2.0
//! `Members` and `Accounts` endpoints.

use super::{push_opt, Client};
use crate::error::ApiError;
use crate::models::{Account, AccountRequest, AccountSelectRequest, Member, MemberRequest};

impl Client {
    /// Lists the members of the caller's default organization
    /// (`GET /api/members`).
    ///
    /// Golden master operation: `membersGET`. All query
    /// parameters are optional and omitted from the wire when
    /// `None`.
    pub async fn list_members(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
        q: Option<&str>,
        state: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Vec<Member>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        push_opt(&mut query, "q", q);
        push_opt(&mut query, "state", state);
        push_opt(&mut query, "sort", sort);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/members",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Adds a member to the default organization
    /// (`POST /api/members`), answering 201 with the created
    /// member.
    ///
    /// Golden master operation: `membersPOST`.
    pub async fn create_member(&mut self, request: &MemberRequest) -> Result<Member, ApiError> {
        self.request_json(reqwest::Method::POST, "/api/members", Some(request))
            .await
    }

    /// Fetches one member by id (`GET /api/members/{id}`).
    ///
    /// Golden master operation: `membersIdGET`. The golden
    /// master declares an array response, but the backend
    /// handler returns the single member object; the backend
    /// wins (see the BE-02 coverage notes).
    pub async fn get_member(&mut self, id: &str) -> Result<Member, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/members/{id}"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates a member (`PUT /api/members/{id}`).
    ///
    /// Golden master operation: `membersIdPUT`.
    pub async fn update_member(
        &mut self,
        id: &str,
        request: &MemberRequest,
    ) -> Result<Member, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            &format!("/api/members/{id}"),
            Some(request),
        )
        .await
    }

    /// Deletes a member (`DELETE /api/members/{id}`).
    ///
    /// Golden master operation: `membersIdDELETE`.
    pub async fn delete_member(&mut self, id: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(
                reqwest::Method::DELETE,
                &format!("/api/members/{id}"),
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Clears a member's MFA enrollment
    /// (`GET /api/members/{id}/resetMfa`).
    ///
    /// Golden master operation: `membersIdResetMfaGET`. A GET
    /// whose success carries no usable body (the golden master
    /// declares 204 no-content; the backend answers 200 with an
    /// empty JSON object).
    pub async fn reset_member_mfa(&mut self, id: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .request_json(
                reqwest::Method::GET,
                &format!("/api/members/{id}/resetMfa"),
                None::<&serde_json::Value>,
            )
            .await?;
        Ok(())
    }

    /// Fetches one of the backend's static option lists for
    /// member forms (`GET /api/members/options/{type}`).
    ///
    /// Golden master operation: `membersOptionsTypeGET`. The
    /// golden master declares `[Member]`, but the backend
    /// answers with option objects (`{"value", "label"}` pairs,
    /// e.g. for `roles` and `permissions`) that share no fields
    /// with `Member`; the backend wins, so the entries are
    /// returned untyped (see the BE-02 coverage notes).
    pub async fn get_member_options(
        &mut self,
        member_type: &str,
    ) -> Result<Vec<serde_json::Value>, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/members/options/{member_type}"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Lists the accounts visible to the logged-in user
    /// (`GET /api/accounts`).
    ///
    /// Golden master operation: `accountsGET`.
    pub async fn list_accounts(
        &mut self,
        offset: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<Account>, ApiError> {
        let mut query = Vec::new();
        push_opt(&mut query, "offset", offset);
        push_opt(&mut query, "limit", limit);
        self.request_with_query(
            reqwest::Method::GET,
            "/api/accounts",
            &query,
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Makes an account the caller's active account
    /// (`POST /api/accounts/select`), answering 201 with the
    /// selected account.
    ///
    /// Golden master operation: `accountsSelectPOST`.
    pub async fn select_account(
        &mut self,
        request: &AccountSelectRequest,
    ) -> Result<Account, ApiError> {
        self.request_json(reqwest::Method::POST, "/api/accounts/select", Some(request))
            .await
    }

    /// Fetches one account by id (`GET /api/accounts/{id}`).
    ///
    /// Golden master operation: `accountsIdGET`.
    pub async fn get_account(&mut self, id: &str) -> Result<Account, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/accounts/{id}"),
            None::<&serde_json::Value>,
        )
        .await
    }

    /// Updates an account (`PUT /api/accounts/{id}`).
    ///
    /// Golden master operation: `accountsIdPUT`.
    pub async fn update_account(
        &mut self,
        id: &str,
        request: &AccountRequest,
    ) -> Result<Account, ApiError> {
        self.request_json(
            reqwest::Method::PUT,
            &format!("/api/accounts/{id}"),
            Some(request),
        )
        .await
    }

    /// Fetches an account's subscription status
    /// (`GET /api/accounts/{id}/subscription-status`).
    ///
    /// Golden master operation: `accountsIdSubscriptionStatusGET`.
    /// The backend answers with only `isSubscriptionValid`, so
    /// the returned [`Account`] carries that field alone.
    pub async fn get_account_subscription_status(&mut self, id: &str) -> Result<Account, ApiError> {
        self.request_json(
            reqwest::Method::GET,
            &format!("/api/accounts/{id}/subscription-status"),
            None::<&serde_json::Value>,
        )
        .await
    }
}
