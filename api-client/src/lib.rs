// SPDX-License-Identifier: Apache-2.0
//! A Rust client for the flexiWAN-compatible Northbound API.
//!
//! The contract of record is the reflexion golden master
//! (`reference/golden-master.yaml` in the reflexion repository:
//! OpenAPI 3.0, derived from the aikonlee/fleximanage v6.5.1 API and
//! corrected against the measured behaviour of the official v6.3.37
//! and aikonlee v6.5.1 backends).
//!
//! # Hand-written, on purpose
//!
//! Every type and the whole transport are hand-written; this crate
//! contains no generated code. A Phase 1b spike (see
//! `reference/api-client-spike/FINDINGS.md` in the reflexion repository)
//! evaluated progenitor (full client generation) and typify (type
//! generation) against the golden master: both fail to generate from
//! the spec as published, and their output for the subsets that do
//! generate is tens of thousands of lines with shapes that mismatch
//! the backends' measured behaviour. The hand-written models here
//! reuse the field decisions of the Dioxus reference frontend, which
//! was verified against both real backends.
//!
//! # Coverage
//!
//! The client covers every operation of the golden master:
//! all 155 operations have a typed method on [`Client`], grouped
//! by resource in the `client` submodules. The handful of bodies
//! the golden master leaves free-form are passed through as
//! [`serde_json::Value`] and marked as such. For loosely-typed
//! collections a caller renders without modelling, the client
//! also offers the untyped [`Client::get_value`],
//! [`Client::list_values`], [`Client::create_value`],
//! [`Client::update_value`] and [`Client::delete_value`] helpers
//! (the reference frontend's generic screens and per-field editors
//! use them, sending whole edited drafts so unmodelled fields
//! survive). The full checklist,
//! including every place where the Rust backend's measured
//! behaviour diverges from the golden master and the client had
//! to choose, lives in `docs/api-client-coverage.md` in the
//! reflexion repository.
//!
//! # Behaviour notes (measured, not just specified)
//!
//! - Login returns the JWT in the `Refresh-JWT` response header; the
//!   body is only `{name, status}`. The client stores the token and
//!   also adopts rotated tokens returned by later responses. An
//!   empty `Refresh-JWT` value means "no rotation" and is ignored.
//! - Successful responses may have an empty body even where the spec
//!   declares a schema (notably DELETEs); an empty 2xx body is
//!   treated as JSON `null`.
//! - Errors are JSON documents such as `{"error": "..."}`; the
//!   client surfaces the HTTP status and the backend's message in
//!   [`ApiError::Http`].
//! - An `APIKEY` header can be configured, but note the golden
//!   master: an API key alone does not authenticate user endpoints
//!   (measured 401); the JWT is the user credential.
//!
//! # Example
//!
//! ```no_run
//! use reflexion_api_client::{Client, LoginRequest};
//!
//! # async fn run() -> Result<(), reflexion_api_client::ApiError> {
//! let mut client = Client::new("https://localhost:3443");
//! let user = client
//!     .login(&LoginRequest {
//!         username: "admin@example.com".to_string(),
//!         password: "secret".to_string(),
//!         captcha: None,
//!     })
//!     .await?;
//! println!("logged in as {}", user.name);
//! let devices = client.list_devices().await?;
//! println!("{} devices", devices.len());
//! # Ok(())
//! # }
//! ```

pub mod client;
pub mod error;
pub mod models;

pub use client::Client;
pub use error::ApiError;
pub use models::*;
