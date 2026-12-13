// SPDX-License-Identifier: Apache-2.0
//! BE-03: the generated-OpenAPI diff against the golden
//! master (PLAN §6 step 2).
//!
//! Four checks:
//!
//! 1. The committed artifact (`backend/openapi.json`)
//!    matches fresh generation from the handlers — regenerate
//!    with `cargo run --bin gen-openapi -- openapi.json`.
//! 2. The generated document's operation set equals the
//!    golden master's, modulo the three deliberate
//!    extras (the same set `route_audit.rs` allows).
//! 3. The generated operation set equals the literal router
//!    in `src/app.rs` (parsed the same way `route_audit.rs`
//!    parses it), so the free-form table in `src/openapi.rs`
//!    cannot drift from the router silently.
//! 4. For operations whose generated side carries a real
//!    schema (the annotated surface — see `src/openapi.rs`),
//!    the request schema shape, the primary success response
//!    schema shape, and the success status are compared
//!    against the golden master. Every mismatch must be
//!    recorded in `backend/openapi-deviations.yaml`;
//!    unrecorded mismatches fail, and deviation entries that
//!    no longer match anything (stale) also fail. Entries
//!    marked `undecided` excuse a mismatch for now but are
//!    printed loudly and must be listed in
//!    `docs/golden-master-decisions.md` (checked by the
//!    last test).
//!
//! A schema's "shape" is a canonical signature: object
//! property names (required ones marked `!`) with recursive
//! value shapes, arrays, enums, and primitive types.
//! References are expanded within their own document, so
//! component names never need to agree across the two
//! documents. A free-form schema (empty, or a bare object
//! with no properties) has shape `any`/`object` and is never
//! shape-compared: the generated side only claims what its
//! Rust types prove.

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

type Operation = (String, String);

/// Operations the backend serves deliberately outside the
/// golden master (kept in sync with `route_audit.rs`): the
/// agent-facing device surface plus device-token rotation
/// (F10).
const DELIBERATE_EXTRAS: [(&str, &str); 3] = [
    ("POST", "/api/connect/register"),
    ("GET", "/{}"),
    ("POST", "/api/devices/{}/rotate-token"),
];

const HTTP_METHODS: [&str; 5] = ["get", "post", "put", "delete", "patch"];

fn crate_file(relative: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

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

/// Converts a parsed YAML value into a JSON value, so the
/// golden master and the generated document can be walked
/// with one code path. Mapping keys are stringified
/// (response codes may parse as integers).
fn yaml_to_json(value: &serde_yaml::Value) -> Value {
    match value {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(b) => json!(*b),
        serde_yaml::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                json!(i)
            } else if let Some(u) = n.as_u64() {
                json!(u)
            } else {
                json!(n.as_f64().unwrap_or_default())
            }
        }
        serde_yaml::Value::String(s) => json!(s.clone()),
        serde_yaml::Value::Sequence(items) => {
            Value::Array(items.iter().map(yaml_to_json).collect())
        }
        serde_yaml::Value::Mapping(map) => {
            let mut object = serde_json::Map::new();
            for (key, value) in map {
                let key = match key {
                    serde_yaml::Value::String(s) => s.clone(),
                    serde_yaml::Value::Number(n) => n.to_string(),
                    serde_yaml::Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                object.insert(key, yaml_to_json(value));
            }
            Value::Object(object)
        }
        serde_yaml::Value::Tagged(tagged) => yaml_to_json(&tagged.value),
    }
}

fn golden_master() -> Value {
    let text = crate_file("../reference/golden-master.yaml");
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&text).expect("the golden master parses as YAML");
    yaml_to_json(&parsed)
}

/// Extracts `(METHOD, normalized path)` → operation object
/// from an OpenAPI document value. `prefix` is prepended to
/// every path (`/api` for both documents: their paths are
/// relative to the API root), except paths in
/// `root_paths`, which already live at the server root.
fn operations(document: &Value, root_paths: &[&str]) -> BTreeMap<Operation, Value> {
    let mut out = BTreeMap::new();
    let paths = document["paths"]
        .as_object()
        .expect("document has a paths object");
    for (path, item) in paths {
        let full = if root_paths.contains(&path.as_str()) {
            path.clone()
        } else {
            format!("/api{path}")
        };
        for method in HTTP_METHODS {
            if let Some(operation) = item.get(method) {
                out.insert(
                    (method.to_uppercase(), normalize_path(&full)),
                    operation.clone(),
                );
            }
        }
    }
    out
}

/// The canonical shape signature of a schema within its
/// own document (see the module docs).
fn shape(schema: &Value, document: &Value, depth: usize, visiting: &mut Vec<String>) -> String {
    let Some(object) = schema.as_object() else {
        return "any".to_string();
    };
    if object.is_empty() {
        return "any".to_string();
    }
    if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
        let name = reference.rsplit('/').next().unwrap_or_default().to_string();
        if depth >= 6 || visiting.contains(&name) {
            return format!("ref:{name}");
        }
        let Some(target) = document["components"]["schemas"].get(&name) else {
            return format!("ref:{name}");
        };
        visiting.push(name);
        let result = shape(target, document, depth + 1, visiting);
        visiting.pop();
        return result;
    }
    if let Some(all_of) = object.get("allOf").and_then(Value::as_array) {
        let mut parts: Vec<String> = all_of
            .iter()
            .map(|part| shape(part, document, depth + 1, visiting))
            .collect();
        parts.sort();
        return format!("allOf[{}]", parts.join(","));
    }
    for keyword in ["anyOf", "oneOf"] {
        if let Some(variants) = object.get(keyword).and_then(Value::as_array) {
            let mut parts: Vec<String> = variants
                .iter()
                .map(|part| shape(part, document, depth + 1, visiting))
                .filter(|part| part != "null")
                .collect();
            parts.sort();
            parts.dedup();
            if parts.len() == 1 {
                return parts.pop().unwrap_or_else(|| "any".to_string());
            }
            return format!("{keyword}[{}]", parts.join(","));
        }
    }
    if let Some(values) = object.get("enum").and_then(Value::as_array) {
        let mut rendered: Vec<String> = values
            .iter()
            .map(|value| match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect();
        rendered.sort();
        return format!("enum[{}]", rendered.join(","));
    }
    let mut ty = object.get("type").cloned().unwrap_or(Value::Null);
    if let Some(types) = ty.as_array() {
        let non_null: Vec<Value> = types
            .iter()
            .filter(|t| t.as_str() != Some("null"))
            .cloned()
            .collect();
        ty = if non_null.len() == 1 {
            non_null.into_iter().next().unwrap_or(Value::Null)
        } else {
            Value::Null
        };
    }
    let ty = ty.as_str().unwrap_or_default();
    if ty == "object" || object.contains_key("properties") {
        let Some(properties) = object.get("properties").and_then(Value::as_object) else {
            if let Some(item_schema) = object
                .get("additionalProperties")
                .filter(|value| value.is_object())
            {
                return format!(
                    "object{{*: {}}}",
                    shape(item_schema, document, depth + 1, visiting)
                );
            }
            return if ty.is_empty() {
                "any".to_string()
            } else {
                "object".to_string()
            };
        };
        if properties.is_empty() {
            return "object".to_string();
        }
        let required: BTreeSet<&str> = object
            .get("required")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let parts: Vec<String> = properties
            .iter()
            .map(|(name, subschema)| {
                let mark = if required.contains(name.as_str()) {
                    "!"
                } else {
                    ""
                };
                format!(
                    "{mark}{name}:{}",
                    shape(subschema, document, depth + 1, visiting)
                )
            })
            .collect();
        return format!("object{{{}}}", parts.join(","));
    }
    if ty == "array" {
        let items = object.get("items").cloned().unwrap_or(json!({}));
        return format!("array<{}>", shape(&items, document, depth + 1, visiting));
    }
    if ["string", "integer", "number", "boolean"].contains(&ty) {
        return ty.to_string();
    }
    "any".to_string()
}

fn shape_of(schema: &Value, document: &Value) -> String {
    shape(schema, document, 0, &mut Vec::new())
}

/// Whether a schema carries a real, comparable shape (not
/// free-form).
fn is_real(schema: &Value, document: &Value) -> bool {
    !matches!(shape_of(schema, document).as_str(), "any" | "object")
}

fn request_schema(operation: &Value) -> Option<Value> {
    let content = operation.get("requestBody")?.get("content")?;
    content
        .get("application/json")
        .or_else(|| content.as_object()?.values().next())?
        .get("schema")
        .cloned()
}

fn response_schema(operation: &Value, status: u16) -> Option<Value> {
    let content = operation
        .get("responses")?
        .get(status.to_string())?
        .get("content")?;
    content
        .get("application/json")
        .or_else(|| content.as_object()?.values().next())?
        .get("schema")
        .cloned()
}

fn success_status(operation: &Value) -> Option<u16> {
    operation
        .get("responses")?
        .as_object()?
        .keys()
        .filter_map(|code| code.parse::<u16>().ok())
        .filter(|code| (200..300).contains(code))
        .min()
}

/// One recorded divergence between the generated document
/// and the golden master (`backend/openapi-deviations.yaml`).
#[derive(Debug, Deserialize)]
struct Deviation {
    /// `"POST /api/users/register"` form.
    operation: String,
    /// `request`, `response`, or `status`.
    aspect: String,
    /// `deliberate` or `undecided`.
    status: String,
    /// Why the backend differs (or what the open question
    /// is, for `undecided`).
    reason: String,
}

fn deviations() -> Vec<Deviation> {
    let text = crate_file("openapi-deviations.yaml");
    serde_yaml::from_str(&text).expect("openapi-deviations.yaml parses")
}

#[test]
fn committed_artifact_matches_generation() {
    let committed = crate_file("openapi.json");
    let generated = reflexion_backend::openapi::render();
    assert_eq!(
        committed, generated,
        "backend/openapi.json is stale; regenerate with \
         `cargo run --bin gen-openapi -- openapi.json`"
    );
}

#[test]
fn operation_sets_match_golden_master() {
    let generated = reflexion_backend::openapi::build_document();
    let golden = golden_master();
    let generated_ops = operations(&generated, &["/{machine_id}"]);
    let golden_ops = operations(&golden, &[]);

    let missing: Vec<&Operation> = golden_ops
        .keys()
        .filter(|op| !generated_ops.contains_key(*op))
        .collect();
    assert!(
        missing.is_empty(),
        "golden-master operations missing from the generated document: {missing:?}"
    );
    let extras: BTreeSet<Operation> = generated_ops
        .keys()
        .filter(|op| !golden_ops.contains_key(*op))
        .cloned()
        .collect();
    let expected: BTreeSet<Operation> = DELIBERATE_EXTRAS
        .iter()
        .map(|(method, path)| (method.to_string(), path.to_string()))
        .collect();
    assert_eq!(
        extras, expected,
        "generated operations outside the golden master changed"
    );
}

/// Extracts the argument text of every `.route(...)` call
/// in `app.rs` (the same idiom `route_audit.rs` uses).
fn route_call_arguments(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut calls = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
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

fn router_operations() -> BTreeSet<Operation> {
    let source = crate_file("src/app.rs");
    let mut operations = BTreeSet::new();
    for args in route_call_arguments(&source) {
        let open = args.find('"').expect("route call without a path string");
        let close = args[open + 1..]
            .find('"')
            .map(|idx| open + 1 + idx)
            .expect("unterminated route path string");
        let path = &args[open + 1..close];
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
            "route call for {path} declares no understood HTTP method: {args}"
        );
        for method in methods {
            operations.insert((method, normalize_path(path)));
        }
    }
    operations
}

#[test]
fn generated_operations_match_router() {
    let generated = reflexion_backend::openapi::build_document();
    let generated_ops: BTreeSet<Operation> = operations(&generated, &["/{machine_id}"])
        .into_keys()
        .collect();
    let router_ops = router_operations();
    assert_eq!(
        generated_ops, router_ops,
        "the generated document and the app.rs router disagree; \
         if a route was added or moved, update src/openapi.rs \
         (annotations or FREE_FORM_OPERATIONS) in the same change"
    );
}

/// A single unrecorded (or stale-recorded) divergence.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Mismatch {
    operation: String,
    aspect: String,
    detail: String,
}

fn collect_mismatches() -> Vec<Mismatch> {
    let generated = reflexion_backend::openapi::build_document();
    let golden = golden_master();
    let generated_ops = operations(&generated, &["/{machine_id}"]);
    let golden_ops = operations(&golden, &[]);
    let mut mismatches = Vec::new();
    for (key, generated_op) in &generated_ops {
        let Some(golden_op) = golden_ops.get(key) else {
            continue; // deliberate extras are check 2's business
        };
        let label = format!("{} {}", key.0, key.1);
        let generated_request = request_schema(generated_op);
        let generated_response_status = success_status(generated_op);
        let generated_response =
            generated_response_status.and_then(|s| response_schema(generated_op, s));
        let request_annotated = generated_request
            .as_ref()
            .is_some_and(|schema| is_real(schema, &generated));
        let response_annotated = generated_response
            .as_ref()
            .is_some_and(|schema| is_real(schema, &generated));
        if !request_annotated && !response_annotated {
            continue; // free-form operation: paths/methods only
        }
        if request_annotated {
            let generated_shape = shape_of(generated_request.as_ref().unwrap(), &generated);
            match request_schema(golden_op) {
                None => mismatches.push(Mismatch {
                    operation: label.clone(),
                    aspect: "request".to_string(),
                    detail: format!(
                        "generated declares a request schema ({generated_shape}), the golden master declares none"
                    ),
                }),
                Some(golden_schema) => {
                    let golden_shape = shape_of(&golden_schema, &golden);
                    if generated_shape != golden_shape {
                        mismatches.push(Mismatch {
                            operation: label.clone(),
                            aspect: "request".to_string(),
                            detail: format!(
                                "request shapes differ:\n  generated: {generated_shape}\n  golden   : {golden_shape}"
                            ),
                        });
                    }
                }
            }
        } else if request_schema(generated_op).is_none() && request_schema(golden_op).is_some() {
            // The handler reads no body but the golden master
            // declares one: still a divergence worth a record.
            mismatches.push(Mismatch {
                operation: label.clone(),
                aspect: "request".to_string(),
                detail: "the golden master declares a request body, the backend handler reads none"
                    .to_string(),
            });
        }
        if response_annotated {
            let generated_shape = shape_of(generated_response.as_ref().unwrap(), &generated);
            match success_status(golden_op)
                .and_then(|status| response_schema(golden_op, status))
            {
                None => mismatches.push(Mismatch {
                    operation: label.clone(),
                    aspect: "response".to_string(),
                    detail: format!(
                        "generated declares a response schema ({generated_shape}), the golden master declares none"
                    ),
                }),
                Some(golden_schema) => {
                    let golden_shape = shape_of(&golden_schema, &golden);
                    if generated_shape != golden_shape {
                        mismatches.push(Mismatch {
                            operation: label.clone(),
                            aspect: "response".to_string(),
                            detail: format!(
                                "response shapes differ:\n  generated: {generated_shape}\n  golden   : {golden_shape}"
                            ),
                        });
                    }
                }
            }
        }
        if let (Some(generated_status), Some(golden_status)) =
            (generated_response_status, success_status(golden_op))
        {
            if generated_status != golden_status {
                mismatches.push(Mismatch {
                    operation: label.clone(),
                    aspect: "status".to_string(),
                    detail: format!(
                        "success status differs: generated {generated_status}, golden {golden_status}"
                    ),
                });
            }
        }
    }
    mismatches
}

#[test]
fn annotated_schema_shapes_match_golden_master() {
    let mismatches = collect_mismatches();
    let recorded = deviations();
    let mut unrecorded: Vec<&Mismatch> = Vec::new();
    let mut used: BTreeSet<(&str, &str)> = BTreeSet::new();
    for mismatch in &mismatches {
        let entry = recorded.iter().find(|deviation| {
            deviation.operation == mismatch.operation && deviation.aspect == mismatch.aspect
        });
        match entry {
            Some(deviation) => {
                used.insert((deviation.operation.as_str(), deviation.aspect.as_str()));
                if deviation.status == "undecided" {
                    eprintln!(
                        "UNDECIDED DEVIATION: {} ({}) — {}",
                        deviation.operation, deviation.aspect, deviation.reason
                    );
                }
            }
            None => unrecorded.push(mismatch),
        }
    }
    assert!(
        unrecorded.is_empty(),
        "generated-vs-golden divergences with no record in \
         backend/openapi-deviations.yaml:\n{}",
        unrecorded
            .iter()
            .map(|m| format!("  {} [{}] {}", m.operation, m.aspect, m.detail))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let stale: Vec<&Deviation> = recorded
        .iter()
        .filter(|deviation| {
            !used.contains(&(deviation.operation.as_str(), deviation.aspect.as_str()))
        })
        .collect();
    assert!(
        stale.is_empty(),
        "deviation entries in backend/openapi-deviations.yaml that no longer \
         match any divergence (remove or update them):\n{}",
        stale
            .iter()
            .map(|d| format!("  {} [{}]", d.operation, d.aspect))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn undecided_deviations_are_surfaced() {
    let recorded = deviations();
    let undecided: Vec<&Deviation> = recorded
        .iter()
        .filter(|deviation| deviation.status == "undecided")
        .collect();
    for deviation in &undecided {
        eprintln!(
            "UNDECIDED DEVIATION awaiting a maintainer decision: {} [{}] — {}",
            deviation.operation, deviation.aspect, deviation.reason
        );
    }
    // An undecided entry must also be visible in the prose
    // decisions record, not only in the machine-readable
    // file.
    let decisions = crate_file("../docs/golden-master-decisions.md");
    for deviation in &undecided {
        assert!(
            decisions.contains(&deviation.operation),
            "undecided deviation {} is not listed in docs/golden-master-decisions.md",
            deviation.operation
        );
    }
}
