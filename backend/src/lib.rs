// SPDX-License-Identifier: Apache-2.0
//! reflexion backend library: configuration, storage and the HTTP
//! API of the Rust flexiWAN-compatible backend.

pub mod app;
pub mod applications;
pub mod auth;
pub mod captcha;
pub mod config;
pub mod device_api;
pub mod generic;
pub mod ikev2cert;
pub mod mail;
pub mod openapi;
pub mod resources;
pub mod secrets;
pub mod store;
pub mod syncgen;
pub mod tls;
pub mod tunnel_create;
