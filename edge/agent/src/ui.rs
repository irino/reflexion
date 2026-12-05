// SPDX-License-Identifier: AGPL-3.0-or-later
//! The local web UI (`reflexion-agent ui`): the reflexion
//! counterpart of the original flexiEdge's :8080 setup UI.
//!
//! It is a separate long-running mode of the agent binary, not
//! part of the `run` channel loop, because its main job — initial
//! setup and registration — happens *before* the agent can run.
//! The server is a small hand-rolled HTTP/1.1 implementation on
//! tokio with server-rendered pages embedded in the binary: no
//! frontend build step and no web-framework dependency, in line
//! with the rest of the agent.
//!
//! Pages:
//! - `/` — System Checker: read-only requirement checks
//!   (evaluation lives in [`crate::sysinfo`]). Unlike the
//!   original, there is no auto-fix; failed checks say what to do.
//! - `/interfaces` — the real host interface inventory, plus
//!   static IPv4 editing through a UI-owned netplan file.
//! - `/settings` — registration state and the registration form;
//!   registering goes through [`crate::client::register`], the
//!   same code path as the CLI.
//!
//! Authentication and binding: when an admin password is
//! configured (the `REFLEXION_UI_PASSWORD` environment variable,
//! or a `ui-password` file in the state directory), every request
//! needs HTTP Basic auth (user `admin`). With no password the UI
//! binds the loopback interface only — it is never served
//! unauthenticated on a non-loopback address.

use crate::applier::Applier;
use crate::client;
use crate::config::{AgentConfig, Identity};
use crate::sysinfo;
use base64::Engine;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// The original flexiEdge UI's port; kept so existing habits and
/// documentation transfer.
pub const DEFAULT_PORT: u16 = 8080;

/// Resolved UI settings: where to bind and whether requests must
/// authenticate.
#[derive(Debug, Clone, PartialEq)]
pub struct UiSettings {
    pub bind: IpAddr,
    pub port: u16,
    pub password: Option<String>,
    /// True when a non-loopback bind was requested without a
    /// password and the bind was forced back to loopback.
    pub forced_loopback: bool,
}

/// Resolves the effective bind address. Rules: an explicit bind
/// wins, except that a non-loopback bind without a password is
/// forced to loopback; the default bind is loopback without a
/// password and all-interfaces with one.
pub fn resolve_settings(
    requested_bind: Option<IpAddr>,
    port: u16,
    password: Option<String>,
) -> UiSettings {
    let loopback: IpAddr = Ipv4Addr::LOCALHOST.into();
    let (bind, forced_loopback) = match requested_bind {
        Some(addr) if addr.is_loopback() || password.is_some() => (addr, false),
        Some(_) => (loopback, true),
        None => {
            if password.is_some() {
                (Ipv4Addr::UNSPECIFIED.into(), false)
            } else {
                (loopback, false)
            }
        }
    };
    UiSettings {
        bind,
        port,
        password,
        forced_loopback,
    }
}

/// Loads the UI admin password: `REFLEXION_UI_PASSWORD` when set
/// and non-empty, else the trimmed content of the `ui-password`
/// file in the state directory.
pub fn load_password(state_dir: &std::path::Path) -> Option<String> {
    if let Ok(value) = std::env::var("REFLEXION_UI_PASSWORD") {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return Some(value);
        }
    }
    std::fs::read_to_string(state_dir.join("ui-password"))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// Parses an HTTP Basic `Authorization` header value into
/// (user, password). None for anything malformed.
pub fn parse_basic_auth(header: &str) -> Option<(String, String)> {
    let encoded = header.strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (user, password) = text.split_once(':')?;
    Some((user.to_string(), password.to_string()))
}

/// Whether a request's Authorization header authenticates as the
/// UI admin against `password`.
pub fn check_auth(header: Option<&str>, password: &str) -> bool {
    match header.and_then(parse_basic_auth) {
        Some((user, candidate)) => user == "admin" && candidate == password,
        None => false,
    }
}

/// Escapes a string for interpolation into the rendered HTML.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Decodes one application/x-www-form-urlencoded component.
fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => match u8::from_str_radix(&text[i + 1..i + 3], 16) {
                Ok(byte) => {
                    out.push(byte);
                    i += 3;
                }
                Err(_) => {
                    out.push(bytes[i]);
                    i += 1;
                }
            },
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Encodes a string for a URL query component.
fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Parses an application/x-www-form-urlencoded body (or query
/// string) into name → value pairs.
pub fn parse_form(body: &str) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        fields.insert(url_decode(name), url_decode(value));
    }
    fields
}

// ----------------------------------------------------------------
// Rendering

fn layout(title: &str, active: &str, notice: &str, body: &str) -> String {
    let nav = [
        ("/", "System Checker"),
        ("/interfaces", "Interfaces"),
        ("/settings", "Settings"),
    ]
    .iter()
    .map(|(href, label)| {
        if *href == active {
            format!("<strong>{label}</strong>")
        } else {
            format!("<a href=\"{href}\">{label}</a>")
        }
    })
    .collect::<Vec<_>>()
    .join(" | ");
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title} — reflexion-agent</title><style>\
         body {{ font-family: system-ui, sans-serif; margin: 2em auto; max-width: 60em; padding: 0 1em; }}\
         table {{ border-collapse: collapse; width: 100%; }}\
         th, td {{ border: 1px solid #ccc; padding: 0.35em 0.6em; text-align: left; vertical-align: top; }}\
         .pass {{ color: #137333; font-weight: 600; }} .warn {{ color: #b06000; font-weight: 600; }}\
         .fail {{ color: #b3261e; font-weight: 600; }}\
         .notice {{ border: 1px solid #b06000; background: #fff7e0; padding: 0.6em 1em; }}\
         .msg {{ border: 1px solid #137333; background: #e6f4ea; padding: 0.6em 1em; }}\
         .err {{ border: 1px solid #b3261e; background: #fce8e6; padding: 0.6em 1em; }}\
         label {{ display: block; margin: 0.5em 0 0.2em; }} input[type=text], input[type=password] {{ width: 100%; padding: 0.4em; }}\
         fieldset {{ margin: 1em 0; }} code {{ background: #f0f0f0; padding: 0 0.2em; }}\
         </style></head><body><h1>reflexion-agent</h1><nav>{nav}</nav><hr>{notice}{body}</body></html>",
        title = escape_html(title),
    )
}

/// The flash-message block from the ?msg= / ?err= query fields.
fn flash(query: &HashMap<String, String>) -> String {
    let mut out = String::new();
    if let Some(msg) = query.get("msg") {
        out.push_str(&format!("<p class=\"msg\">{}</p>", escape_html(msg)));
    }
    if let Some(err) = query.get("err") {
        out.push_str(&format!("<p class=\"err\">{}</p>", escape_html(err)));
    }
    out
}

/// Renders the System Checker page from evaluated checks.
pub fn render_checks(checks: &[sysinfo::Check], query: &HashMap<String, String>) -> String {
    let mut rows = String::new();
    for check in checks {
        rows.push_str(&format!(
            "<tr><td>{}</td><td class=\"{}\">{}</td><td>{}</td></tr>",
            escape_html(&check.name),
            check.level.css_class(),
            check.level.label(),
            escape_html(&check.detail),
        ));
    }
    let body = format!(
        "<h2>System Checker</h2><p>Requirement checks for this host, evaluated when \
         this page was loaded. Unlike the original flexiEdge checker there is no \
         auto-fix: a WARN or FAIL line says what to change.</p>\
         <table><tr><th>Check</th><th>Result</th><th>Detail</th></tr>{rows}</table>"
    );
    layout("System Checker", "/", &flash(query), &body)
}

/// Renders the Interfaces page: the inventory plus one edit form
/// per interface.
pub fn render_interfaces(
    interfaces: &[sysinfo::InterfaceInfo],
    edits: &sysinfo::InterfaceEdits,
    can_edit: bool,
    query: &HashMap<String, String>,
) -> String {
    let mut rows = String::new();
    for iface in interfaces {
        let addresses = if iface.addresses.is_empty() {
            "—".to_string()
        } else {
            iface.addresses.join(", ")
        };
        let carrier = match iface.carrier {
            Some(true) => "yes",
            Some(false) => "no",
            None => "—",
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&iface.name),
            escape_html(&iface.mac),
            iface.mtu,
            escape_html(&iface.operstate),
            carrier,
            escape_html(iface.driver.as_deref().unwrap_or("—")),
            escape_html(&addresses),
        ));
    }
    let mut forms = String::new();
    if can_edit {
        for iface in interfaces {
            if iface.name == "lo" {
                continue;
            }
            let edit = edits.get(&iface.name);
            let address = edit.map(|edit| edit.address.clone()).unwrap_or_else(|| {
                iface
                    .addresses
                    .iter()
                    .find(|addr| !addr.contains(':'))
                    .cloned()
                    .unwrap_or_default()
            });
            let gateway = edit
                .and_then(|edit| edit.gateway.clone())
                .unwrap_or_default();
            let dns = edit.map(|edit| edit.dns.join(", ")).unwrap_or_default();
            forms.push_str(&format!(
                "<fieldset><legend>{name}</legend>\
                 <form method=\"post\" action=\"/interfaces\">\
                 <input type=\"hidden\" name=\"interface\" value=\"{name}\">\
                 <label>Static IPv4 address (CIDR) <input type=\"text\" name=\"address\" value=\"{address}\"></label>\
                 <label>Gateway (optional) <input type=\"text\" name=\"gateway\" value=\"{gateway}\"></label>\
                 <label>DNS servers (optional, comma-separated) <input type=\"text\" name=\"dns\" value=\"{dns}\"></label>\
                 <button type=\"submit\">Save and apply</button></form>",
                name = escape_html(&iface.name),
                address = escape_html(&address),
                gateway = escape_html(&gateway),
                dns = escape_html(&dns),
            ));
            if edit.is_some() {
                forms.push_str(&format!(
                    "<form method=\"post\" action=\"/interfaces/remove\">\
                     <input type=\"hidden\" name=\"interface\" value=\"{name}\">\
                     <button type=\"submit\">Remove UI-managed configuration</button></form>",
                    name = escape_html(&iface.name),
                ));
            }
            forms.push_str("</fieldset>");
        }
    }
    let edit_note = if can_edit {
        "<p>Saving writes the UI-managed netplan file \
         (<code>/etc/netplan/60-reflexion-ui.yaml</code>), validates it with \
         <code>netplan generate</code> and applies it. The previous file is kept \
         as a timestamped backup next to it. Interfaces owned by the data plane \
         (VPP/DPDK) do not appear here as kernel interfaces.</p>"
    } else {
        "<p class=\"notice\">Interface editing is disabled: the UI is not running \
         as root. The inventory above is read-only.</p>"
    };
    let body = format!(
        "<h2>Interfaces</h2>\
         <table><tr><th>Name</th><th>MAC</th><th>MTU</th><th>State</th><th>Carrier</th><th>Driver</th><th>Addresses</th></tr>{rows}</table>\
         {edit_note}{forms}"
    );
    layout("Interfaces", "/interfaces", &flash(query), &body)
}

/// Data shown on the Settings page.
pub struct SettingsView {
    pub server: String,
    pub machine_name: String,
    pub registered: bool,
    pub broker: Option<String>,
    pub applied_version: Option<u64>,
    pub agent_service: Option<String>,
}

/// Renders the Settings page: registration state + the form.
pub fn render_settings(view: &SettingsView, query: &HashMap<String, String>) -> String {
    let state = if view.registered {
        format!(
            "<p>Registered. Channel broker: <code>{}</code></p>",
            escape_html(view.broker.as_deref().unwrap_or("(unknown)"))
        )
    } else {
        "<p>Not registered yet. Enter the organization registration token \
         issued by the management backend to register this device.</p>"
            .to_string()
    };
    let applied = match view.applied_version {
        Some(version) => format!("applied configuration version: {version}"),
        None => "no configuration applied yet".to_string(),
    };
    let service = match &view.agent_service {
        Some(state) => format!("<p>Agent service (systemd): {}</p>", escape_html(state)),
        None => String::new(),
    };
    let body = format!(
        "<h2>Settings</h2>{state}\
         <p>Management server: <code>{server}</code><br>Machine name: <code>{machine}</code><br>{applied}</p>{service}\
         <form method=\"post\" action=\"/settings/register\">\
         <label>Management server URL <input type=\"text\" name=\"server\" value=\"{server}\"></label>\
         <label>Organization registration token <input type=\"password\" name=\"token\" autocomplete=\"off\"></label>\
         <button type=\"submit\">Register this device</button></form>\
         <p>Registration uses the same request as <code>reflexion-agent register</code>. \
         After registering, approve the device in the management frontend and start \
         the agent service (<code>systemctl start reflexion-agent</code>).</p>",
        server = escape_html(&view.server),
        machine = escape_html(&view.machine_name),
    );
    layout("Settings", "/settings", &flash(query), &body)
}

// ----------------------------------------------------------------
// HTTP plumbing

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: String,
}

fn parse_request(raw: &[u8]) -> Option<(Request, usize)> {
    let text = String::from_utf8_lossy(raw);
    let head_end = text.find("\r\n\r\n")? + 4;
    let mut lines = text[..head_end].lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    if raw.len() < head_end + content_length {
        return None; // caller keeps reading
    }
    let body = text[head_end..head_end + content_length].to_string();
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), parse_form(query)),
        None => (target, HashMap::new()),
    };
    Some((
        Request {
            method,
            path,
            query,
            headers,
            body,
        },
        head_end + content_length,
    ))
}

fn response(status: u16, content_type: &str, body: &str) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if status == 401 {
        head.push_str("WWW-Authenticate: Basic realm=\"reflexion-agent\"\r\n");
    }
    head.push_str("\r\n");
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

fn redirect(location: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 303 See Other\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

fn redirect_flash(path: &str, key: &str, text: &str) -> Vec<u8> {
    redirect(&format!("{path}?{key}={}", url_encode(text)))
}

// ----------------------------------------------------------------
// Handlers

struct Ui {
    config: AgentConfig,
    settings: UiSettings,
    netplan_dir: PathBuf,
}

impl Ui {
    fn netplan_file(&self) -> PathBuf {
        self.netplan_dir.join("60-reflexion-ui.yaml")
    }

    fn interfaces(&self) -> Vec<sysinfo::InterfaceInfo> {
        let ip_json = sysinfo::ip_addr_json();
        sysinfo::gather_interfaces(std::path::Path::new("/sys/class/net"), ip_json.as_ref())
    }

    async fn checks_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let interfaces = self.interfaces();
        let mut facts = sysinfo::gather_facts(&interfaces);
        if let Some((host, port)) = sysinfo::server_host_port(&self.config.server) {
            let target = format!("{host}:{port}");
            let reachable = tokio::time::timeout(
                Duration::from_secs(2),
                tokio::net::TcpStream::connect(&target),
            )
            .await
            .map(|result| result.is_ok())
            .unwrap_or(false);
            facts.backend = Some((target, reachable));
        }
        let checks = sysinfo::evaluate(&facts);
        response(
            200,
            "text/html; charset=utf-8",
            &render_checks(&checks, query),
        )
    }

    fn interfaces_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let interfaces = self.interfaces();
        let edits = sysinfo::load_edits(&self.config.state_dir);
        response(
            200,
            "text/html; charset=utf-8",
            &render_interfaces(&interfaces, &edits, sysinfo::is_root(), query),
        )
    }

    fn settings_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let identity = Identity::load(&self.config.state_dir).ok().flatten();
        let applied_version = Applier::new(&self.config.state_dir)
            .ok()
            .and_then(|applier| applier.current_version().ok().flatten());
        let agent_service = if sysinfo::service_exists("reflexion-agent") {
            Some(sysinfo::service_state("reflexion-agent"))
        } else {
            None
        };
        let view = SettingsView {
            server: self.config.server.clone(),
            machine_name: self.config.machine_name.clone(),
            registered: identity.is_some(),
            broker: identity.map(|identity| identity.server),
            applied_version,
            agent_service,
        };
        response(
            200,
            "text/html; charset=utf-8",
            &render_settings(&view, query),
        )
    }

    fn post_interfaces(&self, body: &str) -> Vec<u8> {
        if !sysinfo::is_root() {
            return redirect_flash(
                "/interfaces",
                "err",
                "the UI is not running as root; interface editing is disabled",
            );
        }
        let fields = parse_form(body);
        let interface = fields.get("interface").cloned().unwrap_or_default();
        let known = self
            .interfaces()
            .iter()
            .any(|iface| iface.name == interface);
        if !known {
            return redirect_flash("/interfaces", "err", "unknown interface");
        }
        let edit = match sysinfo::validate_edit(
            &interface,
            fields.get("address").map(String::as_str).unwrap_or(""),
            fields.get("gateway").map(String::as_str).unwrap_or(""),
            fields.get("dns").map(String::as_str).unwrap_or(""),
        ) {
            Ok(edit) => edit,
            Err(err) => return redirect_flash("/interfaces", "err", &err),
        };
        let mut edits = sysinfo::load_edits(&self.config.state_dir);
        let previous = edits.clone();
        edits.insert(interface.clone(), edit);
        if let Err(err) = sysinfo::store_edits(&self.config.state_dir, &edits) {
            return redirect_flash("/interfaces", "err", &format!("cannot save edit: {err}"));
        }
        match sysinfo::apply_netplan(&self.netplan_dir, &self.netplan_file(), &edits) {
            Ok(summary) => redirect_flash(
                "/interfaces",
                "msg",
                &format!(
                    "{interface}: {summary}. What was written:\n{}",
                    sysinfo::render_netplan(&edits)
                ),
            ),
            Err(err) => {
                let _ = sysinfo::store_edits(&self.config.state_dir, &previous);
                redirect_flash("/interfaces", "err", &err)
            }
        }
    }

    fn post_interfaces_remove(&self, body: &str) -> Vec<u8> {
        if !sysinfo::is_root() {
            return redirect_flash(
                "/interfaces",
                "err",
                "the UI is not running as root; interface editing is disabled",
            );
        }
        let fields = parse_form(body);
        let interface = fields.get("interface").cloned().unwrap_or_default();
        let mut edits = sysinfo::load_edits(&self.config.state_dir);
        if edits.remove(&interface).is_none() {
            return redirect_flash(
                "/interfaces",
                "err",
                "no UI-managed configuration for that interface",
            );
        }
        if let Err(err) = sysinfo::store_edits(&self.config.state_dir, &edits) {
            return redirect_flash("/interfaces", "err", &format!("cannot save edit: {err}"));
        }
        match sysinfo::apply_netplan(&self.netplan_dir, &self.netplan_file(), &edits) {
            Ok(summary) => redirect_flash("/interfaces", "msg", &summary),
            Err(err) => redirect_flash("/interfaces", "err", &err),
        }
    }

    async fn post_register(&self, body: &str) -> Vec<u8> {
        let fields = parse_form(body);
        let server = fields
            .get("server")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| self.config.server.clone());
        let token = fields.get("token").cloned().unwrap_or_default();
        if token.trim().is_empty() {
            return redirect_flash("/settings", "err", "a registration token is required");
        }
        let config = AgentConfig {
            server,
            machine_name: self.config.machine_name.clone(),
            state_dir: self.config.state_dir.clone(),
        };
        match client::register(&config, token.trim()).await {
            Ok(identity) => redirect_flash(
                "/settings",
                "msg",
                &format!(
                    "registered; broker: {}. Approve the device in the management frontend, then start the agent service.",
                    identity.server
                ),
            ),
            Err(err) => redirect_flash("/settings", "err", &format!("registration failed: {err}")),
        }
    }

    async fn handle(&self, request: &Request) -> Vec<u8> {
        if let Some(password) = &self.settings.password {
            if !check_auth(
                request.headers.get("authorization").map(String::as_str),
                password,
            ) {
                return response(401, "text/plain; charset=utf-8", "authentication required");
            }
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") | ("GET", "/checks") => self.checks_page(&request.query).await,
            ("GET", "/interfaces") => self.interfaces_page(&request.query),
            ("POST", "/interfaces") => self.post_interfaces(&request.body),
            ("POST", "/interfaces/remove") => self.post_interfaces_remove(&request.body),
            ("GET", "/settings") => self.settings_page(&request.query),
            ("POST", "/settings/register") => self.post_register(&request.body).await,
            _ => response(404, "text/plain; charset=utf-8", "not found"),
        }
    }
}

/// Serves the UI until the listener fails or the task is killed.
/// Long-running by design (it is a daemon mode of the binary).
pub async fn serve(
    config: AgentConfig,
    settings: UiSettings,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let netplan_dir = std::env::var("REFLEXION_UI_NETPLAN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/etc/netplan"));
    let ui = Ui {
        config,
        settings,
        netplan_dir,
    };
    let addr = SocketAddr::new(ui.settings.bind, ui.settings.port);
    let listener = TcpListener::bind(addr).await?;
    if ui.settings.forced_loopback {
        eprintln!(
            "reflexion-agent ui: a non-loopback bind was requested without a UI password; \
             binding {} instead (set REFLEXION_UI_PASSWORD to expose the UI)",
            listener.local_addr()?
        );
    }
    if ui.settings.password.is_none() {
        eprintln!(
            "reflexion-agent ui: no UI password configured; serving on {} without authentication (loopback only)",
            listener.local_addr()?
        );
    } else {
        eprintln!(
            "reflexion-agent ui: serving on {} (Basic auth, user \"admin\")",
            listener.local_addr()?
        );
    }
    let ui = std::sync::Arc::new(ui);
    loop {
        let (mut stream, _peer) = listener.accept().await?;
        let ui = ui.clone();
        tokio::spawn(async move {
            let _ = handle_connection(&ui, &mut stream).await;
        });
    }
}

async fn handle_connection(
    ui: &Ui,
    stream: &mut tokio::net::TcpStream,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 8192];
    let parsed = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some((request, _)) = parse_request(&raw) {
                return Some(request);
            }
            if raw.len() > 128 * 1024 {
                return None;
            }
            match stream.read(&mut buf).await {
                Ok(0) => return None,
                Ok(n) => raw.extend_from_slice(&buf[..n]),
                Err(_) => return None,
            }
        }
    })
    .await;
    let Ok(Some(request)) = parsed else {
        let bytes = response(400, "text/plain; charset=utf-8", "bad request");
        stream.write_all(&bytes).await?;
        return Ok(());
    };
    let bytes = ui.handle(&request).await;
    stream.write_all(&bytes).await?;
    stream.shutdown().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_parsing_and_checking() {
        // "admin:secret" base64-encoded.
        let header = "Basic YWRtaW46c2VjcmV0";
        assert_eq!(
            parse_basic_auth(header),
            Some(("admin".to_string(), "secret".to_string()))
        );
        assert!(check_auth(Some(header), "secret"));
        assert!(!check_auth(Some(header), "wrong"));
        assert!(!check_auth(Some("Basic YWRtaW46c2VjcmV0"), "secret2"));
        assert!(!check_auth(None, "secret"));
        assert!(!check_auth(Some("Bearer xyz"), "secret"));
        assert!(!check_auth(Some("Basic !!!not-base64!!!"), "secret"));
        // Wrong user with the right password must not pass.
        let other = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("root:secret")
        );
        assert!(!check_auth(Some(&other), "secret"));
    }

    #[test]
    fn form_parsing() {
        let fields = parse_form("server=https%3A%2F%2Fmanage%3A3443&token=a+b%26c&empty=");
        assert_eq!(fields.get("server").unwrap(), "https://manage:3443");
        assert_eq!(fields.get("token").unwrap(), "a b&c");
        assert_eq!(fields.get("empty").unwrap(), "");
        assert!(parse_form("").is_empty());
    }

    #[test]
    fn html_escaping() {
        assert_eq!(
            escape_html("<a href=\"x\">&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn bind_resolution_rules() {
        let loopback: IpAddr = Ipv4Addr::LOCALHOST.into();
        // No password, no request: loopback.
        let settings = resolve_settings(None, 8080, None);
        assert_eq!(settings.bind, loopback);
        assert!(!settings.forced_loopback);
        // Password, no request: all interfaces.
        let settings = resolve_settings(None, 8080, Some("pw".to_string()));
        assert_eq!(settings.bind, IpAddr::from(Ipv4Addr::UNSPECIFIED));
        // Non-loopback request without a password: forced back.
        let settings = resolve_settings(Some(Ipv4Addr::UNSPECIFIED.into()), 8080, None);
        assert_eq!(settings.bind, loopback);
        assert!(settings.forced_loopback);
        // Explicit loopback with a password stays loopback.
        let settings = resolve_settings(Some(loopback), 8080, Some("pw".to_string()));
        assert_eq!(settings.bind, loopback);
        assert!(!settings.forced_loopback);
    }

    #[test]
    fn settings_page_escapes_and_shows_state() {
        let view = SettingsView {
            server: "https://manage:3443".to_string(),
            machine_name: "edge<1>".to_string(),
            registered: false,
            broker: None,
            applied_version: None,
            agent_service: Some("inactive".to_string()),
        };
        let page = render_settings(&view, &HashMap::new());
        assert!(page.contains("Not registered yet"));
        assert!(page.contains("edge&lt;1&gt;"));
        assert!(!page.contains("edge<1>"));
        assert!(page.contains("action=\"/settings/register\""));
    }

    #[test]
    fn checks_page_renders_levels() {
        let checks = vec![
            sysinfo::Check {
                name: "CPU cores".to_string(),
                level: sysinfo::Level::Pass,
                detail: "4 core(s)".to_string(),
            },
            sysinfo::Check {
                name: "Disk".to_string(),
                level: sysinfo::Level::Fail,
                detail: "8 GB".to_string(),
            },
        ];
        let page = render_checks(&checks, &HashMap::new());
        assert!(page.contains("PASS"));
        assert!(page.contains("FAIL"));
        assert!(page.contains("CPU cores"));
    }

    #[test]
    fn interfaces_page_lists_inventory() {
        let interfaces = vec![sysinfo::InterfaceInfo {
            name: "eth0".to_string(),
            mac: "52:54:00:12:34:56".to_string(),
            mtu: 1500,
            operstate: "up".to_string(),
            carrier: Some(true),
            driver: Some("virtio_net".to_string()),
            addresses: vec!["10.0.0.2/24".to_string()],
        }];
        let page = render_interfaces(
            &interfaces,
            &sysinfo::InterfaceEdits::new(),
            false,
            &HashMap::new(),
        );
        assert!(page.contains("eth0"));
        assert!(page.contains("10.0.0.2/24"));
        assert!(page.contains("read-only"));
    }
}
