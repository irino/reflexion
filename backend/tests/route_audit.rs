// SPDX-License-Identifier: Apache-2.0
//! BE-07 route audit: mechanically proves that the backend's
//! route set equals the golden master's operation set.
//!
//! Both sets are derived mechanically, from the artifacts
//! themselves:
//!
//! - the golden-master set is parsed out of
//!   `reference/golden-master.yaml` (every `(method, path)` pair
//!   under its `paths:` section, with the document's `/api`
//!   server prefix applied);
//! - the backend set is parsed out of the `.route(...)` chain in
//!   `src/app.rs` (axum exposes no route-introspection API, so
//!   the literal route table — the single place routes are
//!   declared — is the artifact of record; the parser understands
//!   this file's idioms: bare `get(handler)` / `post(handler)`
//!   method routers, chained `.get(..).put(..).delete(..)` and
//!   `axum::routing::{put,delete}(..)` forms).
//!
//! Path parameters are normalized (`{id}`, `{tunnelId}`, … all
//! become `{}`) because the two artifacts name them
//! independently; positions must match.
//!
//! The test fails, naming the offending operations, when
//!
//! - a golden-master operation has no backend route, or
//! - the backend serves an operation outside the golden master
//!   that is not in `DELIBERATE_EXTRAS` below, or
//! - the golden master's totals move (the audit document,
//!   `docs/backend-route-audit.md`, must then be updated in the
//!   same change).
//!
//! Re-run with `cargo test --test route_audit` in this crate.

use std::collections::BTreeSet;
use std::path::PathBuf;

type Operation = (String, String);

/// Operations the backend serves deliberately outside the
/// golden master. Two belong to the agent-facing device
/// surface (Phase 4), which is not part of the user API the
/// golden master derives from; the third is the
/// reflexion-native device-token rotation (F10), which the
/// fork does not have:
///
/// - `POST /api/connect/register` — device registration; the
///   agent presents its organization token here and receives
///   its device identity.
/// - `GET /{machine_id}` — the device WebSocket channel the
///   agent connects to after registration (normalized form;
///   the declared path is `/{machine_id}`).
/// - `POST /api/devices/{id}/rotate-token` — device-token
///   rotation (Phase 6 finding F10); no fork equivalent.
const DELIBERATE_EXTRAS: [(&str, &str); 3] = [
    ("POST", "/api/connect/register"),
    ("GET", "/{}"),
    ("POST", "/api/devices/{}/rotate-token"),
];

const HTTP_METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

fn normalize_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut in_param = false;
    for ch in path.chars() {
        match ch {
            '{' => {
                in_param = true;
                out.push_str("{}");
            }
            '}' => in_param = false,
            _ if !in_param => out.push(ch),
            _ => {}
        }
    }
    out
}

fn crate_file(relative: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

/// Parses the golden master's `paths:` section into the set of
/// `(METHOD, /api-prefixed normalized path)` operations.
fn spec_operations() -> BTreeSet<Operation> {
    let text = crate_file("../reference/golden-master.yaml");
    let mut operations = BTreeSet::new();
    let mut in_paths = false;
    let mut current_path: Option<String> = None;
    for line in text.lines() {
        if !in_paths {
            if line == "paths:" {
                in_paths = true;
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            break; // the next top-level key ends the paths section
        }
        if line.starts_with("  /") && !line.starts_with("   ") && line.ends_with(':') {
            current_path = Some(line.trim().trim_end_matches(':').to_string());
            continue;
        }
        if line.starts_with("    ") && !line.starts_with("     ") {
            let key = line.trim().trim_end_matches(':');
            if HTTP_METHODS.contains(&key) {
                let path = current_path
                    .as_deref()
                    .expect("golden-master method key before any path key");
                operations.insert((key.to_uppercase(), normalize_path(&format!("/api{path}"))));
            }
        }
    }
    operations
}

/// Extracts the argument text of every `.route(...)` call in
/// `app.rs`, balancing parentheses and skipping string literals
/// and line comments.
fn route_call_arguments(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut calls = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Skip string literals and line comments while searching.
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if source[i..].starts_with(".route(") {
            let args_start = i + ".route(".len();
            let mut depth = 1usize;
            let mut j = args_start;
            let mut in_string = false;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'"' => in_string = !in_string,
                    b'\\' if in_string => j += 1,
                    b'(' if !in_string => depth += 1,
                    b')' if !in_string => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            assert_eq!(depth, 0, "unbalanced .route( call at byte {i}");
            calls.push(source[args_start..j - 1].to_string());
            i = j;
            continue;
        }
        i += 1;
    }
    calls
}

/// Parses the backend's route table from `src/app.rs` into the
/// set of `(METHOD, normalized path)` operations.
fn backend_operations() -> BTreeSet<Operation> {
    let source = crate_file("src/app.rs");
    let mut operations = BTreeSet::new();
    for args in route_call_arguments(&source) {
        // The first string literal is the path.
        let open = args.find('"').expect("route call without a path string");
        let close = args[open + 1..]
            .find('"')
            .map(|idx| open + 1 + idx)
            .expect("unterminated route path string");
        let path = &args[open + 1..close];
        // Method names appear as whole identifiers followed by
        // `(`: bare `get(handler)`, chained `.put(handler)`, or
        // `axum::routing::delete(handler)`. Handler paths such as
        // `crate::generic::delete_accesstoken` never match: the
        // identifier there is `delete_accesstoken`, not `delete`.
        let rest = &args[close + 1..];
        let mut methods = BTreeSet::new();
        let mut ident = String::new();
        for ch in rest.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ident.push(ch);
                continue;
            }
            if !ident.is_empty() {
                if ["get", "post", "put", "delete", "patch"].contains(&ident.as_str()) && ch == '('
                {
                    methods.insert(ident.to_uppercase());
                }
                ident.clear();
            }
        }
        assert!(
            !methods.is_empty(),
            "route call for {path} declares no HTTP method the audit understands: {args}"
        );
        for method in methods {
            operations.insert((method, normalize_path(path)));
        }
    }
    operations
}

fn format_operations(operations: &BTreeSet<Operation>) -> String {
    operations
        .iter()
        .map(|(method, path)| format!("  {method} {path}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn route_set_equals_golden_master() {
    let spec = spec_operations();
    let backend = backend_operations();

    // Pin the golden master's totals: if the spec is edited, the
    // audit document must be revisited in the same change.
    let spec_paths: BTreeSet<&str> = spec.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(
        spec.len(),
        155,
        "golden master operation count moved; update docs/backend-route-audit.md"
    );
    assert_eq!(
        spec_paths.len(),
        100,
        "golden master path count moved; update docs/backend-route-audit.md"
    );

    let missing: BTreeSet<Operation> = spec.difference(&backend).cloned().collect();
    assert!(
        missing.is_empty(),
        "golden-master operations with no backend route:\n{}",
        format_operations(&missing)
    );

    let expected_extras: BTreeSet<Operation> = DELIBERATE_EXTRAS
        .iter()
        .map(|(method, path)| (method.to_string(), path.to_string()))
        .collect();
    let extras: BTreeSet<Operation> = backend.difference(&spec).cloned().collect();
    assert_eq!(
        extras,
        expected_extras,
        "backend operations outside the golden master changed.\n\
         actual extras:\n{}\n\
         If a new extra is deliberate, document it in \
         docs/backend-route-audit.md and add it to DELIBERATE_EXTRAS.",
        format_operations(&extras)
    );
}
