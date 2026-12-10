// SPDX-License-Identifier: AGPL-3.0-or-later
//! The applications subsystem (AG-06): the add-on
//! lifecycle the original agent runs *beside* its router
//! configuration, through its own request handler
//! (`fwapplications_api.py`) with its own configuration
//! store. This module is that subsystem's reflexion form.
//! Application requests are job-driven lifecycle
//! operations; they are not configuration, so they never
//! enter an EdgePlan — the channel partitions them out of
//! sync sets and hands them here (see `crate::client`),
//! and the sync engine remains the only applier of
//! *configuration*. The one place the two meet is the
//! local configure store (AG-05): the VPP-side devices
//! the bundled applications need (remotevpn's mirrored
//! tap, monitorntop's SPAN taps) are local-interface /
//! local-span requests in that store, converged by the
//! sync engine like any `configure` command's.
//!
//! The wire (traced in the fork, backend and agent sides):
//!
//! - `add-app-install` / `remove-app-install` /
//!   `add-app-config` / `remove-app-config` /
//!   `exec-app-action`, entity `agent`, routed by the
//!   original's dispatcher to its applications API.
//!   (`add-application` is *not* one of these: it is the
//!   router API's traffic-identification request —
//!   ED-11.) An install operation produces two tasks
//!   (install, then config), which the backend wraps into
//!   one `aggregated` channel message; config and
//!   uninstall produce one task each.
//! - Install params: `{name, identifier,
//!   applicationParams}`. For `com.flexiwan.remotevpn`
//!   the config `applicationParams` are the backend's
//!   per-device set: `caCrt`, `serverKey`, `serverCrt`,
//!   `tlsKey`, `dhKey`, `vpnNetwork` (the per-device VPN
//!   subnet), `port`, `connections`,
//!   `routeAllTrafficOverVpn`, `dnsIps`, `dnsDomains`,
//!   `vpnTmpTokenTime`, `vpnPortalServer` (the VPN portal
//!   URLs the auth hook may call). For
//!   `com.flexiwan.monitorntop` they are the app's own:
//!   `interfaces` (`{ifName, ifType, devId}` entries),
//!   `serverPort`, `affinity`, `adminPassword`.
//! - Replies are the channel's usual `ok` 1/0; the
//!   statistics poll carries an `application_stats`
//!   entry per installed application (`{running,
//!   statistics}`), as the original's does.
//!
//! The hybrid shape (maintainer decision, 2026-12-09 —
//! the original's Python plug-ins cannot run under a
//! Rust agent, their install scripts use the removed
//! `apt-key`, one of remotevpn's package repositories
//! is flexiWAN's own dead domain, and no living add-on
//! store exists; only the two bundled applications are
//! obtainable at all):
//!
//! - **Host-resident**: `com.flexiwan.monitorntop`. The
//!   ntop package set (`pfring-dkms`, `nprobe`,
//!   `ntopng`, `n2disk`, `cento`) is provisioned and
//!   maintained on the host by the Edge Ansible
//!   (`edge_ntop` role, keyring-signed repository); the
//!   agent manages the lifecycle — ntopng.conf
//!   provisioning, SPAN tap wiring, the `ntopng`
//!   service — and answers install with an explicit
//!   error when the packages are absent. The agent
//!   never apt-installs at runtime.
//! - **Container**: `com.flexiwan.remotevpn` and any
//!   other identifier. The runtime is Docker, driven
//!   through the `docker` CLI (as the agent drives
//!   `systemctl` / `ip` elsewhere); the Edge Ansible
//!   installs `docker.io` (`edge_docker`). The agent
//!   pulls the image, generates the application's
//!   configuration into its state-dir directory, and
//!   manages the container's lifecycle. A missing
//!   runtime is an explicit error, never a silent skip.
//!
//! Conscious deviations from the original, beyond the
//! hybrid shape itself, are recorded at their code
//! sites and in the internal design document (§4):
//! the auth hook is a shell port of the original's
//! Python `auth.py`; the client-connect route push is a
//! snapshot rendered at configure/start time rather
//! than a live query per connection, and carries no
//! OSPF/BGP-*learned* routes; PF_RING is a host concern
//! (the lifecycle uses it when the module is loaded and
//! notes the libpcap fallback when it is not — the app
//! never fails over it); uninstalling the host
//! application removes the agent's own state but leaves
//! the host packages to Ansible.

use crate::applier::Applier;
use crate::realtarget::{CmdOutput, CommandRunner, SystemRunner};
use crate::sync::SyncEngine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The remote-access VPN application (container type).
pub const REMOTEVPN_ID: &str = "com.flexiwan.remotevpn";
/// The ntopng traffic-monitor application (host type).
pub const MONITORNTOP_ID: &str = "com.flexiwan.monitorntop";

/// The state-dir file holding the installed-application
/// registry.
pub const APPLICATIONS_FILE: &str = "applications.json";
/// The state-dir directory holding per-application
/// runtime directories (generated configuration).
pub const APPLICATIONS_DIR: &str = "applications";

/// The verbs this subsystem answers. The channel
/// partitions them out of configuration request sets.
pub const APP_VERBS: [&str; 5] = [
    "add-app-install",
    "add-app-config",
    "remove-app-install",
    "remove-app-config",
    "exec-app-action",
];

/// Whether a request verb belongs to this subsystem.
pub fn is_app_verb(verb: &str) -> bool {
    APP_VERBS.contains(&verb)
}

/// The default container image for the remotevpn
/// application: the widely used community OpenVPN
/// image. The image contract is a POSIX shell, `curl`
/// or `wget`, `tc` (iproute2) and the `openvpn` binary;
/// operators override it per install
/// (`applicationParams.image`) or per host (the
/// `REFLEXION_REMOTEVPN_IMAGE` environment variable,
/// which the Edge Ansible renders from
/// `edge_remotevpn_image`). No Docker daemon exists in
/// the development environment, so the default is
/// unverified there — see the design document.
pub const DEFAULT_REMOTEVPN_IMAGE: &str = "kylemanna/openvpn";

/// How an application executes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppKind {
    /// A host-provisioned package set whose service the
    /// agent manages (monitorntop).
    Host,
    /// A Docker container the agent manages (remotevpn
    /// and general add-ons).
    Container,
}

/// The execution kind of an application identifier:
/// monitorntop is the one host-resident application;
/// everything else is a container.
pub fn kind_of(identifier: &str) -> AppKind {
    if identifier == MONITORNTOP_ID {
        AppKind::Host
    } else {
        AppKind::Container
    }
}

/// One installed application, as persisted in the
/// registry. Running state is *not* stored — it is
/// probed from the runtime (systemd / Docker) whenever
/// it is reported, so the registry cannot go stale
/// against the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledApp {
    /// The application identifier
    /// (`com.flexiwan.remotevpn`, …).
    pub identifier: String,
    /// The display name the install request carried.
    pub name: String,
    /// The execution kind.
    pub kind: AppKind,
    /// The container image (container kind only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The `applicationParams` of the install request.
    pub install_params: Value,
    /// The `applicationParams` of the latest config
    /// request; `None` until one arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_params: Option<Value>,
    /// Set by an explicit stop (CLI `stop`, the stop
    /// half of a config removal): the application stays
    /// down across router restarts until started again.
    /// Router start/stop hooks and configure do not set
    /// it — configure clears it.
    #[serde(default)]
    pub stopped: bool,
    /// The SPAN source dev_ids this application wired
    /// into the local configure store (monitorntop), so
    /// a stop removes exactly its own wiring.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub span_sources: Vec<String>,
}

impl InstalledApp {
    /// The per-application directory name: the
    /// original's module-name transform (dots become
    /// underscores).
    pub fn slug(&self) -> String {
        slug_of(&self.identifier)
    }

    /// The Docker container name (container kind).
    pub fn container_name(&self) -> String {
        format!("reflexion-{}", self.slug())
    }

    /// Whether a configuration has been applied.
    pub fn configured(&self) -> bool {
        self.config_params.is_some()
    }
}

/// The per-application directory name for an identifier.
pub fn slug_of(identifier: &str) -> String {
    identifier.replace('.', "_")
}

// ----------------------------------------------------------------
// The REST seam (monitorntop's local API).
// ----------------------------------------------------------------

/// The slice of HTTP the monitorntop lifecycle needs:
/// JSON requests against the ntopng REST API on
/// localhost. Seamed so tests can script the answers.
pub trait RestClient: Send + Sync {
    /// GETs `url` (with an optional query object) and
    /// returns the response's `rsp` member — ntopng
    /// wraps payloads in `{rsp: …, rc_str: …}`, and the
    /// original's client unwraps exactly that.
    fn get_rsp(&self, url: &str, query: &Value) -> Result<Value, String>;
    /// POSTs `body` as JSON to `url`; success is the
    /// response arriving as JSON with an `rsp` member.
    fn post_json(&self, url: &str, body: &Value) -> Result<Value, String>;
}

/// The production [`RestClient`]: a minimal HTTP/1.0
/// client over a TCP stream, bounded by short timeouts
/// (the channel handler is synchronous). Only
/// `http://host:port/path` URLs are supported — the
/// only ones this subsystem uses.
pub struct HttpRest;

impl HttpRest {
    fn request(&self, method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
        use std::io::Read;
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| format!("unsupported REST URL {url}"))?;
        let (authority, path) = match rest.split_once('/') {
            Some((authority, path)) => (authority, format!("/{path}")),
            None => (rest, "/".to_string()),
        };
        let mut stream = std::net::TcpStream::connect(authority)
            .map_err(|err| format!("cannot connect to {authority}: {err}"))?;
        let timeout = Some(std::time::Duration::from_secs(3));
        let _ = stream.set_read_timeout(timeout);
        let _ = stream.set_write_timeout(timeout);
        let body_text = body.map(|value| value.to_string());
        let mut request = format!("{method} {path} HTTP/1.0\r\nHost: {authority}\r\n");
        if let Some(text) = &body_text {
            request.push_str("Content-Type: application/json\r\n");
            request.push_str(&format!("Content-Length: {}\r\n", text.len()));
        }
        request.push_str("Connection: close\r\n\r\n");
        if let Some(text) = &body_text {
            request.push_str(text);
        }
        stream
            .write_all(request.as_bytes())
            .map_err(|err| format!("cannot write to {authority}: {err}"))?;
        let mut raw = String::new();
        stream
            .read_to_string(&mut raw)
            .map_err(|err| format!("cannot read from {authority}: {err}"))?;
        let text = raw
            .split_once("\r\n\r\n")
            .map(|(_, body)| body)
            .unwrap_or(&raw);
        // ntopng sometimes prefixes the JSON with text;
        // the original's client parses the last line.
        let line = text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or(text);
        let parsed: Value = serde_json::from_str(line)
            .map_err(|err| format!("malformed REST reply from {url}: {err}"))?;
        if method == "GET" {
            Ok(parsed.get("rsp").cloned().unwrap_or(Value::Null))
        } else {
            Ok(parsed)
        }
    }
}

impl RestClient for HttpRest {
    fn get_rsp(&self, url: &str, query: &Value) -> Result<Value, String> {
        let mut full = url.to_string();
        if let Some(map) = query.as_object() {
            if !map.is_empty() {
                let pairs: Vec<String> = map
                    .iter()
                    .map(|(key, value)| {
                        let raw = match value {
                            Value::String(text) => text.clone(),
                            other => other.to_string(),
                        };
                        format!("{}={}", url_encode(key), url_encode(&raw))
                    })
                    .collect();
                full = format!("{full}?{}", pairs.join("&"));
            }
        }
        self.request("GET", &full, None)
    }

    fn post_json(&self, url: &str, body: &Value) -> Result<Value, String> {
        self.request("POST", url, Some(body))
    }
}

/// Percent-encodes the characters a query value can
/// meet in this subsystem (interface names, hosts).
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

// ----------------------------------------------------------------
// The manager.
// ----------------------------------------------------------------

/// The applications subsystem over one state
/// directory. Lifecycle operations drive external
/// commands through the same `CommandRunner` seam the
/// real plan target uses, so tests script `docker` /
/// `systemctl` / `dpkg` fakes on the seam (the
/// established pattern).
pub struct Applications {
    state_dir: PathBuf,
    runner: Mutex<Box<dyn CommandRunner>>,
    rest: Box<dyn RestClient>,
    /// The device-info document the remotevpn auth
    /// hook posts to the VPN portal with each login
    /// (the original reads its `fwagent_info.txt`; the
    /// daemon supplies the reflexion equivalent).
    device_info: Value,
    /// Where the host ntop package set keeps its
    /// configuration (`/etc/ntopng` in production).
    ntopng_dir: PathBuf,
    /// The remotevpn image used when an install does
    /// not name one.
    remotevpn_image: String,
    /// Trials for the ntopng password dance (the
    /// original retries for 30 s).
    password_trials: u32,
    /// `/proc/modules`, for the PF_RING presence note.
    modules_path: PathBuf,
}

impl Applications {
    /// The production manager over `state_dir`.
    pub fn new(state_dir: impl AsRef<Path>) -> Self {
        let remotevpn_image = std::env::var("REFLEXION_REMOTEVPN_IMAGE")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_REMOTEVPN_IMAGE.to_string());
        Applications {
            state_dir: state_dir.as_ref().to_path_buf(),
            runner: Mutex::new(Box::new(SystemRunner)),
            rest: Box::new(HttpRest),
            device_info: json!({}),
            ntopng_dir: PathBuf::from("/etc/ntopng"),
            remotevpn_image,
            password_trials: 30,
            modules_path: PathBuf::from("/proc/modules"),
        }
    }

    /// Supplies the device-info document (the daemon's
    /// registration facts) the auth hook posts.
    pub fn with_device_info(mut self, device_info: Value) -> Self {
        self.device_info = device_info;
        self
    }

    /// A manager with scripted seams (tests): the
    /// command runner and the REST client are fakes,
    /// and the host paths point into a fixture tree.
    #[cfg(test)]
    pub(crate) fn with_parts(
        state_dir: &Path,
        runner: Box<dyn CommandRunner>,
        rest: Box<dyn RestClient>,
        ntopng_dir: &Path,
        modules_path: &Path,
    ) -> Self {
        Applications {
            state_dir: state_dir.to_path_buf(),
            runner: Mutex::new(runner),
            rest,
            device_info: json!({ "machineId": "test-machine" }),
            ntopng_dir: ntopng_dir.to_path_buf(),
            remotevpn_image: DEFAULT_REMOTEVPN_IMAGE.to_string(),
            password_trials: 2,
            modules_path: modules_path.to_path_buf(),
        }
    }

    /// The state directory this manager owns.
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// The per-application runtime directory.
    pub fn app_dir(&self, identifier: &str) -> PathBuf {
        self.state_dir
            .join(APPLICATIONS_DIR)
            .join(slug_of(identifier))
    }

    // -- registry -------------------------------------------------

    /// The installed applications, in install order.
    pub fn installed(&self) -> Result<Vec<InstalledApp>, String> {
        let path = self.state_dir.join(APPLICATIONS_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
        };
        let value: Value = serde_json::from_str(&text)
            .map_err(|err| format!("cannot parse {}: {err}", path.display()))?;
        let apps = value
            .get("applications")
            .cloned()
            .unwrap_or_else(|| json!([]));
        serde_json::from_value(apps)
            .map_err(|err| format!("cannot parse {}: {err}", path.display()))
    }

    fn save_registry(&self, apps: &[InstalledApp]) -> Result<(), String> {
        fs::create_dir_all(&self.state_dir)
            .map_err(|err| format!("cannot create {}: {err}", self.state_dir.display()))?;
        let value = json!({ "applications": apps });
        let text = serde_json::to_string_pretty(&value)
            .map_err(|err| format!("cannot serialize the applications registry: {err}"))?;
        let staging = self.state_dir.join("applications-staging.json");
        let target = self.state_dir.join(APPLICATIONS_FILE);
        let write = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&staging)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&staging, &target)
        })();
        write.map_err(|err| format!("cannot persist {}: {err}", target.display()))
    }

    fn find(&self, identifier: &str) -> Result<Option<InstalledApp>, String> {
        Ok(self
            .installed()?
            .into_iter()
            .find(|app| app.identifier == identifier))
    }

    fn upsert(&self, app: InstalledApp) -> Result<(), String> {
        let mut apps = self.installed()?;
        match apps
            .iter_mut()
            .find(|existing| existing.identifier == app.identifier)
        {
            Some(slot) => *slot = app,
            None => apps.push(app),
        }
        self.save_registry(&apps)
    }

    fn drop(&self, identifier: &str) -> Result<(), String> {
        let mut apps = self.installed()?;
        apps.retain(|app| app.identifier != identifier);
        self.save_registry(&apps)
    }

    // -- command plumbing ------------------------------------------

    /// Runs one external command; an `Err` is a spawn
    /// failure, a non-zero exit is in the output.
    fn run(&self, argv: &[&str]) -> Result<CmdOutput, String> {
        self.runner
            .lock()
            .expect("applications runner mutex")
            .run(argv, None)
    }

    /// Runs one external command that must succeed; the
    /// error names the command and its stderr.
    fn run_ok(&self, argv: &[&str]) -> Result<CmdOutput, String> {
        let output = self.run(argv)?;
        if output.success {
            Ok(output)
        } else {
            let stderr = output.stderr.trim();
            Err(if stderr.is_empty() {
                format!("`{}` failed", argv.join(" "))
            } else {
                format!("`{}` failed: {stderr}", argv.join(" "))
            })
        }
    }

    /// Whether the router is marked running (the flag
    /// the backend's start/stop-router toggles and the
    /// original's `vpp_does_run` checks gate app starts
    /// on).
    fn router_running(&self, engine: Option<&SyncEngine>) -> bool {
        match engine {
            Some(engine) => engine.applier().router_running(),
            None => Applier::new(&self.state_dir)
                .map(|applier| applier.router_running())
                .unwrap_or(false),
        }
    }

    /// The applied (backend) request set, for the
    /// artifacts derived from it (the remotevpn route
    /// snapshot).
    fn applied_requests(&self, engine: Option<&SyncEngine>) -> Vec<Value> {
        let state = match engine {
            Some(engine) => engine.applier().applied_state(),
            None => Applier::new(&self.state_dir).and_then(|applier| applier.applied_state()),
        };
        state
            .ok()
            .flatten()
            .map(|state| state.requests)
            .unwrap_or_default()
    }

    // -- verb dispatch ----------------------------------------------

    /// Answers one application request (`{entity,
    /// message, params}`), returning the reply message
    /// on success. `engine` is the daemon's sync
    /// engine, when the caller has one: the VPP wiring
    /// of the bundled applications converges through
    /// it (via the local configure store).
    pub fn handle(&self, request: &Value, engine: Option<&SyncEngine>) -> Result<Value, String> {
        let verb = request
            .get("message")
            .and_then(Value::as_str)
            .ok_or_else(|| "application request without a message verb".to_string())?;
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match verb {
            "add-app-install" => self.install(&params).map(|_| json!({})),
            "add-app-config" => self.configure(&params, engine).map(|_| json!({})),
            "remove-app-install" => self.uninstall(&params, engine).map(|_| json!({})),
            "remove-app-config" => self.remove_config(&params, engine).map(|_| json!({})),
            "exec-app-action" => self.exec_action(&params),
            other => Err(format!("unsupported application verb: {other}")),
        }
    }

    /// `add-app-install`: records the application,
    /// after proving its runtime exists. Idempotent —
    /// the original's installers early-return when the
    /// application is already in place, and a sync set
    /// re-sends the install on every push.
    pub fn install(&self, params: &Value) -> Result<Vec<String>, String> {
        let identifier = required_str(params, "identifier", "add-app-install")?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(identifier)
            .to_string();
        let app_params = params
            .get("applicationParams")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if self.find(identifier)?.is_some() {
            return Ok(vec![format!(
                "application {identifier} is already installed; install skipped"
            )]);
        }
        let kind = kind_of(identifier);
        let mut notes = Vec::new();
        let image = match kind {
            AppKind::Host => {
                self.check_ntop_provisioned()?;
                None
            }
            AppKind::Container => {
                self.check_docker()?;
                let image = self.resolve_image(identifier, &app_params)?;
                self.ensure_image(&image)?;
                notes.push(format!("container image {image} present"));
                Some(image)
            }
        };
        self.upsert(InstalledApp {
            identifier: identifier.to_string(),
            name,
            kind,
            image,
            install_params: app_params,
            config_params: None,
            stopped: false,
            span_sources: Vec::new(),
        })?;
        Ok(notes)
    }

    /// `remove-app-install`: stops the application,
    /// removes its runtime artifacts and drops the
    /// registry entry. The host application's packages
    /// stay — they are the provisioning role's property
    /// (the original apt-removed them; see the module
    /// documentation).
    pub fn uninstall(
        &self,
        params: &Value,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let identifier = required_str(params, "identifier", "remove-app-install")?;
        let Some(app) = self.find(identifier)? else {
            return Err(format!("application {identifier} is not installed"));
        };
        let mut notes = self.stop_app(app.clone(), engine, false)?;
        match app.kind {
            AppKind::Container => {
                let name = app.container_name();
                // Removal tolerates an already-absent
                // container; the registry is the record
                // being removed either way.
                let _ = self.run(&["docker", "rm", "-f", &name]);
                let dir = self.app_dir(identifier);
                if dir.exists() {
                    fs::remove_dir_all(&dir)
                        .map_err(|err| format!("cannot remove {}: {err}", dir.display()))?;
                }
            }
            AppKind::Host => {
                notes.extend(self.ntop_remove_files()?);
            }
        }
        self.drop(identifier)?;
        notes.push(format!("application {identifier} uninstalled"));
        Ok(notes)
    }

    /// `remove-app-config`: the configuration is
    /// removed, the installation kept (the original
    /// maps the verb to the revert of `add-app-config`,
    /// whose only effect is the stored configuration).
    pub fn remove_config(
        &self,
        params: &Value,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let identifier = required_str(params, "identifier", "remove-app-config")?;
        let Some(mut app) = self.find(identifier)? else {
            return Err(format!("application {identifier} is not installed"));
        };
        let mut notes = self.stop_app(app.clone(), engine, true)?;
        match app.kind {
            AppKind::Container => {
                // The generated configuration is the
                // config; the directory itself (and the
                // install record) stays.
                let dir = self.app_dir(identifier);
                for file in [
                    "server.conf",
                    "ca.crt",
                    "server.crt",
                    "server.key",
                    "tc.key",
                    "dh.pem",
                    "client-routes.txt",
                ] {
                    let path = dir.join(file);
                    if path.exists() {
                        fs::remove_file(&path)
                            .map_err(|err| format!("cannot remove {}: {err}", path.display()))?;
                    }
                }
            }
            AppKind::Host => {
                notes.extend(self.ntop_remove_files()?);
            }
        }
        app.config_params = None;
        self.upsert(app)?;
        notes.push(format!("configuration of application {identifier} removed"));
        Ok(notes)
    }

    // -- runtime probes ----------------------------------------------

    /// Whether the application is running right now,
    /// probed from its runtime.
    pub fn is_running(&self, app: &InstalledApp) -> bool {
        match app.kind {
            AppKind::Container => {
                let name = app.container_name();
                self.run(&["docker", "inspect", "--format", "{{.State.Running}}", &name])
                    .is_ok_and(|output| output.success && output.stdout.trim() == "true")
            }
            AppKind::Host => self
                .run(&["systemctl", "is-active", "ntopng"])
                .is_ok_and(|output| output.success && output.stdout.trim() == "active"),
        }
    }

    fn check_docker(&self) -> Result<(), String> {
        self.run_ok(&["docker", "info", "--format", "{{.ServerVersion}}"])
            .map(|_| ())
            .map_err(|err| {
                format!(
                    "the Docker runtime is not available on this host ({err}); \
                     container applications are provisioned by the Edge Ansible \
                     (docker.io, the edge_docker option) — the agent does not \
                     install a runtime"
                )
            })
    }

    fn check_ntop_provisioned(&self) -> Result<(), String> {
        let packaged = self
            .run(&["dpkg", "-s", "ntopng"])
            .is_ok_and(|output| output.success);
        let conf = self.ntopng_dir.join("ntopng.conf");
        if packaged && conf.exists() {
            return Ok(());
        }
        Err(format!(
            "application {MONITORNTOP_ID} is not provisioned on this host: \
             the ntop package set (pfring-dkms, nprobe, ntopng, n2disk, cento) \
             and {} are maintained by the Edge Ansible (the edge_ntop option); \
             the agent does not install host packages",
            conf.display()
        ))
    }

    fn resolve_image(&self, identifier: &str, app_params: &Value) -> Result<String, String> {
        if let Some(image) = app_params.get("image").and_then(Value::as_str) {
            if !image.is_empty() {
                return Ok(image.to_string());
            }
        }
        if identifier == REMOTEVPN_ID {
            return Ok(self.remotevpn_image.clone());
        }
        Err(format!(
            "no container image is known for application {identifier}: the \
             install parameters must carry applicationParams.image"
        ))
    }

    fn ensure_image(&self, image: &str) -> Result<(), String> {
        let present = self
            .run(&["docker", "image", "inspect", image])
            .is_ok_and(|output| output.success);
        if !present {
            self.run_ok(&["docker", "pull", image])?;
        }
        Ok(())
    }
}

/// A required string field of a request's params.
fn required_str<'a>(params: &'a Value, field: &str, verb: &str) -> Result<&'a str, String> {
    params
        .get(field)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{verb} without a {field}"))
}

// ----------------------------------------------------------------
// Configure dispatch and the container lifecycle.
// ----------------------------------------------------------------

impl Applications {
    /// `add-app-config`: applies the application's
    /// configuration and (re)starts it when the router
    /// is running — the original's installers do
    /// exactly this (`configure` ends in
    /// `start(restart=True)`, which itself no-ops while
    /// the router is down; the router-start hook picks
    /// the application up later).
    pub fn configure(
        &self,
        params: &Value,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let identifier = required_str(params, "identifier", "add-app-config")?;
        let Some(mut app) = self.find(identifier)? else {
            return Err(format!("application {identifier} is not installed"));
        };
        let app_params = params
            .get("applicationParams")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let mut notes = match (app.kind, identifier) {
            (AppKind::Host, _) => self.ntop_configure(&mut app, &app_params, engine)?,
            (AppKind::Container, REMOTEVPN_ID) => {
                self.remotevpn_configure(&app, &app_params, engine)?
            }
            (AppKind::Container, _) => {
                // A general container add-on has no
                // configuration channel beyond its
                // environment; the parameters are
                // recorded and reach the container at
                // its next (re)start.
                vec![format!(
                    "configuration of application {identifier} recorded; it reaches \
                     the container as REFLEXION_APP_CONFIG at its next start"
                )]
            }
        };
        app.config_params = Some(app_params);
        app.stopped = false;
        self.upsert(app.clone())?;
        if self.router_running(engine) {
            notes.extend(self.start_app(app, engine, true)?);
        } else {
            notes.push(format!(
                "application {identifier} configured; it starts with the router"
            ));
        }
        Ok(notes)
    }

    /// Starts one installed application by identifier
    /// (the CLI `start -a` granularity is all
    /// applications; this is the per-app core).
    pub fn start(
        &self,
        identifier: &str,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let Some(app) = self.find(identifier)? else {
            return Err(format!("application {identifier} is not installed"));
        };
        self.start_app(app, engine, false)
    }

    /// Stops one installed application by identifier,
    /// recording the explicit stop.
    pub fn stop(
        &self,
        identifier: &str,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let Some(app) = self.find(identifier)? else {
            return Err(format!("application {identifier} is not installed"));
        };
        self.stop_app(app, engine, true)
    }

    /// Starts every installed application that has a
    /// configuration and no explicit stop (`fwagent
    /// start -a`, and the daemon's reconcile on
    /// channel entry). Per-application failures are
    /// collected, not fatal — the original's hook
    /// dispatcher swallows them per application too.
    pub fn start_all(&self, engine: Option<&SyncEngine>) -> Vec<String> {
        let mut lines = Vec::new();
        let apps = match self.installed() {
            Ok(apps) => apps,
            Err(err) => return vec![format!("applications: {err}")],
        };
        if apps.is_empty() {
            lines.push("applications: none installed".to_string());
        }
        for app in apps {
            if app.stopped || !app.configured() {
                continue;
            }
            match self.start_app(app.clone(), engine, false) {
                Ok(notes) => lines.extend(notes),
                Err(err) => lines.push(format!("application {}: {err}", app.identifier)),
            }
        }
        lines
    }

    /// Stops every installed application (`fwagent
    /// stop`'s applications half). Explicit: the stop
    /// is recorded per application.
    pub fn stop_all(&self, engine: Option<&SyncEngine>) -> Vec<String> {
        let mut lines = Vec::new();
        let apps = match self.installed() {
            Ok(apps) => apps,
            Err(err) => return vec![format!("applications: {err}")],
        };
        if apps.is_empty() {
            lines.push("applications: none installed".to_string());
        }
        for app in apps {
            match self.stop_app(app.clone(), engine, true) {
                Ok(notes) => lines.extend(notes),
                Err(err) => lines.push(format!("application {}: {err}", app.identifier)),
            }
        }
        lines
    }

    /// The router-start hook: starts the applications
    /// the router's start implies (both bundled
    /// applications implement `on_router_is_started`).
    /// Best-effort per application.
    pub fn on_router_started(&self, engine: Option<&SyncEngine>) -> Vec<String> {
        self.start_all(engine)
    }

    /// The router-stop hook: stops the applications
    /// without recording an explicit stop, so a later
    /// router start revives them (the original's
    /// `on_router_is_stopped`).
    pub fn on_router_stopped(&self, engine: Option<&SyncEngine>) -> Vec<String> {
        let mut lines = Vec::new();
        if let Ok(apps) = self.installed() {
            for app in apps {
                if let Err(err) = self.stop_app(app.clone(), engine, false) {
                    lines.push(format!("application {}: {err}", app.identifier));
                }
            }
        }
        lines
    }

    /// Uninstalls everything and removes the
    /// subsystem's state (the full `reset`): the
    /// original's reset calls its applications API's
    /// `reset` (uninstall all + clean the store).
    /// Best-effort per application; returns report
    /// lines.
    pub fn uninstall_all(&self, engine: Option<&SyncEngine>) -> Vec<String> {
        let mut lines = Vec::new();
        if let Ok(apps) = self.installed() {
            for app in apps {
                let params = json!({ "identifier": app.identifier });
                match self.uninstall(&params, engine) {
                    Ok(notes) => lines.extend(notes),
                    Err(err) => lines.push(format!("application {}: {err}", app.identifier)),
                }
            }
        }
        let dir = self.state_dir.join(APPLICATIONS_DIR);
        if dir.exists() {
            if let Err(err) = fs::remove_dir_all(&dir) {
                lines.push(format!(
                    "applications: cannot remove {}: {err}",
                    dir.display()
                ));
            }
        }
        lines
    }

    // -- start / stop cores ------------------------------------------

    fn start_app(
        &self,
        mut app: InstalledApp,
        engine: Option<&SyncEngine>,
        restart: bool,
    ) -> Result<Vec<String>, String> {
        let notes = match app.kind {
            AppKind::Container => {
                if app.identifier == REMOTEVPN_ID && !app.configured() {
                    return Err(format!(
                        "application {} is installed but not configured",
                        app.identifier
                    ));
                }
                let mut notes = Vec::new();
                if app.identifier == REMOTEVPN_ID {
                    notes.extend(self.remotevpn_wire(&app, engine)?);
                    self.remotevpn_write_routes(&app, engine)?;
                }
                notes.extend(self.container_start(&app, restart)?);
                notes
            }
            AppKind::Host => self.ntop_start(&mut app, engine, restart)?,
        };
        app.stopped = false;
        self.upsert(app)?;
        Ok(notes)
    }

    fn stop_app(
        &self,
        mut app: InstalledApp,
        engine: Option<&SyncEngine>,
        mark: bool,
    ) -> Result<Vec<String>, String> {
        let notes = match app.kind {
            AppKind::Container => {
                let name = app.container_name();
                let mut notes = Vec::new();
                if self.is_running(&app) {
                    self.run_ok(&["docker", "stop", &name])?;
                    notes.push(format!("application {} stopped", app.identifier));
                }
                if app.identifier == REMOTEVPN_ID {
                    notes.extend(self.remotevpn_unwire(engine)?);
                }
                notes
            }
            AppKind::Host => self.ntop_stop(&mut app, engine)?,
        };
        if mark {
            app.stopped = true;
            self.upsert(app)?;
        }
        Ok(notes)
    }

    /// Starts (or restarts) the application's
    /// container, converging to running: a running
    /// container is left alone unless `restart` is
    /// set, a stopped one is started, an absent one is
    /// created.
    fn container_start(&self, app: &InstalledApp, restart: bool) -> Result<Vec<String>, String> {
        let name = app.container_name();
        let exists = self
            .run(&["docker", "inspect", &name])
            .is_ok_and(|output| output.success);
        if exists && self.is_running(app) {
            if restart {
                self.run_ok(&["docker", "restart", &name])?;
                return Ok(vec![format!(
                    "application {} restarted (container {name})",
                    app.identifier
                )]);
            }
            return Ok(vec![format!(
                "application {} is already running (container {name})",
                app.identifier
            )]);
        }
        if exists {
            self.run_ok(&["docker", "start", &name])?;
            return Ok(vec![format!(
                "application {} started (container {name})",
                app.identifier
            )]);
        }
        self.container_run(app)?;
        Ok(vec![format!(
            "application {} started (container {name} created)",
            app.identifier
        )])
    }

    /// Creates the application's container. The
    /// generated configuration directory is mounted at
    /// the path the application's configuration names:
    /// `/etc/openvpn/server` for remotevpn (its
    /// server.conf and hooks use the original's paths),
    /// `/reflexion-app` for general add-ons.
    fn container_run(&self, app: &InstalledApp) -> Result<(), String> {
        let name = app.container_name();
        let image = app
            .image
            .clone()
            .ok_or_else(|| format!("application {} has no container image", app.identifier))?;
        let dir = self.app_dir(&app.identifier);
        fs::create_dir_all(&dir)
            .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
        let mount = format!("{}:{}", dir.display(), container_mount(&app.identifier));
        let mut argv: Vec<String> = vec![
            "docker".into(),
            "run".into(),
            "-d".into(),
            "--name".into(),
            name,
            "--network".into(),
            "host".into(),
            "--volume".into(),
            mount,
        ];
        if app.identifier == REMOTEVPN_ID {
            argv.push("--cap-add".into());
            argv.push("NET_ADMIN".into());
            argv.push("--device".into());
            argv.push("/dev/net/tun".into());
            argv.push(image);
            argv.push("openvpn".into());
            argv.push("--config".into());
            argv.push("/etc/openvpn/server/server.conf".into());
        } else {
            argv.push("--env".into());
            argv.push(format!("REFLEXION_APP_ID={}", app.identifier));
            if let Some(config) = &app.config_params {
                argv.push("--env".into());
                argv.push(format!("REFLEXION_APP_CONFIG={config}"));
            }
            argv.push(image);
            if let Some(command) = app
                .config_params
                .as_ref()
                .or(Some(&app.install_params))
                .and_then(|params| params.get("command"))
                .and_then(Value::as_array)
            {
                for part in command {
                    if let Some(text) = part.as_str() {
                        argv.push(text.to_string());
                    }
                }
            }
        }
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        self.run_ok(&refs)?;
        Ok(())
    }
}

/// The in-container mount point of an application's
/// generated configuration directory.
fn container_mount(identifier: &str) -> &'static str {
    if identifier == REMOTEVPN_ID {
        "/etc/openvpn/server"
    } else {
        "/reflexion-app"
    }
}

// ----------------------------------------------------------------
// remotevpn (container type).
// ----------------------------------------------------------------

/// The dev_id of the VPP-side tap remotevpn mirrors
/// its tun into — the dev_id the original's up script
/// passed to `fwagent configure router interfaces
/// create`.
pub const REMOTEVPN_DEV_ID: &str = "app_com.flexiwan.remotevpn";
/// The host-side name of that tap.
pub const REMOTEVPN_HOST_IF: &str = "vpp_remotevpn";
/// The OpenVPN tun device name (the original's
/// `openvpn_interface_name`).
pub const REMOTEVPN_TUN: &str = "t_remotevpn";

impl Applications {
    /// `add-app-config` for remotevpn: validates the
    /// backend's parameter set and generates the
    /// OpenVPN server configuration (certificates,
    /// server.conf, hook scripts, the auth hook's
    /// device-info document, the route snapshot) into
    /// the application's directory — the directory the
    /// container mounts at `/etc/openvpn/server`, so
    /// the generated files carry the original's paths.
    fn remotevpn_configure(
        &self,
        app: &InstalledApp,
        app_params: &Value,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        for field in [
            "caCrt",
            "serverKey",
            "serverCrt",
            "tlsKey",
            "dhKey",
            "vpnNetwork",
        ] {
            let present = app_params
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty());
            if !present {
                return Err(format!(
                    "add-app-config for {REMOTEVPN_ID} is missing applicationParams.{field}"
                ));
            }
        }
        // Validate the network and the server.conf
        // before anything touches the disk.
        let conf = openvpn_server_conf(app_params)?;
        let dir = self.app_dir(&app.identifier);
        fs::create_dir_all(&dir)
            .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
        for (file, field, secret) in [
            ("ca.crt", "caCrt", false),
            ("server.crt", "serverCrt", false),
            ("server.key", "serverKey", true),
            ("tc.key", "tlsKey", true),
            ("dh.pem", "dhKey", false),
        ] {
            let text = app_params[field].as_str().unwrap_or_default();
            write_app_file(&dir, file, text, secret)?;
        }
        write_app_file(&dir, "server.conf", &conf, false)?;
        for (file, script) in [
            ("auth.sh", AUTH_HOOK),
            ("up.sh", UP_HOOK),
            ("down.sh", DOWN_HOOK),
            ("client-connect.sh", CLIENT_CONNECT_HOOK),
        ] {
            write_app_file(&dir, file, script, false)?;
            make_executable(&dir.join(file))?;
        }
        let info = serde_json::to_string(&self.device_info)
            .map_err(|err| format!("cannot serialize the device info: {err}"))?;
        write_app_file(&dir, "device-info.json", &info, false)?;
        self.remotevpn_write_routes(app, engine)?;
        Ok(vec![format!(
            "application {} configured (OpenVPN server configuration generated)",
            app.identifier
        )])
    }

    /// Renders the split-tunnel route snapshot the
    /// client-connect hook pushes: the applied
    /// configuration's LAN networks and its static
    /// routes marked for OSPF/BGP redistribution. The
    /// original's script queries the live routing
    /// table at every connection and also pushes
    /// OSPF/BGP-*learned* routes; the snapshot is
    /// rendered at configure/start time from what the
    /// agent itself applied, so learned routes are the
    /// recorded gap (see the design document).
    fn remotevpn_write_routes(
        &self,
        app: &InstalledApp,
        engine: Option<&SyncEngine>,
    ) -> Result<(), String> {
        let dir = self.app_dir(&app.identifier);
        if !dir.exists() {
            return Ok(());
        }
        let routes = client_routes(&self.applied_requests(engine));
        write_app_file(&dir, "client-routes.txt", &routes, false)
    }

    /// Creates (or refreshes) the VPP-side tap of the
    /// VPN: an `add-local-interface` in the local
    /// configure store with the server address of the
    /// VPN network, converged through the sync engine —
    /// the reflexion form of the original up script's
    /// `fwagent configure router interfaces create
    /// --dev_id app_com.flexiwan.remotevpn --no_vppsb`.
    /// The tc mirroring between the tap's host side
    /// and the OpenVPN tun is the container's up
    /// hook's job (it runs at the moment the tun
    /// exists). Kernel-family planes have no VPP to
    /// mirror into: the tun is a plain host interface
    /// there, noted in the plan output.
    fn remotevpn_wire(
        &self,
        app: &InstalledApp,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let Some(engine) = engine else {
            return Ok(Vec::new());
        };
        if !engine.dataplane().uses_vpp() {
            return Ok(vec![format!(
                "application {}: no VPP on the {} data plane; the VPN terminates \
                 on the host interface {REMOTEVPN_TUN}",
                app.identifier,
                engine.dataplane().as_str()
            )]);
        }
        let Some(config) = &app.config_params else {
            return Ok(Vec::new());
        };
        let network = config
            .get("vpnNetwork")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("application {} has no vpnNetwork", app.identifier))?;
        let server_addr = vpn_server_addr(network)?;
        let mut store = crate::localcfg::load(&self.state_dir)?;
        let key = format!("local-interface:{REMOTEVPN_DEV_ID}");
        let tap_id = match store
            .find(&key)
            .and_then(|existing| existing["params"]["tap_id"].as_u64())
        {
            Some(id) => id,
            None => store.alloc_tap_id(),
        };
        store.upsert(json!({
            "entity": "agent",
            "message": "add-local-interface",
            "params": {
                "dev_id": REMOTEVPN_DEV_ID,
                "addr": server_addr,
                "host_if_name": REMOTEVPN_HOST_IF,
                "type": "lan",
                "tap_id": tap_id,
                "tap": false,
                "no_vppsb": true,
                "features": true,
                "ospf": true,
                "bgp": true,
            },
        }));
        crate::localcfg::save(&self.state_dir, &store)?;
        crate::localcfg::converge(engine, &store, &[])?;
        Ok(vec![format!(
            "application {}: VPN tap wired into VPP (host interface {REMOTEVPN_HOST_IF})",
            app.identifier
        )])
    }

    /// Removes the VPN tap wiring (the down script's
    /// VPP half): the local-interface request leaves
    /// the store and its teardown rides the converge
    /// as a one-shot remove, as a `configure …
    /// delete` does.
    fn remotevpn_unwire(&self, engine: Option<&SyncEngine>) -> Result<Vec<String>, String> {
        let Some(engine) = engine else {
            return Ok(Vec::new());
        };
        if !engine.dataplane().uses_vpp() {
            return Ok(Vec::new());
        }
        let mut store = crate::localcfg::load(&self.state_dir)?;
        let key = format!("local-interface:{REMOTEVPN_DEV_ID}");
        let Some(stored) = store.take(&key) else {
            return Ok(Vec::new());
        };
        crate::localcfg::save(&self.state_dir, &store)?;
        let remove = json!({
            "entity": "agent",
            "message": "remove-local-interface",
            "params": stored["params"].clone(),
        });
        crate::localcfg::converge(engine, &store, std::slice::from_ref(&remove))?;
        Ok(vec![
            "application com.flexiwan.remotevpn: VPN tap removed from VPP".to_string(),
        ])
    }
}

/// Writes one generated file into an application
/// directory; secret files (keys) are `0600`, the
/// rest `0644`.
fn write_app_file(dir: &Path, name: &str, text: &str, secret: bool) -> Result<(), String> {
    let path = dir.join(name);
    let mut content = text.to_string();
    if !content.ends_with('\n') {
        content.push('\n');
    }
    fs::write(&path, content).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if secret { 0o600 } else { 0o644 };
        fs::set_permissions(&path, fs::Permissions::from_mode(mode))
            .map_err(|err| format!("cannot chmod {}: {err}", path.display()))?;
    }
    Ok(())
}

/// Marks a generated hook script executable.
fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("cannot chmod {}: {err}", path.display()))?;
    }
    Ok(())
}

/// Parses an IPv4 CIDR into (network address,
/// prefix length), host bits masked off.
fn cidr_network(cidr: &str) -> Result<(u32, u32), String> {
    let (addr, prefix) = cidr
        .split_once('/')
        .ok_or_else(|| format!("not a CIDR: {cidr}"))?;
    let prefix: u32 = prefix.parse().map_err(|_| format!("not a CIDR: {cidr}"))?;
    if prefix > 32 {
        return Err(format!("not a CIDR: {cidr}"));
    }
    let ip: std::net::Ipv4Addr = addr
        .parse()
        .map_err(|_| format!("not an IPv4 CIDR: {cidr}"))?;
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Ok((u32::from(ip) & mask, prefix))
}

/// The dotted netmask of a prefix length.
fn netmask_of(prefix: u32) -> String {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    std::net::Ipv4Addr::from(mask).to_string()
}

/// The VPN server's own address in a VPN network:
/// the first host address, with the network's prefix
/// (what OpenVPN's `server` directive assigns and
/// the original's up script received as
/// `ifconfig_local_ip`).
fn vpn_server_addr(network: &str) -> Result<String, String> {
    let (addr, prefix) = cidr_network(network)?;
    Ok(format!("{}/{}", std::net::Ipv4Addr::from(addr + 1), prefix))
}

/// The OpenVPN `server.conf` for a remotevpn config
/// parameter set: the original's directive list
/// (from `_configure_server_file`), with the recorded
/// container adaptations — no `log` directive (the
/// container's stdout is the log; `docker logs` reads
/// it), the hook scripts at their mounted paths, and
/// `max-clients` omitted when the backend sent no
/// connection count (the original printed `None`).
pub fn openvpn_server_conf(app_params: &Value) -> Result<String, String> {
    let network = app_params
        .get("vpnNetwork")
        .and_then(Value::as_str)
        .ok_or_else(|| "remotevpn configuration without a vpnNetwork".to_string())?;
    let (addr, prefix) = cidr_network(network)?;
    let port = match app_params.get("port") {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => "1194".to_string(),
    };
    let mut lines: Vec<String> = vec![
        format!("port {port}"),
        "proto udp".into(),
        format!("dev {REMOTEVPN_TUN}"),
        "dev-type tun".into(),
        "ca /etc/openvpn/server/ca.crt".into(),
        "cert /etc/openvpn/server/server.crt".into(),
        "key /etc/openvpn/server/server.key".into(),
        "dh /etc/openvpn/server/dh.pem".into(),
        "auth SHA512".into(),
        "tls-crypt /etc/openvpn/server/tc.key".into(),
        "topology subnet".into(),
        format!(
            "server {} {}",
            std::net::Ipv4Addr::from(addr),
            netmask_of(prefix)
        ),
    ];
    if let Some(connections) = app_params.get("connections").and_then(Value::as_u64) {
        lines.push(format!("max-clients {connections}"));
    }
    let keepalive = app_params
        .get("keepalive")
        .and_then(Value::as_str)
        .unwrap_or("10 20");
    lines.push(format!("keepalive {keepalive}"));
    lines.extend([
        "data-ciphers AES-256-CBC".into(),
        "cipher AES-256-CBC".into(),
        "persist-key".into(),
        "persist-tun".into(),
        "status /etc/openvpn/server/openvpn-status.log 10".into(),
        "verb 3".into(),
        "auth-user-pass-verify /etc/openvpn/server/auth.sh via-file".into(),
        "tmp-dir /dev/shm".into(),
        "script-security 2".into(),
        "verify-client-cert require".into(),
        "username-as-common-name".into(),
    ]);
    let token_time = match app_params.get("vpnTmpTokenTime") {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        _ => "43200".to_string(),
    };
    lines.push(format!("auth-gen-token {token_time}"));
    lines.push("client-to-client".into());
    lines.push("explicit-exit-notify".into());
    lines.push("up /etc/openvpn/server/up.sh".into());
    lines.push("down /etc/openvpn/server/down.sh".into());
    let portals: Vec<String> = match app_params.get("vpnPortalServer") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        Some(Value::String(text)) => vec![text.clone()],
        _ => Vec::new(),
    };
    lines.push(format!(
        "setenv AUTH_SCRIPT_ALLOWED_SERVERS {}",
        portals.join(",")
    ));
    if app_params
        .get("routeAllTrafficOverVpn")
        .and_then(Value::as_bool)
        == Some(true)
    {
        lines.push("push \"redirect-gateway def1 bypass-dhcp\"".into());
    } else {
        lines.push("client-connect /etc/openvpn/server/client-connect.sh".into());
    }
    let dns_ips: Vec<&str> = app_params
        .get("dnsIps")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for ip in &dns_ips {
        lines.push(format!("push \"dhcp-option DNS {ip}\""));
    }
    if !dns_ips.is_empty()
        && app_params.get("dnsBlockOutside").and_then(Value::as_bool) == Some(true)
    {
        lines.push("push \"block-outside-dns\"".into());
    }
    if let Some(domains) = app_params.get("dnsDomains").and_then(Value::as_array) {
        for domain in domains.iter().filter_map(Value::as_str) {
            lines.push(format!("push \"dhcp-option DOMAIN {domain}\""));
        }
    }
    Ok(lines.join("\n") + "\n")
}

/// The split-tunnel route snapshot: `push "route …"`
/// lines for the applied set's LAN interface networks
/// and its static routes marked for redistribution
/// (the original's client-connect set, minus the
/// routes learned from the routing daemons).
pub fn client_routes(applied: &[Value]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let push_route = |cidr: &str, lines: &mut Vec<String>| {
        if let Ok((addr, prefix)) = cidr_network(cidr) {
            let line = format!(
                "push \"route {} {}\"",
                std::net::Ipv4Addr::from(addr),
                netmask_of(prefix)
            );
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    };
    for request in applied {
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match request.get("message").and_then(Value::as_str) {
            Some("add-interface") => {
                let is_lan = params
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("lan"));
                if is_lan {
                    if let Some(addr) = params.get("addr").and_then(Value::as_str) {
                        if !addr.is_empty() {
                            push_route(addr, &mut lines);
                        }
                    }
                }
            }
            Some("add-route") => {
                let redistributed = ["redistributeViaOSPF", "redistributeViaBGP"]
                    .iter()
                    .any(|field| params.get(field).and_then(Value::as_bool) == Some(true));
                if redistributed {
                    if let Some(addr) = params.get("addr").and_then(Value::as_str) {
                        push_route(addr, &mut lines);
                    }
                }
            }
            _ => {}
        }
    }
    lines.join("\n") + if lines.is_empty() { "" } else { "\n" }
}

/// Parses an OpenVPN status file into the original's
/// statistics shape (`{clients: {…}}`): the client
/// list section, keyed by common name + real address,
/// with the virtual address merged in from the
/// routing table section.
pub fn openvpn_status_stats(text: &str) -> Value {
    let mut clients = serde_json::Map::new();
    let lines: Vec<&str> = text.lines().collect();
    let routing = lines.iter().position(|line| *line == "ROUTING TABLE");
    let global = lines.iter().position(|line| *line == "GLOBAL STATS");
    if let Some(routing_idx) = routing {
        // The client list opens with three header
        // lines (title, Updated, column names).
        for line in &lines[3.min(routing_idx)..routing_idx] {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() < 5 {
                continue;
            }
            let key = format!("{}{}", fields[0], fields[1]);
            clients.insert(
                key,
                json!({
                    "Common Name": fields[0],
                    "Real Address": fields[1],
                    "Bytes Received": fields[2],
                    "Bytes Sent": fields[3],
                    "Connected Since": fields[4],
                }),
            );
        }
        let end = global.unwrap_or(lines.len());
        for line in &lines[(routing_idx + 2).min(end)..end] {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() < 4 {
                continue;
            }
            let key = format!("{}{}", fields[1], fields[2]);
            if let Some(client) = clients.get_mut(&key) {
                client["Virtual Address"] = json!(fields[0]);
            }
        }
    }
    json!({ "clients": clients })
}

/// The user-authentication hook: a shell port of the
/// original's `auth.py`. OpenVPN calls it via-file
/// (`$1` names a file holding the username and the
/// password, one per line). In the flexiWAN scheme
/// the password is a VPN-portal JWT: the hook decodes
/// its payload, requires the `server` claim to be on
/// the `AUTH_SCRIPT_ALLOWED_SERVERS` list the
/// generated server.conf sets (from the backend's
/// `vpnPortalServer`), and asks that server to verify
/// the token at `/api/auth/tokens/verify`, posting
/// the device info the agent generated beside the
/// script with the username merged in. Exit 0
/// accepts; anything else rejects (fail-closed, as
/// the original). TLS verification is skipped only
/// for portal URLs naming a `local` setup, as the
/// original skipped it there. Image contract: a POSIX
/// shell, coreutils (`sed`, `cut`, `base64`) and
/// `curl` or `wget`.
pub const AUTH_HOOK: &str = r#"#!/bin/sh
# reflexion remotevpn: user authentication hook.
# Port of the original flexiWAN auth.py — see the
# agent's design documentation for the scheme.
set -u
cred_file=$1
username=$(sed -n '1p' "$cred_file")
token=$(sed -n '2p' "$cred_file")
[ -n "$username" ] && [ -n "$token" ] || exit 1
payload=$(printf '%s' "$token" | cut -d . -f 2 | tr '_-' '/+')
case $((${#payload} % 4)) in
  2) payload="$payload==" ;;
  3) payload="$payload=" ;;
esac
claims=$(printf '%s' "$payload" | base64 -d 2>/dev/null) || exit 1
server=$(printf '%s' "$claims" | sed -n 's/.*"server"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
[ -n "$server" ] || exit 1
allowed=${AUTH_SCRIPT_ALLOWED_SERVERS:-}
case ",$allowed," in
  *",$server,"*) ;;
  *) exit 1 ;;
esac
dir=$(dirname "$0")
info=$(cat "$dir/device-info.json" 2>/dev/null || echo '{}')
esc_user=$(printf '%s' "$username" | sed 's/\\/\\\\/g; s/"/\\"/g')
base=$(printf '%s' "$info" | sed 's/[[:space:]]*}[[:space:]]*$//')
if [ "$base" = "{" ] || [ -z "$base" ]; then
  body="{\"userName\":\"$esc_user\"}"
else
  body="$base,\"userName\":\"$esc_user\"}"
fi
url="$server/api/auth/tokens/verify"
case "$server" in
  *local*) tls_flag="-k" ;;
  *) tls_flag="" ;;
esac
if command -v curl >/dev/null 2>&1; then
  code=$(curl -s $tls_flag -o /dev/null -w '%{http_code}' -X POST "$url" \
    -H "Authorization: Bearer $token" \
    -H 'Content-Type: application/json' \
    --data "$body") || exit 1
  [ "$code" = "200" ]
elif command -v wget >/dev/null 2>&1; then
  wget -q --no-check-certificate -O /dev/null \
    --header "Authorization: Bearer $token" \
    --header 'Content-Type: application/json' \
    --post-data "$body" "$url"
else
  exit 1
fi
"#;

/// The interface-up hook: the tc mirroring between
/// the agent-created VPP tap's host side
/// (`vpp_remotevpn`) and the OpenVPN tun — the
/// container form of the original's `up.py`, minus
/// the VPP interface creation (the agent's local
/// configure slice owns that here, and it must exist
/// before OpenVPN starts). Runs inside the container
/// on the host network namespace, at the moment the
/// tun exists. `$4` is the VPN server address, whose
/// own traffic is not mirrored (the original's
/// exception for host-originated traffic).
pub const UP_HOOK: &str = r#"#!/bin/sh
# reflexion remotevpn: mirror the VPP tap and the
# OpenVPN tun into each other (tc mirred).
set -e
local_ip=$4
tc qdisc add dev vpp_remotevpn handle ffff: ingress
tc filter add dev vpp_remotevpn parent ffff: protocol all u32 \
  match u32 0 0 action mirred egress mirror dev t_remotevpn
tc qdisc add dev t_remotevpn handle ffff: ingress
tc filter add dev t_remotevpn parent ffff: protocol all priority 1 u32 \
  match ip dst "$local_ip"/32 action pass
tc filter add dev t_remotevpn parent ffff: protocol all priority 2 u32 \
  match u32 0 0 action mirred egress mirror dev vpp_remotevpn
"#;

/// The interface-down hook: removes the tap side's
/// tc state (the tun side's dies with the device) —
/// the original's `down.py`, minus the VPP interface
/// removal (the agent's stop path owns that).
pub const DOWN_HOOK: &str = r#"#!/bin/sh
# reflexion remotevpn: drop the tap side's mirroring.
tc qdisc del dev vpp_remotevpn handle ffff: ingress 2>/dev/null || true
"#;

/// The client-connect hook: appends the agent's
/// route snapshot to the client configuration file
/// OpenVPN names in `$1` (split-tunnel route push).
pub const CLIENT_CONNECT_HOOK: &str = r#"#!/bin/sh
# reflexion remotevpn: push the agent-rendered route
# snapshot to this client.
routes=$(dirname "$0")/client-routes.txt
[ -f "$routes" ] && cat "$routes" >> "$1"
exit 0
"#;

// ----------------------------------------------------------------
// monitorntop (host type).
// ----------------------------------------------------------------

/// The ntopng service unit the host packages ship.
pub const NTOPNG_SERVICE: &str = "ntopng";

/// The tap name monitorntop gives an interface's
/// mirror tap: `tap_<last 6 chars of the interface
/// name>.ntop` (the original's rule — interface names
/// cap at 15 characters, and the suffix is 9).
pub fn ntop_tap_name(if_name: &str) -> String {
    let tail: String = {
        let chars: Vec<char> = if_name.chars().collect();
        let start = chars.len().saturating_sub(6);
        chars[start..].iter().collect()
    };
    format!("tap_{tail}.ntop")
}

/// The dev_id of one monitorntop mirror tap.
pub fn ntop_tap_dev_id(if_name: &str) -> String {
    format!("app_com.flexiwan.monitorntop_{if_name}")
}

/// An `ntopng.conf` with the agent-managed lines
/// (`-i=` / `-w=` / `-l=`) stripped — the base both
/// provisioning and removal work from (the
/// original's provisioning rule).
pub fn strip_ntop_conf(existing: &str) -> String {
    let kept: Vec<&str> = existing
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !(trimmed.starts_with("-i=")
                || trimmed.starts_with("-w=")
                || trimmed.starts_with("-l="))
        })
        .collect();
    kept.join("\n") + "\n"
}

/// Provisions an `ntopng.conf`: the packaged file
/// with every `-i=` / `-w=` / `-l=` line stripped
/// (the original's provisioning rule) and the
/// managed lines appended — one `-i` per listen
/// interface, the HTTP port, local-only access
/// (`-l=0` in the original's spelling, its
/// loopback-only flag as packaged).
pub fn provision_ntop_conf(existing: &str, listen: &[String], port: &str) -> String {
    let mut out = strip_ntop_conf(existing);
    for name in listen {
        out.push_str(&format!("-i={name}\n"));
    }
    out.push_str(&format!("-w={port}\n"));
    out.push_str("-l=0\n");
    out
}

impl Applications {
    /// The monitorntop database document (the
    /// original's `/etc/ntopng/ntopng_db.json` shape:
    /// the configured interfaces, port and affinity).
    fn ntop_db(&self) -> Value {
        let path = self.ntopng_dir.join("ntopng_db.json");
        fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| json!({}))
    }

    fn ntop_write_db(&self, db: &Value) -> Result<(), String> {
        let path = self.ntopng_dir.join("ntopng_db.json");
        let text = serde_json::to_string_pretty(db)
            .map_err(|err| format!("cannot serialize the ntopng database: {err}"))?;
        fs::write(&path, text).map_err(|err| format!("cannot write {}: {err}", path.display()))
    }

    /// The listen-interface names for a configuration,
    /// on the given plane: mirror tap names on VPP
    /// planes, the interfaces' own names elsewhere
    /// (and for PPPoE, whose tun has no SPAN form —
    /// the original listens on the Linux device
    /// directly there too).
    fn ntop_listen_names(&self, interfaces: &[Value], vpp: bool) -> Vec<String> {
        interfaces
            .iter()
            .map(|iface| match iface {
                Value::String(name) => name.clone(),
                Value::Object(_) => {
                    let if_name = iface
                        .get("ifName")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let if_type = iface.get("ifType").and_then(Value::as_str).unwrap_or("");
                    if vpp && if_type != "pppoe" {
                        ntop_tap_name(if_name)
                    } else {
                        if_name.to_string()
                    }
                }
                _ => String::new(),
            })
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// `add-app-config` for monitorntop: records the
    /// configuration in the app's database file,
    /// provisions `ntopng.conf`, sets the admin
    /// password when one is carried, and leaves the
    /// (re)start to the caller's router-running gate —
    /// the original's order.
    fn ntop_configure(
        &self,
        app: &mut InstalledApp,
        app_params: &Value,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let interfaces = app_params
            .get("interfaces")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let port = match app_params.get("serverPort") {
            Some(Value::String(text)) if !text.is_empty() => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => "9000".to_string(),
        };
        let affinity = app_params.get("affinity").cloned().unwrap_or(json!(0));
        let mut db = json!({
            "interfaces": interfaces,
            "serverPort": port,
            "affinity": affinity,
        });
        if let Some(taps) = self.ntop_db().get("taps").cloned() {
            db["taps"] = taps;
        }
        self.ntop_write_db(&db)?;
        let mut notes = Vec::new();
        if let Some(password) = app_params
            .get("adminPassword")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        {
            self.ntop_set_password(password, &port)?;
            notes.push("ntopng admin password set".to_string());
        }
        self.ntop_provision(&db, engine)?;
        notes.push(format!(
            "application {} configured (ntopng listens on port {port})",
            app.identifier
        ));
        Ok(notes)
    }

    /// Writes `ntopng.conf` from the database
    /// document.
    fn ntop_provision(&self, db: &Value, engine: Option<&SyncEngine>) -> Result<(), String> {
        let conf_path = self.ntopng_dir.join("ntopng.conf");
        let existing = fs::read_to_string(&conf_path)
            .map_err(|err| format!("cannot read {}: {err}", conf_path.display()))?;
        let interfaces = db
            .get("interfaces")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let port = db
            .get("serverPort")
            .and_then(Value::as_str)
            .unwrap_or("9000");
        let vpp = engine.is_some_and(|engine| engine.dataplane().uses_vpp());
        let listen = self.ntop_listen_names(&interfaces, vpp);
        let text = provision_ntop_conf(&existing, &listen, port);
        fs::write(&conf_path, text)
            .map_err(|err| format!("cannot write {}: {err}", conf_path.display()))
    }

    /// The original's password dance: provision a
    /// loopback-only configuration, restart ntopng,
    /// POST the new admin password to its REST API
    /// until it answers, stop the service. Failure to
    /// set the password fails the configure, as the
    /// original raises.
    fn ntop_set_password(&self, password: &str, port: &str) -> Result<(), String> {
        let conf_path = self.ntopng_dir.join("ntopng.conf");
        let existing = fs::read_to_string(&conf_path)
            .map_err(|err| format!("cannot read {}: {err}", conf_path.display()))?;
        let text = provision_ntop_conf(&existing, &["lo".to_string()], port);
        fs::write(&conf_path, text)
            .map_err(|err| format!("cannot write {}: {err}", conf_path.display()))?;
        self.run_ok(&["systemctl", "restart", NTOPNG_SERVICE])?;
        let url = format!("http://localhost:{port}/lua/rest/v2/edit/ntopng/user.lua");
        let body = json!({
            "username": "admin",
            "password": password,
            "confirm_password": password,
        });
        let mut set = false;
        for _ in 0..self.password_trials {
            if self.rest.post_json(&url, &body).is_ok() {
                set = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let _ = self.run(&["systemctl", "stop", NTOPNG_SERVICE]);
        if set {
            Ok(())
        } else {
            Err(format!(
                "unable to set the ntopng admin password after {} trials",
                self.password_trials
            ))
        }
    }

    /// Starts monitorntop: wires the mirror taps and
    /// SPANs through the local configure store (VPP
    /// planes), then (re)starts the host service. A
    /// down router makes the start a recorded no-op,
    /// as the original's does.
    fn ntop_start(
        &self,
        app: &mut InstalledApp,
        engine: Option<&SyncEngine>,
        restart: bool,
    ) -> Result<Vec<String>, String> {
        if !self.router_running(engine) {
            return Ok(vec![format!(
                "application {} not started: the router is not running",
                app.identifier
            )]);
        }
        let mut notes = Vec::new();
        let db = self.ntop_db();
        let vpp = engine.is_some_and(|engine| engine.dataplane().uses_vpp());
        if vpp {
            let engine = engine.expect("vpp plane implies an engine");
            notes.extend(self.ntop_wire(app, &db, engine)?);
        }
        if self.is_running(app) && !restart {
            notes.push(format!(
                "application {} is already running (service {NTOPNG_SERVICE})",
                app.identifier
            ));
            return Ok(notes);
        }
        self.run_ok(&["systemctl", "restart", NTOPNG_SERVICE])?;
        notes.push(format!(
            "application {} started (service {NTOPNG_SERVICE})",
            app.identifier
        ));
        if !self.pfring_loaded() {
            notes.push(format!(
                "application {}: the pf_ring kernel module is not loaded on this \
                 host; ntopng captures through libpcap instead of PF_RING (the \
                 module is provisioned by the Edge Ansible host role)",
                app.identifier
            ));
        }
        self.ntop_set_affinity(&db);
        Ok(notes)
    }

    /// Creates the mirror taps and SPANs of the
    /// configured interfaces in the local configure
    /// store and converges — the reflexion form of
    /// the original's `fwagent configure router
    /// interfaces create --tap …` + `configure router
    /// span create` pairs.
    fn ntop_wire(
        &self,
        app: &mut InstalledApp,
        db: &Value,
        engine: &SyncEngine,
    ) -> Result<Vec<String>, String> {
        let interfaces = db
            .get("interfaces")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut store = crate::localcfg::load(&self.state_dir)?;
        let mut spans: Vec<String> = Vec::new();
        let mut taps: Vec<Value> = Vec::new();
        for iface in &interfaces {
            let Some(if_name) = iface.get("ifName").and_then(Value::as_str) else {
                continue;
            };
            if iface.get("ifType").and_then(Value::as_str) == Some("pppoe") {
                continue;
            }
            let dev_id = ntop_tap_dev_id(if_name);
            let key = format!("local-interface:{dev_id}");
            let tap_id = match store
                .find(&key)
                .and_then(|existing| existing["params"]["tap_id"].as_u64())
            {
                Some(id) => id,
                None => store.alloc_tap_id(),
            };
            store.upsert(json!({
                "entity": "agent",
                "message": "add-local-interface",
                "params": {
                    "dev_id": dev_id,
                    "addr": "NONE",
                    "host_if_name": ntop_tap_name(if_name),
                    "type": "lan",
                    "tap_id": tap_id,
                    "tap": true,
                    "no_vppsb": true,
                    "features": false,
                    "ospf": false,
                    "bgp": false,
                },
            }));
            taps.push(
                json!({ "devId": iface.get("devId").cloned().unwrap_or(Value::Null),
                              "vpp_tap_name": format!("tap{tap_id}") }),
            );
            if let Some(src) = iface.get("devId").and_then(Value::as_str) {
                store.upsert(json!({
                    "entity": "agent",
                    "message": "add-local-span",
                    "params": {
                        "src_dev_id": src,
                        "dest_vpp_if_name": format!("tap{tap_id}"),
                    },
                }));
                spans.push(src.to_string());
            }
        }
        crate::localcfg::save(&self.state_dir, &store)?;
        crate::localcfg::converge(engine, &store, &[])?;
        app.span_sources = spans;
        let mut db = db.clone();
        db["taps"] = json!(taps);
        let _ = self.ntop_write_db(&db);
        Ok(vec![format!(
            "application {}: mirror taps and SPANs wired for {} interface(s)",
            app.identifier,
            taps.len()
        )])
    }

    /// Stops monitorntop: stops the service, then
    /// removes its SPANs and taps (only with the
    /// router up — the original cannot remove VPP
    /// devices from a down VPP either, and leaves
    /// them).
    fn ntop_stop(
        &self,
        app: &mut InstalledApp,
        engine: Option<&SyncEngine>,
    ) -> Result<Vec<String>, String> {
        let mut notes = Vec::new();
        if self.is_running(app) {
            self.run_ok(&["systemctl", "stop", NTOPNG_SERVICE])?;
            notes.push(format!(
                "application {} stopped (service {NTOPNG_SERVICE})",
                app.identifier
            ));
        }
        if self.router_running(engine) {
            if let Some(engine) = engine {
                if engine.dataplane().uses_vpp() {
                    notes.extend(self.ntop_unwire(app, engine)?);
                }
            }
        }
        Ok(notes)
    }

    fn ntop_unwire(
        &self,
        app: &mut InstalledApp,
        engine: &SyncEngine,
    ) -> Result<Vec<String>, String> {
        let mut store = crate::localcfg::load(&self.state_dir)?;
        let mut extra: Vec<Value> = Vec::new();
        // SPANs first (the original removes the span
        // before its tap), then the taps themselves.
        for src in std::mem::take(&mut app.span_sources) {
            let key = format!("local-span:{src}");
            if let Some(stored) = store.take(&key) {
                extra.push(json!({
                    "entity": "agent",
                    "message": "remove-local-span",
                    "params": stored["params"].clone(),
                }));
            }
        }
        let prefix = "local-interface:app_com.flexiwan.monitorntop_";
        let keys: Vec<String> = store
            .requests
            .iter()
            .map(crate::sync::entity_key)
            .filter(|key| key.starts_with(prefix))
            .collect();
        for key in keys {
            if let Some(stored) = store.take(&key) {
                extra.push(json!({
                    "entity": "agent",
                    "message": "remove-local-interface",
                    "params": stored["params"].clone(),
                }));
            }
        }
        if extra.is_empty() {
            return Ok(Vec::new());
        }
        crate::localcfg::save(&self.state_dir, &store)?;
        crate::localcfg::converge(engine, &store, &extra)?;
        Ok(vec![format!(
            "application {}: mirror taps and SPANs removed",
            app.identifier
        )])
    }

    /// Removes the agent-owned monitorntop files for
    /// an uninstall / config removal: the database
    /// document and the managed lines of
    /// `ntopng.conf`. The packaged configuration and
    /// the packages themselves stay (Ansible's).
    fn ntop_remove_files(&self) -> Result<Vec<String>, String> {
        let db_path = self.ntopng_dir.join("ntopng_db.json");
        if db_path.exists() {
            fs::remove_file(&db_path)
                .map_err(|err| format!("cannot remove {}: {err}", db_path.display()))?;
        }
        let conf_path = self.ntopng_dir.join("ntopng.conf");
        if let Ok(existing) = fs::read_to_string(&conf_path) {
            fs::write(&conf_path, strip_ntop_conf(&existing))
                .map_err(|err| format!("cannot write {}: {err}", conf_path.display()))?;
        }
        Ok(vec![
            "monitorntop agent state removed (host packages are kept; they are \
             the Edge Ansible role's to remove)"
                .to_string(),
        ])
    }

    /// Best-effort CPU affinity for the ntopng
    /// process (the original pins it with
    /// `sched_setaffinity` after a retry loop; a
    /// synchronous lifecycle keeps the attempt, not
    /// the loop — failures are silent by design, as
    /// affinity is cosmetic).
    fn ntop_set_affinity(&self, db: &Value) {
        let affinity = match db.get("affinity") {
            Some(Value::Number(number)) => number.as_u64().unwrap_or(0),
            Some(Value::String(text)) => text.parse().unwrap_or(0),
            _ => 0,
        };
        let cpus = std::thread::available_parallelism()
            .map(|count| count.get() as u64)
            .unwrap_or(1);
        let affinity = if affinity >= cpus { 0 } else { affinity };
        let pid = ["ntopng-main", "ntopng"].iter().find_map(|name| {
            self.run(&["pidof", name]).ok().and_then(|output| {
                if output.success {
                    output.stdout.split_whitespace().next().map(str::to_string)
                } else {
                    None
                }
            })
        });
        if let Some(pid) = pid {
            let _ = self.run(&["taskset", "-pc", &affinity.to_string(), &pid]);
        }
    }

    /// Whether the PF_RING kernel module is loaded
    /// on the host.
    fn pfring_loaded(&self) -> bool {
        fs::read_to_string(&self.modules_path)
            .is_ok_and(|text| text.lines().any(|line| line.starts_with("pf_ring ")))
    }
}

// ----------------------------------------------------------------
// exec-app-action and the statistics poll.
// ----------------------------------------------------------------

/// The monitorntop REST endpoints behind
/// `exec-app-action` (the original's `api_to_url`).
fn ntop_api_path(api: &str) -> Option<&'static str> {
    match api {
        "get_active_interfaces" => Some("/lua/rest/v2/get/ntopng/interfaces.lua"),
        "get_active_flows" => Some("/lua/rest/v2/get/flow/active.lua"),
        "get_active_hosts" => Some("/lua/rest/v2/get/host/active.lua"),
        "get_top_applications" => Some("/lua/rest/v2/get/interface/l7/stats.lua"),
        "get_host_applications" => Some("/lua/rest/v2/get/host/l7/stats.lua"),
        _ => None,
    }
}

impl Applications {
    /// `exec-app-action`: a real-time query against
    /// an installed application. Only monitorntop
    /// exposes an API (its ntopng REST endpoints,
    /// proxied); the original's other application
    /// implements none (its interface default answers
    /// an empty object its own dispatcher then fails
    /// on) — here the answer is the explicit error.
    pub fn exec_action(&self, params: &Value) -> Result<Value, String> {
        let identifier = required_str(params, "identifier", "exec-app-action")?;
        let Some(app) = self.find(identifier)? else {
            return Err(format!("application {identifier} is not installed"));
        };
        if app.identifier != MONITORNTOP_ID {
            return Err(format!(
                "application {identifier} implements no application API"
            ));
        }
        let api = params
            .get("applicationApi")
            .and_then(Value::as_str)
            .ok_or_else(|| "exec-app-action without an applicationApi".to_string())?;
        let Some(path) = ntop_api_path(api) else {
            return Err("API not found".to_string());
        };
        let port = app
            .config_params
            .as_ref()
            .and_then(|config| config.get("serverPort"))
            .and_then(|port| match port {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "9000".to_string());
        let query = params
            .get("applicationQueries")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let url = format!("http://localhost:{port}{path}");
        self.rest.get_rsp(&url, &query)
    }

    /// The `application_stats` of a statistics poll:
    /// per installed application `{running,
    /// statistics}` in the original's shape. Probing
    /// is best-effort — a statistics failure degrades
    /// that application's entry, never the poll.
    pub fn stats(&self) -> Value {
        let mut out = serde_json::Map::new();
        if let Ok(apps) = self.installed() {
            for app in apps {
                let running = self.is_running(&app);
                let statistics = if running {
                    self.app_statistics(&app)
                } else {
                    json!({})
                };
                out.insert(
                    app.identifier.clone(),
                    json!({ "running": running, "statistics": statistics }),
                );
            }
        }
        Value::Object(out)
    }

    fn app_statistics(&self, app: &InstalledApp) -> Value {
        match app.identifier.as_str() {
            REMOTEVPN_ID => {
                let status = self.app_dir(&app.identifier).join("openvpn-status.log");
                fs::read_to_string(&status)
                    .map(|text| openvpn_status_stats(&text))
                    .unwrap_or_else(|_| json!({ "clients": {} }))
            }
            MONITORNTOP_ID => self.ntop_statistics(app),
            _ => json!({}),
        }
    }

    /// monitorntop's statistics: the original's pair
    /// of REST reads (system status + interface
    /// health) reduced to `{version, ntopng_ram,
    /// interfaces}`.
    fn ntop_statistics(&self, app: &InstalledApp) -> Value {
        let port = app
            .config_params
            .as_ref()
            .and_then(|config| config.get("serverPort"))
            .and_then(|port| match port {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "9000".to_string());
        let status = self.rest.get_rsp(
            &format!("http://localhost:{port}/lua/rest/v2/get/system/status.lua"),
            &json!({}),
        );
        let health = self.rest.get_rsp(
            &format!("http://localhost:{port}/lua/rest/v2/get/system/health/interfaces.lua"),
            &json!({}),
        );
        match (status, health) {
            (Ok(status), Ok(health)) => json!({
                "version": status["license_info"]["version"],
                "ntopng_ram": status["resources_used"]["ntopng"]["ram"]["bytes_used"],
                "interfaces": health["interfaces_stats"],
            }),
            _ => json!({}),
        }
    }
}

/// Test doubles shared by this module's and the
/// channel handler's tests.
#[cfg(test)]
pub(crate) mod test_support {
    use super::RestClient;
    use crate::realtarget::{CmdOutput, CommandRunner, FakeRunner};
    use serde_json::Value;
    use std::sync::{Arc, Mutex};

    /// A `FakeRunner` shared with the test, so the
    /// recorded calls stay observable after the runner
    /// moves into the manager (the real target's test
    /// pattern).
    #[derive(Clone, Default)]
    pub(crate) struct SharedRunner(pub Arc<Mutex<FakeRunner>>);

    impl SharedRunner {
        /// How many recorded calls contain `needle`.
        pub(crate) fn calls_matching(&self, needle: &str) -> usize {
            self.0.lock().expect("runner lock").calls_matching(needle)
        }

        /// Registers a failure for calls containing
        /// `needle`.
        pub(crate) fn fail_on(&self, needle: &str) {
            self.0.lock().expect("runner lock").add_failure(needle);
        }

        /// Registers a canned output for calls
        /// containing `needle`.
        pub(crate) fn respond(&self, needle: &str, output: CmdOutput) {
            let mut guard = self.0.lock().expect("runner lock");
            let fake = std::mem::take(&mut *guard);
            *guard = fake.respond(needle, output);
        }

        /// Every recorded call's joined argv.
        pub(crate) fn joined_calls(&self) -> Vec<String> {
            self.0
                .lock()
                .expect("runner lock")
                .calls
                .iter()
                .map(|(argv, _)| argv.join(" "))
                .collect()
        }
    }

    impl CommandRunner for SharedRunner {
        fn run(&mut self, argv: &[&str], stdin: Option<&str>) -> Result<CmdOutput, String> {
            self.0.lock().expect("runner lock").run(argv, stdin)
        }
    }

    /// A scripted [`RestClient`]: records `(method,
    /// url)` calls, answers GETs with `rsp`, and fails
    /// everything when `fail` is set.
    pub(crate) struct FakeRest {
        /// Every call, as `(method, url)`.
        pub calls: Mutex<Vec<(String, String)>>,
        /// The `rsp` value GETs return.
        pub rsp: Value,
        /// Fail every call.
        pub fail: bool,
    }

    impl FakeRest {
        /// A REST fake answering GETs with `rsp`.
        pub(crate) fn answering(rsp: Value) -> Self {
            FakeRest {
                calls: Mutex::new(Vec::new()),
                rsp,
                fail: false,
            }
        }

        /// A REST fake failing every call.
        pub(crate) fn failing() -> Self {
            FakeRest {
                calls: Mutex::new(Vec::new()),
                rsp: Value::Null,
                fail: true,
            }
        }
    }

    impl RestClient for FakeRest {
        fn get_rsp(&self, url: &str, _query: &Value) -> Result<Value, String> {
            self.calls
                .lock()
                .unwrap()
                .push(("GET".to_string(), url.to_string()));
            if self.fail {
                Err("fake REST failure".to_string())
            } else {
                Ok(self.rsp.clone())
            }
        }

        fn post_json(&self, url: &str, _body: &Value) -> Result<Value, String> {
            self.calls
                .lock()
                .unwrap()
                .push(("POST".to_string(), url.to_string()));
            if self.fail {
                Err("fake REST failure".to_string())
            } else {
                Ok(serde_json::json!({ "rsp": {} }))
            }
        }
    }

    /// A `FakeRest` shared with the test, so the
    /// recorded calls stay observable after the client
    /// moves into the manager.
    #[derive(Clone)]
    pub(crate) struct SharedRest(pub Arc<Mutex<FakeRest>>);

    impl SharedRest {
        /// A shared REST fake answering GETs with
        /// `rsp`.
        pub(crate) fn answering(rsp: Value) -> Self {
            SharedRest(Arc::new(Mutex::new(FakeRest::answering(rsp))))
        }

        /// Every recorded call, as `(method, url)`.
        pub(crate) fn calls(&self) -> Vec<(String, String)> {
            self.0
                .lock()
                .expect("rest lock")
                .calls
                .lock()
                .unwrap()
                .clone()
        }
    }

    impl RestClient for SharedRest {
        fn get_rsp(&self, url: &str, query: &Value) -> Result<Value, String> {
            self.0.lock().expect("rest lock").get_rsp(url, query)
        }

        fn post_json(&self, url: &str, body: &Value) -> Result<Value, String> {
            self.0.lock().expect("rest lock").post_json(url, body)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{FakeRest, SharedRunner};
    use super::*;
    use crate::applier::AppliedState;

    /// A manager over fixture state: a state tempdir,
    /// an ntopng tempdir holding a packaged
    /// `ntopng.conf` (with stale managed lines), and a
    /// modules file without pf_ring.
    fn fixture<R: RestClient + 'static>(
        runner: SharedRunner,
        rest: R,
    ) -> (tempfile::TempDir, tempfile::TempDir, Applications) {
        let state = tempfile::tempdir().unwrap();
        let ntop = tempfile::tempdir().unwrap();
        fs::write(
            ntop.path().join("ntopng.conf"),
            "# packaged ntopng.conf\n-i=eth0\n-w=3000\n# keep this line\n",
        )
        .unwrap();
        let modules = state.path().join("modules");
        fs::write(&modules, "nf_conntrack 100 0 - Live 0x0\n").unwrap();
        let apps = Applications::with_parts(
            state.path(),
            Box::new(runner),
            Box::new(rest),
            ntop.path(),
            &modules,
        );
        (state, ntop, apps)
    }

    fn remotevpn_install() -> Value {
        json!({
            "entity": "agent",
            "message": "add-app-install",
            "params": {
                "name": "Remote Worker VPN",
                "identifier": REMOTEVPN_ID,
                "applicationParams": {},
            },
        })
    }

    fn remotevpn_config_params() -> Value {
        json!({
            "routeAllTrafficOverVpn": false,
            "port": "1194",
            "caCrt": "-----BEGIN CERTIFICATE-----\nCA\n-----END CERTIFICATE-----",
            "serverKey": "-----BEGIN PRIVATE KEY-----\nKEY\n-----END PRIVATE KEY-----",
            "serverCrt": "-----BEGIN CERTIFICATE-----\nCRT\n-----END CERTIFICATE-----",
            "tlsKey": "-----BEGIN OpenVPN Static key V1-----\nTLS\n-----END OpenVPN Static key V1-----",
            "dhKey": "-----BEGIN DH PARAMETERS-----\nDH\n-----END DH PARAMETERS-----",
            "dnsIps": ["1.1.1.1", "9.9.9.9"],
            "dnsDomains": ["example.com"],
            "vpnTmpTokenTime": 43200,
            "vpnPortalServer": ["https://portal.example.com"],
            "vpnNetwork": "10.8.0.0/24",
            "connections": 10,
        })
    }

    fn remotevpn_config() -> Value {
        json!({
            "entity": "agent",
            "message": "add-app-config",
            "params": {
                "name": "Remote Worker VPN",
                "identifier": REMOTEVPN_ID,
                "applicationParams": remotevpn_config_params(),
            },
        })
    }

    fn engine_for(state: &Path) -> SyncEngine {
        SyncEngine::new(state).unwrap()
    }

    fn seed_applied(engine: &SyncEngine, requests: Vec<Value>) {
        engine
            .applier()
            .save_applied(&AppliedState {
                requests,
                plan: crate::edge::EdgePlan::default(),
                failed: false,
                multilink: crate::multilink::MultilinkState::default(),
            })
            .unwrap();
    }

    // -- classification / pure helpers -------------------------------

    #[test]
    fn kinds_slugs_and_tap_names() {
        assert_eq!(kind_of(MONITORNTOP_ID), AppKind::Host);
        assert_eq!(kind_of(REMOTEVPN_ID), AppKind::Container);
        assert_eq!(kind_of("com.example.other"), AppKind::Container);
        assert_eq!(slug_of(REMOTEVPN_ID), "com_flexiwan_remotevpn");
        assert_eq!(ntop_tap_name("eth1"), "tap_eth1.ntop");
        assert_eq!(ntop_tap_name("GigabitEthernet0/8/0"), "tap_t0/8/0.ntop");
        assert_eq!(ntop_tap_dev_id("eth1"), "app_com.flexiwan.monitorntop_eth1");
        assert_eq!(vpn_server_addr("10.8.0.0/24").unwrap(), "10.8.0.1/24");
        assert!(vpn_server_addr("10.8.0.0").is_err());
        assert!(vpn_server_addr("fd00::/64").is_err());
    }

    #[test]
    fn server_conf_renders_the_original_directives() {
        let conf = openvpn_server_conf(&remotevpn_config_params()).unwrap();
        for line in [
            "port 1194",
            "proto udp",
            "dev t_remotevpn",
            "server 10.8.0.0 255.255.255.0",
            "max-clients 10",
            "auth SHA512",
            "tls-crypt /etc/openvpn/server/tc.key",
            "auth-user-pass-verify /etc/openvpn/server/auth.sh via-file",
            "auth-gen-token 43200",
            "setenv AUTH_SCRIPT_ALLOWED_SERVERS https://portal.example.com",
            "client-connect /etc/openvpn/server/client-connect.sh",
            "push \"dhcp-option DNS 1.1.1.1\"",
            "push \"dhcp-option DOMAIN example.com\"",
        ] {
            assert!(conf.contains(line), "missing `{line}` in:\n{conf}");
        }
        assert!(!conf.contains("redirect-gateway"));
        assert!(!conf.contains("\nlog "));

        let mut full = remotevpn_config_params();
        full["routeAllTrafficOverVpn"] = json!(true);
        full["port"] = json!(1195);
        full.as_object_mut().unwrap().remove("connections");
        let conf = openvpn_server_conf(&full).unwrap();
        assert!(conf.contains("push \"redirect-gateway def1 bypass-dhcp\""));
        assert!(!conf.contains("client-connect"));
        assert!(conf.contains("port 1195"));
        assert!(!conf.contains("max-clients"));

        let mut broken = remotevpn_config_params();
        broken.as_object_mut().unwrap().remove("vpnNetwork");
        assert!(openvpn_server_conf(&broken).is_err());
    }

    #[test]
    fn status_stats_parse_the_client_list() {
        let text = "\
OpenVPN CLIENT LIST
Updated,2026-12-09 00:00:00
Common Name,Real Address,Bytes Received,Bytes Sent,Connected Since
alice@example.com,192.0.2.5:51194,22206,13194,2026-12-09 00:00:00
ROUTING TABLE
Virtual Address,Common Name,Real Address,Last Ref
10.8.0.2,alice@example.com,192.0.2.5:51194,2026-12-09 00:00:00
GLOBAL STATS
Max bcast/mcast queue length,0
";
        let stats = openvpn_status_stats(text);
        let client = &stats["clients"]["alice@example.com192.0.2.5:51194"];
        assert_eq!(client["Common Name"], "alice@example.com");
        assert_eq!(client["Bytes Received"], "22206");
        assert_eq!(client["Virtual Address"], "10.8.0.2");
        assert_eq!(openvpn_status_stats(""), json!({ "clients": {} }));
    }

    #[test]
    fn routes_snapshot_covers_lan_and_redistributed_only() {
        let applied = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:1", "type": "LAN", "addr": "192.168.10.1/24"}}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:2", "type": "WAN", "addr": "203.0.113.2/30"}}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "172.16.0.0/16", "via": "192.168.10.254",
                "redistributeViaOSPF": true}}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "172.17.0.0/16", "via": "192.168.10.254"}}),
        ];
        let routes = client_routes(&applied);
        assert!(
            routes.contains("push \"route 192.168.10.0 255.255.255.0\""),
            "{routes}"
        );
        assert!(
            routes.contains("push \"route 172.16.0.0 255.255.0.0\""),
            "{routes}"
        );
        assert!(!routes.contains("203.0.113"), "{routes}");
        assert!(!routes.contains("172.17"), "{routes}");
        assert_eq!(client_routes(&[]), "");
    }

    #[test]
    fn ntop_conf_provisioning_strips_and_appends() {
        let existing = "# head\n-i=old\n-w=3000\n  -l=1\n# tail\n";
        let out = provision_ntop_conf(existing, &["tap_eth1.ntop".to_string()], "9000");
        assert!(out.contains("# head"));
        assert!(out.contains("# tail"));
        assert!(!out.contains("-i=old"));
        assert!(!out.contains("-w=3000"));
        assert!(out.contains("-i=tap_eth1.ntop"));
        assert!(out.contains("-w=9000"));
        assert!(out.contains("-l=0"));
        let stripped = strip_ntop_conf(&out);
        assert!(!stripped.contains("-i="));
        assert!(stripped.contains("# head"));
    }

    // -- install gates ------------------------------------------------

    #[test]
    fn install_without_docker_is_an_explicit_error() {
        let runner = SharedRunner::default();
        runner.fail_on("docker info");
        let (_state, _ntop, apps) = fixture(runner, FakeRest::failing());
        let err = apps.handle(&remotevpn_install(), None).unwrap_err();
        assert!(err.contains("Docker runtime is not available"), "{err}");
        assert!(err.contains("edge_docker"), "{err}");
        assert!(apps.installed().unwrap().is_empty());
    }

    #[test]
    fn install_monitorntop_without_the_host_packages_is_an_explicit_error() {
        let runner = SharedRunner::default();
        runner.fail_on("dpkg");
        let (_state, _ntop, apps) = fixture(runner, FakeRest::failing());
        let request = json!({
            "entity": "agent", "message": "add-app-install",
            "params": { "name": "Monitor", "identifier": MONITORNTOP_ID,
                        "applicationParams": {} },
        });
        let err = apps.handle(&request, None).unwrap_err();
        assert!(err.contains("not provisioned on this host"), "{err}");
        assert!(err.contains("edge_ntop"), "{err}");
        assert!(apps.installed().unwrap().is_empty());
    }

    #[test]
    fn install_unknown_identifier_needs_an_image() {
        let (_state, _ntop, apps) = fixture(SharedRunner::default(), FakeRest::failing());
        let request = json!({
            "entity": "agent", "message": "add-app-install",
            "params": { "name": "Other", "identifier": "com.example.other",
                        "applicationParams": {} },
        });
        let err = apps.handle(&request, None).unwrap_err();
        assert!(err.contains("applicationParams.image"), "{err}");
        // With an image the same install succeeds.
        let mut with_image = request.clone();
        with_image["params"]["applicationParams"] = json!({ "image": "example/other:1" });
        apps.handle(&with_image, None).unwrap();
        let installed = apps.installed().unwrap();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].image.as_deref(), Some("example/other:1"));
        // And a repeat install is the idempotent no-op.
        apps.handle(&with_image, None).unwrap();
        assert_eq!(apps.installed().unwrap().len(), 1);
    }

    #[test]
    fn install_pulls_an_absent_image() {
        let runner = SharedRunner::default();
        runner.fail_on("image inspect");
        let (_state, _ntop, apps) = fixture(runner.clone(), FakeRest::failing());
        apps.handle(&remotevpn_install(), None).unwrap();
        assert_eq!(runner.calls_matching("docker pull kylemanna/openvpn"), 1);
        let installed = apps.installed().unwrap();
        assert_eq!(installed[0].image.as_deref(), Some(DEFAULT_REMOTEVPN_IMAGE));
    }

    // -- remotevpn lifecycle -------------------------------------------

    #[test]
    fn remotevpn_configure_generates_the_configuration() {
        let (state, _ntop, apps) = fixture(SharedRunner::default(), FakeRest::failing());
        let engine = engine_for(state.path());
        // The route snapshot reads the applied set.
        seed_applied(
            &engine,
            vec![
                json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:1", "type": "LAN", "addr": "192.168.10.1/24"}}),
            ],
        );
        apps.handle(&remotevpn_install(), Some(&engine)).unwrap();
        // The router is down: configure generates but
        // does not start.
        apps.handle(&remotevpn_config(), Some(&engine)).unwrap();
        let dir = apps.app_dir(REMOTEVPN_ID);
        let conf = fs::read_to_string(dir.join("server.conf")).unwrap();
        assert!(conf.contains("server 10.8.0.0 255.255.255.0"));
        assert!(conf.contains("client-connect /etc/openvpn/server/client-connect.sh"));
        for file in [
            "ca.crt",
            "server.crt",
            "server.key",
            "tc.key",
            "dh.pem",
            "auth.sh",
        ] {
            assert!(dir.join(file).exists(), "{file}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let key_mode = fs::metadata(dir.join("server.key"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(key_mode & 0o777, 0o600);
            let hook_mode = fs::metadata(dir.join("auth.sh"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(hook_mode & 0o111, 0o111);
        }
        let info: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("device-info.json")).unwrap())
                .unwrap();
        assert_eq!(info["machineId"], "test-machine");
        let routes = fs::read_to_string(dir.join("client-routes.txt")).unwrap();
        assert!(
            routes.contains("push \"route 192.168.10.0 255.255.255.0\""),
            "{routes}"
        );
        // A config without a required field names it.
        let mut broken = remotevpn_config();
        broken["params"]["applicationParams"]
            .as_object_mut()
            .unwrap()
            .remove("dhKey");
        let err = apps.handle(&broken, Some(&engine)).unwrap_err();
        assert!(err.contains("applicationParams.dhKey"), "{err}");
    }

    #[test]
    fn remotevpn_lifecycle_runs_the_container_and_the_wiring() {
        // The container never exists: inspect fails,
        // so starts take the `docker run` path.
        let runner = SharedRunner::default();
        runner.fail_on("docker inspect");
        let (state, _ntop, apps) = fixture(runner.clone(), FakeRest::failing());
        let engine = engine_for(state.path());
        engine.applier().set_router_running(true).unwrap();
        apps.handle(&remotevpn_install(), Some(&engine)).unwrap();
        apps.handle(&remotevpn_config(), Some(&engine)).unwrap();
        assert_eq!(runner.calls_matching("docker run"), 1);
        let run_call = runner
            .joined_calls()
            .into_iter()
            .find(|call| call.contains("docker run"))
            .unwrap();
        assert!(run_call.contains("--network host"), "{run_call}");
        assert!(run_call.contains("--device /dev/net/tun"), "{run_call}");
        assert!(
            run_call.contains("reflexion-com_flexiwan_remotevpn"),
            "{run_call}"
        );
        assert!(
            run_call.contains("openvpn --config /etc/openvpn/server/server.conf"),
            "{run_call}"
        );
        // The VPP wiring is in the local store with the
        // VPN server address.
        let store = crate::localcfg::load(state.path()).unwrap();
        let wired = store
            .find("local-interface:app_com.flexiwan.remotevpn")
            .expect("the VPN tap is wired");
        assert_eq!(wired["params"]["addr"], "10.8.0.1/24");
        assert_eq!(wired["params"]["host_if_name"], "vpp_remotevpn");
        // Stop unwires; uninstall removes everything.
        apps.stop(REMOTEVPN_ID, Some(&engine)).unwrap();
        let store = crate::localcfg::load(state.path()).unwrap();
        assert!(store
            .find("local-interface:app_com.flexiwan.remotevpn")
            .is_none());
        let uninstall = json!({
            "entity": "agent", "message": "remove-app-install",
            "params": { "identifier": REMOTEVPN_ID },
        });
        apps.handle(&uninstall, Some(&engine)).unwrap();
        assert_eq!(runner.calls_matching("docker rm -f"), 1);
        assert!(apps.installed().unwrap().is_empty());
        assert!(!apps.app_dir(REMOTEVPN_ID).exists());
    }

    #[test]
    fn remotevpn_restart_and_stop_use_the_existing_container() {
        let runner = SharedRunner::default();
        runner.respond(
            ".State.Running",
            CmdOutput {
                stdout: "true\n".to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        let (state, _ntop, apps) = fixture(runner.clone(), FakeRest::failing());
        let engine = engine_for(state.path());
        engine.applier().set_router_running(true).unwrap();
        apps.handle(&remotevpn_install(), Some(&engine)).unwrap();
        apps.handle(&remotevpn_config(), Some(&engine)).unwrap();
        // The container exists and runs: configure's
        // restart semantics restart it, never re-run it.
        assert_eq!(runner.calls_matching("docker restart"), 1);
        assert_eq!(runner.calls_matching("docker run"), 0);
        apps.stop(REMOTEVPN_ID, Some(&engine)).unwrap();
        assert_eq!(runner.calls_matching("docker stop"), 1);
        // The explicit stop is recorded.
        assert!(apps.installed().unwrap()[0].stopped);
    }

    // -- monitorntop lifecycle ------------------------------------------

    fn monitorntop_install() -> Value {
        json!({
            "entity": "agent", "message": "add-app-install",
            "params": { "name": "Monitor NTOP", "identifier": MONITORNTOP_ID,
                        "applicationParams": {} },
        })
    }

    fn monitorntop_config() -> Value {
        json!({
            "entity": "agent", "message": "add-app-config",
            "params": {
                "name": "Monitor NTOP", "identifier": MONITORNTOP_ID,
                "applicationParams": {
                    "interfaces": [
                        { "ifName": "eth1", "ifType": "lan",
                          "devId": "pci:0000:00:08.0" }
                    ],
                    "serverPort": "9000",
                    "affinity": 0,
                },
            },
        })
    }

    fn active_runner() -> SharedRunner {
        let runner = SharedRunner::default();
        runner.respond(
            "is-active",
            CmdOutput {
                stdout: "active\n".to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        runner
    }

    #[test]
    fn monitorntop_lifecycle_wires_taps_and_manages_the_service() {
        let runner = active_runner();
        let (state, ntop, apps) = fixture(runner.clone(), FakeRest::failing());
        let engine = engine_for(state.path());
        engine.applier().set_router_running(true).unwrap();
        // The mirrored interface is a backend interface
        // of the applied set, as on a real device.
        seed_applied(
            &engine,
            vec![
                json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""}}),
            ],
        );
        apps.handle(&monitorntop_install(), Some(&engine)).unwrap();
        let notes = apps
            .configure(&monitorntop_config()["params"], Some(&engine))
            .unwrap();
        // The service was (re)started and the missing
        // PF_RING module was noted, not failed over.
        assert_eq!(runner.calls_matching("systemctl restart ntopng"), 1);
        assert!(
            notes.iter().any(|note| note.contains("pf_ring")),
            "{notes:?}"
        );
        // ntopng.conf: the tap is the listen interface.
        let conf = fs::read_to_string(ntop.path().join("ntopng.conf")).unwrap();
        assert!(conf.contains("-i=tap_eth1.ntop"), "{conf}");
        assert!(conf.contains("-w=9000"), "{conf}");
        assert!(conf.contains("# keep this line"), "{conf}");
        assert!(!conf.contains("-i=eth0"), "{conf}");
        // The wiring is in the local store.
        let store = crate::localcfg::load(state.path()).unwrap();
        assert!(store
            .find("local-interface:app_com.flexiwan.monitorntop_eth1")
            .is_some());
        assert!(store.find("local-span:pci:0000:00:08.0").is_some());
        // Stop: service stopped, wiring removed.
        apps.stop(MONITORNTOP_ID, Some(&engine)).unwrap();
        assert_eq!(runner.calls_matching("systemctl stop ntopng"), 1);
        let store = crate::localcfg::load(state.path()).unwrap();
        assert!(store
            .find("local-interface:app_com.flexiwan.monitorntop_eth1")
            .is_none());
        assert!(store.find("local-span:pci:0000:00:08.0").is_none());
        // Uninstall: agent state removed, packages kept.
        let uninstall = json!({
            "entity": "agent", "message": "remove-app-install",
            "params": { "identifier": MONITORNTOP_ID },
        });
        apps.handle(&uninstall, Some(&engine)).unwrap();
        assert!(apps.installed().unwrap().is_empty());
        assert!(!ntop.path().join("ntopng_db.json").exists());
        let conf = fs::read_to_string(ntop.path().join("ntopng.conf")).unwrap();
        assert!(!conf.contains("-i="), "{conf}");
        assert!(conf.contains("# keep this line"), "{conf}");
    }

    #[test]
    fn monitorntop_password_goes_through_the_rest_seam() {
        use super::test_support::SharedRest;
        let rest = SharedRest::answering(json!({}));
        let (state, _ntop, apps) = fixture(active_runner(), rest.clone());
        let engine = engine_for(state.path());
        apps.handle(&monitorntop_install(), Some(&engine)).unwrap();
        let mut config = monitorntop_config();
        config["params"]["applicationParams"]["adminPassword"] = json!("s3cret");
        apps.handle(&config, Some(&engine)).unwrap();
        let calls = rest.calls();
        assert!(
            calls.iter().any(|(method, url)| {
                method == "POST" && url.contains("lua/rest/v2/edit/ntopng/user.lua")
            }),
            "{calls:?}"
        );

        let rest = FakeRest::failing();
        let (state, _ntop, apps) = fixture(active_runner(), rest);
        let engine = engine_for(state.path());
        apps.handle(&monitorntop_install(), Some(&engine)).unwrap();
        let err = apps.handle(&config, Some(&engine)).unwrap_err();
        assert!(
            err.contains("unable to set the ntopng admin password"),
            "{err}"
        );
    }

    // -- exec-app-action --------------------------------------------------

    #[test]
    fn exec_action_proxies_monitorntop_only() {
        use super::test_support::SharedRest;
        let rest = SharedRest::answering(json!({ "flows": [1, 2] }));
        let (_state, _ntop, apps) = fixture(SharedRunner::default(), rest.clone());
        apps.handle(&monitorntop_install(), None).unwrap();
        let action = json!({
            "entity": "agent", "message": "exec-app-action",
            "params": {
                "identifier": MONITORNTOP_ID,
                "applicationApi": "get_active_flows",
                "applicationQueries": {},
            },
        });
        let reply = apps.handle(&action, None).unwrap();
        assert_eq!(reply, json!({ "flows": [1, 2] }));
        let calls = rest.calls();
        assert!(
            calls.iter().any(|(method, url)| {
                method == "GET" && url.contains("lua/rest/v2/get/flow/active.lua")
            }),
            "{calls:?}"
        );
        let mut unknown = action.clone();
        unknown["params"]["applicationApi"] = json!("nope");
        assert_eq!(apps.handle(&unknown, None).unwrap_err(), "API not found");
        // remotevpn implements no application API.
        apps.handle(&remotevpn_install(), None).unwrap();
        let mut vpn_action = action.clone();
        vpn_action["params"]["identifier"] = json!(REMOTEVPN_ID);
        let err = apps.handle(&vpn_action, None).unwrap_err();
        assert!(err.contains("implements no application API"), "{err}");
        // And an uninstalled application is an error.
        let mut missing = action.clone();
        missing["params"]["identifier"] = json!("com.example.absent");
        assert!(apps.handle(&missing, None).is_err());
    }

    #[test]
    fn stats_report_installed_applications() {
        let runner = SharedRunner::default();
        runner.respond(
            ".State.Running",
            CmdOutput {
                stdout: "true\n".to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        let (_state, _ntop, apps) = fixture(runner, FakeRest::failing());
        apps.handle(&remotevpn_install(), None).unwrap();
        let dir = apps.app_dir(REMOTEVPN_ID);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("openvpn-status.log"),
            "OpenVPN CLIENT LIST\nUpdated,x\nCommon Name,Real Address,Bytes Received,Bytes Sent,Connected Since\nalice@example.com,192.0.2.5:51194,10,20,2026-12-09 00:00:00\nROUTING TABLE\nVirtual Address,Common Name,Real Address,Last Ref\n10.8.0.2,alice@example.com,192.0.2.5:51194,2026-12-09 00:00:00\nGLOBAL STATS\n",
        )
        .unwrap();
        let stats = apps.stats();
        assert_eq!(stats[REMOTEVPN_ID]["running"], true);
        assert_eq!(
            stats[REMOTEVPN_ID]["statistics"]["clients"]["alice@example.com192.0.2.5:51194"]
                ["Virtual Address"],
            "10.8.0.2"
        );
    }
}
