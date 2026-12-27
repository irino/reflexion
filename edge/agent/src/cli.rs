// SPDX-License-Identifier: AGPL-3.0-or-later
//! The fwagent-parity command line: the commands the original
//! Python `fwagent` exposes that the Phase 4 CLI did not have
//! (`start`, `stop`, `reset`, `show`, `dump`, `cli`,
//! `configure`), plus the argument parser they share with
//! `main` and the extended `version` output.
//!
//! The semantic mapping to the original — including the
//! conscious deviations (no Pyro RPC, systemd-owned
//! service lifecycle) — is documented
//! in `docs/internal-design.md` ("fwagent CLI parity").
//!
//! Handlers return `(exit code, output)` and print nothing
//! themselves, so tests can assert on both.

use crate::applier::Applier;
use crate::config::{AgentConfig, Identity};
use crate::control;
use crate::dump;
use crate::edge::{ControlPlane, DataPlane, EdgePlan};
use crate::sysinfo;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

// ----------------------------------------------------------------
// Argument parsing
//
// One parser for every subcommand. Long option names are
// normalized (`_` → `-`) so the original's spellings
// (`--dont_stop_vpp`, `--script_file`) and this CLI's kebab-case
// spellings (`--dont-stop-vpp`) are the same option. Short
// options mirror the original's single letters and may be
// bundled (`-sq`).

/// What a short option does with the following text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShortKind {
    Flag,
    Value,
    Multi,
}

/// The option surface of one subcommand.
pub struct ArgSpec {
    /// Long options taking one value.
    pub value_opts: &'static [&'static str],
    /// Long options taking one or more values (`nargs='+'` in
    /// the original's argparse).
    pub multi_opts: &'static [&'static str],
    /// Long boolean flags.
    pub flag_opts: &'static [&'static str],
    /// (short letter, long name, kind) triples.
    pub shorts: &'static [(&'static str, &'static str, ShortKind)],
}

/// Long options accepted by every subcommand (parsed by `main`
/// into the agent configuration, or ignored: `--appl-id` is the
/// original's internal-use flag).
pub const GLOBAL_VALUE_OPTS: &[&str] = &[
    "state-dir",
    "machine-name",
    "server",
    "token",
    "broker",
    "bind",
    "port",
    "https-cert",
    "https-cert-key",
    "plane",
    "dataplane",
    "target",
    "appl-id",
];

/// The option spec of a subcommand (without the globals, which
/// `main` merges in before parsing).
pub fn spec_for(command: &str) -> ArgSpec {
    match command {
        "reset" => ArgSpec {
            value_opts: &[],
            multi_opts: &[],
            flag_opts: &["soft", "quiet", "pppoe"],
            shorts: &[
                ("s", "soft", ShortKind::Flag),
                ("q", "quiet", ShortKind::Flag),
                ("p", "pppoe", ShortKind::Flag),
            ],
        },
        "stop" => ArgSpec {
            value_opts: &[],
            multi_opts: &[],
            flag_opts: &["dont-stop-vpp", "dont-stop-applications", "quiet"],
            shorts: &[
                ("r", "dont-stop-vpp", ShortKind::Flag),
                ("a", "dont-stop-applications", ShortKind::Flag),
                ("q", "quiet", ShortKind::Flag),
            ],
        },
        "start" => ArgSpec {
            value_opts: &[],
            multi_opts: &[],
            flag_opts: &["quiet", "start-router", "start-applications"],
            shorts: &[
                ("q", "quiet", ShortKind::Flag),
                ("r", "start-router", ShortKind::Flag),
                ("a", "start-applications", ShortKind::Flag),
            ],
        },
        "run" | "daemon" => ArgSpec {
            value_opts: &["agent-conf", "debug-conf"],
            multi_opts: &[],
            flag_opts: &[],
            shorts: &[
                ("c", "agent-conf", ShortKind::Value),
                ("d", "debug-conf", ShortKind::Value),
            ],
        },
        "dump" => ArgSpec {
            value_opts: &["file", "path"],
            multi_opts: &[],
            flag_opts: &["clean-log", "full"],
            shorts: &[
                ("f", "file", ShortKind::Value),
                ("p", "path", ShortKind::Value),
                ("c", "clean-log", ShortKind::Flag),
            ],
        },
        "cli" => ArgSpec {
            value_opts: &["script-file", "template", "ifname"],
            multi_opts: &["api"],
            flag_opts: &["ignore-errors", "clean", "local", "quiet"],
            shorts: &[
                ("f", "script-file", ShortKind::Value),
                ("t", "template", ShortKind::Value),
                ("I", "ignore-errors", ShortKind::Flag),
                ("c", "clean", ShortKind::Flag),
                ("i", "api", ShortKind::Multi),
                ("l", "local", ShortKind::Flag),
                ("q", "quiet", ShortKind::Flag),
            ],
        },
        "simulate" => ArgSpec {
            value_opts: &["count"],
            multi_opts: &[],
            flag_opts: &["reconnect", "delete"],
            shorts: &[
                ("c", "count", ShortKind::Value),
                ("r", "reconnect", ShortKind::Flag),
                ("d", "delete", ShortKind::Flag),
            ],
        },
        "show" => ArgSpec {
            value_opts: &[
                "agent",
                "configuration",
                "networks",
                "database",
                "status",
                "watchdog",
                "healing",
            ],
            multi_opts: &[],
            flag_opts: &[],
            shorts: &[],
        },
        "plan" => ArgSpec {
            value_opts: &["ifname", "physical-ifname"],
            multi_opts: &[],
            flag_opts: &[],
            shorts: &[],
        },
        // The configure tree's options (AG-05), across all
        // its branches: the router branches' arguments, plus
        // the pppoe / jobs branches' (parsed so those paths
        // reach their not-supported answer, not a parse
        // error).
        "configure" => ArgSpec {
            value_opts: &[
                "type",
                "addr",
                "host-if-name",
                "dev-id",
                "vpp-if-name",
                "src-dev-id",
                "dest-vpp-if-name",
                "job-id",
                "request",
                "command",
                "job-error",
                "if-name",
                "user",
                "password",
                "mtu",
                "mru",
                "usepeerdns",
                "metric",
                "enabled",
                "nameserver1",
                "nameserver2",
            ],
            multi_opts: &[],
            flag_opts: &[
                "no-vppsb",
                "no-features",
                "no-ospf",
                "no-bgp",
                "tap",
                "ignore-errors",
            ],
            shorts: &[],
        },
        _ => ArgSpec {
            value_opts: &[],
            multi_opts: &[],
            flag_opts: &[],
            shorts: &[],
        },
    }
}

fn norm(name: &str) -> String {
    name.replace('_', "-")
}

/// Parsed subcommand arguments.
#[derive(Debug, Default)]
pub struct ParsedArgs {
    pub positional: Vec<String>,
    values: HashMap<String, Vec<String>>,
    flags: HashSet<String>,
}

impl ParsedArgs {
    /// The last value of a value option, if given.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .get(&norm(name))
            .and_then(|values| values.last())
            .map(String::as_str)
    }

    /// All values of a (possibly repeated) option.
    pub fn values_all(&self, name: &str) -> Vec<&str> {
        self.values
            .get(&norm(name))
            .map(|values| values.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    /// Whether a boolean flag was given.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.contains(&norm(name))
    }
}

/// Parses `args` (everything after the subcommand name) against
/// `spec` plus the global value options.
pub fn parse(args: &[String], spec: &ArgSpec) -> Result<ParsedArgs, String> {
    let mut value_opts: HashSet<String> = GLOBAL_VALUE_OPTS.iter().map(|n| norm(n)).collect();
    value_opts.extend(spec.value_opts.iter().map(|n| norm(n)));
    let multi_opts: HashSet<String> = spec.multi_opts.iter().map(|n| norm(n)).collect();
    value_opts.extend(multi_opts.iter().cloned());
    let flag_opts: HashSet<String> = spec.flag_opts.iter().map(|n| norm(n)).collect();
    let mut short_map: HashMap<char, (String, ShortKind)> = HashMap::new();
    for (short, long, kind) in spec.shorts {
        short_map.insert(short.chars().next().unwrap(), (norm(long), *kind));
    }

    let mut parsed = ParsedArgs::default();
    let mut i = 0;
    let mut only_positional = false;
    while i < args.len() {
        let token = &args[i];
        i += 1;
        if only_positional {
            parsed.positional.push(token.clone());
            continue;
        }
        if token == "--" {
            only_positional = true;
            continue;
        }
        if let Some(long) = token.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((name, value)) => (norm(name), Some(value.to_string())),
                None => (norm(long), None),
            };
            if flag_opts.contains(&name) {
                if inline.is_some() {
                    return Err(format!("--{name} takes no value"));
                }
                parsed.flags.insert(name);
            } else if multi_opts.contains(&name) {
                let mut values = Vec::new();
                if let Some(value) = inline {
                    values.push(value);
                }
                while i < args.len() && !looks_like_option(&args[i]) {
                    values.push(args[i].clone());
                    i += 1;
                }
                if values.is_empty() {
                    return Err(format!("--{name} requires at least one value"));
                }
                parsed.values.entry(name).or_default().extend(values);
            } else if value_opts.contains(&name) {
                let value = match inline {
                    Some(value) => value,
                    None => {
                        let value = args
                            .get(i)
                            .ok_or_else(|| format!("--{name} requires a value"))?;
                        i += 1;
                        value.clone()
                    }
                };
                parsed.values.entry(name).or_default().push(value);
            } else {
                return Err(format!("unknown option --{name}"));
            }
            continue;
        }
        if token.len() > 1
            && token.starts_with('-')
            && !token[1..].starts_with(|c: char| c.is_ascii_digit())
        {
            // Short option cluster: flags may bundle; a value
            // option consumes the rest of the token or the next
            // token and ends the cluster.
            let chars: Vec<char> = token[1..].chars().collect();
            let mut j = 0;
            while j < chars.len() {
                let letter = chars[j];
                let Some((name, kind)) = short_map.get(&letter) else {
                    return Err(format!("unknown option -{letter}"));
                };
                let name = name.clone();
                match kind {
                    ShortKind::Flag => {
                        parsed.flags.insert(name);
                        j += 1;
                    }
                    ShortKind::Value => {
                        let rest: String = chars[j + 1..].iter().collect();
                        let value = if !rest.is_empty() {
                            rest.trim_start_matches('=').to_string()
                        } else {
                            let value = args
                                .get(i)
                                .ok_or_else(|| format!("-{letter} requires a value"))?;
                            i += 1;
                            value.clone()
                        };
                        parsed.values.entry(name).or_default().push(value);
                        j = chars.len();
                    }
                    ShortKind::Multi => {
                        let mut values = Vec::new();
                        let rest: String = chars[j + 1..].iter().collect();
                        if !rest.is_empty() {
                            values.push(rest);
                        }
                        while i < args.len() && !looks_like_option(&args[i]) {
                            values.push(args[i].clone());
                            i += 1;
                        }
                        if values.is_empty() {
                            return Err(format!("-{letter} requires at least one value"));
                        }
                        parsed.values.entry(name).or_default().extend(values);
                        j = chars.len();
                    }
                }
            }
            continue;
        }
        parsed.positional.push(token.clone());
    }
    Ok(parsed)
}

fn looks_like_option(token: &str) -> bool {
    token.len() > 1 && token.starts_with('-')
}

// ----------------------------------------------------------------
// SHA-256 (for `show --configuration signature`)
//
// The original prints a hash of the device configuration that
// the backend compares against its own. No hash crate is among
// the agent's dependencies, so the digest is implemented here
// (FIPS 180-4) and pinned by known-answer tests.

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Computes the SHA-256 digest of `data` as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

// ----------------------------------------------------------------
// Shared rendering

/// Renders an [`EdgePlan`] in the section format `plan` prints.
/// Shared by `plan` and the `cli` command.
pub fn plan_text(plan: &EdgePlan) -> String {
    let mut out = String::new();
    let sections: [(&str, &[String]); 7] = [
        ("vpp cli", &plan.vpp_cli),
        ("frr config", &plan.frr_config),
        ("zebra-rs config", &plan.routing_yaml),
        ("zebra-rs system config", &plan.system_config),
        ("vpp api", &plan.vpp_api),
        ("host config", &plan.host_config),
        ("host commands", &plan.host_commands),
    ];
    for (title, lines) in sections {
        out.push_str(&format!("# {title}\n"));
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("# cradle punt\n");
    for iface in &plan.cradle_punt.interfaces {
        out.push_str(&format!("cradle-punt attach {iface}\n"));
    }
    for addr in &plan.cradle_punt.local_addresses {
        out.push_str(&format!("cradle-punt local {addr}\n"));
    }
    for routed in &plan.cradle_punt.routed_interfaces {
        out.push_str(&format!("cradle-punt routed {routed}\n"));
    }
    out.push_str("# host files\n");
    for file in &plan.host_files {
        out.push_str(&format!("{} mode {:04o}\n", file.path, file.mode));
        out.push_str(&file.content);
        if !file.content.ends_with('\n') {
            out.push('\n');
        }
    }
    out.push_str("# notes\n");
    for line in &plan.notes {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Parses a request-set document (a bare array or an object
/// with a `requests` array) — the shape `plan` and `cli` read.
pub fn load_requests(text: &str) -> Result<Vec<Value>, String> {
    let parsed: Value = serde_json::from_str(text).map_err(|err| format!("invalid JSON: {err}"))?;
    match parsed {
        Value::Array(items) => Ok(items),
        Value::Object(mut map) => match map.remove("requests") {
            Some(Value::Array(items)) => Ok(items),
            _ => Err("expected a requests array".to_string()),
        },
        _ => Err("expected a requests array or an object with one".to_string()),
    }
}

/// The plane selection shared by the translating commands.
pub fn plane_dataplane(args: &ParsedArgs) -> Result<(ControlPlane, DataPlane), String> {
    let plane = match args.value("plane") {
        Some(text) => ControlPlane::parse(text)
            .ok_or_else(|| format!("--plane expects frr or zebrars, got {text}"))?,
        None => ControlPlane::Frr,
    };
    let dataplane = match args.value("dataplane") {
        Some(text) => DataPlane::parse(text).ok_or_else(|| {
            format!("--dataplane expects kernel, cradle, vpp-af-xdp, vpp-dpdk or vpp-dpdk-afpacket-wan, got {text}")
        })?,
        None => DataPlane::VppDpdk,
    };
    if dataplane == DataPlane::Cradle && plane != ControlPlane::ZebraRs {
        return Err("--dataplane cradle requires --plane zebrars".to_string());
    }
    Ok((plane, dataplane))
}

/// The `--target` selection shared by the daemon path:
/// `file` (the bundled [`crate::sync::FileTarget`], the
/// default) or `real` (the generic real target, ED-01).
/// Any other value is an error.
pub fn target_is_real(args: &ParsedArgs) -> Result<bool, String> {
    match args.value("target") {
        None | Some("file") => Ok(false),
        Some("real") => Ok(true),
        Some(other) => Err(format!("--target expects file or real, got {other}")),
    }
}

/// Builds the sync engine, for the channel loop and for
/// the `configure` tree alike — one construction, so a CLI
/// converge drives exactly the target the daemon would.
/// With `--target real` the engine drives the generic real
/// target (ED-01): the multilink component is restored
/// from the applied state's multilink part (as the
/// original daemon restores its registry) and composed
/// on VPP data planes; on the kernel data plane the
/// kernel steering component is composed instead (the
/// plan's multilink lines are its input, ED-07), and on
/// cradle the cradle steering component merges its
/// selections into the zebra-rs document as static
/// routes (ED-08).
pub fn build_engine(
    config: &AgentConfig,
    plane: ControlPlane,
    dataplane: DataPlane,
    real_target: bool,
) -> Result<crate::sync::SyncEngine, crate::applier::ApplyError> {
    use crate::realtarget::{ProdVppApiOps, RealTarget, SystemRunner, TargetConfig};
    if !real_target {
        return crate::sync::SyncEngine::with_options(&config.state_dir, plane, dataplane);
    }
    let applier = Applier::new(&config.state_dir)?;
    let cfg = TargetConfig {
        state_dir: config.state_dir.clone(),
        // F5: the designated management interface, when
        // the deployment names one (the Ansible unit
        // passes edge_mgmt_interface); otherwise the
        // target detects and persists it.
        management_interface: std::env::var("REFLEXION_MANAGEMENT_INTERFACE")
            .ok()
            .filter(|value| !value.is_empty()),
        // F11: explicit dev_id -> interface name mappings
        // (lab veth pairs); a malformed value fails loudly
        // at startup instead of silently misresolving.
        interface_map: match std::env::var("REFLEXION_INTERFACE_MAP") {
            Ok(text) if !text.trim().is_empty() => crate::realtarget::parse_interface_map(&text)
                .map_err(crate::applier::ApplyError::Invalid)?,
            _ => Vec::new(),
        },
        // ED-18a step 2: the hybrid plane's kernel-owned
        // WAN netdevs (edge_af_packet_wan_interfaces,
        // passed by the Ansible unit); a malformed list
        // fails loudly at startup. On the hybrid plane
        // an empty list refuses at apply time.
        af_packet_wan_interfaces: match std::env::var("REFLEXION_AF_PACKET_WAN_INTERFACES") {
            Ok(text) if !text.trim().is_empty() => crate::afpacket::parse_wan_list(&text)
                .map_err(crate::applier::ApplyError::Invalid)?,
            _ => Vec::new(),
        },
        // F18: the AF_XDP plane's kernel-owned host
        // netdevs (edge_af_xdp_interfaces, passed by
        // the Ansible unit); the agent re-asserts them
        // administratively up on every apply. A
        // malformed list fails loudly at startup; on
        // the AF_XDP plane an empty list refuses at
        // apply time.
        af_xdp_interfaces: match std::env::var("REFLEXION_AF_XDP_INTERFACES") {
            Ok(text) if !text.trim().is_empty() => {
                crate::afpacket::parse_netdev_list(&text, "AF_XDP")
                    .map_err(crate::applier::ApplyError::Invalid)?
            }
            _ => Vec::new(),
        },
        ..TargetConfig::default()
    };
    let multilink = if dataplane.uses_vpp() {
        let restored = applier
            .applied_state()?
            .map(|state| state.multilink)
            .unwrap_or_default();
        let transport = crate::fwabf::ApiTransport::new(cfg.vpp_api_socket.clone());
        Some(crate::multilink::MultilinkTarget::new(
            Box::new(transport),
            &config.state_dir,
            restored,
        )?)
    } else {
        None
    };
    let mut target = RealTarget::new(
        Box::new(SystemRunner),
        Box::new(
            ProdVppApiOps::new(cfg.vpp_api_socket.clone())
                .with_ikev2_cert_dir(cfg.state_dir.join("ikev2")),
        ),
        &config.state_dir,
        cfg,
        plane,
        dataplane,
        multilink,
    )?;
    if dataplane == DataPlane::Kernel {
        let steering = crate::kernelml::KernelMultilinkTarget::load(&config.state_dir)
            .map_err(crate::applier::ApplyError::Invalid)?;
        target.set_kernel_multilink(steering);
    }
    if dataplane == DataPlane::Cradle {
        let steering = crate::cradleml::CradleMultilinkTarget::load(&config.state_dir)
            .map_err(crate::applier::ApplyError::Invalid)?;
        target.set_cradle_multilink(steering);
        // F68/F74: the tcx punt component, cradle +
        // real target only (the file target programs
        // nothing; other planes' stacks already
        // receive this traffic).
        target.set_cradle_punt(Box::new(crate::cradlepunt::ProdPuntOps::new()));
    }
    crate::sync::SyncEngine::with_options_and_target(
        &config.state_dir,
        plane,
        dataplane,
        Box::new(target),
    )
}

/// The `--ifname DEV=VPPNAME` resolutions, as `plan` collects.
pub fn ifname_map(args: &ParsedArgs) -> Result<HashMap<String, String>, String> {
    dev_name_map(args, "ifname", "VPPNAME")
}

/// The `--physical-ifname DEV=NETDEV` resolutions, as
/// `plan` collects: the ED-18a af-packet WAN
/// interfaces' physical kernel netdev names by
/// `dev_id`, which the HTB rendering targets (design
/// section 3.4). Only listed af-packet WAN interfaces
/// belong here.
pub fn physical_ifname_map(args: &ParsedArgs) -> Result<HashMap<String, String>, String> {
    dev_name_map(args, "physical-ifname", "NETDEV")
}

fn dev_name_map(
    args: &ParsedArgs,
    option: &str,
    placeholder: &str,
) -> Result<HashMap<String, String>, String> {
    let mut names = HashMap::new();
    for value in args.values_all(option) {
        match value.split_once('=') {
            Some((dev, name)) => {
                names.insert(dev.to_string(), name.to_string());
            }
            None => return Err(format!("--{option} expects DEV={placeholder}, got {value}")),
        }
    }
    Ok(names)
}

// ----------------------------------------------------------------
// version

/// The `version` table, in the original's shape: a delimiter,
/// the device line, one row per component, a delimiter. The
/// original reads a packaged versions file; the components here
/// are probed from the host (see
/// [`sysinfo::component_versions`]), so the table cannot go
/// stale against what is installed.
pub fn version_text(machine_name: &str) -> String {
    let versions = sysinfo::component_versions();
    let width = versions
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or(0);
    let delimiter = "-".repeat(width + 10);
    let mut out = format!("{delimiter}\nDevice {machine_name}\n{delimiter}\n");
    let mut sorted = versions;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, version) in sorted {
        out.push_str(&format!(
            "{name:<width$} {}\n",
            version.as_deref().unwrap_or("not installed")
        ));
    }
    out.push_str(&format!("{delimiter}\n"));
    out
}

// ----------------------------------------------------------------
// start / stop

/// `reflexion-agent stop` — the original's `fwagent stop`:
/// disconnect the daemon from the management server. By
/// default the router (VPP/FRR services) is stopped too
/// (`-r` keeps it) and the applications are stopped (`-a`
/// keeps them). The mechanism is the
/// state-dir flag the channel loop polls — see
/// [`crate::control`].
pub fn cmd_stop(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let quiet = args.flag("quiet");
    if let Err(err) = control::set_connection_stopped(&config.state_dir, true) {
        return (1, format!("cannot record the stop: {err}\n"));
    }
    if quiet {
        return (0, String::new());
    }
    let mut out = String::from(
        "connection stop recorded: the agent disconnects from the management \
         server and idles until `reflexion-agent start`\n",
    );
    if !args.flag("dont-stop-vpp") {
        for line in control::set_router_services(false) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    if !args.flag("dont-stop-applications") {
        let apps = crate::applications::Applications::new(&config.state_dir);
        let engine = apps_engine(config, args);
        for line in apps.stop_all(engine.as_ref()) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    if sysinfo::service_state("reflexion-agent") != "active" {
        out.push_str(
            "note: the reflexion-agent service is not running; \
             the stop takes effect when it next starts\n",
        );
    }
    (0, out)
}

/// Builds the sync engine the applications lifecycle
/// converges its VPP wiring through, from the global
/// plane/target options (the `configure` tree's
/// construction). `None` when the options do not
/// resolve: the lifecycle then runs without the
/// wiring half rather than not at all.
fn apps_engine(config: &AgentConfig, args: &ParsedArgs) -> Option<crate::sync::SyncEngine> {
    let (plane, dataplane) = plane_dataplane(args).ok()?;
    let real_target = target_is_real(args).ok()?;
    build_engine(config, plane, dataplane, real_target).ok()
}

/// `reflexion-agent start` — the original's `fwagent start`:
/// resume the daemon's management connection. `-r` also starts
/// the router services; `-a` also starts the applications.
/// When the daemon process itself is not
/// running, the flag is still cleared and the operator is told
/// how to launch it — the original's RPC simply failed silently
/// in that case.
pub fn cmd_start(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let quiet = args.flag("quiet");
    if let Err(err) = control::set_connection_stopped(&config.state_dir, false) {
        return (1, format!("cannot record the start: {err}\n"));
    }
    if quiet {
        return (0, String::new());
    }
    let mut out = String::new();
    if args.flag("start-router") {
        for line in control::set_router_services(true) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    if args.flag("start-applications") {
        let apps = crate::applications::Applications::new(&config.state_dir);
        let engine = apps_engine(config, args);
        for line in apps.start_all(engine.as_ref()) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    if sysinfo::service_state("reflexion-agent") == "active" {
        out.push_str("connection start recorded: the agent will reconnect\n");
    } else {
        out.push_str(
            "connection start recorded, but the reflexion-agent service is not running: \
             start it with `systemctl start reflexion-agent` \
             or run `reflexion-agent daemon` in the foreground\n",
        );
    }
    (0, out)
}

// ----------------------------------------------------------------
// reset

/// `reflexion-agent reset` — the original's `fwagent reset`.
/// `confirmed` is the operator's answer to the "device must be
/// deleted in flexiManage first" prompt, which `main` collects
/// (or `-q` waives). The state effects are exactly the web UI
/// Advanced page's (see [`crate::control`]); on top of them the
/// CLI stops the connection first, as the original stops its
/// daemon loop before resetting.
pub fn cmd_reset(config: &AgentConfig, args: &ParsedArgs, confirmed: bool) -> (i32, String) {
    let soft = args.flag("soft");
    let quiet = args.flag("quiet");
    let pppoe = args.flag("pppoe");
    let mut out = String::new();

    if soft {
        match control::clear_applied_state(&config.state_dir) {
            Ok(removed) => {
                out.push_str(&format!(
                    "configuration cleared ({} file(s) removed); the device stays registered\n",
                    removed.len()
                ));
            }
            Err(err) => return (1, format!("reset failed: {err}\n")),
        }
    } else {
        if !quiet && !confirmed {
            return (
                1,
                "reset aborted: delete the device in the management frontend first, \
                 then confirm the reset (or pass -q to skip this check)\n"
                    .to_string(),
            );
        }
        // Stop the connection first, mirroring the original:
        // its daemon loop is stopped before the reset and the
        // identity disappears under it. A running reflexion
        // daemon drops its channel on the flag and exits once
        // the identity is gone.
        if let Err(err) = control::set_connection_stopped(&config.state_dir, true) {
            return (
                1,
                format!("reset failed: cannot stop the connection: {err}\n"),
            );
        }
        // The original's reset uninstalls its
        // applications (its applications API's `reset`)
        // before the stores are cleaned; the registry
        // file itself is part of the state
        // `control::reset_device` removes below.
        let apps = crate::applications::Applications::new(&config.state_dir);
        let engine = apps_engine(config, args);
        for line in apps.uninstall_all(engine.as_ref()) {
            out.push_str(&line);
            out.push('\n');
        }
        match control::reset_device(&config.state_dir) {
            Ok(removed) => {
                out.push_str(&format!(
                    "device reset ({} file(s) removed): registration and applied configuration cleared\n",
                    removed.len()
                ));
            }
            Err(err) => return (1, format!("reset failed: {err}\n")),
        }
    }

    if pppoe {
        match clear_pppoe_and_reapply(config) {
            Ok(lines) => {
                for line in lines {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            Err(err) => return (1, format!("reset failed: {err}\n")),
        }
    } else if control::has_pppoe_entries(&config.state_dir) {
        out.push_str(
            "note: this command doesn't clear pppoe configuration, \
             use 'reflexion-agent reset -p' to clear it\n",
        );
    }

    if !soft {
        out.push_str(
            "re-register with `reflexion-agent register`, then restart the agent \
             service (`systemctl restart reflexion-agent`)\n",
        );
    }
    (0, out)
}

/// The `-p` half of reset: clear PPPoE entries from the UI's
/// netplan edit store and, when anything was removed, re-render
/// and re-apply the UI netplan file with the remaining edits.
fn clear_pppoe_and_reapply(config: &AgentConfig) -> Result<Vec<String>, String> {
    let removed = control::clear_pppoe(&config.state_dir)?;
    if removed.is_empty() {
        return Ok(vec!["pppoe: no pppoe configuration found".to_string()]);
    }
    let mut lines = vec![format!(
        "pppoe configuration cleared ({})",
        removed.join(", ")
    )];
    let edits = sysinfo::load_edits(&config.state_dir);
    match sysinfo::apply_netplan(&control::netplan_dir(), &control::netplan_file(), &edits) {
        Ok(summary) => lines.push(format!("netplan: {summary}")),
        Err(err) => lines.push(format!("netplan: re-apply failed: {err}")),
    }
    Ok(lines)
}

// ----------------------------------------------------------------
// show

fn applied_requests(config: &AgentConfig) -> Option<Vec<Value>> {
    let applier = Applier::new(&config.state_dir).ok()?;
    applier.applied_state().ok()?.map(|state| state.requests)
}

fn current_record(config: &AgentConfig) -> Option<Value> {
    let applier = Applier::new(&config.state_dir).ok()?;
    applier.current().ok()?
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// The daemon-process thread listing behind
/// `show --agent threads`: the systemd MainPID's real
/// `/proc/<pid>/task` entries. The original lists its Python
/// threads with stack traces; a Rust daemon's honest equivalent
/// is the OS thread set of the running process.
fn agent_threads_text() -> String {
    let pid = sysinfo::command_first_line(
        "systemctl",
        &["show", "-p", "MainPID", "--value", "reflexion-agent"],
    )
    .and_then(|text| text.parse::<u32>().ok())
    .filter(|pid| *pid > 0);
    let Some(pid) = pid else {
        return "the agent daemon is not running under systemd; no thread information\n"
            .to_string();
    };
    let task_dir = format!("/proc/{pid}/task");
    let mut threads: Vec<(u32, String)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Ok(tid) = name.parse::<u32>() {
                let comm = std::fs::read_to_string(entry.path().join("comm"))
                    .map(|text| text.trim().to_string())
                    .unwrap_or_default();
                threads.push((tid, comm));
            }
        }
    }
    if threads.is_empty() {
        return format!("agent daemon pid {pid}: thread information unavailable\n");
    }
    threads.sort();
    let mut out = format!(
        "agent daemon pid {pid}: {} OS thread(s) (tokio runtime)\n",
        threads.len()
    );
    for (tid, comm) in threads {
        out.push_str(&format!("  {tid} {comm}\n"));
    }
    out
}

/// Interface roles (wan/lan) as the applied configuration
/// declares them, keyed by dev_id. Roles exist only when the
/// configuration's add-interface requests carry a `type`.
fn interface_roles(requests: &[Value]) -> Vec<(String, String, String)> {
    let mut roles = Vec::new();
    for request in requests {
        if request.get("message").and_then(Value::as_str) != Some("add-interface") {
            continue;
        }
        let Some(params) = request.get("params") else {
            continue;
        };
        let dev_id = params
            .get("dev_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let role = params
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unspecified")
            .to_string();
        let addr = params
            .get("addr")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        roles.push((dev_id, role, addr));
    }
    roles
}

pub(crate) fn show_agent(config: &AgentConfig, what: &str) -> Result<String, String> {
    match what {
        "version" => Ok(format!(
            "reflexion-agent {} (protocol {})\n",
            env!("CARGO_PKG_VERSION"),
            crate::PROTOCOL_VERSION
        )),
        // The original dumps its daemon's in-memory cache DB.
        // This agent keeps no in-memory cache: its state is the
        // state directory, summarized here (never the token).
        "cache" => {
            let applier = Applier::new(&config.state_dir).map_err(|err| err.to_string())?;
            let identity = Identity::load(&config.state_dir).map_err(|err| err.to_string())?;
            let summary = json!({
                "state_dir": config.state_dir.display().to_string(),
                "registered": identity.is_some(),
                "broker": identity.as_ref().map(|id| id.server.clone()),
                "applied_config_version": applier.current_version().ok().flatten(),
                "applied_requests": applied_requests(config).map(|r| r.len()),
                "router_running": applier.router_running(),
                "connection_stopped": control::connection_stopped(&config.state_dir),
            });
            Ok(format!("{}\n", pretty(&summary)))
        }
        "threads" => Ok(agent_threads_text()),
        other => Err(format!(
            "--agent expects version, cache or threads, got {other}"
        )),
    }
}

pub(crate) fn show_configuration(config: &AgentConfig, what: &str) -> Result<String, String> {
    let requests = applied_requests(config);
    match what {
        "all" => {
            let mut out = show_configuration(config, "router")?;
            out.push_str(&show_configuration(config, "system")?);
            Ok(out)
        }
        "router" => match &requests {
            Some(requests) => Ok(format!(
                "applied router configuration ({} request(s)):\n{}\n",
                requests.len(),
                pretty(&Value::Array(requests.clone()))
            )),
            None => Ok("no router configuration applied\n".to_string()),
        },
        "router-pending" => {
            match std::fs::read_to_string(config.state_dir.join("staging.json")) {
                Ok(text) => Ok(format!("pending configuration (staged, not yet applied):\n{text}\n")),
                Err(_) => Ok("no pending configuration\n".to_string()),
            }
        }
        "system" => match current_record(config) {
            Some(record) => Ok(format!(
                "last configuration record pushed by the backend:\n{}\n",
                pretty(&record)
            )),
            None => Ok("no configuration record received yet\n".to_string()),
        },
        "multilink-policy" => {
            let mut out = String::new();
            if let Some(requests) = &requests {
                let policy: Vec<&Value> = requests
                    .iter()
                    .filter(|request| {
                        let text = format!(
                            "{} {}",
                            request.get("entity").and_then(Value::as_str).unwrap_or(""),
                            request.get("message").and_then(Value::as_str).unwrap_or("")
                        );
                        text.contains("multilink")
                    })
                    .collect();
                out.push_str(&format!(
                    "multilink policy requests ({}):\n{}\n",
                    policy.len(),
                    pretty(&Value::Array(policy.into_iter().cloned().collect()))
                ));
            } else {
                out.push_str("no configuration applied; no multilink policy\n");
            }
            if let Ok(applier) = Applier::new(&config.state_dir) {
                if let Ok(Some(state)) = applier.applied_state() {
                    out.push_str(&format!(
                        "multilink target state:\n{}\n",
                        pretty(&serde_json::to_value(&state.multilink).unwrap_or(Value::Null))
                    ));
                }
            }
            Ok(out)
        }
        "signature" => {
            let canonical = match &requests {
                Some(requests) => serde_json::to_string(&Value::Array(requests.clone()))
                    .unwrap_or_default(),
                None => "[]".to_string(),
            };
            Ok(format!(
                "configuration signature (sha-256 of the applied request set):\n{}\n",
                sha256_hex(canonical.as_bytes())
            ))
        }
        other => Err(format!(
            "--configuration expects all, router, system, multilink-policy, signature or router-pending, got {other}"
        )),
    }
}

pub(crate) fn show_networks(config: &AgentConfig, what: &str) -> Result<String, String> {
    if !matches!(what, "all" | "lan" | "wan") {
        return Err(format!("--networks expects all, lan or wan, got {what}"));
    }
    let ip_json = sysinfo::ip_addr_json();
    let interfaces =
        sysinfo::gather_interfaces(std::path::Path::new("/sys/class/net"), ip_json.as_ref());
    let mut out = String::from("host interfaces:\n");
    if interfaces.is_empty() {
        out.push_str("  (none found)\n");
    }
    for iface in &interfaces {
        out.push_str(&format!(
            "  {} mac={} mtu={} state={} addresses={}\n",
            iface.name,
            iface.mac,
            iface.mtu,
            iface.operstate,
            if iface.addresses.is_empty() {
                "-".to_string()
            } else {
                iface.addresses.join(",")
            }
        ));
    }
    // The original keys networks by the configured interfaces
    // and their roles. The applied configuration references
    // interfaces by dev_id; roles are shown as declared there.
    let roles = applied_requests(config)
        .map(|requests| interface_roles(&requests))
        .unwrap_or_default();
    if what == "all" {
        if !roles.is_empty() {
            out.push_str("configured interfaces (from the applied configuration):\n");
            for (dev_id, role, addr) in &roles {
                out.push_str(&format!("  {dev_id} role={role} addr={addr}\n"));
            }
        }
    } else {
        let selected: Vec<_> = roles.iter().filter(|(_, role, _)| role == what).collect();
        if selected.is_empty() {
            out.push_str(&format!(
                "no {what} interfaces: the applied configuration declares no interface \
                 with role {what} (roles come from add-interface requests carrying a type)\n"
            ));
        } else {
            out.push_str(&format!("configured {what} interfaces:\n"));
            for (dev_id, role, addr) in selected {
                out.push_str(&format!("  {dev_id} role={role} addr={addr}\n"));
            }
        }
    }
    Ok(out)
}

pub(crate) fn show_database(config: &AgentConfig, what: &str) -> Result<String, String> {
    let requests = applied_requests(config).unwrap_or_default();
    let filter_requests = |needle: &str| -> Vec<Value> {
        requests
            .iter()
            .filter(|request| {
                let text = format!(
                    "{} {}",
                    request.get("entity").and_then(Value::as_str).unwrap_or(""),
                    request.get("message").and_then(Value::as_str).unwrap_or("")
                );
                text.contains(needle)
            })
            .cloned()
            .collect()
    };
    match what {
        "router" => Ok(format!(
            "router database = the applied request set ({} request(s)):\n{}\n",
            requests.len(),
            pretty(&Value::Array(requests))
        )),
        "system" => match current_record(config) {
            Some(record) => Ok(format!("system database = the last backend record:\n{}\n", pretty(&record))),
            None => Ok("no configuration record received yet\n".to_string()),
        },
        "general" => {
            let identity = Identity::load(&config.state_dir).map_err(|err| err.to_string())?;
            let machine_id = config.machine_id().unwrap_or_else(|_| "unknown".to_string());
            Ok(format!(
                "machine_id: {machine_id}\nmachine_name: {}\nregistered: {}\nbroker: {}\n",
                config.machine_name,
                identity.is_some(),
                identity.map(|id| id.server).unwrap_or_else(|| "-".to_string())
            ))
        }
        "frr" => {
            let applier = Applier::new(&config.state_dir).map_err(|err| err.to_string())?;
            match applier.applied_state().map_err(|err| err.to_string())? {
                Some(state) if !state.plan.frr_config.is_empty() => Ok(format!(
                    "generated FRR configuration:\n{}\n",
                    state.plan.frr_config.join("\n")
                )),
                _ => Ok("no FRR configuration generated (no applied configuration, or a non-FRR control plane)\n".to_string()),
            }
        }
        "multilink" => {
            let applier = Applier::new(&config.state_dir).map_err(|err| err.to_string())?;
            match applier.applied_state().map_err(|err| err.to_string())? {
                Some(state) => Ok(format!(
                    "multilink database = the target's persisted state:\n{}\n",
                    pretty(&serde_json::to_value(&state.multilink).unwrap_or(Value::Null))
                )),
                None => Ok("no multilink state (no configuration applied)\n".to_string()),
            }
        }
        "firewall" => Ok(format!(
            "firewall requests in the applied configuration:\n{}\n",
            pretty(&Value::Array(filter_requests("firewall")))
        )),
        "qos" => Ok(format!(
            "qos requests in the applied configuration:\n{}\n",
            pretty(&Value::Array(filter_requests("qos")))
        )),
        "jobs" => Ok(
            "this agent keeps no local jobs database: jobs arrive over the channel \
             and their outcomes are reported back to the backend, which owns the job log\n"
                .to_string(),
        ),
        "applications" => {
            let apps = crate::applications::Applications::new(&config.state_dir);
            match apps.installed() {
                Ok(list) if list.is_empty() => {
                    Ok("no applications installed\n".to_string())
                }
                Ok(list) => {
                    let mut out = String::from("installed applications:\n");
                    for app in &list {
                        let kind = match app.kind {
                            crate::applications::AppKind::Host => "host",
                            crate::applications::AppKind::Container => "container",
                        };
                        out.push_str(&format!(
                            "{} — {} ({}; configured: {}; running: {})\n",
                            app.identifier,
                            app.name,
                            kind,
                            if app.configured() { "yes" } else { "no" },
                            if apps.is_running(app) { "yes" } else { "no" },
                        ));
                    }
                    Ok(out)
                }
                Err(err) => Err(err),
            }
        }
        other => Err(format!(
            "--database expects applications, firewall, frr, general, jobs, multilink, qos, router or system, got {other}"
        )),
    }
}

pub(crate) fn show_status(config: &AgentConfig, what: &str) -> Result<String, String> {
    match what {
        "daemon" => {
            let state = sysinfo::service_state("reflexion-agent");
            let mut out = if state == "active" {
                "running".to_string()
            } else if state == "unknown" {
                "unknown (systemd unavailable)".to_string()
            } else {
                "not running".to_string()
            };
            if control::connection_stopped(&config.state_dir) {
                out.push_str(" (connection stopped locally; see `reflexion-agent start`)");
            }
            Ok(format!("{out}\n"))
        }
        "router" => {
            let applier = Applier::new(&config.state_dir).map_err(|err| err.to_string())?;
            let running = applier.router_running();
            let vpp = sysinfo::service_state("vpp");
            Ok(format!(
                "Router state: {} (vpp service: {})\n",
                if running { "running" } else { "stopped" },
                vpp
            ))
        }
        other => Err(format!("--status expects daemon or router, got {other}")),
    }
}

pub(crate) fn show_healing(config: &AgentConfig, what: &str) -> Result<String, String> {
    if what != "status" {
        return Err(format!("--healing expects status, got {what}"));
    }
    // The healing engine (ED-17) persists its
    // per-policy runtimes and audit log in the state
    // directory on every evaluation; this reads them
    // back with the policies the applied set carries,
    // so an operator can audit what the automation
    // did and why. (The original's healing is
    // backend automation and has no device CLI; this
    // selector is the reflexion-side surface for its
    // agent-side counterpart.)
    let applier = crate::applier::Applier::new(&config.state_dir).map_err(|err| err.to_string())?;
    let applied = applier.applied_state().map_err(|err| err.to_string())?;
    let policies: Vec<crate::edge::HealingPolicy> = applied
        .as_ref()
        .map(|state| state.plan.healing_policies.clone())
        .unwrap_or_default();
    let state = crate::healing::load_healing_state(&config.state_dir);
    let mut out = String::new();
    if policies.is_empty() {
        out.push_str("healing: no policies in the applied configuration (healing is opt-in)\n");
    }
    for policy in &policies {
        let target = crate::healing::target_label(policy);
        let action = match policy.action {
            crate::edge::HealingAction::RestartTunnel => "restart-tunnel",
            crate::edge::HealingAction::Report => "report",
        };
        out.push_str(&format!(
            "policy {}: target {target}, action {action}, sustain {}, cooldown {}s, max attempts {}\n",
            policy.id, policy.sustain_cycles, policy.cooldown_secs, policy.max_attempts
        ));
        match state.policies.get(&policy.id) {
            Some(runtime) => out.push_str(&format!(
                "  state: {}, attempts {}, cooldown until {}, last action {}\n",
                runtime.last_assessment,
                runtime.attempts,
                runtime.cooldown_until,
                runtime
                    .last_action_at
                    .map(|t| t.to_string())
                    .unwrap_or_else(|| "-".to_string())
            )),
            None => out.push_str("  state: not evaluated yet\n"),
        }
    }
    if !state.events.is_empty() {
        out.push_str("recent healing events:\n");
        for event in state.events.iter().rev().take(10) {
            out.push_str(&format!(
                "  {} policy {} target {} [{}] {} -> {}\n",
                event.at_unix,
                event.policy_id,
                event.target,
                event.action,
                event.trigger,
                event.outcome
            ));
        }
    }
    Ok(out)
}

pub(crate) fn show_watchdog(config: &AgentConfig, what: &str) -> Result<String, String> {
    if what != "connection" {
        return Err(format!("--watchdog expects connection, got {what}"));
    }
    // The original reports its connection-recovery
    // watchdog's state — the state machine that
    // re-establishes management connectivity — over its
    // RPC service. This agent has the watchdog (AG-10,
    // see the recovery module) but no RPC: the daemon
    // persists the machine's record in the state
    // directory on every transition, and this reads it
    // back. The state name leads, as the original's
    // answer is the state name; the lines after it are
    // the record's facts and the daemon's local state.
    let watchdog = crate::recovery::RecoveryWatchdog::load(
        &config.state_dir,
        crate::recovery::ConnectionWatchdogSettings::default(),
    );
    let fmt_time = |secs: Option<u64>| match secs {
        Some(secs) => secs.to_string(),
        None => "-".to_string(),
    };
    let identity = Identity::load(&config.state_dir).map_err(|err| err.to_string())?;
    let restarts = sysinfo::command_first_line(
        "systemctl",
        &["show", "-p", "NRestarts", "--value", "reflexion-agent"],
    )
    .unwrap_or_else(|| "unknown".to_string());
    Ok(format!(
        "connection recovery: {}\n\
         reconnect failures: {}\n\
         configuration changed (unix time): {}\n\
         recovery started (unix time): {}\n\
         running on the rolled-back configuration: {}\n\
         daemon service: {}\n\
         service restarts: {restarts}\n\
         registered: {}\n\
         broker: {}\n\
         connection stopped locally: {}\n",
        watchdog.state().as_str(),
        watchdog.reconnect_failures(),
        fmt_time(watchdog.config_changed_at()),
        fmt_time(watchdog.recovery_started_at()),
        watchdog.rolled_back(),
        sysinfo::service_state("reflexion-agent"),
        identity.is_some(),
        identity
            .map(|id| id.server)
            .unwrap_or_else(|| "-".to_string()),
        control::connection_stopped(&config.state_dir),
    ))
}

/// `reflexion-agent show` — the original's `fwagent show`:
/// prints the requested information blocks to stdout. At least
/// one selector is required.
pub fn cmd_show(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let mut out = String::new();
    let mut any = false;
    let mut run = |result: Result<String, String>| -> Result<(), String> {
        any = true;
        match result {
            Ok(text) => {
                out.push_str(&text);
                Ok(())
            }
            Err(err) => Err(err),
        }
    };
    let outcome = (|| -> Result<(), String> {
        if let Some(what) = args.value("agent") {
            run(show_agent(config, what))?;
        }
        if let Some(what) = args.value("configuration") {
            run(show_configuration(config, what))?;
        }
        if let Some(what) = args.value("networks") {
            run(show_networks(config, what))?;
        }
        if let Some(what) = args.value("database") {
            run(show_database(config, what))?;
        }
        if let Some(what) = args.value("status") {
            run(show_status(config, what))?;
        }
        if let Some(what) = args.value("watchdog") {
            run(show_watchdog(config, what))?;
        }
        if let Some(what) = args.value("healing") {
            run(show_healing(config, what))?;
        }
        Ok(())
    })();
    match outcome {
        Err(err) => (1, format!("show failed: {err}\n")),
        Ok(()) if !any => (
            1,
            "show requires at least one of --agent, --configuration, --networks, \
             --database, --status, --watchdog or --healing (each takes a value; see --help)\n"
                .to_string(),
        ),
        Ok(()) => (0, out),
    }
}

// ----------------------------------------------------------------
// dump

/// `reflexion-agent dump` — the original's `fwagent dump` /
/// `fwdump`: writes a support archive. `-f` names the file
/// (default: `fwdump-<hostname>-<timestamp>.tar.gz`), `-p` the
/// directory (default: the working directory), `--full` adds
/// the applied configuration, `-c` clears the agent log
/// afterwards (see [`dump::clean_agent_log`]).
pub fn cmd_dump(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let dir = args
        .value("path")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    match dump::write_dump(config, args.value("file"), &dir, args.flag("full")) {
        Ok(path) => {
            let mut out = format!("dump written to {}\n", path.display());
            if args.flag("clean-log") {
                out.push_str(&dump::clean_agent_log());
                out.push('\n');
            }
            (0, out)
        }
        Err(err) => (1, format!("dump failed: {err}\n")),
    }
}

// ----------------------------------------------------------------
// cli (the request runner)

/// Substitutes template variables into a request script, the
/// original's `-t` mechanism with a JSON template instead of
/// YAML (this agent carries no YAML parser): the template is a
/// JSON object mapping a placeholder (e.g. `__INTERFACE_1__`)
/// to a scalar (replaced verbatim) or an object (the bare
/// placeholder is replaced by the object as JSON, and
/// `<placeholder><field>` by the field's scalar value).
pub fn apply_template(script: &str, template: &Value) -> String {
    let Some(map) = template.as_object() else {
        return script.to_string();
    };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort_by_key(|key| std::cmp::Reverse(key.len()));
    let mut out = script.to_string();
    for key in keys {
        let value = &map[key];
        match value {
            Value::Object(fields) => {
                let mut field_names: Vec<&String> = fields.keys().collect();
                field_names.sort_by_key(|name| std::cmp::Reverse(name.len()));
                for field in field_names {
                    let scalar = match &fields[field] {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    out = out.replace(&format!("{key}{field}"), &scalar);
                }
                out = out.replace(key, &serde_json::to_string(value).unwrap_or_default());
            }
            Value::String(text) => {
                out = out.replace(key, text);
            }
            other => {
                out = out.replace(key, &other.to_string());
            }
        }
    }
    out
}

/// How long `cli` waits for the daemon to process an
/// injection before reporting it as queued (the daemon's
/// inbox watcher passes every half second, so a running
/// daemon answers in about a second).
pub const INJECT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long an interactive `cli` line waits for its
/// result before the session falls back to queueing.
const INTERACTIVE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// The per-request report of a processed injection, in
/// the established `ok <verb>` / `error <verb>: …` lines.
fn injection_report(result: &crate::inject::InjectResult) -> String {
    let mut out = String::new();
    for outcome in &result.results {
        let verb = outcome.message.as_deref().unwrap_or("<no verb>");
        if outcome.ok {
            out.push_str(&format!("ok {verb}\n"));
        } else {
            let message = match &outcome.response["message"] {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            out.push_str(&format!("error {verb}: {message}\n"));
        }
    }
    out
}

/// Submits one request set to the running daemon through
/// the state-dir inbox ([`crate::inject`]) and waits up
/// to `wait` for its result record. Returns the exit
/// code, the report text, and the return value for the
/// `-i` path's `return-value-start … return-value-end`
/// line (the original's shapes, carried by the result
/// record). A set no daemon processes in time is not an
/// error of the set: it stays queued, the report says
/// so, and the exit code is 1.
pub fn run_injection(
    config: &AgentConfig,
    requests: &[Value],
    ignore_errors: bool,
    wait: std::time::Duration,
) -> (i32, String, Option<Value>) {
    let id = match crate::inject::submit(&config.state_dir, requests, ignore_errors) {
        Ok(id) => id,
        Err(err) => {
            return (
                1,
                format!("injection failed: {err}\n"),
                Some(json!({ "ok": 0, "error": err })),
            );
        }
    };
    match crate::inject::await_result(&config.state_dir, &id, wait) {
        Some(_) => {
            let result = crate::inject::take_result(&config.state_dir, &id)
                .expect("the result record await_result just read");
            let exit = if result.return_value["ok"] == json!(1) {
                0
            } else {
                1
            };
            let return_value = result.return_value.clone();
            (exit, injection_report(&result), Some(return_value))
        }
        None => {
            let error = format!(
                "no daemon answered within {}s; the request set stays queued in {} \
                 and will be processed when a daemon runs (result record: {})",
                wait.as_secs(),
                crate::inject::drop_path(&config.state_dir, &id).display(),
                crate::inject::result_path(&config.state_dir, &id).display(),
            );
            (
                1,
                format!("queued: {error}\n"),
                Some(json!({ "ok": 0, "error": error })),
            )
        }
    }
}

/// Loads a request set from a file, applying the optional
/// template substitution first. Two template forms:
///
/// - a JSON object — this agent's established form,
///   substituted into the script text by
///   [`apply_template`];
/// - a YAML mapping — the original's form (AG-07). Its
///   substitution is structural, over the parsed
///   requests' `params`, and replicates
///   `fwutils.replace_file_variables`: a `devices:`
///   mapping selects the hardware section matching this
///   host (DMI vendor/product, the data `lshw -c system`
///   reports in the original) merged over
///   `devices.globals`; any other mapping is used as the
///   substitution data directly.
fn load_script(path: &str, template_path: Option<&str>) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(path).map_err(|err| format!("cannot read {path}: {err}"))?;
    let Some(template_path) = template_path else {
        return load_requests(&text).map_err(|err| format!("{path}: {err}"));
    };
    let template_text = std::fs::read_to_string(template_path)
        .map_err(|err| format!("cannot read {template_path}: {err}"))?;
    if let Ok(template) = serde_json::from_str::<Value>(&template_text) {
        let text = apply_template(&text, &template);
        return load_requests(&text).map_err(|err| format!("{path}: {err}"));
    }
    let data = template_data(&template_text).map_err(|err| format!("{template_path}: {err}"))?;
    let mut requests = load_requests(&text).map_err(|err| format!("{path}: {err}"))?;
    for request in &mut requests {
        if let Some(params) = request.get_mut("params") {
            let substituted = substitute_structural(params, &data)
                .map_err(|err| format!("{template_path}: {err}"))?;
            *params = substituted;
        }
    }
    Ok(requests)
}

/// Parses a YAML template into the substitution data:
/// for the original's `devices:` shape, the merged
/// globals + hardware section (see
/// [`select_template_data`]); otherwise the mapping
/// itself.
fn template_data(template_text: &str) -> Result<serde_json::Map<String, Value>, String> {
    let yaml: serde_yaml::Value =
        serde_yaml::from_str(template_text).map_err(|err| format!("invalid template: {err}"))?;
    let json_text =
        serde_json::to_string(&yaml).map_err(|err| format!("invalid template: {err}"))?;
    let value: Value =
        serde_json::from_str(&json_text).map_err(|err| format!("invalid template: {err}"))?;
    let root = value
        .as_object()
        .ok_or_else(|| "the template is not a mapping".to_string())?;
    match root.get("devices").and_then(Value::as_object) {
        Some(devices) => {
            let (vendor, product) = dmi_vendor_product();
            Ok(select_template_data(
                devices,
                vendor.as_deref(),
                product.as_deref(),
            ))
        }
        None => Ok(root.clone()),
    }
}

/// Selects and merges the substitution data from a
/// template's `devices:` mapping, the original's
/// `get_template_data_by_hw`: the section keyed
/// `<vendor>__<product with spaces as underscores>`,
/// else the vendor, else the product, else `globals`
/// alone; the chosen section's entries merge over the
/// globals (per entry, the section's fields win).
pub fn select_template_data(
    devices: &serde_json::Map<String, Value>,
    vendor: Option<&str>,
    product: Option<&str>,
) -> serde_json::Map<String, Value> {
    let globals = devices
        .get("globals")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut candidates: Vec<String> = Vec::new();
    if let (Some(vendor), Some(product)) = (vendor, product) {
        candidates.push(format!("{vendor}__{}", product.replace(' ', "_")));
    }
    if let Some(vendor) = vendor {
        candidates.push(vendor.to_string());
    }
    if let Some(product) = product {
        candidates.push(product.to_string());
    }
    let section = candidates
        .iter()
        .find_map(|key| devices.get(key).and_then(Value::as_object));
    let Some(section) = section else {
        return globals;
    };
    let mut out = section.clone();
    for (key, global_value) in &globals {
        match (global_value, out.get(key)) {
            (Value::Object(global_fields), Some(Value::Object(section_fields))) => {
                let mut merged = global_fields.clone();
                for (field, value) in section_fields {
                    merged.insert(field.clone(), value.clone());
                }
                out.insert(key.clone(), Value::Object(merged));
            }
            (_, Some(_)) => {}
            (value, None) => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out
}

/// This host's DMI vendor and product (the values the
/// original reads out of `lshw -c system`), from sysfs.
fn dmi_vendor_product() -> (Option<String>, Option<String>) {
    let read = |name: &str| {
        std::fs::read_to_string(format!("/sys/class/dmi/id/{name}"))
            .map(|text| text.trim().to_string())
            .ok()
            .filter(|text| !text.is_empty())
    };
    (read("sys_vendor"), read("product_name"))
}

/// The original's structural template substitution
/// (`fwutils.replace_file_variables`'s inner `replace`):
/// within strings, `__NAME__` (the whole value) is
/// replaced by the template entry as an object — with
/// its `name` and `tamper` keys removed, as the original
/// removes them — and `__NAME__field__subfield…` walks
/// the entry, the scalar landing after any prefix the
/// string carries (`vlan.101.__INTERFACE_1__dev_id`).
/// A missing entry or field is an error naming it (the
/// original raises `KeyError`).
fn substitute_structural(
    value: &Value,
    data: &serde_json::Map<String, Value>,
) -> Result<Value, String> {
    match value {
        Value::Array(items) => items
            .iter()
            .map(|item| substitute_structural(item, data))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| {
                substitute_structural(value, data).map(|value| (key.clone(), value))
            })
            .collect::<Result<serde_json::Map<_, _>, _>>()
            .map(Value::Object),
        Value::String(text) => substitute_string(text, data),
        other => Ok(other.clone()),
    }
}

fn substitute_string(text: &str, data: &serde_json::Map<String, Value>) -> Result<Value, String> {
    if !text.contains("__") {
        return Ok(Value::String(text.to_string()));
    }
    let path: Vec<&str> = text.split("__").collect();
    let prefix = path[0];
    let interface = path[1];
    let steps: Vec<&str> = path
        .iter()
        .filter(|el| !el.is_empty() && **el != prefix)
        .copied()
        .collect();
    if steps.len() == 1 {
        let mut entry = data.get(interface).cloned().ok_or_else(|| {
            format!("template variable {text:?}: no template entry {interface:?}")
        })?;
        if let Some(map) = entry.as_object_mut() {
            map.remove("name");
            map.remove("tamper");
        }
        return Ok(entry);
    }
    let mut replacement = Value::Object(data.clone());
    for step in &steps {
        replacement = replacement
            .get(step)
            .cloned()
            .ok_or_else(|| format!("template variable {text:?}: no template field {step:?}"))?;
    }
    let scalar = match &replacement {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    Ok(Value::String(format!("{prefix}{scalar}")))
}

/// `reflexion-agent cli` — the original's `fwagent cli`: runs
/// flexiManage requests from a script file (`-f`), an inline
/// API invocation (`-i inject_requests filename=...`), or
/// interactively from stdin (one JSON request per line).
///
/// The original executes against the *running daemon* over
/// RPC, so requests take effect on the live router. This
/// agent has no daemon RPC either; since AG-07 injection is
/// live through the state-dir inbox ([`crate::inject`]): the
/// set is dropped for the running daemon, which processes
/// it through the same job path as backend jobs, and the
/// CLI waits briefly for the result record. The semantic
/// differences that remain versus the synchronous RPC (a
/// queue rather than a call, the daemon's own translation
/// settings) are documented in [`crate::inject`]. `-c`
/// cleans the local request store (the applied state) on
/// exit, as the original cleans its request database. `-l`
/// (the original's hidden local-instance flag) is accepted
/// and not needed: the inbox needs no local instance.
pub fn cmd_cli(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    // The plane flags are still validated (a mistyped
    // value errors), but since AG-07 injection is live:
    // the *running daemon* translates the injected set
    // with its own settings, so the flags no longer tune
    // anything here — say so rather than pretend.
    let tuning_given = args.value("plane").is_some()
        || args.value("dataplane").is_some()
        || !args.values_all("ifname").is_empty();
    if let Err(err) = plane_dataplane(args) {
        return (1, format!("cli failed: {err}\n"));
    }
    if let Err(err) = ifname_map(args) {
        return (1, format!("cli failed: {err}\n"));
    }
    let quiet = args.flag("quiet");
    let mut out = String::new();
    if tuning_given {
        out.push_str(
            "note: --plane/--dataplane/--ifname tuned the offline validation this \
             command used to run; an injection is now translated by the running \
             daemon with its own settings (for offline validation use `plan`)\n",
        );
    }
    let mut ignore_errors = args.flag("ignore-errors");
    let mut exit = 0;

    let api = args.values_all("api");
    if !api.is_empty() {
        // One-shot API invocation. Only inject_requests is
        // supported; the original's other agent APIs are
        // daemon-internal functions with no offline meaning.
        if api[0] != "inject_requests" {
            return (
                1,
                format!(
                    "unsupported api {:?}: only inject_requests is available \
                     (e.g. --api inject_requests filename=requests.json)\n",
                    api[0]
                ),
            );
        }
        let mut params: HashMap<String, String> = HashMap::new();
        for pair in &api[1..] {
            match pair.split_once('=') {
                Some((key, value)) => {
                    params.insert(key.to_string(), value.to_string());
                }
                None => {
                    return (
                        1,
                        format!("api arguments must be name=value, got {pair:?}\n"),
                    );
                }
            }
        }
        if params
            .get("ignore_errors")
            .is_some_and(|value| value == "True" || value == "true")
        {
            ignore_errors = true;
        }
        let loaded = if let Some(json_requests) = params.get("json_requests") {
            load_requests(json_requests)
        } else if let Some(filename) = params.get("filename") {
            load_script(filename, args.value("template"))
        } else {
            Err("inject_requests requires filename=... or json_requests=...".to_string())
        };
        match loaded {
            Ok(requests) => {
                let (code, report, return_value) =
                    run_injection(config, &requests, ignore_errors, INJECT_WAIT);
                if !quiet {
                    out.push_str(&report);
                }
                let ret = return_value.unwrap_or_else(|| json!({ "ok": 0 }));
                out.push_str(&format!("return-value-start {ret} return-value-end\n"));
                if code != 0 {
                    exit = 1;
                }
            }
            Err(err) => {
                let ret = json!({ "ok": 0, "error": err });
                out.push_str(&format!("return-value-start {ret} return-value-end\n"));
                exit = 1;
            }
        }
    } else if let Some(script) = args.value("script-file") {
        match load_script(script, args.value("template")) {
            Ok(requests) => {
                let (code, report, _) =
                    run_injection(config, &requests, ignore_errors, INJECT_WAIT);
                if !quiet {
                    out.push_str(&report);
                }
                if code != 0 {
                    exit = 1;
                }
            }
            Err(err) => return (1, format!("cli failed: {err}\n")),
        }
    } else {
        // Interactive: one JSON request per line from stdin,
        // injected on its own; `quit` / EOF ends the loop.
        // The first line waits briefly for its result; if
        // no daemon answers, the session falls back to
        // queueing (submit and move on) rather than
        // stalling on every line.
        use std::io::BufRead;
        let stdin = std::io::stdin();
        let mut lines = stdin.lock().lines();
        let mut daemon_seen = true;
        while let Some(Ok(line)) = lines.next() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if matches!(line, "q" | "quit" | "exit") {
                break;
            }
            // A line is a request set — or, the natural
            // interactive input, a single request object.
            let loaded =
                load_requests(line).or_else(|_| match serde_json::from_str::<Value>(line) {
                    Ok(value @ Value::Object(_)) if value.get("message").is_some() => {
                        Ok(vec![value])
                    }
                    _ => Err("expected a request or a requests array".to_string()),
                });
            match loaded {
                Ok(requests) => {
                    if daemon_seen {
                        let (_, report, _) =
                            run_injection(config, &requests, true, INTERACTIVE_WAIT);
                        if report.starts_with("queued:") {
                            daemon_seen = false;
                        }
                        out.push_str(&report);
                    } else {
                        match crate::inject::submit(&config.state_dir, &requests, true) {
                            Ok(id) => out.push_str(&format!("queued {id}\n")),
                            Err(err) => out.push_str(&format!("error: {err}\n")),
                        }
                    }
                }
                Err(err) => {
                    out.push_str(&format!("error: {err}\n"));
                }
            }
        }
    }

    if args.flag("clean") {
        match control::clear_applied_state(&config.state_dir) {
            Ok(removed) => {
                out.push_str(&format!(
                    "request store cleaned ({} file(s) removed)\n",
                    removed.len()
                ));
            }
            Err(err) => {
                out.push_str(&format!("clean failed: {err}\n"));
                exit = 1;
            }
        }
    }
    (exit, out)
}

// ----------------------------------------------------------------
// configure (the original's dynamically-registered command tree)

/// `reflexion-agent configure ...` (AG-05) — the original
/// registers a `configure` tree from its `cli/` modules:
/// imperative commands that manipulate the *running
/// daemon's* subsystems over RPC (router interfaces and
/// spans in VPP, PPPoE interfaces, job records, the
/// connection-recovery watchdog).
///
/// The router branches are implemented here, but not the
/// original's way: this agent has one applier of
/// configuration, the sync engine, so a configure command
/// never touches VPP, FRR or the host itself. It edits the
/// local request store ([`crate::localcfg`]) and converges
/// the union of the applied (backend) set and the store
/// through the same engine the channel uses — the tree is
/// a second *producer* of desired state, never a second
/// writer.
///
/// Precedence, as in the original's relationship to
/// flexiManage (whose stored configuration knows nothing
/// of these commands — a configuration rebuild drops
/// them): backend-issued configuration is authoritative.
/// Local changes live in the local slice of the desired
/// state until the backend pushes a new configuration,
/// which supersedes and retracts them; backend incremental
/// jobs leave them in place. The branches whose target
/// genuinely does not exist here (PPPoE, the local jobs
/// database) keep the per-path not-supported answers.
/// The `agent connection recovery stop` branch is the
/// odd one out, as in the original: it is not desired
/// state at all but an operation on the connection-
/// recovery watchdog's persisted record (AG-10, see
/// `configure_recovery_stop` below).
pub fn cmd_configure(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let path: Vec<&str> = args.positional.iter().map(String::as_str).collect();
    match path.as_slice() {
        ["router", "interfaces", "create"] => configure_interfaces_create(config, args),
        ["router", "interfaces", "delete"] => configure_interfaces_delete(config, args),
        ["router", "span", "create"] => configure_span(config, args, false),
        ["router", "span", "delete"] => configure_span(config, args, true),
        ["agent", "connection", "recovery", "stop"] => configure_recovery_stop(config, args),
        ["jobs", "update", ..] => (
            1,
            "not supported: the original updates a record in the daemon's local \
             jobs database. This agent keeps no jobs database; job outcomes are \
             reported to the backend over the channel.\n"
                .to_string(),
        ),
        ["pppoe", ..] => (
            1,
            "not supported: the original creates/removes PPPoE interfaces in the \
             running daemon. This agent has no PPPoE subsystem; PPPoE-shaped \
             entries in the local UI's netplan store are cleared by \
             `reflexion-agent reset -p`.\n"
                .to_string(),
        ),
        _ => (
            1,
            "usage: reflexion-agent configure <router interfaces create|delete | \
             router span create|delete | agent connection recovery stop | \
             jobs update | pppoe interfaces ...>\n\n\
             Local router changes are stored as local desired state and applied \
             through the sync engine; the backend's configuration is authoritative \
             and supersedes them on its next push.\n"
                .to_string(),
        ),
    }
}

/// Converges the union of the applied set and the local
/// store (plus one-shot `extra` requests, the delete
/// branches' teardown carriers) through a sync engine
/// built exactly as the daemon builds its own.
fn configure_converge(
    config: &AgentConfig,
    args: &ParsedArgs,
    store: &crate::localcfg::LocalStore,
    extra: &[Value],
) -> Result<crate::sync::SyncReport, String> {
    let (plane, dataplane) = plane_dataplane(args)?;
    let real_target = target_is_real(args)?;
    let engine = build_engine(config, plane, dataplane, real_target)
        .map_err(|err| format!("cannot open state dir: {err}"))?;
    crate::localcfg::converge(&engine, store, extra).map_err(|err| format!("sync failed: {err}"))
}

fn configure_report(verb_line: &str, report: &crate::sync::SyncReport) -> String {
    let mut out = format!(
        "{verb_line}\nsync: {} (added {}, removed {}, modified {})\n",
        report.mode.as_str(),
        report.added,
        report.removed,
        report.modified
    );
    // F81: disclosure notes are part of the apply result
    // on the local surface too, verbatim.
    for note in &report.notes {
        out.push_str(&format!("apply note: {note}\n"));
    }
    out.push_str(
        "note: local configuration lives in the local desired state; the backend's \
         next configuration push supersedes it.\n",
    );
    out
}

/// `configure agent connection recovery stop` (AG-10):
/// leaves connection-recovery mode. The original's
/// command is a standalone operation, not a daemon call:
/// it restores the netplan files its recovery displaced
/// and removes the recovery netplan, ending recovery
/// mode on disk. The mapping here is the same shape over
/// this agent's stores: the watchdog's persisted record
/// is disarmed, and when a rollback is in effect the
/// request set it displaced is re-applied through the
/// sync engine (built exactly as the daemon builds its
/// own) before the record is cleared — "put back what
/// recovery displaced". A running daemon re-reads the
/// record on its next connection outcome, so the stop
/// lands without any RPC. With nothing in progress the
/// command is a no-op success, as the original's is.
fn configure_recovery_stop(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let mut watchdog = crate::recovery::RecoveryWatchdog::load(
        &config.state_dir,
        crate::recovery::ConnectionWatchdogSettings::default(),
    );
    let prior = watchdog.state();
    let mut out = String::new();
    if watchdog.rolled_back() {
        let Some(displaced) = watchdog.displaced_requests().map(|reqs| reqs.to_vec()) else {
            return (
                1,
                "cannot stop connection recovery: the record says a rollback is \
                 in effect but holds no displaced configuration to restore\n"
                    .to_string(),
            );
        };
        let (plane, dataplane) = match plane_dataplane(args) {
            Ok(pair) => pair,
            Err(err) => return (1, format!("{err}\n")),
        };
        let real_target = match target_is_real(args) {
            Ok(real) => real,
            Err(err) => return (1, format!("{err}\n")),
        };
        let engine = match build_engine(config, plane, dataplane, real_target) {
            Ok(engine) => engine,
            Err(err) => return (1, format!("cannot open state dir: {err}\n")),
        };
        match engine.sync(&displaced, true) {
            Ok(report) => {
                out.push_str(&format!(
                    "restored the configuration the rollback displaced \
                     (sync: {}, added {}, removed {}, modified {})\n",
                    report.mode.as_str(),
                    report.added,
                    report.removed,
                    report.modified
                ));
                watchdog.clear_rolled_back();
            }
            Err(err) => {
                return (
                    1,
                    format!(
                        "cannot stop connection recovery: restoring the displaced \
                         configuration failed: {err}\n"
                    ),
                );
            }
        }
    }
    watchdog.stop();
    if let Err(err) = watchdog.save(&config.state_dir) {
        return (1, format!("cannot stop connection recovery: {err}\n"));
    }
    if prior == crate::recovery::RecoveryState::Idle && out.is_empty() {
        out.push_str("connection recovery is not in progress\n");
    } else {
        out.push_str(&format!(
            "connection recovery stopped (was {})\n",
            prior.as_str()
        ));
    }
    (0, out)
}

/// A required configure option, or the branch's usage error.
fn configure_required<'a>(
    args: &'a ParsedArgs,
    name: &str,
    usage: &str,
) -> Result<&'a str, String> {
    args.value(name)
        .ok_or_else(|| format!("missing --{}: {usage}", name.replace('_', "-")))
}

/// The original's address validation: `NONE`, or an IPv4
/// address with an optional prefix length (its
/// `ipaddress.ip_network(..., strict=False)` accepts a
/// bare address and host bits set under a prefix).
fn configure_addr_valid(addr: &str) -> bool {
    if addr == "NONE" {
        return true;
    }
    let (ip, prefix) = match addr.split_once('/') {
        Some((ip, prefix)) => (ip, Some(prefix)),
        None => (addr, None),
    };
    if ip.parse::<std::net::Ipv4Addr>().is_err() {
        return false;
    }
    match prefix {
        None => true,
        Some(prefix) => prefix.parse::<u32>().is_ok_and(|len| len <= 32),
    }
}

const INTERFACES_CREATE_USAGE: &str =
    "usage: reflexion-agent configure router interfaces create --type <wan|lan> \
     --addr <CIDR|NONE> --host-if-name <name> --dev-id <dev_id> \
     [--no-vppsb] [--no-features] [--no-ospf] [--no-bgp] [--tap]";

fn configure_interfaces_create(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let parsed = (|| -> Result<(crate::localcfg::LocalStore, Value, u64), String> {
        let ty = configure_required(args, "type", INTERFACES_CREATE_USAGE)?;
        if ty != "wan" && ty != "lan" {
            return Err(format!("--type expects wan or lan, got {ty}"));
        }
        let addr = configure_required(args, "addr", INTERFACES_CREATE_USAGE)?;
        if !configure_addr_valid(addr) {
            return Err(format!(
                "--addr expects an IPv4 address or CIDR (or NONE), got {addr}"
            ));
        }
        let host_if_name = configure_required(args, "host_if_name", INTERFACES_CREATE_USAGE)?;
        if host_if_name.chars().count() > 15 {
            return Err(format!(
                "--host-if-name is longer than 15 characters: {host_if_name}"
            ));
        }
        let dev_id = configure_required(args, "dev_id", INTERFACES_CREATE_USAGE)?;
        let mut store = crate::localcfg::load(&config.state_dir)?;
        // Recreating an interface keeps its tap id (the
        // original deletes and recreates the same device).
        let key = format!("local-interface:{dev_id}");
        let existing_tap = store
            .find(&key)
            .and_then(|existing| existing["params"]["tap_id"].as_u64());
        let tap_id = match existing_tap {
            Some(id) => id,
            None => store.alloc_tap_id(),
        };
        let request = json!({
            "entity": "agent",
            "message": "add-local-interface",
            "params": {
                "dev_id": dev_id,
                "addr": addr,
                "host_if_name": host_if_name,
                "type": ty,
                "tap_id": tap_id,
                "tap": args.flag("tap"),
                "no_vppsb": args.flag("no_vppsb"),
                "features": !args.flag("no_features"),
                "ospf": !args.flag("no_ospf"),
                "bgp": !args.flag("no_bgp"),
            },
        });
        Ok((store, request, tap_id))
    })();
    let (mut store, request, tap_id) = match parsed {
        Ok(parsed) => parsed,
        Err(err) => return (1, format!("{err}\n")),
    };
    let params = request["params"].clone();
    store.upsert(request);
    if let Err(err) = crate::localcfg::save(&config.state_dir, &store) {
        return (1, format!("{err}\n"));
    }
    match configure_converge(config, args, &store, &[]) {
        Ok(report) => (
            0,
            configure_report(
                &format!(
                    "local interface created: dev_id {} (host-if {}, addr {}, type {}); \
                     on VPP data planes its name is tap{tap_id}",
                    params["dev_id"].as_str().unwrap_or_default(),
                    params["host_if_name"].as_str().unwrap_or_default(),
                    params["addr"].as_str().unwrap_or_default(),
                    params["type"].as_str().unwrap_or_default(),
                ),
                &report,
            ),
        ),
        Err(err) => (1, format!("{err}\n")),
    }
}

const INTERFACES_DELETE_USAGE: &str = "usage: reflexion-agent configure router interfaces delete \
     (--dev-id <dev_id> | --vpp-if-name <tapN>) [--ignore-errors] \
     [--no-features] [--no-ospf] [--no-bgp]";

fn configure_interfaces_delete(config: &AgentConfig, args: &ParsedArgs) -> (i32, String) {
    let ignore_errors = args.flag("ignore_errors");
    let fail = |text: String| -> (i32, String) {
        if ignore_errors {
            (0, format!("{text} (--ignore-errors: continuing)\n"))
        } else {
            (1, format!("{text}\n"))
        }
    };
    let mut store = match crate::localcfg::load(&config.state_dir) {
        Ok(store) => store,
        Err(err) => return fail(err),
    };
    // The store keys local interfaces by dev_id (the
    // original's delete keys on the VPP name instead; that
    // spelling is accepted and resolved against the store).
    let key = match (args.value("dev_id"), args.value("vpp_if_name")) {
        (Some(dev_id), _) => format!("local-interface:{dev_id}"),
        (None, Some(vpp_name)) => {
            match store.requests.iter().find_map(|request| {
                let tap_id = request["params"]["tap_id"].as_u64()?;
                (format!("tap{tap_id}") == vpp_name).then(|| crate::sync::entity_key(request))
            }) {
                Some(key) => key,
                None => {
                    return fail(format!(
                        "no locally configured interface with VPP name {vpp_name}"
                    ))
                }
            }
        }
        (None, None) => {
            return fail(format!(
                "missing --dev-id or --vpp-if-name: {INTERFACES_DELETE_USAGE}"
            ))
        }
    };
    let Some(stored) = store.take(&key) else {
        return fail(format!("no locally configured interface {key}"));
    };
    if let Err(err) = crate::localcfg::save(&config.state_dir, &store) {
        return fail(err);
    }
    // The teardown rides this converge as a one-shot remove
    // request built from the stored create: its resulting
    // plan carries the teardown lines, which is how the
    // target removes the device.
    let remove = json!({
        "entity": "agent",
        "message": "remove-local-interface",
        "params": stored["params"].clone(),
    });
    match configure_converge(config, args, &store, std::slice::from_ref(&remove)) {
        Ok(report) => (
            0,
            configure_report(&format!("local interface deleted: {key}"), &report),
        ),
        Err(err) => fail(err),
    }
}

const SPAN_USAGE: &str =
    "usage: reflexion-agent configure router span create --src-dev-id <dev_id> \
     --dest-vpp-if-name <name> | span delete --src-dev-id <dev_id> [--ignore-errors]";

fn configure_span(config: &AgentConfig, args: &ParsedArgs, delete: bool) -> (i32, String) {
    let ignore_errors = delete && args.flag("ignore_errors");
    let fail = |text: String| -> (i32, String) {
        if ignore_errors {
            (0, format!("{text} (--ignore-errors: continuing)\n"))
        } else {
            (1, format!("{text}\n"))
        }
    };
    let src_dev_id = match configure_required(args, "src_dev_id", SPAN_USAGE) {
        Ok(value) => value.to_string(),
        Err(err) => return fail(err),
    };
    let key = format!("local-span:{src_dev_id}");
    let mut store = match crate::localcfg::load(&config.state_dir) {
        Ok(store) => store,
        Err(err) => return fail(err),
    };
    if delete {
        let Some(stored) = store.take(&key) else {
            return fail(format!("no locally configured span {key}"));
        };
        if let Err(err) = crate::localcfg::save(&config.state_dir, &store) {
            return fail(err);
        }
        let remove = json!({
            "entity": "agent",
            "message": "remove-local-span",
            "params": stored["params"].clone(),
        });
        return match configure_converge(config, args, &store, std::slice::from_ref(&remove)) {
            Ok(report) => (
                0,
                configure_report(&format!("local span deleted: {key}"), &report),
            ),
            Err(err) => fail(err),
        };
    }
    let dest = match configure_required(args, "dest_vpp_if_name", SPAN_USAGE) {
        Ok(value) => value.to_string(),
        Err(err) => return fail(err),
    };
    store.upsert(json!({
        "entity": "agent",
        "message": "add-local-span",
        "params": { "src_dev_id": src_dev_id, "dest_vpp_if_name": dest },
    }));
    if let Err(err) = crate::localcfg::save(&config.state_dir, &store) {
        return fail(err);
    }
    match configure_converge(config, args, &store, &[]) {
        Ok(report) => (
            0,
            configure_report(
                &format!("local span created: {key} destination {dest}"),
                &report,
            ),
        ),
        Err(err) => fail(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applier::AppliedState;
    use serde_json::json;
    use std::fs;
    use std::path::Path;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn target_selection_defaults_to_file_and_rejects_bad_values() {
        let spec = spec_for("run");
        let args = parse(&strings(&[]), &spec).unwrap();
        assert_eq!(target_is_real(&args), Ok(false));
        let args = parse(&strings(&["--target", "file"]), &spec).unwrap();
        assert_eq!(target_is_real(&args), Ok(false));
        let args = parse(&strings(&["--target", "real"]), &spec).unwrap();
        assert_eq!(target_is_real(&args), Ok(true));
        let args = parse(&strings(&["--target", "bogus"]), &spec).unwrap();
        let err = target_is_real(&args).unwrap_err();
        assert!(err.contains("--target expects file or real"), "{err}");
    }

    fn test_config(dir: &Path) -> AgentConfig {
        AgentConfig {
            server: "https://localhost:3443".to_string(),
            machine_name: "test-edge".to_string(),
            state_dir: dir.to_path_buf(),
            machine_id_override: None,
        }
    }

    // -- parser -------------------------------------------------

    #[test]
    fn parser_normalizes_underscores_and_bundles_shorts() {
        let parsed = parse(&strings(&["--soft", "-qp"]), &spec_for("reset")).unwrap();
        assert!(parsed.flag("soft"));
        assert!(parsed.flag("quiet"));
        assert!(parsed.flag("pppoe"));

        let parsed = parse(&strings(&["--dont_stop_vpp"]), &spec_for("stop")).unwrap();
        assert!(parsed.flag("dont-stop-vpp"));
        assert!(parsed.flag("dont_stop_vpp"));
    }

    #[test]
    fn parser_values_equals_next_and_multi() {
        let parsed = parse(
            &strings(&["--file=out.tgz", "--path", "/tmp/x"]),
            &spec_for("dump"),
        )
        .unwrap();
        assert_eq!(parsed.value("file"), Some("out.tgz"));
        assert_eq!(parsed.value("path"), Some("/tmp/x"));

        let parsed = parse(
            &strings(&["-i", "inject_requests", "filename=req.json", "-q"]),
            &spec_for("cli"),
        )
        .unwrap();
        assert_eq!(
            parsed.values_all("api"),
            ["inject_requests", "filename=req.json"]
        );
        assert!(parsed.flag("quiet"));

        // Global options are accepted everywhere.
        let parsed = parse(
            &strings(&["--state-dir", "/var/tmp/state", "-s"]),
            &spec_for("reset"),
        )
        .unwrap();
        assert_eq!(parsed.value("state-dir"), Some("/var/tmp/state"));
    }

    #[test]
    fn parser_rejects_unknown_options() {
        assert!(parse(&strings(&["--bogus"]), &spec_for("reset")).is_err());
        assert!(parse(&strings(&["-z"]), &spec_for("reset")).is_err());
        assert!(parse(&strings(&["--file"]), &spec_for("dump")).is_err());
    }

    // -- sha256 ---------------------------------------------------

    #[test]
    fn sha256_known_answers() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // One million 'a' (multi-block streaming through padding).
        let data = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&data),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    // -- start / stop ----------------------------------------------

    #[test]
    fn stop_and_start_toggle_the_flag() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let (code, out) = cmd_stop(
            &config,
            &parse(&strings(&["-r", "-a"]), &spec_for("stop")).unwrap(),
        );
        assert_eq!(code, 0);
        assert!(out.contains("connection stop recorded"));
        assert!(control::connection_stopped(dir.path()));
        let (code, _) = cmd_start(&config, &parse(&strings(&[]), &spec_for("start")).unwrap());
        assert_eq!(code, 0);
        assert!(!control::connection_stopped(dir.path()));
    }

    // -- reset ------------------------------------------------------

    fn registered_state(dir: &Path) {
        Identity {
            device_token: "token".to_string(),
            server: "manage:3443".to_string(),
        }
        .store(dir)
        .unwrap();
        fs::write(dir.join("current.json"), r#"{"version": 1}"#).unwrap();
    }

    #[test]
    fn reset_soft_keeps_registration() {
        let dir = tempfile::tempdir().unwrap();
        registered_state(dir.path());
        let config = test_config(dir.path());
        let args = parse(&strings(&["-s"]), &spec_for("reset")).unwrap();
        let (code, out) = cmd_reset(&config, &args, false);
        assert_eq!(code, 0);
        assert!(out.contains("stays registered"));
        assert!(Identity::load(dir.path()).unwrap().is_some());
        assert!(!dir.path().join("current.json").exists());
    }

    #[test]
    fn reset_full_needs_confirmation_unless_quiet() {
        let dir = tempfile::tempdir().unwrap();
        registered_state(dir.path());
        let config = test_config(dir.path());
        let args = parse(&strings(&[]), &spec_for("reset")).unwrap();
        let (code, _) = cmd_reset(&config, &args, false);
        assert_eq!(code, 1);
        assert!(Identity::load(dir.path()).unwrap().is_some());

        let (code, out) = cmd_reset(&config, &args, true);
        assert_eq!(code, 0);
        assert!(out.contains("device reset"));
        assert!(Identity::load(dir.path()).unwrap().is_none());
        // The connection is stopped as part of the reset.
        assert!(control::connection_stopped(dir.path()));

        // -q waives the confirmation entirely.
        registered_state(dir.path());
        let args = parse(&strings(&["-q"]), &spec_for("reset")).unwrap();
        let (code, _) = cmd_reset(&config, &args, false);
        assert_eq!(code, 0);
        assert!(Identity::load(dir.path()).unwrap().is_none());
    }

    #[test]
    fn reset_pppoe_clears_store_entries() {
        let dir = tempfile::tempdir().unwrap();
        registered_state(dir.path());
        fs::write(
            dir.path().join(control::UI_INTERFACES_FILE),
            r#"{"ppp0": {"address": "10.0.0.2/32"}}"#,
        )
        .unwrap();
        let config = test_config(dir.path());
        // Without -p the note is printed and the entry stays.
        let args = parse(&strings(&["-s"]), &spec_for("reset")).unwrap();
        let (code, out) = cmd_reset(&config, &args, false);
        assert_eq!(code, 0);
        assert!(out.contains("doesn't clear pppoe"));
        assert!(control::has_pppoe_entries(dir.path()));
        // With -p it is cleared.
        let args = parse(&strings(&["-s", "-p"]), &spec_for("reset")).unwrap();
        let (code, _) = cmd_reset(&config, &args, false);
        assert_eq!(code, 0);
        assert!(!control::has_pppoe_entries(dir.path()));
    }

    // -- show -------------------------------------------------------

    fn applied_state(dir: &Path) {
        let applier = Applier::new(dir).unwrap();
        applier.apply(&json!({ "version": 3 })).unwrap();
        applier
            .save_applied(&AppliedState {
                requests: vec![
                    json!({"entity": "agent", "message": "add-interface", "params": {"dev_id": "pci:0000:00:08.0", "type": "wan", "addr": "192.0.2.1/24"}}),
                    json!({"entity": "agent", "message": "start-router", "params": {}}),
                ],
                plan: EdgePlan::default(),
                failed: false,
                multilink: Default::default(),
            })
            .unwrap();
    }

    #[test]
    fn show_reports_state() {
        let dir = tempfile::tempdir().unwrap();
        registered_state(dir.path());
        applied_state(dir.path());
        let config = test_config(dir.path());

        let args = parse(&strings(&["--agent", "version"]), &spec_for("show")).unwrap();
        let (code, out) = cmd_show(&config, &args);
        assert_eq!(code, 0);
        assert!(out.contains("reflexion-agent"));
        assert!(out.contains(crate::PROTOCOL_VERSION));

        let args = parse(
            &strings(&["--configuration", "signature"]),
            &spec_for("show"),
        )
        .unwrap();
        let (code, out) = cmd_show(&config, &args);
        assert_eq!(code, 0);
        let digest = out.trim().lines().last().unwrap();
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));

        let args = parse(&strings(&["--networks", "wan"]), &spec_for("show")).unwrap();
        let (code, out) = cmd_show(&config, &args);
        assert_eq!(code, 0);
        assert!(out.contains("pci:0000:00:08.0"));

        let args = parse(&strings(&["--database", "jobs"]), &spec_for("show")).unwrap();
        let (code, out) = cmd_show(&config, &args);
        assert_eq!(code, 0);
        assert!(out.contains("no local jobs database"));

        // The cache summary never carries the device token.
        let args = parse(&strings(&["--agent", "cache"]), &spec_for("show")).unwrap();
        let (code, out) = cmd_show(&config, &args);
        assert_eq!(code, 0);
        assert!(!out.contains("token"));
        assert!(out.contains("\"registered\": true"));
    }

    #[test]
    fn show_requires_a_selector_and_valid_choices() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let args = parse(&strings(&[]), &spec_for("show")).unwrap();
        assert_eq!(cmd_show(&config, &args).0, 1);
        let args = parse(&strings(&["--agent", "bogus"]), &spec_for("show")).unwrap();
        assert_eq!(cmd_show(&config, &args).0, 1);
        let args = parse(&strings(&["--status", "bogus"]), &spec_for("show")).unwrap();
        assert_eq!(cmd_show(&config, &args).0, 1);
    }

    // -- dump -------------------------------------------------------

    #[test]
    fn dump_writes_an_archive() {
        let dir = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let args = parse(
            &strings(&["--path", out_dir.path().to_str().unwrap()]),
            &spec_for("dump"),
        )
        .unwrap();
        let (code, out) = cmd_dump(&config, &args);
        assert_eq!(code, 0);
        let name = out.trim().trim_start_matches("dump written to ");
        let path = PathBuf::from(name);
        assert!(path.exists());
        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("fwdump-test-edge-"));
    }

    // -- cli runner ---------------------------------------------------

    #[test]
    fn template_substitution_scalars_and_fields() {
        let template = json!({
            "__HOST__": "edge-1",
            "__INTERFACE_1__": { "dev_id": "pci:0000:00:08.0", "name": "enp0s8" }
        });
        let script =
            r#"[{"name": "__HOST__", "dev": "__INTERFACE_1__dev_id", "whole": __INTERFACE_1__}]"#;
        let out = apply_template(script, &template);
        assert!(out.contains("\"edge-1\""));
        assert!(out.contains("pci:0000:00:08.0"));
        assert!(out.contains("\"name\":\"enp0s8\"") || out.contains("\"name\": \"enp0s8\""));
    }

    fn sync_script() -> Vec<Value> {
        vec![json!({
            "entity": "agent", "message": "sync-device",
            "params": { "requests": [{
                "entity": "agent", "message": "add-interface",
                "params": { "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk",
                            "type": "LAN", "dhcp": "no",
                            "addr": "192.168.1.1/24", "addr6": "" } }] },
        })]
    }

    /// Spins the inbox watcher over a fresh state dir, the
    /// loopback daemon the injection tests run against.
    fn live_daemon(config: &AgentConfig) -> std::sync::Arc<crate::sync::SyncEngine> {
        let engine = std::sync::Arc::new(crate::sync::SyncEngine::new(&config.state_dir).unwrap());
        crate::inject::spawn_watcher(engine.clone(), config.state_dir.clone(), Vec::new());
        engine
    }

    #[test]
    fn injection_runs_live_against_the_watcher() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let engine = live_daemon(&config);
        let (code, report, return_value) = run_injection(
            &config,
            &sync_script(),
            false,
            std::time::Duration::from_secs(5),
        );
        assert_eq!(code, 0, "{report}");
        assert!(report.contains("ok sync-device"), "{report}");
        assert_eq!(return_value.unwrap()["ok"], json!(1));
        // The set landed through the job path.
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests.len(), 1);
    }

    #[test]
    fn injection_without_a_daemon_reports_queued() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let (code, report, return_value) = run_injection(
            &config,
            &sync_script(),
            false,
            std::time::Duration::from_millis(50),
        );
        assert_eq!(code, 1);
        assert!(report.starts_with("queued:"), "{report}");
        assert_eq!(return_value.unwrap()["ok"], json!(0));
        // And the drop is still there for a later daemon.
        let inbox = std::fs::read_dir(dir.path().join("inbox")).unwrap();
        assert_eq!(inbox.count(), 1);
    }

    #[test]
    fn cli_file_injection_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        live_daemon(&config);
        let script = dir.path().join("requests.json");
        std::fs::write(&script, serde_json::to_string(&sync_script()).unwrap()).unwrap();
        let args = parse(
            &strings(&["-f", script.to_str().unwrap()]),
            &spec_for("cli"),
        )
        .unwrap();
        let (code, out) = cmd_cli(&config, &args);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("ok sync-device"), "{out}");
    }

    #[test]
    fn yaml_template_selects_the_hardware_section() {
        // The original's template shape (fwagent/tests
        // conftest): globals plus a per-machine section.
        let template = r#"
devices:
  globals:
    INTERFACE_1:
      dev_id: pci:0000:00:03.0
      addr: 10.0.0.1/24
      name: drop-me
      tamper: drop-me-too
  QEMU__Standard_PC:
    INTERFACE_1:
      dev_id: pci:0000:00:08.0
"#;
        let parsed: Value = {
            let yaml: serde_yaml::Value = serde_yaml::from_str(template).unwrap();
            serde_json::from_str(&serde_json::to_string(&yaml).unwrap()).unwrap()
        };
        let devices = parsed["devices"].as_object().unwrap();
        let data = select_template_data(devices, Some("QEMU"), Some("Standard PC"));
        // The section's dev_id wins; the globals' addr
        // fills in.
        assert_eq!(data["INTERFACE_1"]["dev_id"], json!("pci:0000:00:08.0"));
        assert_eq!(data["INTERFACE_1"]["addr"], json!("10.0.0.1/24"));
        // An unknown machine falls back to globals.
        let data = select_template_data(devices, Some("ACME"), Some("Box"));
        assert_eq!(data["INTERFACE_1"]["dev_id"], json!("pci:0000:00:03.0"));
    }

    #[test]
    fn yaml_template_substitutes_structurally() {
        let dir = tempfile::tempdir().unwrap();
        let template = dir.path().join("template.yaml");
        std::fs::write(
            &template,
            "INTERFACE_1:\n  dev_id: pci:0000:00:08.0\n  addr: 10.0.0.1/24\n  name: n\n  tamper: t\n",
        )
        .unwrap();
        let script = dir.path().join("requests.json");
        std::fs::write(
            &script,
            r#"[{"entity": "agent", "message": "add-interface",
                 "params": {"iface": "__INTERFACE_1__",
                            "dev_id": "__INTERFACE_1__dev_id",
                            "note": "plain"}}]"#,
        )
        .unwrap();
        let requests =
            load_script(script.to_str().unwrap(), Some(template.to_str().unwrap())).unwrap();
        let params = &requests[0]["params"];
        // Whole-object replacement drops name/tamper.
        assert_eq!(
            params["iface"],
            json!({ "dev_id": "pci:0000:00:08.0", "addr": "10.0.0.1/24" })
        );
        assert_eq!(params["dev_id"], json!("pci:0000:00:08.0"));
        assert_eq!(params["note"], json!("plain"));
        // A missing field is an error naming it.
        let err = substitute_structural(&json!("__INTERFACE_1__nope"), &{
            let mut map = serde_json::Map::new();
            map.insert("INTERFACE_1".to_string(), json!({ "dev_id": "x" }));
            map
        })
        .unwrap_err();
        assert!(err.contains("nope"), "{err}");
    }

    #[test]
    fn cli_api_rejects_unknown_apis() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let args = parse(&strings(&["-i", "get_device_info"]), &spec_for("cli")).unwrap();
        let (code, out) = cmd_cli(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("unsupported api"));
    }

    // -- configure ----------------------------------------------------

    fn configure_args(argv: &[&str]) -> ParsedArgs {
        parse(&strings(argv), &spec_for("configure")).unwrap()
    }

    #[test]
    fn configure_create_converges_through_the_sync_engine() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let args = configure_args(&[
            "router",
            "interfaces",
            "create",
            "--type",
            "lan",
            "--addr",
            "10.72.25.25/24",
            "--host-if-name",
            "vpp-vpn1",
            "--dev-id",
            "pci:0000:00:08.0",
        ]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("local interface created"), "{out}");
        assert!(out.contains("tap0"), "{out}");
        // The store holds the request, and the engine's
        // file target recorded the plan the create implies.
        let store = crate::localcfg::load(dir.path()).unwrap();
        assert_eq!(store.requests.len(), 1);
        assert_eq!(store.requests[0]["message"], "add-local-interface");
        assert_eq!(store.next_tap_id, 1);
        let plan = std::fs::read_to_string(dir.path().join("plan-current.txt")).unwrap();
        assert!(
            plan.contains("create tap id 0 host-if-name vpp-vpn1"),
            "{plan}"
        );
        assert!(
            plan.contains("set interface ip address tap0 10.72.25.25/24"),
            "{plan}"
        );
        // The applied state carries the local entity.
        let engine = crate::sync::SyncEngine::new(dir.path()).unwrap();
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests.len(), 1);
        assert_eq!(
            crate::sync::entity_key(&applied.requests[0]),
            "local-interface:pci:0000:00:08.0"
        );
    }

    #[test]
    fn configure_create_validates_like_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        // Bad type.
        let args = configure_args(&[
            "router",
            "interfaces",
            "create",
            "--type",
            "dmz",
            "--addr",
            "10.0.0.1/24",
            "--host-if-name",
            "x",
            "--dev-id",
            "d",
        ]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("--type expects wan or lan"), "{out}");
        // Bad address.
        let args = configure_args(&[
            "router",
            "interfaces",
            "create",
            "--type",
            "lan",
            "--addr",
            "999.0.0.1/24",
            "--host-if-name",
            "x",
            "--dev-id",
            "d",
        ]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("--addr expects"), "{out}");
        // Host name over the original's 15 characters.
        let args = configure_args(&[
            "router",
            "interfaces",
            "create",
            "--type",
            "lan",
            "--addr",
            "NONE",
            "--host-if-name",
            "0123456789abcdef",
            "--dev-id",
            "d",
        ]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("15 characters"), "{out}");
        // Missing required option.
        let args = configure_args(&["router", "interfaces", "create", "--type", "lan"]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("missing --addr"), "{out}");
        // Nothing was stored by the failures.
        assert!(crate::localcfg::load(dir.path())
            .unwrap()
            .requests
            .is_empty());
    }

    #[test]
    fn configure_delete_is_symmetric_and_carries_the_teardown() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let create = configure_args(&[
            "router",
            "interfaces",
            "create",
            "--type",
            "wan",
            "--addr",
            "10.0.0.1/24",
            "--host-if-name",
            "wan-local",
            "--dev-id",
            "pci:0000:00:09.0",
        ]);
        let (code, out) = cmd_configure(&config, &create);
        assert_eq!(code, 0, "{out}");
        // Delete by the original's key spelling (the VPP name).
        let delete = configure_args(&["router", "interfaces", "delete", "--vpp-if-name", "tap0"]);
        let (code, out) = cmd_configure(&config, &delete);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("local interface deleted"), "{out}");
        // The store is empty and the applied set no longer
        // holds the create; the delete converge's plan (the
        // file target's record of what was applied last)
        // carries the teardown lines.
        assert!(crate::localcfg::load(dir.path())
            .unwrap()
            .requests
            .is_empty());
        let engine = crate::sync::SyncEngine::new(dir.path()).unwrap();
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert!(
            applied
                .requests
                .iter()
                .all(|request| request["message"] != "add-local-interface"),
            "{applied:?}"
        );
        let plan = std::fs::read_to_string(dir.path().join("plan-current.txt")).unwrap();
        assert!(plan.contains("delete tap tap0"), "{plan}");
        assert!(
            plan.contains("set interface ip address del tap0 10.0.0.1/24"),
            "{plan}"
        );
        // Deleting again fails — unless --ignore-errors.
        let (code, out) = cmd_configure(&config, &delete);
        assert_eq!(code, 1);
        assert!(out.contains("no locally configured interface"), "{out}");
        let delete_lenient = configure_args(&[
            "router",
            "interfaces",
            "delete",
            "--dev-id",
            "pci:0000:00:09.0",
            "--ignore-errors",
        ]);
        let (code, _) = cmd_configure(&config, &delete_lenient);
        assert_eq!(code, 0);
    }

    #[test]
    fn configure_span_create_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        // A backend-shaped interface in the applied set, so
        // the span source resolves through the plan's name
        // map like the daemon's translation would.
        let engine = crate::sync::SyncEngine::new(dir.path()).unwrap();
        engine
            .sync(
                &[json!({
                    "entity": "agent",
                    "message": "add-interface",
                    "params": { "dev_id": "pci:0000:00:08.0", "addr": "192.168.1.1/24" },
                })],
                false,
            )
            .unwrap();
        drop(engine);
        let create = configure_args(&[
            "router",
            "span",
            "create",
            "--src-dev-id",
            "pci:0000:00:08.0",
            "--dest-vpp-if-name",
            "tap0",
        ]);
        let (code, out) = cmd_configure(&config, &create);
        assert_eq!(code, 0, "{out}");
        let plan = std::fs::read_to_string(dir.path().join("plan-current.txt")).unwrap();
        assert!(plan.contains("destination tap0"), "{plan}");
        let delete = configure_args(&[
            "router",
            "span",
            "delete",
            "--src-dev-id",
            "pci:0000:00:08.0",
        ]);
        let (code, out) = cmd_configure(&config, &delete);
        assert_eq!(code, 0, "{out}");
        let plan = std::fs::read_to_string(dir.path().join("plan-current.txt")).unwrap();
        assert!(plan.contains("disable"), "{plan}");
        assert!(crate::localcfg::load(dir.path())
            .unwrap()
            .requests
            .is_empty());
    }

    #[test]
    fn configure_unsupported_paths_keep_their_answers() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let args = configure_args(&["pppoe", "interfaces", "create", "--if-name", "ppp0"]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("not supported"), "{out}");
        let args = configure_args(&[
            "jobs",
            "update",
            "--job-id",
            "1",
            "--request",
            "x",
            "--command",
            "y",
            "--job-error",
            "z",
        ]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("not supported"), "{out}");
        let args = configure_args(&["bogus"]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 1);
        assert!(out.contains("usage:"), "{out}");
    }

    #[test]
    fn configure_recovery_stop_is_a_noop_when_nothing_is_in_progress() {
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        let args = configure_args(&["agent", "connection", "recovery", "stop"]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("not in progress"), "{out}");
    }

    #[test]
    fn configure_recovery_stop_restores_the_displaced_configuration() {
        use crate::recovery::{ConnectionWatchdogSettings, RecoveryState, RecoveryWatchdog};
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        // Two configurations through the engine (the
        // second snapshots the first), then the
        // watchdog's rollback to the first, exactly as
        // the channel feed performs it.
        let engine = build_engine(
            &config,
            crate::edge::ControlPlane::Frr,
            crate::edge::DataPlane::VppDpdk,
            false,
        )
        .unwrap();
        let iface = |addr: &str| {
            json!({ "entity": "interfaces", "message": "add-interface",
                "params": { "dev_id": "pci:1", "deviceType": "dpdk", "type": "WAN",
                            "addr": addr, "isAssigned": true } })
        };
        let first = vec![iface("10.0.0.1/24")];
        let second = vec![iface("10.0.0.2/24")];
        engine.sync(&first, false).unwrap();
        engine.sync(&second, false).unwrap();
        let mut watchdog =
            RecoveryWatchdog::load(dir.path(), ConnectionWatchdogSettings::default());
        watchdog.note_config_changed(std::time::SystemTime::now());
        watchdog.on_connect_failed(std::time::SystemTime::now(), true);
        assert_eq!(
            watchdog.on_connect_failed(std::time::SystemTime::now(), true),
            crate::recovery::RecoveryAction::RollbackToPrevious
        );
        engine.rollback_to_previous().unwrap();
        watchdog.note_rollback_applied(second.clone());
        watchdog.save(dir.path()).unwrap();
        drop(engine);

        let args = configure_args(&["agent", "connection", "recovery", "stop"]);
        let (code, out) = cmd_configure(&config, &args);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("restored the configuration"), "{out}");
        assert!(
            out.contains("connection recovery stopped (was IN_PROGRESS)"),
            "{out}"
        );
        // The displaced (second) configuration is
        // applied again and the record is disarmed.
        let applier = Applier::new(dir.path()).unwrap();
        let applied = applier.applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, second);
        let watchdog = RecoveryWatchdog::load(dir.path(), ConnectionWatchdogSettings::default());
        assert_eq!(watchdog.state(), RecoveryState::Idle);
        assert!(!watchdog.rolled_back());
        // And `show --watchdog connection` reports the
        // real state.
        let out = show_watchdog(&config, "connection").unwrap();
        assert!(out.contains("connection recovery: IDLE"), "{out}");
    }

    // -- show --healing -------------------------------------------------

    #[test]
    fn show_healing_reports_policies_state_and_events() {
        use crate::healing::{record_event, save_healing_state, HealEvent, HealingState};
        let dir = tempfile::tempdir().unwrap();
        let config = test_config(dir.path());
        // No applied configuration: the opt-in nature
        // is the report.
        let out = show_healing(&config, "status").unwrap();
        assert!(out.contains("no policies"), "{out}");
        assert!(show_healing(&config, "bogus").is_err());
        // Apply a set carrying one policy, persist a
        // runtime and one audit event: all three ride
        // the report.
        let engine = build_engine(&config, ControlPlane::Frr, DataPlane::VppDpdk, false).unwrap();
        engine
            .sync(
                &[
                    json!({"entity": "agent", "message": "add-healing-policy", "params": {
                        "id": "p1", "target": "tunnel", "tunnel-id": 7,
                        "max-loss-pct": 20.0, "action": "restart-tunnel"
                    }}),
                ],
                false,
            )
            .unwrap();
        let mut state = HealingState::default();
        record_event(
            &mut state,
            HealEvent {
                at_unix: 42,
                policy_id: "p1".to_string(),
                target: "tunnel-7".to_string(),
                trigger: "loss 50.0% > 20.0%".to_string(),
                action: "restart-tunnel".to_string(),
                outcome: "ok".to_string(),
            },
        );
        save_healing_state(dir.path(), &state).unwrap();
        let out = show_healing(&config, "status").unwrap();
        assert!(
            out.contains("policy p1: target tunnel-7, action restart-tunnel"),
            "{out}"
        );
        assert!(out.contains("loss 50.0% > 20.0%"), "{out}");
    }

    // -- version --------------------------------------------------------

    #[test]
    fn version_table_shape() {
        let out = version_text("test-edge");
        assert!(out.contains("Device test-edge"));
        assert!(out.contains("reflexion-agent"));
        assert!(out.contains(crate::PROTOCOL_VERSION));
    }
}
