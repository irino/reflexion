// SPDX-License-Identifier: AGPL-3.0-or-later
//! `reflexion-agent` command line — the fwagent-facing surface:
//!
//! - `register --server URL --token TOKEN` — register this
//!   device with the management server and persist the issued
//!   device token.
//! - `run` — hold the device channel open (reconnecting with
//!   backoff), applying configurations and reporting statistics.
//! - `status` — show the local registration state and the
//!   applied configuration version.
//! - `ui` — serve the local web UI (home / device information,
//!   system checker, interface inventory/editing, registration,
//!   log viewing and download, service restarts and the
//!   clear/reset danger zone) on `--port` (default 8080).
//!   Independent of registration state: initial setup is its
//!   purpose. See [`reflexion_agent::ui`].
//! - `rollback` — restore the previous configuration.
//! - `plan FILE` — translate a sync-device request set (JSON:
//!   a `{"requests": [...]}` object or a bare array) into the
//!   edge plan it implies and print it. `--ifname DEV=VPPNAME`
//!   supplies the dev_id → VPP interface name resolutions the
//!   translation needs (repeatable).
//!
//! `--state-dir DIR` (default `/var/lib/reflexion-agent`) and
//! `--machine-name NAME` (default: hostname) apply to all
//! subcommands.

use reflexion_agent::applier::Applier;
use reflexion_agent::client;
use reflexion_agent::config::{AgentConfig, Identity};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

fn parse_options(args: &[String]) -> (Vec<String>, Vec<(String, String)>) {
    let mut positional = Vec::new();
    let mut options = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(name) = arg.strip_prefix("--") {
            let value = iter.next().cloned().unwrap_or_default();
            options.push((name.to_string(), value));
        } else {
            positional.push(arg.clone());
        }
    }
    (positional, options)
}

fn option<'a>(options: &'a [(String, String)], name: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn build_config(options: &[(String, String)]) -> AgentConfig {
    let state_dir = option(options, "state-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/reflexion-agent"));
    let machine_name = option(options, "machine-name")
        .map(str::to_string)
        .unwrap_or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .map(|text| text.trim().to_string())
                .unwrap_or_else(|_| "reflexion-agent".to_string())
        });
    AgentConfig {
        server: option(options, "server")
            .unwrap_or("https://localhost:3443")
            .to_string(),
        machine_name,
        state_dir,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (positional, options) = parse_options(&args);
    let config = build_config(&options);
    match positional.first().map(String::as_str) {
        Some("register") => {
            let Some(token) = option(&options, "token") else {
                eprintln!("register requires --token TOKEN");
                return ExitCode::FAILURE;
            };
            match client::register(&config, token).await {
                Ok(identity) => {
                    println!("registered; broker: {}", identity.server);
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("registration failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("run") => {
            let Some(identity) = load_identity(&config) else {
                return ExitCode::FAILURE;
            };
            let plane = match option(&options, "plane") {
                Some(text) => match reflexion_agent::edge::ControlPlane::parse(text) {
                    Some(plane) => plane,
                    None => {
                        eprintln!("--plane expects frr or zebrars, got {text}");
                        return ExitCode::FAILURE;
                    }
                },
                None => reflexion_agent::edge::ControlPlane::Frr,
            };
            let dataplane = match option(&options, "dataplane") {
                Some(text) => match reflexion_agent::edge::DataPlane::parse(text) {
                    Some(dataplane) => dataplane,
                    None => {
                        eprintln!(
                            "--dataplane expects kernel, cradle, vpp-af-xdp or vpp-dpdk, got {text}"
                        );
                        return ExitCode::FAILURE;
                    }
                },
                None => reflexion_agent::edge::DataPlane::VppDpdk,
            };
            if dataplane == reflexion_agent::edge::DataPlane::Cradle
                && plane != reflexion_agent::edge::ControlPlane::ZebraRs
            {
                eprintln!("--dataplane cradle requires --plane zebrars");
                return ExitCode::FAILURE;
            }
            let engine = match reflexion_agent::sync::SyncEngine::with_options(
                &config.state_dir,
                plane,
                dataplane,
            ) {
                Ok(engine) => engine,
                Err(err) => {
                    eprintln!("cannot open state dir: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let broker = option(&options, "broker");
            let mut backoff = Duration::from_secs(1);
            loop {
                match client::run(&config, &identity, &engine, broker).await {
                    Ok(()) => {}
                    Err(err) => eprintln!("channel error: {err}"),
                }
                eprintln!("reconnecting in {}s", backoff.as_secs());
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(60));
            }
        }
        Some("ui") => {
            let port: u16 = match option(&options, "port") {
                Some(text) => match text.parse() {
                    Ok(port) => port,
                    Err(_) => {
                        eprintln!("--port expects a port number, got {text}");
                        return ExitCode::FAILURE;
                    }
                },
                None => reflexion_agent::ui::DEFAULT_PORT,
            };
            let requested_bind = match option(&options, "bind") {
                Some(text) => match text.parse::<std::net::IpAddr>() {
                    Ok(addr) => Some(addr),
                    Err(_) => {
                        eprintln!("--bind expects an IP address, got {text}");
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };
            let password = reflexion_agent::ui::load_password(&config.state_dir);
            let settings = reflexion_agent::ui::resolve_settings(requested_bind, port, password);
            match reflexion_agent::ui::serve(config, settings).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("ui failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("status") => {
            match Identity::load(&config.state_dir) {
                Ok(Some(_)) => println!("registered: yes"),
                Ok(None) => println!("registered: no"),
                Err(err) => {
                    eprintln!("cannot read identity: {err}");
                    return ExitCode::FAILURE;
                }
            }
            if let Ok(applier) = Applier::new(&config.state_dir) {
                match applier.current_version() {
                    Ok(Some(version)) => println!("applied config version: {version}"),
                    Ok(None) => println!("applied config version: none"),
                    Err(err) => println!("applied config version: unreadable ({err})"),
                }
            }
            ExitCode::SUCCESS
        }
        Some("rollback") => {
            let applier = match Applier::new(&config.state_dir) {
                Ok(applier) => applier,
                Err(err) => {
                    eprintln!("cannot open state dir: {err}");
                    return ExitCode::FAILURE;
                }
            };
            match applier.rollback() {
                Ok(true) => {
                    println!("rolled back to the previous configuration");
                    ExitCode::SUCCESS
                }
                Ok(false) => {
                    println!("no previous configuration to roll back to");
                    ExitCode::FAILURE
                }
                Err(err) => {
                    eprintln!("rollback failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("plan") => {
            let Some(file) = positional.get(1) else {
                eprintln!("plan requires a request-set JSON file");
                return ExitCode::FAILURE;
            };
            let text = match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(err) => {
                    eprintln!("cannot read {file}: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let parsed: Result<serde_json::Value, _> = serde_json::from_str(&text);
            let requests = match parsed {
                Ok(serde_json::Value::Array(items)) => items,
                Ok(serde_json::Value::Object(mut map)) => match map.remove("requests") {
                    Some(serde_json::Value::Array(items)) => items,
                    _ => {
                        eprintln!("{file}: expected a requests array");
                        return ExitCode::FAILURE;
                    }
                },
                Ok(_) => {
                    eprintln!("{file}: expected a requests array or an object with one");
                    return ExitCode::FAILURE;
                }
                Err(err) => {
                    eprintln!("{file}: invalid JSON: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let mut names = std::collections::HashMap::new();
            for (key, value) in &options {
                if key == "ifname" {
                    match value.split_once('=') {
                        Some((dev, name)) => {
                            names.insert(dev.to_string(), name.to_string());
                        }
                        None => {
                            eprintln!("--ifname expects DEV=VPPNAME, got {value}");
                            return ExitCode::FAILURE;
                        }
                    }
                }
            }
            let plane = match option(&options, "plane") {
                Some(text) => match reflexion_agent::edge::ControlPlane::parse(text) {
                    Some(plane) => plane,
                    None => {
                        eprintln!("--plane expects frr or zebrars, got {text}");
                        return ExitCode::FAILURE;
                    }
                },
                None => reflexion_agent::edge::ControlPlane::Frr,
            };
            let dataplane = match option(&options, "dataplane") {
                Some(text) => match reflexion_agent::edge::DataPlane::parse(text) {
                    Some(dataplane) => dataplane,
                    None => {
                        eprintln!(
                            "--dataplane expects kernel, cradle, vpp-af-xdp or vpp-dpdk, got {text}"
                        );
                        return ExitCode::FAILURE;
                    }
                },
                None => reflexion_agent::edge::DataPlane::VppDpdk,
            };
            if dataplane == reflexion_agent::edge::DataPlane::Cradle
                && plane != reflexion_agent::edge::ControlPlane::ZebraRs
            {
                eprintln!("--dataplane cradle requires --plane zebrars");
                return ExitCode::FAILURE;
            }
            match reflexion_agent::edge::translate_with_options(&requests, &names, plane, dataplane)
            {
                Ok(plan) => {
                    println!("# vpp cli");
                    for line in &plan.vpp_cli {
                        println!("{line}");
                    }
                    println!("# frr config");
                    for line in &plan.frr_config {
                        println!("{line}");
                    }
                    println!("# zebra-rs config");
                    for line in &plan.routing_yaml {
                        println!("{line}");
                    }
                    println!("# zebra-rs system config");
                    for line in &plan.system_config {
                        println!("{line}");
                    }
                    println!("# vpp api");
                    for line in &plan.vpp_api {
                        println!("{line}");
                    }
                    println!("# host config");
                    for line in &plan.host_config {
                        println!("{line}");
                    }
                    println!("# host commands");
                    for line in &plan.host_commands {
                        println!("{line}");
                    }
                    println!("# notes");
                    for line in &plan.notes {
                        println!("{line}");
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("cannot translate request set: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("version") | Some("--version") | Some("-V") => {
            println!(
                "reflexion-agent {} (protocol {})",
                env!("CARGO_PKG_VERSION"),
                reflexion_agent::PROTOCOL_VERSION
            );
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!(
                "usage: reflexion-agent <register|run|status|rollback|plan|ui|version> [--server URL] [--token TOKEN] [--state-dir DIR] [--machine-name NAME] [--broker ADDR] [--bind IP] [--port PORT]"
            );
            ExitCode::FAILURE
        }
    }
}

fn load_identity(config: &AgentConfig) -> Option<Identity> {
    match Identity::load(&config.state_dir) {
        Ok(Some(identity)) => Some(identity),
        Ok(None) => {
            eprintln!("not registered; run `reflexion-agent register` first");
            None
        }
        Err(err) => {
            eprintln!("cannot read identity: {err}");
            None
        }
    }
}
