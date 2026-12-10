// SPDX-License-Identifier: Apache-2.0
//! Regenerates the backend's committed OpenAPI artifact
//! (BE-03). Usage, from the `backend/` directory:
//!
//! ```text
//! cargo run --bin gen-openapi -- openapi.json
//! ```
//!
//! The argument is the output path (default
//! `openapi.json`). `tests/openapi_diff.rs` fails when the
//! committed artifact no longer matches generation.

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "openapi.json".to_string());
    let rendered = reflexion_backend::openapi::render();
    std::fs::write(&path, rendered).unwrap_or_else(|err| panic!("cannot write {path}: {err}"));
    println!("wrote {path}");
}
