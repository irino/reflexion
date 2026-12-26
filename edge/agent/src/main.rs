// SPDX-License-Identifier: AGPL-3.0-or-later
//! `reflexion-agent` command line — the fwagent-facing surface.
//! The command set mirrors the original Python `fwagent` (see
//! `docs/internal-design.md`, "fwagent CLI parity", for the
//! semantic mapping and the conscious deviations):
//!
//! - `register --server URL --token TOKEN` — register this
//!   device with the management server and persist the issued
//!   device token.
//! - `run` / `daemon` — hold the device channel open
//!   (reconnecting with backoff), applying configurations and
//!   reporting statistics. `daemon` is the original's name for
//!   the same mode; its `-c`/`-d` configuration files are read
//!   (see the `daemonconf` module: settings with an equivalent
//!   here are applied, the rest fail the start by name).
//! - `start` / `stop` — resume / suspend the daemon's
//!   management connection (a state-dir flag the channel loop
//!   polls), optionally starting / stopping the router
//!   services with it.
//! - `reset [-s] [-p] [-q]` — clear the applied configuration
//!   (`-s`), or remove the registration as well (full reset);
//!   `-p` also clears PPPoE entries from the local UI's
//!   netplan store.
//! - `show` — print agent / configuration / network /
//!   database / status / watchdog information.
//! - `dump [-f FILE] [-p DIR] [--full] [-c]` — write a support
//!   archive (the original's `fwdump`).
//! - `cli` — live request injection into the running daemon
//!   through the state-dir inbox (`-f` script file, `-i`
//!   inline API, or interactive stdin); offline validation
//!   stays with `plan`.
//! - `simulate -c N [-r] [-d]` — register and hold N fake
//!   devices against the backend (load-test tool).
//! - `configure ...` — the original's dynamic command tree
//!   (router interfaces / span): edits the local request
//!   store and converges it through the sync engine, the
//!   one applier; the branches with no counterpart here
//!   (pppoe, jobs) report why.
//! - `status` — show the local registration state and the
//!   applied configuration version.
//! - `rollback` — restore the previous configuration.
//! - `plan FILE` — translate a sync-device request set (JSON:
//!   a `{"requests": [...]}` object or a bare array) into the
//!   edge plan it implies and print it. `--ifname DEV=VPPNAME`
//!   supplies the dev_id → VPP interface name resolutions the
//!   translation needs (repeatable); `--physical-ifname
//!   DEV=NETDEV` supplies the ED-18a af-packet WAN interfaces'
//!   physical netdev names the HTB rendering targets.
//! - `ui` — serve the local web UI (see
//!   [`reflexion_agent::ui`]); with an HTTPS certificate pair
//!   configured it serves HTTPS on the same port instead.
//! - `version` — component versions (this agent, the device
//!   protocol, VPP/FRR when installed).
//! - `launch -- <agent args>` — the self-upgrade rollback
//!   watcher (OP-09): supervises the installed layout's
//!   `current` binary, committing or rolling back a pending
//!   upgrade by its reconnect health proof. systemd starts
//!   the agent through this; it is a copy upgrades never
//!   replace.
//!
//! `--state-dir DIR` (default: the `REFLEXION_AGENT_STATE`
//! environment variable when set, else `/var/lib/reflexion-agent`)
//! and `--machine-name NAME` (default: hostname) apply to all
//! subcommands. Long option names accept the original's
//! underscore spellings as well as kebab-case.

use reflexion_agent::applier::Applier;
use reflexion_agent::cli::{self, ParsedArgs};
use reflexion_agent::client;
use reflexion_agent::config::{AgentConfig, Identity};
use reflexion_agent::control;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "\
usage: reflexion-agent <command> [options]

commands:
  register    register this device (--token TOKEN)
  run         run the device channel (foreground)
  daemon      alias of run (the original's name for this mode)
  start       resume the management connection (-r: also start the router)
  stop        suspend the management connection (-r: keep the router running)
  reset       clear configuration (-s) or registration too (-p: also pppoe, -q: no prompt)
  show        print information (--agent/--configuration/--networks/--database/--status/--watchdog)
  dump        write a support archive (-f FILE, -p DIR, --full, -c clean log)
  cli         run flexiManage requests offline (-f FILE, -i API, or stdin)
  simulate    register and hold fake devices (-c COUNT, -r reconnect, -d clear registry)
  configure   the original's dynamic command tree (router interfaces / span, via the sync engine)
  status      registration state and applied configuration version
  rollback    restore the previous configuration
  plan        print the edge plan a request-set file implies
  ui          serve the local web UI (--port, default 8080; --https-cert/--https-cert-key for HTTPS)
  version     component versions
  launch      supervise the installed agent (self-upgrade rollback watcher): launch -- <agent args>

global options: --state-dir DIR, --machine-name NAME, --server URL
per-command options are listed in the user guide (section 3)";

/// State-directory resolution order: the `--state-dir` flag, then the
/// `REFLEXION_AGENT_STATE` environment variable (the systemd units
/// export it pointing at their `StateDirectory`), then the built-in
/// default. An empty environment value counts as unset.
fn resolve_state_dir(flag: Option<&str>, env_value: Option<std::ffi::OsString>) -> PathBuf {
    flag.map(PathBuf::from)
        .or_else(|| {
            env_value
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| PathBuf::from("/var/lib/reflexion-agent"))
}

fn build_config(args: &ParsedArgs) -> AgentConfig {
    let state_dir = resolve_state_dir(
        args.value("state-dir"),
        std::env::var_os("REFLEXION_AGENT_STATE"),
    );
    let machine_name = args
        .value("machine-name")
        .map(str::to_string)
        .unwrap_or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .map(|text| text.trim().to_string())
                .unwrap_or_else(|_| "reflexion-agent".to_string())
        });
    AgentConfig {
        server: args
            .value("server")
            .unwrap_or("https://localhost:3443")
            .to_string(),
        machine_name,
        state_dir,
        machine_id_override: None,
    }
}

fn print_result((code, out): (i32, String)) -> ExitCode {
    if code == 0 {
        print!("{out}");
    } else {
        eprint!("{out}");
    }
    if code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = raw.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    match command {
        "--version" | "-V" => {
            println!(
                "reflexion-agent {} (protocol {})",
                env!("CARGO_PKG_VERSION"),
                reflexion_agent::PROTOCOL_VERSION
            );
            return ExitCode::SUCCESS;
        }
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    if command == "launch" {
        // Everything after `--` is the supervised agent's
        // own argument list, verbatim.
        let child_args: Vec<String> = match raw.iter().position(|a| a == "--") {
            Some(idx) => raw[idx + 1..].to_vec(),
            None => raw[1..].to_vec(),
        };
        let state_dir = resolve_state_dir(None, std::env::var_os("REFLEXION_AGENT_STATE"));
        let config = reflexion_agent::upgrade::LaunchConfig::from_env(&state_dir);
        let code = reflexion_agent::upgrade::launch(&config, &child_args);
        return ExitCode::from(u8::try_from(code).unwrap_or(1));
    }
    let spec = cli::spec_for(command);
    let args = match cli::parse(&raw[1..], &spec) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("reflexion-agent {command}: {err}");
            return ExitCode::FAILURE;
        }
    };
    let config = build_config(&args);

    match command {
        "register" => {
            let Some(token) = args.value("token") else {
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
        "run" | "daemon" => run_channel(&config, &args).await,
        "start" => print_result(cli::cmd_start(&config, &args)),
        "stop" => print_result(cli::cmd_stop(&config, &args)),
        "reset" => {
            // The original's confirmation prompt, waived by -q
            // and not used for a soft reset.
            let confirmed = if args.flag("soft") || args.flag("quiet") {
                true
            } else {
                print!(
                    "Device must be deleted in the management frontend before resetting \
                     the agent. Already deleted y/n [n] "
                );
                use std::io::Write;
                let _ = std::io::stdout().flush();
                let mut line = String::new();
                let _ = std::io::stdin().lock().read_line(&mut line);
                matches!(line.trim(), "y" | "Y")
            };
            print_result(cli::cmd_reset(&config, &args, confirmed))
        }
        "show" => print_result(cli::cmd_show(&config, &args)),
        "dump" => print_result(cli::cmd_dump(&config, &args)),
        "cli" => print_result(cli::cmd_cli(&config, &args)),
        "configure" => print_result(cli::cmd_configure(&config, &args)),
        "simulate" => {
            if args.flag("delete") {
                return match reflexion_agent::simulate::clear_registry(&config.state_dir) {
                    Ok(count) => {
                        println!(
                            "simulation registry cleared ({count} device(s) removed); \
                             the devices themselves remain in the backend"
                        );
                        ExitCode::SUCCESS
                    }
                    Err(err) => {
                        eprintln!("simulate failed: {err}");
                        ExitCode::FAILURE
                    }
                };
            }
            let count: usize = match args.value("count") {
                Some(text) => match text.parse() {
                    Ok(count) => count,
                    Err(_) => {
                        eprintln!("--count expects a number, got {text}");
                        return ExitCode::FAILURE;
                    }
                },
                None => 1,
            };
            let code = reflexion_agent::simulate::run_simulation(
                &config,
                args.value("token"),
                count,
                args.flag("reconnect"),
            )
            .await;
            if code == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "ui" => {
            let port: u16 = match args.value("port") {
                Some(text) => match text.parse() {
                    Ok(port) => port,
                    Err(_) => {
                        eprintln!("--port expects a port number, got {text}");
                        return ExitCode::FAILURE;
                    }
                },
                None => reflexion_agent::ui::DEFAULT_PORT,
            };
            let requested_bind = match args.value("bind") {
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
            let (https_cert, https_cert_key) = reflexion_agent::ui::load_tls_paths(
                args.value("https-cert"),
                args.value("https-cert-key"),
            );
            let tls =
                match reflexion_agent::ui::UiTlsSettings::resolve(&https_cert, &https_cert_key) {
                    Ok(tls) => tls,
                    Err(err) => {
                        eprintln!("ui failed: {err}");
                        return ExitCode::FAILURE;
                    }
                };
            match reflexion_agent::ui::serve(config, settings, tls).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("ui failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "status" => {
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
        "rollback" => {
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
        "plan" => {
            let Some(file) = args.positional.first() else {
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
            let requests = match cli::load_requests(&text) {
                Ok(requests) => requests,
                Err(err) => {
                    eprintln!("{file}: {err}");
                    return ExitCode::FAILURE;
                }
            };
            let names = match cli::ifname_map(&args) {
                Ok(names) => names,
                Err(err) => {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
            };
            let physical_names = match cli::physical_ifname_map(&args) {
                Ok(names) => names,
                Err(err) => {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
            };
            let (plane, dataplane) = match cli::plane_dataplane(&args) {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
            };
            match reflexion_agent::edge::translate_with_physical_names(
                &requests,
                &names,
                &physical_names,
                plane,
                dataplane,
            ) {
                Ok(plan) => {
                    print!("{}", cli::plan_text(&plan));
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("cannot translate request set: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "version" => {
            print!("{}", cli::version_text(&config.machine_name));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("unknown command {command:?}\n\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

/// The `run` / `daemon` channel loop: reconnect with
/// exponential backoff, honoring the local stop flag (see
/// [`control`]) — while the flag is set the loop idles
/// disconnected; if the identity disappears under it (a full
/// reset), the daemon exits so a fresh registration starts
/// clean.
async fn run_channel(config: &AgentConfig, args: &ParsedArgs) -> ExitCode {
    // AG-07: the daemon configuration files (-c/-d) are
    // read now. A file that asks for something this agent
    // does not have fails the start, naming every such
    // setting; settings that merely restate this agent's
    // fixed behaviour are noted, not fatal.
    let daemon_conf = match reflexion_agent::daemonconf::load(
        args.value("agent-conf").map(std::path::Path::new),
        args.value("debug-conf").map(std::path::Path::new),
    ) {
        Ok(conf) => conf,
        Err(err) => {
            eprintln!("reflexion-agent: {err}");
            return ExitCode::FAILURE;
        }
    };
    for note in &daemon_conf.notes {
        eprintln!("note: daemon configuration: {note}");
    }
    let mut config = config.clone();
    if args.value("server").is_none() {
        if let Some(server) = &daemon_conf.server {
            config.server = server.clone();
        }
    }
    if let Some(machine_id) = &daemon_conf.machine_id {
        config.machine_id_override = Some(machine_id.clone());
    }
    let config = &config;
    // Standalone mode (the debug configuration) never
    // connects to the management server, so it does not
    // need a registration; every other daemon mode does.
    let identity = if daemon_conf.standalone {
        Identity::load(&config.state_dir).ok().flatten()
    } else {
        load_identity(config)
    };
    if identity.is_none() && !daemon_conf.standalone {
        return ExitCode::FAILURE;
    }
    let (plane, dataplane) = match cli::plane_dataplane(args) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let real_target = match cli::target_is_real(args) {
        Ok(real) => real,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let engine = match cli::build_engine(config, plane, dataplane, real_target) {
        Ok(engine) => std::sync::Arc::new(engine),
        Err(err) => {
            eprintln!("cannot open state dir: {err}");
            return ExitCode::FAILURE;
        }
    };
    // F68/F74: one runtime re-convergence at startup.
    // The punt's link fds died with the previous agent
    // process (no bpffs pin), so a cradle edge that
    // restarts the agent alone would run without the
    // multicast/ND/local punt until the next apply;
    // reconverage_runtime re-attaches it (and folds
    // fresh runtime local addresses) under the target
    // lock. Failure is journaled and the daemon
    // continues: the next sync/runtime tick retries,
    // and refusing to start would take management down
    // with the datapath punt.
    if real_target {
        if let Err(err) = engine.reconverage_runtime() {
            eprintln!(
                "reflexion-agent: startup runtime re-convergence failed: {err} \
                 (continuing; the next sync retries)"
            );
        }
    }
    // AG-10: the connection-recovery watchdog's
    // configuration-change record. Every successful sync
    // through the daemon's engine that changes the
    // applied set stamps the watchdog's persisted record;
    // the watchdog itself is fed by the channel (see
    // client::feed_connection_outcome) and rolls back
    // through this same engine. With the watchdog
    // disabled the hook is not installed and no record is
    // kept.
    if daemon_conf.connection_watchdog.enabled {
        let state_dir = config.state_dir.clone();
        let watchdog_settings = daemon_conf.connection_watchdog.clone();
        engine.set_config_applied_hook(std::sync::Arc::new(move || {
            let mut watchdog = reflexion_agent::recovery::RecoveryWatchdog::load(
                &state_dir,
                watchdog_settings.clone(),
            );
            watchdog.note_config_changed(std::time::SystemTime::now());
            if let Err(err) = watchdog.save(&state_dir) {
                eprintln!("connection watchdog: {err}");
            }
        }));
    }
    // ML-07: with the real target on a VPP dataplane, the
    // multilink quality monitor probes the applied links
    // and feeds the plug-in's quality values, on its own
    // thread with its own binary-API connection (the socket
    // is the same default cli::build_engine's target config
    // uses). The kernel/cradle steering loops run their
    // own monitor instances; the file target and
    // `simulate` never start any of them.
    // F65: the carrier resolution records (interface
    // map and AF-XDP list) are shared by the multilink
    // carrier feed and the default-route observer; a
    // malformed value already refused engine
    // construction, so an error here only empties the
    // records, loudly.
    let carrier_config = match reflexion_agent::carrier::CarrierFeedConfig::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("carrier resolution records unavailable: {err}");
            reflexion_agent::carrier::CarrierFeedConfig {
                af_xdp_interfaces: Vec::new(),
                interface_map: Vec::new(),
                sys_root: std::path::PathBuf::from("/sys"),
            }
        }
    };
    let _quality_monitor = if real_target && dataplane.uses_vpp() {
        // Carrier-down failover: only the AF-XDP plane
        // feeds host carrier to the plugin (DPDK's
        // hardware flag already is the carrier; see
        // carrier.rs for the parity audit). A malformed
        // list already refused engine construction, so
        // an error here only disables the feeder, loudly.
        let carrier = if dataplane == reflexion_agent::edge::DataPlane::VppAfXdp {
            Some(carrier_config.clone())
        } else {
            None
        };
        Some(reflexion_agent::monitor::spawn_quality_monitor(
            config.state_dir.clone(),
            reflexion_agent::realtarget::TargetConfig::default().vpp_api_socket,
            carrier,
        ))
    } else {
        None
    };
    // ED-07: on the kernel data plane, the resident
    // multilink steering loop: it probes the applied
    // links through the same ML-07 quality monitor,
    // re-evaluates the route-level selections with the
    // shared ml-core eligibility, and reconciles the
    // agent's `ip rule` / table band (with the fail-safe
    // retraction the kernelml module documents). It
    // runs only with the real target — the file target
    // has no routes to steer.
    let _kernel_steering = if real_target && dataplane == reflexion_agent::edge::DataPlane::Kernel {
        Some(reflexion_agent::kernelml::spawn_kernel_steering(
            config.state_dir.clone(),
        ))
    } else {
        None
    };
    // ED-08: on the cradle data plane, the resident
    // multilink steering loop: same quality monitor and
    // ml-core eligibility as the kernel form, but the
    // selections are applied as zebra-rs static routes
    // merged into the sync engine's document (re-applied
    // only when a selection changes). Real target only,
    // like the kernel loop.
    let _cradle_steering = if real_target && dataplane == reflexion_agent::edge::DataPlane::Cradle {
        Some(reflexion_agent::cradleml::spawn_cradle_steering(
            config.state_dir.clone(),
            reflexion_agent::realtarget::TargetConfig::default().vtyctl,
            std::env::var("REFLEXION_MANAGEMENT_INTERFACE")
                .ok()
                .filter(|value| !value.is_empty()),
        ))
    } else {
        None
    };
    // ED-13: on the same daemon path, the VPP watchdog
    // watches the API socket and re-applies the saved
    // plan as a full sync through the shared engine when
    // VPP restarts (design section 2; the original's
    // watchdog + _restore_vpp equivalent). Process
    // supervision stays systemd's job — the watchdog
    // never starts or stops VPP. The file target has no
    // dataplane to restore and kernel/cradle planes have
    // no VPP, so it spawns under the same gate as the
    // quality monitor.
    let _vpp_watchdog = if real_target && dataplane.uses_vpp() {
        Some(reflexion_agent::watchdog::spawn_vpp_watchdog(
            engine.clone(),
            config.state_dir.clone(),
            reflexion_agent::realtarget::TargetConfig::default().vpp_api_socket,
        ))
    } else {
        None
    };
    // F72: the zebra-rs counterpart — a zebra-rs
    // restart evaporates the applied document, the
    // forwarding VRF, bridges and tcx attachments,
    // and nothing re-applied them until an unrelated
    // sync landed (tranche 30). The watchdog probes
    // the running config and restores the saved plan
    // as a full sync through the shared engine. It
    // gates on the control plane, not the data plane:
    // the document exists on kernel and VPP planes
    // too, not only cradle. Process supervision stays
    // systemd's; no restart chain is adopted.
    let _zebra_watchdog = if reflexion_agent::zebrawatchdog::should_spawn(real_target, plane) {
        Some(reflexion_agent::zebrawatchdog::spawn_zebra_watchdog(
            engine.clone(),
            config.state_dir.clone(),
            reflexion_agent::realtarget::TargetConfig::default().vtyctl,
        ))
    } else {
        None
    };
    // ED-15 / F60: the link-monitor thread probes the
    // applied configuration's monitored WAN links,
    // publishes their state, and folds monitor/carrier/
    // learned-gateway observations into the default-route
    // runtime overlay, asking the sync engine to
    // re-converge on change — it never writes a route
    // itself. It runs with the real target on every data
    // plane; the file target and `simulate` never start
    // it (their state describes no real links).
    let _link_monitor = if real_target {
        Some(reflexion_agent::linkmonitor::spawn_link_monitor(
            engine.clone(),
            config.state_dir.clone(),
            carrier_config,
        ))
    } else {
        None
    };
    // ED-17: the healing engine evaluates the applied
    // healing policies over the published quality and
    // link-monitor signals and actuates tunnel
    // restarts through the shared sync engine. It is
    // a consumer/trigger, never a second writer, and
    // it actuates — so, like the steering loop, it
    // runs only with the real target; the file target
    // and `simulate` never start it.
    let _healing = if real_target {
        Some(reflexion_agent::healing::spawn_healing(
            engine.clone(),
            config.state_dir.clone(),
        ))
    } else {
        None
    };
    // AG-07: the injection inbox watcher — `cli
    // inject_requests` drops request sets into the state
    // dir and this thread processes them through the same
    // job path as backend jobs (see the inject module).
    let _injection_watcher = reflexion_agent::inject::spawn_watcher(
        engine.clone(),
        config.state_dir.clone(),
        daemon_conf.ignored_requests.clone(),
    );
    if daemon_conf.standalone {
        // The debug configuration's standalone mode: the
        // original skips connect_to_management entirely.
        // Injections are still processed (the watcher
        // above); the daemon idles until stopped — and
        // here `stop` ends it, there being no connection
        // to idle.
        eprintln!(
            "standalone mode (debug configuration): not connecting to the backend; \
             processing injections until stopped"
        );
        loop {
            if control::connection_stopped(&config.state_dir) {
                eprintln!("stopped locally; exiting standalone daemon");
                return ExitCode::SUCCESS;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    // Past the standalone branch an identity is required
    // (checked above).
    let Some(mut identity) = identity else {
        return ExitCode::FAILURE;
    };
    // OP-09: an accepted scheduled upgrade survives a daemon
    // restart in upgrade.json; resume its executor.
    reflexion_agent::upgrade::resume_pending(&config.state_dir, &config.machine_name);
    let broker = args.value("broker");
    let stop_flag = config.state_dir.join(control::CONNECTION_STOPPED_FILE);
    let channel_settings = reflexion_agent::client::ChannelSettings {
        chunk_delay: daemon_conf.chunk_delay.unwrap_or_default(),
        ignored_requests: daemon_conf.ignored_requests.clone(),
        recovery: Some(daemon_conf.connection_watchdog.clone()),
    };
    let mut backoff = Duration::from_secs(1);
    loop {
        if control::connection_stopped(&config.state_dir) {
            eprintln!(
                "connection stopped locally (reflexion-agent stop); \
                 idling until `reflexion-agent start`"
            );
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                match Identity::load(&config.state_dir) {
                    Ok(Some(current)) => {
                        // Adopt a re-registration that happened
                        // while idling.
                        if current != identity {
                            identity = current;
                        }
                    }
                    Ok(None) => {
                        eprintln!("identity removed (device was reset); exiting");
                        return ExitCode::SUCCESS;
                    }
                    Err(_) => {}
                }
                if !control::connection_stopped(&config.state_dir) {
                    break;
                }
            }
            backoff = Duration::from_secs(1);
            continue;
        }
        // Adopt the identity on disk before every attempt:
        // a token rotation (F10) persists the new identity
        // and drops the channel, and a re-registration may
        // have replaced it while disconnected. Without this
        // the daemon would reconnect with the superseded
        // token forever.
        match Identity::load(&config.state_dir) {
            Ok(Some(current)) => {
                if current != identity {
                    identity = current;
                    backoff = Duration::from_secs(1);
                }
            }
            Ok(None) => {
                eprintln!("identity removed (device was reset); exiting");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("cannot read identity: {err}");
            }
        }
        match client::run_with_settings(
            config,
            &identity,
            &engine,
            broker,
            Some(&stop_flag),
            &channel_settings,
        )
        .await
        {
            Ok(()) => {}
            Err(err) => {
                if err.to_string() == client::STOPPED_BY_CONTROL {
                    continue;
                }
                if err.to_string() == client::TOKEN_ROTATED {
                    // Reconnect at once with the new
                    // identity (reloaded at the loop top);
                    // that reconnect confirms the rotation
                    // to the backend.
                    backoff = Duration::from_secs(1);
                    continue;
                }
                eprintln!("channel error: {err}");
            }
        }
        eprintln!("reconnecting in {}s", backoff.as_secs());
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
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

#[cfg(test)]
mod tests {
    use super::resolve_state_dir;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn flag_wins_over_env_and_default() {
        let dir = resolve_state_dir(Some("/flag/dir"), Some(OsString::from("/env/dir")));
        assert_eq!(dir, PathBuf::from("/flag/dir"));
    }

    #[test]
    fn env_is_the_default_when_no_flag() {
        let dir = resolve_state_dir(None, Some(OsString::from("/env/dir")));
        assert_eq!(dir, PathBuf::from("/env/dir"));
    }

    #[test]
    fn empty_env_counts_as_unset() {
        let dir = resolve_state_dir(None, Some(OsString::new()));
        assert_eq!(dir, PathBuf::from("/var/lib/reflexion-agent"));
    }

    #[test]
    fn built_in_default_is_the_last_resort() {
        let dir = resolve_state_dir(None, None);
        assert_eq!(dir, PathBuf::from("/var/lib/reflexion-agent"));
    }
}
