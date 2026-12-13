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
//! with the rest of the agent. The presentation follows the
//! original flexiEdge UI: a dark-navy sidebar, a white topbar,
//! a pale mint page background, white cards, orange primary
//! buttons and pill-shaped status badges. The branding is
//! reflexion's own.
//!
//! Pages (sidebar order):
//! - `/` — Home: device information (versions, device ID,
//!   registration state, service states).
//! - `/checker` — System Checker: requirement checks
//!   (evaluation lives in [`crate::sysinfo`]), with a
//!   safe-scope auto-fix: lines whose fix is reversible and
//!   non-disruptive (raise `vm.nr_hugepages` at runtime, start
//!   a stopped service) offer a Fix button behind a POST
//!   confirmation page; every other line stays advice-only.
//! - `/interfaces` — the real host interface inventory, plus
//!   static IPv4 editing through a UI-owned netplan file.
//! - `/settings` — registration state and the registration
//!   form; registering goes through [`crate::client::register`],
//!   the same code path as the CLI.
//! - `/troubleshoot` — the agent units' journal, plus a
//!   downloadable log archive (the original's "fwdump").
//! - `/advanced` — service states with restart buttons, and
//!   the danger zone: clear the applied device configuration,
//!   or reset the device to unregistered.
//!
//! Authentication and binding: when an admin password is
//! configured (the `REFLEXION_UI_PASSWORD` environment variable,
//! or a `ui-password` file in the state directory), the UI
//! serves a form login at `/login` (user `admin`) and holds the
//! session in a cookie; unauthenticated requests redirect to
//! the login page. With no password the UI binds the loopback
//! interface only and skips the login wall — it is never served
//! unauthenticated on a non-loopback address.
//!
//! HTTPS (AG-04): with a certificate pair configured — the
//! `--https-cert` / `--https-cert-key` flags, or the
//! `REFLEXION_UI_HTTPS_CERT` / `REFLEXION_UI_HTTPS_CERT_KEY`
//! environment variables — the same single port serves HTTPS
//! (rustls) instead of plain HTTP. The tri-state mirrors the
//! backend's `httpsCert` / `httpsCertKey` scheme: neither set →
//! plain HTTP only, stated in the startup log; both set and
//! loadable → HTTPS; only one set, or a file that cannot be
//! read or paired → startup fails with the file named. Unlike
//! the backend there is no second listener and no HTTP→HTTPS
//! redirect: the UI has one port, and while a pair is
//! configured that port speaks TLS only. Session cookies gain
//! the `Secure` attribute while TLS is active. TLS is
//! orthogonal to the bind rules above: a password-less UI with
//! a certificate pair still binds loopback only, now over
//! HTTPS.

use crate::applier::Applier;
use crate::client;
use crate::config::{AgentConfig, Identity};
use crate::control::{clear_applied_state, reset_device};
use crate::dump::{archive_entries, build_tar, gzip, unix_now};
use crate::sysinfo;
use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

/// The original flexiEdge UI's port; kept so existing habits and
/// documentation transfer.
pub const DEFAULT_PORT: u16 = 8080;

/// The session cookie's name.
pub const SESSION_COOKIE: &str = "reflexion_session";

/// How long a UI login session stays valid.
pub const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);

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
pub fn load_password(state_dir: &Path) -> Option<String> {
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

/// Resolves the HTTPS certificate / key paths: a `--https-cert`
/// / `--https-cert-key` flag wins, then the
/// `REFLEXION_UI_HTTPS_CERT` / `REFLEXION_UI_HTTPS_CERT_KEY`
/// environment variables (the same flag-then-environment order
/// as `--state-dir` / `REFLEXION_AGENT_STATE`). An empty result
/// means "not configured" for that half of the pair; what an
/// empty half means overall is [`UiTlsSettings::resolve`]'s
/// tri-state, not this function's.
pub fn load_tls_paths(flag_cert: Option<&str>, flag_key: Option<&str>) -> (String, String) {
    (
        tls_path(flag_cert, "REFLEXION_UI_HTTPS_CERT"),
        tls_path(flag_key, "REFLEXION_UI_HTTPS_CERT_KEY"),
    )
}

fn tls_path(flag: Option<&str>, env_name: &str) -> String {
    if let Some(value) = flag.map(str::trim).filter(|value| !value.is_empty()) {
        return value.to_string();
    }
    std::env::var(env_name)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

/// A loaded UI HTTPS configuration, ready to terminate TLS.
/// The counterpart of the backend's `TlsSettings` (BE-06),
/// adapted to this hand-rolled server: instead of an
/// axum-server config it holds the rustls acceptor the accept
/// loop terminates each connection with.
pub struct UiTlsSettings {
    acceptor: tokio_rustls::TlsAcceptor,
}

impl fmt::Debug for UiTlsSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The acceptor wraps the loaded key material, which
        // must not reach logs.
        f.debug_struct("UiTlsSettings").finish_non_exhaustive()
    }
}

/// Why a configured UI HTTPS setup cannot start. The message
/// is written for the operator: it names the settings and the
/// files involved.
#[derive(Debug)]
pub struct UiTlsError(String);

impl fmt::Display for UiTlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UiTlsError {}

impl UiTlsSettings {
    /// Resolves the HTTPS setup from the certificate / key
    /// paths, with the backend's tri-state semantics:
    /// `Ok(None)` means TLS is not configured (both empty);
    /// a one-sided pair, or a pair that cannot be read or
    /// matched, is an error — a configured HTTPS endpoint
    /// never silently degrades to plain HTTP.
    pub fn resolve(cert: &str, key: &str) -> Result<Option<UiTlsSettings>, UiTlsError> {
        match (cert.is_empty(), key.is_empty()) {
            (true, true) => Ok(None),
            (false, true) => Err(UiTlsError(
                "https-cert is set but https-cert-key is not: configure both \
                 --https-cert and --https-cert-key (or REFLEXION_UI_HTTPS_CERT \
                 and REFLEXION_UI_HTTPS_CERT_KEY), or neither"
                    .to_string(),
            )),
            (true, false) => Err(UiTlsError(
                "https-cert-key is set but https-cert is not: configure both \
                 --https-cert and --https-cert-key (or REFLEXION_UI_HTTPS_CERT \
                 and REFLEXION_UI_HTTPS_CERT_KEY), or neither"
                    .to_string(),
            )),
            (false, false) => {
                let acceptor = load_acceptor(cert, key)?;
                Ok(Some(UiTlsSettings { acceptor }))
            }
        }
    }

    /// The acceptor for one incoming connection (cheap: the
    /// server configuration is shared behind an `Arc`).
    fn acceptor(&self) -> tokio_rustls::TlsAcceptor {
        self.acceptor.clone()
    }
}

/// Loads the PEM pair and builds the rustls server
/// configuration. The crypto provider is pinned explicitly
/// (`ring`), as in the backend: the dependency graph compiles
/// in more than one provider, and rustls refuses to pick a
/// process default in that case, so a from-PEM shortcut would
/// panic on the success path. Every failure names the file or
/// the pairing at fault.
fn load_acceptor(cert_path: &str, key_path: &str) -> Result<tokio_rustls::TlsAcceptor, UiTlsError> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};

    let cert_pem = std::fs::read(cert_path).map_err(|error| {
        UiTlsError(format!(
            "cannot read the UI HTTPS certificate file (https-cert={cert_path}): {error}"
        ))
    })?;
    let key_pem = std::fs::read(key_path).map_err(|error| {
        UiTlsError(format!(
            "cannot read the UI HTTPS private key file (https-cert-key={key_path}): {error}"
        ))
    })?;
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_pem)
        .collect::<Result<_, _>>()
        .map_err(|error| {
            UiTlsError(format!(
                "cannot parse the UI HTTPS certificate file (https-cert={cert_path}): {error}"
            ))
        })?;
    if certs.is_empty() {
        return Err(UiTlsError(format!(
            "no certificate found in the UI HTTPS certificate file (https-cert={cert_path})"
        )));
    }
    let key = PrivateKeyDer::from_pem_slice(&key_pem).map_err(|error| {
        UiTlsError(format!(
            "cannot parse the UI HTTPS private key file (https-cert-key={key_path}): {error}"
        ))
    })?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| UiTlsError(format!("cannot build the UI HTTPS configuration: {error}")))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|error| {
            UiTlsError(format!(
                "the UI HTTPS certificate and key do not pair up \
                 (https-cert={cert_path}, https-cert-key={key_path}): {error}"
            ))
        })?;
    Ok(tokio_rustls::TlsAcceptor::from(Arc::new(server_config)))
}

/// Server-side store of login sessions: token → expiry. Tokens
/// are random (see `random_token`); validation also purges
/// expired entries lazily. The clock is passed in so tests can
/// drive expiry without sleeping.
pub struct SessionStore {
    ttl: Duration,
    inner: std::sync::Mutex<HashMap<String, Instant>>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self::with_ttl(SESSION_TTL)
    }

    pub fn with_ttl(ttl: Duration) -> Self {
        SessionStore {
            ttl,
            inner: std::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Creates a session and returns its token.
    pub fn create(&self, now: Instant) -> String {
        let token = random_token();
        let mut store = self.inner.lock().unwrap();
        store.retain(|_, expiry| *expiry > now);
        store.insert(token.clone(), now + self.ttl);
        token
    }

    /// Whether `token` names a live session at `now`.
    pub fn validate(&self, token: &str, now: Instant) -> bool {
        let mut store = self.inner.lock().unwrap();
        match store.get(token) {
            Some(expiry) if *expiry > now => true,
            Some(_) => {
                store.remove(token);
                false
            }
            None => false,
        }
    }

    /// Drops a session (logout).
    pub fn invalidate(&self, token: &str) {
        self.inner.lock().unwrap().remove(token);
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

/// A 64-hex-character random token from the system random
/// source (the session counterpart of config.rs's machine id).
fn random_token() -> String {
    use std::io::Read;
    let mut buf = [0u8; 32];
    // Read exactly 32 bytes: a plain `fs::read` on /dev/urandom
    // never sees EOF and would grow without bound.
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut buf))
        .is_ok();
    if !filled {
        // Last-resort entropy: time + pid, hashed by hand.
        // Only reached with no /dev/urandom, which is not a
        // real target.
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            ^ u128::from(std::process::id());
        for byte in buf.iter_mut() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *byte = (seed >> 64) as u8;
        }
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// The `Set-Cookie` value issuing a session. While the UI is
/// served over HTTPS the cookie carries `Secure`, so the
/// browser never sends it over a plain-HTTP connection.
pub fn session_cookie_header(token: &str, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{}",
        SESSION_TTL.as_secs(),
        if secure { "; Secure" } else { "" }
    )
}

/// The `Set-Cookie` value clearing the session cookie.
pub fn clear_cookie_header(secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

/// Parses a `Cookie` request header into name → value pairs.
pub fn parse_cookies(header: &str) -> HashMap<String, String> {
    let mut cookies = HashMap::new();
    for part in header.split(';') {
        if let Some((name, value)) = part.trim().split_once('=') {
            cookies.insert(name.trim().to_string(), value.trim().to_string());
        }
    }
    cookies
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
//
// The design language is the original flexiEdge UI's: dark-navy
// sidebar with the active entry in orange, a white topbar, a
// pale mint page background with soft translucent circles,
// white rounded cards, orange primary buttons, red danger
// buttons, and green/red pill badges for statuses. All of it is
// this one embedded stylesheet — no assets, no JavaScript.

const CSS: &str = r#"
* { box-sizing: border-box; }
body { font-family: system-ui, -apple-system, "Segoe UI", sans-serif; margin: 0; color: #21303e;
  background-color: #e9f5ef;
  background-image: radial-gradient(circle at 88% 8%, rgba(10,165,160,.16) 0 190px, rgba(10,165,160,0) 191px),
    radial-gradient(circle at 72% 96%, rgba(11,34,57,.10) 0 280px, rgba(11,34,57,0) 281px),
    radial-gradient(circle at 30% 110%, rgba(245,130,32,.08) 0 200px, rgba(245,130,32,0) 201px);
  background-attachment: fixed; }
.sidebar { position: fixed; top: 0; bottom: 0; left: 0; width: 220px; background: #0b2239; color: #fff; z-index: 6; }
.sidebar .side-head { height: 54px; border-bottom: 1px solid rgba(255,255,255,.12); }
.sidebar nav { padding: 10px 0; }
.sidebar nav a { display: block; padding: 10px 18px 10px 21px; color: #cfd8e3; text-decoration: none; border-left: 3px solid transparent; }
.sidebar nav a:hover { background: rgba(255,255,255,.06); color: #fff; }
.sidebar nav a.active { color: #f58220; background: rgba(255,255,255,.06); border-left-color: #f58220; font-weight: 600; }
.sidebar .side-foot { position: absolute; bottom: 12px; left: 21px; right: 12px; color: #8fa3b8; font-size: .78em; line-height: 1.5; }
.topbar { position: fixed; top: 0; left: 220px; right: 0; height: 54px; background: #fff; border-bottom: 1px solid #dde5e1;
  display: flex; align-items: center; gap: 14px; padding: 0 20px; z-index: 5; }
.wordmark { font-size: 1.25em; font-weight: 700; letter-spacing: .01em; }
.wordmark .wm-a { color: #0aa5a0; } .wordmark .wm-b { color: #0b2239; }
.topbar .spacer { flex: 1; }
.topbar .who { color: #5a6b7a; font-size: .9em; }
.topbar form { margin: 0; }
main { margin-left: 220px; padding: 74px 24px 28px; max-width: 72em; }
.card { background: #fff; border-radius: 12px; box-shadow: 0 1px 4px rgba(11,34,57,.10); padding: 20px 22px; margin-bottom: 20px; }
.card h2 { margin-top: 0; font-size: 1.15em; color: #0b2239; }
.card-head { display: flex; align-items: center; justify-content: space-between; gap: 1em; }
.card-head h2 { margin: 0; }
table.data { border-collapse: collapse; width: 100%; }
table.data th, table.data td { border-bottom: 1px solid #e3eae6; padding: .45em .6em; text-align: left; vertical-align: top; }
table.data th { background: #f2f6f4; color: #33475b; font-weight: 600; }
table.kv { border-collapse: collapse; width: 100%; }
table.kv td { border-bottom: 1px solid #e3eae6; padding: .45em .6em; vertical-align: top; }
table.kv td.k { width: 32%; font-weight: 600; color: #44586a; background: #f7faf8; }
.pill { display: inline-block; border-radius: 999px; padding: .12em .75em; font-size: .82em; font-weight: 600; color: #fff; white-space: nowrap; }
.pill.pass { background: #2e9e4f; } .pill.fail { background: #d32f2f; }
.pill.warn { background: #ef8f00; } .pill.off { background: #9e9e9e; }
button, .btn { display: inline-block; background: #f58220; color: #fff; border: 0; border-radius: 6px;
  padding: .5em 1.15em; font: inherit; cursor: pointer; text-decoration: none; }
button:hover, .btn:hover { filter: brightness(1.07); }
.btn.danger, button.danger { background: #c62828; }
.btn.grey, button.grey { background: #607d8b; }
.btn.small, button.small { padding: .3em .8em; font-size: .9em; }
label { display: block; margin: .6em 0 .25em; font-weight: 600; color: #33475b; }
input[type=text], input[type=password], select { width: 100%; padding: .45em .6em; border: 1px solid #c3cec9; border-radius: 6px; background: #fff; font: inherit; }
input[readonly] { background: #f0f3f1; }
fieldset { border: 1px solid #e3eae6; border-radius: 8px; margin: 1em 0; }
legend { font-weight: 600; color: #0b2239; padding: 0 .4em; }
code { background: #f0f3f1; padding: 0 .25em; border-radius: 3px; }
.notice { border: 1px solid #ef8f00; background: #fff7e0; border-radius: 8px; padding: .6em 1em; }
.msg { border: 1px solid #2e9e4f; background: #e6f4ea; border-radius: 8px; padding: .6em 1em; }
.err { border: 1px solid #d32f2f; background: #fce8e6; border-radius: 8px; padding: .6em 1em; }
.banner-fail { background: #fdecea; border: 1px solid #f2b8b5; color: #8e1f1f; border-radius: 8px; padding: .7em 1em; margin-bottom: 1em; font-weight: 600; }
pre.log { background: #0d1b2a; color: #d6e4f0; padding: 1em; border-radius: 8px; overflow: auto; font-size: .82em; line-height: 1.45; max-height: 34em; }
.inline-form { display: flex; gap: 1em; flex-wrap: wrap; align-items: end; }
.inline-form > div { flex: 1 1 10em; }
.inline-form label { margin-top: 0; }
.danger-row { display: flex; align-items: center; justify-content: space-between; gap: 1em; border-top: 1px solid #e3eae6; padding: .8em 0; }
.danger-row:first-of-type { border-top: 0; }
.danger-row p { margin: .2em 0; }
.login-wrap { max-width: 400px; margin: 9vh auto; padding: 0 16px; }
.login-card { background: #fff; border-radius: 12px; box-shadow: 0 2px 10px rgba(11,34,57,.14); padding: 30px 30px 24px; }
.login-card h1 { font-size: 1.35em; margin: 0 0 .4em; color: #0b2239; }
.login-card h1 .teal { color: #0aa5a0; }
.login-card button { width: 100%; margin-top: 1.1em; }
@media (max-width: 760px) { .sidebar { width: 168px; } .topbar { left: 168px; } main { margin-left: 168px; padding: 70px 14px 20px; } }
"#;

/// The sidebar entries, in the original UI's order.
const NAV: [(&str, &str); 6] = [
    ("/", "Home"),
    ("/checker", "System Checker"),
    ("/interfaces", "Interfaces"),
    ("/settings", "Settings"),
    ("/troubleshoot", "Troubleshoot"),
    ("/advanced", "Advanced"),
];

/// The page frame: sidebar, topbar, and the content cards.
/// `user` is the logged-in label for the topbar; the logout
/// button only appears in password (session) mode.
fn layout(title: &str, active: &str, user: Option<&str>, notice: &str, body: &str) -> String {
    let nav = NAV
        .iter()
        .map(|(href, label)| {
            if *href == active {
                format!("<a class=\"active\" href=\"{href}\">{label}</a>")
            } else {
                format!("<a href=\"{href}\">{label}</a>")
            }
        })
        .collect::<Vec<_>>()
        .join("");
    let who = match user {
        Some(user) => format!(
            "<span class=\"who\">{}</span><form method=\"post\" action=\"/logout\">\
             <button class=\"grey small\" type=\"submit\">Logout</button></form>",
            escape_html(user)
        ),
        None => String::new(),
    };
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title} — reflexion</title><style>{CSS}</style></head><body>\
         <aside class=\"sidebar\"><div class=\"side-head\"></div><nav>{nav}</nav>\
         <div class=\"side-foot\">reflexion-agent {version}<br>protocol {protocol}</div></aside>\
         <header class=\"topbar\"><span class=\"wordmark\"><span class=\"wm-a\">reflex</span><span class=\"wm-b\">ion</span></span>\
         <span class=\"spacer\"></span>{who}</header>\
         <main>{notice}{body}</main></body></html>",
        title = escape_html(title),
        version = env!("CARGO_PKG_VERSION"),
        protocol = crate::PROTOCOL_VERSION,
    )
}

/// The standalone frame for the login page: no sidebar, one
/// centered card on the mint background.
fn login_layout(notice: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Login — reflexion</title><style>{CSS}</style></head><body>\
         <div class=\"login-wrap\"><div class=\"login-card\">{notice}{body}</div></div>\
         </body></html>"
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

/// A status pill: `<span class="pill …">text</span>`.
fn pill(class: &str, text: &str) -> String {
    format!("<span class=\"pill {class}\">{}</span>", escape_html(text))
}

/// Checker severities as the original's Passed / Failed pills,
/// with WARN as an amber pill.
fn level_pill(level: sysinfo::Level) -> String {
    match level {
        sysinfo::Level::Pass => pill("pass", "Passed"),
        sysinfo::Level::Warn => pill("warn", "Warning"),
        sysinfo::Level::Fail => pill("fail", "Failed"),
    }
}

/// A systemd state as a running / stopped pill.
fn service_pill(state: &str) -> String {
    match state {
        "active" => pill("pass", "running"),
        "inactive" => pill("fail", "stopped"),
        "failed" => pill("fail", "failed"),
        "not installed" => pill("off", "not installed"),
        other => pill("warn", other),
    }
}

/// Data shown on the Home page.
pub struct HomeView {
    pub hostname: String,
    pub os_line: String,
    pub agent_version: String,
    pub protocol_version: String,
    pub device_id: Option<String>,
    pub registered: bool,
    pub broker: Option<String>,
    pub applied_version: Option<u64>,
    /// (display label, systemd state) for the service rows.
    pub services: Vec<(String, String)>,
    /// Self-upgrade audit summary (OP-09), when an upgrade
    /// instruction has ever been seen: (phase, detail).
    pub upgrade: Option<(String, String)>,
}

/// Renders the Home page: the Device Information card, in the
/// original's two-column label/value style.
pub fn render_home(view: &HomeView, query: &HashMap<String, String>, user: Option<&str>) -> String {
    let registration = if view.registered {
        format!(
            "{} &nbsp;broker <code>{}</code>",
            pill("pass", "Registered"),
            escape_html(view.broker.as_deref().unwrap_or("(unknown)"))
        )
    } else {
        format!(
            "{} &nbsp;register this device on the Settings page",
            pill("off", "Not registered")
        )
    };
    let applied = match view.applied_version {
        Some(version) => format!("version {version}"),
        None => "none applied yet".to_string(),
    };
    let mut rows = String::new();
    let mut kv = |key: &str, value: String| {
        rows.push_str(&format!(
            "<tr><td class=\"k\">{}</td><td>{}</td></tr>",
            escape_html(key),
            value
        ));
    };
    kv("Hostname", escape_html(&view.hostname));
    kv("Operating system", escape_html(&view.os_line));
    kv(
        "Agent version",
        format!(
            "{} (protocol {})",
            escape_html(&view.agent_version),
            escape_html(&view.protocol_version)
        ),
    );
    kv("Local UI version", escape_html(&view.agent_version));
    kv(
        "Device ID",
        format!(
            "<code>{}</code>",
            escape_html(view.device_id.as_deref().unwrap_or("—"))
        ),
    );
    kv("Registration", registration);
    kv("Applied configuration", applied);
    for (label, state) in &view.services {
        kv(label, service_pill(state));
    }
    // OP-09: the last self-upgrade attempt and its outcome,
    // refusals and rollbacks included — the same audit the
    // backend sees in the stats reply.
    if let Some((phase, detail)) = &view.upgrade {
        kv(
            "Software upgrade",
            format!(
                "{} &nbsp;{}",
                pill(
                    match phase.as_str() {
                        "committed" => "pass",
                        "refused" | "failed" | "rolled-back" => "fail",
                        _ => "warn",
                    },
                    phase,
                ),
                escape_html(detail)
            ),
        );
    }
    let body = format!(
        "<section class=\"card\"><h2>Device Information</h2>\
         <table class=\"kv\">{rows}</table></section>"
    );
    layout("Home", "/", user, &flash(query), &body)
}

/// Renders the System Checker page from evaluated checks.
/// A non-passing line with a fix gets a Fix button (leading
/// to the confirmation page); a line whose fix is withheld
/// shows the reason instead; every other line shows a dash —
/// those stay advice-only by design (see [`sysinfo::Fix`]).
pub fn render_checks(
    checks: &[sysinfo::Check],
    query: &HashMap<String, String>,
    user: Option<&str>,
) -> String {
    let mut rows = String::new();
    for check in checks {
        let action = if check.level == sysinfo::Level::Pass {
            "—".to_string()
        } else if check.fix.is_some() {
            format!(
                "<a class=\"btn small\" href=\"/checker/fix?check={}\">Fix</a>",
                url_encode(&check.name)
            )
        } else if let Some(note) = &check.fix_note {
            escape_html(note)
        } else {
            "—".to_string()
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&check.name),
            level_pill(check.level),
            escape_html(&check.detail),
            action,
        ));
    }
    let banner = if checks
        .iter()
        .any(|check| check.level == sysinfo::Level::Fail)
    {
        "<p class=\"banner-fail\">Warning: There are failed system checks! \
         You need to fix them before continuing.</p>"
    } else if checks
        .iter()
        .any(|check| check.level == sysinfo::Level::Warn)
    {
        "<p class=\"notice\">Some checks need attention; see the Warning lines below.</p>"
    } else {
        ""
    };
    let body = format!(
        "<section class=\"card\"><div class=\"card-head\"><h2>System Checker</h2>\
         <a class=\"btn\" href=\"/checker\">Run System Checker</a></div>\
         <p>Requirement checks for this host, evaluated when this page was \
         loaded. Lines with a safe fix — raising <code>vm.nr_hugepages</code> \
         at runtime, or starting a stopped service — offer a Fix button; \
         the fix runs only after a confirmation step. All other lines say \
         what to change and stay advice-only: the checker never installs \
         packages, changes network configuration or binds interfaces.</p>{banner}\
         <table class=\"data\"><tr><th>Check</th><th>Result</th><th>Detail</th><th>Action</th></tr>{rows}</table></section>"
    );
    layout("System Checker", "/checker", user, &flash(query), &body)
}

/// Renders the confirmation page for one checker fix: what
/// will happen, a POST form carrying the check name, and a
/// cancel link back to the checker. Same shape as the
/// Advanced danger-zone confirmations.
pub fn render_fix_confirm(check: &sysinfo::Check, user: Option<&str>) -> String {
    let fix = check.fix.as_ref().expect("confirm page needs a fix");
    let body = format!(
        "<section class=\"card\"><h2>Fix: {}</h2>\
         <p>Current result: {} — {}</p><p>{}</p>\
         <form method=\"post\" action=\"/checker/fix\">\
         <input type=\"hidden\" name=\"check\" value=\"{}\">\
         <button type=\"submit\">Apply fix</button> \
         <a class=\"btn grey\" href=\"/checker\">Cancel</a></form></section>",
        escape_html(&check.name),
        check.level.label(),
        escape_html(&check.detail),
        escape_html(&fix.describe()),
        escape_html(&check.name),
    );
    layout("Fix check", "/checker", user, "", &body)
}

/// Renders the Interfaces page: the inventory plus one edit form
/// per interface.
pub fn render_interfaces(
    interfaces: &[sysinfo::InterfaceInfo],
    edits: &sysinfo::InterfaceEdits,
    can_edit: bool,
    query: &HashMap<String, String>,
    user: Option<&str>,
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
                     <button class=\"grey\" type=\"submit\">Remove UI-managed configuration</button></form>",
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
        "<section class=\"card\"><h2>Interfaces</h2>\
         <table class=\"data\"><tr><th>Name</th><th>MAC</th><th>MTU</th><th>State</th><th>Carrier</th><th>Driver</th><th>Addresses</th></tr>{rows}</table>\
         {edit_note}{forms}</section>"
    );
    layout("Interfaces", "/interfaces", user, &flash(query), &body)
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
pub fn render_settings(
    view: &SettingsView,
    query: &HashMap<String, String>,
    user: Option<&str>,
) -> String {
    let state = if view.registered {
        format!(
            "<p>{} &nbsp;Channel broker: <code>{}</code></p>",
            pill("pass", "Registered"),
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
        "<section class=\"card\"><h2>Settings</h2>{state}\
         <p>Management server: <code>{server}</code><br>Machine name: <code>{machine}</code><br>{applied}</p>{service}</section>\
         <section class=\"card\"><h2>Register this device</h2>\
         <form method=\"post\" action=\"/settings/register\">\
         <label>Management server URL <input type=\"text\" name=\"server\" value=\"{server}\"></label>\
         <label>Organization registration token <input type=\"password\" name=\"token\" autocomplete=\"off\"></label>\
         <button type=\"submit\">Register this device</button></form>\
         <p>Registration uses the same request as <code>reflexion-agent register</code>. \
         After registering, approve the device in the management frontend and start \
         the agent service (<code>systemctl start reflexion-agent</code>).</p></section>",
        server = escape_html(&view.server),
        machine = escape_html(&view.machine_name),
    );
    layout("Settings", "/settings", user, &flash(query), &body)
}

/// Renders the login page.
pub fn render_login(query: &HashMap<String, String>) -> String {
    let body = "<h1>Login to <span class=\"teal\">reflexion</span></h1>\
         <p>Sign in with the local UI admin password.</p>\
         <form method=\"post\" action=\"/login\">\
         <label>Username <input type=\"text\" name=\"username\" value=\"admin\" readonly></label>\
         <label>Password <input type=\"password\" name=\"password\" autocomplete=\"current-password\"></label>\
         <button type=\"submit\">Login</button></form>"
        .to_string();
    login_layout(&flash(query), &body)
}

/// Data shown on the Troubleshoot page.
pub struct TroubleshootView {
    pub unit: String,
    pub lines: u32,
    pub filter: String,
    pub log_text: String,
    pub is_error: bool,
}

/// Renders the Troubleshoot page: the journal viewer form plus
/// the log output, and the log-archive download.
pub fn render_troubleshoot(
    view: &TroubleshootView,
    query: &HashMap<String, String>,
    user: Option<&str>,
) -> String {
    let unit_options = sysinfo::JOURNAL_UNITS
        .iter()
        .map(|unit| {
            if *unit == view.unit {
                format!("<option value=\"{unit}\" selected>{unit}</option>")
            } else {
                format!("<option value=\"{unit}\">{unit}</option>")
            }
        })
        .collect::<Vec<_>>()
        .join("");
    let line_options = sysinfo::JOURNAL_LINE_COUNTS
        .iter()
        .map(|count| {
            if *count == view.lines {
                format!("<option value=\"{count}\" selected>{count}</option>")
            } else {
                format!("<option value=\"{count}\">{count}</option>")
            }
        })
        .collect::<Vec<_>>()
        .join("");
    let error = if view.is_error {
        "<p class=\"err\">The journal could not be read; the output below says why.</p>"
    } else {
        ""
    };
    let body = format!(
        "<section class=\"card\"><div class=\"card-head\"><h2>Logs</h2>\
         <a class=\"btn\" href=\"/troubleshoot/download\">Download all logs</a></div>\
         <form method=\"get\" action=\"/troubleshoot\"><div class=\"inline-form\">\
         <div><label>Unit <select name=\"unit\">{unit_options}</select></label></div>\
         <div><label>Lines <select name=\"lines\">{line_options}</select></label></div>\
         <div><label>Filter <input type=\"text\" name=\"filter\" value=\"{filter}\"></label></div>\
         <div><button type=\"submit\">Fetch Logs</button></div></div></form>{error}\
         <pre class=\"log\">{log}</pre></section>",
        filter = escape_html(&view.filter),
        log = escape_html(&view.log_text),
    );
    layout("Troubleshoot", "/troubleshoot", user, &flash(query), &body)
}

/// Data shown on the Advanced page.
pub struct AdvancedView {
    /// (unit, display label, systemd state).
    pub services: Vec<(String, String, String)>,
    pub registered: bool,
}

/// Renders the Advanced page: the System Services table with a
/// restart button per service, and the danger zone.
pub fn render_advanced(
    view: &AdvancedView,
    query: &HashMap<String, String>,
    user: Option<&str>,
) -> String {
    let mut rows = String::new();
    for (unit, label, state) in &view.services {
        rows.push_str(&format!(
            "<tr><td>{label}<br><code>{unit}</code></td><td>{pill}</td>\
             <td><form method=\"post\" action=\"/advanced/restart\">\
             <input type=\"hidden\" name=\"unit\" value=\"{unit}\">\
             <button class=\"small\" type=\"submit\">Restart</button></form></td></tr>",
            label = escape_html(label),
            unit = escape_html(unit),
            pill = service_pill(state),
        ));
    }
    let reset_note = if view.registered {
        "This device is registered: delete it in the management frontend first, \
         as the original requires, or it will reappear there as a stale entry."
    } else {
        "This device is not registered; resetting only clears local state."
    };
    let body = format!(
        "<section class=\"card\"><h2>System Services</h2>\
         <table class=\"data\"><tr><th>Service</th><th>Status</th><th>Action</th></tr>{rows}</table></section>\
         <section class=\"card\"><h2>Advanced</h2>\
         <div class=\"danger-row\"><div><strong>Clear Device Configuration</strong>\
         <p>Deletes the applied device configuration (current and previous) \
         from this device. The device stays registered; the backend will push \
         its configuration again on the next sync.</p></div>\
         <a class=\"btn danger\" href=\"/advanced/clear\">Clear configuration</a></div>\
         <div class=\"danger-row\"><div><strong>Reset Device</strong>\
         <p>Deletes the device identity and the applied configuration, \
         returning this device to the unregistered state. {reset_note}</p></div>\
         <a class=\"btn danger\" href=\"/advanced/reset\">Reset device</a></div></section>"
    );
    layout("Advanced", "/advanced", user, &flash(query), &body)
}

/// Renders a POST confirmation page for a danger-zone action
/// (no JavaScript: a plain form, plus a cancel link).
pub fn render_confirm(
    title: &str,
    text: &str,
    post_path: &str,
    button: &str,
    user: Option<&str>,
) -> String {
    let body = format!(
        "<section class=\"card\"><h2>{}</h2><p>{}</p>\
         <form method=\"post\" action=\"{post_path}\">\
         <button class=\"danger\" type=\"submit\">{}</button> \
         <a class=\"btn grey\" href=\"/advanced\">Cancel</a></form></section>",
        escape_html(title),
        escape_html(text),
        escape_html(button),
    );
    layout(title, "/advanced", user, "", &body)
}

// ----------------------------------------------------------------
// Advanced actions: state files and services

/// The services the Advanced page lists and may restart:
/// (unit, display label). A closed whitelist — the unit name
/// reaches a subprocess argument.
pub const SERVICE_UNITS: [(&str, &str); 4] = [
    ("reflexion-agent", "Device management"),
    ("reflexion-agent-ui", "Local web UI"),
    ("vpp", "Data plane (VPP)"),
    ("frr", "Routing (FRR)"),
];

/// Restarts a whitelisted service with systemctl. Restarting
/// the UI's own unit is scheduled through systemd-run instead,
/// so the request escapes the UI's cgroup and survives the UI
/// being stopped (with a detached-shell fallback).
pub fn restart_service(unit: &str) -> Result<String, String> {
    if !SERVICE_UNITS.iter().any(|(name, _)| *name == unit) {
        return Err(format!("unknown service: {unit}"));
    }
    if unit == "reflexion-agent-ui" {
        return schedule_self_restart();
    }
    systemctl_restart(unit)
}

fn systemctl_restart(unit: &str) -> Result<String, String> {
    match std::process::Command::new("systemctl")
        .args(["restart", unit])
        .output()
    {
        Ok(output) if output.status.success() => Ok(format!("{unit} restarted")),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                Err(format!(
                    "systemctl restart {unit} failed ({})",
                    output.status
                ))
            } else {
                Err(format!("systemctl restart {unit} failed: {stderr}"))
            }
        }
        Err(err) => Err(format!("cannot run systemctl: {err}")),
    }
}

fn schedule_self_restart() -> Result<String, String> {
    let scheduled = std::process::Command::new("systemd-run")
        .args([
            "--on-active=2s",
            "systemctl",
            "restart",
            "reflexion-agent-ui",
        ])
        .output();
    match scheduled {
        Ok(output) if output.status.success() => {
            Ok("reflexion-agent-ui restart scheduled; this page will disconnect".to_string())
        }
        _ => {
            // Fallback: a detached shell that restarts the unit
            // after this response has been delivered.
            match std::process::Command::new("sh")
                .args(["-c", "sleep 2; systemctl restart reflexion-agent-ui"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                Ok(_) => Ok(
                    "reflexion-agent-ui restart scheduled; this page will disconnect".to_string(),
                ),
                Err(err) => Err(format!("cannot schedule the UI restart: {err}")),
            }
        }
    }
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

fn respond(
    status: u16,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in extra_headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn response(status: u16, content_type: &str, body: &str) -> Vec<u8> {
    respond(status, content_type, body.as_bytes(), &[])
}

fn response_html(body: &str) -> Vec<u8> {
    response(200, "text/html; charset=utf-8", body)
}

fn redirect(location: &str) -> Vec<u8> {
    redirect_with(location, &[])
}

fn redirect_with(location: &str, extra_headers: &[(&str, &str)]) -> Vec<u8> {
    let mut headers = vec![("Location", location)];
    headers.extend_from_slice(extra_headers);
    respond(303, "text/plain; charset=utf-8", b"", &headers)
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
    sessions: SessionStore,
    /// True while the listener terminates TLS: session cookies
    /// are issued with the `Secure` attribute.
    tls_active: bool,
}

impl Ui {
    fn netplan_file(&self) -> PathBuf {
        self.netplan_dir.join("60-reflexion-ui.yaml")
    }

    fn interfaces(&self) -> Vec<sysinfo::InterfaceInfo> {
        let ip_json = sysinfo::ip_addr_json();
        sysinfo::gather_interfaces(Path::new("/sys/class/net"), ip_json.as_ref())
    }

    /// The topbar's user label: `admin` in session mode, nothing
    /// in the password-less loopback mode (no logout to offer).
    fn user_label(&self) -> Option<&str> {
        if self.settings.password.is_some() {
            Some("admin")
        } else {
            None
        }
    }

    fn session_token(&self, request: &Request) -> Option<String> {
        let header = request.headers.get("cookie")?;
        parse_cookies(header).get(SESSION_COOKIE).cloned()
    }

    fn authenticated(&self, request: &Request) -> bool {
        match self.session_token(request) {
            Some(token) => self.sessions.validate(&token, Instant::now()),
            None => false,
        }
    }

    fn post_login(&self, request: &Request) -> Vec<u8> {
        let Some(password) = &self.settings.password else {
            return redirect("/");
        };
        let fields = parse_form(&request.body);
        let username = fields
            .get("username")
            .map(String::as_str)
            .unwrap_or("admin");
        let candidate = fields.get("password").map(String::as_str).unwrap_or("");
        if username == "admin" && candidate == password {
            let token = self.sessions.create(Instant::now());
            let cookie = session_cookie_header(&token, self.tls_active);
            redirect_with("/", &[("Set-Cookie", &cookie)])
        } else {
            redirect_flash("/login", "err", "invalid username or password")
        }
    }

    fn post_logout(&self, request: &Request) -> Vec<u8> {
        if let Some(token) = self.session_token(request) {
            self.sessions.invalidate(&token);
        }
        if self.settings.password.is_some() {
            let cookie = clear_cookie_header(self.tls_active);
            redirect_with("/login", &[("Set-Cookie", &cookie)])
        } else {
            redirect("/")
        }
    }

    /// Gathers facts and evaluates the system checks (shared by
    /// the checker page and the log archive's text export).
    async fn evaluate_checks(&self) -> Vec<sysinfo::Check> {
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
        sysinfo::evaluate(&facts)
    }

    async fn checks_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let checks = self.evaluate_checks().await;
        response_html(&render_checks(&checks, query, self.user_label()))
    }

    /// The fix confirmation page. The check is re-evaluated
    /// here and must still offer the fix — the name in the
    /// query only selects which line is meant, never what
    /// runs.
    async fn fix_confirm_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let name = query.get("check").cloned().unwrap_or_default();
        let checks = self.evaluate_checks().await;
        match checks
            .iter()
            .find(|check| check.name == name && check.fix.is_some())
        {
            Some(check) => response_html(&render_fix_confirm(check, self.user_label())),
            None => redirect_flash("/checker", "err", "that check does not offer a fix"),
        }
    }

    /// Applies one checker fix. The posted name is resolved
    /// against a fresh evaluation, so the fix that runs is
    /// always one [`sysinfo::evaluate`] currently offers for
    /// this host — nothing client-supplied reaches a command.
    /// Afterwards the checks are re-evaluated and the flash
    /// reports the line's fresh verdict alongside the fix's
    /// own summary; a failed fix reports its error as-is.
    async fn post_fix(&self, body: &str) -> Vec<u8> {
        if !sysinfo::is_root() {
            return redirect_flash(
                "/checker",
                "err",
                "the UI is not running as root; auto-fix is disabled",
            );
        }
        let fields = parse_form(body);
        let name = fields.get("check").cloned().unwrap_or_default();
        let checks = self.evaluate_checks().await;
        let Some(fix) = checks
            .iter()
            .find(|check| check.name == name)
            .and_then(|check| check.fix.clone())
        else {
            return redirect_flash(
                "/checker",
                "err",
                "that check no longer offers a fix (it may already pass)",
            );
        };
        match sysinfo::apply_fix(&fix) {
            Ok(summary) => {
                let fresh = self.evaluate_checks().await;
                let verdict = fresh
                    .iter()
                    .find(|check| check.name == name)
                    .map(|check| format!("; {name} now reports {}", check.level.label()))
                    .unwrap_or_default();
                redirect_flash("/checker", "msg", &format!("{summary}{verdict}"))
            }
            Err(err) => redirect_flash("/checker", "err", &format!("fix failed: {err}")),
        }
    }

    fn home_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let interfaces = self.interfaces();
        let facts = sysinfo::gather_facts(&interfaces);
        let identity = Identity::load(&self.config.state_dir).ok().flatten();
        let applied_version = Applier::new(&self.config.state_dir)
            .ok()
            .and_then(|applier| applier.current_version().ok().flatten());
        let services = [
            ("reflexion-agent", "Device management"),
            ("vpp", "Data plane (VPP)"),
            ("frr", "Routing (FRR)"),
        ]
        .iter()
        .map(|(unit, label)| {
            let state = if sysinfo::service_exists(unit) {
                sysinfo::service_state(unit)
            } else {
                "not installed".to_string()
            };
            (label.to_string(), state)
        })
        .collect();
        let os_line = if facts.os_pretty.is_empty() {
            format!("unknown OS, kernel {}", facts.kernel)
        } else {
            format!("{}, kernel {}", facts.os_pretty, facts.kernel)
        };
        let view = HomeView {
            hostname: self.config.machine_name.clone(),
            os_line,
            agent_version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: crate::PROTOCOL_VERSION.to_string(),
            device_id: self.config.machine_id().ok(),
            registered: identity.is_some(),
            broker: identity.map(|identity| identity.server),
            applied_version,
            services,
            upgrade: crate::upgrade::load_state(&self.config.state_dir)
                .map(|state| (state.phase, state.detail)),
        };
        response_html(&render_home(&view, query, self.user_label()))
    }

    fn interfaces_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let interfaces = self.interfaces();
        let edits = sysinfo::load_edits(&self.config.state_dir);
        response_html(&render_interfaces(
            &interfaces,
            &edits,
            sysinfo::is_root(),
            query,
            self.user_label(),
        ))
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
        response_html(&render_settings(&view, query, self.user_label()))
    }

    fn troubleshoot_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let unit = query
            .get("unit")
            .map(String::as_str)
            .filter(|unit| sysinfo::JOURNAL_UNITS.contains(unit))
            .unwrap_or(sysinfo::JOURNAL_UNITS[0])
            .to_string();
        let lines: u32 = query
            .get("lines")
            .and_then(|value| value.parse().ok())
            .filter(|count| sysinfo::JOURNAL_LINE_COUNTS.contains(count))
            .unwrap_or(sysinfo::JOURNAL_LINE_COUNTS[0]);
        let filter = query.get("filter").cloned().unwrap_or_default();
        let (log_text, is_error) = match sysinfo::journal(&unit, lines) {
            Ok(text) => (sysinfo::filter_log_lines(&text, &filter), false),
            Err(err) => (err, true),
        };
        let view = TroubleshootView {
            unit,
            lines,
            filter,
            log_text,
            is_error,
        };
        response_html(&render_troubleshoot(&view, query, self.user_label()))
    }

    async fn logs_download(&self) -> Vec<u8> {
        let mut journals: Vec<(&str, String)> = Vec::new();
        for unit in sysinfo::JOURNAL_UNITS {
            let text = match sysinfo::journal(unit, 500) {
                Ok(text) => text,
                Err(err) => format!("(journal unavailable: {err})\n"),
            };
            journals.push((unit, text));
        }
        let checks = self.evaluate_checks().await;
        let mut checker_text = String::from("System Checker results\n");
        for check in &checks {
            checker_text.push_str(&format!(
                "{:<7} {} — {}\n",
                check.level.label(),
                check.name,
                check.detail
            ));
        }
        let interfaces = self.interfaces();
        let mut interfaces_text = String::new();
        for iface in &interfaces {
            interfaces_text.push_str(&format!(
                "{} mac={} mtu={} state={} carrier={} driver={} addresses={}\n",
                iface.name,
                iface.mac,
                iface.mtu,
                iface.operstate,
                iface.carrier.map(|c| c.to_string()).unwrap_or_default(),
                iface.driver.as_deref().unwrap_or(""),
                iface.addresses.join(","),
            ));
        }
        let facts = sysinfo::gather_facts(&interfaces);
        let versions_text = format!(
            "reflexion-agent {} (protocol {})\n\
             hostname: {}\n\
             os: {}\n\
             kernel: {}\n\
             generated: unix {}\n",
            env!("CARGO_PKG_VERSION"),
            crate::PROTOCOL_VERSION,
            self.config.machine_name,
            facts.os_pretty,
            facts.kernel,
            unix_now(),
        );
        let entries = archive_entries(&journals, &checker_text, &interfaces_text, &versions_text);
        let tar = build_tar(&entries, unix_now());
        let gz = gzip(&tar);
        respond(
            200,
            "application/gzip",
            &gz,
            &[(
                "Content-Disposition",
                "attachment; filename=\"reflexion-logs.tar.gz\"",
            )],
        )
    }

    fn advanced_page(&self, query: &HashMap<String, String>) -> Vec<u8> {
        let services = SERVICE_UNITS
            .iter()
            .map(|(unit, label)| {
                let state = if sysinfo::service_exists(unit) {
                    sysinfo::service_state(unit)
                } else {
                    "not installed".to_string()
                };
                (unit.to_string(), label.to_string(), state)
            })
            .collect();
        let view = AdvancedView {
            services,
            registered: Identity::load(&self.config.state_dir)
                .ok()
                .flatten()
                .is_some(),
        };
        response_html(&render_advanced(&view, query, self.user_label()))
    }

    fn post_restart(&self, body: &str) -> Vec<u8> {
        let fields = parse_form(body);
        let unit = fields.get("unit").cloned().unwrap_or_default();
        match restart_service(&unit) {
            Ok(summary) => redirect_flash("/advanced", "msg", &summary),
            Err(err) => redirect_flash("/advanced", "err", &err),
        }
    }

    fn post_clear(&self) -> Vec<u8> {
        match clear_applied_state(&self.config.state_dir) {
            Ok(removed) if removed.is_empty() => {
                redirect_flash("/advanced", "msg", "no applied configuration to clear")
            }
            Ok(removed) => redirect_flash(
                "/advanced",
                "msg",
                &format!(
                    "applied configuration cleared (removed {})",
                    removed.join(", ")
                ),
            ),
            Err(err) => redirect_flash("/advanced", "err", &format!("clear refused: {err}")),
        }
    }

    fn post_reset(&self) -> Vec<u8> {
        match reset_device(&self.config.state_dir) {
            Ok(removed) if removed.is_empty() => {
                redirect_flash("/advanced", "msg", "device was already unregistered")
            }
            Ok(removed) => redirect_flash(
                "/settings",
                "msg",
                &format!(
                    "device reset to unregistered (removed {})",
                    removed.join(", ")
                ),
            ),
            Err(err) => redirect_flash("/advanced", "err", &format!("reset refused: {err}")),
        }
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
            machine_id_override: self.config.machine_id_override.clone(),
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
        // The login wall exists only in password mode; without a
        // password the UI is loopback-only and skips it (the
        // #17 rule, unchanged).
        if self.settings.password.is_some() {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/login") => {
                    if self.authenticated(request) {
                        return redirect("/");
                    }
                    return response_html(&render_login(&request.query));
                }
                ("POST", "/login") => return self.post_login(request),
                ("POST", "/logout") => return self.post_logout(request),
                _ => {
                    if !self.authenticated(request) {
                        return redirect("/login");
                    }
                }
            }
        } else if matches!(request.path.as_str(), "/login" | "/logout") {
            return redirect("/");
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => self.home_page(&request.query),
            ("GET", "/checker") => self.checks_page(&request.query).await,
            ("GET", "/checker/fix") => self.fix_confirm_page(&request.query).await,
            ("POST", "/checker/fix") => self.post_fix(&request.body).await,
            ("GET", "/checks") => redirect("/checker"),
            ("GET", "/interfaces") => self.interfaces_page(&request.query),
            ("POST", "/interfaces") => self.post_interfaces(&request.body),
            ("POST", "/interfaces/remove") => self.post_interfaces_remove(&request.body),
            ("GET", "/settings") => self.settings_page(&request.query),
            ("POST", "/settings/register") => self.post_register(&request.body).await,
            ("GET", "/troubleshoot") => self.troubleshoot_page(&request.query),
            ("GET", "/troubleshoot/download") => self.logs_download().await,
            ("GET", "/advanced") => self.advanced_page(&request.query),
            ("POST", "/advanced/restart") => self.post_restart(&request.body),
            ("GET", "/advanced/clear") => response_html(&render_confirm(
                "Clear Device Configuration",
                "This deletes the applied device configuration (current and previous) \
                 from this device. The device stays registered. This cannot be undone \
                 from here — the backend pushes its configuration again on the next sync.",
                "/advanced/clear",
                "Clear configuration",
                self.user_label(),
            )),
            ("POST", "/advanced/clear") => self.post_clear(),
            ("GET", "/advanced/reset") => response_html(&render_confirm(
                "Reset Device",
                "This deletes the device identity and the applied configuration, \
                 returning this device to the unregistered state. Delete the device \
                 in the management frontend first, as the original requires, or it \
                 will reappear there as a stale entry. This cannot be undone.",
                "/advanced/reset",
                "Reset device",
                self.user_label(),
            )),
            ("POST", "/advanced/reset") => self.post_reset(),
            _ => response(404, "text/plain; charset=utf-8", "not found"),
        }
    }
}

/// Serves the UI until the listener fails or the task is killed.
/// Long-running by design (it is a daemon mode of the binary).
/// With `tls` present the single listener terminates TLS and
/// serves HTTPS only — there is no plain-HTTP fallback on the
/// port and no redirect (the UI has no second port to redirect
/// from; see the module documentation).
pub async fn serve(
    config: AgentConfig,
    settings: UiSettings,
    tls: Option<UiTlsSettings>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let addr = SocketAddr::new(settings.bind, settings.port);
    let listener = TcpListener::bind(addr).await?;
    serve_on(listener, config, settings, tls).await
}

/// Serves the UI on an already-bound listener. Split from
/// [`serve`] so tests can bind port 0 themselves and hand the
/// listener over: probing for a free port, dropping the probe
/// socket, and rebinding races every other test that binds an
/// ephemeral port in between — the loser of that race connects
/// to a stranger's listener and sees its handshake reset when
/// that listener goes away.
async fn serve_on(
    listener: TcpListener,
    config: AgentConfig,
    settings: UiSettings,
    tls: Option<UiTlsSettings>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let netplan_dir = std::env::var("REFLEXION_UI_NETPLAN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/etc/netplan"));
    let ui = Ui {
        config,
        settings,
        netplan_dir,
        sessions: SessionStore::new(),
        tls_active: tls.is_some(),
    };
    if ui.settings.forced_loopback {
        eprintln!(
            "reflexion-agent ui: a non-loopback bind was requested without a UI password; \
             binding {} instead (set REFLEXION_UI_PASSWORD to expose the UI)",
            listener.local_addr()?
        );
    }
    let scheme = if tls.is_some() { "HTTPS" } else { "plain HTTP" };
    if ui.settings.password.is_none() {
        eprintln!(
            "reflexion-agent ui: no UI password configured; serving on {} over {scheme} \
             without a login (loopback only)",
            listener.local_addr()?
        );
    } else {
        eprintln!(
            "reflexion-agent ui: serving on {} over {scheme} (form login, user \"admin\")",
            listener.local_addr()?
        );
    }
    if tls.is_none() {
        eprintln!(
            "reflexion-agent ui: HTTPS is not configured; set --https-cert and \
             --https-cert-key (or REFLEXION_UI_HTTPS_CERT and REFLEXION_UI_HTTPS_CERT_KEY) \
             to serve HTTPS instead"
        );
    }
    let ui = Arc::new(ui);
    let acceptor = tls.map(|settings| settings.acceptor());
    loop {
        let (stream, _peer) = listener.accept().await?;
        let ui = ui.clone();
        match &acceptor {
            Some(acceptor) => {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    // A failed handshake (a plain-HTTP probe, a
                    // scanner) just drops the connection; there
                    // is no request to answer yet.
                    if let Ok(mut stream) = acceptor.accept(stream).await {
                        let _ = handle_connection(&ui, &mut stream).await;
                    }
                });
            }
            None => {
                tokio::spawn(async move {
                    let mut stream = stream;
                    let _ = handle_connection(&ui, &mut stream).await;
                });
            }
        }
    }
}

async fn handle_connection<S>(
    ui: &Ui,
    stream: &mut S,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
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
    fn session_lifecycle_and_expiry() {
        let store = SessionStore::with_ttl(Duration::from_secs(60));
        let t0 = Instant::now();
        let token = store.create(t0);
        assert_eq!(token.len(), 64);
        assert!(store.validate(&token, t0));
        assert!(store.validate(&token, t0 + Duration::from_secs(59)));
        // Expired sessions no longer validate (and are purged).
        assert!(!store.validate(&token, t0 + Duration::from_secs(61)));
        assert!(!store.validate("no-such-token", t0));
        // Logout invalidates immediately.
        let token = store.create(t0);
        store.invalidate(&token);
        assert!(!store.validate(&token, t0));
        // Tokens are unique per session.
        assert_ne!(store.create(t0), store.create(t0));
    }

    #[test]
    fn cookie_headers_and_parsing() {
        let header = session_cookie_header("abc123", false);
        assert!(header.starts_with("reflexion_session=abc123"));
        assert!(header.contains("HttpOnly"));
        assert!(header.contains("SameSite=Strict"));
        assert!(header.contains("Path=/"));
        assert!(header.contains("Max-Age=43200"));
        // Plain HTTP: no Secure attribute (the browser would
        // never send the cookie back over HTTP with one).
        assert!(!header.contains("Secure"));
        assert!(clear_cookie_header(false).contains("Max-Age=0"));
        assert!(!clear_cookie_header(false).contains("Secure"));
        // Over HTTPS the session cookie is Secure, on the way
        // in and on the way out.
        let secure = session_cookie_header("abc123", true);
        assert!(secure.contains("; Secure"), "{secure}");
        assert!(clear_cookie_header(true).contains("; Secure"));
        assert!(clear_cookie_header(true).contains("Max-Age=0"));
        let cookies = parse_cookies("theme=dark; reflexion_session=abc123; other=1");
        assert_eq!(cookies.get("reflexion_session").unwrap(), "abc123");
        assert_eq!(cookies.get("theme").unwrap(), "dark");
    }

    // -- HTTPS (AG-04) -------------------------------------------

    const TLS_CERT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/cert.pem");
    const TLS_KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/key.pem");
    const TLS_CA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/ca.pem");

    #[test]
    fn tls_unconfigured_is_plain_http() {
        assert!(UiTlsSettings::resolve("", "").unwrap().is_none());
    }

    #[test]
    fn tls_one_sided_configuration_is_an_error() {
        let error = UiTlsSettings::resolve(TLS_CERT, "").unwrap_err();
        assert!(error.to_string().contains("https-cert-key"), "{error}");

        let error = UiTlsSettings::resolve("", TLS_KEY).unwrap_err();
        assert!(
            error.to_string().contains("https-cert-key is set"),
            "{error}"
        );
    }

    #[test]
    fn tls_unreadable_certificate_fails_with_the_file_named() {
        let error = UiTlsSettings::resolve("/nonexistent/ui-certificate.pem", TLS_KEY).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("/nonexistent/ui-certificate.pem"),
            "{error}"
        );
    }

    #[test]
    fn tls_mismatched_key_fails_to_load() {
        // The certificate as its own "key" parses as PEM but
        // is not a private key: loading must fail, not serve.
        assert!(UiTlsSettings::resolve(TLS_CERT, TLS_CERT).is_err());
    }

    #[test]
    fn tls_fixture_pair_loads() {
        assert!(UiTlsSettings::resolve(TLS_CERT, TLS_KEY).unwrap().is_some());
    }

    #[test]
    fn tls_paths_prefer_flags_and_trim_them() {
        let (cert, key) = load_tls_paths(Some(" /flag/cert.pem "), Some("/flag/key.pem"));
        assert_eq!(cert, "/flag/cert.pem");
        assert_eq!(key, "/flag/key.pem");
    }

    /// Binds an ephemeral loopback listener for a serve test.
    /// The listener itself is handed to `serve_on`, so the port
    /// is held from bind to serve with no drop-and-rebind gap
    /// for a parallel test to claim it in between.
    async fn bound_listener() -> (TcpListener, u16) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    fn serve_test_config(dir: &Path) -> AgentConfig {
        AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "edge-test".to_string(),
            state_dir: dir.to_path_buf(),
            machine_id_override: None,
        }
    }

    /// A rustls client configuration that verifies the server
    /// against the fixture CA as its only root — the real
    /// verification path, with a test root (the backend's TLS
    /// tests build the same shape).
    fn tls_client_config() -> Arc<rustls::ClientConfig> {
        use rustls::pki_types::pem::PemObject;
        use rustls::pki_types::CertificateDer;

        let cert_pem = std::fs::read(TLS_CA).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        for cert in CertificateDer::pem_slice_iter(&cert_pem) {
            roots.add(cert.unwrap()).unwrap();
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(config)
    }

    /// Sends one raw request over a fresh TLS connection and
    /// reads the whole response (the server closes after
    /// answering).
    async fn tls_request(
        connector: &tokio_rustls::TlsConnector,
        port: u16,
        request: &str,
    ) -> String {
        let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect to the test UI listener");
        let domain = rustls::pki_types::ServerName::try_from("localhost").unwrap();
        let mut stream = connector
            .connect(domain, tcp)
            .await
            .expect("TLS handshake with the test UI");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut raw))
            .await
            .expect("the UI answers in time")
            .unwrap();
        String::from_utf8_lossy(&raw).into_owned()
    }

    #[tokio::test]
    async fn https_login_flow_uses_a_secure_session_cookie() {
        let dir = tempfile::tempdir().unwrap();
        let (listener, port) = bound_listener().await;
        let settings = resolve_settings(
            Some(IpAddr::from([127, 0, 0, 1])),
            port,
            Some("ui-test-password".to_string()),
        );
        let tls = UiTlsSettings::resolve(TLS_CERT, TLS_KEY)
            .unwrap()
            .expect("the fixture pair configures TLS");
        let config = serve_test_config(dir.path());
        tokio::spawn(async move {
            let _ = serve_on(listener, config, settings, Some(tls)).await;
        });
        let connector = tokio_rustls::TlsConnector::from(tls_client_config());

        // The listener is already bound, so the connection
        // queues in its backlog until the serve task accepts;
        // no readiness probe is needed. Log in over TLS: the
        // handshake verifies against the fixture CA, and the
        // issued session cookie must carry Secure.
        let body = "username=admin&password=ui-test-password";
        let login_request = format!(
            "POST /login HTTP/1.1\r\nHost: localhost:{port}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let login = tls_request(&connector, port, &login_request).await;
        assert!(login.starts_with("HTTP/1.1 303"), "{login}");
        assert!(login.contains("Set-Cookie: reflexion_session="), "{login}");
        assert!(login.contains("; Secure"), "{login}");
        let token = session_token_from(&login).expect("a session token is issued");

        // The session works over TLS: the home page answers.
        let home = tls_request(
            &connector,
            port,
            &format!(
                "GET / HTTP/1.1\r\nHost: localhost:{port}\r\n\
                 Cookie: {SESSION_COOKIE}={token}\r\n\r\n"
            ),
        )
        .await;
        assert!(home.starts_with("HTTP/1.1 200"), "{home}");
    }

    #[tokio::test]
    async fn plain_http_still_serves_without_tls() {
        let dir = tempfile::tempdir().unwrap();
        let (listener, port) = bound_listener().await;
        let settings = resolve_settings(Some(IpAddr::from([127, 0, 0, 1])), port, None);
        let config = serve_test_config(dir.path());
        tokio::spawn(async move {
            let _ = serve_on(listener, config, settings, None).await;
        });
        // Already bound: the connection queues in the backlog
        // until the serve task accepts, no probe needed.
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream
            .write_all(format!("GET / HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut raw = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut raw))
            .await
            .expect("the UI answers in time")
            .unwrap();
        let response = String::from_utf8_lossy(&raw).into_owned();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        // No password → no login wall and no session cookie.
        assert!(!response.contains("Set-Cookie"), "{response}");
    }

    fn test_ui(password: Option<&str>) -> (tempfile::TempDir, Ui) {
        let dir = tempfile::tempdir().unwrap();
        let config = AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "edge-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            machine_id_override: None,
        };
        let settings = resolve_settings(None, 8080, password.map(str::to_string));
        let ui = Ui {
            config,
            settings,
            netplan_dir: dir.path().join("netplan"),
            sessions: SessionStore::new(),
            tls_active: false,
        };
        (dir, ui)
    }

    fn request(method: &str, target: &str, headers: &[(&str, &str)], body: &str) -> Request {
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path.to_string(), parse_form(query)),
            None => (target.to_string(), HashMap::new()),
        };
        Request {
            method: method.to_string(),
            path,
            query,
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
                .collect(),
            body: body.to_string(),
        }
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    fn session_token_from(response_text: &str) -> Option<String> {
        let marker = format!("{SESSION_COOKIE}=");
        let start = response_text.find(&marker)? + marker.len();
        let rest = &response_text[start..];
        let end = rest.find(';')?;
        let token = &rest[..end];
        if token.is_empty() {
            None
        } else {
            Some(token.to_string())
        }
    }

    #[tokio::test]
    async fn login_flow() {
        let (_dir, ui) = test_ui(Some("s3cret"));
        // Unauthenticated requests redirect to the login page.
        let page = text(&ui.handle(&request("GET", "/", &[], "")).await);
        assert!(page.contains("303"), "{page}");
        assert!(page.contains("Location: /login"), "{page}");
        // The login page itself is reachable.
        let page = text(&ui.handle(&request("GET", "/login", &[], "")).await);
        assert!(page.contains("200 OK"), "{page}");
        assert!(page.contains("Login to"), "{page}");
        // A wrong password bounces back with an error, no cookie.
        let page = text(
            &ui.handle(&request(
                "POST",
                "/login",
                &[],
                "username=admin&password=wrong",
            ))
            .await,
        );
        assert!(page.contains("Location: /login?err="), "{page}");
        assert!(session_token_from(&page).is_none(), "{page}");
        // The right password issues a session cookie.
        let page = text(
            &ui.handle(&request(
                "POST",
                "/login",
                &[],
                "username=admin&password=s3cret",
            ))
            .await,
        );
        assert!(page.contains("Location: /\r\n"), "{page}");
        let token = session_token_from(&page).expect("session cookie issued");
        let cookie = format!("{SESSION_COOKIE}={token}");
        // The cookie opens the pages.
        let page = text(
            &ui.handle(&request("GET", "/", &[("Cookie", &cookie)], ""))
                .await,
        );
        assert!(page.contains("200 OK"), "{page}");
        assert!(page.contains("Device Information"), "{page}");
        // Logout kills the session server-side.
        let page = text(
            &ui.handle(&request("POST", "/logout", &[("Cookie", &cookie)], ""))
                .await,
        );
        assert!(page.contains("Location: /login"), "{page}");
        let page = text(
            &ui.handle(&request("GET", "/", &[("Cookie", &cookie)], ""))
                .await,
        );
        assert!(page.contains("Location: /login"), "{page}");
    }

    #[tokio::test]
    async fn no_password_mode_skips_the_wall() {
        let (_dir, ui) = test_ui(None);
        let page = text(&ui.handle(&request("GET", "/", &[], "")).await);
        assert!(page.contains("200 OK"), "{page}");
        assert!(page.contains("Device Information"), "{page}");
        // /login just bounces home when there is no wall.
        let page = text(&ui.handle(&request("GET", "/login", &[], "")).await);
        assert!(page.contains("Location: /\r\n"), "{page}");
        // The old checker alias redirects to the new location.
        let page = text(&ui.handle(&request("GET", "/checks", &[], "")).await);
        assert!(page.contains("Location: /checker"), "{page}");
    }

    #[test]
    fn home_page_renders_identity_and_service_pills() {
        let view = HomeView {
            hostname: "edge<1>".to_string(),
            os_line: "Ubuntu 26.04 LTS, kernel 7.0.0".to_string(),
            agent_version: "0.1.0".to_string(),
            protocol_version: "6.5.1".to_string(),
            device_id: Some("abc123".to_string()),
            registered: true,
            broker: Some("manage:3443".to_string()),
            applied_version: Some(7),
            services: vec![
                ("Device management".to_string(), "active".to_string()),
                ("Data plane (VPP)".to_string(), "inactive".to_string()),
            ],
            upgrade: Some((
                "rolled-back".to_string(),
                "new agent did not reconnect; restored 0.1.0".to_string(),
            )),
        };
        let page = render_home(&view, &HashMap::new(), Some("admin"));
        assert!(page.contains("Device Information"));
        assert!(page.contains("edge&lt;1&gt;"));
        assert!(page.contains("<code>abc123</code>"));
        assert!(page.contains("version 7"));
        assert!(page.contains(">running</span>"));
        assert!(page.contains(">stopped</span>"));
        assert!(page.contains("Software upgrade"));
        assert!(page.contains("rolled-back"));
        assert!(page.contains("Logout"));
        // Sidebar order: Home before System Checker before Advanced.
        let home = page.find(">Home<").unwrap();
        let checker = page.find(">System Checker<").unwrap();
        let advanced = page.find(">Advanced<").unwrap();
        assert!(home < checker && checker < advanced);
    }

    #[test]
    fn checks_page_renders_pills_and_banner() {
        let bare = |name: &str, level: sysinfo::Level, detail: &str| sysinfo::Check {
            name: name.to_string(),
            level,
            detail: detail.to_string(),
            fix: None,
            fix_note: None,
        };
        let checks = vec![
            bare("CPU cores", sysinfo::Level::Pass, "4 core(s)"),
            bare("Hugepages", sysinfo::Level::Warn, "0 pages"),
            bare("Disk", sysinfo::Level::Fail, "8 GB"),
        ];
        let page = render_checks(&checks, &HashMap::new(), None);
        assert!(page.contains(">Passed</span>"));
        assert!(page.contains(">Warning</span>"));
        assert!(page.contains(">Failed</span>"));
        assert!(page.contains("failed system checks"));
        assert!(page.contains("Run System Checker"));
        // No line here offers a fix, so no Fix button appears.
        assert!(!page.contains("/checker/fix"));
    }

    #[test]
    fn checks_page_renders_fix_button_and_withheld_note() {
        let checks = vec![
            sysinfo::Check {
                name: "Hugepages".to_string(),
                level: sysinfo::Level::Warn,
                detail: "vm.nr_hugepages = 0".to_string(),
                fix: Some(sysinfo::Fix::Hugepages { target: 1024 }),
                fix_note: None,
            },
            sysinfo::Check {
                name: "Service frr".to_string(),
                level: sysinfo::Level::Warn,
                detail: "systemctl reports activating".to_string(),
                fix: None,
                fix_note: Some("no start is offered while the unit is activating".to_string()),
            },
        ];
        let page = render_checks(&checks, &HashMap::new(), None);
        assert!(page.contains("href=\"/checker/fix?check=Hugepages\">Fix</a>"));
        assert!(page.contains("no start is offered while the unit is activating"));
    }

    #[test]
    fn fix_confirm_page_describes_the_fix() {
        let check = sysinfo::Check {
            name: "Service frr".to_string(),
            level: sysinfo::Level::Warn,
            detail: "systemctl reports inactive".to_string(),
            fix: Some(sysinfo::Fix::StartService {
                unit: "frr".to_string(),
            }),
            fix_note: None,
        };
        let page = render_fix_confirm(&check, None);
        assert!(page.contains("Fix: Service frr"));
        assert!(page.contains("systemctl start frr"));
        assert!(page.contains("action=\"/checker/fix\""));
        assert!(page.contains("name=\"check\" value=\"Service frr\""));
        assert!(page.contains("Apply fix"));
    }

    #[tokio::test]
    async fn fix_routes_reject_unknown_and_unfixable_checks() {
        let (_dir, ui) = test_ui(None);
        // The confirmation page for a nonexistent check bounces
        // back to the checker with an error.
        let page = text(
            &ui.handle(&request("GET", "/checker/fix?check=Bogus", &[], ""))
                .await,
        );
        assert!(page.contains("Location: /checker?err="), "{page}");
        // A check that never offers a fix (CPU cores is
        // hardware) is refused the same way, before anything
        // runs — root or not, the outcome is an error flash.
        let page = text(
            &ui.handle(&request("POST", "/checker/fix", &[], "check=CPU+cores"))
                .await,
        );
        assert!(page.contains("Location: /checker?err="), "{page}");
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
        let page = render_settings(&view, &HashMap::new(), None);
        assert!(page.contains("Not registered yet"));
        assert!(page.contains("edge&lt;1&gt;"));
        assert!(!page.contains("edge<1>"));
        assert!(page.contains("action=\"/settings/register\""));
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
            dev_id: Some("pci:0000:00:03.00".to_string()),
        }];
        let page = render_interfaces(
            &interfaces,
            &sysinfo::InterfaceEdits::new(),
            false,
            &HashMap::new(),
            None,
        );
        assert!(page.contains("eth0"));
        assert!(page.contains("10.0.0.2/24"));
        assert!(page.contains("read-only"));
    }

    #[test]
    fn troubleshoot_page_escapes_log_and_offers_download() {
        let view = TroubleshootView {
            unit: "reflexion-agent".to_string(),
            lines: 100,
            filter: String::new(),
            log_text: "Jun 21 fwagent: <script>alert(1)</script>".to_string(),
            is_error: false,
        };
        let page = render_troubleshoot(&view, &HashMap::new(), None);
        assert!(page.contains("&lt;script&gt;"));
        assert!(!page.contains("<script>alert"));
        assert!(page.contains("/troubleshoot/download"));
        assert!(page.contains("Fetch Logs"));
    }

    #[test]
    fn advanced_page_renders_services_and_danger_zone() {
        let view = AdvancedView {
            services: vec![
                (
                    "reflexion-agent".to_string(),
                    "Device management".to_string(),
                    "active".to_string(),
                ),
                (
                    "vpp".to_string(),
                    "Data plane (VPP)".to_string(),
                    "not installed".to_string(),
                ),
            ],
            registered: true,
        };
        let page = render_advanced(&view, &HashMap::new(), None);
        assert!(page.contains("System Services"));
        assert!(page.contains("action=\"/advanced/restart\""));
        assert!(page.contains(">running</span>"));
        assert!(page.contains(">not installed</span>"));
        assert!(page.contains("Clear Device Configuration"));
        assert!(page.contains("Reset Device"));
        assert!(page.contains("delete it in the management frontend first"));
    }

    #[test]
    fn tar_roundtrip_and_archive_redaction() {
        let entries = archive_entries(
            &[("reflexion-agent", "log line\n".to_string())],
            "checker text",
            "interfaces text",
            "versions text",
        );
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "journal/reflexion-agent.log",
                "system-checker.txt",
                "interfaces.txt",
                "versions.txt",
            ]
        );
        // The redaction rule: nothing named like a secret source
        // is ever a member.
        for name in &names {
            for banned in ["identity", "password", "token"] {
                assert!(!name.contains(banned), "{name}");
            }
        }
        // The tar walks back to exactly the input members.
        let tar = build_tar(&entries, 1_700_000_000);
        let mut found: Vec<(String, Vec<u8>)> = Vec::new();
        let mut offset = 0;
        while offset + 512 <= tar.len() {
            let header = &tar[offset..offset + 512];
            if header.iter().all(|byte| *byte == 0) {
                break;
            }
            let name = String::from_utf8_lossy(&header[..100])
                .trim_end_matches('\0')
                .to_string();
            let size_text = String::from_utf8_lossy(&header[124..136])
                .trim_matches(['\0', ' '])
                .to_string();
            let size = usize::from_str_radix(&size_text, 8).unwrap();
            found.push((name, tar[offset + 512..offset + 512 + size].to_vec()));
            offset += 512 + size.div_ceil(512) * 512;
        }
        assert_eq!(found, entries);
        // gzip round-trips to the same tar bytes.
        let gz = gzip(&tar);
        assert_eq!(&gz[..2], &[0x1f, 0x8b]);
        let mut decoder = flate2::read::GzDecoder::new(&gz[..]);
        let mut roundtrip = Vec::new();
        use std::io::Read;
        decoder.read_to_end(&mut roundtrip).unwrap();
        assert_eq!(roundtrip, tar);
    }

    #[test]
    fn clear_and_reset_effects() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        for name in [
            "identity.json",
            "current.json",
            "previous.json",
            "staging.json",
            "applied.json",
            "ui-interfaces.json",
        ] {
            std::fs::write(state.join(name), "{}").unwrap();
        }
        // Clear removes the applied state, keeps the identity
        // and unrelated files.
        let removed = clear_applied_state(state).unwrap();
        assert!(removed.contains(&"current.json".to_string()));
        assert!(removed.contains(&"applied.json".to_string()));
        assert!(!state.join("current.json").exists());
        assert!(!state.join("applied.json").exists());
        assert!(state.join("identity.json").exists());
        assert!(state.join("ui-interfaces.json").exists());
        // Clearing again is a no-op success.
        assert!(clear_applied_state(state).unwrap().is_empty());
        // Reset removes the identity too.
        std::fs::write(state.join("current.json"), "{}").unwrap();
        let removed = reset_device(state).unwrap();
        assert!(removed.contains(&"identity.json".to_string()));
        assert!(!state.join("identity.json").exists());
        assert!(!state.join("current.json").exists());
    }

    #[test]
    fn restart_refuses_unlisted_units() {
        assert!(restart_service("sshd").unwrap_err().contains("unknown"));
        assert!(restart_service("reflexion-agent-ui; reboot").is_err());
        assert!(restart_service("").is_err());
    }
}
