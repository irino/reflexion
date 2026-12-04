// SPDX-License-Identifier: Apache-2.0
//! reflexion frontend binary entry point.
//!
//! The application itself lives in the library crate
//! ([`reflexion_frontend::App`]); this binary only launches it on the
//! platform selected by the enabled cargo feature (`web` by default,
//! `desktop` as an alternative).

fn main() {
    dioxus::launch(reflexion_frontend::App);
}
