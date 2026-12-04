// SPDX-License-Identifier: AGPL-3.0-or-later
//! Live harness for the D5 multilink target: drives a
//! real `SyncEngine` + `MultilinkTarget` (or the target
//! directly, for the CLI scenario) against a running
//! VPP, through the agent code path — never hand-typed
//! dataplane commands. Environment setup that is not
//! the code path under test (creating the loopback
//! interfaces the plan names) is done with `vppctl`
//! up front.
//!
//! Usage:
//!   multilink_live --state-dir DIR --transport api
//!       --api-sock PATH
//!   multilink_live --state-dir DIR --transport cli
//!       --cli-sock PATH --vppctl PATH
//!
//! The `api` scenario syncs a request set (a labelled
//! LAN interface, a labelled tunnel, and a
//! prefix-classified multilink policy), checks the
//! persisted registry, restarts the engine over the
//! same state directory (the sync must come back
//! `noop` and the policy ID must be unchanged), reads
//! the statistics back through the mapping, then
//! retracts the policy and finally everything.
//!
//! The `cli` scenario drives the target with a
//! hand-built plan whose policy has no classification
//! ACL (the CLI transport cannot create ACLs in this
//! VPP build), and likewise reads statistics back and
//! retracts everything.

use reflexion_agent::applier::Applier;
use reflexion_agent::edge::EdgePlan;
use reflexion_agent::fwabf::{ApiTransport, CliTransport, FwabfTransport};
use reflexion_agent::multilink::{IfKind, MultilinkState, MultilinkTarget};
use reflexion_agent::sync::{PlanTarget, SyncEngine, SyncMode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn check(cond: bool, what: &str) {
    if cond {
        println!("  ok: {what}");
    } else {
        println!("  FAIL: {what}");
        std::process::exit(1);
    }
}

/// The representative request set: a LAN interface
/// labelled `gold`, tunnel 5 labelled `hq`, and a
/// prefix-classified policy steering 8.8.8.8/32 over
/// [gold, hq].
fn request_set(with_policy: bool) -> Vec<Value> {
    let mut set = vec![
        json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "LAN",
            "dhcp": "no", "addr": "192.168.0.1/24", "addr6": "",
            "gateway": "192.168.0.254",
            "multilink": {"labels": ["gold"]}
        }}),
        json!({"entity": "agent", "message": "add-tunnel", "params": {
            "tunnel-id": 5, "encryption-mode": "none",
            "src": "203.0.113.2", "dst": "198.51.100.2",
            "loopback-iface": {"addr": "10.100.0.2/31", "mac": "02:00:27:fd:00:02",
                "mtu": 1500, "routing": "ospf",
                "multilink": {"labels": ["hq"]}}
        }}),
    ];
    if with_policy {
        set.push(json!({"entity": "agent", "message": "add-multilink-policy", "params": {
            "id": "mlp1",
            "rules": [{
                "id": "mlr1", "priority": 10,
                "classification": {"prefix": {"ip": "8.8.8.8/32", "ports": "", "protocols": []}},
                "apply-on-wan-rx": false, "override-default-route": false,
                "action": {"links": [{"pathlabels": ["gold", "hq"], "order": "priority"}],
                    "fallback": "by-destination", "order": "priority"}
            }]
        }}));
    }
    set
}

fn make_engine(state_dir: &PathBuf, transport: Box<dyn FwabfTransport>) -> SyncEngine {
    let applier = Applier::new(state_dir).expect("applier");
    let state = applier
        .applied_state()
        .expect("applied state readable")
        .map(|state| state.multilink)
        .unwrap_or_default();
    let mut target = MultilinkTarget::new(transport, state_dir, state).expect("target");
    target.register_interface("pci:0000:00:08.0", "loop1", Some(IfKind::Lan));
    SyncEngine::with_target(applier, Box::new(target))
}

fn persisted_multilink(state_dir: &PathBuf) -> MultilinkState {
    let applier = Applier::new(state_dir).expect("applier");
    applier
        .applied_state()
        .expect("applied state readable")
        .map(|state| state.multilink)
        .unwrap_or_default()
}

fn setup_loopbacks(cli_sock: &str, vppctl: &str) {
    for cmd in [
        "create loopback interface",
        "create loopback interface",
        "set interface state loop0 up",
        "set interface state loop1 up",
    ] {
        let _ = Command::new(vppctl)
            .arg("-s")
            .arg(cli_sock)
            .arg(cmd)
            .output();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let state_dir = PathBuf::from(arg(&args, "--state-dir").expect("--state-dir is required"));
    let transport_kind = arg(&args, "--transport").unwrap_or_else(|| "api".into());
    let cli_sock = arg(&args, "--cli-sock").unwrap_or_else(|| "/run/vpp/cli.sock".into());
    let vppctl = arg(&args, "--vppctl").unwrap_or_else(|| "vppctl".into());
    setup_loopbacks(&cli_sock, &vppctl);

    match transport_kind.as_str() {
        "api" => {
            let api_sock = arg(&args, "--api-sock").unwrap_or_else(|| "/run/vpp/api.sock".into());
            run_api_scenario(&state_dir, &api_sock);
        }
        "cli" => {
            let transport = CliTransport::new(cli_sock).with_vppctl(vppctl);
            run_cli_scenario(&state_dir, Box::new(transport));
        }
        other => {
            eprintln!("unknown --transport {other}");
            std::process::exit(2);
        }
    }
}

fn run_api_scenario(state_dir: &PathBuf, api_sock: &str) {
    println!("== api scenario (SyncEngine + MultilinkTarget + ApiTransport) ==");
    let engine = make_engine(state_dir, Box::new(ApiTransport::new(api_sock)));
    let report = engine.sync(&request_set(true), false).expect("sync 1");
    check(report.mode == SyncMode::Full, "first sync is full");
    let state = persisted_multilink(state_dir);
    let gold = state.registry.id_of("gold");
    let hq = state.registry.id_of("hq");
    println!(
        "  registry: gold={gold:?} hq={hq:?} policies={:?}",
        state.policies.keys().collect::<Vec<_>>()
    );
    check(
        gold.is_some() && hq.is_some() && gold != hq,
        "labels allocated",
    );
    let policy = state.policies.get("mlr1").expect("policy mlr1 recorded");
    check(policy.policy_id == 1, "policy id is 1");
    check(policy.acl_index.is_some(), "policy has an ACL index");
    check(
        policy.attached == vec!["loop0".to_string(), "loop1".to_string()],
        "policy attached to loop0 (tunnel) and loop1 (LAN)",
    );
    check(state.links.len() == 2, "two links recorded");

    // Restart over the same state directory: the same
    // set must be a noop, proving the persisted
    // registry/state drives convergence.
    let engine = make_engine(state_dir, Box::new(ApiTransport::new(api_sock)));
    let report = engine.sync(&request_set(true), false).expect("sync 2");
    check(report.mode == SyncMode::Noop, "restart sync is noop");
    let state = persisted_multilink(state_dir);
    check(
        state.policies["mlr1"].policy_id == 1,
        "policy id stable across restart",
    );

    let stats = engine.router_stats(false).expect("router stats");
    let stats_json = serde_json::to_value(&stats).unwrap();
    println!("  stats: {stats_json}");
    check(stats.rules.contains_key("mlr1"), "stats carry rule mlr1");
    check(
        stats.rules["mlr1"].matched == 0 && stats.rules["mlr1"].applied == 0,
        "rule counters are zero (no traffic in the sandbox)",
    );
    check(
        stats.labels.contains_key("gold") && stats.labels.contains_key("hq"),
        "stats carry labels gold and hq",
    );

    // Retract the policy only: links stay, stats lose
    // the rule.
    let report = engine.sync(&request_set(false), false).expect("sync 3");
    check(
        report.mode == SyncMode::Smart,
        "policy retraction is a smart sync",
    );
    let stats = engine.router_stats(false).expect("router stats 2");
    check(
        stats.rules.is_empty(),
        "rule gone from stats after retraction",
    );
    check(
        stats.labels.contains_key("gold"),
        "labels remain while links remain",
    );
    let state = persisted_multilink(state_dir);
    check(state.policies.is_empty(), "policy record retracted");
    check(
        state.registry.id_of("hq").is_some(),
        "hq still allocated (tunnel link holds it)",
    );

    // Retract everything.
    engine.sync(&[], false).expect("sync 4");
    let state = persisted_multilink(state_dir);
    check(
        state.links.is_empty() && state.registry.id_of("gold").is_none(),
        "all links retracted and labels released",
    );
    println!("API SCENARIO PASS");
}

fn run_cli_scenario(state_dir: &PathBuf, transport: Box<dyn FwabfTransport>) {
    println!("== cli scenario (MultilinkTarget + CliTransport) ==");
    let mut target =
        MultilinkTarget::new(transport, state_dir, MultilinkState::default()).expect("target");
    target.register_interface("pci:0000:00:08.0", "loop1", Some(IfKind::Lan));
    // A hand-built plan: a labelled link and a policy
    // with NO classification ACL lines (the CLI
    // transport cannot create ACLs in this build).
    let plan = EdgePlan {
        vpp_cli: vec!["lcp create loop1 host-if lan0".to_string()],
        vpp_api: vec![
            "multilink link add pci:0000:00:08.0 labels gold via 192.168.0.254 if loop1"
                .to_string(),
            "multilink policy rule r1 priority 10 acl ml-r1 fallback by-destination \
             order priority attach lan-rx override-default-route false class default \
             groups priority:gold,hq"
                .to_string(),
        ],
        ..Default::default()
    };
    target.apply_full(&plan).expect("apply plan");
    let state = target.state();
    check(
        state.policies["r1"].acl_index.is_none(),
        "policy has no ACL",
    );
    check(
        state.policies["r1"].attached == vec!["loop1".to_string()],
        "policy attached to loop1",
    );
    let stats = target.collect_stats(false).expect("stats");
    let stats_json = serde_json::to_value(&stats).unwrap();
    println!("  stats: {stats_json}");
    check(stats.rules.contains_key("r1"), "stats carry rule r1");
    check(
        stats.labels.contains_key("gold") && !stats.labels.contains_key("hq"),
        "only gold (which has a link) is in the label stats",
    );
    target
        .apply_full(&EdgePlan::default())
        .expect("retract all");
    let state = target.state();
    check(
        state.policies.is_empty() && state.links.is_empty(),
        "everything retracted",
    );
    println!("CLI SCENARIO PASS");
}
