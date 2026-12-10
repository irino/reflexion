// SPDX-License-Identifier: Apache-2.0
//! Per-field editors for the loosely-typed collections (FE-02).
//!
//! The collections the reference UI used to show as a name list with a
//! raw-JSON detail (path-selection / QoS / firewall policies, IPsec
//! peers, application identifications, VRRP groups, jobs, the app
//! store, invoices) each get a field editor whose modelled fields are
//! derived from the golden master schemas (`reference/golden-master.yaml`
//! in the reflexion repository): field names, scalar types, enum
//! values and required markers mirror the spec.
//!
//! # Form-over-JSON safety
//!
//! An edit operates on a **draft**: a clone of the whole document as
//! fetched. Form controls mutate only the paths they model, so fields
//! the editor does not model — the backend is permissive generic CRUD
//! for most of these collections, and documents routinely carry more
//! than the spec declares — survive an edit round-trip verbatim.
//! Losing them would be data loss, not a cosmetic issue; the tests in
//! this module pin the preservation per collection. The raw-JSON view
//! remains available as an advanced fallback, and where the golden
//! master itself declares a free-form object (QoS `outbound`/`inbound`,
//! ML/firewall `classification`, a purchased application's
//! `configuration`, job payloads) that subtree is edited as JSON inside
//! the structured form — a structured subset plus the fallback, never
//! an invented schema.
//!
//! Validation is deliberately not stricter than the backend's
//! acceptance: required markers are shown, but saving is always
//! attempted and backend errors are surfaced as-is. The only local
//! errors are unparseable control input (a non-number in a number
//! field, invalid JSON in a JSON field), which leaves the draft
//! untouched.

use serde_json::{json, Map, Value};

/// One modelled field of a collection document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldSpec {
    /// Wire (JSON) key.
    pub key: &'static str,
    /// Form label.
    pub label: &'static str,
    /// Control / value kind.
    pub kind: FieldKind,
    /// The golden master marks the field required (shown as `*`;
    /// saving is still attempted — the backend decides).
    pub required: bool,
}

/// The control a field is edited with, and how its text form converts
/// back into a JSON value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldKind {
    /// Free text.
    Text,
    /// A JSON number (integer when it parses as one).
    Number,
    /// Tri-state: unset / true / false.
    Bool,
    /// One of the spec's enum values; a current value outside the
    /// enum is kept as an extra option rather than rewritten.
    Enum(&'static [&'static str]),
    /// An array of strings, one per line.
    StringList,
    /// A free-form subtree edited as JSON text.
    Json,
    /// A nested object with modelled fields.
    Object(&'static [FieldSpec]),
    /// An array of objects with modelled fields (add/remove rows).
    ObjectList(&'static [FieldSpec]),
}

const fn text(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Text,
        required: false,
    }
}

const fn req_text(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Text,
        required: true,
    }
}

const fn number(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Number,
        required: false,
    }
}

const fn req_number(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Number,
        required: true,
    }
}

const fn boolean(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Bool,
        required: false,
    }
}

const fn req_bool(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Bool,
        required: true,
    }
}

const fn enumeration(
    key: &'static str,
    label: &'static str,
    values: &'static [&'static str],
) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Enum(values),
        required: false,
    }
}

const fn req_enum(
    key: &'static str,
    label: &'static str,
    values: &'static [&'static str],
) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Enum(values),
        required: true,
    }
}

const fn string_list(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::StringList,
        required: false,
    }
}

const fn json_field(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Json,
        required: false,
    }
}

const fn req_json(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec {
        key,
        label,
        kind: FieldKind::Json,
        required: true,
    }
}

/// The loosely-typed collections with a field editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    /// IPsec peers (`/api/peers`, golden master `Peer`).
    Peers,
    /// Device jobs (`/api/jobs`, `Job`; read-only — the API has no
    /// create/update for jobs).
    Jobs,
    /// Path selection policies (`/api/mlpolicies`, `MLPolicyRequest`).
    MlPolicies,
    /// Firewall policies (`/api/firewallpolicies`,
    /// `FirewallPolicyRequest`).
    FirewallPolicies,
    /// QoS policies (`/api/qosPolicies`, `QosPolicyRequest`).
    QosPolicies,
    /// Application identifications (`/api/appidentifications`,
    /// `AppIdentification`).
    AppIdentifications,
    /// VRRP groups (`/api/vrrp`, `VrrpGroup`).
    Vrrp,
    /// App store catalog (`/api/appstore`, `Application`; read-only
    /// plus purchase — the catalog is not operator-edited).
    AppStore,
    /// Purchased applications (`/api/appstore/purchased`,
    /// `PurchasedApplication`; the `configuration` object is the
    /// editable part).
    PurchasedApps,
    /// Invoices (`/api/invoices`, `Invoice`; read-only — billing
    /// records are not operator-edited).
    Invoices,
}

/// How a collection's documents may be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    /// Create and update through the collection endpoint.
    CreateUpdate,
    /// Update only (creation happens elsewhere, e.g. purchase).
    UpdateOnly,
    /// No write endpoint in the golden master; per-field detail only.
    ReadOnly,
}

const ID_TYPES: &[&str] = &["fqdn", "ip4-addr", "email"];
const DH_GROUPS: &[&str] = &[
    "none",
    "modp-768",
    "modp-1024",
    "modp-1536",
    "modp-2048",
    "modp-3072",
    "modp-4096",
    "modp-6144",
    "modp-8192",
    "ecp-256",
    "ecp-384",
    "ecp-521",
    "modp-1024-160",
    "modp-2048-224",
    "modp-2048-256",
    "ecp-192",
];
const CRYPTO_ALGS: &[&str] = &[
    "des-iv64",
    "des",
    "3des",
    "rc5",
    "idea",
    "cast",
    "blowfish",
    "3idea",
    "des-iv32",
    "null",
    "aes-cbc",
    "aes-ctr",
    "aes-gcm-16",
];
const KEY_SIZES: &[&str] = &["128", "256"];
const INTEG_ALGS: &[&str] = &[
    "none",
    "md5-96",
    "sha1-96",
    "des-mac",
    "kpdk-md5",
    "aes-xcbc-96",
    "md5-128",
    "sha1-160",
    "cmac-96",
    "aes-128-gmac",
    "aes-192-gmac",
    "aes-256-gmac",
    "hmac-sha2-256-128",
    "hmac-sha2-384-192",
    "hmac-sha2-512-256",
];
const PEER_PROTOCOLS: &[&str] = &["any", "icmp", "tcp", "udp"];

const PEER_FIELDS: &[FieldSpec] = &[
    text("name", "Name"),
    enumeration("idType", "Local ID type", ID_TYPES),
    text("localId", "Local ID"),
    enumeration("remoteIdType", "Remote ID type", ID_TYPES),
    text("remoteId", "Remote ID"),
    text("psk", "Pre-shared key"),
    text("remoteIP", "Remote IP"),
    string_list("ips", "IPs (one per line)"),
    string_list("urls", "URLs (one per line)"),
    enumeration("ikeDhGroup", "IKE DH group", DH_GROUPS),
    enumeration("ikeCryptoAlg", "IKE crypto algorithm", CRYPTO_ALGS),
    enumeration("ikeKeySize", "IKE key size", KEY_SIZES),
    enumeration("ikeIntegAlg", "IKE integrity algorithm", INTEG_ALGS),
    enumeration("espDhGroup", "ESP DH group", DH_GROUPS),
    enumeration("espCryptoAlg", "ESP crypto algorithm", CRYPTO_ALGS),
    enumeration("espKeySize", "ESP key size", KEY_SIZES),
    enumeration("espIntegAlg", "ESP integrity algorithm", INTEG_ALGS),
    text("ikeLifeTime", "IKE lifetime"),
    text("sessionLifeTime", "Session lifetime"),
    boolean("pfs", "PFS"),
    text("localIpRangeStart", "Local IP range start"),
    text("localIpRangeEnd", "Local IP range end"),
    text("localPortRangeStart", "Local port range start"),
    text("localPortRangeEnd", "Local port range end"),
    enumeration("localProtocol", "Local protocol", PEER_PROTOCOLS),
    text("remoteIpRangeStart", "Remote IP range start"),
    text("remoteIpRangeEnd", "Remote IP range end"),
    text("remotePortRangeStart", "Remote port range start"),
    text("remotePortRangeEnd", "Remote port range end"),
    enumeration("remoteProtocol", "Remote protocol", PEER_PROTOCOLS),
];

const JOB_FIELDS: &[FieldSpec] = &[
    text("type", "Type"),
    number("priority", "Priority"),
    text("state", "State"),
    text("progress", "Progress"),
    text("created_at", "Created at"),
    json_field("data", "Data (JSON)"),
    json_field("result", "Result (JSON)"),
    json_field("error", "Error (JSON)"),
    json_field("attempts", "Attempts (JSON)"),
];

const LINK_ORDER: &[&str] = &["priority", "load-balancing", "link-quality"];

const ML_LINK_FIELDS: &[FieldSpec] = &[
    string_list("pathlabels", "Path labels (one per line)"),
    enumeration("order", "Group order", LINK_ORDER),
];

const ML_ACTION_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        key: "links",
        label: "Link groups",
        kind: FieldKind::ObjectList(ML_LINK_FIELDS),
        required: true,
    },
    req_enum("order", "Selection order", LINK_ORDER),
    req_enum("fallback", "Fallback", &["drop", "by-destination"]),
];

const ML_RULE_FIELDS: &[FieldSpec] = &[
    req_text("name", "Rule name"),
    req_number("priority", "Priority"),
    req_bool("enabled", "Enabled"),
    // `MLClassification` is an anyOf of prefix/application/category
    // objects whose inner shapes the spec leaves free-form.
    req_json("classification", "Classification (JSON)"),
    FieldSpec {
        key: "action",
        label: "Action",
        kind: FieldKind::Object(ML_ACTION_FIELDS),
        required: true,
    },
];

const ML_POLICY_FIELDS: &[FieldSpec] = &[
    req_text("name", "Name"),
    req_text("description", "Description"),
    boolean("applyOnWan", "Apply on WAN"),
    boolean("overrideDefaultRoute", "Override default route"),
    FieldSpec {
        key: "rules",
        label: "Rules",
        kind: FieldKind::ObjectList(ML_RULE_FIELDS),
        required: true,
    },
];

const FW_CLASSIFICATION_FIELDS: &[FieldSpec] = &[
    json_field("source", "Source (JSON)"),
    json_field("destination", "Destination (JSON)"),
];

const FW_RULE_FIELDS: &[FieldSpec] = &[
    text("description", "Description"),
    req_number("priority", "Priority"),
    req_bool("enabled", "Enabled"),
    req_enum("direction", "Direction", &["inbound", "outbound", "lanNat"]),
    enumeration(
        "inbound",
        "Inbound kind",
        &["edgeAccess", "portForward", "nat1to1"],
    ),
    req_enum("action", "Action", &["allow", "deny"]),
    text("internalIP", "Internal IP"),
    text("internalPortStart", "Internal port start"),
    string_list("interfaces", "Interfaces (one per line)"),
    FieldSpec {
        key: "classification",
        label: "Classification",
        kind: FieldKind::Object(FW_CLASSIFICATION_FIELDS),
        required: true,
    },
];

const FW_POLICY_FIELDS: &[FieldSpec] = &[
    req_text("name", "Name"),
    text("description", "Description"),
    boolean("isDefault", "Default policy"),
    FieldSpec {
        key: "rules",
        label: "Rules",
        kind: FieldKind::ObjectList(FW_RULE_FIELDS),
        required: true,
    },
];

const QOS_POLICY_FIELDS: &[FieldSpec] = &[
    req_text("name", "Name"),
    text("description", "Description"),
    boolean("advanced", "Advanced"),
    // `outbound` / `inbound` are declared as bare objects in the
    // golden master; `rules` is required by the request schema but
    // has no declared shape at all. All three are free-form JSON.
    json_field("outbound", "Outbound (JSON)"),
    json_field("inbound", "Inbound (JSON)"),
    req_json("rules", "Rules (JSON)"),
];

const APP_ID_RULE_FIELDS: &[FieldSpec] = &[
    text("ip", "IP / range"),
    text("ports", "Ports"),
    enumeration("protocol", "Protocol", &["tcp", "udp"]),
];

const APP_ID_FIELDS: &[FieldSpec] = &[
    text("name", "Name"),
    text("description", "Description"),
    text("category", "Category"),
    text("serviceClass", "Service class"),
    enumeration("importance", "Importance", &["high", "medium", "low"]),
    FieldSpec {
        key: "rules",
        label: "Rules",
        kind: FieldKind::ObjectList(APP_ID_RULE_FIELDS),
        required: false,
    },
];

const VRRP_DEVICE_FIELDS: &[FieldSpec] = &[
    text("device", "Device"),
    text("interface", "Interface"),
    number("priority", "Priority (1-255)"),
    string_list(
        "trackInterfacesMandatory",
        "Mandatory tracked interfaces (one per line)",
    ),
    string_list(
        "trackInterfacesOptional",
        "Optional tracked interfaces (one per line)",
    ),
];

const VRRP_FIELDS: &[FieldSpec] = &[
    text("name", "Name"),
    number("virtualRouterId", "Virtual router ID (1-255)"),
    text("virtualIp", "Virtual IP"),
    boolean("preemption", "Preemption"),
    boolean("acceptMode", "Accept mode"),
    FieldSpec {
        key: "devices",
        label: "Devices",
        kind: FieldKind::ObjectList(VRRP_DEVICE_FIELDS),
        required: false,
    },
];

const APP_VERSION_FIELDS: &[FieldSpec] = &[
    text("version", "Version"),
    json_field("components", "Components (JSON)"),
];

const APP_STORE_FIELDS: &[FieldSpec] = &[
    text("name", "Name"),
    text("creator", "Creator"),
    number("cost", "Cost"),
    text("description", "Description"),
    text("identifier", "Identifier"),
    FieldSpec {
        key: "versions",
        label: "Versions",
        kind: FieldKind::ObjectList(APP_VERSION_FIELDS),
        required: false,
    },
];

const PURCHASED_FIELDS: &[FieldSpec] = &[
    text("app", "Application"),
    text("org", "Organization"),
    text("installedVersion", "Installed version"),
    // The update body is the free-form configuration object.
    json_field("configuration", "Configuration (JSON)"),
];

const INVOICE_FIELDS: &[FieldSpec] = &[
    text("type", "Type"),
    text("payment_method", "Payment method"),
    number("amount", "Amount"),
    text("base_currency_code", "Currency"),
    text("status", "Status"),
    number("date", "Date (epoch)"),
];

impl Collection {
    /// The modelled fields of this collection, from the golden master.
    pub fn fields(self) -> &'static [FieldSpec] {
        match self {
            Collection::Peers => PEER_FIELDS,
            Collection::Jobs => JOB_FIELDS,
            Collection::MlPolicies => ML_POLICY_FIELDS,
            Collection::FirewallPolicies => FW_POLICY_FIELDS,
            Collection::QosPolicies => QOS_POLICY_FIELDS,
            Collection::AppIdentifications => APP_ID_FIELDS,
            Collection::Vrrp => VRRP_FIELDS,
            Collection::AppStore => APP_STORE_FIELDS,
            Collection::PurchasedApps => PURCHASED_FIELDS,
            Collection::Invoices => INVOICE_FIELDS,
        }
    }

    /// List endpoint (full `/api/...` path).
    pub fn path(self) -> &'static str {
        match self {
            Collection::Peers => "/api/peers",
            Collection::Jobs => "/api/jobs",
            Collection::MlPolicies => "/api/mlpolicies",
            Collection::FirewallPolicies => "/api/firewallpolicies",
            Collection::QosPolicies => "/api/qosPolicies",
            Collection::AppIdentifications => "/api/appidentifications",
            Collection::Vrrp => "/api/vrrp",
            Collection::AppStore => "/api/appstore",
            Collection::PurchasedApps => "/api/appstore/purchased",
            Collection::Invoices => "/api/invoices",
        }
    }

    /// Whether and how documents of this collection can be written.
    pub fn write_mode(self) -> WriteMode {
        match self {
            Collection::Peers
            | Collection::MlPolicies
            | Collection::FirewallPolicies
            | Collection::QosPolicies
            | Collection::AppIdentifications
            | Collection::Vrrp => WriteMode::CreateUpdate,
            Collection::PurchasedApps => WriteMode::UpdateOnly,
            Collection::Jobs | Collection::AppStore | Collection::Invoices => WriteMode::ReadOnly,
        }
    }

    /// Whether an existing document's field is editable. Imported
    /// application identifications accept only the customization
    /// triple (`AppIdentImpCustReq`: category / serviceClass /
    /// importance) and a purchased application only its
    /// `configuration`; everything else is shown read-only.
    pub fn field_editable(self, doc: &Value, key: &str) -> bool {
        match self {
            Collection::AppIdentifications
                if doc.get("kind").and_then(Value::as_str) == Some("imported") =>
            {
                matches!(key, "category" | "serviceClass" | "importance")
            }
            Collection::PurchasedApps => key == "configuration",
            _ => self.write_mode() != WriteMode::ReadOnly,
        }
    }
}

/// One step of a path into a draft document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSeg {
    /// Object key.
    Key(String),
    /// Array index.
    Index(usize),
}

impl PathSeg {
    /// A key segment from a field spec.
    pub fn key(key: &str) -> Self {
        PathSeg::Key(key.to_string())
    }
}

/// Reads the value at `path` in `doc`, if present.
pub fn get_path<'a>(doc: &'a Value, path: &[PathSeg]) -> Option<&'a Value> {
    let mut current = doc;
    for seg in path {
        current = match seg {
            PathSeg::Key(key) => current.get(key)?,
            PathSeg::Index(index) => current.get(index)?,
        };
    }
    Some(current)
}

/// The text a control shows for the current value of a field. An
/// absent or `null` value shows as empty (unset); a value of an
/// unexpected shape shows as its JSON form so nothing is hidden.
pub fn field_text(value: Option<&Value>, kind: FieldKind) -> String {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return String::new();
    };
    match kind {
        FieldKind::Text | FieldKind::Enum(_) => value
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| value.to_string()),
        FieldKind::Number => value
            .as_number()
            .map(ToString::to_string)
            .unwrap_or_else(|| value.to_string()),
        FieldKind::Bool => match value.as_bool() {
            Some(true) => "true".to_string(),
            Some(false) => "false".to_string(),
            None => value.to_string(),
        },
        FieldKind::StringList => match value.as_array() {
            Some(items) if items.iter().all(Value::is_string) => items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
            _ => serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()),
        },
        FieldKind::Json | FieldKind::Object(_) | FieldKind::ObjectList(_) => {
            serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
        }
    }
}

/// Whether a string-list field's current value can be edited as lines
/// (absent, or an array of strings). A differently-shaped value is
/// edited through the JSON fallback instead of being flattened.
pub fn string_list_editable(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::Array(items)) => items.iter().all(Value::is_string),
        Some(_) => false,
    }
}

/// Converts control text back into a JSON value for `kind`. Empty
/// text means unset (`Ok(None)`, the key is removed). Unparseable
/// input is an error and must leave the draft untouched.
pub fn parse_field_text(kind: FieldKind, text: &str) -> Result<Option<Value>, String> {
    let trimmed = text.trim();
    match kind {
        FieldKind::Text | FieldKind::Enum(_) => {
            if text.is_empty() {
                Ok(None)
            } else {
                Ok(Some(Value::String(text.to_string())))
            }
        }
        FieldKind::Number => {
            if trimmed.is_empty() {
                return Ok(None);
            }
            if let Ok(int) = trimmed.parse::<i64>() {
                return Ok(Some(json!(int)));
            }
            match trimmed.parse::<f64>() {
                Ok(float) if float.is_finite() => Ok(Some(json!(float))),
                _ => Err(format!("not a number: {trimmed}")),
            }
        }
        FieldKind::Bool => match trimmed {
            "" => Ok(None),
            "true" => Ok(Some(Value::Bool(true))),
            "false" => Ok(Some(Value::Bool(false))),
            other => Err(format!("not a boolean: {other}")),
        },
        FieldKind::StringList => {
            let items: Vec<Value> = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| Value::String(line.to_string()))
                .collect();
            if items.is_empty() {
                Ok(None)
            } else {
                Ok(Some(Value::Array(items)))
            }
        }
        FieldKind::Json | FieldKind::Object(_) | FieldKind::ObjectList(_) => {
            if trimmed.is_empty() {
                return Ok(None);
            }
            serde_json::from_str(trimmed)
                .map(Some)
                .map_err(|error| format!("invalid JSON: {error}"))
        }
    }
}

/// Sets (or, for unset text, removes) the modelled field at `path` in
/// the draft. Intermediate objects are created as needed; nothing
/// outside `path` is touched, which is what preserves unmodelled
/// fields verbatim.
pub fn set_field(
    draft: &mut Value,
    path: &[PathSeg],
    kind: FieldKind,
    text: &str,
) -> Result<(), String> {
    let parsed = parse_field_text(kind, text)?;
    set_value(draft, path, parsed);
    Ok(())
}

/// Sets or removes the value at `path`, creating intermediate objects
/// (and padding arrays with empty objects) as needed.
pub fn set_value(draft: &mut Value, path: &[PathSeg], value: Option<Value>) {
    let Some((last, parents)) = path.split_last() else {
        if let Some(value) = value {
            *draft = value;
        }
        return;
    };
    let mut current = draft;
    for seg in parents {
        current = descend(current, seg);
    }
    match (last, value) {
        (PathSeg::Key(key), Some(value)) => {
            if !current.is_object() {
                *current = Value::Object(Map::new());
            }
            current
                .as_object_mut()
                .expect("object just ensured")
                .insert(key.clone(), value);
        }
        (PathSeg::Key(key), None) => {
            if let Some(object) = current.as_object_mut() {
                object.remove(key);
            }
        }
        (PathSeg::Index(index), Some(value)) => {
            if !current.is_array() {
                *current = Value::Array(Vec::new());
            }
            let array = current.as_array_mut().expect("array just ensured");
            while array.len() <= *index {
                array.push(Value::Object(Map::new()));
            }
            array[*index] = value;
        }
        (PathSeg::Index(index), None) => {
            if let Some(array) = current.as_array_mut() {
                if *index < array.len() {
                    array.remove(*index);
                }
            }
        }
    }
}

/// Steps into `current` at `seg`, creating the container the segment
/// needs when the existing value is absent or of the wrong shape.
/// (A wrong-shaped modelled subtree is the operator's to replace via
/// the form or the JSON fallback; unmodelled siblings are untouched.)
fn descend<'a>(current: &'a mut Value, seg: &PathSeg) -> &'a mut Value {
    match seg {
        PathSeg::Key(key) => {
            if !current.is_object() {
                *current = Value::Object(Map::new());
            }
            current
                .as_object_mut()
                .expect("object just ensured")
                .entry(key.clone())
                .or_insert_with(|| Value::Object(Map::new()))
        }
        PathSeg::Index(index) => {
            if !current.is_array() {
                *current = Value::Array(Vec::new());
            }
            let array = current.as_array_mut().expect("array just ensured");
            while array.len() <= *index {
                array.push(Value::Object(Map::new()));
            }
            &mut array[*index]
        }
    }
}

/// Appends an empty row to the object list at `path`.
pub fn add_row(draft: &mut Value, path: &[PathSeg]) {
    let mut current = draft;
    for seg in path {
        current = descend(current, seg);
    }
    if !current.is_array() {
        *current = Value::Array(Vec::new());
    }
    current
        .as_array_mut()
        .expect("array just ensured")
        .push(Value::Object(Map::new()));
}

/// Removes row `index` from the object list at `path`, if present.
/// The row's unmodelled fields go with it — removing a row is the
/// operator's explicit act, unlike an edit round-trip.
pub fn remove_row(draft: &mut Value, path: &[PathSeg], index: usize) {
    if let Some(array) = get_path_mut(draft, path).and_then(Value::as_array_mut) {
        if index < array.len() {
            array.remove(index);
        }
    }
}

fn get_path_mut<'a>(doc: &'a mut Value, path: &[PathSeg]) -> Option<&'a mut Value> {
    let mut current = doc;
    for seg in path {
        current = match seg {
            PathSeg::Key(key) => current.get_mut(key)?,
            PathSeg::Index(index) => current.get_mut(index)?,
        };
    }
    Some(current)
}

/// A write request ready to send through the api-client.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteTarget {
    /// `true` for POST (create), `false` for PUT (update).
    pub create: bool,
    /// Full `/api/...` path.
    pub path: String,
    /// Request body.
    pub body: Value,
}

/// Computes where a draft is saved. `id` is `None` for a creation.
///
/// Most collections take the whole draft (the backend merges it over
/// the stored document, so unmodelled fields are preserved twice
/// over). The exceptions follow the golden master: an imported
/// application identification accepts only its customization triple,
/// and a purchased application only its `configuration` object.
pub fn write_target(
    collection: Collection,
    draft: &Value,
    id: Option<&str>,
) -> Option<WriteTarget> {
    match (collection.write_mode(), id) {
        (WriteMode::ReadOnly, _) => None,
        (WriteMode::UpdateOnly, None) => None,
        (_, None) => {
            let mut body = draft.clone();
            if let Some(object) = body.as_object_mut() {
                object.remove("_id");
            }
            Some(WriteTarget {
                create: true,
                path: collection.path().to_string(),
                body,
            })
        }
        (_, Some(id)) => {
            let (path, body) = match collection {
                Collection::AppIdentifications => {
                    let kind = draft
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("custom");
                    if kind == "imported" {
                        let mut body = Map::new();
                        for key in ["category", "serviceClass", "importance"] {
                            if let Some(value) = draft.get(key) {
                                body.insert(key.to_string(), value.clone());
                            }
                        }
                        (
                            format!("/api/appidentifications/imported/{id}"),
                            Value::Object(body),
                        )
                    } else {
                        (
                            format!("/api/appidentifications/custom/{id}"),
                            draft.clone(),
                        )
                    }
                }
                Collection::PurchasedApps => (
                    format!("/api/appstore/purchased/{id}"),
                    json!({
                        "configuration": draft
                            .get("configuration")
                            .cloned()
                            .unwrap_or_else(|| json!({})),
                    }),
                ),
                _ => (format!("{}/{id}", collection.path()), draft.clone()),
            };
            Some(WriteTarget {
                create: false,
                path,
                body,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_path(keys: &[&str]) -> Vec<PathSeg> {
        keys.iter().map(|key| PathSeg::key(key)).collect()
    }

    /// One sample document per collection, each carrying unmodelled
    /// fields (top-level and nested) that an edit must preserve.
    fn samples() -> Vec<(Collection, Value)> {
        vec![
            (
                Collection::Peers,
                json!({
                    "_id": "p1", "name": "peer-a", "remoteIP": "203.0.113.1",
                    "pfs": true, "ikeCryptoAlg": "aes-cbc",
                    "futureField": {"nested": [1, 2]},
                }),
            ),
            (
                Collection::Jobs,
                json!({
                    "_id": 7, "type": "sync-device", "state": "done",
                    "data": {"device": "d1"}, "unmodelled": "keep",
                }),
            ),
            (
                Collection::MlPolicies,
                json!({
                    "_id": "m1", "name": "ml", "description": "d",
                    "rules": [{
                        "_id": "r1", "name": "rule", "priority": 1,
                        "enabled": true,
                        "classification": {"prefix": {"dst": "10.0.0.0/8"}},
                        "action": {
                            "order": "priority", "fallback": "drop",
                            "links": [{"pathlabels": ["a"], "order": "priority",
                                       "linkExtra": true}],
                            "actionExtra": "keep",
                        },
                        "ruleExtra": 42,
                    }],
                    "policyExtra": [true],
                }),
            ),
            (
                Collection::FirewallPolicies,
                json!({
                    "_id": "f1", "name": "fw", "description": "d",
                    "rules": [{
                        "_id": "r1", "priority": 1, "enabled": true,
                        "direction": "outbound", "action": "allow",
                        "classification": {"source": {"ip": "any"},
                                           "destination": {"port": 443},
                                           "classExtra": "keep"},
                        "ruleExtra": "keep",
                    }],
                    "policyExtra": "keep",
                }),
            ),
            (
                Collection::QosPolicies,
                json!({
                    "_id": "q1", "name": "qos", "advanced": false,
                    "outbound": {"queues": [{"name": "realtimeQueue"}]},
                    "inbound": {"limit": 100},
                    "rules": [{"dscp": 46}],
                    "policyExtra": {"x": 1},
                }),
            ),
            (
                Collection::AppIdentifications,
                json!({
                    "_id": "a1", "id": "custom:app", "kind": "custom",
                    "name": "custom:app", "category": "internet",
                    "serviceClass": "oam", "importance": "high",
                    "rules": [{"ip": "192.0.2.0/24", "ports": "443",
                               "protocol": "tcp", "ruleExtra": 1}],
                    "appExtra": "keep",
                }),
            ),
            (
                Collection::Vrrp,
                json!({
                    "_id": "v1", "name": "vrrp", "virtualRouterId": 10,
                    "virtualIp": "192.0.2.1", "preemption": true,
                    "devices": [{"device": "d1", "interface": "eth0",
                                 "priority": 100, "deviceExtra": "keep"}],
                    "groupExtra": "keep",
                }),
            ),
            (
                Collection::AppStore,
                json!({
                    "_id": "s1", "name": "flexiMonitor", "creator": "flexiWAN",
                    "cost": 12.5, "identifier": "fleximonitor",
                    "versions": [{"version": "1.2.3",
                                  "components": {"agent": {}},
                                  "versionExtra": "keep"}],
                    "catalogExtra": "keep",
                }),
            ),
            (
                Collection::PurchasedApps,
                json!({
                    "_id": "b1", "app": "s1", "org": "o1",
                    "installedVersion": "1.2.3",
                    "configuration": {"port": 9000, "nested": {"x": 1}},
                    "state": "installed", "purchasedExtra": "keep",
                }),
            ),
            (
                Collection::Invoices,
                json!({
                    "_id": "i1", "type": "subscription", "amount": 99.0,
                    "base_currency_code": "USD", "status": "paid",
                    "date": 1735689600, "invoiceExtra": "keep",
                }),
            ),
        ]
    }

    #[test]
    fn unmodelled_fields_survive_an_edit_round_trip_per_collection() {
        for (collection, doc) in samples() {
            let mut draft = doc.clone();
            // Edit the first modelled text field of each collection
            // (every sample has one) and toggle a nested row where
            // the collection has an object list.
            let first_text = collection
                .fields()
                .iter()
                .find(|field| field.kind == FieldKind::Text)
                .expect("every collection models a text field");
            set_field(
                &mut draft,
                &key_path(&[first_text.key]),
                FieldKind::Text,
                "edited",
            )
            .unwrap();
            for field in collection.fields() {
                if let FieldKind::ObjectList(_) = field.kind {
                    add_row(&mut draft, &key_path(&[field.key]));
                    let rows = get_path(&draft, &key_path(&[field.key]))
                        .and_then(Value::as_array)
                        .map(Vec::len)
                        .expect("rows present");
                    remove_row(&mut draft, &key_path(&[field.key]), rows - 1);
                }
            }
            // Everything except the edited field is verbatim.
            let mut expected = doc.clone();
            set_field(
                &mut expected,
                &key_path(&[first_text.key]),
                FieldKind::Text,
                "edited",
            )
            .unwrap();
            assert_eq!(draft, expected, "{collection:?} round-trip");
        }
    }

    #[test]
    fn nested_rule_edit_preserves_unmodelled_siblings() {
        let (_, doc) = samples()
            .into_iter()
            .find(|(c, _)| *c == Collection::MlPolicies)
            .unwrap();
        let mut draft = doc;
        let mut path = key_path(&["rules"]);
        path.push(PathSeg::Index(0));
        path.push(PathSeg::key("priority"));
        set_field(&mut draft, &path, FieldKind::Number, "5").unwrap();
        let rule = &draft["rules"][0];
        assert_eq!(rule["priority"], json!(5));
        assert_eq!(rule["ruleExtra"], json!(42));
        assert_eq!(rule["action"]["actionExtra"], json!("keep"));
        assert_eq!(rule["action"]["links"][0]["linkExtra"], json!(true));
        assert_eq!(draft["policyExtra"], json!([true]));
    }

    #[test]
    fn field_text_and_parse_round_trip_scalars() {
        for (kind, value) in [
            (FieldKind::Text, json!("hello")),
            (FieldKind::Number, json!(42)),
            (FieldKind::Number, json!(12.5)),
            (FieldKind::Bool, json!(true)),
            (FieldKind::Bool, json!(false)),
            (FieldKind::Enum(&["high", "low"]), json!("high")),
            (FieldKind::StringList, json!(["a", "b"])),
            (FieldKind::Json, json!({"x": [1, 2]})),
        ] {
            let text = field_text(Some(&value), kind);
            assert_eq!(
                parse_field_text(kind, &text).unwrap(),
                Some(value),
                "{kind:?} via {text:?}"
            );
        }
        // Unset is empty text and parses back to removal.
        assert_eq!(field_text(None, FieldKind::Text), "");
        assert_eq!(parse_field_text(FieldKind::Text, "").unwrap(), None);
        assert_eq!(parse_field_text(FieldKind::Number, " ").unwrap(), None);
        assert_eq!(parse_field_text(FieldKind::Bool, "").unwrap(), None);
    }

    #[test]
    fn unparseable_input_is_an_error_and_leaves_the_draft_untouched() {
        let mut draft = json!({"name": "qos", "outbound": {"a": 1}});
        let before = draft.clone();
        assert!(set_field(
            &mut draft,
            &key_path(&["outbound"]),
            FieldKind::Json,
            "{not json",
        )
        .is_err());
        assert_eq!(draft, before);
        assert!(parse_field_text(FieldKind::Number, "abc").is_err());
        assert!(parse_field_text(FieldKind::Bool, "yes").is_err());
    }

    #[test]
    fn clearing_a_field_removes_only_that_key() {
        let mut draft = json!({"name": "x", "description": "d", "extra": 1});
        set_field(&mut draft, &key_path(&["description"]), FieldKind::Text, "").unwrap();
        assert_eq!(draft, json!({"name": "x", "extra": 1}));
    }

    #[test]
    fn write_target_create_strips_id_and_update_keeps_the_document() {
        let doc = json!({"_id": "m1", "name": "ml", "extra": true});
        let create = write_target(Collection::MlPolicies, &doc, None).unwrap();
        assert!(create.create);
        assert_eq!(create.path, "/api/mlpolicies");
        assert_eq!(create.body, json!({"name": "ml", "extra": true}));
        let update = write_target(Collection::MlPolicies, &doc, Some("m1")).unwrap();
        assert!(!update.create);
        assert_eq!(update.path, "/api/mlpolicies/m1");
        assert_eq!(update.body, doc);
    }

    #[test]
    fn write_target_imported_app_id_sends_only_the_customization_triple() {
        let doc = json!({
            "_id": "a1", "kind": "imported", "name": "zoom",
            "category": "video", "serviceClass": "multimedia-conferencing",
            "importance": "medium", "rules": [{"ip": "192.0.2.0/24"}],
        });
        let target = write_target(Collection::AppIdentifications, &doc, Some("a1")).unwrap();
        assert_eq!(target.path, "/api/appidentifications/imported/a1");
        assert_eq!(
            target.body,
            json!({
                "category": "video",
                "serviceClass": "multimedia-conferencing",
                "importance": "medium",
            })
        );
        // A custom identification updates through its own endpoint
        // with the whole document.
        let custom = json!({"_id": "a2", "kind": "custom", "name": "custom:x"});
        let target = write_target(Collection::AppIdentifications, &custom, Some("a2")).unwrap();
        assert_eq!(target.path, "/api/appidentifications/custom/a2");
        assert_eq!(target.body, custom);
    }

    #[test]
    fn write_target_purchased_app_sends_only_configuration() {
        let doc = json!({
            "_id": "b1", "app": "s1", "configuration": {"port": 9000},
            "state": "installed",
        });
        let target = write_target(Collection::PurchasedApps, &doc, Some("b1")).unwrap();
        assert_eq!(target.path, "/api/appstore/purchased/b1");
        assert_eq!(target.body, json!({"configuration": {"port": 9000}}));
        // Purchased applications are created by purchase, not POST.
        assert!(write_target(Collection::PurchasedApps, &doc, None).is_none());
    }

    #[test]
    fn read_only_collections_have_no_write_target() {
        for collection in [Collection::Jobs, Collection::AppStore, Collection::Invoices] {
            assert_eq!(collection.write_mode(), WriteMode::ReadOnly);
            assert!(write_target(collection, &json!({}), None).is_none());
            assert!(write_target(collection, &json!({}), Some("x")).is_none());
        }
    }

    #[test]
    fn field_editable_scopes_imported_and_purchased() {
        let imported = json!({"kind": "imported"});
        assert!(Collection::AppIdentifications.field_editable(&imported, "importance"));
        assert!(!Collection::AppIdentifications.field_editable(&imported, "name"));
        assert!(!Collection::AppIdentifications.field_editable(&imported, "rules"));
        let custom = json!({"kind": "custom"});
        assert!(Collection::AppIdentifications.field_editable(&custom, "name"));
        let purchased = json!({});
        assert!(Collection::PurchasedApps.field_editable(&purchased, "configuration"));
        assert!(!Collection::PurchasedApps.field_editable(&purchased, "installedVersion"));
    }
}
