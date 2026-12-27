// SPDX-License-Identifier: Apache-2.0
//! Management-apply request generation (Phase 6 finding F1).
//!
//! The fork backend builds a full `sync-device` request set from the
//! stored device configuration (`deviceLogic/sync.js` queueing the
//! per-topic `sync` handlers in a fixed order). reflexion's apply
//! path originally sent only `{version, device, interfaces}`, which
//! the agent stored as an apply record without touching the data
//! plane, so no management workflow could configure an edge. This
//! module is the missing generation step: a pure translation from
//! the stored shapes (device payload + organization payload + the
//! generic collections) into the request verbs the agent's
//! translation layer consumes, in the fork's handler order:
//! deviceConf, tunnels, mlPolicies, firewallPolicies,
//! lanNatPolicies, qosPolicies, qosTrafficMap, appIdentification,
//! applications, deviceNotifications, vrrp — plus the reflexion
//! extensions whose management bridges were missing (ED-15 link
//! monitors, ED-16 edge loopbacks, ED-17 healing policies).
//!
//! Degradation discipline: a stored shape with no agent translation
//! is never dropped silently. It either fails generation loudly
//! (the apply returns an error and no job is queued) or is counted
//! in `notes`, which ride along in the sync params and are stored
//! by the agent with the applied configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde_json::{json, Map, Value};

use crate::store::{DeviceRecord, DocRecord, OrganizationRecord, Store};

/// One generated full-sync request set.
pub struct GeneratedSync {
    pub requests: Vec<Value>,
    /// Counted degradations (stored configuration the agent has no
    /// translation for, disclosed instead of dropped).
    pub notes: Vec<String>,
    /// Tunnel documents whose PSK keys were generated during this
    /// generation and must be persisted, so the other end's apply
    /// derives the same SAs (the fork writes them back the same
    /// way). `(tunnel doc id, new payload)`.
    pub tunnel_key_updates: Vec<(String, Value)>,
}

struct Ctx {
    org: OrganizationRecord,
    device: DeviceRecord,
    devices: Vec<DeviceRecord>,
    collections: BTreeMap<&'static str, Vec<DocRecord>>,
    notes: Vec<String>,
    tunnel_key_updates: Vec<(String, Value)>,
}

const COLLECTIONS: &[&str] = &[
    "pathlabels",
    "peers",
    "linkmonitors",
    "vrrp",
    "firewallpolicies",
    "mlpolicies",
    "qospolicies",
    "qosTrafficMap",
    "tunnels",
    "appidentifications",
    "notificationsConf",
    "appstorePurchased",
];

/// Load the generation context and build the full request set for
/// one device. Fails loudly on stored configuration that cannot be
/// translated; the caller must not queue a partial set.
pub async fn generate(store: &Store, device: &DeviceRecord) -> Result<GeneratedSync, String> {
    let org = store
        .get_organization(&device.org_id)
        .await
        .map_err(|e| format!("apply: load organization: {e}"))?
        .ok_or_else(|| format!("apply: organization {} not found", device.org_id))?;
    let devices = store
        .list_devices(&device.org_id)
        .await
        .map_err(|e| format!("apply: list devices: {e}"))?;
    let mut collections = BTreeMap::new();
    for name in COLLECTIONS {
        let docs = store
            .list_docs(name, &device.org_id, "")
            .await
            .map_err(|e| format!("apply: list {name}: {e}"))?;
        collections.insert(*name, docs);
    }
    let mut ctx = Ctx {
        org,
        device: device.clone(),
        devices,
        collections,
        notes: Vec::new(),
        tunnel_key_updates: Vec::new(),
    };
    let requests = ctx.build()?;
    Ok(GeneratedSync {
        requests,
        notes: ctx.notes,
        tunnel_key_updates: ctx.tunnel_key_updates,
    })
}

// ---- small JSON helpers ----

fn obj(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| !x.is_null())
}

/// A stored string field. Numeric stored forms (the
/// schema declares several string fields whose examples
/// are numeric, and vice versa) normalise to their
/// text instead of vanishing (patch 150 audit).
fn s(v: &Value, key: &str) -> Option<String> {
    get(v, key).and_then(|x| match x {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

/// A stored boolean field in any producer form: JSON
/// bool, the string spellings (`true`/`yes`/`on`/`1`,
/// `false`/`no`/`off`/`0`), or the numbers 1/0. A
/// bool-only read silently dropped the string forms
/// (the G2 class).
fn b(v: &Value, key: &str) -> Option<bool> {
    get(v, key).and_then(|x| match x {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" | "" => Some(false),
            _ => None,
        },
        Value::Number(number) => match number.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        _ => None,
    })
}

/// One interface's routing designation, normalised to
/// the agent's entry form (`[{"protocol": ..}]`, with
/// the OSPF settings riding the ospf entry) from every
/// stored form (G1): the document string
/// (`routing: "OSPF,BGP"`), a list of names, a list of
/// objects, the `ospf: {enabled, area, cost}` object,
/// and the `bgp` flag/object. The old fold only ran
/// when `routing` was an empty array, so a string
/// designation, or an ospf object beside another
/// protocol, never reached the agent. An unknown
/// protocol fails generation naming it; an explicit
/// `ospf.enabled: false` removes the ospf entry.
fn interface_routing(iface: &Value, dev_id: &str) -> Result<Vec<Value>, String> {
    let mut entries: Vec<Value> = Vec::new();
    let push = |entries: &mut Vec<Value>, protocol: &str, object: Option<&Value>| {
        if let Some(existing) = entries
            .iter_mut()
            .find(|entry| s(entry, "protocol").as_deref() == Some(protocol))
        {
            if let (Some(dst), Some(src)) = (existing.as_object_mut(), object.and_then(obj)) {
                for (key, value) in src {
                    if key != "protocol" && !value.is_null() {
                        dst.entry(key.clone()).or_insert_with(|| value.clone());
                    }
                }
            }
        } else {
            let mut entry = json!({"protocol": protocol});
            if let (Some(dst), Some(src)) = (entry.as_object_mut(), object.and_then(obj)) {
                for (key, value) in src {
                    if key != "protocol" && !value.is_null() {
                        dst.insert(key.clone(), value.clone());
                    }
                }
            }
            entries.push(entry);
        }
    };
    let mut names: Vec<(String, Option<Value>)> = Vec::new();
    match get(iface, "routing") {
        None => {}
        Some(Value::String(text)) => {
            for name in text.split(',') {
                let name = name.trim().to_ascii_lowercase();
                if !name.is_empty() {
                    names.push((name, None));
                }
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                match item {
                    Value::String(text) => {
                        for name in text.split(',') {
                            let name = name.trim().to_ascii_lowercase();
                            if !name.is_empty() {
                                names.push((name, None));
                            }
                        }
                    }
                    Value::Object(_) => {
                        let protocol = s(item, "protocol").ok_or_else(|| {
                            format!(
                                "apply: interface {dev_id} routing entry {item} carries no protocol name"
                            )
                        })?;
                        names.push((protocol.trim().to_ascii_lowercase(), Some(item.clone())));
                    }
                    other => {
                        return Err(format!(
                            "apply: interface {dev_id} routing entry {other} is neither a protocol name nor an object"
                        ));
                    }
                }
            }
        }
        Some(other) => {
            return Err(format!(
                "apply: interface {dev_id} routing value {other} is neither a string nor an array"
            ));
        }
    }
    for (protocol, object) in &names {
        match protocol.as_str() {
            "ospf" | "bgp" | "static" | "none" => push(&mut entries, protocol, object.as_ref()),
            other => {
                return Err(format!(
                    "apply: interface {dev_id} routing protocol {other} has no agent rendering (ospf, bgp, static, none)"
                ));
            }
        }
    }
    if let Some(ospf) = get(iface, "ospf") {
        match ospf {
            Value::Object(_) => {
                if b(ospf, "enabled") == Some(false) {
                    entries.retain(|entry| s(entry, "protocol").as_deref() != Some("ospf"));
                } else if b(ospf, "enabled") == Some(true)
                    || entries
                        .iter()
                        .any(|entry| s(entry, "protocol").as_deref() == Some("ospf"))
                {
                    // The object's settings ride the entry
                    // whether it designated OSPF itself or
                    // routing did.
                    let mut settings = ospf.clone();
                    if let Some(object) = settings.as_object_mut() {
                        object.remove("enabled");
                    }
                    push(&mut entries, "ospf", Some(&settings));
                }
            }
            other => match b(&json!({"v": other}), "v") {
                Some(true) => push(&mut entries, "ospf", None),
                Some(false) => {
                    entries.retain(|entry| s(entry, "protocol").as_deref() != Some("ospf"))
                }
                None => {
                    return Err(format!(
                        "apply: interface {dev_id} ospf value {other} is neither an object nor a boolean"
                    ));
                }
            },
        }
    }
    match get(iface, "bgp") {
        Some(Value::Object(object)) => {
            let wrapped = Value::Object(object.clone());
            if b(&wrapped, "enabled") == Some(true) {
                push(&mut entries, "bgp", None);
            }
        }
        Some(other) if b(&json!({"v": other}), "v") == Some(true) => {
            push(&mut entries, "bgp", None);
        }
        Some(_) => {}
        None => {}
    }
    Ok(entries)
}

/// A BGP neighbor's `sendCommunity` in the agent's
/// kind-string form (G2): the stored/original shape is
/// the kind enum, a stored bool `true` means `all`,
/// and anything else fails generation naming it
/// instead of emitting a bool the agent dropped.
fn send_community(neighbor: &Value) -> Result<String, String> {
    match get(neighbor, "sendCommunity") {
        None => Ok(String::new()),
        Some(Value::String(kind)) => {
            let kind = kind.trim().to_ascii_lowercase();
            match kind.as_str() {
                "" | "false" | "no" | "0" => Ok(String::new()),
                "true" | "yes" | "1" => Ok("all".into()),
                "all" | "both" | "extended" | "large" | "standard" => Ok(kind),
                _ => Err(format!(
                    "apply: bgp neighbor sendCommunity {kind:?} is not a community kind (all, both, extended, large, standard)"
                )),
            }
        }
        Some(other) => match b(&json!({"v": other}), "v") {
            Some(true) => Ok("all".into()),
            Some(false) => Ok(String::new()),
            None => Err(format!(
                "apply: bgp neighbor sendCommunity {other} is neither a community kind nor a boolean"
            )),
        },
    }
}

/// Whether a stored classification value is an empty
/// form (`""`, `[]`, `{}`), which the original treats
/// as absent. Only empty forms may default; a present
/// non-empty value must parse or fail by name (F82).
fn empty_form(v: &Value) -> bool {
    v.is_null()
        || v.as_str() == Some("")
        || v.as_array().map(Vec::is_empty) == Some(true)
        || v.as_object().map(Map::is_empty) == Some(true)
}

/// A port or port-range in producer form (`"80"`,
/// `"8000-8010"`); a bare JSON number is the stored
/// numeric form and normalises to its text.
fn firewall_ports(v: &Value) -> Option<String> {
    let text = match v {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.as_u64()?.to_string(),
        _ => return None,
    };
    let (first, last) = match text.split_once('-') {
        Some((first, last)) => (
            first.trim().parse::<u16>().ok()?,
            last.trim().parse::<u16>().ok()?,
        ),
        None => {
            let port = text.parse::<u16>().ok()?;
            (port, port)
        }
    };
    (first <= last).then_some(text)
}

/// Validate one stored firewall classification before
/// generation (F82 audit): every present non-empty
/// field must be in a form the agent reads exactly,
/// and no key may be dropped silently on the way to
/// the agent. Errors name the rule and field, never
/// the value. The agent repeats the same checks on
/// the wire shape, so a direct request cannot widen
/// a rule by carrying an unparseable field either.
fn validate_firewall_classification(id: &str, classification: &Value) -> Result<(), String> {
    let fail = |field: &str| -> String {
        format!(
            "apply: firewall rule {id}: classification.{field} is not in a form the agent can read"
        )
    };
    if empty_form(classification) {
        return Ok(());
    }
    let Some(classification) = classification.as_object() else {
        return Err(fail("(root)"));
    };
    for (side, allowed) in [
        ("source", &["trafficId", "trafficTags", "ipPort"][..]),
        (
            "destination",
            &["trafficId", "trafficTags", "ipProtoPort"][..],
        ),
    ] {
        let Some(side_value) = classification.get(side).filter(|v| !empty_form(v)) else {
            continue;
        };
        let Some(side_object) = side_value.as_object() else {
            return Err(fail(side));
        };
        for key in side_object.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(fail(&format!("{side}.{key}")));
            }
        }
        if let Some(traffic_id) = side_object.get("trafficId").filter(|v| !empty_form(v)) {
            if !traffic_id.is_string() {
                return Err(fail(&format!("{side}.trafficId")));
            }
        }
        if let Some(tags) = side_object.get("trafficTags").filter(|v| !empty_form(v)) {
            let Some(tags) = tags.as_object() else {
                return Err(fail(&format!("{side}.trafficTags")));
            };
            for (key, value) in tags {
                if !["category", "serviceClass", "importance"].contains(&key.as_str())
                    || !(value.is_string() || empty_form(value))
                {
                    return Err(fail(&format!("{side}.trafficTags.{key}")));
                }
            }
        }
        let inner_key = if side == "source" {
            "ipPort"
        } else {
            "ipProtoPort"
        };
        if let Some(inner) = side_object.get(inner_key).filter(|v| !empty_form(v)) {
            let Some(inner) = inner.as_object() else {
                return Err(fail(&format!("{side}.{inner_key}")));
            };
            let inner_allowed: &[&str] = if side == "source" {
                &["ip", "ports"]
            } else {
                &["ip", "ports", "protocols", "interface"]
            };
            for (key, value) in inner {
                if empty_form(value) {
                    continue;
                }
                let ok = inner_allowed.contains(&key.as_str())
                    && match key.as_str() {
                        "ip" | "interface" => value.is_string(),
                        "ports" => firewall_ports(value).is_some(),
                        "protocols" => match value {
                            Value::String(name) => {
                                matches!(
                                    name.trim().to_ascii_lowercase().as_str(),
                                    "tcp" | "udp" | "icmp"
                                )
                            }
                            Value::Array(items) => items.iter().all(|item| {
                                item.as_str().is_some_and(|name| {
                                    matches!(
                                        name.trim().to_ascii_lowercase().as_str(),
                                        "tcp" | "udp" | "icmp"
                                    )
                                })
                            }),
                            _ => false,
                        },
                        _ => false,
                    };
                if !ok {
                    return Err(fail(&format!("{side}.{inner_key}.{key}")));
                }
            }
        }
    }
    for key in classification.keys() {
        if !["source", "destination"].contains(&key.as_str()) {
            return Err(fail(key));
        }
    }
    Ok(())
}

/// Normalise the stored numeric/string producer forms
/// inside a kept classification side to the exact
/// wire form the agent reads: numeric ports become
/// text, a lone protocol name becomes a one-element
/// list. Runs after validation, so every present
/// value is already known to parse.
fn normalise_firewall_side(side: &mut Value) {
    for inner_key in ["ipPort", "ipProtoPort"] {
        let Some(inner) = side.get_mut(inner_key).and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(ports) = inner.get("ports").filter(|v| v.is_number()).cloned() {
            if let Some(text) = firewall_ports(&ports) {
                inner.insert("ports".into(), Value::String(text));
            }
        }
        if let Some(Value::String(name)) = inner.get("protocols").cloned() {
            inner.insert(
                "protocols".into(),
                json!([name.trim().to_ascii_lowercase()]),
            );
        }
    }
}

/// Whether a stored firewall rule is enabled, and in
/// which direction (F82 audit): an absent `enabled`
/// is disabled, but a present unparseable `enabled`,
/// or an enabled rule whose direction is none of
/// inbound/outbound/lanNat, fails by name instead of
/// the rule vanishing from the generated policy.
fn firewall_rule_direction(rule: &Value) -> Result<Option<String>, String> {
    let id = s(rule, "_id").or_else(|| s(rule, "id")).unwrap_or_default();
    match get(rule, "enabled") {
        None => Ok(None),
        Some(_) => match b(rule, "enabled") {
            Some(true) => match s(rule, "direction").as_deref() {
                Some(direction @ ("inbound" | "outbound" | "lanNat")) => {
                    Ok(Some(direction.to_string()))
                }
                _ => Err(format!(
                    "apply: firewall rule {id}: direction is not inbound, outbound or lanNat"
                )),
            },
            Some(false) => Ok(None),
            None => Err(format!(
                "apply: firewall rule {id}: enabled is not a boolean"
            )),
        },
    }
}

fn i(v: &Value, key: &str) -> Option<i64> {
    get(v, key).and_then(|x| {
        x.as_i64()
            .or_else(|| x.as_f64().map(|f| f as i64))
            .or_else(|| x.as_str().and_then(|t| t.trim().parse().ok()))
    })
}

fn f(v: &Value, key: &str) -> Option<f64> {
    get(v, key).and_then(|x| {
        x.as_f64()
            .or_else(|| x.as_str().and_then(|t| t.trim().parse().ok()))
    })
}

fn arr<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    get(v, key)
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

/// A stored reference: a bare id string, or a populated object
/// carrying `_id`/`id`.
fn ref_id(v: &Value) -> Option<String> {
    match v {
        Value::String(t) if !t.is_empty() => Some(t.clone()),
        Value::Object(_) => s(v, "_id").or_else(|| s(v, "id")),
        _ => None,
    }
}

fn request(verb: &str, params: Value) -> Value {
    json!({"entity": "agent", "message": verb, "params": params})
}

/// `addr`/`addr6` in the stored interface shape is either a CIDR
/// string or split `IPv4`+`IPv4Mask` fields (the registration
/// shape). Returns the CIDR string when both halves exist.
fn cidr_of(iface: &Value, cidr_key: &str, ip_key: &str, mask_key: &str) -> Option<String> {
    if let Some(c) = s(iface, cidr_key).filter(|c| c.contains('/')) {
        return Some(c);
    }
    match (s(iface, ip_key), get(iface, mask_key)) {
        (Some(ip), Some(mask)) => {
            let mask = match mask {
                Value::String(t) => t.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some(format!("{ip}/{mask}"))
        }
        _ => None,
    }
}

fn valid_cidr(c: &str) -> bool {
    match c.split_once('/') {
        Some((ip, prefix)) => {
            ip.parse::<IpAddr>().is_ok()
                && prefix
                    .parse::<u32>()
                    .map(|p| p <= if ip.contains(':') { 128 } else { 32 })
                    .unwrap_or(false)
        }
        None => false,
    }
}

/// The canonical form of an IPv6 CIDR (`addr/prefix` with
/// the address in compressed spelling), or `None` when the
/// text is not a valid IPv6 CIDR. Bridge-group addr6
/// comparison and emission go through this so two stored
/// spellings of one address are one bridge address (F73).
fn canonical_ipv6_cidr(text: &str) -> Option<String> {
    let (addr, prefix) = text.split_once('/')?;
    let addr: std::net::Ipv6Addr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if prefix > 128 {
        return None;
    }
    Some(format!("{addr}/{prefix}"))
}

/// The stored `gateway6` extension (F57, maintainer decision
/// 2026-12-24, option A): an optional IPv6 next hop on a WAN
/// interface, beside the original's single `gateway`. The
/// original agent, management and golden master have no such
/// field, so this is a deliberate extension beyond the golden
/// master; it is optional and absent/empty in every existing
/// document, which keeps existing data and clients working.
///
/// Pairing rules (enforced here, at device save, and again at
/// apply generation): a non-empty `gateway6` must be a bare
/// IPv6 literal (no prefix length, no zone id -- the link
/// line it feeds is already bound to one interface, so a
/// link-local gateway needs no zone), the interface must
/// carry a valid IPv6 CIDR (`addr6`, or `IPv6`+`IPv6Mask`),
/// and its type, when stored, must be `WAN` (an empty type
/// is inferred WAN from the gateway, as for `gateway`).
/// `addr6` without `gateway6` stays valid and keeps the
/// patch-178 unsteerable-rule note; `gateway` (IPv4) is
/// neither required nor implied, so a v6-only-steering WAN
/// is expressible.
pub(crate) fn gateway6_of(iface: &Value) -> Option<String> {
    match get(iface, "gateway6") {
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.trim().to_string()),
        _ => None,
    }
}

/// Validates every `gateway6` in a stored interface list;
/// see [`gateway6_of`] for the rules. Interfaces without
/// one are untouched.
pub(crate) fn validate_gateway6_interfaces(interfaces: &Value) -> Result<(), String> {
    let Some(list) = interfaces.as_array() else {
        return Ok(());
    };
    for iface in list {
        let Some(raw) = get(iface, "gateway6") else {
            continue;
        };
        if raw.is_null() || raw.as_str().is_some_and(|text| text.trim().is_empty()) {
            continue;
        }
        let dev_id = s(iface, "devId").unwrap_or_else(|| "<unknown>".into());
        if raw.as_str().is_none() {
            return Err(format!(
                "interface {dev_id} gateway6 must be an IPv6 address string"
            ));
        }
        let gateway6 = gateway6_of(iface).expect("non-empty string checked above");
        let gateway6 = gateway6.as_str();
        if gateway6.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(format!(
                "interface {dev_id} gateway6 {gateway6} is not a bare IPv6 address"
            ));
        }
        match cidr_of(iface, "addr6", "IPv6", "IPv6Mask") {
            Some(addr6) if valid_cidr(&addr6) && addr6.contains(':') => {}
            _ => {
                return Err(format!(
                    "interface {dev_id} gateway6 {gateway6} requires a valid IPv6 addr6"
                ))
            }
        }
        let ty = s(iface, "type").unwrap_or_default();
        if !ty.is_empty() && ty != "WAN" {
            return Err(format!(
                "interface {dev_id} gateway6 is only valid on a WAN interface (type {ty})"
            ));
        }
    }
    Ok(())
}

/// A stored metric (interface WAN metric or static-route
/// metric, F60): absent/empty is `None`; a present value
/// must be an integer in `0 <= metric < 2_000_000_000`
/// (below the link-monitor down watermark), in number or
/// numeric-string form. Anything else fails generation
/// by name instead of reaching the agent as a silent
/// default.
fn metric_of(value: Option<&Value>, context: &str) -> Result<Option<i64>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
        return Ok(None);
    }
    let metric = value
        .as_i64()
        .or_else(|| {
            value.as_f64().and_then(|number| {
                (number.is_finite() && number.fract() == 0.0).then_some(number as i64)
            })
        })
        .or_else(|| {
            value
                .as_str()
                .and_then(|text| text.trim().parse::<i64>().ok())
        })
        .ok_or_else(|| format!("{context} metric {value} is not an integer"))?;
    if !(0..2_000_000_000).contains(&metric) {
        return Err(format!(
            "{context} metric {metric} must be at least 0 and below 2000000000 (the link-monitor down watermark)"
        ));
    }
    Ok(Some(metric))
}

/// Save-time metric validation for a stored interface
/// list (F60), scoped exactly as apply generation: only
/// assigned, non-`NONE`, effective-WAN interfaces carry
/// a candidate metric, so a latent bad value elsewhere
/// does not block an unrelated save.
pub(crate) fn validate_metric_interfaces(interfaces: &Value) -> Result<(), String> {
    let Some(list) = interfaces.as_array() else {
        return Ok(());
    };
    for iface in list {
        if b(iface, "isAssigned") != Some(true) {
            continue;
        }
        let ty = s(iface, "type").unwrap_or_default();
        if ty == "NONE" {
            continue;
        }
        let effective_wan = ty == "WAN"
            || (ty.is_empty()
                && (s(iface, "gateway").is_some_and(|g| !g.trim().is_empty())
                    || gateway6_of(iface).is_some()));
        if !effective_wan {
            continue;
        }
        let dev_id = s(iface, "devId").unwrap_or_else(|| "<unknown>".into());
        metric_of(get(iface, "metric"), &format!("interface {dev_id}"))?;
    }
    Ok(())
}

/// Save-time metric validation for a stored static-route
/// list (F60), scoped as apply generation: pending
/// routes are skipped.
pub(crate) fn validate_metric_static_routes(routes: &Value) -> Result<(), String> {
    let Some(list) = routes.as_array() else {
        return Ok(());
    };
    for route in list {
        if b(route, "isPending") == Some(true) || b(route, "pending") == Some(true) {
            continue;
        }
        let destination = s(route, "destination")
            .or_else(|| s(route, "addr"))
            .unwrap_or_else(|| "<unknown>".into());
        metric_of(get(route, "metric"), &format!("static route {destination}"))?;
    }
    Ok(())
}

fn ip_part(cidr: &str) -> &str {
    cidr.split('/').next().unwrap_or(cidr)
}

/// Custom routing lines: a newline-joined string (the stored
/// shape) or an array of strings / `{command}` objects.
fn custom_lines(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(t)) => t
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| match x {
                Value::String(t) => Some(t.clone()),
                _ => s(x, "command"),
            })
            .collect(),
        _ => Vec::new(),
    }
}

impl Ctx {
    fn docs(&self, collection: &str) -> &[DocRecord] {
        self.collections
            .get(collection)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn find_doc(&self, collection: &str, id: &str) -> Option<&DocRecord> {
        self.docs(collection).iter().find(|d| d.id == id)
    }

    fn find_device(&self, id: &str) -> Option<&DeviceRecord> {
        self.devices.iter().find(|d| {
            d.id == id
                || s(&d.payload, "machineId").as_deref() == Some(id)
                || s(&d.payload, "_id").as_deref() == Some(id)
        })
    }

    fn interfaces_of<'a>(&self, device: &'a DeviceRecord) -> Vec<&'a Value> {
        arr(&device.payload, "interfaces")
    }

    /// Resolve a path-label reference to `(name, type)`. A bare
    /// string that is not a known document id is taken as the
    /// label name itself (the shape some stored configurations
    /// carry); a 24-hex string that resolves to nothing is a
    /// dangling reference and fails loudly.
    fn pathlabel(&self, v: &Value) -> Result<(String, Option<String>), String> {
        if let Value::Object(_) = v {
            if let Some(name) = s(v, "name") {
                return Ok((name, s(v, "type")));
            }
        }
        let id = ref_id(v).ok_or("apply: pathlabel reference without id or name")?;
        if let Some(doc) = self.find_doc("pathlabels", &id) {
            let name = s(&doc.payload, "name").unwrap_or_else(|| id.clone());
            return Ok((name, s(&doc.payload, "type")));
        }
        if id.len() == 24 && id.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("apply: pathlabel {id} not found"));
        }
        Ok((id, None))
    }

    fn build(&mut self) -> Result<Vec<Value>, String> {
        let mut requests = Vec::new();
        // Fork handler order (deviceLogic/sync.js), with the
        // reflexion extensions slotted where their dependencies
        // sit: link monitors after deviceConf (interfaces carry
        // the monitor reference), healing last.
        self.device_conf(&mut requests)?;
        self.link_monitors(&mut requests)?;
        self.tunnels(&mut requests)?;
        self.ml_policy(&mut requests)?;
        self.firewall_policy(&mut requests)?;
        self.lan_nat_policy(&mut requests)?;
        self.qos_policy(&mut requests)?;
        self.qos_traffic_map(&mut requests);
        self.app_identification(&mut requests)?;
        self.applications(&mut requests)?;
        self.notifications(&mut requests);
        self.vrrp(&mut requests)?;
        self.healing(&mut requests)?;
        Ok(requests)
    }
}

impl Ctx {
    /// deviceConf: vxlan-config, switch (bridge) groups,
    /// interfaces (incl. edge loopbacks), LTE, OSPF, routing
    /// general/filters/BGP, static routes, DHCP.
    fn device_conf(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        let device = self.device.clone();
        let payload = &device.payload;

        // add-vxlan-config: org port, fork default 4789.
        let vxlan_port = i(&self.org.payload, "vxlanPort")
            .or_else(|| s(&self.org.payload, "vxlanPort").and_then(|t| t.parse().ok()))
            .unwrap_or(4789);
        if !(1..=65535).contains(&vxlan_port) {
            return Err(format!("apply: vxlanPort {vxlan_port} out of range"));
        }
        requests.push(request(
            "add-vxlan-config",
            json!({"port": vxlan_port.to_string()}),
        ));

        let interfaces = self.interfaces_of(&device);
        let assigned: Vec<&Value> = interfaces
            .iter()
            .copied()
            .filter(|x| b(x, "isAssigned") == Some(true))
            .collect();

        // add-switch: assigned LAN interfaces sharing one IPv4
        // CIDR form a bridge group (fork getBridges). The
        // bridge identity is dual-stack (finding F73): the
        // members' shared IPv6 CIDR crosses the boundary as
        // the add-switch `addr6`, so the agent can program it
        // on the bridge (BVI / br<N>) instead of dropping it
        // at the member ports. A group whose members disagree
        // on addr6, or where only some carry one, has no
        // single bridge address to render and fails
        // generation by name; a group with no addr6 at all
        // generates exactly the pre-F73 request.
        let mut bridge_addr: BTreeMap<String, String> = BTreeMap::new();
        {
            let mut by_addr: BTreeMap<String, Vec<(String, Option<String>)>> = BTreeMap::new();
            for iface in &assigned {
                if s(iface, "type").as_deref() == Some("LAN") {
                    if let (Some(dev), Some(addr)) = (
                        s(iface, "devId"),
                        cidr_of(iface, "addr", "IPv4", "IPv4Mask"),
                    ) {
                        let addr6 = match cidr_of(iface, "addr6", "IPv6", "IPv6Mask") {
                            Some(raw) => Some(canonical_ipv6_cidr(&raw).ok_or_else(|| {
                                format!("apply: interface {dev} addr6 {raw} is not a valid CIDR")
                            })?),
                            None => None,
                        };
                        by_addr.entry(addr).or_default().push((dev, addr6));
                    }
                }
            }
            for (addr, members) in by_addr {
                if members.len() > 1 {
                    let mut distinct: Vec<&str> = Vec::new();
                    for (_, addr6) in &members {
                        if let Some(addr6) = addr6 {
                            if !distinct.contains(&addr6.as_str()) {
                                distinct.push(addr6.as_str());
                            }
                        }
                    }
                    if distinct.len() > 1 {
                        let named: Vec<String> = members
                            .iter()
                            .map(|(dev, addr6)| {
                                format!("{dev}={}", addr6.as_deref().unwrap_or("none"))
                            })
                            .collect();
                        return Err(format!(
                            "apply: bridge group {addr} members disagree on addr6 ({}); \
                             a bridge carries one IPv6 address",
                            named.join(", ")
                        ));
                    }
                    let addr6 = match (distinct.first(), members.iter().all(|(_, a)| a.is_some())) {
                        (Some(addr6), true) => Some((*addr6).to_string()),
                        (Some(_), false) => {
                            let named: Vec<String> = members
                                .iter()
                                .map(|(dev, addr6)| {
                                    format!("{dev}={}", addr6.as_deref().unwrap_or("none"))
                                })
                                .collect();
                            return Err(format!(
                                "apply: bridge group {addr} members carry addr6 only \
                                 in part ({}); a bridge carries one IPv6 address or none",
                                named.join(", ")
                            ));
                        }
                        _ => None,
                    };
                    for (dev, _) in members {
                        bridge_addr.insert(dev, addr.clone());
                    }
                    let params = match addr6 {
                        Some(addr6) => json!({"addr": addr, "addr6": addr6}),
                        None => json!({"addr": addr}),
                    };
                    requests.push(request("add-switch", params));
                }
            }
        }

        // add-interface.
        let mut built = Vec::new();
        let mut inferred_type = 0usize;
        for iface in &assigned {
            let dev_id = s(iface, "devId").ok_or("apply: assigned interface without devId")?;
            // F57: a stored gateway6 that breaks the
            // pairing rules fails generation by name,
            // even on a NONE interface that would
            // otherwise be skipped silently.
            validate_gateway6_interfaces(&json!([iface]))
                .map_err(|message| format!("apply: {message}"))?;
            let mut ty = s(iface, "type").unwrap_or_default();
            if ty == "NONE" {
                continue;
            }
            if ty.is_empty() {
                ty = if s(iface, "gateway").is_some() || gateway6_of(iface).is_some() {
                    "WAN".into()
                } else {
                    "LAN".into()
                };
                inferred_type += 1;
            }
            let dhcp = match get(iface, "dhcp") {
                Some(Value::Bool(x)) => *x,
                Some(Value::String(t)) => t == "yes" || t == "true",
                _ => false,
            };
            let addr = cidr_of(iface, "addr", "IPv4", "IPv4Mask");
            if !dhcp && ty != "TRUNK" {
                match &addr {
                    Some(a) if valid_cidr(a) => {}
                    _ => {
                        return Err(format!(
                            "apply: assigned interface {dev_id} has no valid IPv4 CIDR \
                             (addr/IPv4+IPv4Mask) and is not DHCP"
                        ))
                    }
                }
            }
            let addr6 = cidr_of(iface, "addr6", "IPv6", "IPv6Mask");
            if let Some(a6) = &addr6 {
                if !valid_cidr(a6) {
                    return Err(format!(
                        "apply: interface {dev_id} addr6 {a6} is not a valid CIDR"
                    ));
                }
            }
            // DIA path labels only (fork buildInterfaces).
            let mut labels = Vec::new();
            for pl in arr(iface, "pathlabels") {
                let (name, kind) = self.pathlabel(pl)?;
                if kind.as_deref().map(|k| k.eq_ignore_ascii_case("DIA")) != Some(false) {
                    labels.push(name);
                }
            }
            // G1: every stored routing form normalises
            // here; the agent renders the designation.
            let routing = interface_routing(iface, &dev_id)?;
            let mut entry = json!({
                "dev_id": dev_id,
                "dhcp": if dhcp { "yes" } else { "no" },
                "addr": addr.unwrap_or_default(),
                "addr6": addr6.unwrap_or_default(),
                "type": ty,
                "multilink": {"labels": labels},
                "deviceType": s(iface, "deviceType").unwrap_or_else(|| "dpdk".into()),
                "configuration": get(iface, "configuration").cloned().unwrap_or_else(|| json!({})),
                "routing": routing,
            });
            if let Some(ba) = bridge_addr.get(&dev_id) {
                entry["bridge_addr"] = json!(ba);
            }
            if let Some(mtu) = i(iface, "mtu") {
                entry["mtu"] = json!(mtu);
            }
            if let Some(ospf) = get(iface, "ospf") {
                entry["ospf"] = ospf.clone();
            }
            // The agent's QoS slices read the configured
            // bandwidth from the add-interface params;
            // it never crossed this boundary before
            // patch 150, so policer/HTB rates silently
            // used defaults.
            if let Some(bandwidth) = get(iface, "bandwidthMbps") {
                let mut rendered = json!({});
                for key in ["tx", "rx"] {
                    if let Some(value) = get(bandwidth, key) {
                        let number = f(bandwidth, key).ok_or_else(|| {
                            format!(
                                "apply: interface {dev_id} bandwidthMbps.{key} value {value} is not a number"
                            )
                        })?;
                        rendered[key] = json!(number);
                    }
                }
                entry["bandwidthMbps"] = rendered;
            }
            if ty == "WAN" {
                if let Some(gw) = s(iface, "gateway") {
                    if gw.parse::<IpAddr>().is_err() {
                        return Err(format!(
                            "apply: interface {dev_id} gateway {gw} is not an IP address"
                        ));
                    }
                    entry["gateway"] = json!(gw);
                }
                // F57 syncgen -> agent boundary: the
                // add-interface params carry `gateway6`
                // (canonical bare IPv6 literal) exactly
                // when the stored WAN interface sets one,
                // always beside a non-empty `addr6` CIDR
                // and the same `multilink.labels` as the
                // IPv4 link; the key is absent otherwise,
                // so existing sets are unchanged. Stage 2
                // (agent) renders one IPv6 multilink link
                // per such interface -- same labels, via
                // gateway6, on the same interface, under
                // a link key distinct from the IPv4 link's
                // dev_id (proposed `{dev_id}#v6`) -- plus
                // the v6 default route and the per-plane
                // forms; until then the agent ignores the
                // key and the patch-178 note still names
                // unsteerable IPv6 rules.
                if let Some(gw6) = gateway6_of(iface) {
                    let canonical = gw6
                        .parse::<std::net::Ipv6Addr>()
                        .expect("validated above")
                        .to_string();
                    entry["gateway6"] = json!(canonical);
                }
                if let Some(metric) =
                    metric_of(get(iface, "metric"), &format!("interface {dev_id}"))
                        .map_err(|message| format!("apply: {message}"))?
                {
                    entry["metric"] = json!(metric);
                }
                entry["useStun"] = json!(b(iface, "useStun").unwrap_or(true));
                // General outbound NAT (F4): the fork
                // backend never sends these and the agent
                // defaults NAT on; pass stored values
                // through when present so an explicit
                // opt-out or pool survives apply.
                if let Some(enabled) = b(iface, "wanNatEnabled") {
                    entry["wanNatEnabled"] = json!(enabled);
                }
                let nat_addresses: Vec<Value> =
                    arr(iface, "wanNatAddresses").into_iter().cloned().collect();
                if !nat_addresses.is_empty() {
                    entry["wanNatAddresses"] = json!(nat_addresses);
                }
                if let Some(mon) = get(iface, "monitorInternet") {
                    entry["monitorInternet"] = mon.clone();
                }
                // Stored as `dnsServers` in the schema
                // shape, `dns` in others; either may be a
                // list or one string.
                let dns: Vec<Value> = ["dns", "dnsServers"]
                    .iter()
                    .flat_map(|key| match get(iface, key) {
                        Some(Value::Array(items)) => items.clone(),
                        Some(Value::String(single)) if !single.is_empty() => {
                            vec![json!(single)]
                        }
                        _ => Vec::new(),
                    })
                    .collect();
                if !dns.is_empty() {
                    entry["dns"] = json!(dns);
                }
            }
            built.push(entry);
        }
        if inferred_type > 0 {
            self.notes.push(format!(
                "apply: {inferred_type} assigned interface(s) had no stored type; \
                 inferred WAN (gateway/gateway6 present) or LAN"
            ));
        }

        // ED-16 edge loopbacks ride the same add-interface set.
        let loopbacks = arr(payload, "edgeLoopbacks");
        if loopbacks.len() > 10 {
            return Err(format!(
                "apply: {} edge loopbacks stored, at most 10 exist",
                loopbacks.len()
            ));
        }
        for (idx, lb) in loopbacks.iter().enumerate() {
            let ip = s(lb, "ip")
                .or_else(|| s(lb, "addr"))
                .ok_or_else(|| format!("apply: edge loopback {idx} without ip"))?;
            if !valid_cidr(&ip) && ip.parse::<IpAddr>().is_err() {
                return Err(format!(
                    "apply: edge loopback {idx} ip {ip} is not a valid CIDR"
                ));
            }
            built.push(json!({
                "dev_id": format!("loopback:{idx}"),
                "dhcp": "no",
                "addr": ip,
                "addr6": "",
                "type": "LAN",
                "multilink": {"labels": []},
                "deviceType": "dpdk",
                "configuration": {},
                "routing": interface_routing(lb, &format!("loopback:{idx}"))?,
            }));
        }
        // One add-interface request per interface (the fork
        // shape; the agent verb takes a single params object).
        for entry in built {
            requests.push(request("add-interface", entry));
        }

        // add-lte: stored LTE configuration, when present.
        if let Some(lte) =
            get(payload, "lte").filter(|v| obj(v).map(|o| !o.is_empty()) == Some(true))
        {
            requests.push(request("add-lte", lte.clone()));
        }

        // add-ospf: `ospf` (fork shape) or `routing.ospf`
        // (reflexion subresource shape).
        let ospf_src = get(payload, "ospf").cloned().or_else(|| {
            get(payload, "routing")
                .and_then(|r| get(r, "ospf"))
                .cloned()
        });
        if let Some(ospf) = ospf_src {
            if b(&ospf, "enabled") != Some(false) {
                let mut params = json!({
                    "routerId": s(&ospf, "routerId").unwrap_or_default(),
                    "custom": custom_lines(get(&ospf, "custom")),
                    "redistributeBgp": b(&ospf, "redistributeBgp").unwrap_or(false)
                        && get(payload, "bgp")
                            .map(|bgp| {
                                b(bgp, "enable") != Some(false)
                                    && b(bgp, "enabled") != Some(false)
                            })
                            .unwrap_or(false),
                });
                // The stored global timers cross too; the
                // agent counts them (no router-level FRR
                // form) instead of dropping them here.
                for key in ["helloInterval", "deadInterval"] {
                    if let Some(value) = i(&ospf, key) {
                        params[key] = json!(value);
                    }
                }
                requests.push(request("add-ospf", params));
            }
        }

        // add-routing-general: advancedRouting custom lines.
        if let Some(adv) = get(payload, "advancedRouting") {
            let lines = custom_lines(get(adv, "custom"));
            if !lines.is_empty() {
                requests.push(request("add-routing-general", json!({"custom": lines})));
            }
        }

        // add-routing-filter: stored routingFilters verbatim
        // (the agent consumes the stored shape).
        for filter in arr(payload, "routingFilters") {
            let rules: Vec<Value> = arr(filter, "rules")
                .into_iter()
                .map(|rule| {
                    json!({
                        "route": s(rule, "route").unwrap_or_default(),
                        "action": s(rule, "action").unwrap_or_default(),
                        "nextHop": s(rule, "nextHop").unwrap_or_default(),
                        "priority": i(rule, "priority").unwrap_or_default(),
                        "custom": custom_lines(get(rule, "custom")),
                    })
                })
                .collect();
            requests.push(request(
                "add-routing-filter",
                json!({
                    "name": s(filter, "name").unwrap_or_default(),
                    "description": s(filter, "description").unwrap_or_default(),
                    "rules": rules,
                }),
            ));
        }

        // add-routing-bgp.
        if let Some(bgp) = get(payload, "bgp")
            .filter(|v| b(v, "enabled") != Some(false) && b(v, "enable") != Some(false))
        {
            let mut neighbors = Vec::new();
            for n in arr(bgp, "neighbors") {
                neighbors.push(json!({
                    // The stored form may carry a prefix
                    // (`1.1.1.1/24`); a neighbor is a host.
                    "ip": ip_part(&s(n, "ip").unwrap_or_default()).to_string(),
                    "remoteAsn": i(n, "remoteASN")
                        .or_else(|| i(n, "remoteAsn"))
                        .unwrap_or_default(),
                    "password": s(n, "password").unwrap_or_default(),
                    "inboundFilter": s(n, "inboundFilter").unwrap_or_default(),
                    "outboundFilter": s(n, "outboundFilter").unwrap_or_default(),
                    "holdInterval": i(bgp, "holdInterval")
                        .or_else(|| i(n, "holdInterval"))
                        .unwrap_or_default(),
                    "keepaliveInterval": i(bgp, "keepaliveInterval")
                        .or_else(|| i(n, "keepaliveInterval"))
                        .unwrap_or_default(),
                    "custom": custom_lines(get(n, "custom")),
                    "sendCommunity": send_community(n)?,
                    "multiHop": i(n, "multiHop").unwrap_or_default(),
                }));
            }
            // Tunnel BGP neighbors (fork addBgpNeighborsIfNeeded,
            // folded into the sync set): active tunnels whose
            // advancedOptions routing is bgp.
            for tunnel in self.active_tunnels() {
                let adv = get(&tunnel.payload, "advancedOptions");
                if adv.and_then(|a| s(a, "routing")).as_deref() != Some("bgp") {
                    continue;
                }
                let (remote_ip, remote_asn) = self.tunnel_bgp_neighbor(&tunnel)?;
                if !neighbors
                    .iter()
                    .any(|n: &Value| s(n, "ip").as_deref() == Some(remote_ip.as_str()))
                {
                    neighbors.push(json!({
                        "ip": remote_ip,
                        "remoteAsn": remote_asn,
                        "password": "",
                        "inboundFilter": "",
                        "outboundFilter": "",
                        "holdInterval": i(bgp, "holdInterval").unwrap_or_default(),
                        "keepaliveInterval": i(bgp, "keepaliveInterval").unwrap_or_default(),
                        "custom": [],
                        "sendCommunity": "",
                        "multiHop": 0,
                    }));
                }
            }
            let mut networks = Vec::new();
            for iface in &assigned {
                let dev_id = s(iface, "devId").unwrap_or_default();
                let routing_bgp = interface_routing(iface, &dev_id)?
                    .iter()
                    .any(|entry| s(entry, "protocol").as_deref() == Some("bgp"));
                if routing_bgp {
                    if let Some(addr) = cidr_of(iface, "addr", "IPv4", "IPv4Mask") {
                        networks.push(json!({"ipv4": addr}));
                    }
                }
            }
            requests.push(request(
                "add-routing-bgp",
                json!({
                    "neighbors": neighbors,
                    "networks": networks,
                    "routerId": s(bgp, "routerId").unwrap_or_default(),
                    "localAsn": i(bgp, "localASN")
                        .or_else(|| i(bgp, "localAsn"))
                        .unwrap_or_default(),
                    "redistributeOspf": b(bgp, "redistributeOspf").unwrap_or(false),
                    "bestPathMultipathRelax": b(bgp, "bestPathMultipathRelax")
                        .unwrap_or(false),
                    "custom": custom_lines(get(bgp, "custom")),
                }),
            ));
        }

        // add-route: `staticRoutes` (reflexion subresource) or
        // `staticroutes` (fork shape). Pending routes are
        // skipped by design in the fork; count them.
        let mut routes = Vec::new();
        let mut pending = 0usize;
        for key in ["staticRoutes", "staticroutes"] {
            for route in arr(payload, key) {
                if b(route, "isPending") == Some(true) || b(route, "pending") == Some(true) {
                    pending += 1;
                    continue;
                }
                let destination = s(route, "destination")
                    .or_else(|| s(route, "addr"))
                    .ok_or("apply: static route without destination")?;
                let gateway = s(route, "gateway")
                    .or_else(|| s(route, "via"))
                    .unwrap_or_default();
                let dev = s(route, "ifname")
                    .or_else(|| s(route, "dev_id"))
                    .or_else(|| s(route, "interface"))
                    .unwrap_or_default();
                let mut entry = json!({
                    "addr": destination,
                    "via": gateway,
                    "dev_id": dev,
                    "metric": metric_of(
                        get(route, "metric"),
                        &format!("static route {destination}"),
                    )
                    .map_err(|message| format!("apply: {message}"))?
                    .unwrap_or_default(),
                    "redistributeViaOSPF": b(route, "redistributeViaOSPF").unwrap_or(false),
                    "redistributeViaBGP": b(route, "redistributeViaBGP").unwrap_or(false),
                    "onLink": b(route, "onLink").unwrap_or(false),
                });
                if let Some(cond) = get(route, "condition") {
                    entry["condition"] = cond.clone();
                }
                if let Some(mon) = get(route, "monitorInternet") {
                    entry["monitorInternet"] = mon.clone();
                }
                routes.push(entry);
            }
        }
        if pending > 0 {
            self.notes.push(format!(
                "apply: {pending} pending static route(s) not generated (fork sync skips pending routes)"
            ));
        }
        for route in routes {
            requests.push(request("add-route", route));
        }

        // add-dhcp-config.
        let dhcp_list: Vec<Value> = match get(payload, "dhcp") {
            Some(Value::Array(a)) => a.clone(),
            Some(v @ Value::Object(_)) => vec![v.clone()],
            _ => Vec::new(),
        };
        for dhcp in &dhcp_list {
            if b(dhcp, "enabled") == Some(false) {
                continue;
            }
            let interface = s(dhcp, "interface")
                .or_else(|| s(dhcp, "devId"))
                .ok_or("apply: dhcp configuration without interface")?;
            let mut options: Vec<Value> = arr(dhcp, "options")
                .into_iter()
                .map(|o| {
                    json!({
                        "option": s(o, "option").unwrap_or_default(),
                        "value": s(o, "value").unwrap_or_default(),
                    })
                })
                .collect();
            // Fork: a missing routers option is filled from the
            // VRRP virtual IP on this interface, when one exists.
            if !options
                .iter()
                .any(|o| s(o, "option").as_deref() == Some("routers"))
            {
                if let Some(vip) = self.vrrp_virtual_ip_for(&interface) {
                    options.push(json!({"option": "routers", "value": vip}));
                }
            }
            let mut entry = json!({
                "interface": interface,
                "range_start": s(dhcp, "range_start")
                    .or_else(|| s(dhcp, "rangeStart"))
                    .unwrap_or_default(),
                "range_end": s(dhcp, "range_end")
                    .or_else(|| s(dhcp, "rangeEnd"))
                    .unwrap_or_default(),
                "dns": s(dhcp, "dns").unwrap_or_default(),
                "options": options,
                "mac_assign": arr(dhcp, "macAssign")
                    .into_iter()
                    .chain(arr(dhcp, "mac_assign"))
                    .cloned()
                    .collect::<Vec<_>>(),
            });
            if let Some(v) = i(dhcp, "defaultLeaseTime") {
                entry["defaultLeaseTime"] = json!(v);
            }
            if let Some(v) = i(dhcp, "maxLeaseTime") {
                entry["maxLeaseTime"] = json!(v);
            }
            requests.push(request("add-dhcp-config", entry));
        }
        Ok(())
    }

    fn vrrp_virtual_ip_for(&self, dev_id: &str) -> Option<String> {
        for group in self.docs("vrrp") {
            for member in arr(&group.payload, "devices") {
                let dev = get(member, "device").and_then(ref_id);
                let iface = s(member, "interface").unwrap_or_default();
                if dev.as_deref() == Some(self.device.id.as_str()) && iface == dev_id {
                    return s(&group.payload, "virtualIp");
                }
            }
        }
        None
    }

    /// ED-15 link monitors: stored definitions referenced by an
    /// assigned interface's `monitorInternet` string. The stored
    /// threshold is a success percentage; the agent verb takes a
    /// required success count out of `attempts`.
    fn link_monitors(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        for iface in self.interfaces_of(&self.device.clone()) {
            if let Some(id) = s(iface, "monitorInternet") {
                wanted.insert(id);
            }
        }
        for id in wanted {
            let doc = self
                .find_doc("linkmonitors", &id)
                .ok_or_else(|| format!("apply: link monitor {id} not found"))?
                .clone();
            let p = &doc.payload;
            let attempts = i(p, "attempts").unwrap_or(3).max(1);
            let percent = f(p, "threshold").unwrap_or(100.0);
            let required = ((percent / 100.0) * attempts as f64).ceil() as i64;
            let required = required.clamp(1, attempts);
            let timeout = i(p, "timeout").unwrap_or(1000);
            let kind = s(p, "type").unwrap_or_else(|| "icmp".into());
            let params = match kind.as_str() {
                "icmp" => {
                    let servers: Vec<Value> = arr(p, "servers").into_iter().cloned().collect();
                    if servers.is_empty() {
                        return Err(format!("apply: link monitor {id} has no servers"));
                    }
                    json!({"id": id, "icmp": {
                        "servers": servers, "timeout": timeout,
                        "attempts": attempts, "threshold": required,
                    }})
                }
                "http" => {
                    let urls: Vec<Value> = arr(p, "urls").into_iter().cloned().collect();
                    if urls.is_empty() {
                        return Err(format!("apply: link monitor {id} has no urls"));
                    }
                    json!({"id": id, "http": {
                        "urls": urls, "timeout": timeout,
                        "attempts": attempts, "threshold": required,
                    }})
                }
                other => {
                    return Err(format!(
                        "apply: link monitor {id} type {other} has no agent translation"
                    ))
                }
            };
            requests.push(request("add-link-monitor", params));
        }
        Ok(())
    }
}

/// Fork `generateTunnelParams(num, tunnelRange)`: the /31
/// loopback pair, MACs and SA SPIs derived from the tunnel
/// number.
fn tunnel_params(
    num: i64,
    range: &str,
) -> Result<(String, String, String, String, i64, i64), String> {
    if num < 0 {
        return Err(format!("apply: tunnel num {num} is negative"));
    }
    let octets: Vec<&str> = range.split('.').collect();
    if octets.len() != 4 || octets.iter().any(|o| o.parse::<u8>().is_err()) {
        return Err(format!("apply: tunnelRange {range} is not an IPv4 address"));
    }
    let h = (num % 127 + 1) * 2;
    let l = num / 127;
    if l > 255 {
        return Err(format!(
            "apply: tunnel num {num} exceeds the tunnelRange space"
        ));
    }
    let ip1 = format!("{}.{}.{l}.{h}", octets[0], octets[1]);
    let ip2 = format!("{}.{}.{l}.{}", octets[0], octets[1], h + 1);
    let mac1 = format!("02:00:27:fd:{l:02x}:{h:02x}");
    let mac2 = format!("02:00:27:fd:{l:02x}:{:02x}", h + 1);
    Ok((ip1, ip2, mac1, mac2, l * 256 + h, l * 256 + h + 1))
}

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    buf.iter().map(|x| format!("{x:02x}")).collect()
}

impl Ctx {
    fn active_tunnels(&self) -> Vec<DocRecord> {
        self.docs("tunnels")
            .iter()
            .filter(|t| {
                b(&t.payload, "isActive") == Some(true)
                    && b(&t.payload, "isPending") != Some(true)
                    && (self.tunnel_side(&t.payload) == Some(true)
                        || self.tunnel_side(&t.payload) == Some(false))
            })
            .cloned()
            .collect()
    }

    /// `Some(true)` when this device is deviceA, `Some(false)`
    /// for deviceB, `None` when the tunnel does not involve it.
    fn tunnel_side(&self, tunnel: &Value) -> Option<bool> {
        let me = |v: Option<&Value>| {
            v.and_then(ref_id).map(|id| {
                id == self.device.id
                    || s(&self.device.payload, "machineId").as_deref() == Some(id.as_str())
            }) == Some(true)
        };
        if me(get(tunnel, "deviceA")) {
            Some(true)
        } else if me(get(tunnel, "deviceB")) {
            Some(false)
        } else {
            None
        }
    }

    /// The interface a tunnel end refers to: populated details,
    /// a populated object, or an id/devId/name into the device's
    /// stored interfaces.
    fn tunnel_interface(
        &self,
        device: &DeviceRecord,
        tunnel: &Value,
        side_a: bool,
    ) -> Result<Value, String> {
        let (details_key, ref_key) = if side_a {
            ("interfaceADetails", "interfaceA")
        } else {
            ("interfaceBDetails", "interfaceB")
        };
        if let Some(details) = get(tunnel, details_key).filter(|v| v.is_object()) {
            if s(details, "devId").is_some() {
                return Ok(details.clone());
            }
        }
        let reference =
            get(tunnel, ref_key).ok_or_else(|| format!("apply: tunnel without {ref_key}"))?;
        if reference.is_object() && s(reference, "devId").is_some() {
            return Ok(reference.clone());
        }
        let id = ref_id(reference).ok_or_else(|| format!("apply: tunnel {ref_key} without id"))?;
        for iface in self.interfaces_of(device) {
            if s(iface, "_id").as_deref() == Some(id.as_str())
                || s(iface, "id").as_deref() == Some(id.as_str())
                || s(iface, "devId").as_deref() == Some(id.as_str())
                || s(iface, "name").as_deref() == Some(id.as_str())
            {
                return Ok(iface.clone());
            }
        }
        Err(format!(
            "apply: tunnel interface {id} not found on device {}",
            device.id
        ))
    }

    fn tunnel_bgp_neighbor(&self, tunnel: &DocRecord) -> Result<(String, i64), String> {
        let side_a = self.tunnel_side(&tunnel.payload) == Some(true);
        let num = i(&tunnel.payload, "num").unwrap_or_default();
        let range = s(&self.org.payload, "tunnelRange").unwrap_or_else(|| "10.100.0.0".into());
        let (ip1, ip2, ..) = tunnel_params(num, &range)?;
        let other_ref = if side_a {
            get(&tunnel.payload, "deviceB")
        } else {
            get(&tunnel.payload, "deviceA")
        };
        let other_id = other_ref
            .and_then(ref_id)
            .ok_or("apply: bgp tunnel without a remote device")?;
        let other = self
            .find_device(&other_id)
            .ok_or_else(|| format!("apply: tunnel remote device {other_id} not found"))?;
        let asn = get(&other.payload, "bgp")
            .and_then(|bgp| i(bgp, "localASN").or_else(|| i(bgp, "localAsn")))
            .unwrap_or_default();
        Ok((if side_a { ip2 } else { ip1 }, asn))
    }

    fn tunnels(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        for tunnel in self.active_tunnels() {
            requests.push(self.tunnel_request(&tunnel)?);
        }
        Ok(())
    }

    fn tunnel_request(&mut self, tunnel: &DocRecord) -> Result<Value, String> {
        let p = &tunnel.payload;
        let side_a = self.tunnel_side(p) == Some(true);
        let num = i(p, "num").ok_or("apply: active tunnel without num")?;
        let range = s(&self.org.payload, "tunnelRange").unwrap_or_else(|| "10.100.0.0".into());
        let (ip1, ip2, mac1, mac2, sa1, sa2) = tunnel_params(num, &range)?;
        let encryption = s(p, "encryptionMethod")
            .or_else(|| s(&self.org.payload, "encryptionMethod"))
            .unwrap_or_else(|| "psk".into());
        if !["none", "psk", "ikev2"].contains(&encryption.as_str()) {
            return Err(format!(
                "apply: tunnel {num} encryptionMethod {encryption} is not supported"
            ));
        }
        let adv = get(p, "advancedOptions")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let routing = s(&adv, "routing").unwrap_or_else(|| "ospf".into());
        let pathlabel = match get(p, "pathlabel") {
            Some(v) => Some(self.pathlabel(v)?.0),
            None => None,
        };
        let labels: Vec<Value> = pathlabel
            .as_ref()
            .map(|n| vec![json!(n)])
            .unwrap_or_default();
        let vxlan_port = i(&self.org.payload, "vxlanPort")
            .or_else(|| s(&self.org.payload, "vxlanPort").and_then(|t| t.parse().ok()))
            .unwrap_or(4789);

        let my_iface = self.tunnel_interface(&self.device.clone(), p, side_a)?;
        let my_dev = s(&my_iface, "devId")
            .ok_or_else(|| format!("apply: tunnel {num} local interface without devId"))?;
        let my_ip = s(&my_iface, "IPv4")
            .or_else(|| {
                cidr_of(&my_iface, "addr", "IPv4", "IPv4Mask").map(|c| ip_part(&c).to_string())
            })
            .ok_or_else(|| format!("apply: tunnel {num} local interface has no IPv4"))?;

        let peer_ref = get(p, "peer").and_then(ref_id);
        let (dst, dst_port, loopback, remote_bandwidth) = if let Some(peer_id) = peer_ref {
            if !side_a {
                return Err(format!(
                    "apply: peer tunnel {num} names this device as deviceB"
                ));
            }
            let peer = self
                .find_doc("peers", &peer_id)
                .ok_or_else(|| format!("apply: tunnel {num} peer {peer_id} not found"))?
                .clone();
            let (mtu, mss_base) = tunnel_mtu(&adv, &my_iface, None, &encryption);
            let mut lb = json!({
                "addr": format!("{ip1}/31"),
                "routing": routing,
                "mtu": mtu,
                "multilink": {"labels": labels},
                "urls": arr(&peer.payload, "urls").into_iter().cloned().collect::<Vec<_>>(),
                "ips": arr(&peer.payload, "ips").into_iter().cloned().collect::<Vec<_>>(),
            });
            if s(&adv, "mssClamp").as_deref() != Some("no") {
                lb["tcp-mss-clamp"] = json!(mss_base - 40);
            }
            if let Some(cost) = i(&adv, "ospfCost") {
                lb["ospf-cost"] = json!(cost);
            }
            if let Some(area) = get(&adv, "ospfArea") {
                lb["ospf-area"] = area.clone();
            }
            let dst = s(&peer.payload, "remoteIP")
                .ok_or_else(|| format!("apply: tunnel {num} peer without remoteIP"))?;
            (dst, None, ("peer", lb), None)
        } else {
            let other_ref = if side_a {
                get(p, "deviceB")
            } else {
                get(p, "deviceA")
            };
            let other_id = other_ref
                .and_then(ref_id)
                .ok_or_else(|| format!("apply: tunnel {num} without a remote device"))?;
            let other = self
                .find_device(&other_id)
                .ok_or_else(|| format!("apply: tunnel {num} remote device {other_id} not found"))?
                .clone();
            let other_iface = self.tunnel_interface(&other, p, !side_a)?;
            let other_ip = s(&other_iface, "IPv4")
                .or_else(|| {
                    cidr_of(&other_iface, "addr", "IPv4", "IPv4Mask")
                        .map(|c| ip_part(&c).to_string())
                })
                .ok_or_else(|| format!("apply: tunnel {num} remote interface has no IPv4"))?;
            // Fork destination choice: public IPs when both are
            // present and differ, private otherwise; the STUN
            // port only when the remote side is not fixed and
            // the private form is not in use.
            let my_public = s(&my_iface, "PublicIP");
            let other_public = s(&other_iface, "PublicIP");
            let use_private = match (&my_public, &other_public) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            };
            let dst = if use_private {
                other_ip
            } else {
                other_public.clone().unwrap()
            };
            let dst_port = if use_private
                || b(&other_iface, "useFixedPublicPort") == Some(true)
                || i(&other_iface, "PublicPort").is_none()
            {
                vxlan_port
            } else {
                i(&other_iface, "PublicPort").unwrap()
            };
            let (mtu, mss_base) = tunnel_mtu(&adv, &my_iface, Some(&other_iface), &encryption);
            let (my_loop_ip, my_mac) = if side_a { (&ip1, &mac1) } else { (&ip2, &mac2) };
            let mut lb = json!({
                "addr": format!("{my_loop_ip}/31"),
                "mac": my_mac,
                "mtu": mtu,
                "routing": routing,
                "multilink": {"labels": labels},
            });
            if s(&adv, "mssClamp").as_deref() != Some("no") {
                lb["tcp-mss-clamp"] = json!(mss_base - 40);
            }
            if let Some(cost) = i(&adv, "ospfCost") {
                lb["ospf-cost"] = json!(cost);
            }
            if let Some(area) = get(&adv, "ospfArea") {
                lb["ospf-area"] = area.clone();
            }
            if routing == "bgp" {
                let asn = get(&other.payload, "bgp")
                    .and_then(|bgp| i(bgp, "localASN").or_else(|| i(bgp, "localAsn")));
                if let Some(asn) = asn {
                    lb["bgp-remote-asn"] = json!(asn);
                }
            }
            let bandwidth = get(&other_iface, "bandwidthMbps").map(|bw| {
                json!({
                    "tx": f(bw, "tx").unwrap_or(100.0),
                    "rx": f(bw, "rx").unwrap_or(100.0),
                })
            });
            (
                dst,
                Some(dst_port),
                ("loopback-iface", lb),
                Some(bandwidth.unwrap_or_else(|| json!({"tx": 100, "rx": 100}))),
            )
        };

        let mut params = json!({
            "encryption-mode": encryption,
            "dev_id": my_dev,
            "tunnel-id": num,
            "src": my_ip,
            "srcPort": vxlan_port.to_string(),
            "dst": dst,
        });
        if let Some(port) = dst_port {
            params["dstPort"] = json!(port.to_string());
        }
        params[loopback.0] = loopback.1;
        if let Some(bw) = remote_bandwidth {
            params["remoteBandwidthMbps"] = bw;
        }
        if let Some(ns) =
            get(p, "notificationsSettings").filter(|v| obj(v).map(|o| !o.is_empty()) == Some(true))
        {
            params["notificationsSettings"] = ns.clone();
        }

        match encryption.as_str() {
            "none" => {}
            "psk" => {
                // Peer + PSK (finding F9): the fork creates
                // peer tunnels only as IKEv2, so a plain
                // GRE+xfrm peer had to masquerade as a
                // second device document. The stored-key
                // shape is the device form's: tunnelKeys on
                // the tunnel document, generated and
                // persisted at apply when absent, with the
                // same derived /31, SPIs and algorithms.
                // The plain peer is configured from those
                // derived values (read back after apply).
                let keys = match get(p, "tunnelKeys") {
                    Some(k)
                        if ["key1", "key2", "key3", "key4"]
                            .iter()
                            .all(|key| s(k, key).is_some()) =>
                    {
                        k.clone()
                    }
                    _ => {
                        let keys = json!({
                            "key1": random_hex(16),
                            "key2": random_hex(16),
                            "key3": random_hex(16),
                            "key4": random_hex(16),
                        });
                        let mut payload = p.clone();
                        payload["tunnelKeys"] = keys.clone();
                        self.tunnel_key_updates.push((tunnel.id.clone(), payload));
                        keys
                    }
                };
                let sa_ab = json!({
                    "spi": sa1,
                    "crypto-key": s(&keys, "key1").unwrap(),
                    "integr-key": s(&keys, "key2").unwrap(),
                    "crypto-alg": "aes-cbc-128",
                    "integr-alg": "sha-256-128",
                });
                let sa_ba = json!({
                    "spi": sa2,
                    "crypto-key": s(&keys, "key3").unwrap(),
                    "integr-key": s(&keys, "key4").unwrap(),
                    "crypto-alg": "aes-cbc-128",
                    "integr-alg": "sha-256-128",
                });
                params["ipsec"] = if side_a {
                    json!({"local-sa": sa_ab, "remote-sa": sa_ba})
                } else {
                    json!({"local-sa": sa_ba, "remote-sa": sa_ab})
                };
            }
            "ikev2" => {
                params["ikev2"] = self.ikev2_params(tunnel, side_a, &my_iface)?;
            }
            _ => unreachable!(),
        }
        Ok(request("add-tunnel", params))
    }

    fn ikev2_params(
        &self,
        tunnel: &DocRecord,
        side_a: bool,
        my_iface: &Value,
    ) -> Result<Value, String> {
        let p = &tunnel.payload;
        if let Some(peer_id) = get(p, "peer").and_then(ref_id) {
            let peer = self
                .find_doc("peers", &peer_id)
                .ok_or_else(|| format!("apply: peer {peer_id} not found"))?;
            let pp = &peer.payload;
            let mut local_id = s(pp, "localId").unwrap_or_default();
            if local_id == "Automatic" && s(pp, "idType").as_deref() == Some("ip4-addr") {
                local_id = s(my_iface, "PublicIP")
                    .or_else(|| s(my_iface, "IPv4"))
                    .ok_or("apply: no IP on interface to use as peer local ID")?;
            }
            let id_type = |key: &str| match s(pp, key).as_deref() {
                Some("email") => "rfc822".to_string(),
                Some(other) => other.to_string(),
                None => String::new(),
            };
            return Ok(json!({
                "role": "initiator",
                "mode": "psk",
                "psk": s(pp, "psk").unwrap_or_default(),
                "local-device-id-type": id_type("idType"),
                "local-device-id": local_id,
                "remote-device-id-type": id_type("remoteIdType"),
                "remote-device-id": s(pp, "remoteId").unwrap_or_default(),
                "lifetime": i(pp, "sessionLifeTime").unwrap_or_default(),
                "ike_lifetime": i(pp, "ikeLifeTime").unwrap_or_default(),
                "pfs": b(pp, "pfs").unwrap_or(false),
                "ike": {
                    "crypto-alg": s(pp, "ikeCryptoAlg").unwrap_or_default(),
                    "integ-alg": s(pp, "ikeIntegAlg").unwrap_or_default(),
                    "dh-group": s(pp, "ikeDhGroup").unwrap_or_default(),
                    "key-size": i(pp, "ikeKeySize").unwrap_or_default(),
                },
                "esp": {
                    "crypto-alg": s(pp, "espCryptoAlg").unwrap_or_default(),
                    "integ-alg": s(pp, "espIntegAlg").unwrap_or_default(),
                    "dh-group": "",
                    "key-size": i(pp, "espKeySize").unwrap_or_default(),
                },
                "local-ts": {
                    "protocol": s(pp, "localProtocol").unwrap_or_default(),
                    "start-port": s(pp, "localPortRangeStart").unwrap_or_default(),
                    "end-port": s(pp, "localPortRangeEnd").unwrap_or_default(),
                    "start-addr": s(pp, "localIpRangeStart").unwrap_or_default(),
                    "end-addr": s(pp, "localIpRangeEnd").unwrap_or_default(),
                },
                "remote-ts": {
                    "protocol": s(pp, "remoteProtocol").unwrap_or_default(),
                    "start-port": s(pp, "remotePortRangeStart").unwrap_or_default(),
                    "end-port": s(pp, "remotePortRangeEnd").unwrap_or_default(),
                    "start-addr": s(pp, "remoteIpRangeStart").unwrap_or_default(),
                    "end-addr": s(pp, "remoteIpRangeEnd").unwrap_or_default(),
                },
            }));
        }
        let other_ref = if side_a {
            get(p, "deviceB")
        } else {
            get(p, "deviceA")
        };
        let other_id = other_ref
            .and_then(ref_id)
            .ok_or("apply: ikev2 tunnel without a remote device")?;
        let other = self
            .find_device(&other_id)
            .ok_or_else(|| format!("apply: ikev2 remote device {other_id} not found"))?;
        let remote_machine = s(&other.payload, "machineId").unwrap_or_else(|| other_id.clone());
        let certificate = get(&other.payload, "IKEv2")
            .and_then(|v| s(v, "certificate"))
            .unwrap_or_default();
        // The device's own machine id names its local
        // pair (local_certificate_<id>.pem /
        // local_key_<id>.pem, generated on-device by
        // get-device-certificate, ED-02a.1/P6-13b);
        // the agent renders local.certs / the VPP
        // local-key load from it and fails by name
        // when it is absent.
        let local_machine =
            s(&self.device.payload, "machineId").unwrap_or_else(|| self.device.id.clone());
        if side_a {
            Ok(json!({
                "role": "initiator",
                "local-device-id": local_machine,
                "remote-device-id": remote_machine,
                "lifetime": 3600,
                "ike_lifetime": 28800,
                "pfs": true,
                "ike": {
                    "crypto-alg": "aes-cbc",
                    "integ-alg": "hmac-sha2-256-128",
                    "dh-group": "modp-2048",
                    "key-size": 256,
                },
                "esp": {
                    "crypto-alg": "aes-cbc",
                    "integ-alg": "hmac-sha2-256-128",
                    "dh-group": "ecp-256",
                    "key-size": 256,
                },
                "certificate": certificate,
            }))
        } else {
            Ok(json!({
                "role": "responder",
                "local-device-id": local_machine,
                "remote-device-id": remote_machine,
                "certificate": certificate,
            }))
        }
    }
}

/// Fork tunnel MTU: advancedOptions.mtu, else the smaller
/// interface MTU minus the encapsulation header, clamped to
/// 500..=1500. Deliberate deviation from the fork (F25): the
/// fork charges 0 header for unencrypted tunnels, so on a
/// 1500-MTU WAN the MSS clamp came out 1460 and default-MSS
/// segments plus the 50-byte VXLAN overhead (outer Ethernet
/// 14 + IP 20 + UDP 8 + VXLAN 8) blackholed with no PTB.
/// Charging the real 50 keeps the clamp at 1410 there and
/// changes nothing on jumbo WANs (the 1500 cap binds first).
/// Encrypted tunnels keep the fork's 150 (VXLAN + GRE + ESP).
fn tunnel_mtu(adv: &Value, my: &Value, other: Option<&Value>, encryption: &str) -> (i64, i64) {
    let header = if encryption == "none" { 50 } else { 150 };
    let min_iface = i(my, "mtu")
        .unwrap_or(1500)
        .min(other.and_then(|o| i(o, "mtu")).unwrap_or(1500))
        - header;
    // Fork config globalTunnelMtu defaults to 1500.
    let mtu = i(adv, "mtu").unwrap_or(1500).clamp(500, 1500);
    (mtu, mtu.min(min_iface))
}

impl Ctx {
    /// The device's policy slot (`policies.<kind>` =
    /// `{policy, status}`); install states generate, anything
    /// else means the full sync's opening removal stands.
    fn policy_slot(&self, kind: &str) -> Option<String> {
        let slot = get(&self.device.payload, "policies").and_then(|p| get(p, kind))?;
        let status = s(slot, "status").unwrap_or_default();
        if !status.starts_with("install") {
            return None;
        }
        get(slot, "policy").and_then(ref_id)
    }

    fn ml_policy(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        let Some(id) = self.policy_slot("multilink") else {
            return Ok(());
        };
        let doc = self
            .find_doc("mlpolicies", &id)
            .ok_or_else(|| format!("apply: multilink policy {id} not found"))?
            .clone();
        let mut rules = Vec::new();
        for rule in arr(&doc.payload, "rules") {
            if b(rule, "enabled") != Some(true) {
                continue;
            }
            rules.push(json!({
                "id": s(rule, "_id").or_else(|| s(rule, "id")).unwrap_or_default(),
                "priority": i(rule, "priority").unwrap_or_default(),
                "classification": get(rule, "classification").cloned().unwrap_or_else(|| json!({})),
                "apply-on-wan-rx": b(&doc.payload, "applyOnWan").unwrap_or(false),
                "override-default-route": b(&doc.payload, "overrideDefaultRoute")
                    .unwrap_or(false),
                "action": get(rule, "action").cloned().unwrap_or_else(|| json!({})),
            }));
        }
        requests.push(request(
            "add-multilink-policy",
            json!({"id": id, "rules": rules}),
        ));
        Ok(())
    }

    /// Device-specific firewall rules in either stored shape:
    /// `firewallRules` (reflexion) or `firewall.rules` (fork).
    fn device_firewall_rules(&self) -> Vec<Value> {
        let mut rules: Vec<Value> = arr(&self.device.payload, "firewallRules")
            .into_iter()
            .cloned()
            .collect();
        if let Some(fw) = get(&self.device.payload, "firewall") {
            rules.extend(arr(fw, "rules").into_iter().cloned());
        }
        rules
    }

    fn firewall_policy(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        // Global policy rules shift by +10000 so device-specific
        // rules evaluate first (fork getFirewallParameters).
        let mut combined: Vec<(i64, Value, bool)> = Vec::new();
        let mut policy_id: Option<String> = None;
        if let Some(id) = self.policy_slot("firewall") {
            let doc = self
                .find_doc("firewallpolicies", &id)
                .ok_or_else(|| format!("apply: firewall policy {id} not found"))?
                .clone();
            policy_id = Some(id);
            for rule in arr(&doc.payload, "rules") {
                if matches!(
                    firewall_rule_direction(rule)?.as_deref(),
                    Some("inbound" | "outbound")
                ) {
                    combined.push((
                        i(rule, "priority").unwrap_or_default() + 10000,
                        rule.clone(),
                        false,
                    ));
                }
            }
        }
        if b(&self.device.payload, "deviceSpecificRulesEnabled") == Some(true) {
            for rule in self.device_firewall_rules() {
                if matches!(
                    firewall_rule_direction(&rule)?.as_deref(),
                    Some("inbound" | "outbound")
                ) {
                    combined.push((i(&rule, "priority").unwrap_or_default(), rule, true));
                }
            }
        }
        if combined.is_empty() {
            return Ok(());
        }
        combined.sort_by_key(|(priority, _, _)| *priority);

        let keep = |src: Option<&Value>, keys: &[&str]| -> Value {
            let mut out = Map::new();
            if let Some(src) = src {
                for key in keys {
                    if let Some(v) = get(src, key).filter(|v| {
                        !(v.is_string() && v.as_str() == Some("")
                            || v.is_array() && v.as_array().map(Vec::is_empty) == Some(true)
                            || v.is_object() && v.as_object().map(Map::is_empty) == Some(true))
                    }) {
                        out.insert(key.to_string(), v.clone());
                    }
                }
            }
            Value::Object(out)
        };

        let mut outbound = Vec::new();
        let mut inbound: Map<String, Value> = Map::new();
        for (priority, rule, device_specific) in &combined {
            let classification = get(rule, "classification")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let id = s(rule, "_id").or_else(|| s(rule, "id")).unwrap_or_default();
            // F82 audit: a present classification field
            // the agent cannot read exactly fails
            // generation by name instead of widening or
            // vanishing on the way to the agent.
            validate_firewall_classification(&id, &classification)?;
            // Both sides keep the stored wrapper shape
            // (`source.ipPort`, `destination.ipProtoPort`,
            // trafficId/trafficTags beside them) in both
            // directions. F82 was the inbound destination
            // alone flattening `ipProtoPort`'s contents
            // into `destination`, where the agent never
            // looks, so port-forward / nat1to1 rules in
            // the saved shape always failed apply and
            // edgeAccess rules silently widened to every
            // WAN interface with no port/protocol match.
            let mut class = Map::new();
            let mut source = keep(
                get(&classification, "source"),
                &["trafficId", "trafficTags", "ipPort"],
            );
            normalise_firewall_side(&mut source);
            if !source.as_object().map(Map::is_empty).unwrap_or(true) {
                class.insert("source".into(), source);
            }
            let mut dest = keep(
                get(&classification, "destination"),
                &["trafficId", "trafficTags", "ipProtoPort"],
            );
            normalise_firewall_side(&mut dest);
            if !dest.as_object().map(Map::is_empty).unwrap_or(true) {
                class.insert("destination".into(), dest);
            }
            let permit = match s(rule, "action").as_deref() {
                Some("allow") => true,
                Some("deny") => false,
                _ => {
                    return Err(format!(
                        "apply: firewall rule {id}: action is not allow or deny"
                    ));
                }
            };
            match s(rule, "direction").as_deref() {
                Some("outbound") => {
                    let mut action = json!({"permit": permit});
                    let ifaces: Vec<Value> = arr(rule, "interfaces").into_iter().cloned().collect();
                    if *device_specific && !ifaces.is_empty() {
                        if ifaces
                            .iter()
                            .any(|iface| iface.as_str().map(str::is_empty).unwrap_or(true))
                        {
                            return Err(format!(
                                "apply: firewall rule {id}: interfaces carries a non-string entry"
                            ));
                        }
                        action["interfaces"] = json!(ifaces);
                    }
                    outbound.push(json!({
                        "id": id,
                        "priority": priority,
                        "classification": Value::Object(class),
                        "action": action,
                    }));
                }
                Some("inbound") => {
                    // Absent kind is the original's
                    // edgeAccess default; a present kind
                    // outside the three known forms fails
                    // by name instead of falling into the
                    // edgeAccess bucket.
                    let kind = match get(rule, "inbound") {
                        None => "edgeAccess".to_string(),
                        Some(_) => match s(rule, "inbound").as_deref() {
                            Some(kind @ ("edgeAccess" | "portForward" | "nat1to1")) => {
                                kind.to_string()
                            }
                            _ => {
                                return Err(format!(
                                    "apply: firewall rule {id}: inbound kind is not edgeAccess, portForward or nat1to1"
                                ));
                            }
                        },
                    };
                    let internal_ip = |rule: &Value| -> Result<String, String> {
                        s(rule, "internalIP")
                            .filter(|ip| ip.trim().parse::<IpAddr>().is_ok())
                            .ok_or_else(|| {
                                format!(
                                    "apply: firewall rule {id}: {kind} without a parseable internalIP"
                                )
                            })
                    };
                    let action = match kind.as_str() {
                        "nat1to1" => json!({
                            "internalIP": internal_ip(rule)?,
                        }),
                        "portForward" => {
                            let internal_start = i(rule, "internalPortStart")
                                .filter(|port| (1..=65535).contains(port))
                                .ok_or_else(|| {
                                    format!(
                                        "apply: firewall rule {id}: portForward without a parseable internalPortStart"
                                    )
                                })?;
                            json!({
                                "internalIP": internal_ip(rule)?,
                                "internalPortStart": internal_start,
                            })
                        }
                        _ => json!({"permit": permit}),
                    };
                    let bucket = inbound.entry(kind).or_insert_with(|| json!({"rules": []}));
                    bucket["rules"]
                        .as_array_mut()
                        .expect("rules array")
                        .push(json!({
                            "id": id,
                            "priority": priority,
                            "classification": Value::Object(class),
                            "action": action,
                        }));
                }
                _ => unreachable!(),
            }
        }
        requests.push(request(
            "add-firewall-policy",
            json!({
                "id": policy_id.unwrap_or_else(|| "device-specific".into()),
                "outbound": {"rules": outbound},
                "inbound": Value::Object(inbound),
            }),
        ));
        Ok(())
    }

    fn lan_nat_policy(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        let mut rules: Vec<Value> = self
            .device_firewall_rules()
            .into_iter()
            .filter(|r| {
                b(r, "enabled") == Some(true) && s(r, "direction").as_deref() == Some("lanNat")
            })
            .collect();
        rules.sort_by_key(|r| i(r, "priority").unwrap_or_default());
        if rules.is_empty() {
            return Ok(());
        }
        let mut entries = Vec::new();
        for rule in &rules {
            let classification = get(rule, "classification");
            let source = classification
                .and_then(|c| get(c, "source"))
                .and_then(|src| get(src, "lanNat"))
                .cloned();
            let destination = classification
                .and_then(|c| get(c, "destination"))
                .and_then(|dst| get(dst, "lanNat"))
                .cloned();
            // The canonical saved shape is the original's
            // (F30): the source pair `{interface, match,
            // action}` is required, the destination pair
            // is optional — the fork backend passes
            // `classification.destination.lanNat` through
            // as `undefined` when absent, and the return
            // translation is derived from the source pair
            // on every data plane, never stored. An absent
            // or empty destination object is omitted from
            // the wire entry; a stored pre-F30
            // kernel-workaround rule (WAN egress in
            // `source.interface`, inverse destination
            // pair) passes through verbatim and the agent
            // migrates it on read.
            let Some(source) = source else {
                return Err("apply: lanNat rule without classification source lanNat".into());
            };
            let mut entry = json!({"source": source});
            if let Some(destination) = destination {
                let empty = destination
                    .as_object()
                    .is_some_and(|object| object.is_empty());
                if !empty && !destination.is_null() {
                    entry["destination"] = destination;
                }
            }
            entries.push(entry);
        }
        requests.push(request(
            "add-lan-nat-policy",
            json!({"nat44-1to1": entries}),
        ));
        Ok(())
    }

    fn qos_policy(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        // Interface-specific policies on assigned WAN interfaces
        // (fork getQOSParameters collects exactly those).
        let mut by_policy: BTreeMap<String, Value> = BTreeMap::new();
        for iface in self.interfaces_of(&self.device.clone()) {
            if b(iface, "isAssigned") != Some(true) || s(iface, "type").as_deref() != Some("WAN") {
                continue;
            }
            let Some(policy_ref) = get(iface, "qosPolicy") else {
                continue;
            };
            let policy_id = ref_id(policy_ref).ok_or("apply: interface qosPolicy without id")?;
            let dev_id = s(iface, "devId").unwrap_or_default();
            if !by_policy.contains_key(&policy_id) {
                let doc = self
                    .find_doc("qospolicies", &policy_id)
                    .ok_or_else(|| format!("apply: qos policy {policy_id} not found"))?
                    .clone();
                by_policy.insert(policy_id.clone(), convert_qos(&doc.payload));
            }
            by_policy.get_mut(&policy_id).expect("inserted")["interfaces"]
                .as_array_mut()
                .expect("interfaces array")
                .push(json!(dev_id));
        }
        if by_policy.is_empty() {
            if self.policy_slot("qos").is_some() {
                self.notes.push(
                    "apply: a device-level qos policy is installed but no assigned WAN \
                     interface carries a qosPolicy; the fork generation sends interface \
                     policies only, so nothing was generated"
                        .into(),
                );
            }
            return Ok(());
        }
        let policies: Vec<Value> = by_policy.into_values().collect();
        requests.push(request("add-qos-policy", json!({"policies": policies})));
        Ok(())
    }

    fn qos_traffic_map(&mut self, requests: &mut Vec<Value>) {
        // Fork getFullTrafficMap: predefined classes with default
        // queue mapping, stored overrides converted to the agent
        // queue names. Sent on every full sync.
        const CLASSES: &[&str] = &[
            "default",
            "real-time",
            "signaling",
            "telephony",
            "broadcast-video",
            "network-control",
            "oam",
            "high-throughput",
            "multimedia-conferencing",
            "multimedia-streaming",
            "low-latency",
        ];
        let mut map = Map::new();
        for class in CLASSES {
            let high = match *class {
                "real-time" | "telephony" | "low-latency" | "multimedia-conferencing" => {
                    "realtimeQueue"
                }
                "network-control" | "signaling" | "oam" => "controlSignalingQueue",
                _ => "primeSelectQueue",
            };
            map.insert(
                class.to_string(),
                json!({
                    "low": "bestEffortQueue",
                    "medium": "standardSelectQueue",
                    "high": high,
                }),
            );
        }
        if let Some(doc) = self.docs("qosTrafficMap").first() {
            if let Some(stored) = get(&doc.payload, "trafficMap").and_then(Value::as_object) {
                for (class, importances) in stored {
                    let Some(entry) = map.get_mut(class) else {
                        continue;
                    };
                    if let Some(importances) = importances.as_object() {
                        for (importance, queue) in importances {
                            if let Some(queue) = queue.as_str() {
                                entry[importance] = json!(format!("{}Queue", camel(queue)));
                            }
                        }
                    }
                }
            }
        }
        requests.push(request("add-qos-traffic-map", Value::Object(map)));
    }

    fn app_identification(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        let clients = get(&self.device.payload, "appIdentification")
            .map(|a| arr(a, "clients").len())
            .unwrap_or(0);
        if clients == 0 {
            return Ok(());
        }
        let mut applications = Vec::new();
        for doc in self.docs("appidentifications") {
            let p = &doc.payload;
            applications.push(json!({
                "id": s(p, "id").unwrap_or_else(|| doc.id.clone()),
                "name": s(p, "name").unwrap_or_default(),
                "category": s(p, "category").unwrap_or_default(),
                "serviceClass": s(p, "serviceClass").unwrap_or_default(),
                "importance": s(p, "importance").unwrap_or_default(),
                "rules": arr(p, "rules").into_iter().cloned().collect::<Vec<_>>(),
            }));
        }
        requests.push(request(
            "add-application",
            json!({"applications": applications}),
        ));
        Ok(())
    }

    fn applications(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        // Stored applications in a sync status become install
        // tasks. The agent verb params are identifier/name/
        // applicationParams; a stored entry that cannot supply
        // an identifier fails loudly instead of vanishing.
        const SYNC_STATUSES: &[&str] = &[
            "installed",
            "installing",
            "installation failed",
            "configuration failed",
        ];
        for app in arr(&self.device.payload, "applications") {
            let status = s(app, "status").unwrap_or_default();
            if !SYNC_STATUSES.contains(&status.as_str()) {
                continue;
            }
            let identifier = s(app, "identifier")
                .or_else(|| get(app, "app").and_then(|a| s(a, "identifier")))
                .or_else(|| get(app, "app").and_then(ref_id))
                .ok_or_else(|| {
                    format!("apply: application in status {status} without identifier")
                })?;
            let name = s(app, "name")
                .or_else(|| get(app, "app").and_then(|a| s(a, "name")))
                .unwrap_or_else(|| identifier.clone());
            let params = get(app, "applicationParams")
                .or_else(|| get(app, "params"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            requests.push(request(
                "add-app-install",
                json!({
                    "identifier": identifier,
                    "name": name,
                    "applicationParams": params,
                }),
            ));
        }
        Ok(())
    }

    fn notifications(&mut self, requests: &mut Vec<Value>) {
        // The agent translation layer has no
        // add-notifications-config verb (sending it fails the
        // whole set), so stored rules are disclosed by count.
        let _ = requests;
        let rules = self
            .docs("notificationsConf")
            .first()
            .map(|doc| arr(&doc.payload, "rules").len())
            .unwrap_or(0);
        if rules > 0 {
            self.notes.push(format!(
                "apply: {rules} notification rule(s) stored; the agent has no \
                 add-notifications-config translation, so they were not generated"
            ));
        }
    }

    fn vrrp(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        for group in self.docs("vrrp").to_vec() {
            for member in arr(&group.payload, "devices") {
                let dev = get(member, "device").and_then(ref_id);
                if dev.as_deref() != Some(self.device.id.as_str())
                    && dev.as_deref() != s(&self.device.payload, "machineId").as_deref()
                {
                    continue;
                }
                let mut track = Vec::new();
                for t in arr(member, "trackInterfacesOptional") {
                    if let Some(dev_id) = t.as_str() {
                        track.push(json!({"devId": dev_id, "isMandatory": false}));
                    }
                }
                for t in arr(member, "trackInterfacesMandatory") {
                    if let Some(dev_id) = t.as_str() {
                        track.push(json!({"devId": dev_id, "isMandatory": true}));
                    }
                }
                requests.push(request(
                    "add-vrrp-group",
                    json!({
                        "virtualRouterId": i(&group.payload, "virtualRouterId")
                            .unwrap_or_default(),
                        "virtualIp": s(&group.payload, "virtualIp").unwrap_or_default(),
                        "preemption": b(&group.payload, "preemption").unwrap_or(false),
                        "acceptMode": b(&group.payload, "acceptMode").unwrap_or(false),
                        "priority": i(member, "priority").unwrap_or_default(),
                        "trackInterfaces": track,
                        "devId": s(member, "interface").unwrap_or_default(),
                    }),
                ));
            }
        }
        Ok(())
    }

    /// ED-17 healing policies: no stored resource exists yet;
    /// a device-payload array passes through verbatim.
    fn healing(&mut self, requests: &mut Vec<Value>) -> Result<(), String> {
        for policy in arr(&self.device.payload, "healingPolicies") {
            if !policy.is_object() {
                return Err("apply: healingPolicies entry is not an object".into());
            }
            requests.push(request("add-healing-policy", policy.clone()));
        }
        Ok(())
    }
}

/// Fork convertParameters: stored QoS policy -> agent shape.
fn convert_qos(policy: &Value) -> Value {
    let advanced = b(policy, "advanced").unwrap_or(false);
    let outbound = get(policy, "outbound")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let dscp = |queue: &Value| -> String {
        if advanced {
            s(queue, "dscpRewrite").unwrap_or_else(|| "CS0".into())
        } else {
            "CS0".into()
        }
    };
    let realtime = get(&outbound, "realtime")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mut scheduling = Map::new();
    scheduling.insert(
        "realtimeQueue".into(),
        json!({
            "bandwidthLimitPercent": f(&realtime, "bandwidthLimitPercent").unwrap_or(0.0),
            "dscpRewrite": dscp(&realtime),
        }),
    );
    for queue in [
        "control-signaling",
        "prime-select",
        "standard-select",
        "best-effort",
    ] {
        if let Some(stored) = get(&outbound, queue) {
            scheduling.insert(
                format!("{}Queue", camel(queue)),
                json!({
                    "weight": f(stored, "weight").unwrap_or(0.0),
                    "dscpRewrite": dscp(stored),
                }),
            );
        }
    }
    let policer = get(policy, "inbound")
        .and_then(|inbound| get(inbound, "policerBandwidthLimitPercent"))
        .cloned()
        .unwrap_or_else(|| json!({"high": 100, "medium": 80, "low": 65}));
    json!({
        "name": s(policy, "name").unwrap_or_default(),
        "interfaces": [],
        "inbound": {"policerBandwidthLimitPercent": {
            "high": f(&policer, "high").unwrap_or(100.0),
            "medium": f(&policer, "medium").unwrap_or(80.0),
            "low": f(&policer, "low").unwrap_or(65.0),
        }},
        "outbound": {"scheduling": Value::Object(scheduling)},
    })
}

fn camel(kebab: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in kebab.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::DocRecord;

    #[test]
    fn metric_save_validation_scopes_like_apply() {
        // F60: accepted forms and range.
        for ok in [
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":0}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":1999999999}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":"100"}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":100.0}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true}]),
            // Out of apply scope: LAN, unassigned, NONE.
            json!([{"devId":"lan1","type":"LAN","isAssigned":true,"metric":-1}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":false,"metric":-1}]),
            json!([{"devId":"wan1","type":"NONE","isAssigned":true,"metric":-1}]),
        ] {
            assert!(validate_metric_interfaces(&ok).is_ok(), "{ok}");
        }
        for bad in [
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":-1}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":2000000000}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":"abc"}]),
            json!([{"devId":"wan1","type":"WAN","isAssigned":true,"metric":1.5}]),
            json!([{"devId":"wan1","isAssigned":true,"gateway6":"fe80::1","metric":-1}]),
        ] {
            let err = validate_metric_interfaces(&bad).unwrap_err();
            assert!(err.contains("interface wan1 metric"), "{err}");
        }
        assert!(validate_metric_static_routes(
            &json!([{"destination":"0.0.0.0/0","metric":"100"}])
        )
        .is_ok());
        assert!(validate_metric_static_routes(
            &json!([{"destination":"0.0.0.0/0","metric":-1,"pending":true}])
        )
        .is_ok());
        let err = validate_metric_static_routes(
            &json!([{"destination":"0.0.0.0/0","metric":2000000000}]),
        )
        .unwrap_err();
        assert!(err.contains("static route 0.0.0.0/0 metric"), "{err}");
    }

    #[test]
    fn gateway6_pairing_rules() {
        // F57 stage 1: absent/empty is the existing shape
        // and always valid; addr6 alone stays valid.
        for ok in [
            json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                    "gateway": "192.168.1.1"}]),
            json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                    "addr6": "2001:db8::2/64", "gateway6": ""}]),
            json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                    "addr6": "2001:db8::2/64"}]),
            // Dual-stack and link-local gateway, split addr6.
            json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                    "IPv6": "2001:db8::2", "IPv6Mask": "64",
                    "gateway6": "fe80::1"}]),
            // v6-only steering: no IPv4 gateway, type inferred.
            json!([{"devId": "pci:0000:00:08.00",
                    "addr6": "2001:db8::2/64", "gateway6": "2001:db8::1"}]),
        ] {
            assert!(validate_gateway6_interfaces(&ok).is_ok(), "{ok}");
        }
        for (bad, needle) in [
            (
                json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                     "addr6": "2001:db8::2/64", "gateway6": "192.168.1.1"}]),
                "not a bare IPv6",
            ),
            (
                json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                     "addr6": "2001:db8::2/64", "gateway6": "2001:db8::1/64"}]),
                "not a bare IPv6",
            ),
            (
                json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                     "addr6": "2001:db8::2/64", "gateway6": "fe80::1%enp0s8"}]),
                "not a bare IPv6",
            ),
            (
                json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                     "gateway6": "2001:db8::1"}]),
                "requires a valid IPv6 addr6",
            ),
            (
                json!([{"devId": "pci:0000:00:08.00", "type": "LAN",
                     "addr6": "2001:db8::2/64", "gateway6": "2001:db8::1"}]),
                "only valid on a WAN",
            ),
            (
                json!([{"devId": "pci:0000:00:08.00", "type": "WAN",
                     "addr6": "2001:db8::2/64", "gateway6": 42}]),
                "must be an IPv6 address string",
            ),
        ] {
            let err = validate_gateway6_interfaces(&bad).unwrap_err();
            assert!(err.contains(needle), "{err} lacks {needle}");
            assert!(
                err.contains("pci:0000:00:08.00"),
                "{err} names the interface"
            );
        }
    }

    #[test]
    fn tunnel_mtu_charges_vxlan_overhead_for_unencrypted() {
        // F25: 1500 WAN, no advancedOptions.mtu: clamp base
        // 1450 (MSS 1410), not the fork's 1500 (MSS 1460).
        let adv = json!({});
        let iface = json!({"mtu": 1500});
        assert_eq!(tunnel_mtu(&adv, &iface, Some(&iface), "none"), (1500, 1450));
        assert_eq!(tunnel_mtu(&adv, &iface, Some(&iface), "psk"), (1500, 1350));
        // Jumbo WAN: the 1500 cap binds, fork value kept.
        let jumbo = json!({"mtu": 9000});
        assert_eq!(tunnel_mtu(&adv, &jumbo, Some(&jumbo), "none"), (1500, 1500));
        // Operator mtu still wins for the loopback MTU.
        let adv = json!({"mtu": 1450});
        assert_eq!(tunnel_mtu(&adv, &iface, Some(&iface), "none"), (1450, 1450));
    }

    async fn seeded_store() -> (Store, DeviceRecord) {
        let store = Store::connect("sqlite::memory:").await.unwrap();
        store.init_schema().await.unwrap();
        store.init_resource_schema().await.unwrap();
        store.init_device_schema().await.unwrap();
        store.init_doc_schema().await.unwrap();
        store
            .insert_organization(&OrganizationRecord {
                id: "org1".into(),
                account_id: "acct1".into(),
                name: "Fleet".into(),
                payload: json!({
                    "name": "Fleet",
                    "vxlanPort": "4789",
                    "tunnelRange": "10.100.0.0",
                    "encryptionMethod": "psk",
                }),
            })
            .await
            .unwrap();
        let wan = json!({
            "_id": "if-wan-a", "devId": "pci:0000:00:08.00", "name": "enp0s8",
            "type": "WAN", "isAssigned": true, "IPv4": "192.168.1.78",
            "IPv4Mask": "24", "gateway": "192.168.1.1", "metric": 100,
            "pathlabels": ["label1"], "qosPolicy": "qos1",
            "monitorInternet": "mon1", "deviceType": "dpdk", "mtu": 1500,
            "wanNatEnabled": false, "wanNatAddresses": ["192.168.1.99"],
        });
        let lan = json!({
            "_id": "if-lan-a", "devId": "pci:0000:00:09.00", "name": "enp0s9",
            "type": "LAN", "isAssigned": true, "IPv4": "192.168.50.1",
            "IPv4Mask": "24", "addr6": "fd00:50::1/64",
            "deviceType": "dpdk", "mtu": 1500,
        });
        let device = DeviceRecord {
            id: "dev-a".into(),
            org_id: "org1".into(),
            name: "edge-a".into(),
            payload: json!({
                "name": "edge-a", "machineId": "machine-a",
                "interfaces": [wan, lan],
                "staticRoutes": [{
                    "destination": "10.20.0.0/16", "gateway": "192.168.50.254",
                    "ifname": "pci:0000:00:09.00", "metric": 10,
                }],
                "ospf": {"routerId": "1.1.1.1", "custom": "redistribute connected"},
                "dhcp": [{
                    "interface": "pci:0000:00:09.00",
                    "range_start": "192.168.50.100", "range_end": "192.168.50.200",
                    "dns": "192.168.50.1", "options": [],
                }],
                "policies": {
                    "multilink": {"policy": "ml1", "status": "installed"},
                    "firewall": {"policy": "fw1", "status": "installed"},
                },
                "deviceSpecificRulesEnabled": true,
                "firewallRules": [{
                    "_id": "r-local", "priority": 5, "enabled": true,
                    "direction": "outbound", "action": "deny",
                    "classification": {
                        "source": {"trafficId": "", "ipPort": {}},
                        "destination": {"trafficTags": [],
                                        "ipProtoPort": {"ip": "203.0.113.0/24"}},
                    },
                }, {
                    "_id": "r-lannat", "priority": 6, "enabled": true,
                    "direction": "lanNat", "action": "allow",
                    "classification": {
                        // Canonical LAN-NAT shape (F30):
                        // source pair only, destination
                        // absent as on the original.
                        "source": {"lanNat": {
                            "interface": "pci:0000:00:09.00",
                            "match": "192.168.50.0/24",
                            "action": "10.50.0.0/24",
                        }},
                    },
                }],
                "appIdentification": {"clients": ["firewall"]},
                "edgeLoopbacks": [{"name": "lb0", "ip": "10.99.0.1/32"}],
            }),
        };
        store.insert_device(&device).await.unwrap();
        store
            .insert_device(&DeviceRecord {
                id: "dev-b".into(),
                org_id: "org1".into(),
                name: "edge-b".into(),
                payload: json!({
                    "name": "edge-b", "machineId": "machine-b",
                    "interfaces": [{
                        "_id": "if-wan-b", "devId": "pci:0000:00:08.00",
                        "name": "enp0s8", "type": "WAN", "isAssigned": true,
                        "IPv4": "198.51.100.2", "IPv4Mask": "24",
                        "gateway": "198.51.100.1", "deviceType": "dpdk",
                    }],
                }),
            })
            .await
            .unwrap();
        let docs: Vec<(&str, &str, Value)> = vec![
            (
                "pathlabels",
                "label1",
                json!({"name": "dia-a", "type": "DIA"}),
            ),
            (
                "linkmonitors",
                "mon1",
                json!({"name": "m", "type": "icmp", "servers": ["8.8.8.8"],
                       "timeout": 1000, "attempts": 4, "threshold": 50}),
            ),
            (
                "tunnels",
                "tun1",
                json!({
                    "num": 1, "isActive": true, "isPending": false,
                    "deviceA": "dev-a", "deviceB": "dev-b",
                    "interfaceA": "if-wan-a", "interfaceB": "if-wan-b",
                    "encryptionMethod": "psk", "pathlabel": "label1",
                    "advancedOptions": {"routing": "ospf"},
                }),
            ),
            (
                "mlpolicies",
                "ml1",
                json!({
                    "name": "ml", "applyOnWan": false,
                    "overrideDefaultRoute": true,
                    "rules": [{
                        "_id": "mlr1", "priority": 1, "enabled": true,
                        "classification": {"prefix": "0.0.0.0/0"},
                        "action": {"links": [{"labels": ["dia-a"]}],
                                   "order": "priority", "fallback": "drop"},
                    }],
                }),
            ),
            (
                "firewallpolicies",
                "fw1",
                json!({
                    "name": "fw",
                    "rules": [{
                        "_id": "r-global", "priority": 1, "enabled": true,
                        "direction": "outbound", "action": "allow",
                        "classification": {},
                    }],
                }),
            ),
            (
                "qospolicies",
                "qos1",
                json!({
                    "name": "qos", "advanced": false,
                    "outbound": {
                        "realtime": {"bandwidthLimitPercent": 30},
                        "best-effort": {"weight": 10},
                    },
                    "inbound": {"policerBandwidthLimitPercent":
                        {"high": 100, "medium": 80, "low": 65}},
                    "rules": [],
                }),
            ),
            (
                "appidentifications",
                "app1",
                json!({
                    "name": "dns", "category": "network",
                    "serviceClass": "network-control", "importance": "high",
                    "rules": [{"ip": "8.8.8.8/32", "ports": "53", "protocol": "udp"}],
                }),
            ),
            (
                "notificationsConf",
                "notif1",
                json!({"rules": [{"event": "device-down"}]}),
            ),
            (
                "vrrp",
                "vrrp1",
                json!({
                    "name": "gw", "virtualRouterId": 7,
                    "virtualIp": "192.168.50.254", "preemption": true,
                    "acceptMode": false,
                    "devices": [{
                        "device": "dev-a", "interface": "pci:0000:00:09.00",
                        "priority": 200,
                        "trackInterfacesMandatory": ["pci:0000:00:08.00"],
                    }],
                }),
            ),
        ];
        for (collection, id, payload) in docs {
            store
                .insert_doc(&DocRecord {
                    collection: collection.into(),
                    id: id.into(),
                    org_id: "org1".into(),
                    account_id: String::new(),
                    payload,
                })
                .await
                .unwrap();
        }
        (store, device)
    }

    fn verb<'a>(requests: &'a [Value], name: &str) -> Option<&'a Value> {
        requests
            .iter()
            .find(|r| r["message"].as_str() == Some(name))
            .map(|r| &r["params"])
    }

    #[tokio::test]
    async fn gateway6_crosses_the_add_interface_boundary() {
        // F57 stage 1 cross-boundary fixture: the exact
        // params shape stage 2 (agent) consumes. Dual-stack
        // WAN: gateway and gateway6 side by side, addr6
        // CIDR present, same DIA labels, gateway6
        // canonicalised. Absent gateway6 stays absent.
        let (store, mut device) = seeded_store().await;
        let wan = &mut device.payload["interfaces"][0];
        wan["addr6"] = json!("2001:db8:1::2/64");
        wan["gateway6"] = json!("2001:0db8:0001:0000:0000:0000:0000:0001");
        let generated = generate(&store, &device).await.unwrap();
        let interfaces: Vec<&Value> = generated
            .requests
            .iter()
            .filter(|r| r["message"].as_str() == Some("add-interface"))
            .map(|r| &r["params"])
            .collect();
        let wan = interfaces[0];
        assert_eq!(wan["dev_id"], "pci:0000:00:08.00");
        assert_eq!(wan["type"], "WAN");
        assert_eq!(wan["addr"], "192.168.1.78/24");
        assert_eq!(wan["addr6"], "2001:db8:1::2/64");
        assert_eq!(wan["gateway"], "192.168.1.1");
        assert_eq!(wan["gateway6"], "2001:db8:1::1");
        assert_eq!(wan["multilink"]["labels"], json!(["dia-a"]));
        assert!(interfaces[1].get("gateway6").is_none(), "LAN carries none");

        // v6-only steering: no IPv4 gateway and no stored
        // type -- gateway6 alone infers WAN and no
        // `gateway` key is invented.
        let (store, mut device) = seeded_store().await;
        let wan = &mut device.payload["interfaces"][0];
        wan.as_object_mut().unwrap().remove("gateway");
        wan.as_object_mut().unwrap().remove("type");
        wan["addr6"] = json!("2001:db8:1::2/64");
        wan["gateway6"] = json!("fe80::1");
        let generated = generate(&store, &device).await.unwrap();
        let wan = generated
            .requests
            .iter()
            .find(|r| {
                r["message"].as_str() == Some("add-interface")
                    && r["params"]["dev_id"] == "pci:0000:00:08.00"
            })
            .map(|r| &r["params"])
            .unwrap();
        assert_eq!(wan["type"], "WAN");
        assert_eq!(wan["gateway6"], "fe80::1");
        assert!(wan.get("gateway").is_none());

        // Unpaired stored gateway6 fails generation by
        // name instead of reaching the agent.
        let (store, mut device) = seeded_store().await;
        device.payload["interfaces"][0]["gateway6"] = json!("2001:db8:1::1");
        let err = generate(&store, &device).await.err().unwrap();
        assert!(err.contains("gateway6"), "{err}");
        assert!(err.contains("addr6"), "{err}");
    }

    #[tokio::test]
    async fn bridge_group_addr6_crosses_the_add_switch_boundary() {
        // F73: the seeded LAN (192.168.50.1/24,
        // fd00:50::1/64) plus a second LAN sharing the
        // IPv4 CIDR forms a bridge group; the shared
        // addr6 rides add-switch so the agent programs
        // it on the bridge. Disagreement or a partial
        // addr6 fails generation by name; no addr6
        // generates the pre-F73 request unchanged.
        let second_lan = |addr6: Option<&str>| {
            let mut iface = json!({
                "_id": "if-lan-b", "devId": "pci:0000:00:0a.00", "name": "enp0s10",
                "type": "LAN", "isAssigned": true, "IPv4": "192.168.50.1",
                "IPv4Mask": "24", "deviceType": "dpdk", "mtu": 1500,
            });
            if let Some(addr6) = addr6 {
                iface["addr6"] = json!(addr6);
            }
            iface
        };

        // Shared addr6 (the second member in expanded
        // spelling): one canonical bridge addr6.
        let (store, mut device) = seeded_store().await;
        device.payload["interfaces"]
            .as_array_mut()
            .unwrap()
            .push(second_lan(Some(
                "fd00:0050:0000:0000:0000:0000:0000:0001/64",
            )));
        let generated = generate(&store, &device).await.unwrap();
        let switch = verb(&generated.requests, "add-switch").expect("bridge group");
        assert_eq!(switch["addr"], "192.168.50.1/24");
        assert_eq!(switch["addr6"], "fd00:50::1/64");

        // Mismatched addr6: named failure, no request set.
        let (store, mut device) = seeded_store().await;
        device.payload["interfaces"]
            .as_array_mut()
            .unwrap()
            .push(second_lan(Some("fd00:50::2/64")));
        let err = generate(&store, &device).await.err().unwrap();
        assert!(err.contains("bridge group 192.168.50.1/24"), "{err}");
        assert!(err.contains("disagree on addr6"), "{err}");
        assert!(err.contains("pci:0000:00:09.00=fd00:50::1/64"), "{err}");
        assert!(err.contains("pci:0000:00:0a.00=fd00:50::2/64"), "{err}");

        // Partial addr6 (only the seeded member carries
        // one): named failure.
        let (store, mut device) = seeded_store().await;
        device.payload["interfaces"]
            .as_array_mut()
            .unwrap()
            .push(second_lan(None));
        let err = generate(&store, &device).await.err().unwrap();
        assert!(err.contains("only in part"), "{err}");
        assert!(err.contains("pci:0000:00:0a.00=none"), "{err}");

        // No addr6 anywhere: the pre-F73 request shape.
        let (store, mut device) = seeded_store().await;
        device.payload["interfaces"][1]
            .as_object_mut()
            .unwrap()
            .remove("addr6");
        device.payload["interfaces"]
            .as_array_mut()
            .unwrap()
            .push(second_lan(None));
        let generated = generate(&store, &device).await.unwrap();
        let switch = verb(&generated.requests, "add-switch").expect("bridge group");
        assert_eq!(*switch, json!({"addr": "192.168.50.1/24"}));
    }

    #[tokio::test]
    async fn representative_configuration_generates_the_full_set() {
        let (store, device) = seeded_store().await;
        let generated = generate(&store, &device).await.unwrap();
        let verbs: Vec<&str> = generated
            .requests
            .iter()
            .map(|r| r["message"].as_str().unwrap())
            .collect();
        for expected in [
            "add-vxlan-config",
            "add-interface",
            "add-link-monitor",
            "add-tunnel",
            "add-multilink-policy",
            "add-firewall-policy",
            "add-lan-nat-policy",
            "add-qos-policy",
            "add-qos-traffic-map",
            "add-application",
            "add-vrrp-group",
            "add-ospf",
            "add-route",
            "add-dhcp-config",
        ] {
            assert!(verbs.contains(&expected), "missing {expected} in {verbs:?}");
        }
        // Interface addressing from the split registration shape.
        let interfaces: Vec<&Value> = generated
            .requests
            .iter()
            .filter(|r| r["message"].as_str() == Some("add-interface"))
            .map(|r| &r["params"])
            .collect();
        assert_eq!(interfaces.len(), 3);
        let wan = interfaces[0];
        assert_eq!(wan["dev_id"], "pci:0000:00:08.00");
        assert_eq!(wan["addr"], "192.168.1.78/24");
        assert_eq!(wan["gateway"], "192.168.1.1");
        assert_eq!(wan["multilink"]["labels"][0], "dia-a");
        // Stored WAN NAT opt-out/pool pass through (F4);
        // absent fields stay absent (agent defaults on).
        assert_eq!(wan["wanNatEnabled"], false);
        assert_eq!(wan["wanNatAddresses"][0], "192.168.1.99");
        assert_eq!(interfaces[1]["addr6"], "fd00:50::1/64");
        assert_eq!(interfaces[2]["dev_id"], "loopback:0");
        // Tunnel: derived /31 pair, PSK SAs, keys to persist.
        let tunnel = verb(&generated.requests, "add-tunnel").unwrap();
        assert_eq!(tunnel["tunnel-id"], 1);
        assert_eq!(tunnel["src"], "192.168.1.78");
        assert_eq!(tunnel["dst"], "198.51.100.2");
        assert_eq!(tunnel["loopback-iface"]["addr"], "10.100.0.4/31");
        assert_eq!(tunnel["ipsec"]["local-sa"]["spi"], 4);
        assert_eq!(generated.tunnel_key_updates.len(), 1);
        // Firewall: device rule first, global shifted +10000.
        let firewall = verb(&generated.requests, "add-firewall-policy").unwrap();
        let outbound = firewall["outbound"]["rules"].as_array().unwrap();
        assert_eq!(outbound[0]["id"], "r-local");
        assert_eq!(outbound[0]["action"]["permit"], false);
        // Empty string/array/object classification values are
        // filtered out; the non-empty destination survives.
        assert_eq!(
            outbound[0]["classification"],
            json!({"destination": {"ipProtoPort": {"ip": "203.0.113.0/24"}}})
        );
        assert_eq!(outbound[1]["priority"], 10001);
        // LAN-NAT: the canonical source-only rule passes
        // through with no destination key (F30 — the
        // original omits it; syncgen used to error).
        let lan_nat = verb(&generated.requests, "add-lan-nat-policy").unwrap();
        assert_eq!(
            lan_nat["nat44-1to1"],
            json!([{"source": {
                "interface": "pci:0000:00:09.00",
                "match": "192.168.50.0/24",
                "action": "10.50.0.0/24",
            }}])
        );
        // Link monitor threshold: 50% of 4 attempts = 2.
        let monitor = verb(&generated.requests, "add-link-monitor").unwrap();
        assert_eq!(monitor["icmp"]["threshold"], 2);
        // Notifications are disclosed, not dropped or sent.
        assert!(generated
            .notes
            .iter()
            .any(|note| note.contains("notification rule")));
        assert!(!verbs.contains(&"add-notifications-config"));
    }

    #[tokio::test]
    async fn untranslatable_configuration_fails_loudly() {
        let (store, mut device) = seeded_store().await;
        // Assigned interface with no addressing and no DHCP.
        device.payload["interfaces"][0]
            .as_object_mut()
            .unwrap()
            .remove("IPv4");
        let err = generate(&store, &device).await.err().unwrap();
        assert!(err.contains("no valid IPv4 CIDR"), "{err}");
    }
    /// F9: peer + PSK generates GRE+xfrm parameters with
    /// the fork derivations — pre-seeded keys are used
    /// verbatim, absent keys are generated for persistence.
    #[tokio::test]
    async fn peer_psk_tunnel_generates_derived_sas() {
        let (store, device) = seeded_store().await;
        for (collection, id, payload) in [
            (
                "peers",
                "peer1",
                json!({"name": "plain", "remoteIP": "192.168.1.2",
                       "ips": [], "urls": []}),
            ),
            (
                "tunnels",
                "tun-peer-psk",
                json!({
                    "num": 2, "isActive": true, "isPending": false,
                    "deviceA": "dev-a", "interfaceA": "if-wan-a",
                    "peer": "peer1", "encryptionMethod": "psk",
                    "advancedOptions": {"routing": "static", "mtu": 1400},
                    "tunnelKeys": {
                        "key1": "00000000000000000000000000000001",
                        "key2": "00000000000000000000000000000002",
                        "key3": "00000000000000000000000000000003",
                        "key4": "00000000000000000000000000000004",
                    },
                }),
            ),
            (
                "tunnels",
                "tun-peer-psk-generated",
                json!({
                    "num": 3, "isActive": true, "isPending": false,
                    "deviceA": "dev-a", "interfaceA": "if-wan-a",
                    "peer": "peer1", "encryptionMethod": "psk",
                    "advancedOptions": {"routing": "static"},
                }),
            ),
        ] {
            store
                .insert_doc(&DocRecord {
                    collection: collection.into(),
                    id: id.into(),
                    org_id: "org1".into(),
                    account_id: String::new(),
                    payload,
                })
                .await
                .unwrap();
        }
        let generated = generate(&store, &device).await.unwrap();
        let tunnels: Vec<&Value> = generated
            .requests
            .iter()
            .filter(|r| r["message"].as_str() == Some("add-tunnel"))
            .map(|r| &r["params"])
            .collect();
        let seeded = tunnels
            .iter()
            .find(|params| params["tunnel-id"] == 2)
            .expect("peer psk tunnel generated");
        assert_eq!(seeded["dst"], "192.168.1.2");
        assert_eq!(seeded["peer"]["addr"], "10.100.0.6/31");
        assert_eq!(seeded["ipsec"]["local-sa"]["spi"], 6);
        assert_eq!(seeded["ipsec"]["remote-sa"]["spi"], 7);
        assert_eq!(seeded["ipsec"]["local-sa"]["crypto-alg"], "aes-cbc-128");
        assert_eq!(seeded["ipsec"]["local-sa"]["integr-alg"], "sha-256-128");
        assert_eq!(
            seeded["ipsec"]["local-sa"]["crypto-key"],
            "00000000000000000000000000000001"
        );
        assert_eq!(
            seeded["ipsec"]["remote-sa"]["integr-key"],
            "00000000000000000000000000000004"
        );
        // Absent keys: generated and queued for persistence
        // (plus the seeded store's device-form tunnel).
        let generated_tunnel = tunnels
            .iter()
            .find(|params| params["tunnel-id"] == 3)
            .expect("generated-key peer tunnel");
        assert_eq!(generated_tunnel["peer"]["addr"], "10.100.0.8/31");
        assert_eq!(generated_tunnel["ipsec"]["local-sa"]["spi"], 8);
        let persisted: Vec<&str> = generated
            .tunnel_key_updates
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();
        assert!(
            persisted.contains(&"tun-peer-psk-generated"),
            "{persisted:?}"
        );
        assert!(!persisted.contains(&"tun-peer-psk"), "{persisted:?}");
    }
    /// F40 cross-boundary: a peer IKEv2 tunnel's
    /// generated document must be one the agent's
    /// translator accepts. syncgen emits the original
    /// backend's `integ-alg` spelling (the static-SA
    /// objects are `integr-alg`); the agent read only
    /// the latter for IKEv2, so tranche 11's P6-13a
    /// apply failed by name. This feeds the generated
    /// request through the real agent translation on
    /// the kernel plane and checks the swanctl
    /// rendering, TS string ports included.
    #[tokio::test]
    async fn peer_ikev2_tunnel_generates_a_document_the_agent_accepts() {
        let (store, device) = seeded_store().await;
        for (collection, id, payload) in [
            (
                "peers",
                "peer-ikev2",
                json!({
                    "name": "ikev2-peer", "remoteIP": "192.168.1.2",
                    "ips": [], "urls": [], "psk": "shared-secret",
                    "idType": "fqdn", "localId": "edge-a",
                    "remoteIdType": "fqdn", "remoteId": "edge-b",
                    "sessionLifeTime": 3600, "ikeLifeTime": 28800,
                    "pfs": true,
                    "ikeCryptoAlg": "aes-cbc", "ikeIntegAlg": "hmac-sha2-256-128",
                    "ikeDhGroup": "modp-2048", "ikeKeySize": 256,
                    "espCryptoAlg": "aes-cbc", "espIntegAlg": "hmac-sha2-256-128",
                    "espKeySize": 256,
                    "localProtocol": "tcp",
                    "localPortRangeStart": "8443", "localPortRangeEnd": "8443",
                    "localIpRangeStart": "10.0.0.0", "localIpRangeEnd": "10.0.0.0",
                    "remoteProtocol": "any",
                    "remotePortRangeStart": "0", "remotePortRangeEnd": "65535",
                    "remoteIpRangeStart": "0.0.0.0",
                    "remoteIpRangeEnd": "255.255.255.255",
                }),
            ),
            (
                "tunnels",
                "tun-peer-ikev2",
                json!({
                    "num": 4, "isActive": true, "isPending": false,
                    "deviceA": "dev-a", "interfaceA": "if-wan-a",
                    "peer": "peer-ikev2", "encryptionMethod": "ikev2",
                    "advancedOptions": {"routing": "static"},
                }),
            ),
        ] {
            store
                .insert_doc(&DocRecord {
                    collection: collection.into(),
                    id: id.into(),
                    org_id: "org1".into(),
                    account_id: String::new(),
                    payload,
                })
                .await
                .unwrap();
        }
        let generated = generate(&store, &device).await.unwrap();
        let tunnel = generated
            .requests
            .iter()
            .find(|r| r["message"].as_str() == Some("add-tunnel") && r["params"]["tunnel-id"] == 4)
            .expect("peer ikev2 tunnel generated")
            .clone();
        let ikev2 = &tunnel["params"]["ikev2"];
        assert_eq!(ikev2["ike"]["integ-alg"], "hmac-sha2-256-128");
        assert_eq!(ikev2["esp"]["integ-alg"], "hmac-sha2-256-128");
        assert!(ikev2["ike"].get("integr-alg").is_none());
        assert_eq!(ikev2["local-ts"]["start-port"], "8443");
        // The agent side of the boundary: kernel-plane
        // translation renders the swanctl proposals and
        // the modelled selector instead of failing.
        let names = std::collections::HashMap::from([(
            "pci:0000:00:08.00".to_string(),
            "enp0s8".to_string(),
        )]);
        let plan = reflexion_agent::edge::translate_with_options(
            &[tunnel],
            &names,
            reflexion_agent::edge::ControlPlane::ZebraRs,
            reflexion_agent::edge::DataPlane::Kernel,
        )
        .unwrap();
        let conf = plan
            .host_files
            .iter()
            .find(|file| file.path == "/etc/swanctl/conf.d/reflexion.conf")
            .expect("swanctl host file rendered");
        assert!(
            conf.content.contains("proposals = aes256-sha256-modp2048"),
            "{}",
            conf.content
        );
        assert!(
            conf.content.contains("local_ts = 10.0.0.0/32[tcp/8443]"),
            "{}",
            conf.content
        );
    }

    /// P6-13b cross-boundary: a device-to-device
    /// IKEv2 tunnel's generated document carries the
    /// peer's stored public certificate and both
    /// machine ids, and the agent renders the local
    /// credential on both planes (swanctl local.certs
    /// on kernel, the VPP local-key load on AF-XDP).
    #[tokio::test]
    async fn device_ikev2_certificate_tunnel_crosses_the_boundary() {
        let (store, device) = seeded_store().await;
        // The peer's stored certificate, as
        // get-device-certificate provisioning saved it.
        store
            .mutate_device("dev-b", |fresh| {
                fresh.payload["IKEv2"] = json!({
                    "certificate": "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n",
                    "expireTime": 1_900_000_000u64,
                    "jobQueued": false,
                });
                true
            })
            .await
            .unwrap();
        store
            .insert_doc(&DocRecord {
                collection: "tunnels".into(),
                id: "tun-ikev2-cert".into(),
                org_id: "org1".into(),
                account_id: String::new(),
                payload: json!({
                    "num": 7, "isActive": true, "isPending": false,
                    "deviceA": "dev-a", "deviceB": "dev-b",
                    "interfaceA": "if-wan-a", "interfaceB": "if-wan-b",
                    "encryptionMethod": "ikev2",
                    "advancedOptions": {"routing": "static"},
                }),
            })
            .await
            .unwrap();
        let generated = generate(&store, &device).await.unwrap();
        let tunnel = generated
            .requests
            .iter()
            .find(|r| r["message"].as_str() == Some("add-tunnel") && r["params"]["tunnel-id"] == 7)
            .expect("ikev2 certificate tunnel generated")
            .clone();
        let ikev2 = &tunnel["params"]["ikev2"];
        assert_eq!(ikev2["local-device-id"], "machine-a");
        assert_eq!(ikev2["remote-device-id"], "machine-b");
        // F50: the certificate shape carries no
        // id-type keys (the peer PSK shape does); the
        // agent derives each plane's identity form
        // from the bare machine ids alone.
        assert!(ikev2.get("local-device-id-type").is_none());
        assert!(ikev2.get("remote-device-id-type").is_none());
        assert!(ikev2.get("psk").is_none());
        assert!(ikev2["certificate"]
            .as_str()
            .unwrap()
            .contains("BEGIN CERTIFICATE"));
        let names = std::collections::HashMap::from([(
            "pci:0000:00:08.00".to_string(),
            "enp0s8".to_string(),
        )]);
        // Kernel plane: local.certs + pinned remote.
        let plan = reflexion_agent::edge::translate_with_options(
            std::slice::from_ref(&tunnel),
            &names,
            reflexion_agent::edge::ControlPlane::Frr,
            reflexion_agent::edge::DataPlane::Kernel,
        )
        .unwrap();
        let conf = plan
            .host_files
            .iter()
            .find(|file| file.path == "/etc/swanctl/conf.d/reflexion.conf")
            .expect("swanctl host file rendered");
        assert!(
            conf.content
                .contains("certs = local_certificate_machine-a.pem"),
            "{}",
            conf.content
        );
        assert!(
            conf.content
                .contains("certs = remote_certificate_machine-b.pem"),
            "{}",
            conf.content
        );
        // F50: remote.id is the DN form matching the
        // peer's CN-only certificate subject; no
        // local.id (charon presents CN=machine-a from
        // the local certificate), no bare FQDN remote
        // id, no tunnel-qualified spelling.
        assert!(
            conf.content.contains("id = CN=machine-b"),
            "{}",
            conf.content
        );
        assert!(
            !conf.content.contains("id = machine-b\n"),
            "{}",
            conf.content
        );
        assert!(!conf.content.contains("machine-b-7"), "{}", conf.content);
        assert!(!conf.content.contains("id = machine-a"), "{}", conf.content);
        assert!(!conf.content.contains("CN=machine-a"), "{}", conf.content);
        // VPP plane: local-key load + auth certificate.
        let plan = reflexion_agent::edge::translate_with_options(
            &[tunnel],
            &names,
            reflexion_agent::edge::ControlPlane::Frr,
            reflexion_agent::edge::DataPlane::VppAfXdp,
        )
        .unwrap();
        assert!(plan
            .vpp_api
            .contains(&"ikev2 set local-key machine-a".to_string()));
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_7 auth certificate machine-b".to_string()));
        // F50: both VPP ids tunnel-qualified fqdn
        // (the original's form), mirroring the peer's
        // local machine-b-7 / remote machine-a-7.
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_7 id local fqdn machine-a-7".to_string()));
        assert!(plan
            .vpp_api
            .contains(&"ikev2 profile set tunnel_7 id remote fqdn machine-b-7".to_string()));
    }

    /// G1/G2 cross-boundary (tranche 16): the stored
    /// shapes that silently dropped — an interface
    /// OSPF designation (document string form plus the
    /// ospf object) and BGP `sendCommunity` (kind
    /// string and bool) — generate requests the real
    /// agent translator renders on the kernel and
    /// AF-XDP FRR planes and the zebra-rs plane. The
    /// fixture is syncgen's exact serialized output,
    /// not a hand-written approximation.
    #[tokio::test]
    async fn interface_ospf_and_send_community_cross_the_boundary() {
        let (store, mut device) = seeded_store().await;
        let payload = &mut device.payload;
        payload["interfaces"][0]["routing"] = json!("OSPF");
        payload["interfaces"][0]["ospf"] = json!({"enabled": true, "area": "0.0.0.0", "cost": 10});
        payload["interfaces"][0]["bandwidthMbps"] = json!({"tx": 300.0, "rx": "200"});
        payload["interfaces"][0]["dnsServers"] = json!(["192.168.1.1"]);
        payload["interfaces"][1]["bgp"] = json!(true);
        payload["ospf"] = json!({
            "routerId": "10.10.1.1", "custom": "",
            "helloInterval": 10, "deadInterval": 40,
        });
        payload["bgp"] = json!({
            "enable": true, "localASN": "65001", "routerId": "10.10.1.1",
            "redistributeOspf": "true",
            "neighbors": [
                {"ip": "10.10.1.2/30", "remoteASN": "65002",
                 "sendCommunity": "both", "multiHop": 1},
                {"ip": "10.10.1.6", "remoteASN": 65003,
                 "sendCommunity": true, "multiHop": 1},
            ],
        });
        let generated = generate(&store, &device).await.unwrap();
        let requests: Vec<Value> = generated
            .requests
            .iter()
            .filter(|r| {
                matches!(
                    r["message"].as_str(),
                    Some("add-interface" | "add-ospf" | "add-routing-bgp")
                )
            })
            .cloned()
            .collect();
        // The exact producer shapes.
        let wan = requests
            .iter()
            .find(|r| r["params"]["dev_id"] == "pci:0000:00:08.00")
            .expect("wan add-interface generated");
        assert_eq!(
            wan["params"]["routing"],
            json!([{"protocol": "ospf", "area": "0.0.0.0", "cost": 10}])
        );
        assert_eq!(wan["params"]["bandwidthMbps"]["tx"], 300.0);
        assert_eq!(wan["params"]["bandwidthMbps"]["rx"], 200.0);
        assert_eq!(wan["params"]["dns"], json!(["192.168.1.1"]));
        let bgp = verb(&generated.requests, "add-routing-bgp").expect("bgp generated");
        assert_eq!(bgp["neighbors"][0]["ip"], "10.10.1.2");
        assert_eq!(bgp["neighbors"][0]["sendCommunity"], "both");
        assert_eq!(bgp["neighbors"][1]["sendCommunity"], "all");
        assert_eq!(bgp["networks"], json!([{"ipv4": "192.168.50.1/24"}]));

        let names = std::collections::HashMap::from([
            ("pci:0000:00:08.00".to_string(), "enp0s8".to_string()),
            ("pci:0000:00:09.00".to_string(), "enp0s9".to_string()),
        ]);
        for dataplane in [
            reflexion_agent::edge::DataPlane::Kernel,
            reflexion_agent::edge::DataPlane::VppAfXdp,
        ] {
            let plan = reflexion_agent::edge::translate_with_options(
                &requests,
                &names,
                reflexion_agent::edge::ControlPlane::Frr,
                dataplane,
            )
            .unwrap();
            for expected in [
                " network 192.168.1.78/24 area 0.0.0.0",
                " ip ospf cost 10",
                "  neighbor 10.10.1.2 send-community both",
                "  neighbor 10.10.1.6 send-community all",
                "  network 192.168.50.1/24",
                "route-map flexiwan-redist-lan-nat-rm permit 1",
            ] {
                assert!(
                    plan.frr_config.contains(&expected.to_string()),
                    "{dataplane:?}: {expected} in {:?}",
                    plan.frr_config
                );
            }
            assert!(
                !plan
                    .frr_config
                    .contains(&"  no neighbor 10.10.1.6 send-community all".to_string()),
                "{:?}",
                plan.frr_config
            );
        }
        let plan = reflexion_agent::edge::translate_with_options(
            &requests,
            &names,
            reflexion_agent::edge::ControlPlane::ZebraRs,
            reflexion_agent::edge::DataPlane::Kernel,
        )
        .unwrap();
        let yaml = plan.routing_yaml.join("\n");
        assert!(yaml.contains("if-name: enp0s8"), "{yaml}");
        assert!(yaml.contains("cost: 10"), "{yaml}");
        // The send-community designation is counted on
        // the zebra-rs plane, not silently dropped.
        assert!(
            plan.notes
                .iter()
                .any(|note| note.contains("send-community")),
            "{:?}",
            plan.notes
        );
    }

    /// F82 cross-boundary: inbound firewall rules in
    /// the saved shape (`classification.destination.
    /// ipProtoPort.{interface,ports,protocols}`) must
    /// generate the nested wire shape the agent reads,
    /// on every plane. Tranche 37 leg 8d failed apply
    /// with `portForward without an interface` because
    /// syncgen flattened the ipProtoPort contents into
    /// `destination`; edgeAccess silently widened to
    /// every WAN with no port/protocol match, and the
    /// destination `ip` / source `trafficTags` were
    /// dropped. The fixture is syncgen's exact output
    /// fed through the real agent translator.
    #[tokio::test]
    async fn inbound_firewall_rules_cross_the_boundary() {
        let (store, mut device) = seeded_store().await;
        let rules = device.payload["firewallRules"]
            .as_array_mut()
            .expect("seeded firewallRules");
        rules.push(json!({
            "_id": "r-pf", "priority": 10, "enabled": true,
            "direction": "inbound", "inbound": "portForward",
            "action": "allow", "internalIP": "192.168.50.10",
            "internalPortStart": "8080",
            "classification": {
                "source": {"ipPort": {"ip": "198.51.100.0/24"}},
                "destination": {"ipProtoPort": {
                    "interface": "pci:0000:00:08.00",
                    "ports": 8443, "protocols": "tcp",
                }},
            },
        }));
        rules.push(json!({
            "_id": "r-nat1", "priority": 11, "enabled": true,
            "direction": "inbound", "inbound": "nat1to1",
            "action": "allow", "internalIP": "192.168.50.11",
            "classification": {
                "destination": {"ipProtoPort": {
                    "interface": "pci:0000:00:08.00",
                }},
            },
        }));
        rules.push(json!({
            "_id": "r-edge", "priority": 12, "enabled": true,
            "direction": "inbound", "inbound": "edgeAccess",
            "action": "allow",
            "classification": {
                "source": {"ipPort": {"ip": "198.51.100.0/24"}},
                "destination": {"ipProtoPort": {
                    "ip": "192.168.1.78", "ports": "443",
                    "protocols": ["tcp"],
                    "interface": "pci:0000:00:08.00",
                }},
            },
        }));
        let generated = generate(&store, &device).await.unwrap();
        let firewall = verb(&generated.requests, "add-firewall-policy")
            .expect("firewall generated")
            .clone();
        // Exact producer shape: nested ipProtoPort,
        // numeric ports and lone protocol normalised,
        // destination ip kept, nothing flattened.
        let pf = &firewall["inbound"]["portForward"]["rules"][0];
        assert_eq!(
            pf["classification"]["destination"],
            json!({"ipProtoPort": {
                "interface": "pci:0000:00:08.00",
                "ports": "8443", "protocols": ["tcp"],
            }})
        );
        assert_eq!(pf["action"]["internalPortStart"], 8080);
        let nat1 = &firewall["inbound"]["nat1to1"]["rules"][0];
        assert_eq!(
            nat1["classification"]["destination"],
            json!({"ipProtoPort": {"interface": "pci:0000:00:08.00"}})
        );
        let edge = &firewall["inbound"]["edgeAccess"]["rules"][0];
        assert_eq!(
            edge["classification"]["destination"]["ipProtoPort"]["ip"],
            "192.168.1.78"
        );
        assert!(edge["classification"]["destination"]
            .get("interface")
            .is_none());

        let requests: Vec<Value> = generated
            .requests
            .iter()
            .filter(|r| {
                matches!(
                    r["message"].as_str(),
                    Some("add-interface" | "add-firewall-policy")
                )
            })
            .cloned()
            .collect();
        // Kernel-family plane: DNAT/SNAT and the
        // edgeAccess match render with ports intact.
        let kernel_names = std::collections::HashMap::from([
            ("pci:0000:00:08.00".to_string(), "enp0s8".to_string()),
            ("pci:0000:00:09.00".to_string(), "enp0s9".to_string()),
        ]);
        let plan = reflexion_agent::edge::translate_with_options(
            &requests,
            &kernel_names,
            reflexion_agent::edge::ControlPlane::Frr,
            reflexion_agent::edge::DataPlane::Kernel,
        )
        .unwrap();
        for expected in [
            "nft add rule ip reflexion prerouting iifname \"enp0s8\" ip daddr 192.168.1.78 tcp dport 8443 dnat to 192.168.50.10:8080",
            "nft add rule ip reflexion prerouting iifname \"enp0s8\" ip daddr 192.168.1.78 dnat to 192.168.50.11",
            "nft add rule ip reflexion forward iifname \"enp0s8\" ip saddr 198.51.100.0/24 ip daddr 192.168.1.78 tcp dport 443 accept",
        ] {
            assert!(
                plan.host_commands.contains(&expected.to_string()),
                "{expected} in {:?}",
                plan.host_commands
            );
        }
        // VPP plane: NAT44 static mappings render.
        let vpp_names = std::collections::HashMap::from([
            (
                "pci:0000:00:08.00".to_string(),
                "GigabitEthernet0/8/0".to_string(),
            ),
            (
                "pci:0000:00:09.00".to_string(),
                "GigabitEthernet0/9/0".to_string(),
            ),
            ("loopback:0".to_string(), "loop0".to_string()),
        ]);
        let plan = reflexion_agent::edge::translate_with_options(
            &requests,
            &vpp_names,
            reflexion_agent::edge::ControlPlane::Frr,
            reflexion_agent::edge::DataPlane::VppAfXdp,
        )
        .unwrap();
        for expected in [
            "nat44 static-mapping proto 6 external 192.168.1.78:8443 local 192.168.50.10:8080",
            "nat44 static-mapping local 192.168.50.11 external 192.168.1.78",
        ] {
            assert!(
                plan.vpp_api.contains(&expected.to_string()),
                "{expected} in {:?}",
                plan.vpp_api
            );
        }
        // Cradle guard is unchanged: the same set is
        // still refused by name (F76), not applied.
        let err = reflexion_agent::edge::translate_with_options(
            &requests,
            &kernel_names,
            reflexion_agent::edge::ControlPlane::ZebraRs,
            reflexion_agent::edge::DataPlane::Cradle,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("fail-closed refusal"), "{err}");
        assert!(err.contains("port-forward rule r-pf"), "{err}");
    }

    #[test]
    fn firewall_classification_errors_name_the_field() {
        // F82 audit: present-but-unparseable fields and
        // unknown keys fail generation by name; absent
        // and empty forms stay absent.
        for (classification, needle) in [
            (
                json!({"destination": {"interface": "pci:x"}}),
                "destination.interface",
            ),
            (
                json!({"destination": {"ipProtoPort": {"ports": "http"}}}),
                "destination.ipProtoPort.ports",
            ),
            (
                json!({"destination": {"ipProtoPort": {"protocols": ["sctp"]}}}),
                "destination.ipProtoPort.protocols",
            ),
            (
                json!({"destination": {"ipProtoPort": {"interface": 42}}}),
                "destination.ipProtoPort.interface",
            ),
            (
                json!({"source": {"ipPort": {"ip": 42}}}),
                "source.ipPort.ip",
            ),
            (json!({"source": {"trafficId": 42}}), "source.trafficId"),
            (json!({"bogus": {}}), "bogus"),
        ] {
            let err = validate_firewall_classification("r1", &classification).unwrap_err();
            assert!(err.contains(needle), "{err} lacks {needle}");
            assert!(err.contains("r1"), "{err} names the rule");
        }
        for ok in [
            json!({}),
            json!({"source": {"trafficId": "", "ipPort": {}},
                   "destination": {"ipProtoPort": {"ports": "", "protocols": []}}}),
            json!({"destination": {"ipProtoPort": {
                "interface": "pci:x", "ports": 8443, "protocols": "tcp"}}}),
            json!({"source": {"trafficTags": {
                "category": "c", "serviceClass": "s", "importance": "high"}}}),
        ] {
            assert!(validate_firewall_classification("r1", &ok).is_ok(), "{ok}");
        }
        // Enabled/direction discipline.
        assert_eq!(
            firewall_rule_direction(&json!({"enabled": true, "direction": "inbound"}))
                .unwrap()
                .as_deref(),
            Some("inbound")
        );
        assert!(firewall_rule_direction(&json!({"enabled": false}))
            .unwrap()
            .is_none());
        assert!(firewall_rule_direction(&json!({})).unwrap().is_none());
        let err = firewall_rule_direction(
            &json!({"_id": "r9", "enabled": true, "direction": "sideways"}),
        )
        .unwrap_err();
        assert!(err.contains("r9") && err.contains("direction"), "{err}");
        let err = firewall_rule_direction(
            &json!({"_id": "r9", "enabled": "maybe", "direction": "inbound"}),
        )
        .unwrap_err();
        assert!(err.contains("enabled"), "{err}");
    }

    #[test]
    fn routing_designation_errors_name_the_field() {
        let err = interface_routing(&json!({"routing": "RIP"}), "pci:x").unwrap_err();
        assert!(err.contains("rip"), "{err}");
        let err = send_community(&json!({"sendCommunity": "everything"})).unwrap_err();
        assert!(err.contains("sendCommunity"), "{err}");
        // An ospf object beside another protocol still
        // designates OSPF (the old fold dropped it).
        let entries = interface_routing(
            &json!({
                "routing": ["BGP"],
                "ospf": {"enabled": true, "area": 5, "cost": "20"},
            }),
            "pci:x",
        )
        .unwrap();
        assert_eq!(
            entries,
            vec![
                json!({"protocol": "bgp"}),
                json!({"protocol": "ospf", "area": 5, "cost": "20"}),
            ]
        );
    }
}
