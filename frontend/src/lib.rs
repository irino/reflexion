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
//! - The HTTP client and the wire models come from the shared
//!   `reflexion-api-client` crate (typed methods for the golden
//!   master's operations, plus untyped `Value` helpers for the
//!   loosely-typed collections); this crate carries no client or
//!   models of its own.
//! - [`session`] — login session persistence (local storage on the web,
//!   in-memory elsewhere).
//! - [`app`] — the Dioxus components: login, devices, organizations,
//!   tokens and members.
//! - [`editor`] — the per-field editors for the loosely-typed
//!   collections (field specs from the golden master, draft editing
//!   that preserves unmodelled fields).
//! - [`dashboard`] — the management dashboards' pure logic
//!   (world-map projection, traffic-chart scaling/downsampling).

pub mod app;
pub mod dashboard;
pub mod editor;
pub mod session;

pub use app::App;
