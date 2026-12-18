// SPDX-License-Identifier: AGPL-3.0-or-later
//! Agent self-upgrade (OP-09).
//!
//! The trigger is the original's own job verb:
//! `agent/upgrade-device-sw` with `params.version` (the fork
//! backend queues exactly that task from its upgrade flow).
//! reflexion extends the params with `sha256` — the expected
//! SHA-256 of the edge release tarball — plus optional
//! `force`, `scheduleTime` (ISO-8601) and `releaseBase`.
//! Those extra fields are a reflexion protocol extension; a
//! fork backend never sends them, and this agent refuses an
//! upgrade instruction without a checksum.
//!
//! Trust anchor: the checksum arrives over the authenticated
//! device channel from the backend, never from the download
//! source. Whoever controls the release host (or a mirror, or
//! the network path to it) therefore cannot substitute a
//! tarball: it would have to match a hash the backend — the
//! party the operator already trusts with the device's whole
//! configuration — pinned in advance. The download URL is
//! only a location, not an authority.
//!
//! Install layout (set up by the Edge Ansible):
//!
//! ```text
//! <install-dir>/versions/<version>/reflexion-agent
//! <install-dir>/current  -> versions/<version>
//! <install-dir>/previous -> versions/<version>
//! ```
//!
//! systemd starts a *launcher* — a copy of the agent binary
//! that upgrades never replace — whose `launch` subcommand
//! supervises `current/reflexion-agent`. The launcher is the
//! rollback watcher because it is the one component that
//! survives the swap: a new binary that crashes on startup,
//! or that never reconnects to the backend within the health
//! window, is detected by a process that is not the new
//! binary. (A systemd `OnFailure=` unit could react to a
//! crash but not to "running yet never reconnected", and
//! would race `Restart=on-failure`; the launcher sees both
//! failure shapes in one place.) The health proof is the
//! backend's own `get-device-info` poll after reconnect:
//! the new agent records a marker when it answers one, and
//! the launcher commits the upgrade only when it sees that
//! marker for the target version.
//!
//! State machine, persisted as `upgrade.json` in the state
//! directory (the audit record the stats reply and the local
//! UI read):
//! `scheduled -> downloading -> awaiting-restart ->
//! pending-health -> committed`, with `refused`, `failed`
//! and `rolled-back` as the recorded exits. This is binary
//! lifecycle beside the sync engine; the single-applier
//! principle for configuration is untouched.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Default release download base: the project's GitHub
/// Releases. The tarball URL is
/// `<base>/v<version>/reflexion-edge-<version>-<target>.tar.gz`
/// (the patch-77 distribution shape). Overridable per
/// instruction (`releaseBase`) or by the
/// `REFLEXION_RELEASE_BASE` environment variable; a base
/// containing `{version}` is treated as a template for the
/// whole URL.
pub const DEFAULT_RELEASE_BASE: &str = "https://github.com/irino/reflexion/releases/download";

/// The release target triple the edge tarball is built for.
pub const RELEASE_TARGET: &str = "x86_64-unknown-linux-gnu";

/// Exit code the old agent uses after a swap to ask the
/// launcher for the new binary. The launcher keys on the
/// persisted phase, not the code; the code only keeps the
/// exit distinguishable in logs from a crash.
pub const RESTART_EXIT_CODE: i32 = 75;

/// Default health window: the new agent must answer a
/// backend poll within this long of starting, or the
/// launcher rolls back. Overridable with
/// `REFLEXION_UPGRADE_HEALTH_SECS`.
pub const DEFAULT_HEALTH_WINDOW_SECS: u64 = 300;

/// Upper bound on the scheduled-time jitter, so a fleet told
/// to upgrade at the same minute does not stampede the
/// release host.
pub const MAX_JITTER_SECS: u64 = 300;

/// Cap on the downloaded tarball (the edge tarball is a few
/// megabytes; this only stops a hostile or broken source
/// from filling the disk).
const MAX_TARBALL_BYTES: usize = 256 * 1024 * 1024;

/// One upgrade instruction, as conveyed by the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// Target reflexion version (`X.Y.Z`).
    pub version: String,
    /// Expected SHA-256 of the edge tarball, hex.
    pub sha256: String,
    /// Allow a target that is not newer than the running
    /// version (an explicit, operator-forced downgrade).
    pub force: bool,
    /// Scheduled time (unix seconds), when the schedule
    /// document carries one.
    pub schedule_time: Option<i64>,
    /// Download base override.
    pub release_base: Option<String>,
}

impl Instruction {
    /// Parses the `upgrade-device-sw` params. `version` is
    /// the fork's field; the rest are the reflexion
    /// extension. A missing checksum is a refusal, not a
    /// default: without the backend-pinned hash there is no
    /// trust anchor.
    pub fn from_params(params: &Value) -> Result<Instruction, String> {
        let version = params
            .get("version")
            .and_then(Value::as_str)
            .ok_or("upgrade-device-sw without params.version")?
            .to_string();
        let sha256 = params
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or(
                "upgrade-device-sw without params.sha256: refusing an \
                 upgrade with no backend-pinned checksum",
            )?
            .to_ascii_lowercase();
        let schedule_time = match params.get("scheduleTime").and_then(Value::as_str) {
            Some(text) => Some(
                parse_iso8601(text).ok_or_else(|| format!("unparseable scheduleTime: {text}"))?,
            ),
            None => None,
        };
        Ok(Instruction {
            version,
            sha256,
            force: params
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            schedule_time,
            release_base: params
                .get("releaseBase")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

/// One audit-history line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Unix seconds.
    pub at: i64,
    /// Event name (`accepted`, `refused`, `downloaded`,
    /// `swapped`, `committed`, `rolled-back`, ...).
    pub event: String,
    /// Human-readable detail.
    pub detail: String,
}

/// The persisted upgrade state (`upgrade.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpgradeState {
    /// scheduled / downloading / awaiting-restart /
    /// pending-health / committed / rolled-back / refused /
    /// failed.
    pub phase: String,
    /// Version running when the instruction was accepted.
    pub current_version: String,
    /// Target version.
    pub target_version: String,
    /// Backend-pinned tarball checksum (hex).
    pub sha256: String,
    /// Whether a downgrade was explicitly forced.
    pub force: bool,
    /// Scheduled time (unix seconds), when set.
    pub schedule_time: Option<i64>,
    /// Download base override, when set.
    pub release_base: Option<String>,
    /// Health deadline (unix seconds) while pending-health.
    pub deadline: Option<i64>,
    /// Latest detail line (refusal reason, rollback cause).
    pub detail: String,
    /// Last transition (unix seconds).
    pub updated_at: i64,
    /// Audit history, oldest first.
    pub history: Vec<HistoryEntry>,
}

impl UpgradeState {
    fn transition(&mut self, phase: &str, detail: impl Into<String>) {
        self.phase = phase.to_string();
        self.detail = detail.into();
        self.updated_at = unix_now();
        self.history.push(HistoryEntry {
            at: self.updated_at,
            event: phase.to_string(),
            detail: self.detail.clone(),
        });
        // Keep the audit bounded; the last word matters most.
        if self.history.len() > 50 {
            self.history.drain(0..self.history.len() - 50);
        }
    }

    /// The stats-reply shape: the whole audit record, so the
    /// backend (and through it the operator) sees attempts
    /// and outcomes, not just successes.
    pub fn stats_value(&self) -> Value {
        json!({
            "phase": self.phase,
            "currentVersion": self.current_version,
            "targetVersion": self.target_version,
            "detail": self.detail,
            "updatedAt": self.updated_at,
            "history": self.history.iter().map(|h| json!({
                "at": h.at, "event": h.event, "detail": h.detail,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Where the state lives.
pub fn state_path(state_dir: &Path) -> PathBuf {
    state_dir.join("upgrade.json")
}

fn health_marker_path(state_dir: &Path) -> PathBuf {
    state_dir.join("upgrade-health.json")
}

/// Loads the persisted state, when one exists.
pub fn load_state(state_dir: &Path) -> Option<UpgradeState> {
    let text = std::fs::read_to_string(state_path(state_dir)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_state(state_dir: &Path, state: &UpgradeState) -> Result<(), String> {
    std::fs::create_dir_all(state_dir).map_err(|e| e.to_string())?;
    let tmp = state_dir.join("upgrade.json.tmp");
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, state_path(state_dir)).map_err(|e| e.to_string())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Parses `X.Y.Z` (an optional `-suffix` makes it a
/// pre-release of that core). Returns the comparable core.
pub fn parse_version(text: &str) -> Option<([u64; 3], bool)> {
    let (core, prerelease) = match text.split_once('-') {
        Some((core, _)) => (core, true),
        None => (text, false),
    };
    let mut parts = core.split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        *slot = parts.next()?.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some((out, prerelease))
}

/// Whether `target` is strictly newer than `current`.
pub fn is_newer(target: &str, current: &str) -> Option<bool> {
    let (t, t_pre) = parse_version(target)?;
    let (c, c_pre) = parse_version(current)?;
    Some(t > c || (t == c && c_pre && !t_pre))
}

/// Parses an ISO-8601 timestamp
/// (`YYYY-MM-DDTHH:MM:SS[.fff][Z|±HH:MM]`) to unix seconds.
pub fn parse_iso8601(text: &str) -> Option<i64> {
    let (date, rest) = text.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (time, offset_secs) = if let Some(t) = rest.strip_suffix('Z') {
        (t, 0i64)
    } else if let Some(idx) = rest.rfind(['+', '-']) {
        if idx == 0 {
            return None;
        }
        let (t, off) = rest.split_at(idx);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let mut o = off[1..].split(':');
        let oh: i64 = o.next()?.parse().ok()?;
        let om: i64 = o.next().unwrap_or("0").parse().ok()?;
        (t, sign * (oh * 3600 + om * 60))
    } else {
        (rest, 0)
    };
    let time = time.split('.').next()?;
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next()?.parse().ok()?;
    let second: i64 = t.next().unwrap_or("0").parse().ok()?;
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days since epoch (Howard Hinnant's civil algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset_secs)
}

/// Deterministic per-device jitter in `0..=MAX_JITTER_SECS`,
/// seeded by device identity + target so a fleet spreads
/// out but one device's delay is stable across restarts.
pub fn jitter_secs(seed: &str) -> u64 {
    let digest = Sha256::digest(seed.as_bytes());
    let n = u64::from_be_bytes(digest[..8].try_into().unwrap());
    n % (MAX_JITTER_SECS + 1)
}

/// Seconds to wait before executing: until the scheduled
/// time plus jitter, or zero for an immediate instruction.
/// A schedule already in the past executes now (the device
/// was offline at the appointed time; the fork's queue
/// delivers on reconnect the same way).
pub fn delay_secs(now: i64, schedule_time: Option<i64>, seed: &str) -> u64 {
    match schedule_time {
        None => 0,
        Some(at) if at <= now => 0,
        Some(at) => (at - now) as u64 + jitter_secs(seed),
    }
}

/// The tarball URL for a version under a release base.
pub fn tarball_url(base: &str, version: &str) -> String {
    if base.contains("{version}") {
        return base.replace("{version}", version);
    }
    format!(
        "{}/v{version}/reflexion-edge-{version}-{RELEASE_TARGET}.tar.gz",
        base.trim_end_matches('/')
    )
}

/// What the executor does once the swap is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartAction {
    /// Exit the process; the launcher starts the new binary.
    ExitProcess,
    /// Record only (tests, dry inspection).
    RecordOnly,
}

/// Executes accepted instructions against an install layout.
#[derive(Debug, Clone)]
pub struct Executor {
    /// Agent state directory (upgrade.json lives here).
    pub state_dir: PathBuf,
    /// Install layout root (`versions/`, `current`,
    /// `previous`).
    pub install_dir: PathBuf,
    /// Running reflexion version.
    pub current_version: String,
    /// Path of the running binary (for layout bootstrap).
    pub current_exe: PathBuf,
    /// Default download base.
    pub release_base: String,
    /// Whether this process runs under the launcher. An
    /// upgrade without the watcher has no rollback, so it
    /// is refused.
    pub under_launcher: bool,
    /// Restart behaviour after the swap.
    pub restart: RestartAction,
}

impl Executor {
    /// The production executor, from the environment the
    /// launcher and the Ansible unit set.
    pub fn from_env(state_dir: &Path) -> Executor {
        Executor {
            state_dir: state_dir.to_path_buf(),
            install_dir: std::env::var_os("REFLEXION_AGENT_INSTALL_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/usr/local/lib/reflexion-agent")),
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            current_exe: std::env::current_exe()
                .unwrap_or_else(|_| PathBuf::from("reflexion-agent")),
            release_base: std::env::var("REFLEXION_RELEASE_BASE")
                .unwrap_or_else(|_| DEFAULT_RELEASE_BASE.to_string()),
            under_launcher: std::env::var_os("REFLEXION_AGENT_LAUNCHER").is_some(),
            restart: RestartAction::ExitProcess,
        }
    }

    /// Validates and records an instruction; returns the
    /// delay before execution. Refusals are recorded in the
    /// audit state too — an operator must see a refused
    /// downgrade, not silence.
    pub fn accept(&self, instruction: &Instruction, seed: &str) -> Result<u64, String> {
        let mut state = UpgradeState {
            phase: "scheduled".to_string(),
            current_version: self.current_version.clone(),
            target_version: instruction.version.clone(),
            sha256: instruction.sha256.clone(),
            force: instruction.force,
            schedule_time: instruction.schedule_time,
            release_base: instruction.release_base.clone(),
            deadline: None,
            detail: String::new(),
            updated_at: unix_now(),
            history: load_state(&self.state_dir)
                .map(|old| old.history)
                .unwrap_or_default(),
        };
        let refuse = |state: &mut UpgradeState, reason: String| -> String {
            state.transition("refused", reason.clone());
            let _ = save_state(&self.state_dir, state);
            reason
        };
        if parse_version(&instruction.version).is_none() {
            return Err(refuse(
                &mut state,
                format!("unparseable target version: {}", instruction.version),
            ));
        }
        if instruction.sha256.len() != 64
            || !instruction.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(refuse(
                &mut state,
                "sha256 is not 64 hex characters".to_string(),
            ));
        }
        match is_newer(&instruction.version, &self.current_version) {
            Some(true) => {}
            Some(false) if instruction.force => {}
            Some(false) => {
                return Err(refuse(
                    &mut state,
                    format!(
                        "target {} is not newer than running {}; \
                         refusing without force",
                        instruction.version, self.current_version
                    ),
                ));
            }
            None => {
                return Err(refuse(
                    &mut state,
                    format!(
                        "cannot compare versions {} / {}",
                        instruction.version, self.current_version
                    ),
                ));
            }
        }
        if !self.under_launcher {
            return Err(refuse(
                &mut state,
                "not running under the upgrade launcher; an upgrade \
                 without the rollback watcher is refused"
                    .to_string(),
            ));
        }
        let delay = delay_secs(unix_now(), instruction.schedule_time, seed);
        state.transition(
            "scheduled",
            format!(
                "upgrade to {} accepted{}",
                instruction.version,
                if delay > 0 {
                    format!("; executing in {delay}s")
                } else {
                    "; executing now".to_string()
                }
            ),
        );
        save_state(&self.state_dir, &state)?;
        Ok(delay)
    }

    /// Downloads, verifies, stages and swaps. On success the
    /// phase is `awaiting-restart` and the restart action
    /// fires. Every failure leaves the running binary
    /// untouched and the reason in the audit state.
    pub fn execute(&self) -> Result<(), String> {
        let mut state =
            load_state(&self.state_dir).ok_or("no accepted upgrade instruction to execute")?;
        if state.phase != "scheduled" && state.phase != "downloading" {
            return Err(format!("upgrade phase {} is not executable", state.phase));
        }
        let base = state
            .release_base
            .clone()
            .unwrap_or_else(|| self.release_base.clone());
        let url = tarball_url(&base, &state.target_version);
        state.transition("downloading", format!("downloading {url}"));
        save_state(&self.state_dir, &state)?;

        let fail = |state: &mut UpgradeState, phase: &str, reason: String| -> String {
            state.transition(phase, reason.clone());
            let _ = save_state(&self.state_dir, state);
            reason
        };

        let bytes = match download(&url) {
            Ok(bytes) => bytes,
            Err(err) => return Err(fail(&mut state, "failed", err)),
        };
        let actual = hex(&Sha256::digest(&bytes));
        if actual != state.sha256 {
            let pinned = state.sha256.clone();
            return Err(fail(
                &mut state,
                "refused",
                format!(
                    "checksum mismatch: backend pinned {pinned}, download is {actual}; \
                     refusing the tarball"
                ),
            ));
        }
        let binary = match extract_agent_binary(&bytes) {
            Ok(binary) => binary,
            Err(err) => return Err(fail(&mut state, "failed", err)),
        };
        if let Err(err) = self.stage_and_swap(&state, &binary) {
            return Err(fail(&mut state, "failed", err));
        }
        state.transition(
            "awaiting-restart",
            format!(
                "reflexion-agent {} staged and swapped in; restarting",
                state.target_version
            ),
        );
        save_state(&self.state_dir, &state)?;
        if self.restart == RestartAction::ExitProcess {
            eprintln!(
                "upgrade: swapped to {}; exiting for the launcher to start it",
                state.target_version
            );
            std::process::exit(RESTART_EXIT_CODE);
        }
        Ok(())
    }

    /// Writes the new binary into the layout, sanity-checks
    /// it, points `previous` at the running version and
    /// atomically repoints `current`.
    fn stage_and_swap(&self, state: &UpgradeState, binary: &[u8]) -> Result<(), String> {
        let versions = self.install_dir.join("versions");
        let target_dir = versions.join(&state.target_version);
        std::fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
        let staged = target_dir.join("reflexion-agent.tmp");
        std::fs::write(&staged, binary).map_err(|e| e.to_string())?;
        set_executable(&staged)?;
        // The staged binary must at least start and report
        // the target version before it can become current;
        // the launcher's health gate covers the rest.
        let mut command = std::process::Command::new(&staged);
        command
            .arg("--version")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let output = spawn_retrying_busy(&mut command)
            .and_then(|child| child.wait_with_output())
            .map_err(|e| format!("staged binary does not run: {e}"))?;
        let reported = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() || !reported.contains(&state.target_version) {
            let _ = std::fs::remove_file(&staged);
            return Err(format!(
                "staged binary reports {reported:?}, expected version {}",
                state.target_version
            ));
        }
        std::fs::rename(&staged, target_dir.join("reflexion-agent")).map_err(|e| e.to_string())?;

        // Bootstrap `previous` from the running binary when
        // the layout has no copy of it yet (first upgrade
        // after a manual install).
        let current_dir = versions.join(&self.current_version);
        if !current_dir.join("reflexion-agent").exists() {
            std::fs::create_dir_all(&current_dir).map_err(|e| e.to_string())?;
            std::fs::copy(&self.current_exe, current_dir.join("reflexion-agent"))
                .map_err(|e| format!("cannot preserve running binary: {e}"))?;
            set_executable(&current_dir.join("reflexion-agent"))?;
        }
        point_symlink(
            &self.install_dir.join("previous"),
            &Path::new("versions").join(&self.current_version),
        )?;
        point_symlink(
            &self.install_dir.join("current"),
            &Path::new("versions").join(&state.target_version),
        )
    }
}

/// How long a spawn keeps retrying while the binary is
/// momentarily busy (`ETXTBSY`). The holder is a transient
/// pre-exec child (below), so this only has to outlast a
/// scheduling delay, not a real writer.
const BUSY_RETRY_BUDGET: Duration = Duration::from_secs(2);

/// Spawns `command`, retrying briefly on `ETXTBSY`
/// ("Text file busy").
///
/// Executing a file fails with `ETXTBSY` while *any* process
/// holds it open for writing — including a child another
/// thread forked during the write window, which inherits the
/// write descriptor and holds it until its own `execve`
/// closes it (`O_CLOEXEC`). The writer here has already
/// closed its handle; the busy holder is that pre-exec child,
/// and under load it may not be scheduled to exec for a
/// while. Neither `fsync` nor write-then-rename helps (the
/// inherited descriptor names the same inode), and no lock
/// can stop unrelated threads or processes from forking, so
/// a bounded retry on this one errno is the fix: the holder
/// is gone by construction once it execs or exits. Measured
/// with a spawn-load harness: 935 of 18,000 execs of
/// just-written scripts failed `ETXTBSY` without the retry.
///
/// Both call sites execute a binary this stack just wrote —
/// the staged `--version` check (the agent process spawns
/// subprocesses constantly while an upgrade stages) and the
/// launcher starting `current` — so a spurious busy error
/// would fail an upgrade, or roll a healthy one back. Any
/// other error, and a busy error outlasting the budget,
/// returns immediately to the caller's existing failure path.
fn spawn_retrying_busy(
    command: &mut std::process::Command,
) -> std::io::Result<std::process::Child> {
    spawn_retrying_busy_within(command, BUSY_RETRY_BUDGET)
}

fn spawn_retrying_busy_within(
    command: &mut std::process::Command,
    budget: Duration,
) -> std::io::Result<std::process::Child> {
    let deadline = std::time::Instant::now() + budget;
    loop {
        match command.spawn() {
            Err(err) if is_text_file_busy(&err) && std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

fn is_text_file_busy(err: &std::io::Error) -> bool {
    // ETXTBSY is 26 on Linux; `ErrorKind::ExecutableFileBusy`
    // is the portable spelling of the same condition.
    err.kind() == std::io::ErrorKind::ExecutableFileBusy
}

fn set_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Atomically repoints a symlink (create-temp + rename).
fn point_symlink(link: &Path, target: &Path) -> Result<(), String> {
    let tmp = link.with_extension("tmp-link");
    let _ = std::fs::remove_file(&tmp);
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, &tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, link).map_err(|e| e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads the tarball. HTTPS via the same rustls stack as
/// the rest of the agent; the checksum, not the transport,
/// is the trust anchor.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let response = reqwest::Client::new()
            .get(url)
            .header(
                "User-Agent",
                format!("reflexion-agent/{}", env!("CARGO_PKG_VERSION")),
            )
            .send()
            .await
            .map_err(|e| format!("download failed: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("download failed: HTTP {}", response.status()));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| format!("download failed: {e}"))?;
        if bytes.len() > MAX_TARBALL_BYTES {
            return Err(format!("tarball exceeds {MAX_TARBALL_BYTES} bytes"));
        }
        Ok(bytes.to_vec())
    })
}

/// Extracts `bin/reflexion-agent` from the edge tarball
/// (ustar inside gzip). Only that one member is read; no
/// other path in the archive is ever written to disk, so a
/// hostile archive has no traversal surface.
pub fn extract_agent_binary(tarball: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = flate2::read::GzDecoder::new(tarball);
    let mut tar = Vec::new();
    decoder
        .by_ref()
        .take((MAX_TARBALL_BYTES * 4) as u64)
        .read_to_end(&mut tar)
        .map_err(|e| format!("tarball is not valid gzip: {e}"))?;
    let mut offset = 0usize;
    while offset + 512 <= tar.len() {
        let header = &tar[offset..offset + 512];
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let name = tar_field(&header[0..100]);
        let prefix = tar_field(&header[345..500]);
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let size = tar_octal(&header[124..136])
            .ok_or_else(|| format!("tar member {path} has a bad size field"))?;
        let typeflag = header[156];
        let data_start = offset + 512;
        let data_end = data_start
            .checked_add(size)
            .filter(|end| *end <= tar.len())
            .ok_or_else(|| format!("tar member {path} overruns the archive"))?;
        let is_agent = (typeflag == b'0' || typeflag == 0)
            && (path == "bin/reflexion-agent" || path.ends_with("/bin/reflexion-agent"));
        if is_agent {
            return Ok(tar[data_start..data_end].to_vec());
        }
        offset = data_start + size.div_ceil(512) * 512;
    }
    Err("tarball contains no bin/reflexion-agent".to_string())
}

fn tar_field(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).trim().to_string()
}

fn tar_octal(field: &[u8]) -> Option<usize> {
    let text = tar_field(field);
    if text.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(text.trim(), 8).ok()
}

/// Records the health proof: the (possibly new) agent
/// answered a backend poll. Called from the
/// `get-device-info` handler, which the backend sends right
/// after the channel opens — so the marker means "connected
/// and speaking the protocol", not merely "process up".
pub fn note_connected(state_dir: &Path, running_version: &str) {
    let Some(state) = load_state(state_dir) else {
        return;
    };
    if state.phase == "pending-health" && state.target_version == running_version {
        let marker = json!({ "version": running_version, "at": unix_now() });
        let _ = std::fs::write(health_marker_path(state_dir), marker.to_string());
    }
}

fn health_marker_version(state_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(health_marker_path(state_dir)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Launcher configuration.
#[derive(Debug, Clone)]
pub struct LaunchConfig {
    /// Agent state directory.
    pub state_dir: PathBuf,
    /// Install layout root.
    pub install_dir: PathBuf,
    /// Health window for a pending upgrade.
    pub health_window: Duration,
    /// Supervision poll interval.
    pub poll: Duration,
}

impl LaunchConfig {
    /// From the environment the Ansible unit sets.
    pub fn from_env(state_dir: &Path) -> LaunchConfig {
        LaunchConfig {
            state_dir: state_dir.to_path_buf(),
            install_dir: std::env::var_os("REFLEXION_AGENT_INSTALL_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/usr/local/lib/reflexion-agent")),
            health_window: Duration::from_secs(
                std::env::var("REFLEXION_UPGRADE_HEALTH_SECS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(DEFAULT_HEALTH_WINDOW_SECS),
            ),
            poll: Duration::from_millis(250),
        }
    }
}

/// The rollback watcher: supervises
/// `<install-dir>/current/reflexion-agent <args...>`,
/// committing or rolling back a pending upgrade by the
/// health marker, and otherwise exiting with the child's
/// status so systemd's restart policy stays in charge.
/// Returns the exit code to report.
pub fn launch(config: &LaunchConfig, args: &[String]) -> i32 {
    loop {
        // Arm the health gate when the previous process
        // swapped a new binary in.
        if let Some(mut state) = load_state(&config.state_dir) {
            if state.phase == "awaiting-restart" {
                let _ = std::fs::remove_file(health_marker_path(&config.state_dir));
                state.deadline = Some(unix_now() + config.health_window.as_secs() as i64);
                state.transition(
                    "pending-health",
                    format!(
                        "starting {}; it must reconnect within {}s",
                        state.target_version,
                        config.health_window.as_secs()
                    ),
                );
                let _ = save_state(&config.state_dir, &state);
            }
        }
        let binary = config.install_dir.join("current/reflexion-agent");
        let mut command = std::process::Command::new(&binary);
        command
            .args(args)
            .env("REFLEXION_AGENT_LAUNCHER", "1")
            .env("REFLEXION_AGENT_INSTALL_DIR", &config.install_dir)
            .env("REFLEXION_AGENT_STATE", &config.state_dir);
        let mut child = match spawn_retrying_busy(&mut command) {
            Ok(child) => child,
            Err(err) => {
                eprintln!("launcher: cannot start {}: {err}", binary.display());
                // A current binary that cannot even spawn
                // during a pending upgrade is a rollback
                // case, not a systemd restart loop.
                if rollback_if_pending(config, &format!("new binary does not start: {err}")) {
                    continue;
                }
                return 1;
            }
        };
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let state = load_state(&config.state_dir);
                    match state.as_ref().map(|s| s.phase.as_str()) {
                        // The old agent swapped and exited:
                        // start the new binary.
                        Some("awaiting-restart") => break,
                        Some("pending-health") => {
                            if healthy(config) {
                                commit(config);
                                return status.code().unwrap_or(1);
                            }
                            if rollback_if_pending(
                                config,
                                &format!("new agent exited ({status}) before reconnecting"),
                            ) {
                                break;
                            }
                            return status.code().unwrap_or(1);
                        }
                        _ => return status.code().unwrap_or(1),
                    }
                }
                Ok(None) => {
                    if let Some(state) = load_state(&config.state_dir) {
                        if state.phase == "pending-health" {
                            if healthy(config) {
                                commit(config);
                            } else if state.deadline.is_some_and(|deadline| unix_now() > deadline) {
                                eprintln!(
                                    "launcher: {} did not reconnect within the health \
                                     window; rolling back",
                                    state.target_version
                                );
                                let _ = child.kill();
                                let _ = child.wait();
                                if rollback_if_pending(
                                    config,
                                    "new agent did not reconnect within the health window",
                                ) {
                                    break;
                                }
                                return 1;
                            }
                        }
                    }
                    std::thread::sleep(config.poll);
                }
                Err(err) => {
                    eprintln!("launcher: cannot wait on the agent: {err}");
                    return 1;
                }
            }
        }
    }
}

fn healthy(config: &LaunchConfig) -> bool {
    let Some(state) = load_state(&config.state_dir) else {
        return false;
    };
    health_marker_version(&config.state_dir).as_deref() == Some(state.target_version.as_str())
}

fn commit(config: &LaunchConfig) {
    if let Some(mut state) = load_state(&config.state_dir) {
        if state.phase == "pending-health" {
            state.deadline = None;
            state.current_version = state.target_version.clone();
            state.transition(
                "committed",
                format!(
                    "reflexion-agent {} reconnected; upgrade committed",
                    state.target_version
                ),
            );
            let _ = save_state(&config.state_dir, &state);
            eprintln!("launcher: upgrade to {} committed", state.target_version);
        }
    }
}

/// Restores `previous` as `current` when an upgrade is
/// pending health; returns whether a rollback happened (the
/// caller then respawns).
fn rollback_if_pending(config: &LaunchConfig, cause: &str) -> bool {
    let Some(mut state) = load_state(&config.state_dir) else {
        return false;
    };
    if state.phase != "pending-health" && state.phase != "awaiting-restart" {
        return false;
    }
    let previous = config.install_dir.join("previous");
    let Ok(target) = std::fs::read_link(&previous) else {
        eprintln!("launcher: no previous version to roll back to");
        return false;
    };
    if let Err(err) = point_symlink(&config.install_dir.join("current"), &target) {
        eprintln!("launcher: rollback failed: {err}");
        return false;
    }
    state.deadline = None;
    state.transition(
        "rolled-back",
        format!("{cause}; restored {}", state.current_version),
    );
    let _ = save_state(&config.state_dir, &state);
    eprintln!(
        "launcher: rolled back to {} ({cause})",
        state.current_version
    );
    true
}

/// Resumes an accepted-but-not-executed instruction after a
/// daemon restart (the schedule survives in `upgrade.json`).
/// Spawns the executor thread; returns whether one was
/// resumed. Execution exits the process for the launcher,
/// exactly like a freshly accepted instruction.
pub fn resume_pending(state_dir: &Path, seed: &str) -> bool {
    let Some(state) = load_state(state_dir) else {
        return false;
    };
    if state.phase != "scheduled" && state.phase != "downloading" {
        return false;
    }
    let executor = Executor::from_env(state_dir);
    if !executor.under_launcher {
        return false;
    }
    let delay = delay_secs(unix_now(), state.schedule_time, seed);
    eprintln!(
        "upgrade: resuming scheduled upgrade to {} in {delay}s",
        state.target_version
    );
    spawn_executor(executor, delay);
    true
}

/// Runs the executor after `delay` on its own thread.
pub fn spawn_executor(executor: Executor, delay: u64) {
    std::thread::spawn(move || {
        if delay > 0 {
            std::thread::sleep(Duration::from_secs(delay));
        }
        if let Err(err) = executor.execute() {
            eprintln!("upgrade: {err}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    fn write_script(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Builds a minimal ustar.gz with one member.
    fn tarball(member: &str, data: &[u8]) -> Vec<u8> {
        let mut tar = Vec::new();
        let mut header = [0u8; 512];
        header[..member.len()].copy_from_slice(member.as_bytes());
        let size = format!("{:011o}\0", data.len());
        header[124..124 + size.len()].copy_from_slice(size.as_bytes());
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        tar.extend_from_slice(&header);
        tar.extend_from_slice(data);
        tar.resize(tar.len() + (512 - data.len() % 512) % 512, 0);
        tar.resize(tar.len() + 1024, 0);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar).unwrap();
        gz.finish().unwrap()
    }

    /// Serves `body` once over HTTP on a loopback port;
    /// returns the release-base URL template.
    fn fake_release_server(body: Vec<u8>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/releases")
    }

    fn fixture(current: &str) -> (tempfile::TempDir, Executor) {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let install_dir = dir.path().join("install");
        std::fs::create_dir_all(&state_dir).unwrap();
        // Layout: versions/<current> + current/previous.
        let old = install_dir.join(format!("versions/{current}/reflexion-agent"));
        write_script(
            &old,
            &format!("echo 'reflexion-agent {current} (protocol 6.5.1)'"),
        );
        point_symlink(
            &install_dir.join("current"),
            &Path::new("versions").join(current),
        )
        .unwrap();
        point_symlink(
            &install_dir.join("previous"),
            &Path::new("versions").join(current),
        )
        .unwrap();
        let executor = Executor {
            state_dir,
            install_dir,
            current_version: current.to_string(),
            current_exe: old,
            release_base: String::new(),
            under_launcher: true,
            restart: RestartAction::RecordOnly,
        };
        (dir, executor)
    }

    fn instruction(version: &str, sha: String) -> Instruction {
        Instruction {
            version: version.to_string(),
            sha256: sha,
            force: false,
            schedule_time: None,
            release_base: None,
        }
    }

    #[test]
    fn happy_path_download_verify_swap() {
        let (_dir, mut executor) = fixture("0.1.0");
        let new_binary = "#!/bin/sh\necho 'reflexion-agent 0.2.0 (protocol 6.5.1)'\n";
        let body = tarball(
            "reflexion-edge-0.2.0/bin/reflexion-agent",
            new_binary.as_bytes(),
        );
        let sha = hex(&Sha256::digest(&body));
        executor.release_base = fake_release_server(body);
        let delay = executor
            .accept(&instruction("0.2.0", sha), "device-1")
            .unwrap();
        assert_eq!(delay, 0);
        executor.execute().unwrap();
        let state = load_state(&executor.state_dir).unwrap();
        assert_eq!(state.phase, "awaiting-restart");
        let current = std::fs::read_link(executor.install_dir.join("current")).unwrap();
        assert_eq!(current, Path::new("versions/0.2.0"));
        let previous = std::fs::read_link(executor.install_dir.join("previous")).unwrap();
        assert_eq!(previous, Path::new("versions/0.1.0"));
        assert!(executor
            .install_dir
            .join("versions/0.2.0/reflexion-agent")
            .exists());
    }

    #[test]
    fn checksum_mismatch_is_refused_and_nothing_swaps() {
        let (_dir, mut executor) = fixture("0.1.0");
        let body = tarball("bin/reflexion-agent", b"#!/bin/sh\necho 0.2.0\n");
        executor.release_base = fake_release_server(body);
        executor
            .accept(&instruction("0.2.0", "0".repeat(64)), "device-1")
            .unwrap();
        let err = executor.execute().unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
        let state = load_state(&executor.state_dir).unwrap();
        assert_eq!(state.phase, "refused");
        let current = std::fs::read_link(executor.install_dir.join("current")).unwrap();
        assert_eq!(current, Path::new("versions/0.1.0"));
    }

    #[test]
    fn downgrade_refused_unless_forced() {
        let (_dir, executor) = fixture("0.2.0");
        let err = executor
            .accept(&instruction("0.1.0", "a".repeat(64)), "device-1")
            .unwrap_err();
        assert!(err.contains("not newer"), "{err}");
        assert_eq!(load_state(&executor.state_dir).unwrap().phase, "refused");
        let mut forced = instruction("0.1.0", "a".repeat(64));
        forced.force = true;
        executor.accept(&forced, "device-1").unwrap();
        assert_eq!(load_state(&executor.state_dir).unwrap().phase, "scheduled");
    }

    #[test]
    fn missing_checksum_and_no_launcher_are_refused() {
        let params = json!({ "version": "0.2.0" });
        assert!(Instruction::from_params(&params).is_err());
        let (_dir, mut executor) = fixture("0.1.0");
        executor.under_launcher = false;
        let err = executor
            .accept(&instruction("0.2.0", "b".repeat(64)), "device-1")
            .unwrap_err();
        assert!(err.contains("launcher"), "{err}");
    }

    #[test]
    fn scheduled_time_delays_with_bounded_jitter() {
        let now = 1_700_000_000;
        assert_eq!(delay_secs(now, None, "dev"), 0);
        assert_eq!(delay_secs(now, Some(now - 60), "dev"), 0);
        let delay = delay_secs(now, Some(now + 3600), "dev");
        assert!((3600..=3600 + MAX_JITTER_SECS).contains(&delay), "{delay}");
        // Stable for one device, spread across devices.
        assert_eq!(delay, delay_secs(now, Some(now + 3600), "dev"));
        let seeds: Vec<u64> = (0..20)
            .map(|i| jitter_secs(&format!("device-{i}")))
            .collect();
        assert!(seeds.iter().all(|j| *j <= MAX_JITTER_SECS));
        assert!(seeds.iter().collect::<std::collections::HashSet<_>>().len() > 5);
    }

    #[test]
    fn iso8601_parsing() {
        assert_eq!(parse_iso8601("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso8601("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(parse_iso8601("2026-12-12T12:00:00.500Z"), Some(1797076800));
        assert_eq!(parse_iso8601("not a date"), None);
    }

    /// Layout with old/new scripts and a pending upgrade, for
    /// the launcher scenarios.
    fn launcher_fixture(new_body: &str) -> (tempfile::TempDir, LaunchConfig) {
        let (dir, executor) = fixture("0.1.0");
        let new = executor.install_dir.join("versions/0.2.0/reflexion-agent");
        write_script(&new, new_body);
        point_symlink(
            &executor.install_dir.join("current"),
            Path::new("versions/0.2.0"),
        )
        .unwrap();
        let state = UpgradeState {
            phase: "awaiting-restart".to_string(),
            current_version: "0.1.0".to_string(),
            target_version: "0.2.0".to_string(),
            sha256: "c".repeat(64),
            force: false,
            schedule_time: None,
            release_base: None,
            deadline: None,
            detail: String::new(),
            updated_at: unix_now(),
            history: Vec::new(),
        };
        save_state(&executor.state_dir, &state).unwrap();
        let config = LaunchConfig {
            state_dir: executor.state_dir.clone(),
            install_dir: executor.install_dir.clone(),
            health_window: Duration::from_secs(2),
            poll: Duration::from_millis(20),
        };
        (dir, config)
    }

    #[test]
    fn launcher_commits_when_new_agent_reconnects() {
        // The new "agent" writes the health marker (what
        // note_connected does on a backend poll) and exits 0.
        let (_dir, config) = launcher_fixture(
            "printf '{\"version\":\"0.2.0\",\"at\":1}' > \"$REFLEXION_AGENT_STATE/upgrade-health.json\"\nexit 0",
        );
        let code = launch(&config, &["run".to_string()]);
        assert_eq!(code, 0);
        let state = load_state(&config.state_dir).unwrap();
        assert_eq!(state.phase, "committed");
        let current = std::fs::read_link(config.install_dir.join("current")).unwrap();
        assert_eq!(current, Path::new("versions/0.2.0"));
    }

    #[test]
    fn launcher_rolls_back_on_crash_on_start() {
        let (_dir, config) = launcher_fixture("exit 1");
        let code = launch(&config, &["run".to_string()]);
        // The previous binary (a --version script) runs and
        // exits 0 after the rollback.
        assert_eq!(code, 0);
        let state = load_state(&config.state_dir).unwrap();
        assert_eq!(state.phase, "rolled-back");
        assert!(state.detail.contains("exited"), "{}", state.detail);
        let current = std::fs::read_link(config.install_dir.join("current")).unwrap();
        assert_eq!(current, Path::new("versions/0.1.0"));
    }

    #[test]
    fn launcher_rolls_back_on_reconnect_timeout() {
        let (_dir, config) = launcher_fixture("sleep 30");
        let started = std::time::Instant::now();
        let code = launch(&config, &["run".to_string()]);
        assert_eq!(code, 0);
        assert!(started.elapsed() < Duration::from_secs(10));
        let state = load_state(&config.state_dir).unwrap();
        assert_eq!(state.phase, "rolled-back");
        assert!(
            state.detail.contains("did not reconnect"),
            "{}",
            state.detail
        );
        let current = std::fs::read_link(config.install_dir.join("current")).unwrap();
        assert_eq!(current, Path::new("versions/0.1.0"));
    }

    /// Regression for the patch-122 pre-commit failure:
    /// `launcher_rolls_back_on_crash_on_start` died with
    /// ETXTBSY because a child forked by a parallel test
    /// during `write_script` inherited the write descriptor
    /// and had not exec'd yet when the launcher spawned the
    /// just-written script. Holding the file open for
    /// writing reproduces that holder deterministically.
    #[test]
    fn spawn_retries_while_binary_is_text_file_busy() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("reflexion-agent");
        write_script(&script, "exit 0");
        // The busy holder: an open write descriptor, released
        // shortly after the spawn starts retrying.
        let holder = std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(holder);
        });
        let mut command = std::process::Command::new(&script);
        let mut child = spawn_retrying_busy(&mut command)
            .expect("spawn must outlast the transient busy holder");
        assert!(child.wait().unwrap().success());
        releaser.join().unwrap();
    }

    #[test]
    fn spawn_busy_retry_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("reflexion-agent");
        write_script(&script, "exit 0");
        let _holder = std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .unwrap();
        let mut command = std::process::Command::new(&script);
        let started = std::time::Instant::now();
        let err = spawn_retrying_busy_within(&mut command, Duration::from_millis(300))
            .expect_err("a holder that never releases must still fail");
        assert!(is_text_file_busy(&err), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
