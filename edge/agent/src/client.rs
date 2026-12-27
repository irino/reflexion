// SPDX-License-Identifier: AGPL-3.0-or-later
//! The management-channel client: HTTP registration and the
//! WebSocket run loop.

use crate::config::{AgentConfig, Identity};
use crate::protocol::{package_response, parse_request, Request};
use crate::sync::{SyncEngine, SyncReport};
use crate::sysinfo;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

/// The agent's User-Agent product token. The backend requires a
/// `User-Agent: <name>/<version>` header on the channel handshake
/// and checks the version against its agent-API compatibility
/// window, so the version presented here is the *protocol*
/// version ([`crate::PROTOCOL_VERSION`]), not the crate version.
pub fn user_agent() -> String {
    format!("reflexion-agent/{}", crate::PROTOCOL_VERSION)
}

/// The placeholder interface pair sent when a host has no
/// interface with a usable devId (and by the load simulator,
/// whose devices must not claim the host's real NICs). The
/// pair is shaped to pass the backend's registration gates
/// (a non-empty interface array with valid `pci:` devIds).
fn placeholder_interfaces() -> Vec<Value> {
    vec![
        json!({ "devId": "pci:0000:00:00.00", "name": "dummy0", "driver": "dummy" }),
        json!({ "devId": "pci:0000:00:01.00", "name": "dummy1", "driver": "dummy" }),
    ]
}

/// The interfaces of `interfaces` that registration may
/// report: everything except the loopback and interfaces
/// without a devId (the original agent skips those entirely),
/// deduplicated by devId, first occurrence wins.
fn usable_interfaces(interfaces: &[sysinfo::InterfaceInfo]) -> Vec<&sysinfo::InterfaceInfo> {
    let mut seen: HashSet<&str> = HashSet::new();
    interfaces
        .iter()
        .filter(|iface| iface.name != "lo")
        .filter(|iface| iface.dev_id.is_some())
        .filter(|iface| seen.insert(iface.dev_id.as_deref().unwrap_or_default()))
        .collect()
}

/// The `link` value reported for one interface: the
/// operstate when it is a real link state, else empty.
fn link_of(iface: &sysinfo::InterfaceInfo) -> &str {
    match iface.operstate.as_str() {
        "up" | "down" => &iface.operstate,
        _ => "",
    }
}

/// Splits one CIDR address ("192.168.1.1/24") into
/// (address, prefix-length-as-string).
fn split_cidr(cidr: &str) -> Option<(&str, &str)> {
    cidr.split_once('/')
}

/// Default-route gateways by interface name, parsed from
/// `/proc/net/route` content (the kernel's IPv4 table; the
/// gateway column is little-endian hex). The lowest-metric
/// default route per interface wins. The backend classifies
/// an interface with a gateway as WAN at registration, as
/// the fork does, so the report must carry it.
fn default_gateways(route_table: &str) -> std::collections::HashMap<String, String> {
    let mut best: std::collections::HashMap<String, (u64, String)> =
        std::collections::HashMap::new();
    for line in route_table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 8 || fields[1] != "00000000" || fields[2] == "00000000" {
            continue;
        }
        let Ok(raw) = u32::from_str_radix(fields[2], 16) else {
            continue;
        };
        let gateway = std::net::Ipv4Addr::from(raw.to_le_bytes()).to_string();
        let metric: u64 = fields[6].parse().unwrap_or(u64::MAX);
        let entry = best
            .entry(fields[0].to_string())
            .or_insert((u64::MAX, String::new()));
        if metric < entry.0 {
            *entry = (metric, gateway);
        }
    }
    best.into_iter().map(|(name, (_, gw))| (name, gw)).collect()
}

fn probe_default_gateways() -> std::collections::HashMap<String, String> {
    std::fs::read_to_string("/proc/net/route")
        .map(|table| default_gateways(&table))
        .unwrap_or_default()
}

/// One inventory entry per usable interface, in the
/// registration shape: `devId`, `name`, `driver`, `MAC`,
/// `mtu`, `link`, the first IPv4 and IPv6 CIDRs split into
/// address/mask fields, a `deviceType` of `vlan` for VLAN
/// devIds (`dpdk` otherwise), and the default-route
/// `gateway` when the interface carries one. Shared by
/// registration and the `get-device-info` report so the
/// backend's stored record and the live inventory cannot
/// diverge in shape (Phase 6 finding F1).
fn inventory_entries(
    interfaces: &[sysinfo::InterfaceInfo],
    gateways: &std::collections::HashMap<String, String>,
) -> Vec<Value> {
    let mut entries = Vec::new();
    for iface in usable_interfaces(interfaces) {
        let dev_id = iface.dev_id.as_deref().unwrap_or_default();
        let mut entry = json!({
            "devId": dev_id,
            "name": iface.name,
            "driver": iface.driver.as_deref().unwrap_or(""),
            "MAC": iface.mac,
            "mtu": iface.mtu,
            "link": link_of(iface),
            "deviceType": if dev_id.starts_with("vlan.") { "vlan" } else { "dpdk" },
        });
        if let Some(gateway) = gateways.get(&iface.name) {
            entry["gateway"] = json!(gateway);
        }
        let mut ipv4: Option<(&str, &str)> = None;
        let mut ipv6: Option<(&str, &str)> = None;
        for cidr in &iface.addresses {
            let Some((address, prefix)) = split_cidr(cidr) else {
                continue;
            };
            let Ok(parsed) = address.parse::<std::net::IpAddr>() else {
                continue;
            };
            if parsed.is_ipv4() {
                if ipv4.is_none() {
                    ipv4 = Some((address, prefix));
                }
            } else if ipv6.is_none() {
                ipv6 = Some((address, prefix));
            }
        }
        if let Some((address, prefix)) = ipv4 {
            entry["IPv4"] = json!(address);
            entry["IPv4Mask"] = json!(prefix);
        }
        if let Some((address, prefix)) = ipv6 {
            entry["IPv6"] = json!(address);
            entry["IPv6Mask"] = json!(prefix);
        }
        entries.push(entry);
    }
    entries
}

/// Builds the registration payload's `interfaces` JSON
/// string and `ip_list` from an interface inventory.
/// Returns `(interfaces, ip_list, used_fallback)`.
///
/// `ip_list` is the surviving interfaces' distinct IPv4
/// addresses in order (at most four), falling back to their
/// IPv6 addresses, then to `127.0.0.1`. When no interface
/// is usable the placeholder pair is returned with
/// `used_fallback` set; the list is never padded.
#[cfg(test)]
fn registration_interfaces(interfaces: &[sysinfo::InterfaceInfo]) -> (String, String, bool) {
    registration_interfaces_with_gateways(interfaces, &std::collections::HashMap::new())
}

fn registration_interfaces_with_gateways(
    interfaces: &[sysinfo::InterfaceInfo],
    gateways: &std::collections::HashMap<String, String>,
) -> (String, String, bool) {
    let usable = usable_interfaces(interfaces);
    if usable.is_empty() {
        return (
            Value::Array(placeholder_interfaces()).to_string(),
            "127.0.0.1".to_string(),
            true,
        );
    }
    let entries = inventory_entries(interfaces, gateways);
    let mut ipv4_list: Vec<String> = Vec::new();
    let mut ipv6_list: Vec<String> = Vec::new();
    for iface in &usable {
        for cidr in &iface.addresses {
            let Some((address, _prefix)) = split_cidr(cidr) else {
                continue;
            };
            let Ok(parsed) = address.parse::<std::net::IpAddr>() else {
                continue;
            };
            let list = if parsed.is_ipv4() {
                &mut ipv4_list
            } else {
                &mut ipv6_list
            };
            if list.len() < 4 && !list.iter().any(|a| a == address) {
                list.push(address.to_string());
            }
        }
    }
    let ip_list = if !ipv4_list.is_empty() {
        ipv4_list.join(", ")
    } else if !ipv6_list.is_empty() {
        ipv6_list.join(", ")
    } else {
        "127.0.0.1".to_string()
    };
    (Value::Array(entries).to_string(), ip_list, false)
}

/// Probes the host's interface inventory the way the local
/// UI does (`ip -json addr` merged over `/sys/class/net`).
fn probe_interfaces() -> Vec<sysinfo::InterfaceInfo> {
    let ip_json = sysinfo::ip_addr_json();
    sysinfo::gather_interfaces(Path::new("/sys/class/net"), ip_json.as_ref())
}

/// The full inventory the channel reports for this device
/// (`get-device-info`): the usable probed inventory in the
/// registration entry shape, or the placeholder pair when
/// the fallback applies. The backend merges this into the
/// stored device record, replacing placeholder interfaces
/// with the real NICs (Phase 6 finding F1).
fn channel_inventory() -> Vec<Value> {
    let inventory = probe_interfaces();
    if usable_interfaces(&inventory).is_empty() {
        return placeholder_interfaces();
    }
    inventory_entries(&inventory, &probe_default_gateways())
}

/// The interfaces the channel reports for statistics
/// (`get-device-stats`): the usable probed inventory as
/// `(devId, name, link)` triples, or the placeholder pair
/// when the fallback applies, so the channel never
/// contradicts the registration payload.
fn channel_interfaces() -> Vec<(String, String, String)> {
    let inventory = probe_interfaces();
    let usable = usable_interfaces(&inventory);
    if usable.is_empty() {
        return placeholder_interfaces()
            .iter()
            .map(|entry| {
                (
                    entry["devId"].as_str().unwrap_or_default().to_string(),
                    entry["name"].as_str().unwrap_or_default().to_string(),
                    "up".to_string(),
                )
            })
            .collect();
    }
    usable
        .iter()
        .map(|iface| {
            (
                iface.dev_id.clone().unwrap_or_default(),
                iface.name.clone(),
                link_of(iface).to_string(),
            )
        })
        .collect()
}

/// Registers this device with the management server
/// (`POST /api/connect/register`) using an organization registration
/// token and returns the persisted identity.
///
/// The request mirrors `backend/routes/connect.js`: `interfaces`
/// travels as a JSON *string* and must be a non-empty array.
/// The interface `devId` values are validated server-side
/// (PCI / USB / VLAN forms); the payload carries the host's
/// real inventory from `registration_interfaces` — the
/// placeholder pair is sent only when the host has no
/// interface with a usable devId.
pub async fn register(
    config: &AgentConfig,
    registration_token: &str,
) -> Result<Identity, Box<dyn std::error::Error + Send + Sync>> {
    register_with_machine_id(config, registration_token, None).await
}

/// [`register`] with an explicit machine id instead of the
/// host's. The load simulator registers many devices from one
/// host, each with its own id (and its own state directory, via
/// `config`), which the host-derived id cannot express.
pub async fn register_with_machine_id(
    config: &AgentConfig,
    registration_token: &str,
    machine_id: Option<&str>,
) -> Result<Identity, Box<dyn std::error::Error + Send + Sync>> {
    register_with_inventory(
        config,
        registration_token,
        machine_id,
        probe_interfaces(),
        true,
    )
    .await
}

/// [`register_with_machine_id`] for the load simulator:
/// simulated devices register with the placeholder pair,
/// never the host's real NICs, and without the fallback
/// warning (the placeholder is the intent, not a defect).
pub async fn register_simulated(
    config: &AgentConfig,
    registration_token: &str,
    machine_id: &str,
) -> Result<Identity, Box<dyn std::error::Error + Send + Sync>> {
    register_with_inventory(
        config,
        registration_token,
        Some(machine_id),
        Vec::new(),
        false,
    )
    .await
}

/// The shared registration path: builds the payload from
/// `inventory` and posts it. `warn_on_fallback` controls the
/// placeholder warning (real registrations warn; the
/// simulator's intentional placeholder does not).
async fn register_with_inventory(
    config: &AgentConfig,
    registration_token: &str,
    machine_id: Option<&str>,
    inventory: Vec<sysinfo::InterfaceInfo>,
    warn_on_fallback: bool,
) -> Result<Identity, Box<dyn std::error::Error + Send + Sync>> {
    let machine_id = match machine_id {
        Some(id) => id.to_string(),
        None => config.machine_id()?,
    };
    let (interfaces, ip_list, used_fallback) =
        registration_interfaces_with_gateways(&inventory, &probe_default_gateways());
    if used_fallback && warn_on_fallback {
        eprintln!(
            "warning: no interfaces with a usable devId found; \
             registering with placeholder interfaces"
        );
    }
    let body = json!({
        "token": registration_token,
        "machine_id": machine_id,
        "machine_name": config.machine_name,
        "ip_list": ip_list,
        "interfaces": interfaces,
        // The registration-time version check reads
        // `agent_version` (newer field name; the backend
        // normalizes it onto `fwagent_version`).
        "agent_version": crate::PROTOCOL_VERSION,
        "versions": { "agent": crate::PROTOCOL_VERSION },
    });
    let url = format!(
        "{}/api/connect/register",
        config.server.trim_end_matches('/')
    );
    let response = reqwest::Client::new()
        .post(&url)
        .header("User-Agent", user_agent())
        .json(&body)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        return Err(format!("registration failed: {status}: {text}").into());
    }
    let identity: Identity = response.json().await?;
    identity.store(&config.state_dir)?;
    Ok(identity)
}

/// The error [`run`] returns when the connection was dropped
/// because local control stopped it (`reflexion-agent stop` —
/// see [`crate::control`]). Callers compare against this to
/// idle instead of reconnecting.
pub const STOPPED_BY_CONTROL: &str = "connection stopped by local control";

/// The error [`run`] returns after a device-token rotation
/// (F10) was persisted: the channel authenticated with the
/// old token must drop so the caller reconnects with the
/// new identity from disk. Callers compare against this to
/// reload the identity and reconnect without backoff.
pub const TOKEN_ROTATED: &str = "device token rotated; reconnect with the new identity";

/// The daemon-configuration knobs that reach the channel
/// (AG-07, from [`crate::daemonconf`]): the pacing between
/// the chunk frames of a large response
/// (`agent.message_transmission.delay_between_chunks`) and
/// the request verbs answered without processing
/// (debug conf `agent.requests.ignored`). The defaults are
/// the historical behaviour: no pacing, nothing ignored.
#[derive(Debug, Clone, Default)]
pub struct ChannelSettings {
    /// Pause inserted between the frames of a chunked
    /// response (zero = send back to back).
    pub chunk_delay: std::time::Duration,
    /// Verbs answered `ok: 1` without being processed,
    /// checked where requests arrive (this loop and the
    /// local injection inbox), as the original checks
    /// them in its receive loop.
    pub ignored_requests: Vec<String>,
    /// The connection-recovery watchdog's settings
    /// (AG-10): when present and enabled, each connection
    /// attempt's outcome is fed to the watchdog persisted
    /// in the state directory, and a rollback it decides
    /// on is executed through the sync engine before the
    /// connection error is returned. Absent (the
    /// [`run`] entry, the simulator) means no watchdog,
    /// the historical behaviour.
    pub recovery: Option<crate::recovery::ConnectionWatchdogSettings>,
}

impl ChannelSettings {
    /// Whether this request's verb is on the ignored
    /// list: such requests are answered `ok: 1` without
    /// being processed, the original's debug feature.
    pub fn is_ignored(&self, request: &Request) -> bool {
        request
            .message()
            .is_some_and(|verb| self.ignored_requests.iter().any(|v| v == verb))
    }
}

/// Runs the channel loop until the connection drops: answers
/// backend requests (applying configurations through `applier`,
/// serving the `get-device-stats` polls). The protocol has no
/// device-initiated traffic — the backend polls for statistics
/// and ignores unsolicited frames — so the loop only responds.
///
/// When `stop_flag` is given, its appearance on disk (the
/// `reflexion-agent stop` mechanism) drops the connection and
/// returns [`STOPPED_BY_CONTROL`]; the flag is polled once a
/// second, which bounds how long a `stop` takes to land.
///
/// Returns the connection error so the caller can reconnect with
/// backoff.
pub async fn run(
    config: &AgentConfig,
    identity: &Identity,
    engine: &SyncEngine,
    broker_override: Option<&str>,
    stop_flag: Option<&std::path::Path>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_with_settings(
        config,
        identity,
        engine,
        broker_override,
        stop_flag,
        &ChannelSettings::default(),
    )
    .await
}

/// [`run`] with the daemon configuration's channel
/// settings applied (see [`ChannelSettings`]). `run`
/// itself keeps its historical signature — the backend's
/// end-to-end tests and the load simulator call it with
/// the defaults.
#[allow(clippy::too_many_arguments)]
pub async fn run_with_settings(
    config: &AgentConfig,
    identity: &Identity,
    engine: &SyncEngine,
    broker_override: Option<&str>,
    stop_flag: Option<&std::path::Path>,
    settings: &ChannelSettings,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let machine_id = config.machine_id()?;
    // The broker address returned at registration is either a
    // bare host:port (production: the channel is wss) or a full
    // ws:// / wss:// base URL. An explicit override wins — in
    // development setups the channel may live on a different
    // listener than the one registration advertised (the Node
    // backend in its development profile serves the channel
    // over plain ws on its HTTP port).
    let broker = broker_override.unwrap_or(&identity.server);
    let base = if broker.contains("://") {
        broker.trim_end_matches('/').to_string()
    } else {
        format!("wss://{broker}")
    };
    let url = format!("{base}/{machine_id}?token={}", identity.device_token);
    let mut request = url.into_client_request()?;
    request
        .headers_mut()
        .insert("User-Agent", user_agent().parse()?);
    // The backend's connection handler builds the request URL
    // from the Origin header and throws for non-browser clients
    // that omit it (live-verified against the fork: without an
    // Origin header the upgraded socket is closed with a stray
    // HTTP 401). Send the broker's own origin, as a browser
    // connecting to the management UI would.
    let origin = base
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    request.headers_mut().insert("Origin", origin.parse()?);
    let (mut socket, _response) = match tokio_tungstenite::connect_async(request).await {
        Ok(pair) => {
            feed_connection_outcome(config, engine, settings, true);
            pair
        }
        Err(err) => {
            feed_connection_outcome(config, engine, settings, false);
            return Err(err.into());
        }
    };
    // The applications subsystem (AG-06) lives beside
    // the sync engine over the same state directory.
    // On channel entry, applications that were running
    // with the router are reconciled (the original
    // starts its applications with its daemon and its
    // watchdog revives them); failures are reported,
    // never fatal to the channel.
    let apps = crate::applications::Applications::new(&config.state_dir).with_device_info(json!({
        "machineId": machine_id,
        "agentVersion": crate::PROTOCOL_VERSION,
    }));
    if engine.applier().router_running() {
        for line in apps.start_all(Some(engine)) {
            eprintln!("applications: {line}");
        }
    }
    let mut last_stats_poll: Option<std::time::Instant> = None;
    let mut stop_watch = tokio::time::interval(std::time::Duration::from_secs(1));
    loop {
        let frame = if stop_flag.is_some() {
            tokio::select! {
                frame = socket.next() => frame,
                _ = stop_watch.tick() => {
                    if stop_flag.is_some_and(|path| path.exists()) {
                        return Err(STOPPED_BY_CONTROL.into());
                    }
                    continue;
                }
            }
        } else {
            socket.next().await
        };
        let Some(frame) = frame else {
            return Err("channel closed by the server".into());
        };
        match frame {
            Ok(Message::Text(text)) => {
                if let Ok(request) = parse_request(&text) {
                    let now = std::time::Instant::now();
                    let period = last_stats_poll
                        .map(|then| now.duration_since(then).as_secs())
                        .unwrap_or(0);
                    if request.message() == Some("get-device-stats") {
                        last_stats_poll = Some(now);
                    }
                    // The debug conf's ignored list: the
                    // request is answered ok without being
                    // processed, as the original's receive
                    // loop answers it (for sync-device the
                    // original also resets its configuration
                    // signature so the backend does not
                    // retry; this agent keeps no signature —
                    // its version record only advances when
                    // a sync actually runs).
                    let ignored = settings.is_ignored(&request);
                    let response = if ignored {
                        request.ok(json!({}))
                    } else {
                        handle_request_with_apps(&request, engine, period, &apps, &machine_id)
                    };
                    // F10: a persisted token rotation ends
                    // this channel once the acknowledgement
                    // is on the wire; the caller reloads
                    // the identity and reconnects with the
                    // new token, which is the backend's
                    // promotion signal.
                    let rotated = !ignored
                        && request.message() == Some("rotate-device-token")
                        && response.msg.ok == 1;
                    let frames = package_response(&response);
                    let paced = frames.len() > 1 && !settings.chunk_delay.is_zero();
                    for (index, frame) in frames.into_iter().enumerate() {
                        if paced && index > 0 {
                            tokio::time::sleep(settings.chunk_delay).await;
                        }
                        socket.send(Message::Text(frame.into())).await?;
                    }
                    if rotated {
                        return Err(TOKEN_ROTATED.into());
                    }
                }
            }
            Ok(Message::Close(_)) => return Err("channel closed by the server".into()),
            Err(err) => return Err(err.into()),
            _ => {}
        }
    }
}

/// Feeds one connection attempt's outcome to the
/// connection-recovery watchdog (AG-10, see
/// [`crate::recovery`]), when the daemon configuration
/// enables it. The original's connection loop reports
/// every attempt the same way. The watchdog record is
/// re-read from the state directory on every feed and
/// persisted on every transition, so the CLI's operator
/// stop (which edits the same record) is authoritative
/// the moment it lands. A rollback the watchdog decides
/// on is executed here — the channel is the one place
/// that knows the attempt failed and has the engine at
/// hand — through the sync engine, the only applier;
/// its outcome is logged, and the state machine judges
/// the rollback purely by the reconnect outcomes that
/// follow, as the original does.
fn feed_connection_outcome(
    config: &AgentConfig,
    engine: &SyncEngine,
    settings: &ChannelSettings,
    connected: bool,
) {
    let Some(watchdog_settings) = &settings.recovery else {
        return;
    };
    if !watchdog_settings.enabled {
        return;
    }
    let mut watchdog =
        crate::recovery::RecoveryWatchdog::load(&config.state_dir, watchdog_settings.clone());
    if connected {
        watchdog.on_connected();
    } else {
        let has_target = engine
            .applier()
            .previous_applied_state()
            .map(|state| state.is_some())
            .unwrap_or(false);
        let now = std::time::SystemTime::now();
        if watchdog.on_connect_failed(now, has_target)
            == crate::recovery::RecoveryAction::RollbackToPrevious
        {
            // Persist the armed episode before touching
            // the dataplane: a crash mid-rollback still
            // leaves an accurate record.
            if let Err(err) = watchdog.save(&config.state_dir) {
                eprintln!("connection watchdog: cannot persist its record: {err}");
            }
            let displaced = engine
                .applier()
                .applied_state()
                .ok()
                .flatten()
                .map(|state| state.requests);
            match engine.rollback_to_previous() {
                Ok(report) => {
                    eprintln!(
                        "connection watchdog: management connection lost after a \
                         configuration change; rolled back to the previous \
                         configuration (mode {})",
                        report.mode.as_str()
                    );
                    if let Some(displaced) = displaced {
                        watchdog.note_rollback_applied(displaced);
                    }
                }
                Err(err) => {
                    eprintln!(
                        "connection watchdog: rollback to the previous \
                         configuration failed: {err}"
                    );
                }
            }
        }
    }
    if let Err(err) = watchdog.save(&config.state_dir) {
        eprintln!("connection watchdog: cannot persist its record: {err}");
    }
}

/// Runs the application requests partitioned out of
/// a channel message (a sync set, an aggregation)
/// through the applications subsystem, in order.
fn run_app_requests(
    apps: &crate::applications::Applications,
    requests: &[Value],
    engine: &SyncEngine,
) -> Result<(), String> {
    for request in requests {
        apps.handle(request, Some(engine))?;
    }
    Ok(())
}

/// The wire shape of a [`SyncReport`] in job replies.
fn sync_report_json(report: &SyncReport) -> Value {
    json!({
        "mode": report.mode.as_str(),
        "added": report.added,
        "removed": report.removed,
        "modified": report.modified,
        "recovered": report.recovered,
        // F81: disclosure notes ride the apply response;
        // before this they existed only in plan text and
        // no apply ever surfaced them.
        "notes": report.notes,
    })
}

/// Answers one backend request, dispatched on the payload's
/// `{entity, message}` pair (see [`crate::protocol`]):
///
/// - `agent/get-device-stats` — one stat entry in the shape the
///   backend's validator requires (`ok`, `period`, `utc`, plus
///   the dummy router's state; the link monitor's published
///   state rides as `wan_monitoring`, ED-15, and the healing
///   engine's state as `healing`, ED-17).
/// - `agent/sync-device` — the params carry the desired
///   `requests` array (and optionally `type: "full-sync"`);
///   the sync engine converges the dataplane to it and the
///   configuration record advances under a local version
///   counter (the Node flow identifies configurations by hash,
///   the applier by version). Since patch 84 a management
///   apply carries the generated request set (Phase 6
///   finding F1); a params object without `requests` is a
///   legacy apply record (`{version, device, interfaces}`),
///   stored as the last-pushed configuration without touching
///   the data plane.
/// - `agent/start-router` / `agent/stop-router` — toggles the
///   dummy router state (and fires the applications'
///   router hooks).
/// - the application verbs (`add-app-install` and family,
///   AG-06) go to the applications subsystem beside the
///   engine; a sync set's application requests are
///   partitioned out and run after the convergence, and an
///   `agent/aggregated` message dispatches its
///   sub-requests through this same handler in order.
/// - the per-resource `add-*` / `remove-*` / `modify-*` verbs
///   are folded into the applied request set by the sync
///   engine; anything else is answered `ok: 0`, and the job
///   layer treats non-1 as failure, which is the truth.
///
/// This entry is the engine-only dispatch: it builds the
/// default applications manager over the engine's state
/// directory. The channel loop threads its own manager
/// (with the daemon's device info) through
/// `handle_request_with_apps`; this entry is the handler
/// tests' and the local injection inbox's (AG-07: the
/// inbox watcher dispatches dropped request sets through
/// exactly this, so an injected job takes the same path
/// as a backend job).
pub fn handle_request(
    request: &Request,
    engine: &SyncEngine,
    stats_period_secs: u64,
) -> crate::protocol::Response {
    let apps = crate::applications::Applications::new(engine.applier().state_dir());
    let machine_id =
        crate::config::resolve_machine_id(engine.applier().state_dir(), None).unwrap_or_default();
    handle_request_with_apps(request, engine, stats_period_secs, &apps, &machine_id)
}

fn handle_request_with_apps(
    request: &Request,
    engine: &SyncEngine,
    stats_period_secs: u64,
    apps: &crate::applications::Applications,
    machine_id: &str,
) -> crate::protocol::Response {
    let applier = engine.applier();
    match (request.entity(), request.message()) {
        (Some("agent"), Some("aggregated")) => {
            // The backend wraps a multi-task job into
            // one aggregated message (an application
            // install is two tasks); the original
            // splits it by API and runs each request.
            // Here each sub-request goes through this
            // same dispatch, in order, and the first
            // failure answers the whole job. Unlike the
            // original, a failure does not roll back
            // the sub-requests that already ran — the
            // application lifecycle has no revert
            // (recorded in the design document).
            let Some(list) = request
                .params()
                .and_then(|params| params.get("requests"))
                .and_then(Value::as_array)
            else {
                return request.err("aggregated request without a requests array");
            };
            for sub in list {
                let sub_request = crate::protocol::Request {
                    seq: request.seq.clone(),
                    msg: sub.clone(),
                    host_id: None,
                    jobid: None,
                };
                let response =
                    handle_request_with_apps(&sub_request, engine, stats_period_secs, apps, machine_id);
                if response.msg.ok != 1 {
                    return response;
                }
            }
            request.ok(json!({}))
        }
        (Some("agent"), Some("get-device-info")) => {
            // Sent by the backend immediately after the channel
            // opens. The response is validated against a Joi
            // schema: `device` is the device software version
            // (X.Y.Z), `components` carries a semver `version`
            // per component, and `network.interfaces` reports
            // the interfaces the device knows about. An empty
            // `reconfig` hash means "no local config change".
            let link_state = crate::linkmonitor::load_link_state(applier.state_dir());
            let reported: Vec<Value> = channel_inventory()
                .into_iter()
                .map(|mut iface| {
                    let dev_id = iface
                        .get("devId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    // Link monitoring (ED-15): the
                    // per-interface `internetAccess` the
                    // fork backend normalises to yes/no
                    // on the device record, present only
                    // for interfaces the monitor reports
                    // on (undefined otherwise, as there).
                    if let Some(report) = link_state.get(dev_id.as_str()) {
                        iface["internetAccess"] = json!(report.connected);
                    }
                    iface
                })
                .collect();
            // OP-09 health proof: answering the backend's
            // post-connect poll is what commits a pending
            // self-upgrade (see crate::upgrade).
            crate::upgrade::note_connected(
                applier.state_dir(),
                env!("CARGO_PKG_VERSION"),
            );
            let info = json!({
                "device": crate::PROTOCOL_VERSION,
                // The reflexion (lockstep) version beside the
                // presented protocol version: upgrade
                // instructions target this number.
                "reflexionVersion": env!("CARGO_PKG_VERSION"),
                "components": {
                    "agent": { "version": crate::PROTOCOL_VERSION },
                    "router": { "version": crate::PROTOCOL_VERSION },
                    "vpp": { "version": crate::PROTOCOL_VERSION },
                    "frr": { "version": crate::PROTOCOL_VERSION },
                },
                "network": { "interfaces": reported },
                "reconfig": "",
            });
            request.ok(info)
        }
        (Some("agent"), Some("get-device-stats")) => {
            // Real counters (F7): the applied plan names
            // each reported interface/tunnel and the
            // device carrying its counters; the target
            // reads them (VPP `show interface`, kernel
            // sysfs) and the reply carries per-period
            // deltas in the original's wire shape (see
            // `crate::stats`). `stats` must always be
            // present (possibly empty): the backend's
            // updateUserDeviceStats calls
            // Object.keys(entry.stats) unconditionally
            // and the whole poll round fails without it
            // (live-verified).
            let state_dir = applier.state_dir();
            let mut wanted = applier
                .applied_state()
                .ok()
                .flatten()
                .map(|state| state.plan.stat_interfaces)
                .unwrap_or_default();
            if wanted.is_empty() && !engine.dataplane().uses_vpp() {
                // Nothing applied yet on a kernel-family
                // plane: the physical inventory's kernel
                // counters are still real and reportable,
                // keyed by devId as the original keys
                // them. (On VPP planes the NICs belong to
                // VPP; without a plan there is no honest
                // counter source, so the objects stay
                // empty until the first sync.)
                wanted = channel_interfaces()
                    .into_iter()
                    .filter(|(dev_id, _name, _link)| !dev_id.is_empty())
                    .map(|(dev_id, name, _link)| crate::edge::StatInterface {
                        key: dev_id,
                        tunnel: false,
                        device: name,
                        kernel: true,
                    })
                    .collect();
            }
            let current = engine.interface_counters(&wanted);
            let previous = crate::stats::load_previous(state_dir);
            let now = unix_now();
            let quality = crate::monitor::load_quality_state(state_dir);
            let (stats, tunnel_stats, next) =
                crate::stats::build_stats_objects(&wanted, &current, &previous, &quality, now);
            if let Err(err) = crate::stats::save_previous(state_dir, &next) {
                eprintln!("statistics: {err}");
            }
            let period = crate::stats::sample_period_secs(
                &previous,
                now.saturating_mul(1000),
                stats_period_secs,
            );
            let mut entry = json!({
                "ok": 1,
                "period": period,
                "utc": now,
                "running": applier.router_running(),
                "state": if applier.router_running() { "running" } else { "stopped" },
                "stats": stats,
                "application_stats": apps.stats(),
                "tunnel_stats": tunnel_stats,
            });
            // Link monitoring (ED-15): the monitor
            // thread's published state, in the
            // `wan_monitoring` shape the fork backend's
            // stats validator defines (keyed by device
            // id: {ifname, rtt, drop_rate, connected}).
            // The field is optional in that schema, so
            // it rides only once the monitor has state.
            let link_state = crate::linkmonitor::load_link_state(applier.state_dir());
            if !link_state.is_empty() {
                entry["wan_monitoring"] = serde_json::to_value(&link_state).unwrap_or(Value::Null);
            }
            // Healing (ED-17): the healing engine's
            // persisted state — per-policy runtimes
            // and the audit log — so an operator can
            // see what the automation did and why.
            // A reflexion-side field (the original's
            // healing is backend automation and has no
            // device stats shape); it rides only once
            // the engine has state, like
            // `wan_monitoring` above.
            let healing_state = crate::healing::load_healing_state(applier.state_dir());
            if !healing_state.policies.is_empty() || !healing_state.events.is_empty() {
                entry["healing"] = serde_json::to_value(&healing_state).unwrap_or(Value::Null);
            }
            // OP-09: the self-upgrade audit record (attempts,
            // refusals, rollbacks, commits) rides the stats
            // reply once any instruction has been seen, so
            // the backend sees outcomes, not just successes.
            if let Some(upgrade) = crate::upgrade::load_state(applier.state_dir()) {
                entry["upgrade"] = upgrade.stats_value();
            }
            request.ok(json!([entry]))
        }
        (Some("agent"), Some("get-router-stats")) => {
            // The params are a list of {type, ...kwargs}
            // entries; the original answers with a
            // message object keyed by type. Only "path
            // selection" is implemented (the multilink
            // statistics, design 2.5); other types are
            // ignored, as are entries without a params
            // array. The remaining keys of an entry are
            // the stats call's arguments (`reset`).
            let mut message = json!({});
            if let Some(entries) = request.params().and_then(Value::as_array) {
                for entry in entries {
                    if entry.get("type").and_then(Value::as_str) == Some("path selection") {
                        let reset = entry.get("reset").and_then(Value::as_bool).unwrap_or(false);
                        match engine.router_stats(reset) {
                            Ok(stats) => {
                                message["path selection"] =
                                    serde_json::to_value(&stats).unwrap_or(Value::Null);
                            }
                            Err(err) => return request.err(err),
                        }
                    }
                }
            }
            request.ok(message)
        }
        (Some("agent"), Some("sync-device")) => {
            let Some(params) = request.params() else {
                return request.err("sync-device without params");
            };
            let Some(requests) = params.get("requests").and_then(Value::as_array) else {
                // The management backend's apply record
                // carries no request set; record it as the
                // last-pushed configuration.
                return match applier.apply(params) {
                    Ok(version) => request.ok(json!({ "version": version })),
                    Err(err) => request.err(err.to_string()),
                };
            };
            // A sync set can carry application
            // requests beside the configuration (the
            // fork's sync builds its application
            // section from the same task generator as
            // its application jobs). Those are
            // lifecycle, not configuration: they are
            // partitioned out before the sync engine
            // sees the set and run through the
            // applications subsystem after the
            // configuration converged, in order. (The
            // original runs its three APIs in sequence
            // with cross-API rollback; a failed
            // application request here is reported
            // after the convergence — the lifecycle
            // has no revert. Recorded in the design
            // document.)
            let (app_requests, config_requests): (Vec<Value>, Vec<Value>) =
                requests.iter().cloned().partition(|req| {
                    req.get("message")
                        .and_then(Value::as_str)
                        .is_some_and(crate::applications::is_app_verb)
                });
            if config_requests.is_empty() && !app_requests.is_empty() {
                return match run_app_requests(apps, &app_requests, engine) {
                    Ok(()) => request.ok(json!({
                        "version": applier.current_version().ok().flatten().unwrap_or(0),
                    })),
                    Err(err) => request.err(err),
                };
            }
            let full_sync = params.get("type").and_then(Value::as_str) == Some("full-sync");
            match engine.sync(&config_requests, full_sync) {
                Ok(report) => {
                    // A backend configuration push supersedes
                    // the local configure slice (AG-05): the
                    // sync above has just diffed the local
                    // entities out of the applied state, and
                    // clearing the store keeps a later
                    // `configure` command from resurrecting
                    // them. (Incremental jobs do not come
                    // through here and leave the slice alone,
                    // as the original's imperative state
                    // survived non-rebuild applies.) A failed
                    // clear is not fatal — the store is
                    // re-cleared by the next successful push —
                    // but it is logged, not swallowed.
                    if let Err(err) = crate::localcfg::clear(applier.state_dir()) {
                        eprintln!("warning: could not clear the local configure store: {err}");
                    }
                    // The Phase 4 configuration record (and its
                    // version counter) is kept as the bookkeeping
                    // of what the backend last pushed; it only
                    // advances when the sync itself succeeded.
                    let mut config = params.clone();
                    let next_version = applier.current_version().ok().flatten().unwrap_or(0) + 1;
                    if let Some(obj) = config.as_object_mut() {
                        obj.insert("version".to_string(), json!(next_version));
                    }
                    match applier.apply(&config) {
                        Ok(version) => match run_app_requests(apps, &app_requests, engine) {
                            Ok(()) => request.ok(json!({
                                "version": version,
                                "sync": sync_report_json(&report),
                            })),
                            Err(err) => request.err(format!(
                                "configuration converged (version {version}), but the \
                                 application request failed: {err}"
                            )),
                        },
                        Err(err) => request.err(err.to_string()),
                    }
                }
                Err(err) => request.err(err),
            }
        }
        // Runtime reads the management backend proxies to
        // the device. The collectors live in
        // [`crate::sysinfo`] (AG-09): OS routes and device
        // logs are read from the host, and BGP status from
        // vtysh on the FRR plane. Verbs with no truthful
        // answer on this device fail instead of returning a
        // fake success shape.
        (Some("agent"), Some("get-device-os-routes")) => {
            request.ok(Value::Array(sysinfo::os_routes()))
        }
        (Some("agent"), Some("get-device-logs")) => {
            let params = request.params();
            let filter = params
                .and_then(|params| params.get("filter"))
                .and_then(Value::as_str)
                .unwrap_or("all");
            let lines = params.and_then(|params| params.get("lines"));
            match sysinfo::device_logs(filter, lines) {
                Some(lines) => request.ok(json!(lines)),
                None => request.err(format!("no log source for filter: {filter}")),
            }
        }
        (Some("agent"), Some("get-device-packet-traces")) => {
            // AG-09a: on a VPP dataplane the trace sequence
            // (clear / add / bounded wait / show / clear)
            // runs in the handler, as the original agent ran
            // it; the wait is clamped inside the backend's
            // channel timeout. A VPP that cannot trace
            // answers a named error, not a fake empty list.
            // Non-VPP planes have no tracing facility and
            // keep the documented empty answer.
            match sysinfo::packet_traces(engine.dataplane(), request.params()) {
                Ok(traces) => request.ok(json!(traces)),
                Err(err) => request.err(err),
            }
        }
        (Some("agent"), Some("get-bgp-status")) => request.ok(sysinfo::bgp_status(engine.plane())),
        // The LTE/WiFi empty shapes are byte-identical to
        // the backend's own no-modem defaults. Under the
        // kernel-delegation policy (AG-08, decided
        // 2026-12-09) they are the by-design answer, not a
        // placeholder: the agent does not own modems or
        // WiFi radios, and a modem's generic interface
        // state is read through the ordinary interface
        // reads. The modem-control verbs fail with the
        // policy as the reason.
        (Some("agent"), Some("get-lte-info")) => request.ok(json!({
            "connectivity": false, "simStatus": "", "signals": {},
            "hardwareInfo": {}, "packetServiceState": {}, "phoneNumber": "",
            "systemInfo": {}, "defaultSettings": {}, "pinState": {},
            "connectionState": "", "registrationNetworkState": {},
            "state": null, "sim": {},
        })),
        (Some("agent"), Some("get-wifi-info")) => request.ok(json!({
            "clients": [], "accessPointStatus": false,
        })),
        (Some("agent"), Some("reset-lte")) => request.err(
            "modem control is delegated to the kernel by design; this agent does not manage modems",
        ),
        (Some("agent"), Some("modify-lte-pin")) => request.err(
            "modem control is delegated to the kernel by design; this agent does not manage modems",
        ),
        // Device-token rotation (F10, reflexion-native; the
        // original has no such verb): the backend delivers
        // the new token over this authenticated channel. It
        // is persisted atomically (see Identity::store)
        // before the acknowledgement, so an `ok` answer
        // means the new identity is durable; the channel
        // loop then drops the connection and the daemon
        // reconnects with it. Any failure answers `ok: 0`
        // with the old identity untouched, and the backend
        // keeps the rotation pending.
        (Some("agent"), Some("rotate-device-token")) => {
            let params = request.params().cloned().unwrap_or(Value::Null);
            let rotation_id = params
                .get("rotationId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let new_token = params
                .get("deviceToken")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if rotation_id.is_empty() || new_token.is_empty() {
                return request.err("rotate-device-token without rotationId/deviceToken");
            }
            let state_dir = applier.state_dir();
            let current = match Identity::load(state_dir) {
                Ok(Some(identity)) => identity,
                Ok(None) => {
                    return request.err("not registered; cannot rotate the device token");
                }
                Err(err) => {
                    return request.err(format!("cannot read identity: {err}"));
                }
            };
            let server = params
                .get("server")
                .and_then(Value::as_str)
                .filter(|server| !server.is_empty())
                .unwrap_or(&current.server)
                .to_string();
            let next = Identity {
                device_token: new_token.to_string(),
                server,
            };
            if next != current {
                if let Err(err) = next.store(state_dir) {
                    return request.err(format!("cannot persist rotated identity: {err}"));
                }
            }
            eprintln!("device token rotated (rotation {rotation_id}); reconnecting");
            request.ok(json!({ "rotated": true, "rotationId": rotation_id }))
        }
        // IKEv2 device certificate (ED-02a.1, P6-13b;
        // option A, original-faithful): the backend's
        // `get-device-certificate` job
        // (`{days, type: "ikev2", new: true}`) generates
        // the RSA-4096 self-signed pair on this device
        // (CN = machine id); only the public certificate
        // and expiry return. `new: false` reports the
        // existing pair, generating one when none
        // exists yet. The private key never leaves the
        // device and never rides a plan or a log line
        // (see crate::ikev2cert).
        (Some("agent"), Some("get-device-certificate")) => {
            let params = request.params().cloned().unwrap_or(Value::Null);
            match device_certificate(&params, engine, machine_id) {
                Ok(cert) => request.ok(json!({
                    "certificate": cert.certificate_pem,
                    "expireTime": cert.expire_time_unix,
                })),
                Err(err) => request.err(err),
            }
        }
        // Self-upgrade (OP-09): the original's job verb.
        // The instruction is validated and recorded here;
        // download/verify/swap runs on the executor thread
        // (at the scheduled time when one is set), because
        // the job reply cannot wait for a download. The
        // outcome reaches the backend through the stats
        // reply's `upgrade` audit record.
        (Some("agent"), Some("upgrade-device-sw")) => {
            let params = request.params().cloned().unwrap_or(Value::Null);
            match crate::upgrade::Instruction::from_params(&params) {
                Ok(instruction) => {
                    let executor =
                        crate::upgrade::Executor::from_env(applier.state_dir());
                    let seed = format!(
                        "{}:{}",
                        config_machine_seed(applier.state_dir()),
                        instruction.version
                    );
                    match executor.accept(&instruction, &seed) {
                        Ok(delay) => {
                            crate::upgrade::spawn_executor(executor, delay);
                            request.ok(json!({
                                "accepted": true,
                                "targetVersion": instruction.version,
                                "delaySecs": delay,
                            }))
                        }
                        Err(err) => request.err(err),
                    }
                }
                Err(err) => request.err(err),
            }
        }
        // Host-OS upgrade is the OP-09 remainder: named
        // refusal, not a fake success.
        (Some("agent"), Some("upgrade-linux-sw")) => request.err(
            "host OS upgrade is not implemented; only the agent              self-upgrade (upgrade-device-sw) exists",
        ),
        // The applications subsystem's verbs (AG-06):
        // job-driven lifecycle beside the sync engine,
        // never folded into the applied configuration
        // set. `exec-app-action` answers with the
        // application's identifier beside `ok`, as the
        // original's applications API does.
        (Some("agent"), Some(verb)) if crate::applications::is_app_verb(verb) => {
            let job = json!({
                "entity": request.entity().unwrap_or(""),
                "message": verb,
                "params": request.params().cloned().unwrap_or(Value::Null),
            });
            let identifier = request
                .params()
                .and_then(|params| params.get("identifier"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            match apps.handle(&job, Some(engine)) {
                Ok(message) => {
                    if verb == "exec-app-action" {
                        request.ok_with_identity(identifier, message)
                    } else {
                        request.ok(message)
                    }
                }
                Err(err) => {
                    if verb == "exec-app-action" {
                        request.err_with_identity(identifier, err)
                    } else {
                        request.err(err)
                    }
                }
            }
        }
        (Some("agent"), Some("start-router")) => match applier.set_router_running(true) {
            Ok(()) => {
                // The original's applications implement
                // an on-router-started hook; both bundled
                // applications start with the router.
                for line in apps.on_router_started(Some(engine)) {
                    eprintln!("applications: {line}");
                }
                request.ok(json!({}))
            }
            Err(err) => request.err(err.to_string()),
        },
        (Some("agent"), Some("stop-router")) => match applier.set_router_running(false) {
            Ok(()) => {
                for line in apps.on_router_stopped(Some(engine)) {
                    eprintln!("applications: {line}");
                }
                request.ok(json!({}))
            }
            Err(err) => request.err(err.to_string()),
        },
        // Incremental configuration verbs: folded into the
        // applied request set and converged by the sync engine
        // (a dummy target used to refuse these outright).
        _ if request
            .message()
            .map(|verb| {
                verb.starts_with("add-")
                    || verb.starts_with("remove-")
                    || verb.starts_with("modify-")
            })
            .unwrap_or(false) =>
        {
            let job = json!({
                "entity": request.entity().unwrap_or(""),
                "message": request.message().unwrap_or(""),
                "params": request.params().cloned().unwrap_or(Value::Null),
            });
            match engine.incremental(&job) {
                Ok(report) => request.ok(json!({ "sync": sync_report_json(&report) })),
                Err(err) => request.err(err),
            }
        }
        _ => request.err(format!(
            "unsupported: {}/{}",
            request.entity().unwrap_or("<none>"),
            request.message().unwrap_or("<none>")
        )),
    }
}

/// The `get-device-certificate` job body: parses the
/// original's params (`days` number or numeric
/// string, `type: "ikev2"`, `new` bool or string —
/// producer shapes, never a silent default for a
/// present-but-unparseable field) and generates or
/// reports the pair. The strongSwan mirror dirs ride
/// only on kernel-family planes; on a VPP plane the
/// pair lives in the IKEv2 directory alone and the
/// mirror is healed at apply time if the plane later
/// switches (see the real target's host-file
/// convergence).
fn device_certificate(
    params: &Value,
    engine: &SyncEngine,
    machine_id: &str,
) -> Result<crate::ikev2cert::LocalCertificate, String> {
    if let Some(kind) = params.get("type") {
        if kind.as_str() != Some("ikev2") {
            return Err(format!(
                "get-device-certificate: type `{kind}` is not `ikev2`"
            ));
        }
    }
    let days = match params.get("days") {
        None => crate::ikev2cert::DEFAULT_DAYS,
        Some(Value::Number(number)) => number.as_u64().ok_or_else(|| {
            format!("get-device-certificate: days `{number}` is not a positive integer")
        })?,
        Some(Value::String(text)) => text.trim().parse::<u64>().map_err(|_| {
            format!("get-device-certificate: days `{text}` is not a positive integer")
        })?,
        Some(other) => {
            return Err(format!(
                "get-device-certificate: days `{other}` is not a positive integer"
            ))
        }
    };
    let new = match params.get("new") {
        None => true,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => true,
            "false" | "no" | "0" => false,
            _ => {
                return Err(format!(
                    "get-device-certificate: new `{text}` is not a boolean"
                ))
            }
        },
        Some(other) => {
            return Err(format!(
                "get-device-certificate: new `{other}` is not a boolean"
            ))
        }
    };
    let kernel_family = !engine.dataplane().uses_vpp();
    let dirs = crate::ikev2cert::CertDirs {
        ikev2_dir: engine.applier().state_dir().join("ikev2"),
        swanctl_x509_dir: kernel_family
            .then(|| std::path::PathBuf::from(crate::edge::SWANCTL_X509_DIR)),
        swanctl_private_dir: kernel_family
            .then(|| std::path::PathBuf::from(crate::edge::SWANCTL_PRIVATE_DIR)),
    };
    if !new {
        if let Some(existing) = crate::ikev2cert::existing(&dirs, machine_id, "openssl")? {
            return Ok(existing);
        }
    }
    crate::ikev2cert::generate(&dirs, machine_id, days, "openssl")
}

/// Jitter seed for a scheduled upgrade: the persisted
/// machine identity when readable, else the state path —
/// either way stable per device.
fn config_machine_seed(state_dir: &std::path::Path) -> String {
    std::fs::read_to_string("/etc/machine-id")
        .map(|text| text.trim().to_string())
        .ok()
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| state_dir.display().to_string())
}

/// Current unix time in seconds.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod handler_tests {
    use super::*;
    use serde_json::{json, Value};

    fn request(msg: Value) -> Request {
        Request {
            seq: json!("1:abcd1234"),
            msg,
            host_id: None,
            jobid: None,
        }
    }

    fn iface(
        name: &str,
        dev_id: Option<&str>,
        driver: Option<&str>,
        operstate: &str,
        addresses: &[&str],
    ) -> sysinfo::InterfaceInfo {
        sysinfo::InterfaceInfo {
            name: name.to_string(),
            mac: "52:54:00:12:34:56".to_string(),
            mtu: 1500,
            operstate: operstate.to_string(),
            carrier: Some(true),
            driver: driver.map(str::to_string),
            addresses: addresses.iter().map(|a| a.to_string()).collect(),
            dev_id: dev_id.map(str::to_string),
        }
    }

    #[test]
    fn registration_reports_two_pci_interfaces() {
        let interfaces = vec![
            iface(
                "eth0",
                Some("pci:0000:00:03.00"),
                Some("virtio_net"),
                "up",
                &["10.0.0.2/24", "fe80::1/64"],
            ),
            iface(
                "eth1",
                Some("pci:0000:00:04.00"),
                Some("e1000"),
                "down",
                &["10.0.1.2/24"],
            ),
        ];
        let (payload, ip_list, used_fallback) = registration_interfaces(&interfaces);
        assert!(!used_fallback);
        assert_eq!(ip_list, "10.0.0.2, 10.0.1.2");
        let parsed: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            parsed,
            json!([
                { "devId": "pci:0000:00:03.00", "name": "eth0", "driver": "virtio_net",
                  "MAC": "52:54:00:12:34:56", "mtu": 1500, "link": "up",
                  "IPv4": "10.0.0.2", "IPv4Mask": "24",
                  "IPv6": "fe80::1", "IPv6Mask": "64", "deviceType": "dpdk" },
                { "devId": "pci:0000:00:04.00", "name": "eth1", "driver": "e1000",
                  "MAC": "52:54:00:12:34:56", "mtu": 1500, "link": "down",
                  "IPv4": "10.0.1.2", "IPv4Mask": "24", "deviceType": "dpdk" },
            ])
        );
    }

    #[test]
    fn registration_ip_list_caps_at_four_in_order() {
        let interfaces: Vec<_> = (0..6)
            .map(|i| {
                iface(
                    &format!("eth{i}"),
                    Some(&format!("pci:0000:00:0{i}.00")),
                    None,
                    "unknown",
                    &[&format!("10.0.0.{}/24", i + 2)],
                )
            })
            .collect();
        let (_payload, ip_list, used_fallback) = registration_interfaces(&interfaces);
        assert!(!used_fallback);
        assert_eq!(ip_list, "10.0.0.2, 10.0.0.3, 10.0.0.4, 10.0.0.5");
    }

    #[test]
    fn registration_excludes_loopback_and_virtual() {
        let interfaces = vec![
            iface(
                "lo",
                Some("pci:0000:00:09.00"),
                None,
                "up",
                &["127.0.0.1/8"],
            ),
            iface("host0", None, None, "up", &["10.9.9.9/24"]),
            iface(
                "eth0",
                Some("pci:0000:00:03.00"),
                None,
                "up",
                &["10.0.0.2/24"],
            ),
        ];
        let (payload, ip_list, used_fallback) = registration_interfaces(&interfaces);
        assert!(!used_fallback);
        assert_eq!(ip_list, "10.0.0.2");
        let parsed: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 1);
        assert_eq!(parsed[0]["name"], "eth0");
        // A missing driver is reported as an empty string.
        assert_eq!(parsed[0]["driver"], "");
    }

    #[test]
    fn registration_marks_vlan_device_type() {
        let interfaces = vec![iface(
            "eth0.10",
            Some("vlan.10.pci:0000:00:03.00"),
            None,
            "up",
            &["10.0.10.2/24"],
        )];
        let (payload, _ip_list, used_fallback) = registration_interfaces(&interfaces);
        assert!(!used_fallback);
        let parsed: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed[0]["deviceType"], "vlan");
    }

    #[test]
    fn registration_single_usable_interface_is_not_padded() {
        let interfaces = vec![iface(
            "eth0",
            Some("pci:0000:00:03.00"),
            Some("virtio_net"),
            "up",
            &[],
        )];
        let (payload, ip_list, used_fallback) = registration_interfaces(&interfaces);
        assert!(!used_fallback);
        // No addresses at all: the ip_list fallback applies
        // even though the interface list does not.
        assert_eq!(ip_list, "127.0.0.1");
        let parsed: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 1);
    }

    #[test]
    fn registration_empty_inventory_falls_back_to_placeholders() {
        let (payload, ip_list, used_fallback) = registration_interfaces(&[]);
        assert!(used_fallback);
        assert_eq!(ip_list, "127.0.0.1");
        assert_eq!(
            payload,
            json!([{ "devId": "pci:0000:00:00.00", "name": "dummy0", "driver": "dummy" }, { "devId": "pci:0000:00:01.00", "name": "dummy1", "driver": "dummy" }]).to_string()
        );
    }

    #[test]
    fn registration_dedupes_by_dev_id_keeping_first() {
        let interfaces = vec![
            iface(
                "eth0",
                Some("pci:0000:00:03.00"),
                None,
                "up",
                &["10.0.0.2/24"],
            ),
            iface(
                "eth0-alias",
                Some("pci:0000:00:03.00"),
                None,
                "up",
                &["10.0.0.3/24"],
            ),
        ];
        let (payload, ip_list, _used_fallback) = registration_interfaces(&interfaces);
        let parsed: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 1);
        assert_eq!(parsed[0]["name"], "eth0");
        assert_eq!(ip_list, "10.0.0.2");
    }

    #[test]
    fn default_gateways_parse_the_kernel_route_table() {
        // /proc/net/route: gateway is little-endian hex
        // (0101A8C0 = 192.168.1.1); lowest metric wins.
        let table = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
                     enp0s8\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\n\
                     enp0s8\t00000000\tFE01A8C0\t0003\t0\t0\t200\t00000000\n\
                     enp0s9\t0032A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n";
        let gateways = default_gateways(table);
        assert_eq!(
            gateways.get("enp0s8").map(String::as_str),
            Some("192.168.1.1")
        );
        assert!(!gateways.contains_key("enp0s9"));
    }

    #[test]
    fn stats_poll_answers_one_valid_entry() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let _applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "get-device-stats" })),
            &engine,
            30,
        );
        assert_eq!(response.msg.ok, 1);
        let entries = response.msg.message.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["ok"], 1);
        assert_eq!(entries[0]["period"], 30.0);
        assert!(entries[0]["utc"].as_u64().unwrap() > 0);
        assert_eq!(entries[0]["state"], "stopped");
    }

    #[test]
    fn stats_poll_reports_real_counter_deltas() {
        // F7: counters read through the target become
        // per-period deltas keyed by devId / tunnel
        // number; the first poll only baselines.
        use crate::applier::{AppliedState, Applier};
        use crate::edge::{ControlPlane, DataPlane, EdgePlan, StatInterface};
        use crate::stats::CounterSet;
        use crate::sync::PlanTarget;
        use std::collections::{BTreeMap, HashMap};
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct CounterTarget(Arc<Mutex<BTreeMap<String, CounterSet>>>);
        impl PlanTarget for CounterTarget {
            fn interface_names(&mut self, _dev_ids: &[String]) -> HashMap<String, String> {
                HashMap::new()
            }
            fn apply_full(&mut self, _plan: &EdgePlan) -> Result<(), String> {
                Ok(())
            }
            fn apply_delta(
                &mut self,
                _apply: &EdgePlan,
                _retract: &EdgePlan,
                _resulting: &EdgePlan,
            ) -> Result<(), String> {
                Ok(())
            }
            fn interface_counters(
                &mut self,
                _wanted: &[StatInterface],
            ) -> BTreeMap<String, CounterSet> {
                self.0.lock().unwrap().clone()
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let counters = Arc::new(Mutex::new(BTreeMap::from([
            (
                "stats:pci:0000:00:08.0".to_string(),
                CounterSet {
                    rx_bytes: 1000,
                    rx_pkts: 10,
                    tx_bytes: 2000,
                    tx_pkts: 20,
                },
            ),
            (
                "tunnel:1".to_string(),
                CounterSet {
                    rx_bytes: 500,
                    rx_pkts: 5,
                    tx_bytes: 600,
                    tx_pkts: 6,
                },
            ),
        ])));
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::Frr,
            DataPlane::Kernel,
            Box::new(CounterTarget(counters.clone())),
        )
        .unwrap();
        let plan = EdgePlan {
            stat_interfaces: vec![
                StatInterface {
                    key: "pci:0000:00:08.0".to_string(),
                    tunnel: false,
                    device: "enp0s8".to_string(),
                    kernel: true,
                },
                StatInterface {
                    key: "1".to_string(),
                    tunnel: true,
                    device: "fwvx1".to_string(),
                    kernel: true,
                },
            ],
            ..EdgePlan::default()
        };
        Applier::new(dir.path())
            .unwrap()
            .save_applied(&AppliedState {
                requests: Vec::new(),
                plan,
                failed: false,
                multilink: Default::default(),
            })
            .unwrap();
        let stats = |engine: &SyncEngine| {
            handle_request(
                &request(json!({ "entity": "agent", "message": "get-device-stats" })),
                engine,
                30,
            )
            .msg
            .message[0]
                .clone()
        };
        // First poll: baselines only, zero deltas, but
        // the keys are present in the original's keying.
        let entry = stats(&engine);
        assert_eq!(entry["stats"]["pci:0000:00:08.0"]["rx_bytes"], json!(0));
        assert_eq!(entry["tunnel_stats"]["1"]["rx_bytes"], json!(0));
        // Traffic moves; the second poll reports deltas.
        {
            let mut map = counters.lock().unwrap();
            map.insert(
                "stats:pci:0000:00:08.0".to_string(),
                CounterSet {
                    rx_bytes: 4000,
                    rx_pkts: 40,
                    tx_bytes: 8000,
                    tx_pkts: 80,
                },
            );
            map.insert(
                "tunnel:1".to_string(),
                CounterSet {
                    rx_bytes: 3500,
                    rx_pkts: 35,
                    tx_bytes: 6600,
                    tx_pkts: 66,
                },
            );
        }
        let entry = stats(&engine);
        assert_eq!(entry["stats"]["pci:0000:00:08.0"]["rx_bytes"], json!(3000));
        assert_eq!(entry["stats"]["pci:0000:00:08.0"]["tx_pkts"], json!(60));
        assert_eq!(entry["tunnel_stats"]["1"]["rx_bytes"], json!(3000));
        assert_eq!(entry["tunnel_stats"]["1"]["tx_bytes"], json!(6000));
    }

    #[test]
    fn stats_poll_carries_healing_once_the_engine_has_state() {
        use crate::healing::{save_healing_state, HealEvent, HealingState, PolicyRuntime};
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let stats = |engine: &SyncEngine| {
            handle_request(
                &request(json!({ "entity": "agent", "message": "get-device-stats" })),
                engine,
                30,
            )
        };
        // No healing state yet: the field stays out.
        let response = stats(&engine);
        assert!(response.msg.message[0].get("healing").is_none());
        // With persisted state the entry carries the
        // runtimes and the audit log (ED-17).
        let mut state = HealingState::default();
        state.policies.insert(
            "p1".to_string(),
            PolicyRuntime {
                attempts: 1,
                last_assessment: "breach".to_string(),
                last_action_at: Some(100),
                ..PolicyRuntime::default()
            },
        );
        state.events.push(HealEvent {
            at_unix: 100,
            policy_id: "p1".to_string(),
            target: "tunnel-7".to_string(),
            trigger: "loss 50.0% > 20.0%".to_string(),
            action: "report".to_string(),
            outcome: "recorded".to_string(),
        });
        save_healing_state(dir.path(), &state).unwrap();
        let response = stats(&engine);
        assert_eq!(
            response.msg.message[0]["healing"]["policies"]["p1"]["attempts"],
            json!(1)
        );
        assert_eq!(
            response.msg.message[0]["healing"]["events"][0]["action"],
            json!("report")
        );
    }

    #[test]
    fn stats_poll_carries_wan_monitoring_once_the_monitor_has_state() {
        use crate::linkmonitor::{save_link_state, LinkReport};
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let stats = |engine: &SyncEngine| {
            handle_request(
                &request(json!({ "entity": "agent", "message": "get-device-stats" })),
                engine,
                30,
            )
        };
        // No monitor state yet: the optional field
        // stays out of the entry entirely.
        let response = stats(&engine);
        assert!(response.msg.message[0].get("wan_monitoring").is_none());
        // With published state the entry carries it in
        // the fork validator's shape, keyed by device
        // id (ED-15).
        let mut state = std::collections::BTreeMap::new();
        state.insert(
            "pci:0000:00:08.0".to_string(),
            LinkReport {
                ifname: "wan0".to_string(),
                rtt: 12.5,
                drop_rate: 25.0,
                connected: false,
            },
        );
        save_link_state(dir.path(), &state).unwrap();
        let response = stats(&engine);
        assert_eq!(
            response.msg.message[0]["wan_monitoring"],
            json!({
                "pci:0000:00:08.0": {
                    "ifname": "wan0", "rtt": 12.5,
                    "drop_rate": 25.0, "connected": false,
                }
            })
        );
    }

    #[test]
    fn device_info_marks_internet_access_for_monitored_interfaces() {
        use crate::linkmonitor::{save_link_state, LinkReport};
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let info = |engine: &SyncEngine| -> Vec<Value> {
            let response = handle_request(
                &request(json!({ "entity": "agent", "message": "get-device-info" })),
                engine,
                30,
            );
            assert_eq!(response.msg.ok, 1);
            response.msg.message["network"]["interfaces"]
                .as_array()
                .unwrap()
                .clone()
        };
        // Without monitor state no interface carries
        // the field (the backend reads it as undefined,
        // exactly as in the fork).
        for iface in info(&engine) {
            assert!(iface.get("internetAccess").is_none(), "{iface}");
        }
        // With state, exactly the monitored device ids
        // gain the boolean (the placeholder ids are the
        // ones a probeless host reports; on a host with
        // real interfaces the invariant still holds for
        // every reported entry).
        let mut state = std::collections::BTreeMap::new();
        for (dev_id, connected) in [("pci:0000:00:00.00", true), ("pci:0000:00:01.00", false)] {
            state.insert(
                dev_id.to_string(),
                LinkReport {
                    ifname: "wan0".to_string(),
                    rtt: 1.0,
                    drop_rate: 0.0,
                    connected,
                },
            );
        }
        save_link_state(dir.path(), &state).unwrap();
        for iface in info(&engine) {
            match state.get(iface["devId"].as_str().unwrap()) {
                Some(report) => {
                    assert_eq!(iface["internetAccess"], json!(report.connected), "{iface}")
                }
                None => assert!(iface.get("internetAccess").is_none(), "{iface}"),
            }
        }
    }

    #[test]
    fn router_stats_answers_the_path_selection_shape() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        // The bundled file target has no multilink
        // dataplane: the answer is the empty shape, keyed
        // by the requested type only.
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "get-router-stats",
                "params": [{ "type": "path selection", "reset": false },
                           { "type": "nat" }] })),
            &engine,
            30,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(
            response.msg.message,
            json!({ "path selection": { "rules": {}, "labels": {} } })
        );
        // Without a params array the answer is the
        // empty object (the original answers the same
        // when the router is stopped).
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "get-router-stats" })),
            &engine,
            30,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(response.msg.message, json!({}));
    }

    #[test]
    fn connection_watchdog_rolls_back_after_two_failed_attempts() {
        use crate::recovery::{ConnectionWatchdogSettings, RecoveryState, RecoveryWatchdog};
        let dir = tempfile::tempdir().unwrap();
        let config = AgentConfig {
            server: "https://manage.example:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.path().to_path_buf(),
            machine_id_override: None,
        };
        let engine = SyncEngine::new(dir.path()).unwrap();
        let iface = |addr: &str| {
            json!({ "entity": "interfaces", "message": "add-interface",
                "params": { "dev_id": "pci:1", "deviceType": "dpdk", "type": "WAN",
                            "addr": addr, "isAssigned": true } })
        };
        let first = vec![iface("10.0.0.1/24")];
        let second = vec![iface("10.0.0.2/24")];
        engine.sync(&first, false).unwrap();
        engine.sync(&second, false).unwrap();
        // The daemon's configuration-applied hook records
        // the change, arming the window.
        let mut watchdog =
            RecoveryWatchdog::load(dir.path(), ConnectionWatchdogSettings::default());
        watchdog.note_config_changed(std::time::SystemTime::now());
        watchdog.save(dir.path()).unwrap();

        let settings = ChannelSettings {
            recovery: Some(ConnectionWatchdogSettings::default()),
            ..Default::default()
        };
        // The first failure is ignored (the original's
        // one-more-chance rule).
        feed_connection_outcome(&config, &engine, &settings, false);
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, second);
        // The second failure fires the rollback through
        // the engine.
        feed_connection_outcome(&config, &engine, &settings, false);
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, first);
        let watchdog = RecoveryWatchdog::load(dir.path(), ConnectionWatchdogSettings::default());
        assert_eq!(watchdog.state(), RecoveryState::InProgress);
        assert!(watchdog.rolled_back());
        assert_eq!(watchdog.displaced_requests(), Some(second.as_slice()));
        // The connection returns: the episode is judged
        // recovered, on the rolled-back configuration.
        feed_connection_outcome(&config, &engine, &settings, true);
        let watchdog = RecoveryWatchdog::load(dir.path(), ConnectionWatchdogSettings::default());
        assert_eq!(watchdog.state(), RecoveryState::Recovered);
        assert_eq!(watchdog.reconnect_failures(), 0);
    }

    #[test]
    fn connection_watchdog_absent_or_disabled_feeds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let config = AgentConfig {
            server: "https://manage.example:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.path().to_path_buf(),
            machine_id_override: None,
        };
        let engine = SyncEngine::new(dir.path()).unwrap();
        // No watchdog configured (the `run` entry's
        // historical behaviour).
        let settings = ChannelSettings::default();
        feed_connection_outcome(&config, &engine, &settings, false);
        feed_connection_outcome(&config, &engine, &settings, false);
        assert!(!dir.path().join(crate::recovery::RECOVERY_FILE).exists());
        // Configured but disabled.
        let settings = ChannelSettings {
            recovery: Some(crate::recovery::ConnectionWatchdogSettings {
                enabled: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        feed_connection_outcome(&config, &engine, &settings, false);
        feed_connection_outcome(&config, &engine, &settings, false);
        assert!(!dir.path().join(crate::recovery::RECOVERY_FILE).exists());
    }

    #[test]
    fn runtime_reads_answer_the_empty_shapes() {
        use crate::edge::{ControlPlane, DataPlane};
        let dir = tempfile::tempdir().unwrap();
        // The default engine: FRR plane, VPP (DPDK) dataplane.
        let engine = SyncEngine::new(dir.path()).unwrap();
        let _applier = engine.applier().clone();

        // Live collectors (AG-09): the handler only pins the
        // shape and the ok status — the collected content is
        // host-dependent and is asserted at the parser level
        // in sysinfo's tests.
        for verb in ["get-device-os-routes", "get-device-logs"] {
            let response = handle_request(
                &request(json!({ "entity": "agent", "message": verb })),
                &engine,
                30,
            );
            assert_eq!(response.msg.ok, 1, "{verb}");
            assert!(response.msg.message.is_array(), "{verb}");
        }
        let bgp = handle_request(
            &request(json!({ "entity": "agent", "message": "get-bgp-status" })),
            &engine,
            30,
        );
        assert_eq!(bgp.msg.ok, 1);
        assert!(bgp.msg.message.is_object());

        // A logs filter with no collector on this agent is an
        // error, so the backend emits its filter-specific
        // failure instead of a fake empty success.
        let logs = handle_request(
            &request(json!({ "entity": "agent", "message": "get-device-logs",
                "params": { "filter": "dhcp", "lines": "100" } })),
            &engine,
            30,
        );
        assert_eq!(logs.msg.ok, 0);
        // A whitelisted filter answers ok with a lines array.
        let logs = handle_request(
            &request(json!({ "entity": "agent", "message": "get-device-logs",
                "params": { "filter": "fwagent", "lines": "5" } })),
            &engine,
            30,
        );
        assert_eq!(logs.msg.ok, 1);
        assert!(logs.msg.message.is_array());

        // Packet traces on a VPP dataplane run the trace
        // sequence (AG-09a); the sequence itself is asserted
        // against a fake runner in sysinfo's tests. Here the
        // host has no live VPP, so the answer is the named
        // unavailable error — never the old not-implemented
        // stub, and never a fake empty list. timeout 0 keeps
        // the test from waiting if a vppctl does answer.
        let traces = handle_request(
            &request(
                json!({ "entity": "agent", "message": "get-device-packet-traces",
                "params": { "packets": 1, "timeout": 0 } }),
            ),
            &engine,
            30,
        );
        if traces.msg.ok == 0 {
            assert!(
                traces.msg.message.as_str().is_some_and(|text| {
                    text.starts_with("packet traces unavailable")
                        || text.starts_with("packet traces failed")
                }),
                "{}",
                traces.msg.message
            );
        } else {
            assert!(traces.msg.message.is_array());
        }
        let kernel_dir = tempfile::tempdir().unwrap();
        let kernel_engine =
            SyncEngine::with_options(kernel_dir.path(), ControlPlane::Frr, DataPlane::Kernel)
                .unwrap();
        let traces = handle_request(
            &request(json!({ "entity": "agent", "message": "get-device-packet-traces" })),
            &kernel_engine,
            30,
        );
        assert_eq!(traces.msg.ok, 1);
        assert_eq!(traces.msg.message, json!([]));

        // BGP status on the zebra-rs plane reads through
        // vtyctl (AG-09b); with no zebra-rs on this host the
        // answer is the empty object. The read itself is
        // asserted against a fake runner in sysinfo's tests.
        let zebra_dir = tempfile::tempdir().unwrap();
        let zebra_engine =
            SyncEngine::with_options(zebra_dir.path(), ControlPlane::ZebraRs, DataPlane::Kernel)
                .unwrap();
        let bgp = handle_request(
            &request(json!({ "entity": "agent", "message": "get-bgp-status" })),
            &zebra_engine,
            30,
        );
        assert_eq!(bgp.msg.ok, 1);
        assert_eq!(bgp.msg.message, json!({}));

        // LTE/WiFi info keep their empty shapes by design:
        // they are the backend's own no-modem defaults, and
        // modem ownership is delegated to the kernel
        // (AG-08), not pending modem tooling.
        let wifi = handle_request(
            &request(json!({ "entity": "agent", "message": "get-wifi-info" })),
            &engine,
            30,
        );
        assert_eq!(wifi.msg.ok, 1);
        assert_eq!(
            wifi.msg.message,
            json!({ "clients": [], "accessPointStatus": false })
        );
        let lte = handle_request(
            &request(json!({ "entity": "agent", "message": "get-lte-info" })),
            &engine,
            30,
        );
        assert_eq!(lte.msg.ok, 1);
        assert_eq!(lte.msg.message["connectivity"], false);

        // LTE actions do not fake success: they fail with
        // the kernel-delegation policy as the reason.
        for verb in ["reset-lte", "modify-lte-pin"] {
            let response = handle_request(
                &request(json!({ "entity": "agent", "message": verb })),
                &engine,
                30,
            );
            assert_eq!(response.msg.ok, 0, "{verb}");
            assert_eq!(
                response.msg.message,
                json!("modem control is delegated to the kernel by design; this agent does not manage modems"),
                "{verb}"
            );
        }
    }

    #[test]
    fn sync_device_applies_params_with_a_local_version() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "requests": [] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(applier.current_version().unwrap(), Some(1));
    }

    #[test]
    fn sync_device_response_carries_disclosure_notes() {
        // F81 wire shape: message.sync.notes, an array
        // of strings, verbatim from the plan.
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "requests": [
                    {"entity": "agent", "message": "remove-firewall-policy",
                     "params": {"id": "p1"}}
                ] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        let notes = &response.msg.message["sync"]["notes"];
        assert!(notes.is_array(), "{notes}");
        assert!(
            notes.as_array().unwrap().iter().any(|note| note
                .as_str()
                .is_some_and(|s| s.contains("remove-firewall-policy"))),
            "{notes}"
        );
    }

    #[test]
    fn sync_device_supersedes_the_local_configure_slice() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        // A local configure entity is applied and stored.
        let local = json!({
            "entity": "agent",
            "message": "add-local-interface",
            "params": {
                "dev_id": "app_ntop0", "addr": "10.72.25.25/24",
                "host_if_name": "vpp-vpn1", "type": "lan", "tap_id": 0,
            },
        });
        let mut store = crate::localcfg::LocalStore::default();
        store.upsert(local.clone());
        crate::localcfg::save(dir.path(), &store).unwrap();
        engine.sync(std::slice::from_ref(&local), false).unwrap();
        // A backend configuration push retracts the local
        // entity and clears the store, so a later configure
        // command cannot resurrect it.
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "requests": [] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert!(!dir.path().join("local-requests.json").exists());
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert!(applied.requests.is_empty());
        // The apply-record form (no request set) is not a
        // configuration push: it leaves the store alone.
        crate::localcfg::save(dir.path(), &store).unwrap();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "version": 7, "device": "edge-1", "interfaces": [] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert!(dir.path().join("local-requests.json").exists());
    }

    #[test]
    fn sync_device_records_a_backend_apply_record() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "version": 1, "device": "edge-1", "interfaces": [] }
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert_eq!(response.msg.message["version"], 1);
        assert_eq!(applier.current_version().unwrap(), Some(1));
    }

    #[test]
    fn start_and_stop_toggle_router_state() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({ "entity": "agent", "message": "start-router", "params": {} })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
        assert!(applier.router_running());
    }

    #[test]
    fn incremental_verbs_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let _applier = engine.applier().clone();
        let response = handle_request(
            &request(json!({
                "entity": "interfaces", "message": "modify-interface", "params": {}
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 0);
    }

    // -- applications (AG-06) ---------------------------------------

    use crate::applications::test_support::{FakeRest, SharedRunner};
    use crate::applications::{Applications, MONITORNTOP_ID, REMOTEVPN_ID};

    fn apps_manager(dir: &std::path::Path, runner: SharedRunner) -> Applications {
        let ntop = dir.join("ntopng-fixture");
        std::fs::create_dir_all(&ntop).unwrap();
        std::fs::write(ntop.join("ntopng.conf"), "# packaged\n").unwrap();
        Applications::with_parts(
            dir,
            Box::new(runner),
            Box::new(FakeRest::failing()),
            &ntop,
            &dir.join("modules"),
        )
    }

    fn remotevpn_requests() -> (Value, Value) {
        let install = json!({
            "entity": "agent", "message": "add-app-install",
            "params": { "name": "Remote Worker VPN", "identifier": REMOTEVPN_ID,
                        "applicationParams": {} },
        });
        let config = json!({
            "entity": "agent", "message": "add-app-config",
            "params": {
                "name": "Remote Worker VPN", "identifier": REMOTEVPN_ID,
                "applicationParams": {
                    "routeAllTrafficOverVpn": true, "port": "1194",
                    "caCrt": "CA", "serverKey": "KEY", "serverCrt": "CRT",
                    "tlsKey": "TLS", "dhKey": "DH",
                    "vpnPortalServer": ["https://portal.example.com"],
                    "vpnNetwork": "10.8.0.0/24",
                },
            },
        });
        (install, config)
    }

    #[test]
    fn aggregated_application_install_runs_both_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let apps = apps_manager(dir.path(), SharedRunner::default());
        let (install, config) = remotevpn_requests();
        // The backend wraps a multi-task install in
        // one aggregated job; both sub-requests run.
        let response = handle_request_with_apps(
            &request(json!({
                "entity": "agent", "message": "aggregated",
                "params": { "requests": [install, config] },
            })),
            &engine,
            0,
            &apps,
            "edge-test",
        );
        assert_eq!(response.msg.ok, 1, "{}", response.msg.message);
        let installed = apps.installed().unwrap();
        assert_eq!(installed.len(), 1);
        assert!(installed[0].config_params.is_some());
        // A failing sub-request fails the whole job.
        let response = handle_request_with_apps(
            &request(json!({
                "entity": "agent", "message": "aggregated",
                "params": { "requests": [
                    { "entity": "agent", "message": "add-app-install",
                      "params": { "name": "Other", "identifier": "com.example.other",
                                  "applicationParams": {} } }
                ] },
            })),
            &engine,
            0,
            &apps,
            "edge-test",
        );
        assert_eq!(response.msg.ok, 0);
    }

    #[test]
    fn sync_device_partitions_application_requests() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let applier = engine.applier().clone();
        let apps = apps_manager(dir.path(), SharedRunner::default());
        let (install, _) = remotevpn_requests();
        let interface = json!({
            "entity": "agent", "message": "add-interface",
            "params": { "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk",
                        "type": "LAN", "dhcp": "no", "addr": "192.168.1.1/24",
                        "addr6": "" },
        });
        let response = handle_request_with_apps(
            &request(json!({
                "entity": "agent", "message": "sync-device",
                "params": { "requests": [interface, install] },
            })),
            &engine,
            0,
            &apps,
            "edge-test",
        );
        assert_eq!(response.msg.ok, 1, "{}", response.msg.message);
        // The applied set holds the configuration
        // request only; the application lives in its
        // own registry.
        let applied = applier.applied_state().unwrap().unwrap();
        assert_eq!(applied.requests.len(), 1);
        assert_eq!(applied.requests[0]["message"], "add-interface");
        assert_eq!(apps.installed().unwrap().len(), 1);
        // And the stats entry carries the applications
        // block, like the original's stats reply.
        let response = handle_request_with_apps(
            &request(json!({
                "entity": "agent", "message": "get-device-stats", "params": {}
            })),
            &engine,
            0,
            &apps,
            "edge-test",
        );
        assert_eq!(response.msg.ok, 1);
        assert!(
            response.msg.message[0]["application_stats"][REMOTEVPN_ID].is_object(),
            "{}",
            response.msg.message
        );
    }

    #[test]
    fn rotate_device_token_persists_the_new_identity() {
        let dir = tempfile::tempdir().unwrap();
        Identity {
            device_token: "old-token".to_string(),
            server: "manage:3443".to_string(),
        }
        .store(dir.path())
        .unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "rotate-device-token",
                "params": { "rotationId": "rot-1", "deviceToken": "new-token",
                            "server": "manage2:3443" },
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1, "{}", response.msg.message);
        assert_eq!(response.msg.message["rotationId"], "rot-1");
        // The acknowledgement carries no token value.
        assert!(!response.msg.message.to_string().contains("new-token"));
        let identity = Identity::load(dir.path()).unwrap().unwrap();
        assert_eq!(identity.device_token, "new-token");
        assert_eq!(identity.server, "manage2:3443");
        // Redelivery of the same rotation is idempotent.
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "rotate-device-token",
                "params": { "rotationId": "rot-1", "deviceToken": "new-token",
                            "server": "manage2:3443" },
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1);
    }

    #[test]
    fn rotate_device_token_failure_keeps_the_old_identity() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        // No identity on disk: refused, nothing written.
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "rotate-device-token",
                "params": { "rotationId": "rot-1", "deviceToken": "new-token" },
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 0);
        assert!(Identity::load(dir.path()).unwrap().is_none());
        // Malformed params: refused, old identity intact.
        Identity {
            device_token: "old-token".to_string(),
            server: "manage:3443".to_string(),
        }
        .store(dir.path())
        .unwrap();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "rotate-device-token",
                "params": { "rotationId": "rot-1" },
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 0);
        assert_eq!(
            Identity::load(dir.path()).unwrap().unwrap().device_token,
            "old-token"
        );
    }

    #[test]
    fn exec_app_action_answers_with_the_identity() {
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let apps = apps_manager(dir.path(), SharedRunner::default());
        let response = handle_request_with_apps(
            &request(json!({
                "entity": "agent", "message": "add-app-install",
                "params": { "name": "Monitor", "identifier": MONITORNTOP_ID,
                            "applicationParams": {} },
            })),
            &engine,
            0,
            &apps,
            "edge-test",
        );
        assert_eq!(response.msg.ok, 1, "{}", response.msg.message);
        // The REST fake fails, so the proxied action
        // fails - but the failure still carries the
        // application's identity, as the original's
        // reply does.
        let response = handle_request_with_apps(
            &request(json!({
                "entity": "agent", "message": "exec-app-action",
                "params": { "identifier": MONITORNTOP_ID,
                            "applicationApi": "get_ntopng_status",
                            "applicationQueries": {} },
            })),
            &engine,
            0,
            &apps,
            "edge-test",
        );
        assert_eq!(response.msg.ok, 0);
        assert_eq!(response.msg.identity.as_deref(), Some(MONITORNTOP_ID));
    }

    #[test]
    fn get_device_certificate_generates_and_reports_only_the_public_half() {
        // The original job shape; the reply carries the
        // public certificate + expiry and no key
        // material anywhere (redaction).
        let dir = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(dir.path()).unwrap();
        let response = handle_request(
            &request(json!({
                "entity": "agent", "message": "get-device-certificate",
                "params": { "days": 360, "type": "ikev2", "new": true },
            })),
            &engine,
            0,
        );
        assert_eq!(response.msg.ok, 1, "{}", response.msg.message);
        let message = &response.msg.message;
        let cert = message["certificate"].as_str().unwrap();
        assert!(cert.contains("BEGIN CERTIFICATE"));
        assert!(message["expireTime"].as_u64().unwrap() > 0);
        let rendered = serde_json::to_string(message).unwrap();
        assert!(!rendered.contains("PRIVATE KEY"), "{rendered}");
        // new:false reports the same pair without
        // regenerating (producer string shapes too).
        let again = handle_request(
            &request(json!({
                "entity": "agent", "message": "get-device-certificate",
                "params": { "days": "360", "type": "ikev2", "new": "false" },
            })),
            &engine,
            0,
        );
        assert_eq!(again.msg.ok, 1, "{}", again.msg.message);
        assert_eq!(again.msg.message["certificate"], message["certificate"]);
        // A present-but-unparseable field fails by name,
        // never a silent default.
        let bad = handle_request(
            &request(json!({
                "entity": "agent", "message": "get-device-certificate",
                "params": { "days": "soon", "type": "ikev2", "new": true },
            })),
            &engine,
            0,
        );
        assert_eq!(bad.msg.ok, 0);
        assert!(
            bad.msg.message.to_string().contains("days"),
            "{}",
            bad.msg.message
        );
    }
}
