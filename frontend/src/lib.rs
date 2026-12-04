// SPDX-License-Identifier: Apache-2.0
//! reflexion frontend library.
//!
//! A [Dioxus](https://dioxuslabs.com) client for the flexiWAN-compatible
//! Northbound REST API. The same crate builds for the web (default) and for
//! the desktop (`--features desktop`), acting as the reference client for
//! the reflexion backend.
//!
//! # Layout
//!
//! - [`api`] — the HTTP client for the Northbound API, including the login
//!   flow whose JWT arrives in the `Refresh-JWT` response header.
//! - [`models`] — serde data models matching the OpenAPI golden master.
//! - [`session`] — login session persistence (local storage on the web,
//!   in-memory elsewhere).
//! - [`app`] — the Dioxus components: login, devices, organizations,
//!   tokens and members.

pub mod api;
pub mod app;
pub mod models;
pub mod session;

pub use app::App;
