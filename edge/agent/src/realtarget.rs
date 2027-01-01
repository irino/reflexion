// SPDX-License-Identifier: AGPL-3.0-or-later
//! The generic real [`PlanTarget`] (ED-01): executes an
//! [`EdgePlan`]'s sections against the live edge, section by
//! section, instead of only persisting the plan text like
//! [`FileTarget`].
//!
//! Section executors, in full-apply order:
//!
//! - `host_commands` first on kernel/cradle planes (the
//!   interfaces the rest of the plan talks about are created
//!   by them), one argv per line, shell-less;
//! - `host_files` next (ED-10): whole files the plan
//!   carries — the IKEv2 remote-certificate files and the
//!   strongSwan (swanctl) configuration for kernel-family
//!   IKEv2 — converged to the resulting plan before the
//!   sections that reference them run (the VPP IKEv2
//!   profile's auth call names the certificate path;
//!   charon reads the swanctl file). Convergence is
//!   record-based (`host-files.json` in the state
//!   directory): changed files are staged-written with
//!   their permission bits, files the plan dropped are
//!   removed. When the swanctl file's content moves, the
//!   removed connections are terminated first
//!   (best-effort) and the new set is loaded with
//!   `swanctl --load-all`; swanctl has no unload command,
//!   so a removed connection's *definition* stays in
//!   charon until it restarts — its file and SAs do not;
//! - `vpp_cli` through `vppctl`, one invocation per line
//!   (`vppctl` exits 0 for rejected commands, so the output
//!   is scanned for the CLI's error markers). One family
//!   is deferred until after the `vpp_api` section: the
//!   IKEv2 anti-replay-window lines (`ikev2 profile set
//!   … anti-replay-window …`), which name a profile the
//!   binary API creates in the same plan — the window has
//!   no binary-API setter upstream, so the converter
//!   carries it as a CLI line tied to the profile's
//!   lifecycle (a profile the plan deletes, or one that
//!   has left the plan, gets no window run — the delete
//!   path never sets a window on a gone profile; ED-03,
//!   design 11.8);
//! - `vpp_api` through the typed [`VppApiOps`] seam — the
//!   ACL family is implemented over the fwabf transport's
//!   binary-API encodings, and the `nat44` / `ikev2` /
//!   `vrrp` families over the generated-client slice in
//!   [`vppgen`] (ED-03). The `lan-nat` lines are paired
//!   into rules at section level and converged against
//!   reflexion's own VPP plugin (`edge/vpp-plugin-lannat`)
//!   through the same slice. The `qos` lines are
//!   collected at section level and converged in the
//!   degraded form design 11.8 prescribes (patch 47):
//!   classification, DSCP marking and inbound policing
//!   are programmed over upstream primitives, and the
//!   outbound HQoS scheduling — the one part with no
//!   upstream counterpart — is dropped with the
//!   counted note the converter puts in the plan.
//!   `multilink ...` lines and `acl ml-*` lines are *not*
//!   dispatched here: the composed [`MultilinkTarget`]
//!   owns them and converges them from the whole plan
//!   (on the kernel data plane the composed kernel
//!   steering component, [`crate::kernelml`], owns them
//!   instead and converges them as `ip rule` / routing
//!   table state — ED-07);
//! - `frr_config` through `vtysh`: staged to a file and
//!   validated with `vtysh -C` before the daemon is
//!   touched, applied as one `-c` sequence, persisted with
//!   `write` only after success. The section diffs
//!   context-aware (a changed block child carries its
//!   headers on both sides) and retraction negates whole
//!   blocks as single vtysh invocations in reverse render
//!   order (see [`negate_frr`], F33);
//! - `system_config` + `routing_yaml` (zebra-rs) assembled
//!   into ONE document, staged with fsync+rename, applied
//!   with `vtyctl apply --filename`, and verified by a
//!   native YAML readback (`vtyctl show "show
//!   running-config yaml"`) of the document's top-level
//!   lines — the apply exit code alone cannot decide the
//!   result (a rejection exits 0 with `error reply: ...`,
//!   and the vtysh readback form is brace syntax, never
//!   YAML; design 12.2, finding F63);
//! - `nm_connections` (AG-11) converged through
//!   `nmcli` after the host commands: only connections
//!   the agent itself created (named `reflexion-…` and
//!   recorded in `nm-connections.json`, mode 0600) are
//!   ever modified or deleted, a same-named operator
//!   connection refuses the apply, the management
//!   interface is refused before anything is
//!   programmed, and with no designated or recorded
//!   connection `nmcli` is never invoked at all;
//! - `host_config` staged-written (fsync+rename) to the
//!   configured sink (default `/etc/dhcp/dhcpd.conf`),
//!   then the host service is reloaded only when its unit
//!   exists;
//! - the [`FileTarget`] store LAST, so `plan-current.txt`
//!   only moves when everything physical succeeded.
//!
//! Deltas converge the stateful sections to the resulting
//! plan (the trait's licence, as the FileTarget and
//! MultilinkTarget already do); only `host_commands` are
//! applied/retracted line by line, through
//! [`invert_host_command`], an atomic nft table
//! replacement (one `nft -f -` transaction), and a tc
//! teardown-and-rebuild (the kernel-family QoS
//! trees, ED-07 / design 12.3).
//!
//! Retraction discipline (F5, Phase 6 tranche 1): a full
//! apply is a replacement — state present only in the
//! displaced plan is retracted, routing first (FRR
//! negations, then VPP API deletes, VPP CLI deletes in
//! reverse construction order, host devices last), so a
//! route never outlives the device its nexthop resolves
//! through and re-resolves via the management default
//! route. Deleting already-absent state and re-creating
//! present state are both success; retraction failures
//! aggregate instead of stopping at the first. Resulting
//! routes are installed last, after a preflight that
//! refuses any dataplane route bound to, or resolving
//! via, the management interface (configured, or
//! detected from the default route and persisted).
//!
//! Idempotence classification (F14, Phase 6 tranche 2):
//! the F5 intent rule (re-creating present state and
//! deleting absent state are success) is classified
//! case-insensitively by `host_command_idempotent`,
//! because iproute2's spelling varies by family and
//! version — tranche 2's second apply failed on
//! `Error: ipv6: address already assigned.` (lowercase,
//! where the F5 marker was capitalised) and retraction
//! failed on `ipv6: address not found.` /
//! `ipv4: Address not found.`, neither of which the F5
//! delete list named. The rebuild-managed families
//! (nft, tc) additionally never rebuild on top of a
//! failed retraction, tc rebuilds before nft, and a
//! failed nft rebuild restores the previous table — a
//! failed apply must not drop the firewall table and
//! leave the recorded previous plan describing state
//! that is no longer there.
//!
//! Plugin discipline (F6, Phase 6 tranche 1): the two
//! reflexion VPP plugins (LAN NAT, multilink) are
//! touched only when the configuration uses them —
//! rules/links/policies in the resulting or retracted
//! plan, recorded multilink state, or the LAN NAT
//! applied-state marker. Before anything is
//! programmed, a preflight probes the server's message
//! table for each needed plugin and fails the apply
//! cleanly, naming the missing `.so`, instead of
//! stopping mid-apply; a plan using neither applies
//! cleanly on a VPP that loads neither.
//!
//! MTU discipline (F47, Phase 6 tranche 17): the saved
//! interface MTU was consumed by nobody, so VPP
//! interfaces and their linux-cp taps kept VPP's 9000
//! default against a saved 1500, the next apply's
//! linux-cp sync reset a manual tap correction back to
//! 9000, and OSPF DBD packets advertising MTU 9000 were
//! rejected by the peer. The converter renders the MTU
//! onto the VPP interface before `lcp create` (and onto
//! the kernel device on kernel-family planes); after
//! the CLI section the target sets the tap side
//! explicitly and reads both sides back, failing by
//! name on a mismatch, before routing starts. Leaving
//! the plan restores a physical interface to the 1500
//! default; the tap dies with its pair.
//!
//! Plane-switch discipline (F29, Phase 6 tranche 8):
//! the Edge Ansible stops the non-selected plane's
//! daemons before the agent's first apply on the new
//! plane (ED-09b), so retraction of the displaced
//! plan must tolerate the old dataplane being gone.
//! A resulting plan that does not use VPP never calls
//! the VPP API or CLI to retract the displaced VPP
//! plan — that state died with the stopped process —
//! and the skip is logged by name; the same holds in
//! reverse for the control plane (FRR lines are not
//! negated into a stopped FRR on a zebra-rs plan, and
//! the zebra-rs document is not applied on an FRR
//! plan; the persisted files are re-retracted when
//! the plane is selected again). On a VPP plan, a
//! retraction that finds VPP unreachable (connection
//! refused / missing socket) is likewise the absent
//! state itself and succeeds as a named skip, while
//! the apply side still fails loudly against the dead
//! dataplane. Retracted objects whose interface is
//! already gone (a VPP variant switch renames every
//! interface) classify as absent, including the
//! LAN-NAT receive route whose `via rx-ip4` delete
//! the pinned VPP parse-errors when the loopback is
//! gone (probe-verified). Leaving the kernel plane
//! retracts the kernel multilink steering (`ip rule`
//! band and tables) even though the steering
//! component is only composed on that plane, and
//! name-book records are validated against the new
//! plane's evidence (host inventory / explicit map on
//! kernel-family planes, the live dump on VPP
//! planes) so a VPP name never resolves as a netdev
//! or the reverse.
//!
//! FRR retraction discipline (F33, Phase 6 tranche 9):
//! retracting the LAN NAT advertisement negated each
//! line in its own vtysh invocation, so block children
//! (`no match ip address ...` under the route-map,
//! `no redistribute static route-map ...` under
//! `router ospf`) validated without their enclosing
//! block, failed as unknown commands, and wedged every
//! subsequent apply; the access-list entry also ran
//! before the route-map match referencing it. The
//! `frr_config` diff now keys entries by their
//! enclosing headers, retraction runs each block as one
//! validated invocation in reverse render order
//! (references before referents, for every sibling
//! form: prefix-list/route-map, address-family/neighbor,
//! router/interface), a route-map block the resulting
//! plan drops is deleted whole instead of leaving an
//! empty permit entry, and an absent-state answer on
//! retraction is a named skip, never a wedge. The
//! advertisement design itself was fixed separately
//! (F33): the static points at a host dummy device
//! with no linux-cp pair instead of `Null0`, so no
//! blackhole syncs into the VPP FIB as a drop over
//! the receive route, and each mapped address
//! carries an address-only NAT44 identity mapping
//! past out2in; a displaced pre-F33 plan's `Null0`
//! line still retracts through the same negation.
//!
//! Af-packet discipline (ED-18a step 2): on the
//! `vpp-dpdk-afpacket-wan` hybrid plane, WAN names
//! resolve `dev_id` -> physical netdev (inventory /
//! explicit map) -> `sw_if_index` (`af_packet_dump`)
//! -> VPP name (`sw_interface_dump`), never by assumed
//! spelling, and every apply pre-flights before
//! anything is programmed: the operator's WAN list
//! (`REFLEXION_AF_PACKET_WAN_INTERFACES`) cross-checked
//! against the plan's typed interfaces, management
//! exclusion, each listed netdev present, admin-up,
//! carrying no global address, with `tc` answering for
//! it, its af-packet interface present in VPP, and
//! qdisc bypass proven disabled from the hardware
//! detail output. Any failure refuses the whole apply
//! naming the offender — silently not scheduling is
//! the one unacceptable outcome on this variant
//! (design section 5). The pure logic lives in
//! [`crate::afpacket`].
//!
//! Retraction discipline (ED-18a step 4): the HTB
//! tree is rebuild-managed — every interface named by
//! the old or the new plan has its root and ingress
//! qdiscs removed, then the resulting tree rebuilt, so
//! a QoS policy removal removes the tree and a plane
//! switch away leaves no orphan tree on a physical
//! netdev. A full apply entering or leaving the
//! variant additionally converges every listed WAN
//! netdev even when neither plan carries tc lines
//! (an orphaned tree from a crashed apply or a policy
//! removed while the agent was down does not survive
//! the next full sync). Removing already-absent state
//! is success, the management interface is never a
//! teardown target, and a rebuild that fails part-way
//! restores the previous tree before the apply fails
//! (the sync engine's rollback then re-converges the
//! previous plan in full).
//!
//! Everything external goes through two seams —
//! [`CommandRunner`] for processes and [`VppApiOps`] for
//! the VPP binary API — so the whole target is testable
//! with fakes and no live system. The target never panics
//! and every executor is idempotent under re-apply: the
//! sync engine re-applies whole plans for rollback and
//! escalation, and surfaces these errors verbatim.
//!
//! Interface names (ED-12) resolve with the precedence:
//! placeholder convention < persisted [`NameBook`] records
//! < a live `sw_interface_dump`. The trait is infallible,
//! so dump errors fall through silently to the records.

use crate::applier::ApplyError;
use crate::edge::{ControlPlane, DataPlane, EdgePlan, HostFile, SWANCTL_CONF_PATH};
use crate::fwabf::{AclRule, ApiTransport, FwabfError, FwabfTransport};
use crate::multilink::MultilinkTarget;
use crate::sync::{diff_plans, FileTarget, PlanTarget};
use crate::vppapi::{BeReader, BeWriter, CallIntent, VppApiClient};
use crate::vppgen::{self, Ikev2Setting};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

// ----------------------------------------------------------------
// The command seam.
// ----------------------------------------------------------------

/// The outcome of one finished process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CmdOutput {
    /// Captured stdout.
    pub stdout: String,
    /// Captured stderr.
    pub stderr: String,
    /// Whether the process exited successfully.
    pub success: bool,
}

impl CmdOutput {
    /// A successful run with the given stdout.
    pub fn ok(stdout: impl Into<String>) -> Self {
        CmdOutput {
            stdout: stdout.into(),
            stderr: String::new(),
            success: true,
        }
    }

    /// A failed run with the given stderr.
    pub fn failed(stderr: impl Into<String>) -> Self {
        CmdOutput {
            stdout: String::new(),
            stderr: stderr.into(),
            success: false,
        }
    }
}

/// Runs external commands (vtysh, vtyctl, vppctl, `ip`,
/// `nft`, systemctl) for the real target. `argv` is
/// shell-less: `argv[0]` is the program, the rest its
/// arguments verbatim.
pub trait CommandRunner: Send {
    /// Runs `argv`, optionally feeding `stdin`, and
    /// returns the captured outcome. An `Err` means the
    /// process could not be started at all.
    fn run(&mut self, argv: &[&str], stdin: Option<&str>) -> Result<CmdOutput, String>;
}

/// The production [`CommandRunner`]: `std::process`.
#[derive(Debug, Default)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&mut self, argv: &[&str], stdin: Option<&str>) -> Result<CmdOutput, String> {
        let (program, args) = argv.split_first().ok_or_else(|| "empty argv".to_string())?;
        let mut command = Command::new(program);
        command.args(args);
        if stdin.is_some() {
            command.stdin(std::process::Stdio::piped());
        }
        let mut child = command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|err| format!("cannot run {program}: {err}"))?;
        if let Some(input) = stdin {
            if let Some(mut pipe) = child.stdin.take() {
                // A process that exits early makes this a
                // broken pipe; the exit status below is the
                // authoritative outcome.
                let _ = pipe.write_all(input.as_bytes());
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|err| format!("cannot collect {program} output: {err}"))?;
        Ok(CmdOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            success: output.status.success(),
        })
    }
}

/// A test [`CommandRunner`]: records every call, fails
/// calls whose joined argv contains a registered substring,
/// and answers canned outputs for registered substrings.
#[derive(Debug, Default)]
pub struct FakeRunner {
    /// Every call, as `(argv, stdin)`.
    pub calls: Vec<(Vec<String>, Option<String>)>,
    fail_on: Vec<String>,
    responses: Vec<(String, CmdOutput)>,
    /// Calls whose joined argv contains the needle fail
    /// with the detail for the first `count` attempts,
    /// then succeed (finding F44: a daemon that comes
    /// back inside the retry budget).
    fail_first: Vec<(String, usize, String)>,
    /// MTUs set through the fake, by device/interface
    /// name (finding F47): the readback shapes answer
    /// from these, as the real tap/VPP would after the
    /// set calls. A test for the mismatch shape
    /// overrides the readback with `respond`.
    tap_mtus: Vec<(String, u64)>,
    vpp_mtus: Vec<(String, u64)>,
    /// Prefixes whose FIB entry stays absent until the
    /// FRR static route is re-asserted (`no ip route
    /// <prefix> ...` seen), then answers present
    /// (finding F56: the restart-proximate apply whose
    /// linux-cp copy only happened once the FRR
    /// configuration was re-asserted).
    fib_missing_until_reassert: Vec<String>,
    /// Prefixes already re-asserted through the fake.
    fib_reasserted: Vec<String>,
    /// Kernel forwarding table 199 state (finding
    /// F62), per family: whether the table exists yet
    /// (a `replace` creates it; it then persists even
    /// empty, probed on iproute2 6.1.0) and its rows
    /// as `(prefix, gateway, dev, metric)`. A read of
    /// a not-yet-created table answers the probed
    /// failure shape (exit 2, lone `[` on stdout,
    /// `FIB table does not exist` on stderr) instead
    /// of an empty dump.
    forwarding_table_exists: [bool; 2],
    /// Netdevs whose XDP program the fake detached
    /// (`ip link set dev <name> <mode> off`, finding
    /// F90): their `ip -details` readback then
    /// answers the no-program shape instead of the
    /// healthy AF-XDP shape below.
    xdp_detached: Vec<String>,
    /// Netdevs whose XDP program is held by a
    /// `bpf_link` (finding F90, tranche 43): `ip link
    /// set dev <name> xdp off` answers the measured
    /// `Error: Can't replace active BPF XDP link.`
    /// and only `bpftool link detach id <n>` (the
    /// `BPF_LINK_DETACH` force-detach) removes it.
    /// `bpftool -j link show` lists one `type:"xdp"`
    /// entry per such netdev (prog 42, ifindex 3, as
    /// the `ip -details` shape below renders), plus
    /// decoys that must never be detached: a tcx
    /// link on the first listed netdev (the cradle
    /// punt shape) and an XDP link on `enp0s17`.
    xdp_via_link: Vec<String>,
    forwarding_table_rows: Vec<(bool, String, Option<String>, String, u32)>,
}

impl FakeRunner {
    /// A runner that succeeds at everything, silently.
    pub fn new() -> Self {
        FakeRunner::default()
    }

    /// A runner failing every call whose joined argv
    /// contains `needle`.
    pub fn failing(needle: &str) -> Self {
        let mut runner = FakeRunner::new();
        runner.fail_on.push(needle.to_string());
        runner
    }

    /// Adds a failure needle (see [`FakeRunner::failing`]).
    pub fn add_failure(&mut self, needle: &str) {
        self.fail_on.push(needle.to_string());
    }

    /// Fails calls whose joined argv contains `needle`
    /// with `detail` for the first `count` attempts,
    /// then lets them succeed (builder form).
    pub fn failing_first(mut self, needle: &str, count: usize, detail: &str) -> Self {
        self.fail_first
            .push((needle.to_string(), count, detail.to_string()));
        self
    }

    /// Answers calls whose joined argv contains `needle`
    /// with `output` (builder form).
    pub fn respond(mut self, needle: &str, output: CmdOutput) -> Self {
        self.responses.push((needle.to_string(), output));
        self
    }

    /// Keeps `prefix`'s FIB entry absent until its FRR
    /// static route is re-asserted (builder form,
    /// finding F56).
    pub fn fib_missing_until_reassert(mut self, prefix: &str) -> Self {
        self.fib_missing_until_reassert.push(prefix.to_string());
        self
    }

    /// Holds `name`'s XDP program through a
    /// `bpf_link` instead of a legacy attachment
    /// (builder form, finding F90 tranche 43; see
    /// [`FakeRunner::xdp_via_link`]).
    pub fn xdp_via_link(mut self, name: &str) -> Self {
        self.xdp_via_link.push(name.to_string());
        self
    }

    /// How many recorded calls contain `needle` in their
    /// joined argv.
    pub fn calls_matching(&self, needle: &str) -> usize {
        self.calls
            .iter()
            .filter(|(argv, _)| argv.join(" ").contains(needle))
            .count()
    }
}

impl CommandRunner for FakeRunner {
    fn run(&mut self, argv: &[&str], _stdin: Option<&str>) -> Result<CmdOutput, String> {
        let owned: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
        let joined = owned.join(" ");
        self.calls.push((owned, _stdin.map(str::to_string)));
        for (needle, remaining, detail) in &mut self.fail_first {
            if *remaining > 0 && joined.contains(needle.as_str()) {
                *remaining -= 1;
                return Ok(CmdOutput::failed(detail.clone()));
            }
        }
        if let Some(needle) = self.fail_on.iter().find(|n| joined.contains(n.as_str())) {
            return Ok(CmdOutput::failed(format!(
                "fake failure injected for `{needle}`"
            )));
        }
        // F56 simulation: a re-assert (`no ip route
        // <prefix> ...`) is the convergence trigger;
        // until it is seen the FIB readback answers the
        // absent shape (the covering default entry).
        for prefix in &self.fib_missing_until_reassert {
            if joined.contains(&format!("no ip route {prefix} "))
                && !self.fib_reasserted.contains(prefix)
            {
                self.fib_reasserted.push(prefix.clone());
            }
        }
        if joined.contains("show ip fib ") || joined.contains("show ip6 fib ") {
            let prefix = joined.rsplit(' ').next().unwrap_or_default();
            if self.fib_missing_until_reassert.iter().any(|p| p == prefix)
                && !self.fib_reasserted.iter().any(|p| p == prefix)
            {
                return Ok(CmdOutput {
                    stdout: "0.0.0.0/0 fib:0 index:0 locks:2\n  \
                        default-route refs:1 entry-flags:drop,\n        \
                        [@0]: dpo-drop ip4\n"
                        .to_string(),
                    stderr: String::new(),
                    success: true,
                });
            }
        }
        if let Some((_, output)) = self
            .responses
            .iter()
            .find(|(needle, _)| joined.contains(needle.as_str()))
        {
            return Ok(output.clone());
        }
        if joined.contains("show ip fib ") || joined.contains("show ip6 fib ") {
            // The deployed shape (F44 readback): the
            // queried prefix's entry with a resolved
            // attached nexthop, as the pinned VPP
            // renders a linux-cp-synced route. A test
            // for the missing-route shape overrides
            // this with `respond`.
            let prefix = joined.rsplit(' ').next().unwrap_or_default();
            return Ok(CmdOutput {
                stdout: format!(
                    "{prefix} fib:0 index:11 locks:2\n  \
                     lcp-rt-dynamic refs:1 src-flags:added,contributing,active,\n    \
                     path-list:[17] locks:2 flags:shared, uPRF-list:11 len:1 itfs:[1, ]\n      \
                     path:[19] pl-index:17 ip4 weight=1 pref=0 attached-nexthop:  \
                     oper-flags:resolved,\n"
                ),
                stderr: String::new(),
                success: true,
            });
        }
        // F62 table-199 simulation: track the kernel
        // forwarding table's existence and rows from
        // the converge argv, and answer its reads from
        // that state (absent until the first replace,
        // per family). A `respond` override above wins,
        // for the other-failure shape.
        {
            let v6 = argv.get(1) == Some(&"-6");
            let body: &[&str] = if v6 { &argv[2..] } else { &argv[1..] };
            match body {
                ["-json", "route", "show", "table", "199"] => {
                    if !self.forwarding_table_exists[v6 as usize] {
                        return Ok(CmdOutput {
                            stdout: "[".to_string(),
                            stderr: format!(
                                "Error: {}: FIB table does not exist.\nDump terminated",
                                if v6 { "ipv6" } else { "ipv4" }
                            ),
                            success: false,
                        });
                    }
                    let rows: Vec<String> = self
                        .forwarding_table_rows
                        .iter()
                        .filter(|(row_v6, ..)| *row_v6 == v6)
                        .map(|(_, prefix, gateway, dev, metric)| {
                            let dst = if prefix == "0.0.0.0/0" || prefix == "::/0" {
                                "default"
                            } else {
                                prefix.as_str()
                            };
                            match gateway {
                                Some(gateway) => format!(
                                    "{{\"dst\":\"{dst}\",\"gateway\":\"{gateway}\",\"dev\":\"{dev}\",\"metric\":{metric},\"flags\":[]}}"
                                ),
                                None => format!(
                                    "{{\"dst\":\"{dst}\",\"dev\":\"{dev}\",\"metric\":{metric},\"flags\":[]}}"
                                ),
                            }
                        })
                        .collect();
                    return Ok(CmdOutput::ok(format!("[{}]", rows.join(","))));
                }
                ["route", verb @ ("replace" | "del"), prefix, rest @ ..]
                    if rest.windows(2).any(|pair| pair == ["table", "199"]) =>
                {
                    let field = |key: &str| {
                        rest.windows(2)
                            .find(|pair| pair[0] == key)
                            .map(|pair| pair[1].to_string())
                    };
                    let row = (
                        v6,
                        prefix.to_string(),
                        field("via"),
                        field("dev").unwrap_or_default(),
                        field("metric").and_then(|m| m.parse().ok()).unwrap_or(0),
                    );
                    if *verb == "replace" {
                        self.forwarding_table_exists[v6 as usize] = true;
                        self.forwarding_table_rows.retain(|seen| seen != &row);
                        self.forwarding_table_rows.push(row);
                    } else {
                        self.forwarding_table_rows.retain(|seen| seen != &row);
                    }
                }
                _ => {}
            }
        }
        // F47 MTU simulation: record the set calls and
        // answer the readbacks from them.
        let toks: Vec<&str> = argv.to_vec();
        match toks.as_slice() {
            ["ip", "link", "set", "dev", name, "mtu", mtu] => {
                if let Ok(mtu) = mtu.parse::<u64>() {
                    self.tap_mtus.retain(|(seen, _)| seen != name);
                    self.tap_mtus.push((name.to_string(), mtu));
                }
            }
            [_, "-s", _, line] => {
                let line_toks: Vec<&str> = line.split_whitespace().collect();
                if let ["set", "interface", "mtu", "packet", mtu, name] = line_toks.as_slice() {
                    if let Ok(mtu) = mtu.parse::<u64>() {
                        self.vpp_mtus.retain(|(seen, _)| seen != name);
                        self.vpp_mtus.push((name.to_string(), mtu));
                    }
                }
            }
            _ => {}
        }
        if let ["ip", "-o", "link", "show", "dev", name] = toks.as_slice() {
            if let Some((_, mtu)) = self.tap_mtus.iter().find(|(seen, _)| seen == name) {
                return Ok(CmdOutput {
                    stdout: format!(
                        "2: {name}: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu {mtu} \
                         qdisc fq_codel state UNKNOWN mode DEFAULT group default qlen 1000\n"
                    ),
                    stderr: String::new(),
                    success: true,
                });
            }
        }
        if joined.ends_with("show interface") && !self.vpp_mtus.is_empty() {
            let mut stdout = String::from(
                "              Name               Idx    State  MTU (L3/IP4/IP6/MPLS)     Counter          Count\n",
            );
            for (index, (name, mtu)) in self.vpp_mtus.iter().enumerate() {
                stdout.push_str(&format!(
                    "{name} {} up {mtu}/0/0/0 rx packets 0\n",
                    index + 1
                ));
            }
            return Ok(CmdOutput {
                stdout,
                stderr: String::new(),
                success: true,
            });
        }
        // F90 tranche-43 simulation: a bpf_link-held
        // XDP program refuses the netlink detach with
        // the kernel extack tranche 43 measured, and
        // only the link force-detach removes it.
        if toks.as_slice() == ["bpftool", "-j", "link", "show"] {
            let mut entries: Vec<String> = self
                .xdp_via_link
                .iter()
                .enumerate()
                .filter(|(_, name)| !self.xdp_detached.iter().any(|seen| seen == *name))
                .map(|(index, name)| {
                    format!(
                        "{{\"id\":{},\"type\":\"xdp\",\"prog_id\":42,\
                         \"devname\":\"{name}\",\"ifindex\":{}}}",
                        100 + index,
                        3 + index
                    )
                })
                .collect();
            if let Some(first) = self.xdp_via_link.first() {
                entries.push(format!(
                    "{{\"id\":900,\"type\":\"tcx\",\"prog_id\":43,\
                     \"devname\":\"{first}\",\"ifindex\":3,\
                     \"attach_type\":\"tcx_ingress\"}}"
                ));
            }
            entries.push(
                "{\"id\":901,\"type\":\"xdp\",\"prog_id\":44,\
                 \"devname\":\"enp0s17\",\"ifindex\":2}"
                    .to_string(),
            );
            return Ok(CmdOutput::ok(format!("[{}]", entries.join(","))));
        }
        if let ["bpftool", "link", "detach", "id", id] = toks.as_slice() {
            if let Ok(id) = id.parse::<usize>() {
                if (100..100 + self.xdp_via_link.len()).contains(&id) {
                    let name = self.xdp_via_link[id - 100].clone();
                    if !self.xdp_detached.contains(&name) {
                        self.xdp_detached.push(name);
                    }
                }
            }
            return Ok(CmdOutput::default_ok());
        }
        if let ["ip", "link", "set", "dev", name, mode, "off"] = toks.as_slice() {
            if matches!(*mode, "xdp" | "xdpgeneric" | "xdpoffload") {
                if self.xdp_via_link.iter().any(|seen| seen == name)
                    && !self.xdp_detached.iter().any(|seen| seen == name)
                {
                    return Ok(CmdOutput::failed(
                        "Error: Can't replace active BPF XDP link.".to_string(),
                    ));
                }
                if !self.xdp_detached.iter().any(|seen| seen == name) {
                    self.xdp_detached.push(name.to_string());
                }
            }
        }
        if let ["ip", "-details", "link", "show", "dev", name] = toks.as_slice() {
            // Link-held netdevs get distinct ifindexes
            // (3, 4, ... in registration order), as
            // real netdevs do; the bpftool listing
            // above renders the same numbers.
            let ifindex = self
                .xdp_via_link
                .iter()
                .position(|seen| seen == name)
                .map_or(3, |index| 3 + index);
            if self.xdp_detached.iter().any(|seen| seen == name) {
                return Ok(CmdOutput {
                    stdout: format!(
                        "{ifindex}: {name}: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 \
                         qdisc noqueue state UP mode DEFAULT group default qlen 1000\n    \
                         link/ether 4a:18:96:eb:83:b2 brd ff:ff:ff:ff:ff:ff\n"
                    ),
                    stderr: String::new(),
                    success: true,
                });
            }
            // The healthy AF_XDP host (finding F23): the
            // netdev VPP attached to carries its driver
            // XDP program, as `bpftool net list` showed
            // on the lab veths before the tranche-4
            // recreate. A test for the stale shape (no
            // program on the current netdev instance)
            // overrides this with `respond`.
            return Ok(CmdOutput {
                stdout: format!(
                    "{ifindex}: {name}: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 xdp \
                     qdisc noqueue state UP mode DEFAULT group default qlen 1000\n    \
                     link/ether 4a:18:96:eb:83:b2 brd ff:ff:ff:ff:ff:ff\n    \
                     prog/xdp id 42 tag 06f82af79d0adbd4 jited\n"
                ),
                stderr: String::new(),
                success: true,
            });
        }
        if joined.contains("show crypto engines") {
            // The deployed shape (F42): the synchronous
            // engines from vpp-crypto-engines register
            // alongside the async sw_scheduler. A test
            // for the missing-package shape overrides
            // this with `respond`.
            return Ok(CmdOutput {
                stdout: "Name                Prio    Description\n\
                         sw_scheduler        100     SW Scheduler Async Engine\n\
                         openssl             50      OpenSSL\n\
                         native              100     Native ISA Optimized Crypto\n"
                    .to_string(),
                stderr: String::new(),
                success: true,
            });
        }
        Ok(CmdOutput::default_ok())
    }
}

impl CmdOutput {
    fn default_ok() -> Self {
        CmdOutput {
            stdout: String::new(),
            stderr: String::new(),
            success: true,
        }
    }
}

// ----------------------------------------------------------------
// The VPP binary-API seam.
// ----------------------------------------------------------------

/// A parsed `nat44 interface feature <if> <direction>` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nat44Feature {
    /// The VPP interface name.
    pub interface: String,
    /// `in` or `out`.
    pub direction: String,
}

/// A parsed `nat44 static-mapping ...` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nat44Mapping {
    /// IP protocol number, when the line carries one.
    pub proto: Option<u8>,
    /// The external address (`ip` or `ip:port`).
    pub external: String,
    /// The local address (`ip` or `ip:port`).
    pub local: String,
}

/// A parsed `nat44 identity-mapping ...` line, in one
/// of its two shapes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nat44Identity {
    /// `nat44 identity-mapping <if> <proto> <port>`:
    /// the tunnel-endpoint NAT44 bypass (F24), keyed
    /// by the WAN interface's own address.
    Interface {
        /// The VPP interface name (the NAT WAN).
        interface: String,
        /// IP protocol number (17 for the VXLAN UDP
        /// port).
        proto: u8,
        /// The local port (0 for port-less protocols).
        port: u16,
    },
    /// `nat44 identity-mapping address <addr>`: the
    /// LAN NAT mapped-address bypass (F33), keyed by
    /// the mapped address itself, all protocols and
    /// ports, on no particular interface.
    Address {
        /// The mapped IPv4 address.
        address: String,
    },
}

/// A parsed `ikev2 ...` line.
#[derive(Clone, PartialEq, Eq)]
pub enum Ikev2Op {
    /// `ikev2 profile add <name>`.
    AddProfile(String),
    /// `ikev2 profile del <name>`.
    DelProfile(String),
    /// `ikev2 profile set <name> <rest...>`.
    SetProfile(String, Vec<String>),
    /// `ikev2 initiate <name>`.
    Initiate(String),
    /// `ikev2 set local-key <local-device-id>`: load
    /// the device's own key file into VPP
    /// (`ikev2_set_local_key`, ED-02a.1/P6-13b). The
    /// plan names the device, never key material;
    /// the executor derives the file path under the
    /// IKEv2 certificate directory.
    SetLocalKey(String),
}

impl Ikev2Op {
    /// The profile the operation names.
    pub fn profile(&self) -> &str {
        match self {
            Ikev2Op::AddProfile(name)
            | Ikev2Op::DelProfile(name)
            | Ikev2Op::SetProfile(name, _)
            | Ikev2Op::Initiate(name) => name,
            // Not a profile: the empty name keeps it
            // out of the profile convergence set.
            Ikev2Op::SetLocalKey(_) => "",
        }
    }
}

/// Debug redacts the setting tokens: a set line can
/// carry the PSK (`auth shared-key ...`), and a Debug
/// rendering must never be the leak (F39).
impl std::fmt::Debug for Ikev2Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ikev2Op::AddProfile(name) => write!(f, "AddProfile({name:?})"),
            Ikev2Op::DelProfile(name) => write!(f, "DelProfile({name:?})"),
            Ikev2Op::SetProfile(name, rest) => write!(
                f,
                "SetProfile({name:?}, {:?})",
                vppgen::redact_secrets(&rest.join(" "))
            ),
            Ikev2Op::Initiate(name) => write!(f, "Initiate({name:?})"),
            Ikev2Op::SetLocalKey(id) => write!(f, "SetLocalKey({id:?})"),
        }
    }
}

/// A parsed `vrrp vr add ...` line (fixed-position grammar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VrrpVr {
    /// The VPP interface name.
    pub interface: String,
    /// The virtual router id.
    pub vr_id: String,
    /// The priority token.
    pub priority: String,
    /// The advertisement interval token.
    pub interval: String,
    /// The virtual IP.
    pub virtual_ip: String,
    /// The preempt flag token.
    pub preempt: String,
    /// The accept-mode flag token.
    pub accept: String,
}

/// One LAN NAT rule, paired at section level from the
/// translator's `lan-nat` lines: a `src` line (with the
/// LAN interface it applies on) and the optional `dst`
/// line that follows it (the same policy rule's
/// destination half). The pairing is the translator's
/// rule structure: in the original, one rule's in-ACL
/// matches source AND destination together, so the two
/// lines are one rule, not two independent ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanNatRule {
    /// The VPP name of the LAN interface (from the
    /// `src` line).
    pub interface: String,
    /// The source match prefix (`src` line).
    pub src_match: String,
    /// The source action prefix (`src` line).
    pub src_action: String,
    /// The destination match prefix (`dst` line), when
    /// the rule has a destination half.
    pub dst_match: Option<String>,
    /// The destination action prefix (`dst` line).
    pub dst_action: Option<String>,
}

/// The typed VPP binary-API operations the real target
/// dispatches plan `vpp_api` lines to.
pub trait VppApiOps: Send {
    /// Creates the ACL under `tag`, or replaces the one
    /// this target created under it earlier; returns the
    /// ACL index.
    fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String>;
    /// Applies the ACL named `tag` as input ACL on
    /// `interface`.
    fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String>;
    /// Detaches the input ACL from `interface` (F5
    /// retraction; already-detached is success).
    fn acl_detach(&mut self, _interface: &str, _tag: &str) -> Result<(), String> {
        Ok(())
    }
    /// Deletes the ACL created under `tag` (already
    /// absent is success).
    fn acl_delete(&mut self, _tag: &str) -> Result<(), String> {
        Ok(())
    }
    /// Enables a NAT44 interface feature.
    fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String>;
    /// Programs a NAT44 static mapping.
    fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String>;
    /// Removes a NAT44 interface feature (already absent
    /// is success).
    fn nat44_interface_feature_delete(&mut self, _feature: &Nat44Feature) -> Result<(), String> {
        Ok(())
    }
    /// Removes a NAT44 static mapping (already absent is
    /// success).
    fn nat44_static_mapping_delete(&mut self, _mapping: &Nat44Mapping) -> Result<(), String> {
        Ok(())
    }
    /// Enables the NAT44 output registration on the
    /// egress interface (F86/F87: postrouting in2out
    /// plus the out2in arc; re-apply and recovery from
    /// the displaced feature-only state converge).
    fn nat44_output_interface(&mut self, _interface: &str) -> Result<(), String> {
        Ok(())
    }
    /// Removes the NAT44 output registration (already
    /// absent is success; a displaced feature-out
    /// registration on the same interface is cleared
    /// too, so retraction converges to no NAT44 outside
    /// registration).
    fn nat44_output_interface_delete(&mut self, _interface: &str) -> Result<(), String> {
        Ok(())
    }
    /// Adds the interface's own address to the NAT44
    /// pool (general outbound NAT, F4).
    fn nat44_interface_address(&mut self, _interface: &str) -> Result<(), String> {
        Ok(())
    }
    /// Removes the interface's address from the NAT44
    /// pool (already absent is success).
    fn nat44_interface_address_delete(&mut self, _interface: &str) -> Result<(), String> {
        Ok(())
    }
    /// Programs a NAT44 identity mapping (the
    /// tunnel-endpoint bypass, F24).
    fn nat44_identity_mapping(&mut self, _identity: &Nat44Identity) -> Result<(), String> {
        Ok(())
    }
    /// Removes a NAT44 identity mapping (already
    /// absent is success).
    fn nat44_identity_mapping_delete(&mut self, _identity: &Nat44Identity) -> Result<(), String> {
        Ok(())
    }
    /// Applies one IKEv2 profile operation.
    fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String>;
    /// The names of the IKEv2 profiles currently in
    /// the dataplane (`ikev2_profile_dump`, names only
    /// -- the dump rows also carry auth data, which is
    /// never read, F39/F42). The convergence in
    /// `exec_vpp_api` deletes agent-owned profiles the
    /// resulting plan no longer names, so a profile
    /// whose retraction was missed (tranche 12: the
    /// profile and its SAs survived the tunnel's
    /// deletion apply) heals on the next apply instead
    /// of outliving its tunnel. The default reports
    /// none (test ops that do not model profiles); the
    /// production ops dump the dataplane.
    fn ikev2_profile_names(&mut self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    /// Programs one VRRP virtual router.
    fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String>;
    /// Stops and deletes one VRRP virtual router (already
    /// absent is success).
    fn vrrp_vr_delete(&mut self, _vr: &VrrpVr) -> Result<(), String> {
        Ok(())
    }
    /// Converges the reflexion-lannat plugin to the
    /// plan's LAN NAT rules (an empty rule set converges
    /// it to empty). `loopback` is the name of the LAN
    /// NAT loopback the plan's `vpp_cli` section creates;
    /// it is required when `rules` is non-empty.
    fn lan_nat_converge(
        &mut self,
        rules: &[LanNatRule],
        loopback: Option<&str>,
    ) -> Result<(), String>;
    /// Whether the reflexion-lannat plugin
    /// (`reflexion_lannat_plugin.so`) is loaded in the
    /// dataplane (F6 preflight). The default assumes
    /// presence (test ops); the production ops decide
    /// from the server's message table without sending
    /// the plugin a message.
    fn lan_nat_plugin_present(&mut self) -> Result<bool, String> {
        Ok(true)
    }
    /// Whether the reflexion-dscp-mark node (in the
    /// same `reflexion_lannat_plugin.so`, F41) is
    /// loaded in the dataplane. The default assumes
    /// presence (test ops); the production ops decide
    /// from the server's message table. An older
    /// plugin build without the mark messages answers
    /// false, so the preflight can name the update
    /// instead of failing mid-apply.
    fn dscp_mark_plugin_present(&mut self) -> Result<bool, String> {
        Ok(true)
    }
    /// Whether the reflexion-local-control node (in
    /// the same `reflexion_lannat_plugin.so`, F46) is
    /// loaded in the dataplane. The default assumes
    /// presence (test ops); the production ops decide
    /// from the server's message table. An older
    /// plugin build without the local-control messages
    /// answers false, so the preflight can name the
    /// update instead of failing mid-apply.
    fn local_control_plugin_present(&mut self) -> Result<bool, String> {
        Ok(true)
    }
    /// Converges the reflexion-local-control feature
    /// to exactly the named interfaces (F46): a NAT
    /// WAN in the list diverts local-destined packets
    /// in protocols NAT44 cannot translate (OSPF) to
    /// ip4-lookup before nat-pre-out2in; an interface
    /// the plan no longer names is disabled. The
    /// default is a no-op (test ops that do not model
    /// the plugin); the production ops converge from
    /// the plugin's own dump and read the result back.
    fn local_control_converge(&mut self, _interfaces: &[String]) -> Result<(), String> {
        Ok(())
    }
    /// Converges the dataplane's QoS state to the
    /// plan's (traffic map, per-interface policies) in
    /// the degraded form of design 11.8: DSCP marking
    /// (egress map + mark) and inbound policing are
    /// programmed for each policy interface, and state
    /// recorded for interfaces the plan no longer names
    /// is torn down (an empty policy set converges
    /// everything away — the delete path).
    fn qos_converge(
        &mut self,
        traffic_map: &[(String, String, String)],
        policies: &[QosPolicyIface],
    ) -> Result<(), String>;
    /// Converges the dataplane's application
    /// identification (ED-11, design 12.6) to the
    /// plan's `appid` section: marker and threshold
    /// policers, classify tables and sessions, and
    /// the policer-classify attach per interface. An
    /// empty section converges everything away.
    /// `policies` supplies the per-interface
    /// thresholds for the police scopes (the same
    /// records `qos_converge` consumes).
    fn appid_converge(
        &mut self,
        apps: &[AppIdApp],
        attaches: &[String],
        policies: &[QosPolicyIface],
    ) -> Result<(), String>;
    /// Converges the WAN default-route candidate paths
    /// (F60) in the VPP FIB under the agent's own FIB
    /// source, replacing each family's set in one call
    /// and reading the winner back. An empty path set
    /// deletes both families' sets. The default is a
    /// no-op (test ops that do not model the FIB); the
    /// production ops program the pinned VPP.
    fn default_route_converge(
        &mut self,
        _paths: &[crate::defaultroute::VppPath],
    ) -> Result<(), String> {
        Ok(())
    }
    /// The dataplane's interfaces as
    /// `(sw_if_index, name)` pairs.
    fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String>;
    /// The dataplane's af-packet host interfaces
    /// (ED-18a step 2): `host_if_name -> sw_if_index`
    /// rows from the `af_packet_dump` binary API, the
    /// authority mapping a kernel WAN netdev to its VPP
    /// interface. The default refuses — a target that
    /// cannot dump must fail the hybrid plane's
    /// pre-flight by name, never silently skip it; the
    /// production ops and the test fake override it.
    fn af_packet_dump(&mut self) -> Result<Vec<vppgen::AfPacketInterface>, String> {
        Err("af_packet_dump is not implemented by this VPP API ops".to_string())
    }
}

/// One QoS policy's inbound-policer parameters, from
/// the plan's `inbound-policer` line: the importance
/// thresholds (percent of the interface RX bandwidth)
/// and the bandwidth itself, in kbps (the converter
/// derives it from the management config's
/// `bandwidthMbps`, with the original's 100 Mbps
/// default — see [`crate::edge`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QosInbound {
    /// The `high` threshold percent (carried for the
    /// record; the original's policers key off `low`
    /// and `medium` — `high` traffic is never dropped).
    pub high: u64,
    /// The `medium` threshold percent (the
    /// classification policer's EIR).
    pub medium: u64,
    /// The `low` threshold percent (the classification
    /// policer's CIR).
    pub low: u64,
    /// The interface RX bandwidth in kbps.
    pub rx_kbps: u64,
}

/// One QoS policy's application to one interface,
/// grouped at section level from the plan's `qos
/// policy` lines (the degraded form of design 11.8):
/// the DSCP marking (the egress map built from the
/// plan's traffic map and the queues' `dscp-rewrite`
/// values) and the inbound policing are programmed;
/// the queues' scheduling parameters
/// (`limit-percent` / `weight`) have no upstream
/// counterpart and are not carried here — the
/// converter counts them in the plan's notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QosPolicyIface {
    /// The policy name.
    pub policy: String,
    /// The VPP interface name.
    pub interface: String,
    /// The inbound policer parameters, when the policy
    /// carries an inbound section.
    pub inbound: Option<QosInbound>,
    /// The queues' DSCP rewrites as `(queue, DSCP
    /// tag)` pairs, in plan order.
    pub queue_dscp: Vec<(String, String)>,
    /// Whether the plan's `appid` section attaches
    /// classification on this interface (ED-11): the
    /// per-(service class, importance) threshold
    /// policers then supersede the shared
    /// classification policer, which is not created.
    /// Set by the section grouping in `exec_vpp_api`,
    /// never by a plan line.
    pub classification_attached: bool,
}

/// The production [`VppApiOps`]: the ACL family over the
/// fwabf transport's binary-API encodings (the
/// `acl_add_replace` encoding generalised from
/// `fwabf.rs`), and the `nat44` / `ikev2` / `vrrp`
/// families over the generated-client slice in
/// [`vppgen`] (ED-03).
pub struct ProdVppApiOps {
    transport: ApiTransport,
    client: VppApiClient,
    tags: HashMap<String, u32>,
    ikev2_cert_dir: PathBuf,
    qos_applied: HashMap<String, QosApplied>,
    qos_next_map_id: u32,
    appid_applied: Option<AppIdApplied>,
}

/// The applied application-identification state
/// (ED-11), recorded for convergence in the same
/// in-memory discipline as the QoS records: an agent
/// restart re-derives it from the next apply (the
/// policer creation replaces same-named leftovers to
/// learn their indexes; tables of a previous process
/// stay behind unattached once the feature is
/// re-pointed — memory only).
#[derive(Clone)]
struct AppIdApplied {
    /// The desired state as applied.
    desired: AppIdDesired,
    /// The classify table indexes, parallel to
    /// `desired.tables`.
    table_indexes: Vec<u32>,
    /// The attached interfaces, with the chain-head
    /// table index each was attached with.
    attached: HashMap<String, u32>,
}

/// One interface's applied QoS state, recorded for
/// convergence (the discipline of the ACL `tags` map
/// above: in-memory, so an agent restart re-derives it
/// from the next apply, tolerating already-existing
/// objects). The egress map id is allocated per
/// interface and kept across re-applies.
#[derive(Clone)]
struct QosApplied {
    /// The egress map id this interface's marking
    /// references.
    map_id: u32,
    /// The interface policer's name.
    interface_policer: String,
    /// The classification policer's name.
    classification_policer: String,
    /// The policy record as applied; the policers are
    /// replaced when the inbound parameters move.
    policy: QosPolicyIface,
}

/// The policer names for one interface (deterministic,
/// so convergence finds its own objects again): the
/// interface name with non-alphanumerics folded to
/// `_`, under the `reflexion-qos-` prefix (the
/// classification policer takes the original's `clfr-`
/// infix).
fn qos_policer_names(interface: &str) -> (String, String) {
    let folded: String = interface
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    (
        format!("reflexion-qos-{folded}"),
        format!("reflexion-qos-clfr-{folded}"),
    )
}

impl ProdVppApiOps {
    /// Ops speaking to the API socket at `socket_path`
    /// (connected lazily by the transports).
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        let socket: PathBuf = socket_path.into();
        ProdVppApiOps {
            transport: ApiTransport::new(socket.clone()),
            client: VppApiClient::new(socket, "reflexion-agent"),
            tags: HashMap::new(),
            ikev2_cert_dir: PathBuf::from(crate::edge::IKEV2_CERT_DIR),
            qos_applied: HashMap::new(),
            qos_next_map_id: 1,
            appid_applied: None,
        }
    }

    /// The directory holding the IKEv2 certificate files
    /// (the original's `IKEV2_FOLDER` rule:
    /// `remote_certificate_<device-id>.pem`). The files
    /// themselves are provisioned by the real target's
    /// host-file executor from the plan, before this
    /// section runs (ED-10); the auth call only names
    /// the path, exactly as the original's does.
    pub fn with_ikev2_cert_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.ikev2_cert_dir = dir.into();
        self
    }

    /// Resolves an interface name to its `sw_if_index`
    /// through the live dump (the same lookup
    /// `acl_apply` performs inline).
    fn if_index(&mut self, interface: &str) -> Result<u32, String> {
        self.if_index_opt(interface)?
            .ok_or_else(|| format!("interface {interface} not in the dataplane"))
    }

    /// Like [`if_index`](Self::if_index), but an
    /// interface absent from a successful dump is
    /// `Ok(None)` and only a failed dump is `Err`
    /// (finding F90): teardown paths that delete
    /// objects an interface may still reference
    /// (policer input, classify attach) must tell
    /// "the interface is gone, its references died
    /// with it" from "the dump failed, the
    /// references may still be live" -- deleting a
    /// referenced policer/table on a dump failure
    /// is how a withdrawal leaves the datapath
    /// pointing at freed policer state.
    fn if_index_opt(&mut self, interface: &str) -> Result<Option<u32>, String> {
        Ok(self
            .transport
            .interfaces()
            .map_err(String::from)?
            .into_iter()
            .find(|(_, name)| name == interface)
            .map(|(index, _)| index))
    }

    /// One binary-API call whose standard reply retval
    /// is checked under `intent`: a retval the central
    /// classification ([`crate::vppapi::idempotent_retval`],
    /// F17) lists for this call and intent means the
    /// desired state already holds (convergent
    /// re-apply) and is success; anything else is the
    /// named error.
    fn call_checked(&mut self, name: &str, intent: CallIntent, body: &[u8]) -> Result<(), String> {
        let reply = self
            .client
            .call(name, body)
            .map_err(|err| err.to_string())?;
        match crate::vppapi::check_retval(name, &reply, 6) {
            Ok(()) => Ok(()),
            Err(err)
                if err
                    .retval_code()
                    .is_some_and(|code| crate::vppapi::idempotent_retval(name, intent, code)) =>
            {
                Ok(())
            }
            Err(err) => Err(err.to_string()),
        }
    }

    /// One binary-API call returning its raw retval:
    /// the caller decides which retvals are success
    /// (the F87 output-registration add, whose -81 is
    /// ambiguous and readback-gated). Transport and
    /// protocol failures are the named error.
    fn call_retval(&mut self, name: &str, body: &[u8]) -> Result<i32, String> {
        let reply = self
            .client
            .call(name, body)
            .map_err(|err| err.to_string())?;
        match crate::vppapi::check_retval(name, &reply, 6) {
            Ok(()) => Ok(0),
            Err(err) if err.retval_code().is_some() => Ok(err.retval_code().unwrap()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Executes one parsed `ikev2 profile set` setting.
    /// Three settings are fork-only on the wire
    /// (`ikev2_profile_replay_check_update`,
    /// `ikev2_set_ike_lifetime`, `ikev2_set_pfs` do not
    /// exist in the pinned upstream `ikev2.api.json`);
    /// they are accepted with a loud journal note rather
    /// than failing every IKEv2 tunnel over them. What
    /// upstream does instead differs per setting and was
    /// verified against the pinned VPP source (ED-03
    /// investigation, design §11.8): anti-replay is
    /// always on for IKE child SAs (the window size is
    /// CLI-only upstream, so the converter carries it as
    /// a deferred `vpp_cli` line — patch 48), the
    /// IKE SA lifetime does not exist upstream at all
    /// (rekey timing is the peer's), and PFS cannot be
    /// initiated from the profile's ESP transforms but
    /// is honoured when the peer initiates it.
    fn ikev2_setting(&mut self, name: &str, setting: &Ikev2Setting) -> Result<(), String> {
        match setting {
            Ikev2Setting::TunnelInterface(interface) => {
                let sw_if_index = self.if_index(interface)?;
                let body = vppgen::ikev2_set_tunnel_interface_body(name, sw_if_index);
                self.call_checked("ikev2_set_tunnel_interface", CallIntent::Set, &body)
            }
            Ikev2Setting::Gateway { interface, address } => {
                // The plan's gateway binding (the
                // interface + local address the tunnel's
                // IKE endpoint sits on) is the upstream
                // responder record; the fork's separate
                // set-gateway message (next-hop binding
                // for peer tunnels) has no upstream form.
                let sw_if_index = self.if_index(interface)?;
                let (addr, _) = vppgen::address_bytes(address)?;
                let body = vppgen::ikev2_set_responder_body(name, sw_if_index, &addr);
                self.call_checked("ikev2_set_responder", CallIntent::Set, &body)
            }
            Ikev2Setting::AuthSharedKey(psk) => {
                let body = vppgen::ikev2_profile_set_auth_body(
                    name,
                    vppgen::IKEV2_AUTH_SHARED_KEY,
                    psk.as_bytes(),
                );
                self.call_checked("ikev2_profile_set_auth", CallIntent::Set, &body)
            }
            Ikev2Setting::AuthCertificate(remote_id) => {
                // The original's auth data is the remote
                // certificate's file path (its
                // remote_certificate_filename_get rule);
                // the file itself is provisioned from
                // the plan's host files before this
                // section runs (ED-10).
                let path = self
                    .ikev2_cert_dir
                    .join(format!("remote_certificate_{remote_id}.pem"));
                let body = vppgen::ikev2_profile_set_auth_body(
                    name,
                    vppgen::IKEV2_AUTH_RSA_SIG,
                    path.to_string_lossy().as_bytes(),
                );
                self.call_checked("ikev2_profile_set_auth", CallIntent::Set, &body)
            }
            Ikev2Setting::ReplayCheck(enabled) => {
                eprintln!(
                    "reflexion-agent: ikev2 profile {name}: replay-check {} noted: \
                     upstream IKE child SAs always run anti-replay; the window \
                     size has no binary-API counterpart (fork-only \
                     ikev2_profile_replay_check_update), so the converter \
                     carries it as a vpp_cli line (anti-replay-window 512, the \
                     power of two nearest the original's 448) which runs after \
                     the profile's binary-API creation (ED-03 finding, \
                     design 11.8)",
                    if *enabled { "on" } else { "off" }
                );
                Ok(())
            }
            Ikev2Setting::Id {
                local,
                id_type,
                value,
            } => {
                let (id_type, data) = vppgen::ikev2_id_data_typed(id_type.as_deref(), value)?;
                let body = vppgen::ikev2_profile_set_id_body(name, *local, id_type, &data);
                self.call_checked("ikev2_profile_set_id", CallIntent::Set, &body)
            }
            Ikev2Setting::TrafficSelector {
                local,
                proto,
                addrs,
                ports,
            } => {
                let addr_refs = addrs
                    .as_ref()
                    .map(|(start, end)| (start.as_str(), end.as_str()));
                let body =
                    vppgen::ikev2_profile_set_ts_body(name, *local, *proto, addr_refs, *ports)?;
                self.call_checked("ikev2_profile_set_ts", CallIntent::Set, &body)
            }
            Ikev2Setting::IkeProposal {
                crypto,
                key_size,
                integ,
                dh,
            } => {
                let (alg, bits, integ, dh) = vppgen::ikev2_validate_proposal(
                    true,
                    crypto,
                    *key_size,
                    integ.as_deref(),
                    dh.as_deref(),
                )?;
                let body = vppgen::ikev2_set_ike_transforms_body(name, alg, bits, integ, dh);
                self.call_checked("ikev2_set_ike_transforms", CallIntent::Set, &body)
            }
            Ikev2Setting::EspProposal {
                crypto,
                key_size,
                integ,
            } => {
                let (alg, bits, integ, _) = vppgen::ikev2_validate_proposal(
                    false,
                    crypto,
                    *key_size,
                    integ.as_deref(),
                    None,
                )?;
                let body = vppgen::ikev2_set_esp_transforms_body(name, alg, bits, integ);
                self.call_checked("ikev2_set_esp_transforms", CallIntent::Set, &body)
            }
            Ikev2Setting::Lifetime { ike, child, pfs } => {
                if let Some(seconds) = ike {
                    eprintln!(
                        "reflexion-agent: ikev2 profile {name}: IKE SA lifetime \
                         {seconds}s has no upstream counterpart at all \
                         (fork-only ikev2_set_ike_lifetime); the IKE SA's rekey \
                         timing is left to the peer (ED-03 finding, design 11.8)"
                    );
                }
                if let Some(enabled) = pfs {
                    eprintln!(
                        "reflexion-agent: ikev2 profile {name}: pfs {} has no \
                         upstream binary-API counterpart (fork-only \
                         ikev2_set_pfs) and cannot be initiated from the \
                         profile's ESP transforms; peer-initiated PFS is still \
                         honoured (ED-03 finding, design 11.8)",
                        if *enabled { "on" } else { "off" }
                    );
                }
                match child {
                    Some(seconds) => {
                        let body = vppgen::ikev2_set_sa_lifetime_body(name, *seconds);
                        self.call_checked("ikev2_set_sa_lifetime", CallIntent::Set, &body)
                    }
                    None => Ok(()),
                }
            }
        }
    }

    /// One binary-API call whose reply carries a u32
    /// payload after the standard retval (a created
    /// object's index: `policer_add_del`'s
    /// `policer_index`, `classify_add_del_table`'s
    /// `new_table_index`). Returns the raw retval and
    /// the payload; the caller decides which retvals
    /// are success.
    fn call_for_index(&mut self, name: &str, body: &[u8]) -> Result<(i32, u32), String> {
        let reply = self
            .client
            .call(name, body)
            .map_err(|err| err.to_string())?;
        let retval = match crate::vppapi::check_retval(name, &reply, 6) {
            Ok(()) => 0,
            Err(err) if err.retval_code().is_some() => err.retval_code().unwrap(),
            Err(err) => return Err(err.to_string()),
        };
        let index = reply
            .get(10..14)
            .map(|bytes| u32::from_be_bytes(bytes.try_into().unwrap()))
            .ok_or_else(|| format!("{name}: reply too short to carry an index"))?;
        Ok((retval, index))
    }

    /// Whether every recorded classify table index
    /// still exists in VPP, from `classify_table_ids`
    /// (the F19-audit existence probe; the reply is
    /// `{retval, count, ids[count]}` after the
    /// standard header).
    fn classify_tables_present(&mut self, recorded: &[u32]) -> Result<bool, String> {
        let reply = self
            .client
            .call("classify_table_ids", &[])
            .map_err(|err| err.to_string())?;
        crate::vppapi::check_retval("classify_table_ids", &reply, 6)
            .map_err(|err| err.to_string())?;
        let mut reader = BeReader::new(&reply);
        let _id = reader.u16().map_err(|err| err.to_string())?;
        let _context = reader.u32().map_err(|err| err.to_string())?;
        let _retval = reader.i32().map_err(|err| err.to_string())?;
        let count = reader.u32().map_err(|err| err.to_string())?;
        let mut present: Vec<u32> = Vec::new();
        for _ in 0..count {
            present.push(reader.u32().map_err(|err| err.to_string())?);
        }
        Ok(recorded.iter().all(|index| present.contains(index)))
    }

    /// The policer-classify table currently bound to
    /// `interface`, read back through `cli_inband`
    /// (`show classify policer type ip4`), or `None`
    /// when no table is bound (F36). The binary-API
    /// readbacks do not cover this binding:
    /// `classify_table_by_interface` reports the ip/l2
    /// classify namespace and `policer_classify_dump`
    /// is broken on the pinned build (unbounded
    /// garbage details), both probe-measured.
    fn classify_binding(&mut self, interface: &str) -> Result<Option<u32>, String> {
        let body = vppgen::cli_inband_body("show classify policer type ip4");
        let reply = self
            .client
            .call("cli_inband", &body)
            .map_err(|err| err.to_string())?;
        crate::vppapi::check_retval("cli_inband", &reply, 6).map_err(|err| err.to_string())?;
        let len = reply
            .get(10..14)
            .map(|bytes| u32::from_be_bytes(bytes.try_into().unwrap()) as usize)
            .ok_or("cli_inband: reply too short to carry the CLI text")?;
        let text = reply
            .get(14..14 + len)
            .ok_or("cli_inband: reply text truncated")?;
        Ok(parse_classify_binding(
            &String::from_utf8_lossy(text),
            interface,
        ))
    }

    /// The reflexion-dscp-mark node's current rules,
    /// `sw_if_index -> rules` in list order, from the
    /// plugin's own dump (F41) — the ground truth, so
    /// an agent restart loses nothing. A failure
    /// names the plugin update that fixes it: an
    /// older `reflexion_lannat_plugin.so` has no mark
    /// messages.
    /// The interfaces with reflexion-local-control
    /// enabled, from the plugin's own dump (F46),
    /// sorted. A failure names the plugin update that
    /// fixes it: an older `reflexion_lannat_plugin.so`
    /// has no local-control messages.
    fn local_control_dump(&mut self) -> Result<Vec<u32>, String> {
        let rows = self
            .client
            .dump(
                "reflexion_local_control_dump",
                "reflexion_local_control_details",
                &[],
            )
            .map_err(|err| {
                format!(
                    "reflexion_local_control_dump failed ({err}); is the updated \
                     reflexion-lannat VPP plugin (reflexion_lannat_plugin.so, \
                     with the reflexion-local-control node, F46) deployed?"
                )
            })?;
        let mut indexes: Vec<u32> = Vec::new();
        for row in &rows {
            indexes.push(vppgen::local_control_details_parse(row)?);
        }
        indexes.sort_unstable();
        indexes.dedup();
        Ok(indexes)
    }

    fn dscp_mark_dump(&mut self) -> Result<BTreeMap<u32, Vec<vppgen::DscpMarkRule>>, String> {
        let rows = self
            .client
            .dump(
                "reflexion_dscp_mark_dump",
                "reflexion_dscp_mark_details",
                &[],
            )
            .map_err(|err| {
                format!(
                    "reflexion_dscp_mark_dump failed ({err}); is the updated \
                     reflexion-lannat VPP plugin (reflexion_lannat_plugin.so, \
                     with the reflexion-dscp-mark node, F41) deployed?"
                )
            })?;
        let mut map: BTreeMap<u32, Vec<vppgen::DscpMarkRule>> = BTreeMap::new();
        for row in &rows {
            let (index, rule) = vppgen::dscp_mark_details_parse(row)?;
            map.entry(index).or_default().push(rule);
        }
        Ok(map)
    }

    /// The desired mark rules keyed by `sw_if_index`
    /// (interface names resolved), empty lists
    /// dropped — the shape the dump readback compares
    /// against.
    fn dscp_mark_desired_by_index(
        &mut self,
        desired: &[(String, Vec<vppgen::DscpMarkRule>)],
    ) -> Result<BTreeMap<u32, Vec<vppgen::DscpMarkRule>>, String> {
        let mut map: BTreeMap<u32, Vec<vppgen::DscpMarkRule>> = BTreeMap::new();
        for (interface, rules) in desired {
            if !rules.is_empty() {
                map.insert(self.if_index(interface)?, rules.clone());
            }
        }
        Ok(map)
    }

    /// Whether the mark node's programmed rules are
    /// exactly the desired ones (F41): the unchanged-
    /// desired early return in `appid_converge` must
    /// not trust the in-memory record alone, for the
    /// same restart reason as the classify tables.
    fn dscp_mark_matches(
        &mut self,
        desired: &[(String, Vec<vppgen::DscpMarkRule>)],
    ) -> Result<bool, String> {
        Ok(self.dscp_mark_dump()? == self.dscp_mark_desired_by_index(desired)?)
    }

    /// Converges the mark node's rules to the desired
    /// set (F41): interfaces the desired set no
    /// longer names are cleared (a previous agent
    /// process's rules included — the dump is the
    /// ground truth), each desired interface's list
    /// is set wholesale, and the result is read back
    /// and compared, so a set that did not take is a
    /// named apply failure, never a successful apply
    /// with marking missing or stale.
    fn dscp_mark_converge(
        &mut self,
        desired: &[(String, Vec<vppgen::DscpMarkRule>)],
    ) -> Result<(), String> {
        let want = self.dscp_mark_desired_by_index(desired)?;
        let current = self.dscp_mark_dump()?;
        for index in current.keys() {
            if !want.contains_key(index) {
                let body = vppgen::dscp_mark_set_body(false, *index, &[]);
                self.call_checked("reflexion_dscp_mark_set", CallIntent::Delete, &body)?;
            }
        }
        for (index, rules) in &want {
            let body = vppgen::dscp_mark_set_body(true, *index, rules);
            self.call_checked("reflexion_dscp_mark_set", CallIntent::Set, &body)?;
        }
        let readback = self.dscp_mark_dump()?;
        if readback != want {
            return Err(format!(
                "appid: reflexion-dscp-mark rules did not take: read back \
                 {readback:?}, desired {want:?} (F41)"
            ));
        }
        Ok(())
    }

    /// Creates one application-identification policer
    /// and learns its index from the reply. A
    /// same-named policer left by an earlier agent
    /// process is deleted and recreated (its index is
    /// otherwise unlearnable — the API has no
    /// name-to-index query in this client slice).
    fn appid_create_policer(
        &mut self,
        name: &str,
        config: &vppgen::PolicerConfig,
    ) -> Result<u32, String> {
        let body = vppgen::policer_add_del_body(true, name, config);
        let (retval, index) = self.call_for_index("policer_add_del", &body)?;
        match retval {
            0 => Ok(index),
            code if crate::vppapi::idempotent_retval("policer_add_del", CallIntent::Add, code) => {
                self.qos_delete_policer(name)?;
                let (retval, index) = self.call_for_index("policer_add_del", &body)?;
                if retval == 0 {
                    Ok(index)
                } else {
                    Err(format!(
                        "policer_add_del: VPP error {retval} recreating policer {name}"
                    ))
                }
            }
            other => Err(format!(
                "policer_add_del: VPP error {other} creating policer {name}"
            )),
        }
    }

    /// Deletes one policer by name, tolerating its
    /// absence (convergent teardown).
    fn qos_delete_policer(&mut self, name: &str) -> Result<(), String> {
        let body = vppgen::policer_add_del_body(false, name, &vppgen::PolicerConfig::default());
        self.call_checked("policer_add_del", CallIntent::Delete, &body)
    }

    /// Programs one policy interface's QoS (design
    /// 11.8's degraded form): the egress map built
    /// from the plan's traffic map and the policy's
    /// DSCP rewrites, marking on the interface, and
    /// the inbound policers at the original's rates.
    /// The classification policer is created with the
    /// original's parameters — unless the plan's
    /// `appid` section attaches classification on this
    /// interface (ED-11), in which case the
    /// per-(service class, importance) threshold
    /// policers of the appid convergence supersede it
    /// and it is not created (a recorded one from an
    /// earlier apply is removed by the replace path
    /// below, which treats the flag as part of the
    /// policy record).
    fn qos_apply_one(
        &mut self,
        traffic_map: &[(String, String, String)],
        policy: &QosPolicyIface,
    ) -> Result<(), String> {
        let interface = policy.interface.as_str();
        let sw_if_index = self.if_index(interface)?;
        let rows = vppgen::qos_egress_map_rows(traffic_map, &policy.queue_dscp)?;
        let (interface_policer, classification_policer) = qos_policer_names(interface);
        let previous = self.qos_applied.get(interface).cloned();
        let map_id = match &previous {
            Some(applied) => applied.map_id,
            None => {
                let id = self.qos_next_map_id;
                self.qos_next_map_id += 1;
                id
            }
        };
        // The policers are replaced when the inbound
        // parameters moved (or vanished) since the
        // recorded apply, or when the ED-11
        // classification attach superseded / released
        // the shared classification policer; otherwise
        // the adds below are convergent re-asserts.
        let previous_inbound = previous
            .as_ref()
            .and_then(|applied| applied.policy.inbound.clone());
        let supersede_moved = previous
            .as_ref()
            .map(|applied| applied.policy.classification_attached)
            != Some(policy.classification_attached);
        // F90: record before programming, not after.
        // A failure part-way (the tranche-41 shape: a
        // later section of the same apply wedged at
        // 502, or a policer call itself failing after
        // the input attach landed) left an attached
        // policer no record named, so the withdrawal
        // converge -- which tears down recorded
        // interfaces only -- never detached or
        // deleted it. With the record in place first,
        // every partial state is reachable by the
        // next converge: re-apply re-asserts
        // convergently, withdrawal detaches then
        // deletes. The deletes below tolerate absence,
        // so recording an object that was never
        // created is harmless.
        self.qos_applied.insert(
            interface.to_string(),
            QosApplied {
                map_id,
                interface_policer: interface_policer.clone(),
                classification_policer: classification_policer.clone(),
                policy: policy.clone(),
            },
        );
        if previous_inbound.is_some() && (previous_inbound != policy.inbound || supersede_moved) {
            let applied = previous
                .as_ref()
                .expect("an inbound record implies a record");
            let body = vppgen::policer_input_body(&applied.interface_policer, sw_if_index, false);
            self.call_checked("policer_input", CallIntent::Delete, &body)?;
            self.qos_delete_policer(&applied.interface_policer)?;
            self.qos_delete_policer(&applied.classification_policer)?;
        }
        let body = vppgen::qos_egress_map_update_body(map_id, &rows);
        self.call_checked("qos_egress_map_update", CallIntent::Set, &body)?;
        let body =
            vppgen::qos_mark_enable_disable_body(true, sw_if_index, map_id, vppgen::QOS_SOURCE_IP);
        self.call_checked("qos_mark_enable_disable", CallIntent::Add, &body)?;
        if let Some(inbound) = &policy.inbound {
            let config = vppgen::qos_interface_policer_config(inbound.rx_kbps);
            let body = vppgen::policer_add_del_body(true, &interface_policer, &config);
            self.call_checked("policer_add_del", CallIntent::Add, &body)?;
            // F90 (tranche 42, mechanism probe-proven on
            // the pinned VPP 27.02): `policer_input`
            // apply is not idempotent. Applying the
            // same policer to the same interface twice
            // -- exactly what a convergent re-apply
            // did -- leaves a duplicated feature
            // configuration; one detach then deletes
            // the policer under a stale config entry
            // and the next packet SIGSEGVs in
            // policer_input_node (policer_plugin.so).
            // A second detach answers -73 and does not
            // heal the duplicated state, so the
            // duplicate must never be created: detach
            // before every attach, normalising the
            // binding count to one whatever a previous
            // apply or agent process left behind. The
            // detach of a binding that is not there
            // answers -73 when the interface already
            // has a policer-input feature config, -6
            // when the policer itself is absent, and
            // -2 when the interface has no such config
            // at all -- the first-apply shape, which
            // tranche 43 wedged at 502 on every QoS
            // apply, re-apply and withdrawal because
            // the 239 probe had measured only the
            // detach-after-detach answer (-73). All
            // three are classified success for the
            // delete intent (F90 QoS face, patch 245;
            // the index here is dump-proven and the
            // attach below still fails -2 on a wrong
            // one). The
            // sibling re-asserts were probed the same
            // way: qos mark enable twice then disable
            // and map delete, and policer-classify
            // attach twice then detach and delete, do
            // not crash; the classify attach below
            // still skips its add when readback proves
            // the binding already stands.
            let body = vppgen::policer_input_body(&interface_policer, sw_if_index, false);
            self.call_checked("policer_input", CallIntent::Delete, &body)?;
            let body = vppgen::policer_input_body(&interface_policer, sw_if_index, true);
            self.call_checked("policer_input", CallIntent::Add, &body)?;
            if !policy.classification_attached {
                let config = vppgen::qos_classification_policer_config(
                    inbound.rx_kbps,
                    inbound.low,
                    inbound.medium,
                );
                let body = vppgen::policer_add_del_body(true, &classification_policer, &config);
                self.call_checked("policer_add_del", CallIntent::Add, &body)?;
            }
        }
        self.qos_applied.insert(
            interface.to_string(),
            QosApplied {
                map_id,
                interface_policer,
                classification_policer,
                policy: policy.clone(),
            },
        );
        Ok(())
    }

    /// Tears down one interface's recorded QoS state:
    /// marking off, the interface policer detached and
    /// both policers deleted, the egress map deleted.
    /// The record is dropped only on success, so a
    /// failed teardown is retried by the next apply.
    fn qos_teardown_one(&mut self, interface: &str) -> Result<(), String> {
        let Some(applied) = self.qos_applied.get(interface).cloned() else {
            return Ok(());
        };
        // The interface may already be gone from the
        // dump (it was removed first); its marking and
        // input-policer state die with it, so an
        // absent index only skips those two calls --
        // the policers and the map are deleted by
        // name/id regardless. A failed dump is not
        // absence (F90): the interface and its
        // policer-input reference may still be live,
        // so the teardown fails by name and the
        // record stays for the next apply instead of
        // deleting a still-referenced policer.
        if let Some(sw_if_index) = self.if_index_opt(interface)? {
            let body = vppgen::qos_mark_enable_disable_body(
                false,
                sw_if_index,
                applied.map_id,
                vppgen::QOS_SOURCE_IP,
            );
            self.call_checked("qos_mark_enable_disable", CallIntent::Delete, &body)?;
            if applied.policy.inbound.is_some() {
                let body =
                    vppgen::policer_input_body(&applied.interface_policer, sw_if_index, false);
                self.call_checked("policer_input", CallIntent::Delete, &body)?;
            }
        }
        if applied.policy.inbound.is_some() {
            self.qos_delete_policer(&applied.interface_policer)?;
            self.qos_delete_policer(&applied.classification_policer)?;
        }
        let body = vppgen::qos_egress_map_delete_body(applied.map_id);
        self.call_checked("qos_egress_map_delete", CallIntent::Delete, &body)?;
        self.qos_applied.remove(interface);
        Ok(())
    }
    /// Re-asserts the NAT44-ED plugin enable before
    /// every NAT44 operation (F16, F19): the pinned
    /// build loads the plugin disabled, and the
    /// feature / interface-address / static-mapping
    /// calls all answer `VNET_API_ERROR_UNSUPPORTED`
    /// (-126) until `nat44_ed_plugin_enable_disable`
    /// has run — the tranche-2 AF-XDP DIA failure,
    /// which is plane-independent (any VPP plane's
    /// first NAT44 apply). Patch 111 enabled it once
    /// per agent process; tranche 4 showed that a VPP
    /// restart under a running agent (the ED-13
    /// watchdog scenario) then leaves NAT44 disabled
    /// and every NAT44 apply failing 502 with -126
    /// until the agent also restarts. Enabling an
    /// already-enabled plugin answers -170
    /// `VNET_API_ERROR_FEATURE_ALREADY_ENABLED`
    /// (probe-measured on the extracted pinned tree,
    /// F16 and again for F19), which the central
    /// classification already treats as success, so
    /// the enable is re-asserted unconditionally —
    /// the F18/F21 re-assertion pattern — and a
    /// restarted VPP heals on the next NAT44
    /// operation. Deletes go through the same gate: a
    /// retraction against a VPP where NAT44 was never
    /// enabled would otherwise fail the same way
    /// instead of converging. The plugin is never
    /// disabled again; with no interfaces attached it
    /// forwards nothing.
    fn reassert_nat44_enabled(&mut self) -> Result<(), String> {
        let body = vppgen::nat44_ed_plugin_enable_body();
        self.call_checked("nat44_ed_plugin_enable_disable", CallIntent::Add, &body)
    }

    fn nat44_feature(&mut self, feature: &Nat44Feature, is_add: bool) -> Result<(), String> {
        self.reassert_nat44_enabled()?;
        let flags = match feature.direction.as_str() {
            "in" => vppgen::NAT_FLAG_INSIDE,
            "out" => vppgen::NAT_FLAG_OUTSIDE,
            other => {
                return Err(format!(
                    "nat44 interface feature: unknown direction `{other}`"
                ))
            }
        };
        let sw_if_index = match self.if_index(&feature.interface) {
            Ok(index) => index,
            Err(_) if !is_add => return Ok(()),
            Err(err) => return Err(err),
        };
        let body = vppgen::nat44_interface_feature_body(is_add, flags, sw_if_index);
        self.call_checked(
            "nat44_interface_add_del_feature",
            if is_add {
                CallIntent::Add
            } else {
                CallIntent::Delete
            },
            &body,
        )
    }

    /// The `sw_if_index`es holding the NAT44 output
    /// registration, from the
    /// `nat44_ed_output_interface_get` readback
    /// (F87/F89). The get is cursor-paged: it starts
    /// at cursor 0 and follows a reply cursor that
    /// is neither 0 (the empty table's answer) nor
    /// `u32::MAX` (exhausted, probe-measured on the
    /// pinned VPP) until the stream ends. A reply
    /// cursor that does not advance past the cursor
    /// just sent is a protocol failure, named --
    /// never an unbounded re-issue loop, and never a
    /// silently truncated registration list (which
    /// would misread a registered interface as the
    /// feature-only residue).
    fn nat44_output_registered(&mut self) -> Result<Vec<u32>, String> {
        let mut registered = Vec::new();
        let mut cursor = 0u32;
        loop {
            let (rows, reply_cursor) = self
                .client
                .dump_with_reply(
                    "nat44_ed_output_interface_get",
                    "nat44_ed_output_interface_details",
                    &vppgen::nat44_output_interface_get_body(cursor),
                )
                .map_err(|err| err.to_string())?;
            for row in &rows {
                registered.push(vppgen::nat44_output_interface_details_parse(row)?);
            }
            match reply_cursor {
                None | Some(0) | Some(u32::MAX) => return Ok(registered),
                Some(next) if next > cursor => cursor = next,
                Some(next) => {
                    return Err(format!(
                        "nat44_ed_output_interface_get: reply cursor {next} \
                         does not advance past the sent cursor {cursor} (F89)"
                    ));
                }
            }
        }
    }

    /// Adds or deletes the NAT44 output registration
    /// (F86/F87). Probe-measured on the pinned VPP:
    /// the output registration alone enables both the
    /// postrouting in2out and out2in arcs; the
    /// feature-out registration does not enable
    /// postrouting, and the two are mutually exclusive
    /// -- whichever is added second answers -81
    /// `VALUE_EXIST`. So an add's -81 is ambiguous
    /// (output already registered, safe; or the
    /// feature-only state patch 232's rendering left
    /// behind, postrouting absent) and is never
    /// classified blind: the
    /// `nat44_ed_output_interface_get` readback decides.
    /// Registered means success (the convergent
    /// re-apply). Not registered means the feature-only
    /// residue: delete the feature-out registration
    /// (-6 tolerated) and re-add the output
    /// registration, once -- the only recovery order
    /// the probe established. Any failure in that
    /// sequence is a named error, never a silent
    /// feature-only apply. Delete answers -6 when
    /// already absent (classified success) and also
    /// clears a displaced feature-out registration, so
    /// retraction converges the interface to no NAT44
    /// outside registration from either state; a cross
    /// delete alone does not clear the other
    /// registration (probe-measured).
    fn nat44_output(&mut self, interface: &str, is_add: bool) -> Result<(), String> {
        self.reassert_nat44_enabled()?;
        let sw_if_index = match self.if_index(interface) {
            Ok(index) => index,
            Err(_) if !is_add => return Ok(()),
            Err(err) => return Err(err),
        };
        if !is_add {
            let body = vppgen::nat44_output_interface_body(false, sw_if_index);
            self.call_checked(
                "nat44_ed_add_del_output_interface",
                CallIntent::Delete,
                &body,
            )?;
            let body =
                vppgen::nat44_interface_feature_body(false, vppgen::NAT_FLAG_OUTSIDE, sw_if_index);
            return self.call_checked("nat44_interface_add_del_feature", CallIntent::Delete, &body);
        }
        let body = vppgen::nat44_output_interface_body(true, sw_if_index);
        match self.call_retval("nat44_ed_add_del_output_interface", &body)? {
            0 => Ok(()),
            -81 => {
                let registered = self.nat44_output_registered().map_err(|err| {
                    format!(
                        "nat44 output-interface {interface}: add answered -81 \
                         (VALUE_EXIST) and the nat44_ed_output_interface_get \
                         readback failed: {err}"
                    )
                })?;
                if registered.contains(&sw_if_index) {
                    return Ok(());
                }
                // The feature-only residue (F87 partial
                // apply): feature delete, then output
                // re-add, once.
                let feature_body = vppgen::nat44_interface_feature_body(
                    false,
                    vppgen::NAT_FLAG_OUTSIDE,
                    sw_if_index,
                );
                self.call_checked(
                    "nat44_interface_add_del_feature",
                    CallIntent::Delete,
                    &feature_body,
                )
                .map_err(|err| {
                    format!(
                        "nat44 output-interface {interface}: recovering the \
                         feature-only NAT44 registration (F87) failed deleting \
                         the feature-out registration: {err}"
                    )
                })?;
                match self.call_retval("nat44_ed_add_del_output_interface", &body)? {
                    0 => Ok(()),
                    code => Err(format!(
                        "nat44 output-interface {interface}: recovering the \
                         feature-only NAT44 registration (F87) failed: output \
                         re-add after feature delete answered retval {code}"
                    )),
                }
            }
            code => Err(format!(
                "vpp api call `nat44_ed_add_del_output_interface` failed with \
                 retval {code} (nat44 output-interface {interface})"
            )),
        }
    }

    fn nat44_interface_addr(&mut self, interface: &str, is_add: bool) -> Result<(), String> {
        self.reassert_nat44_enabled()?;
        let sw_if_index = match self.if_index(interface) {
            Ok(index) => index,
            Err(_) if !is_add => return Ok(()),
            Err(err) => return Err(err),
        };
        let body = vppgen::nat44_interface_addr_body(is_add, sw_if_index);
        self.call_checked(
            "nat44_add_del_interface_addr",
            if is_add {
                CallIntent::Add
            } else {
                CallIntent::Delete
            },
            &body,
        )
    }

    fn nat44_mapping(&mut self, mapping: &Nat44Mapping, is_add: bool) -> Result<(), String> {
        self.reassert_nat44_enabled()?;
        let (external_ip, external_port) = vppgen::split_host_port(&mapping.external)?;
        let (local_ip, local_port) = vppgen::split_host_port(&mapping.local)?;
        let external = vppgen::ip4_bytes(&external_ip)?;
        let local = vppgen::ip4_bytes(&local_ip)?;
        let address_only =
            mapping.proto.is_none() && external_port.is_none() && local_port.is_none();
        let flags = if address_only {
            vppgen::NAT_FLAG_STATIC | vppgen::NAT_FLAG_ADDR_ONLY
        } else {
            vppgen::NAT_FLAG_STATIC
        };
        let body = vppgen::nat44_static_mapping_body(
            is_add,
            flags,
            local,
            external,
            mapping.proto.unwrap_or(0),
            local_port.unwrap_or(0),
            external_port.unwrap_or(0),
        );
        self.call_checked(
            "nat44_add_del_static_mapping",
            if is_add {
                CallIntent::Add
            } else {
                CallIntent::Delete
            },
            &body,
        )
    }

    fn nat44_identity(&mut self, identity: &Nat44Identity, is_add: bool) -> Result<(), String> {
        self.reassert_nat44_enabled()?;
        let body = match identity {
            Nat44Identity::Interface {
                interface,
                proto,
                port,
            } => {
                let sw_if_index = match self.if_index(interface) {
                    Ok(index) => index,
                    Err(_) if !is_add => return Ok(()),
                    Err(err) => return Err(err),
                };
                vppgen::nat44_identity_mapping_body(is_add, *proto, *port, sw_if_index)
            }
            Nat44Identity::Address { address } => {
                let addr: std::net::Ipv4Addr = address
                    .parse()
                    .map_err(|_| format!("nat44 identity-mapping address {address}: not IPv4"))?;
                vppgen::nat44_identity_mapping_address_body(is_add, addr.octets())
            }
        };
        self.call_checked(
            "nat44_add_del_identity_mapping",
            if is_add {
                CallIntent::Add
            } else {
                CallIntent::Delete
            },
            &body,
        )
    }

    fn vrrp(&mut self, vr: &VrrpVr, is_add: bool) -> Result<(), String> {
        fn parse<T: std::str::FromStr>(what: &str, text: &str) -> Result<T, String> {
            text.parse()
                .map_err(|_| format!("vrrp vr: unparseable {what} `{text}`"))
        }
        let vr_id: u8 = parse("vr-id", &vr.vr_id)?;
        let priority: u8 = parse("priority", &vr.priority)?;
        let interval: u16 = parse("interval", &vr.interval)?;
        let flag = |what: &str, text: &str, bit: u32| -> Result<u32, String> {
            match text {
                "true" => Ok(bit),
                "false" => Ok(0),
                _ => Err(format!("vrrp vr: unparseable {what} `{text}`")),
            }
        };
        let mut flags = flag("preempt", &vr.preempt, vppgen::VRRP_FLAG_PREEMPT)?
            | flag("accept", &vr.accept, vppgen::VRRP_FLAG_ACCEPT)?;
        let (addr, is_v6) = vppgen::address_bytes(&vr.virtual_ip)?;
        if is_v6 {
            flags |= vppgen::VRRP_FLAG_IPV6;
        }
        let sw_if_index = match self.if_index(&vr.interface) {
            Ok(index) => index,
            Err(_) if !is_add => return Ok(()),
            Err(err) => return Err(err),
        };
        if is_add {
            // The original's sequence: create the VR, then
            // start it (fwtranslate_add_vrrp_group.py).
            let body = vppgen::vrrp_vr_add_del_body(
                true,
                sw_if_index,
                vr_id,
                priority,
                interval,
                flags,
                std::slice::from_ref(&addr),
            );
            self.call_checked("vrrp_vr_add_del", CallIntent::Add, &body)?;
            let body = vppgen::vrrp_vr_start_stop_body(sw_if_index, vr_id, is_v6, true);
            self.call_checked("vrrp_vr_start_stop", CallIntent::Add, &body)
        } else {
            let body = vppgen::vrrp_vr_start_stop_body(sw_if_index, vr_id, is_v6, false);
            self.call_checked("vrrp_vr_start_stop", CallIntent::Delete, &body)?;
            let body = vppgen::vrrp_vr_add_del_body(
                false,
                sw_if_index,
                vr_id,
                priority,
                interval,
                flags,
                std::slice::from_ref(&addr),
            );
            self.call_checked("vrrp_vr_add_del", CallIntent::Delete, &body)
        }
    }
}

impl VppApiOps for ProdVppApiOps {
    fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
        let index = match self.tags.get(tag) {
            Some(index) => match self.transport.replace_acl(*index, tag, rules) {
                Ok(index) => index,
                // F19 audit: the recorded index is
                // in-memory state a VPP restart silently
                // invalidates; replacing a nonexistent
                // ACL answers -6 `NO_SUCH_ENTRY`
                // (probe-measured on the extracted
                // pinned tree), and without this the
                // apply would fail the same way until
                // the agent also restarts. The desired
                // ACL does not exist, so create it
                // fresh and record the new index. Any
                // other error is real and propagates.
                Err(FwabfError::Api(err)) if err.retval_code() == Some(-6) => self
                    .transport
                    .create_acl(tag, rules)
                    .map_err(String::from)?,
                Err(err) => return Err(String::from(err)),
            },
            None => self
                .transport
                .create_acl(tag, rules)
                .map_err(String::from)?,
        };
        self.tags.insert(tag.to_string(), index);
        Ok(index)
    }

    fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
        let acl_index = *self
            .tags
            .get(tag)
            .ok_or_else(|| format!("acl-apply: acl {tag} was not created by this target"))?;
        let sw_if_index = self
            .transport
            .interfaces()
            .map_err(String::from)?
            .into_iter()
            .find(|(_, name)| name == interface)
            .map(|(index, _)| index)
            .ok_or_else(|| format!("acl-apply: interface {interface} not in the dataplane"))?;
        // vl_api_acl_interface_set_acl_list_t:
        // {sw_if_index, count, n_input, acls[count]} —
        // the first n_input ACLs are input, the rest
        // output; the plan's acl-apply is input. The
        // n_input byte was missing (F17 probe): the
        // message was undersized and the pinned VPP
        // never answered it.
        let mut body = BeWriter::default();
        body.u32(sw_if_index);
        body.u8(1); // count
        body.u8(1); // n_input
        body.u32(acl_index);
        self.call_checked("acl_interface_set_acl_list", CallIntent::Set, &body.0)
    }

    fn acl_detach(&mut self, interface: &str, _tag: &str) -> Result<(), String> {
        let sw_if_index = match self.if_index(interface) {
            Ok(index) => index,
            // The interface itself is gone: nothing stays
            // attached to it.
            Err(_) => return Ok(()),
        };
        let mut body = BeWriter::default();
        body.u32(sw_if_index);
        body.u8(0); // count
        body.u8(0); // n_input
        self.call_checked("acl_interface_set_acl_list", CallIntent::Delete, &body.0)
    }

    fn acl_delete(&mut self, tag: &str) -> Result<(), String> {
        // F83: the tag record is dropped only once the
        // delete succeeds (an absent ACL answers -6,
        // classified success in the transport). Dropping
        // it first left a failed delete's object in VPP
        // with no record to retry from.
        match self.tags.get(tag) {
            Some(index) => {
                self.transport.delete_acl(*index).map_err(String::from)?;
                self.tags.remove(tag);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
        self.nat44_feature(feature, true)
    }

    fn nat44_interface_feature_delete(&mut self, feature: &Nat44Feature) -> Result<(), String> {
        self.nat44_feature(feature, false)
    }

    fn nat44_output_interface(&mut self, interface: &str) -> Result<(), String> {
        self.nat44_output(interface, true)
    }

    fn nat44_output_interface_delete(&mut self, interface: &str) -> Result<(), String> {
        self.nat44_output(interface, false)
    }

    fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
        self.nat44_mapping(mapping, true)
    }

    fn nat44_static_mapping_delete(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
        self.nat44_mapping(mapping, false)
    }

    fn nat44_interface_address(&mut self, interface: &str) -> Result<(), String> {
        self.nat44_interface_addr(interface, true)
    }

    fn nat44_interface_address_delete(&mut self, interface: &str) -> Result<(), String> {
        self.nat44_interface_addr(interface, false)
    }

    fn nat44_identity_mapping(&mut self, identity: &Nat44Identity) -> Result<(), String> {
        self.nat44_identity(identity, true)
    }

    fn nat44_identity_mapping_delete(&mut self, identity: &Nat44Identity) -> Result<(), String> {
        self.nat44_identity(identity, false)
    }

    fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
        self.vrrp(vr, true)
    }

    fn vrrp_vr_delete(&mut self, vr: &VrrpVr) -> Result<(), String> {
        self.vrrp(vr, false)
    }

    fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
        match op {
            Ikev2Op::AddProfile(name) => {
                let body = vppgen::ikev2_profile_add_del_body(name, true);
                self.call_checked("ikev2_profile_add_del", CallIntent::Add, &body)
            }
            Ikev2Op::DelProfile(name) => {
                let body = vppgen::ikev2_profile_add_del_body(name, false);
                self.call_checked("ikev2_profile_add_del", CallIntent::Delete, &body)
            }
            Ikev2Op::Initiate(name) => {
                let body = vppgen::ikev2_initiate_sa_init_body(name);
                self.call_checked("ikev2_initiate_sa_init", CallIntent::Action, &body)
            }
            Ikev2Op::SetProfile(name, rest) => {
                let setting = vppgen::parse_ikev2_setting(rest)?;
                self.ikev2_setting(name, &setting)
            }
            Ikev2Op::SetLocalKey(local_id) => {
                // The key file the get-device-certificate
                // job wrote on this device; VPP reads it
                // itself. A missing file is named here
                // rather than surfacing as a bare VPP
                // retval (the job must run first; the
                // backend ensures it before apply).
                let path = self
                    .ikev2_cert_dir
                    .join(crate::ikev2cert::local_key_file_name(local_id));
                if !path.exists() {
                    return Err(format!(
                        "ikev2 local key {} is missing; a get-device-certificate job must run before a certificate tunnel applies",
                        path.display()
                    ));
                }
                let body = vppgen::ikev2_set_local_key_body(&path.to_string_lossy());
                self.call_checked("ikev2_set_local_key", CallIntent::Set, &body)
            }
        }
    }

    fn ikev2_profile_names(&mut self) -> Result<Vec<String>, String> {
        // ikev2_profile_dump has no body fields after
        // the standard header (pinned
        // plugins/ikev2.api.json); each details row
        // carries the profile struct, name first. A
        // missing message means the ikev2 plugin is not
        // loaded, so no profile can exist -- report
        // none rather than failing every apply on a
        // VPP built without the plugin. Any other dump
        // failure propagates: convergence must not
        // silently skip (F42).
        let rows = match self
            .client
            .dump("ikev2_profile_dump", "ikev2_profile_details", &[])
        {
            Ok(rows) => rows,
            Err(err) if err.to_string().contains("not in the server's table") => {
                return Ok(Vec::new());
            }
            Err(err) => return Err(err.to_string()),
        };
        rows.iter()
            .map(|row| vppgen::ikev2_profile_details_name_parse(row))
            .collect()
    }

    fn lan_nat_converge(
        &mut self,
        rules: &[LanNatRule],
        loopback: Option<&str>,
    ) -> Result<(), String> {
        let (desired_actions, by_name) = lannat_desired_state(rules, loopback)?;
        let mut desired: LanNatAttachMap = BTreeMap::new();
        for (name, input, output) in by_name {
            let index = self.if_index(&name)?;
            desired.insert(index, (input, output));
        }
        // The current state comes from the plugin's own
        // dumps — the ground truth, so an agent restart
        // loses nothing.
        let current_actions = self.lannat_dump_actions()?;
        let current = self.lannat_dump_attaches()?;
        let plan = lannat_converge_plan(&current_actions, &current, &desired_actions, &desired);
        for call in plan {
            match call {
                LanNatCall::Detach(index) => {
                    let body = vppgen::lannat_attach_body(false, index, &[], 0);
                    self.call_checked(
                        "reflexion_lannat_attach_detach_match_acls",
                        CallIntent::Delete,
                        &body,
                    )?;
                }
                LanNatCall::SetActions(actions) => {
                    let body = vppgen::lannat_action_add_del_body(!actions.is_empty(), &actions);
                    self.call_checked("reflexion_lannat_action_add_del", CallIntent::Set, &body)?;
                }
                LanNatCall::Attach {
                    sw_if_index,
                    input,
                    output,
                } => {
                    let mut all = input.clone();
                    all.extend(output.iter().copied());
                    let body = vppgen::lannat_attach_body(true, sw_if_index, &all, input.len());
                    self.call_checked(
                        "reflexion_lannat_attach_detach_match_acls",
                        CallIntent::Add,
                        &body,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn lan_nat_plugin_present(&mut self) -> Result<bool, String> {
        // The plugin registers its whole message family
        // at load; one representative message decides,
        // read from the connect handshake's table — no
        // plugin message is sent (F6).
        self.client
            .has_message("reflexion_lannat_action_dump")
            .map_err(|err| err.to_string())
    }

    fn dscp_mark_plugin_present(&mut self) -> Result<bool, String> {
        // As above, from the handshake table; an older
        // plugin build registers the LAN NAT messages
        // but not the mark family's (F41).
        self.client
            .has_message("reflexion_dscp_mark_dump")
            .map_err(|err| err.to_string())
    }

    fn local_control_plugin_present(&mut self) -> Result<bool, String> {
        // As above, from the handshake table; an older
        // plugin build registers the LAN NAT and mark
        // messages but not the local-control family's
        // (F46).
        self.client
            .has_message("reflexion_local_control_dump")
            .map_err(|err| err.to_string())
    }

    fn local_control_converge(&mut self, interfaces: &[String]) -> Result<(), String> {
        // Converge from the plugin's own dump (the
        // ground truth, so an agent restart loses
        // nothing): interfaces the desired set no
        // longer names are disabled, each desired
        // interface is enabled, and the result is read
        // back and compared, so a set that did not
        // take is a named apply failure, never a
        // successful apply with OSPF still dying in
        // NAT44 out2in (F46).
        let mut want: Vec<u32> = Vec::new();
        for interface in interfaces {
            let index = self.if_index(interface)?;
            if !want.contains(&index) {
                want.push(index);
            }
        }
        want.sort_unstable();
        let current = self.local_control_dump()?;
        for index in &current {
            if !want.contains(index) {
                let body = vppgen::local_control_set_body(false, *index);
                self.call_checked("reflexion_local_control_set", CallIntent::Delete, &body)?;
            }
        }
        for index in &want {
            let body = vppgen::local_control_set_body(true, *index);
            self.call_checked("reflexion_local_control_set", CallIntent::Set, &body)?;
        }
        let readback = self.local_control_dump()?;
        if readback != want {
            return Err(format!(
                "local-control: reflexion-local-control interfaces did not take: \
                 read back {readback:?}, desired {want:?} (F46)"
            ));
        }
        Ok(())
    }

    fn qos_converge(
        &mut self,
        traffic_map: &[(String, String, String)],
        policies: &[QosPolicyIface],
    ) -> Result<(), String> {
        // Desired state keyed by interface; when two
        // policies name one interface the later wins —
        // the original's per-interface marking and
        // policers are singular the same way.
        let mut desired: BTreeMap<&str, &QosPolicyIface> = BTreeMap::new();
        for policy in policies {
            desired.insert(policy.interface.as_str(), policy);
        }
        // Removals first, so a policy that moved
        // interfaces leaves nothing behind.
        let recorded: Vec<String> = self.qos_applied.keys().cloned().collect();
        for interface in recorded {
            if !desired.contains_key(interface.as_str()) {
                self.qos_teardown_one(&interface)?;
            }
        }
        for (_, policy) in desired {
            self.qos_apply_one(traffic_map, policy)?;
        }
        Ok(())
    }

    fn appid_converge(
        &mut self,
        apps: &[AppIdApp],
        attaches: &[String],
        policies: &[QosPolicyIface],
    ) -> Result<(), String> {
        let desired = appid_desired(apps, attaches, policies)?;
        if self.appid_applied.as_ref().map(|applied| &applied.desired) == Some(&desired) {
            // F19 audit: an unchanged desired state is
            // not proof the recorded tables still
            // exist — a VPP restart under a running
            // agent drops them (and the policers and
            // attaches with them) while this record
            // survives, and the early return would
            // silently leave classification
            // unprogrammed until the configuration
            // moved. Verify the recorded table indexes
            // against VPP's own table list
            // (`classify_table_ids`, probe-measured on
            // the extracted pinned tree: retval, count,
            // ids) and fall through to the wholesale
            // rebuild when any is gone; its deletes
            // tolerate absence, so the rebuild is the
            // same one a changed desired state takes.
            let recorded: Vec<u32> = self
                .appid_applied
                .as_ref()
                .expect("the desired state matched a record")
                .table_indexes
                .clone();
            // F36: the tables existing is not proof the
            // interfaces still point at them — an attach
            // against an already-bound interface is
            // silently ignored by VPP (retval 0, binding
            // unchanged, probe-measured), so a stale
            // binding from a previous agent process
            // survives a fresh attach while apply
            // returns success. Verify each recorded
            // binding by readback; a mismatch rebuilds.
            let attached: Vec<(String, u32)> = self
                .appid_applied
                .as_ref()
                .expect("the desired state matched a record")
                .attached
                .iter()
                .map(|(interface, head)| (interface.clone(), *head))
                .collect();
            let mut bindings_ok = true;
            for (interface, head) in &attached {
                if self.classify_binding(interface)? != Some(*head) {
                    bindings_ok = false;
                }
            }
            // F41: the mark node's rules are verified
            // the same way — a VPP restart drops them
            // with the tables, and a stale rule list
            // from a previous agent process would keep
            // marking by the old policy.
            let mark_ok = self.dscp_mark_matches(&desired.mark_rules)?;
            if bindings_ok
                && mark_ok
                && (recorded.is_empty() || self.classify_tables_present(&recorded)?)
            {
                return Ok(());
            }
            eprintln!(
                "reflexion-agent: appid classify tables {recorded:?} are gone from VPP \
                 (restart under a running agent?); rebuilding classification"
            );
        }
        // A changed desired state is rebuilt wholesale
        // (ED-11, design 12.6): a classify table's
        // chain wiring is fixed at its creation, so
        // there is no incremental rewire; the state is
        // small and application changes are
        // configuration events, so the rebuild is
        // detach, delete the recorded tables and
        // policers, and recreate from the desired
        // state. The record is replaced only on
        // success, so a failed rebuild is retried by
        // the next apply (its deletes tolerate absence;
        // tables a failed attempt created before the
        // failure stay behind unattached and empty --
        // memory only, no session points at them and
        // no interface does). Finding F90: the record
        // is cloned, not taken -- taking it meant a
        // rebuild that failed part-way (the
        // tranche-41 shape, a wedged apply between
        // detach and recreate) lost the only record
        // naming the attached tables and policers,
        // and a later withdrawal with an empty
        // desired state converged nothing, leaving
        // classify state pointing at deleted
        // policers. The dscp-mark rules clear before
        // any detach/delete for the same reason: the
        // mark node sits downstream of
        // policer-classify (F41/F43) and must not
        // keep consuming a classification whose
        // tables and policers are being deleted; the
        // desired rules are reprogrammed at the end
        // of a successful rebuild.
        let had_record = self.appid_applied.is_some();
        if had_record {
            self.dscp_mark_converge(&[])?;
        }
        if let Some(applied) = self.appid_applied.clone() {
            for (interface, head) in &applied.attached {
                // F90: a failed dump is not absence --
                // the attach may still be live, and
                // deleting its tables/policers under it
                // is the referenced-object deletion the
                // teardown must not do. Fail by name;
                // the record stays for the retry.
                if let Some(sw_if_index) = self.if_index_opt(interface)? {
                    let body =
                        vppgen::policer_classify_set_interface_body(sw_if_index, *head, false);
                    self.call_checked("policer_classify_set_interface", CallIntent::Delete, &body)?;
                }
            }
            for (table, table_index) in applied
                .desired
                .tables
                .iter()
                .zip(applied.table_indexes.iter())
                .rev()
            {
                let body = vppgen::classify_add_del_table_body(
                    false,
                    *table_index,
                    u32::MAX,
                    table.skip_n_vectors,
                    &[0u8; 32],
                );
                self.call_checked("classify_add_del_table", CallIntent::Delete, &body)?;
            }
            for (name, _) in &applied.desired.policers {
                self.qos_delete_policer(name)?;
            }
        }
        if desired.policers.is_empty() && desired.tables.is_empty() {
            // F41: converge the mark node to empty too.
            // With a record, a failure is an apply
            // failure; without one (nothing desired,
            // nothing recorded) the clear is
            // best-effort stale cleanup — a plugin-less
            // or unreachable VPP stays the no-op it was
            // before the mark node existed, and the
            // preflight has already named the plugin
            // when a retracted plan used application
            // identification.
            match self.dscp_mark_converge(&[]) {
                Ok(()) => {}
                Err(err) if had_record => return Err(err),
                Err(_) => {}
            }
            self.appid_applied = None;
            return Ok(());
        }
        // F90: detach any stale classify binding on
        // the desired attach interfaces before
        // creating policers. Recreating a same-named
        // policer deletes the leftover first
        // (`appid_create_policer`), and a binding
        // left by a previous agent process can still
        // point classify sessions at that policer;
        // deleting it under a live binding is the
        // referenced-object deletion this ordering
        // avoids. The attach stage below re-reads
        // the binding and verifies it, as before.
        for (interface, _scope) in &desired.attaches {
            if let Some(stale) = self.classify_binding(interface)? {
                let sw_if_index = self.if_index(interface)?;
                let body = vppgen::policer_classify_set_interface_body(sw_if_index, stale, false);
                self.call_checked("policer_classify_set_interface", CallIntent::Delete, &body)?;
            }
        }
        let mut policer_indexes: HashMap<String, u32> = HashMap::new();
        for (name, config) in &desired.policers {
            let index = self.appid_create_policer(name, config)?;
            policer_indexes.insert(name.clone(), index);
        }
        // Tables are created in reverse chain order
        // per scope: each new table's next-table is
        // the one created just before it.
        let mut table_indexes: Vec<u32> = vec![0; desired.tables.len()];
        let mut scopes: Vec<&str> = Vec::new();
        for table in &desired.tables {
            if !scopes.contains(&table.scope.as_str()) {
                scopes.push(table.scope.as_str());
            }
        }
        for scope in scopes {
            let mut next = u32::MAX;
            for (position, table) in desired
                .tables
                .iter()
                .enumerate()
                .filter(|(_, table)| table.scope == scope)
                .rev()
            {
                let body = vppgen::classify_add_del_table_body(
                    true,
                    u32::MAX,
                    next,
                    table.skip_n_vectors,
                    &table.mask,
                );
                let (retval, index) = self.call_for_index("classify_add_del_table", &body)?;
                if retval != 0 {
                    return Err(format!(
                        "classify_add_del_table: VPP error {retval} creating a table for scope {scope}"
                    ));
                }
                table_indexes[position] = index;
                next = index;
                for (matched, policer_name) in &table.sessions {
                    let policer_index = policer_indexes[policer_name];
                    let body = vppgen::classify_add_del_session_body(
                        true,
                        index,
                        policer_index,
                        table.skip_n_vectors,
                        matched,
                    );
                    self.call_checked("classify_add_del_session", CallIntent::Add, &body)?;
                }
            }
        }
        let mut attached: HashMap<String, u32> = HashMap::new();
        for (interface, scope) in &desired.attaches {
            let head_position = desired
                .tables
                .iter()
                .position(|table| &table.scope == scope)
                .ok_or_else(|| format!("appid: scope {scope} has no tables"))?;
            let head = table_indexes[head_position];
            let sw_if_index = self.if_index(interface)?;
            // F36: attaching over an existing binding is
            // silently ignored (retval 0, old binding
            // kept), and detach only works with the old
            // head as its argument (-65 otherwise) —
            // both probe-measured on the pinned VPP. A
            // binding left by a previous agent process
            // (agent restarted, VPP persisted) is
            // invisible to the in-memory record, so read
            // the current binding back, detach whatever
            // is there, attach, and verify by readback:
            // the silent-ignore becomes self-healing or
            // a named apply failure, never a successful
            // apply with classification pointing at a
            // stale table.
            let bound = self.classify_binding(interface)?;
            if let Some(stale) = bound {
                if stale != head {
                    let body =
                        vppgen::policer_classify_set_interface_body(sw_if_index, stale, false);
                    self.call_checked("policer_classify_set_interface", CallIntent::Delete, &body)?;
                }
            }
            // F90 audit: when readback already proves
            // this head is bound, the add is not
            // re-asserted (the policer_input duplicate
            // above is the proven crash shape; a
            // proven binding needs no second attach).
            if bound != Some(head) {
                let body = vppgen::policer_classify_set_interface_body(sw_if_index, head, true);
                self.call_checked("policer_classify_set_interface", CallIntent::Add, &body)?;
            }
            match self.classify_binding(interface)? {
                Some(bound) if bound == head => {}
                other => {
                    return Err(format!(
                        "appid: policer-classify attach on {interface} did not take: \
                         bound table is {other:?}, desired head is {head} (F36)"
                    ));
                }
            }
            attached.insert(interface.clone(), head);
        }
        // F41: program the mark node last, once
        // classification and policing are in place;
        // its converge clears stale interfaces and
        // verifies by readback.
        self.dscp_mark_converge(&desired.mark_rules)?;
        self.appid_applied = Some(AppIdApplied {
            desired,
            table_indexes,
            attached,
        });
        Ok(())
    }

    fn default_route_converge(
        &mut self,
        paths: &[crate::defaultroute::VppPath],
    ) -> Result<(), String> {
        // The route-v2 family is `in_progress` in the
        // pinned definition: verify the table CRCs
        // before encoding against the probed layout
        // (F60 probe v2). has_message connects (and
        // reconnects across a VPP restart, F51), so the
        // CRCs read are the live instance's.
        for (name, crc) in vppgen::ROUTE_V2_CRCS {
            if !self
                .client
                .has_message(name)
                .map_err(|err| err.to_string())?
            {
                return Err(format!(
                    "default-route convergence: message {name} is not in the VPP API table; the pinned VPP 27.02 route-v2 family is required (F60)"
                ));
            }
            match self.client.message_crc(name) {
                Some(seen) if seen == crc => {}
                seen => {
                    return Err(format!(
                        "default-route convergence: message {name} CRC {} does not match the pinned {crc}; refusing to encode against a drifted route-v2 layout (F60)",
                        seen.unwrap_or("<absent>")
                    ));
                }
            }
        }
        // Find or register the agent's FIB source.
        // Registering the same name twice makes two
        // sources and the later one is shadowed by the
        // earlier at equal priority (measured), so an
        // existing source is always reused: the
        // smallest id at the pinned priority is the
        // owner, duplicates' sets are deleted, and a
        // same-name source at another priority is a
        // named error rather than a silent second
        // source.
        let rows = self
            .client
            .dump("fib_source_dump", "fib_source_details", &[])
            .map_err(|err| err.to_string())?;
        let mut ours: Vec<u8> = Vec::new();
        for row in &rows {
            let (priority, source_id, name) = vppgen::fib_source_details_parse(row)?;
            if name == vppgen::WAN_DEFAULT_SOURCE {
                if priority != vppgen::WAN_DEFAULT_SOURCE_PRIORITY {
                    return Err(format!(
                        "default-route convergence: FIB source {} already exists at priority {priority}, not {}; refusing to register a second source (F60)",
                        vppgen::WAN_DEFAULT_SOURCE,
                        vppgen::WAN_DEFAULT_SOURCE_PRIORITY
                    ));
                }
                ours.push(source_id);
            }
        }
        ours.sort_unstable();
        let source_id = match ours.first() {
            Some(id) => *id,
            None => {
                let body = vppgen::fib_source_add_body(
                    vppgen::WAN_DEFAULT_SOURCE_PRIORITY,
                    vppgen::WAN_DEFAULT_SOURCE,
                );
                let reply = self
                    .client
                    .call("fib_source_add", &body)
                    .map_err(|err| err.to_string())?;
                crate::vppapi::check_retval("fib_source_add", &reply, 6)
                    .map_err(|err| err.to_string())?;
                // Reply: {u16, u32 context, i32 retval,
                // u8 id}.
                *reply.get(10).ok_or_else(|| {
                    "fib_source_add reply too short to carry the source id".to_string()
                })?
            }
        };
        // Resolve every interface before mutating: an
        // unknown interface fails the apply by name
        // with the previous set intact (the replace
        // call itself is also atomic per family,
        // measured: an invalid path leaves the old set
        // untouched).
        let interfaces = self.transport.interfaces().map_err(String::from)?;
        let index_of = |name: &str| -> Result<u32, String> {
            interfaces
                .iter()
                .find(|(_, seen)| seen == name)
                .map(|(index, _)| *index)
                .ok_or_else(|| {
                    format!("default-route candidate interface {name} not in the dataplane")
                })
        };
        for family in [
            crate::defaultroute::DefaultRouteFamily::Ipv4,
            crate::defaultroute::DefaultRouteFamily::Ipv6,
        ] {
            let family_paths: Vec<vppgen::RouteV2Path> = paths
                .iter()
                .filter(|path| path.family == family)
                .map(|path| {
                    Ok(vppgen::RouteV2Path {
                        sw_if_index: index_of(&path.interface)?,
                        nexthop: path.nexthop.clone(),
                        preference: path.preference,
                    })
                })
                .collect::<Result<_, String>>()?;
            // Duplicate sources from an earlier double
            // registration: clear their sets so only the
            // owner can contribute.
            for duplicate in ours.iter().skip(1) {
                let body =
                    vppgen::ip_route_add_del_v2_body(false, family.is_ipv6(), *duplicate, &[])?;
                self.call_checked("ip_route_add_del_v2", CallIntent::Delete, &body)?;
            }
            let body = vppgen::ip_route_add_del_v2_body(
                !family_paths.is_empty(),
                family.is_ipv6(),
                source_id,
                &family_paths,
            )?;
            self.call_checked(
                "ip_route_add_del_v2",
                if family_paths.is_empty() {
                    CallIntent::Delete
                } else {
                    CallIntent::Set
                },
                &body,
            )?;
            // Readback: the lookup names the winning
            // source and its paths. Another candidate
            // winning inside the set is the design (the
            // preference order), and an unresolved
            // nexthop still reads back as its path; what
            // must hold is that our source contributes
            // exactly the desired set -- shadowed or
            // missing paths fail by name instead of
            // silently forwarding elsewhere (the F60
            // shape). An empty set must not win.
            let reply = self
                .client
                .call(
                    "ip_route_lookup_v2",
                    &vppgen::ip_route_lookup_v2_body(family.is_ipv6()),
                )
                .map_err(|err| err.to_string())?;
            let (winner, held) = vppgen::ip_route_lookup_v2_parse(&reply, family.is_ipv6())?;
            if family_paths.is_empty() {
                if winner == source_id {
                    return Err(format!(
                        "default-route readback: {} still contributes from source {} after the candidate set was emptied (F60)",
                        family.prefix(),
                        vppgen::WAN_DEFAULT_SOURCE
                    ));
                }
                continue;
            }
            let mut want: Vec<(u32, Option<String>, u8)> = family_paths
                .iter()
                .map(|path| (path.sw_if_index, path.nexthop.clone(), path.preference))
                .collect();
            let mut got = held;
            want.sort();
            got.sort();
            if winner != source_id || got != want {
                return Err(format!(
                    "default-route readback: {} winner source {winner} paths {got:?}, want source {source_id} ({}) paths {want:?}; the candidate set is shadowed or incomplete (F60)",
                    family.prefix(),
                    vppgen::WAN_DEFAULT_SOURCE
                ));
            }
        }
        Ok(())
    }

    fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
        self.transport.interfaces().map_err(String::from)
    }

    fn af_packet_dump(&mut self) -> Result<Vec<vppgen::AfPacketInterface>, String> {
        // af_packet_dump has no body fields after the
        // standard header (the pinned
        // plugins/af_packet.api.json); the details rows
        // carry sw_if_index + host_if_name[64]. A
        // missing message means the plugin is not
        // loaded — name that, it is the operator's fix.
        let rows = self
            .client
            .dump("af_packet_dump", "af_packet_details", &[])
            .map_err(|err| {
                format!(
                    "af_packet_dump failed ({err}); is af_packet_plugin.so \
                     enabled in the VPP startup configuration?"
                )
            })?;
        rows.iter()
            .map(|row| vppgen::af_packet_details_parse(row))
            .collect()
    }
}

impl ProdVppApiOps {
    /// The plugin's current actions array, by index.
    fn lannat_dump_actions(&mut self) -> Result<Vec<vppgen::LanNatAction>, String> {
        let rows = self
            .client
            .dump(
                "reflexion_lannat_action_dump",
                "reflexion_lannat_action_details",
                &[],
            )
            .map_err(|err| err.to_string())?;
        let mut actions: Vec<vppgen::LanNatAction> = Vec::new();
        for row in &rows {
            let (index, action) = vppgen::lannat_action_details_parse(row)?;
            let slot = index as usize;
            if actions.len() <= slot {
                actions.resize(slot + 1, vppgen::LanNatAction::default());
            }
            actions[slot] = action;
        }
        Ok(actions)
    }

    /// The plugin's current per-interface match lists:
    /// `sw_if_index -> (input, output)`.
    fn lannat_dump_attaches(&mut self) -> Result<LanNatAttachMap, String> {
        let rows = self
            .client
            .dump(
                "reflexion_lannat_attach_dump",
                "reflexion_lannat_attach_details",
                &[],
            )
            .map_err(|err| err.to_string())?;
        let mut map: LanNatAttachMap = BTreeMap::new();
        for row in &rows {
            let (index, is_input, entry) = vppgen::lannat_attach_details_parse(row)?;
            let slot = map.entry(index).or_default();
            if is_input {
                slot.0.push(entry);
            } else {
                slot.1.push(entry);
            }
        }
        Ok(map)
    }
}

/// One interface's LAN NAT match lists: `(input,
/// output)`.
type LanNatLists = (Vec<vppgen::LanNatMatch>, Vec<vppgen::LanNatMatch>);

/// Per-interface LAN NAT match lists keyed by
/// `sw_if_index`.
type LanNatAttachMap = BTreeMap<u32, LanNatLists>;

/// Per-interface LAN NAT match lists keyed by interface
/// name (before index resolution).
type LanNatNamedLists = Vec<(String, Vec<vppgen::LanNatMatch>, Vec<vppgen::LanNatMatch>)>;

/// The desired reflexion-lannat state for a plan's LAN
/// NAT rules, in the fork's shape: two actions per rule
/// (forward at `2k`, return at `2k+1`), the forward match
/// an input match on the rule's LAN interface, the return
/// match an output match on the shared loopback. Returns
/// the actions array and the per-interface lists keyed by
/// interface *name* (index resolution is the caller's).
///
/// The return action follows the fork's construction
/// exactly, including its quirk: its addresses are the
/// *match* prefixes, but its prefix lengths are the
/// *action* prefixes' lengths.
fn lannat_desired_state(
    rules: &[LanNatRule],
    loopback: Option<&str>,
) -> Result<(Vec<vppgen::LanNatAction>, LanNatNamedLists), String> {
    use vppgen::{LanNatAction, LanNatMatch, LanNatPrefix};
    let wildcard = LanNatPrefix {
        address: [0, 0, 0, 0],
        len: 0,
    };
    let mut actions: Vec<LanNatAction> = Vec::new();
    let mut by_name: LanNatNamedLists = Vec::new();
    let entry_for = |by_name: &mut LanNatNamedLists, name: &str| -> usize {
        match by_name.iter().position(|(n, _, _)| n == name) {
            Some(pos) => pos,
            None => {
                by_name.push((name.to_string(), Vec::new(), Vec::new()));
                by_name.len() - 1
            }
        }
    };
    for rule in rules {
        let src_match = LanNatPrefix::parse(&rule.src_match)?;
        let src_action = LanNatPrefix::parse(&rule.src_action)?;
        let dst_match = rule
            .dst_match
            .as_deref()
            .map(LanNatPrefix::parse)
            .transpose()?;
        let dst_action = rule
            .dst_action
            .as_deref()
            .map(LanNatPrefix::parse)
            .transpose()?;
        if dst_match.is_some() != dst_action.is_some() {
            return Err("lan-nat: a rule with only half a destination part".into());
        }
        let loopback = loopback.ok_or_else(|| {
            "lan-nat: the plan creates no LAN NAT loopback \
             (no `set interface ip address <name> 169.254.0.1/32` vpp_cli line)"
                .to_string()
        })?;

        let fwd_index = actions.len() as u32;
        actions.push(LanNatAction {
            nat_src: Some(src_action),
            nat_dst: dst_action,
        });
        let ret_index = actions.len() as u32;
        actions.push(LanNatAction {
            nat_src: match (dst_match, dst_action) {
                (Some(m), Some(a)) => Some(LanNatPrefix {
                    address: m.address,
                    len: a.len,
                }),
                _ => None,
            },
            nat_dst: Some(LanNatPrefix {
                address: src_match.address,
                len: src_action.len,
            }),
        });

        let fwd_match = LanNatMatch {
            src: src_match,
            dst: dst_match.unwrap_or(wildcard),
            action_index: fwd_index,
        };
        let ret_match = LanNatMatch {
            src: dst_action.unwrap_or(wildcard),
            dst: src_action,
            action_index: ret_index,
        };
        let pos = entry_for(&mut by_name, &rule.interface);
        by_name[pos].1.push(fwd_match);
        let pos = entry_for(&mut by_name, loopback);
        by_name[pos].2.push(ret_match);
    }
    Ok((actions, by_name))
}

/// One call of a LAN NAT convergence, in execution
/// order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LanNatCall {
    /// Detach one interface's matches.
    Detach(u32),
    /// Replace the actions array (an empty vec is the
    /// clear-all delete).
    SetActions(Vec<vppgen::LanNatAction>),
    /// Attach (replace) one interface's match lists.
    Attach {
        /// The interface index.
        sw_if_index: u32,
        /// The input matches.
        input: Vec<vppgen::LanNatMatch>,
        /// The output matches.
        output: Vec<vppgen::LanNatMatch>,
    },
}

/// The calls that converge the plugin from the dumped
/// current state to the desired state. When the actions
/// array changes, every attach is rebuilt (indexes may
/// have shifted); when it does not, only the interfaces
/// whose lists differ are touched. Identical states plan
/// no calls, so a convergent re-apply is a no-op beyond
/// the two dumps.
fn lannat_converge_plan(
    current_actions: &[vppgen::LanNatAction],
    current: &LanNatAttachMap,
    desired_actions: &[vppgen::LanNatAction],
    desired: &LanNatAttachMap,
) -> Vec<LanNatCall> {
    let mut calls = Vec::new();
    if current_actions != desired_actions {
        for index in current.keys() {
            calls.push(LanNatCall::Detach(*index));
        }
        calls.push(LanNatCall::SetActions(desired_actions.to_vec()));
        for (index, (input, output)) in desired {
            calls.push(LanNatCall::Attach {
                sw_if_index: *index,
                input: input.clone(),
                output: output.clone(),
            });
        }
        return calls;
    }
    for index in current.keys() {
        if !desired.contains_key(index) {
            calls.push(LanNatCall::Detach(*index));
        }
    }
    for (index, lists) in desired {
        if current.get(index) != Some(lists) {
            calls.push(LanNatCall::Attach {
                sw_if_index: *index,
                input: lists.0.clone(),
                output: lists.1.clone(),
            });
        }
    }
    calls
}

/// A test [`VppApiOps`]: records every dispatched
/// operation as a descriptive string, serves a canned
/// interface dump, and can be told to fail operations
/// whose description contains a substring.
#[derive(Debug)]
pub struct FakeVppApiOps {
    /// Every dispatched operation, in order.
    pub calls: Vec<String>,
    /// The canned `sw_interface_dump` result.
    pub dump_result: Result<Vec<(u32, String)>, String>,
    /// Scripted `sw_interface_dump` results, consumed
    /// one per dump before `dump_result` answers
    /// (finding F53: the startup-config race, where
    /// the API socket answers before the interfaces
    /// exist, is a sequence, not a single result).
    pub dump_script: VecDeque<Result<Vec<(u32, String)>, String>>,
    /// Whether the LAN-NAT plugin reports as loaded
    /// (F6 preflight); not recorded in `calls`, like the
    /// production probe sends no plugin message.
    pub lan_nat_present: bool,
    /// Whether the reflexion-dscp-mark node reports
    /// as loaded (F41 preflight); not recorded in
    /// `calls`, like the production probe.
    pub dscp_mark_present: bool,
    /// Whether the reflexion-local-control node
    /// reports as loaded (F46 preflight); not
    /// recorded in `calls`, like the production
    /// probe.
    pub local_control_present: bool,
    /// The canned `af_packet_dump` result (ED-18a
    /// step 2).
    pub af_packet_result: Result<Vec<vppgen::AfPacketInterface>, String>,
    /// The IKEv2 profiles the fake dataplane holds
    /// (F42 convergence): `ikev2` add/delete maintain
    /// it, `ikev2_profile_names` reports it. Seed with
    /// `with_ikev2_profiles` for residue fixtures.
    pub ikev2_profiles: Vec<String>,
    fail_on: Option<String>,
    fail_message: Option<String>,
    next_acl: u32,
}

impl Default for FakeVppApiOps {
    fn default() -> Self {
        FakeVppApiOps {
            calls: Vec::new(),
            dump_result: Ok(Vec::new()),
            dump_script: VecDeque::new(),
            lan_nat_present: true,
            dscp_mark_present: true,
            local_control_present: true,
            af_packet_result: Ok(Vec::new()),
            ikev2_profiles: Vec::new(),
            fail_on: None,
            fail_message: None,
            next_acl: 0,
        }
    }
}

impl FakeVppApiOps {
    /// Ops whose every call fails with `needle` in its
    /// description (builder form).
    pub fn failing(mut self, needle: &str) -> Self {
        self.fail_on = Some(needle.to_string());
        self
    }

    /// Ops failing calls whose description contains
    /// `needle` with exactly `message` (builder form;
    /// the absent-VPP connection-refused shape, F29).
    pub fn failing_with(mut self, needle: &str, message: &str) -> Self {
        self.fail_on = Some(needle.to_string());
        self.fail_message = Some(message.to_string());
        self
    }

    /// Ops whose dataplane already holds these IKEv2
    /// profiles (builder form, F42 residue fixtures).
    pub fn with_ikev2_profiles(mut self, profiles: &[&str]) -> Self {
        self.ikev2_profiles = profiles.iter().map(|name| name.to_string()).collect();
        self
    }

    /// Ops whose `sw_interface_dump` answers these
    /// results in order, then `dump_result` (builder
    /// form, F53 readiness fixtures).
    pub fn with_dump_script(mut self, script: Vec<Result<Vec<(u32, String)>, String>>) -> Self {
        self.dump_script = script.into();
        self
    }

    /// Ops reporting the LAN-NAT plugin as not loaded
    /// (builder form, F6).
    pub fn without_lan_nat_plugin(mut self) -> Self {
        self.lan_nat_present = false;
        self
    }

    /// Ops reporting the reflexion-dscp-mark node as
    /// not loaded (builder form, F41).
    pub fn without_dscp_mark_plugin(mut self) -> Self {
        self.dscp_mark_present = false;
        self
    }

    /// Ops reporting the reflexion-local-control
    /// node as not loaded (builder form, F46).
    pub fn without_local_control_plugin(mut self) -> Self {
        self.local_control_present = false;
        self
    }

    fn record(&mut self, what: String) -> Result<(), String> {
        self.calls.push(what.clone());
        if let Some(needle) = &self.fail_on {
            if what.contains(needle.as_str()) {
                return Err(self
                    .fail_message
                    .clone()
                    .unwrap_or_else(|| format!("fake vpp failure injected for `{needle}`")));
            }
        }
        Ok(())
    }
}

impl VppApiOps for FakeVppApiOps {
    fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
        self.record(format!("acl_replace {tag} rules={}", rules.len()))?;
        let index = self.next_acl;
        self.next_acl += 1;
        Ok(index)
    }

    fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
        self.record(format!("acl_apply {interface} {tag}"))
    }

    fn acl_detach(&mut self, interface: &str, tag: &str) -> Result<(), String> {
        self.record(format!("acl_detach {interface} {tag}"))
    }

    fn acl_delete(&mut self, tag: &str) -> Result<(), String> {
        self.record(format!("acl_delete {tag}"))
    }

    fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
        self.record(format!(
            "nat44_interface_feature {} {}",
            feature.interface, feature.direction
        ))
    }

    fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
        self.record(format!(
            "nat44_static_mapping proto={:?} external={} local={}",
            mapping.proto, mapping.external, mapping.local
        ))
    }

    fn nat44_interface_feature_delete(&mut self, feature: &Nat44Feature) -> Result<(), String> {
        self.record(format!(
            "nat44_interface_feature_delete {} {}",
            feature.interface, feature.direction
        ))
    }

    fn nat44_static_mapping_delete(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
        self.record(format!(
            "nat44_static_mapping_delete proto={:?} external={} local={}",
            mapping.proto, mapping.external, mapping.local
        ))
    }

    fn nat44_output_interface(&mut self, interface: &str) -> Result<(), String> {
        self.record(format!("nat44_output_interface {interface}"))
    }
    fn nat44_output_interface_delete(&mut self, interface: &str) -> Result<(), String> {
        self.record(format!("nat44_output_interface_delete {interface}"))
    }
    fn nat44_interface_address(&mut self, interface: &str) -> Result<(), String> {
        self.record(format!("nat44_interface_address {interface}"))
    }

    fn nat44_interface_address_delete(&mut self, interface: &str) -> Result<(), String> {
        self.record(format!("nat44_interface_address_delete {interface}"))
    }

    fn nat44_identity_mapping(&mut self, identity: &Nat44Identity) -> Result<(), String> {
        self.record(match identity {
            Nat44Identity::Interface {
                interface,
                proto,
                port,
            } => format!("nat44_identity_mapping {interface} proto={proto} port={port}"),
            Nat44Identity::Address { address } => {
                format!("nat44_identity_mapping address {address}")
            }
        })
    }

    fn nat44_identity_mapping_delete(&mut self, identity: &Nat44Identity) -> Result<(), String> {
        self.record(match identity {
            Nat44Identity::Interface {
                interface,
                proto,
                port,
            } => format!("nat44_identity_mapping_delete {interface} proto={proto} port={port}"),
            Nat44Identity::Address { address } => {
                format!("nat44_identity_mapping_delete address {address}")
            }
        })
    }

    fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
        self.record(format!("ikev2 {op:?}"))?;
        match op {
            Ikev2Op::AddProfile(name) => {
                if !self.ikev2_profiles.contains(name) {
                    self.ikev2_profiles.push(name.clone());
                }
            }
            Ikev2Op::DelProfile(name) => {
                self.ikev2_profiles.retain(|held| held != name);
            }
            _ => {}
        }
        Ok(())
    }

    fn ikev2_profile_names(&mut self) -> Result<Vec<String>, String> {
        // Not recorded in `calls`, like the production
        // dump is a read: call-sequence assertions stay
        // about programming operations.
        Ok(self.ikev2_profiles.clone())
    }

    fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
        self.record(format!(
            "vrrp_vr {} vr-id={} virtual-ip={}",
            vr.interface, vr.vr_id, vr.virtual_ip
        ))
    }

    fn vrrp_vr_delete(&mut self, vr: &VrrpVr) -> Result<(), String> {
        self.record(format!(
            "vrrp_vr_delete {} vr-id={} virtual-ip={}",
            vr.interface, vr.vr_id, vr.virtual_ip
        ))
    }

    fn lan_nat_converge(
        &mut self,
        rules: &[LanNatRule],
        loopback: Option<&str>,
    ) -> Result<(), String> {
        self.record(format!(
            "lan_nat_converge rules={} loopback={}",
            rules.len(),
            loopback.unwrap_or("-")
        ))
    }

    fn lan_nat_plugin_present(&mut self) -> Result<bool, String> {
        Ok(self.lan_nat_present)
    }

    fn dscp_mark_plugin_present(&mut self) -> Result<bool, String> {
        Ok(self.dscp_mark_present)
    }

    fn local_control_plugin_present(&mut self) -> Result<bool, String> {
        Ok(self.local_control_present)
    }

    fn local_control_converge(&mut self, interfaces: &[String]) -> Result<(), String> {
        self.record(format!(
            "local_control_converge ifaces={}",
            interfaces.join(",")
        ))
    }

    fn qos_converge(
        &mut self,
        traffic_map: &[(String, String, String)],
        policies: &[QosPolicyIface],
    ) -> Result<(), String> {
        let ifaces: Vec<&str> = policies
            .iter()
            .map(|policy| policy.interface.as_str())
            .collect();
        self.record(format!(
            "qos_converge traffic-map={} policies={} ifaces={}",
            traffic_map.len(),
            policies.len(),
            ifaces.join(",")
        ))
    }

    fn appid_converge(
        &mut self,
        apps: &[AppIdApp],
        attaches: &[String],
        policies: &[QosPolicyIface],
    ) -> Result<(), String> {
        let classified: Vec<&str> = policies
            .iter()
            .filter(|policy| policy.classification_attached)
            .map(|policy| policy.interface.as_str())
            .collect();
        self.record(format!(
            "appid_converge apps={} attaches={} policies={} classified={}",
            apps.len(),
            attaches.len(),
            policies.len(),
            classified.join(",")
        ))
    }

    fn default_route_converge(
        &mut self,
        paths: &[crate::defaultroute::VppPath],
    ) -> Result<(), String> {
        let rows: Vec<String> = paths
            .iter()
            .map(|path| {
                format!(
                    "{} via {} {} pref {}",
                    path.family.prefix(),
                    path.nexthop.as_deref().unwrap_or("-"),
                    path.interface,
                    path.preference
                )
            })
            .collect();
        self.record(format!("default_route_converge [{}]", rows.join("; ")))
    }

    fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
        self.calls.push("sw_interface_dump".to_string());
        match self.dump_script.pop_front() {
            Some(result) => result,
            None => self.dump_result.clone(),
        }
    }

    fn af_packet_dump(&mut self) -> Result<Vec<vppgen::AfPacketInterface>, String> {
        self.calls.push("af_packet_dump".to_string());
        self.af_packet_result.clone()
    }
}

// ----------------------------------------------------------------
// Configuration and the name book.
// ----------------------------------------------------------------

/// Every environment fact the real target needs, as a
/// field with the production default, so tests (and
/// non-standard installs) can point the target elsewhere.
#[derive(Debug, Clone)]
pub struct TargetConfig {
    /// The VPP CLI socket (`vppctl -s`).
    pub vpp_cli_socket: PathBuf,
    /// The VPP binary-API socket.
    pub vpp_api_socket: PathBuf,
    /// The `vppctl` binary.
    pub vppctl: PathBuf,
    /// The `vtysh` binary (FRR).
    pub vtysh: PathBuf,
    /// The `vtyctl` binary (zebra-rs).
    pub vtyctl: PathBuf,
    /// Where `host_config` is written (the ISC dhcpd
    /// configuration on the original edge).
    pub host_config_path: PathBuf,
    /// The systemd unit reloaded after a `host_config`
    /// write, when installed.
    pub host_config_unit: String,
    /// The agent state directory (staging files, the
    /// name book, the file record).
    pub state_dir: PathBuf,
    /// The `swanctl` binary (strongSwan): loads the
    /// IKEv2 configuration the plan's host files carry
    /// and terminates removed connections (ED-10).
    pub swanctl: PathBuf,
    /// The swanctl include file the agent manages; the
    /// translator renders it into the plan's
    /// `host_files` under this path (ED-10).
    pub swanctl_config_path: PathBuf,
    /// The management interface (F5): dataplane routes
    /// must never resolve via it. `None` detects it from
    /// the default route before the first apply that
    /// needs it and persists the detection; the Ansible
    /// unit passes `edge_mgmt_interface` through
    /// `REFLEXION_MANAGEMENT_INTERFACE` when designated.
    pub management_interface: Option<String>,
    /// Explicit operator `dev_id -> interface name`
    /// mappings (finding F11), from
    /// `REFLEXION_INTERFACE_MAP`. The documented way to
    /// bind a registered dev_id to an interface the
    /// inventory cannot derive a dev_id for — lab veth
    /// pairs (`p6-*`) above all. Seeded into the name
    /// book at construction as manual records; a mapping
    /// naming the management interface is refused.
    pub interface_map: Vec<(String, String)>,
    /// The kernel-owned WAN netdevs of the ED-18a
    /// hybrid plane (`edge_af_packet_wan_interfaces`,
    /// passed by the Ansible unit as
    /// `REFLEXION_AF_PACKET_WAN_INTERFACES`; design
    /// section 4.2). Empty on every other data plane.
    /// Name resolution and the apply-time pre-flight
    /// cross-check this list against the applied
    /// configuration; on the hybrid plane an empty list
    /// refuses the apply.
    pub af_packet_wan_interfaces: Vec<String>,
    /// The kernel-owned host netdevs of the AF_XDP
    /// plane (`edge_af_xdp_interfaces`, passed by the
    /// Ansible unit as `REFLEXION_AF_XDP_INTERFACES`;
    /// finding F18). Empty on every other data plane.
    /// The agent re-asserts these netdevs
    /// administratively up on every apply: the kernel
    /// keeps owning them, nothing else brings them up,
    /// and a link left down silently blackholes the
    /// plane (XDP attached, VPP transmit failing).
    pub af_xdp_interfaces: Vec<String>,
    /// The sysfs net class root kernel counter reads
    /// (F7) and inventory probes use.
    pub sys_class_net: PathBuf,
    /// How long a vtysh invocation that answers
    /// `failed to connect to any daemons` is retried
    /// before the apply fails by name (finding F44):
    /// the distro FRR unit's watchdog (1min, not set by
    /// this deployment) SIGABRTs a hung zebra and
    /// systemd restarts it, and an apply landing in
    /// that window must ride out the restart instead
    /// of leaving the tunnel half-installed behind a
    /// 502. The budget covers the watchdog period
    /// plus a restart; it is not a general vtysh
    /// timeout — other failures stay immediate.
    pub frr_unavailable_budget: std::time::Duration,
    /// Delay between F44 vtysh retries.
    pub frr_retry_interval: std::time::Duration,
    /// How long the post-apply FIB readback waits for
    /// the plan's static routes to appear in the VPP
    /// FIB through linux-cp before failing by name
    /// (finding F44): after an FRR restart the routes
    /// returned only by the second apply, so a single
    /// apply returning success proved nothing about
    /// the FIB. Routes still missing at one-third and
    /// two-thirds of the budget are re-asserted in
    /// FRR within the same apply (finding F56).
    pub fib_converge_budget: std::time::Duration,
    /// Delay between FIB readback polls.
    pub fib_poll_interval: std::time::Duration,
    /// How long an apply waits for the plan's
    /// physical interfaces to appear in VPP's
    /// `sw_interface_dump` before failing by name
    /// with nothing applied (finding F53): the VPP
    /// binary-API socket answers before the
    /// startup-config exec creates the AF-XDP
    /// interfaces (a ~7s window measured against
    /// the pinned VPP), so a first apply or restore
    /// racing a VPP restart programmed against
    /// interfaces that did not exist yet -- the
    /// `set interface ...` lines silently no-opped
    /// as unknown-interface and `lcp create`
    /// hard-failed as unknown input behind a 502.
    /// The budget covers the measured window with
    /// margin, like the F44 budgets; it is not a
    /// general VPP timeout -- once every interface
    /// is present the apply proceeds at once, and a
    /// plan naming no VPP physical interface never
    /// waits at all.
    pub interface_ready_budget: std::time::Duration,
    /// Delay between F53 interface-readiness polls.
    pub interface_ready_poll_interval: std::time::Duration,
    /// The `nmcli` binary (AG-11): invoked only when a
    /// plan designates NetworkManager bring-up for a
    /// kernel-owned LTE/WiFi interface (or a recorded
    /// connection must retract); otherwise never run, so
    /// NetworkManager is not a dependency of other
    /// configurations.
    pub nmcli: PathBuf,
}

impl Default for TargetConfig {
    fn default() -> Self {
        TargetConfig {
            vpp_cli_socket: PathBuf::from("/run/vpp/cli.sock"),
            vpp_api_socket: PathBuf::from("/run/vpp/api.sock"),
            vppctl: PathBuf::from("vppctl"),
            vtysh: PathBuf::from("vtysh"),
            vtyctl: PathBuf::from("vtyctl"),
            host_config_path: PathBuf::from("/etc/dhcp/dhcpd.conf"),
            host_config_unit: "isc-dhcp-server".to_string(),
            state_dir: PathBuf::from("/var/lib/reflexion-agent"),
            swanctl: PathBuf::from("swanctl"),
            swanctl_config_path: PathBuf::from(SWANCTL_CONF_PATH),
            management_interface: None,
            interface_map: Vec::new(),
            af_packet_wan_interfaces: Vec::new(),
            af_xdp_interfaces: Vec::new(),
            sys_class_net: PathBuf::from("/sys/class/net"),
            nmcli: PathBuf::from("nmcli"),
            frr_unavailable_budget: std::time::Duration::from_secs(90),
            frr_retry_interval: std::time::Duration::from_secs(2),
            fib_converge_budget: std::time::Duration::from_secs(30),
            fib_poll_interval: std::time::Duration::from_secs(1),
            interface_ready_budget: std::time::Duration::from_secs(30),
            interface_ready_poll_interval: std::time::Duration::from_millis(500),
        }
    }
}

/// The outcome of name-book validation against a
/// plane's evidence: dropped `(dev_id, name)` pairs
/// and converted `(dev_id, old, new)` triples
/// (finding F90).
type NameBookValidation = (Vec<(String, String)>, Vec<(String, String, String)>);

/// The agent's own interface records (design 11.5):
/// `dev_id <-> name` and `name -> sw_if_index`, persisted
/// in the state directory as `name-book.json`. Populated
/// from agent-registered interfaces and from live dumps;
/// never derived from host naming conventions.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct NameBook {
    /// Backend `dev_id` -> VPP interface name.
    pub records: HashMap<String, String>,
    /// VPP interface name -> `sw_if_index`.
    pub indexes: HashMap<String, u32>,
    /// Backend `dev_id` -> physical kernel netdev name
    /// for the ED-18a hybrid plane's WAN ports
    /// (step 2): the middle link of the resolution
    /// chain, persisted so later steps (HTB rendering
    /// on the physical name, the watchdog) read the
    /// recorded correspondence instead of re-deriving
    /// it. Absent in books written before patch 102.
    #[serde(default)]
    pub physical: HashMap<String, String>,
    /// Backend `dev_id` -> the data plane the
    /// record was proven on (the `--dataplane`
    /// spelling, finding F90): records are not plane-scoped in
    /// `records` itself, so the F29 residue drop
    /// judged a record purely by whether the current
    /// plane's evidence listed it -- and a VPP
    /// restart's momentarily empty/incomplete
    /// interface dump dropped same-plane `pci:`
    /// records, after which resolution fell back to
    /// the placeholder and every watchdog recovery
    /// apply failed `lcp create pci-...` unknown
    /// input with the interfaces down (tranche 41).
    /// A record proven on the current data plane
    /// is kept through an unproven dump; a record
    /// proven on another data plane is the F29
    /// residue and drops. Absent in books written
    /// before patch 237 (legacy records keep the
    /// evidence rule, with an empty-evidence guard).
    #[serde(default)]
    pub families: HashMap<String, String>,
}

impl NameBook {
    fn load(state_dir: &Path) -> Self {
        let path = state_dir.join("name-book.json");
        let Ok(text) = fs::read_to_string(&path) else {
            return NameBook::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn save(&self, state_dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self)
            .map_err(|err| format!("cannot serialize the name book: {err}"))?;
        staged_write(&state_dir.join("name-book.json"), text.as_bytes())
    }

    /// Seeds `dev_id -> kernel name` records from the live
    /// host inventory for the requested dev_ids (Phase 6
    /// finding F1: tranche 1 needed manual name-book seeding
    /// before the kernel plane could address real NICs).
    /// Kernel-family planes only — on VPP planes the kernel
    /// name is not the VPP name and must never be recorded.
    /// An existing record is never overwritten (finding
    /// F11): a manual or explicitly mapped record — the lab
    /// `pci:… -> p6-…` seed above all — must survive the
    /// real NICs being kernel-visible under the same
    /// dev_ids. Returns whether the book changed.
    fn seed_from_inventory(
        &mut self,
        inventory: &[(String, String)],
        dev_ids: &[String],
        family: &str,
    ) -> bool {
        let mut changed = false;
        for (dev_id, name) in inventory {
            if dev_ids.iter().any(|wanted| wanted == dev_id) && !self.records.contains_key(dev_id) {
                self.records.insert(dev_id.clone(), name.clone());
                self.families.insert(dev_id.clone(), family.to_string());
                changed = true;
            }
        }
        changed
    }

    /// Seeds explicit operator mappings
    /// (`REFLEXION_INTERFACE_MAP`, finding F11) as manual
    /// records. A mapping naming the management interface
    /// is refused — dataplane configuration must never
    /// resolve onto it — and reported in the returned
    /// refusals. Returns whether the book changed.
    fn seed_explicit_map(
        &mut self,
        map: &[(String, String)],
        management: Option<&str>,
    ) -> (bool, Vec<String>) {
        let mut changed = false;
        let mut refused = Vec::new();
        for (dev_id, name) in map {
            // F32: a key that is not in lookup form
            // (`pci:0000:00:08.00`) can never match a
            // registered dev_id; normalize the forms
            // that have an unambiguous lookup form and
            // refuse the rest instead of seeding a
            // silently inert record. `parse_interface_map`
            // already normalizes the operator surface;
            // this covers programmatically built maps.
            let dev_id = match normalize_interface_map_key(dev_id) {
                Ok(normalized) => normalized,
                Err(why) => {
                    refused.push(format!("interface map {dev_id}={name} refused: {why}"));
                    continue;
                }
            };
            if management == Some(name.as_str()) {
                refused.push(format!(
                    "interface map {dev_id}={name} refused: {name} is the \
                     management interface"
                ));
                continue;
            }
            if self.records.get(&dev_id) != Some(name) {
                self.families.remove(&dev_id);
                self.records.insert(dev_id, name.clone());
                changed = true;
            }
        }
        (changed, refused)
    }

    /// Drops records for `dev_ids` whose name the
    /// current plane's evidence does not prove (F29):
    /// on kernel-family planes the evidence is the
    /// host inventory's netdev names, on VPP planes
    /// the live interface dump. Records are not
    /// plane-scoped in `records` itself, so without
    /// this a VPP name persisted before a plane
    /// switch (`p6-wan-a/1`) resolved as a kernel
    /// netdev name afterwards -- tranche 8 needed
    /// manual name-book surgery -- and a kernel name
    /// likewise resolved as a VPP name on the way
    /// back. An explicit operator mapping for the
    /// same `dev_id` is exempt: it is the operator's
    /// current provisioning statement (F11),
    /// re-seeded at every construction, and the lab
    /// veth it names may not be in the inventory
    /// evidence.
    ///
    /// Finding F90 narrows the drop: a record proven
    /// on the current data plane (`families`, the
    /// `--dataplane` spelling -- af-packet host names
    /// and DPDK names differ within the VPP family,
    /// so family granularity would keep residue
    /// across that switch) is
    /// never dropped for absence from one dump -- a
    /// VPP restart's dump is empty or incomplete
    /// until the startup exec recreates the
    /// interfaces, and tranche 41's watchdog
    /// recovery dropped the same-plane `pci:`
    /// records that way, after which placeholder
    /// resolution wedged every recovery apply. A
    /// record proven on another data plane is exactly
    /// the F29 residue and drops. A legacy record
    /// with no family keeps the evidence rule, but
    /// evidence that proves nothing beyond the
    /// always-present loopback (`local0` / `lo`) is
    /// an empty dump, not proof of residue, and
    /// drops nothing. A proven record's family is
    /// (re)stamped here, so legacy records gain
    /// their family the first time a dump proves
    /// them.
    ///
    /// Finding F90's plane-switch face (tranche 42):
    /// dropping the other-plane record is not
    /// enough when nothing re-seeds it. A
    /// cradle/kernel record (`p6-wan-a`, the host
    /// netdev name) dropped at AF-XDP startup left
    /// placeholder resolution (`pci-0000-00-08-00`)
    /// and every apply wedged at `lcp create`
    /// unknown input, three times, until manual
    /// name-book surgery restored the VPP form.
    /// The AF-XDP VPP name is `<netdev>/<instance>`
    /// (the carrier feed's list form), so when the
    /// current evidence proves exactly one such
    /// counterpart -- `p6-wan-a/1` in the VPP dump
    /// for a kernel record, `p6-wan-a` in the host
    /// inventory for a VPP record -- the record
    /// converts to it and gains the current family
    /// stamp instead of dropping. An ambiguous or
    /// absent counterpart keeps the drop: guessing
    /// an instance would resolve onto the wrong
    /// interface. Conversion runs before the
    /// explicit-map exemption, because an explicit
    /// map written in the other plane's form is
    /// exactly the record that must convert (it
    /// re-seeds at construction and converts again
    /// here, convergently). Returns the dropped
    /// `(dev_id, name)` pairs and the converted
    /// `(dev_id, old, new)` triples for the
    /// caller's log.
    fn drop_unproven_records(
        &mut self,
        dev_ids: &[String],
        proven: &std::collections::HashSet<String>,
        explicit: &[(String, String)],
        family: &str,
    ) -> NameBookValidation {
        let evidence_populated = proven.iter().any(|name| name != "local0" && name != "lo");
        let mut dropped = Vec::new();
        let mut converted = Vec::new();
        for dev_id in dev_ids {
            let Some(name) = self.records.get(dev_id).cloned() else {
                continue;
            };
            if proven.contains(&name) {
                self.families.insert(dev_id.clone(), family.to_string());
                continue;
            }
            // F90 plane-switch conversion: exactly
            // one proven counterpart in the other
            // plane's form (`<netdev>/<instance>`
            // against `<netdev>`).
            let counterpart = {
                let mut candidates: Vec<&String> = proven
                    .iter()
                    .filter(|candidate| {
                        candidate
                            .strip_prefix(name.as_str())
                            .and_then(|rest| rest.strip_prefix('/'))
                            .is_some_and(|instance| {
                                !instance.is_empty()
                                    && instance.chars().all(|ch| ch.is_ascii_digit())
                            })
                            || name.rsplit_once('/').is_some_and(|(prefix, instance)| {
                                prefix == candidate.as_str()
                                    && !instance.is_empty()
                                    && instance.chars().all(|ch| ch.is_ascii_digit())
                            })
                    })
                    .collect();
                candidates.sort();
                candidates.dedup();
                match candidates.as_slice() {
                    [only] => Some((*only).clone()),
                    _ => None,
                }
            };
            if let Some(new_name) = counterpart {
                self.records.insert(dev_id.clone(), new_name.clone());
                self.families.insert(dev_id.clone(), family.to_string());
                converted.push((dev_id.clone(), name, new_name));
                continue;
            }
            if explicit.iter().any(|(mapped_id, mapped_name)| {
                // F32: compare in lookup form, so a
                // bare-PCI explicit key still exempts
                // the record it seeded.
                normalize_interface_map_key(mapped_id).as_deref() == Ok(dev_id.as_str())
                    && mapped_name == &name
            }) {
                continue;
            }
            match self.families.get(dev_id).map(String::as_str) {
                Some(proven_family) if proven_family == family => continue,
                Some(_) => {}
                None if !evidence_populated => continue,
                None => {}
            }
            dropped.push((dev_id.clone(), name));
        }
        for (dev_id, _) in &dropped {
            self.records.remove(dev_id);
            self.families.remove(dev_id);
        }
        (dropped, converted)
    }
}

/// The host netdevs a link-up re-assert may touch
/// (finding F18): exactly the plane's explicit list,
/// de-duplicated in list order, and nothing else — the
/// mechanism never enumerates host interfaces. The
/// management interface, `lo` and `tailscale0` are
/// refused by name even when listed: a configuration
/// error there must fail the apply loudly, never put
/// the management path under dataplane control.
/// `label` names the list (`AF_XDP`, `af-packet WAN`)
/// in every refusal. Selection is all-or-nothing: one
/// refused entry means no netdev is touched.
fn host_netdev_up_targets(
    listed: &[String],
    management: Option<&str>,
    label: &str,
) -> Result<Vec<String>, String> {
    let mut targets: Vec<String> = Vec::new();
    for name in listed {
        if management == Some(name.as_str()) {
            return Err(format!(
                "{label} interface {name} is the management interface; \
                 refusing to bring it up as a dataplane netdev \
                 (nothing applied)"
            ));
        }
        if name == "lo" || name == "tailscale0" {
            return Err(format!(
                "{label} interface {name} can never be a dataplane \
                 netdev; refusing to touch it (nothing applied)"
            ));
        }
        if !targets.contains(name) {
            targets.push(name.clone());
        }
    }
    Ok(targets)
}

/// One XDP program attachment as `ip -details link
/// show dev <name>` reports it (finding F23): the mode
/// token on the header line (`xdp` driver, `xdpgeneric`,
/// `xdpoffload`, `xdpmulti`) and the `prog/xdp id <n>
/// [name <name>] tag <tag> [jited]` detail line. The
/// no-program shape was measured locally on a veth in a
/// network namespace (iproute2 6.1.0: neither token nor
/// detail line); the attached shapes are the documented
/// iproute2 rendering, also observed live in tranche 4
/// through `bpftool net list` (driver program present
/// before the lab recreate, absent after). The exact
/// program name/tag VPP's AF_XDP plugin installs is not
/// pinned here -- it was not captured live -- so
/// presence is what is proven; naming the expected
/// program is a tranche-19 capture item.
#[derive(Debug, Clone, PartialEq, Eq)]
struct XdpAttachment {
    mode: Option<String>,
    prog_id: Option<u64>,
    prog_name: Option<String>,
    /// The header's ifindex (`3: p6-lan1: ...`), the
    /// join key against `bpftool -j link show` when a
    /// residual program turns out to be held by a
    /// `bpf_link` (finding F90, tranche 43).
    ifindex: Option<u64>,
}

/// Parses the XDP attachment out of `ip -details link
/// show dev <name>` output for `name`. `Ok(None)` is
/// the measured no-program shape; `Err` is output that
/// does not describe `name` at all, which proves
/// nothing either way and must not read as attached.
fn xdp_attachment(text: &str, name: &str) -> Result<Option<XdpAttachment>, String> {
    let mut lines = text.lines();
    let header = lines.next().unwrap_or_default();
    // Header: `3: p6-lan1: <FLAGS> mtu 1500 xdp qdisc
    // ...` (a veth peer renders `p6-lan1@if2:`).
    let described = header
        .split_whitespace()
        .nth(1)
        .map(|field| field.trim_end_matches(':'))
        .map(|field| field.split('@').next().unwrap_or(field));
    if described != Some(name) {
        return Err(format!(
            "`ip -details link show dev {name}` output does not describe {name}: {header:?}"
        ));
    }
    let mode = header
        .split_whitespace()
        .find(|token| matches!(*token, "xdp" | "xdpgeneric" | "xdpoffload" | "xdpmulti"))
        .map(str::to_string);
    let ifindex = header
        .split_whitespace()
        .next()
        .and_then(|field| field.trim_end_matches(':').parse::<u64>().ok());
    let mut attachment = XdpAttachment {
        mode,
        prog_id: None,
        prog_name: None,
        ifindex,
    };
    let mut prog_line = false;
    for line in lines {
        let mut tokens = line.split_whitespace().peekable();
        let Some(first) = tokens.next() else { continue };
        if !first.starts_with("prog/xdp") {
            continue;
        }
        prog_line = true;
        if attachment.mode.is_none() {
            // Multi-mode detail lines carry the mode in
            // the suffix (`prog/xdpdrv`, `prog/xdpgeneric`).
            attachment.mode = match first {
                "prog/xdpdrv" => Some("xdp".to_string()),
                "prog/xdpgeneric" => Some("xdpgeneric".to_string()),
                "prog/xdpoffload" => Some("xdpoffload".to_string()),
                _ => None,
            };
        }
        while let Some(token) = tokens.next() {
            match token {
                "id" => {
                    attachment.prog_id = tokens.next().and_then(|value| value.parse().ok());
                }
                "name" => {
                    attachment.prog_name = tokens.next().map(str::to_string);
                }
                _ => {}
            }
        }
    }
    if prog_line || attachment.mode.is_some() {
        Ok(Some(attachment))
    } else {
        Ok(None)
    }
}

/// The `bpf_link` ids holding an XDP program on
/// `name`, out of `bpftool -j link show` (finding
/// F90, tranche 43). The JSON shape is the documented
/// bpftool rendering -- an array of
/// `{"id":16,"type":"xdp","prog_id":2477,
/// "devname":"enp5s0","ifindex":3}` objects (the
/// upstream commit adding XDP link show prints
/// exactly that; a detached link renders
/// `"devname":"(detached)","ifindex":0`). Only
/// `type:"xdp"` entries naming this netdev (by
/// `devname`, or by the ifindex `ip -details`
/// reported for it) are returned: a tcx link on the
/// same netdev (the cradle punt) and XDP links on
/// any other netdev (management included) are never
/// detach candidates. Malformed output, or a
/// matching entry with no usable `id`, is an error:
/// guessing a link id could detach another owner's
/// attachment.
fn xdp_link_ids(text: &str, name: &str, attachment: &XdpAttachment) -> Result<Vec<u64>, String> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|err| format!("`bpftool -j link show` output is not JSON: {err}"))?;
    let entries = value
        .as_array()
        .ok_or_else(|| "`bpftool -j link show` output is not a JSON array".to_string())?;
    let mut ids = Vec::new();
    for entry in entries {
        if entry.get("type").and_then(serde_json::Value::as_str) != Some("xdp") {
            continue;
        }
        let devname = entry.get("devname").and_then(serde_json::Value::as_str);
        let ifindex = entry.get("ifindex").and_then(serde_json::Value::as_u64);
        let on_this_dev = devname == Some(name)
            || (attachment.ifindex.is_some() && ifindex.is_some() && ifindex == attachment.ifindex);
        if !on_this_dev {
            continue;
        }
        let id = entry
            .get("id")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| {
                format!("`bpftool -j link show` XDP entry for {name} carries no link id")
            })?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// Normalizes one explicit interface-map key to the
/// lookup form a registered `dev_id` carries
/// (`pci:0000:00:08.00`, `vlan.10.pci:0000:00:08.00`,
/// `usb:usb1/1-2/1-2:1.0` — the forms the inventory
/// derives and the backend accepts), or explains why
/// the key can never match one (finding F32).
///
/// A bare PCI address (`0000:00:08.00`, the sysfs
/// spelling) gains the `pci:` prefix, PCI hex is
/// lowercased and a one-digit function zero-padded
/// (`pci:0000:00:08.0` -> `pci:0000:00:08.00`), a
/// VLAN key's PCI tail is normalized the same way
/// (bare tail included), and a bare USB path
/// (`usb1/1-2/1-2:1.0`) gains the `usb:` prefix:
/// each of those spellings previously seeded a
/// record no lookup could ever hit, silently.
/// Anything else is refused, so a typo fails loudly
/// at startup instead of misresolving at apply time.
fn normalize_interface_map_key(key: &str) -> Result<String, String> {
    fn pci_tail(tail: &str) -> Option<String> {
        let (address, function) = tail.split_once('.')?;
        let fields: Vec<&str> = address.split(':').collect();
        let hex = |field: &str, lens: &[usize]| {
            lens.contains(&field.len()) && field.chars().all(|c| c.is_ascii_hexdigit())
        };
        let address_ok = match fields.as_slice() {
            [bus, slot] => hex(bus, &[2]) && hex(slot, &[2]),
            [domain, bus, slot] => hex(domain, &[2, 4]) && hex(bus, &[2]) && hex(slot, &[2]),
            _ => false,
        };
        if !address_ok || !hex(function, &[1, 2]) {
            return None;
        }
        let function = u8::from_str_radix(function, 16).ok()?;
        Some(format!("{}.{function:02x}", address.to_ascii_lowercase()))
    }
    let lower = key.to_ascii_lowercase();
    if let Some(tail) = lower.strip_prefix("pci:") {
        if let Some(tail) = pci_tail(tail) {
            return Ok(format!("pci:{tail}"));
        }
    } else if let Some(rest) = lower.strip_prefix("vlan.") {
        if let Some((tag, tail)) = rest.split_once('.') {
            let tail = tail.strip_prefix("pci:").unwrap_or(tail);
            if let (Ok(tag), Some(tail)) = (tag.parse::<u32>(), pci_tail(tail)) {
                if (1..=4094).contains(&tag) {
                    return Ok(format!("vlan.{tag}.pci:{tail}"));
                }
            }
        }
    } else if let Some(rest) = lower.strip_prefix("usb:") {
        if !rest.is_empty() && !rest.chars().any(char::is_whitespace) {
            return Ok(format!("usb:{rest}"));
        }
    } else if let Some(tail) = pci_tail(&lower) {
        return Ok(format!("pci:{tail}"));
    } else if lower.starts_with("usb")
        && lower[3..].starts_with(|c: char| c.is_ascii_digit())
        && lower.contains('/')
        && !lower.chars().any(char::is_whitespace)
    {
        return Ok(format!("usb:{lower}"));
    }
    Err(format!(
        "key {key:?} is not a dev_id in lookup form \
         (pci:DDDD:BB:SS.FF, vlan.<tag>.pci:DDDD:BB:SS.FF or \
         usb:...); it could never match a registered interface"
    ))
}

/// Parses `REFLEXION_INTERFACE_MAP`: comma-separated
/// `dev_id=name` pairs, e.g.
/// `pci:0000:00:08.00=p6-wan-a,pci:0000:00:09.00=p6-lan1`.
///
/// Keys are normalized to lookup form (finding F32:
/// a bare PCI address such as `0000:00:08.00`
/// previously seeded a record no `pci:...` lookup
/// could hit, and the mapping was silently inert
/// until apply rendered a placeholder name). A
/// normalized key is logged as a warning so the
/// operator can fix the spelling; a key with no
/// lookup form, a whitespace-bearing name, or a
/// duplicate key (after normalization) fails loudly
/// at startup.
pub fn parse_interface_map(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut map: Vec<(String, String)> = Vec::new();
    for pair in text
        .split(',')
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
    {
        let (dev_id, name) = pair
            .split_once('=')
            .ok_or_else(|| format!("interface map entry {pair:?} is not dev_id=name"))?;
        let (dev_id, name) = (dev_id.trim(), name.trim());
        if dev_id.is_empty() || name.is_empty() || name.chars().any(char::is_whitespace) {
            return Err(format!("interface map entry {pair:?} is not dev_id=name"));
        }
        let normalized = normalize_interface_map_key(dev_id)
            .map_err(|why| format!("interface map entry {pair:?}: {why}"))?;
        if normalized != dev_id {
            eprintln!(
                "reflexion-agent: interface map key {dev_id} normalized to \
                 {normalized} (F32); write the pci:/usb: lookup form to \
                 silence this warning"
            );
        }
        if map.iter().any(|(seen, _)| seen == &normalized) {
            return Err(format!(
                "interface map entry {pair:?}: {normalized} is mapped twice"
            ));
        }
        map.push((normalized, name.to_string()));
    }
    Ok(map)
}

/// Writes `content` to `path` with the store discipline
/// used across the agent: stage in the same directory,
/// fsync, rename.
fn staged_write(path: &Path, content: &[u8]) -> Result<(), String> {
    staged_write_inner(path, content, None)
}

/// [`staged_write`] with explicit permission bits,
/// applied to the staging file before the rename
/// (ED-10: the swanctl configuration carries PSKs and
/// is written 0600; certificate files are 0644).
pub(crate) fn staged_write_mode(path: &Path, content: &[u8], mode: u32) -> Result<(), String> {
    staged_write_inner(path, content, Some(mode))
}

fn staged_write_inner(path: &Path, content: &[u8], mode: Option<u32>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    let staging = path.with_extension("reflexion-staging");
    let write = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&staging)?;
        if let Some(mode) = mode {
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&staging, path)
    })();
    write.map_err(|err| format!("cannot write {}: {err}", path.display()))
}

/// The real target's record of the host files it has
/// provisioned (ED-10): `host-files.json` in the state
/// directory. Only paths and modes are recorded — the
/// content's source of truth is the applied plan, and
/// convergence compares against the disk — plus the
/// swanctl connection names the provisioned
/// configuration defined, so a removal can terminate
/// the SAs by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HostFilesRecord {
    /// The provisioned files (path + permission bits).
    #[serde(default)]
    files: Vec<HostFileEntry>,
    /// The connection names of the provisioned swanctl
    /// configuration.
    #[serde(default)]
    swanctl_connections: Vec<String>,
}

/// One provisioned host file, as recorded (see
/// [`HostFilesRecord`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HostFileEntry {
    /// Absolute path of the file on the host.
    path: String,
    /// The permission bits it was written with.
    mode: u32,
}

impl HostFilesRecord {
    fn load(state_dir: &Path) -> Result<Self, String> {
        let path = state_dir.join("host-files.json");
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|err| format!("cannot parse {}: {err}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(HostFilesRecord::default())
            }
            Err(err) => Err(format!("cannot read {}: {err}", path.display())),
        }
    }

    fn save(&self, state_dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self)
            .map_err(|err| format!("cannot serialize the host-files record: {err}"))?;
        staged_write(&state_dir.join("host-files.json"), text.as_bytes())
    }
}

/// The connection names a rendered swanctl
/// configuration defines: the depth-1 block names of
/// its `connections` section. The file is
/// agent-generated, so a structural scan of the
/// renderer's own output shape is exact.
fn parse_swanctl_connection_names(content: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_connections = false;
    let mut depth: i32 = 0;
    for line in content.lines() {
        let trimmed = line.trim();
        if !in_connections {
            if trimmed == "connections {" {
                in_connections = true;
                depth = 1;
            }
            continue;
        }
        if depth == 1 {
            if let Some(name) = trimmed.strip_suffix('{') {
                let name = name.trim();
                if !name.is_empty() {
                    names.push(name.to_string());
                }
            }
        }
        depth += trimmed.matches('{').count() as i32 - trimmed.matches('}').count() as i32;
        if depth <= 0 {
            break;
        }
    }
    names
}

/// The machine ids whose local certificate a rendered
/// swanctl configuration names
/// (`certs = local_certificate_<id>.pem` in a local
/// section), in first-seen order.
fn parse_swanctl_local_certificate_ids(content: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("certs = local_certificate_") else {
            continue;
        };
        let Some(id) = rest.strip_suffix(".pem") else {
            continue;
        };
        if !id.is_empty() && !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

// ----------------------------------------------------------------
// The vpp_api line parser.
// ----------------------------------------------------------------

/// One dispatched `vpp_api` operation (ACL definition
/// lines are grouped by the executor, not represented
/// here).
enum ApiOp {
    AclApply { interface: String, tag: String },
    NatFeature(Nat44Feature),
    NatMapping(Nat44Mapping),
    NatInterfaceAddress(String),
    NatOutputInterface(String),
    NatIdentity(Nat44Identity),
    Ikev2(Ikev2Op),
    Vrrp(VrrpVr),
}

/// Whether a plan line belongs to the multilink section
/// (owned by the composed [`MultilinkTarget`]).
/// Whether an IKEv2 profile name is one this agent
/// creates: `tunnel_<id>` (current) or `tunnel-<id>`
/// (pre-patch-118), with a numeric tunnel id. The F42
/// profile convergence deletes only these; any other
/// profile in the dataplane is the operator's.
fn agent_owned_ikev2_profile(name: &str) -> bool {
    let Some(id) = name
        .strip_prefix("tunnel_")
        .or_else(|| name.strip_prefix("tunnel-"))
    else {
        return false;
    };
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_multilink_owned(line: &str) -> bool {
    if line.starts_with("multilink ") {
        return true;
    }
    // `acl ml-*` definition lines, and acl-apply lines
    // applying an ml-* tag, are the multilink policies'
    // classification ACLs.
    if let Some((tag, _)) = AclRule::parse_plan_line(line) {
        return tag.starts_with("ml-");
    }
    let toks: Vec<&str> = line.split_whitespace().collect();
    matches!(toks.as_slice(), ["acl-apply", _, "input", tag] if tag.starts_with("ml-"))
}

/// Parses one non-ACL, non-multilink `vpp_api` line into
/// its typed operation. Every line the translator emits
/// must parse; anything else is an error, never a skip.
fn parse_api_line(line: &str) -> Result<ApiOp, String> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    let err = || {
        format!(
            "vpp api: unparseable plan line `{}`",
            vppgen::redact_secrets(line)
        )
    };
    match toks.as_slice() {
        ["acl-apply", interface, "input", tag] => Ok(ApiOp::AclApply {
            interface: interface.to_string(),
            tag: tag.to_string(),
        }),
        ["nat44", "interface", "feature", interface, direction] => {
            Ok(ApiOp::NatFeature(Nat44Feature {
                interface: interface.to_string(),
                direction: direction.to_string(),
            }))
        }
        ["nat44", "interface", "address", interface] => {
            Ok(ApiOp::NatInterfaceAddress(interface.to_string()))
        }
        ["nat44", "output-interface", interface] => {
            Ok(ApiOp::NatOutputInterface(interface.to_string()))
        }
        ["nat44", "identity-mapping", "address", address] => {
            // Validate here so a malformed mapped
            // address fails the plan line, not the
            // binary-API encoding.
            address.parse::<std::net::Ipv4Addr>().map_err(|_| err())?;
            Ok(ApiOp::NatIdentity(Nat44Identity::Address {
                address: address.to_string(),
            }))
        }
        ["nat44", "identity-mapping", interface, proto, port] => {
            let proto = match *proto {
                "udp" => 17,
                "tcp" => 6,
                "gre" => 47,
                "esp" => 50,
                _ => return Err(err()),
            };
            Ok(ApiOp::NatIdentity(Nat44Identity::Interface {
                interface: interface.to_string(),
                proto,
                port: port.parse().map_err(|_| err())?,
            }))
        }
        ["nat44", "static-mapping", "proto", proto, "external", external, "local", local] => {
            Ok(ApiOp::NatMapping(Nat44Mapping {
                proto: Some(proto.parse().map_err(|_| err())?),
                external: external.to_string(),
                local: local.to_string(),
            }))
        }
        ["nat44", "static-mapping", "local", local, "external", external] => {
            Ok(ApiOp::NatMapping(Nat44Mapping {
                proto: None,
                external: external.to_string(),
                local: local.to_string(),
            }))
        }
        ["ikev2", "profile", "add", name] => {
            Ok(ApiOp::Ikev2(Ikev2Op::AddProfile(name.to_string())))
        }
        ["ikev2", "profile", "del", name] => {
            Ok(ApiOp::Ikev2(Ikev2Op::DelProfile(name.to_string())))
        }
        ["ikev2", "profile", "set", name, rest @ ..] => Ok(ApiOp::Ikev2(Ikev2Op::SetProfile(
            name.to_string(),
            rest.iter().map(|tok| tok.to_string()).collect(),
        ))),
        ["ikev2", "initiate", name] => Ok(ApiOp::Ikev2(Ikev2Op::Initiate(name.to_string()))),
        ["ikev2", "set", "local-key", id] => Ok(ApiOp::Ikev2(Ikev2Op::SetLocalKey(id.to_string()))),
        ["vrrp", "vr", "add", "interface", interface, "vr-id", vr_id, "priority", priority, "interval", interval, "virtual-ip", virtual_ip, "preempt", preempt, "accept", accept] => {
            Ok(ApiOp::Vrrp(VrrpVr {
                interface: interface.to_string(),
                vr_id: vr_id.to_string(),
                priority: priority.to_string(),
                interval: interval.to_string(),
                virtual_ip: virtual_ip.to_string(),
                preempt: preempt.to_string(),
                accept: accept.to_string(),
            }))
        }
        _ => Err(err()),
    }
}

/// One parsed `lan-nat` plan line. The lines are
/// section-level (see [`LanNatRule`]): a `dst` line
/// pairs with the `src` line before it.
enum LanNatLine {
    /// `lan-nat 1to1 src match .. action .. interface ..`.
    Src(LanNatRule),
    /// `lan-nat 1to1 dst match .. action ..`.
    Dst {
        /// The destination match prefix.
        match_prefix: String,
        /// The destination action prefix.
        action_prefix: String,
    },
}

/// Parses one `lan-nat` line; `Ok(None)` for lines of
/// other families. A malformed `lan-nat` line is an
/// error, never a skip.
fn parse_lan_nat_line(line: &str) -> Result<Option<LanNatLine>, String> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    match toks.as_slice() {
        ["lan-nat", "1to1", "src", "match", matched, "action", action, "interface", interface] => {
            Ok(Some(LanNatLine::Src(LanNatRule {
                interface: interface.to_string(),
                src_match: matched.to_string(),
                src_action: action.to_string(),
                dst_match: None,
                dst_action: None,
            })))
        }
        ["lan-nat", "1to1", "dst", "match", matched, "action", action] => {
            Ok(Some(LanNatLine::Dst {
                match_prefix: matched.to_string(),
                action_prefix: action.to_string(),
            }))
        }
        ["lan-nat", ..] => Err(format!(
            "vpp api: unparseable plan line `{}`",
            vppgen::redact_secrets(line)
        )),
        _ => Ok(None),
    }
}

/// Whether a plan line belongs to the LAN NAT family
/// (dispatched at section level, not per line).
fn is_lan_nat_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("lan-nat")
}

/// Whether a plan line belongs to the local-control
/// family (F46, dispatched at section level, not per
/// line): `local-control <interface>` enables the
/// reflexion-local-control feature on a NAT WAN.
fn is_local_control_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("local-control")
}

/// Parses one `local-control` line into the interface
/// it names; `Ok(None)` for lines of other families.
/// A malformed `local-control` line is an error,
/// never a skip.
fn parse_local_control_line(line: &str) -> Result<Option<String>, String> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    match toks.as_slice() {
        ["local-control", interface] => Ok(Some(interface.to_string())),
        ["local-control", ..] => Err(format!(
            "vpp api: unparseable plan line `{}`",
            vppgen::redact_secrets(line)
        )),
        _ => Ok(None),
    }
}

/// One parsed `qos` plan line. The lines are
/// section-level (see [`QosPolicyIface`]): the traffic
/// map is global data, and a policy's lines for one
/// interface group into one record.
enum QosLine {
    /// `qos traffic-map <class> <importance> <queue>`.
    TrafficMap {
        /// The service class name.
        class: String,
        /// The importance name.
        importance: String,
        /// The queue name.
        queue: String,
    },
    /// A `qos policy ... inbound-policer ...` line,
    /// grouped into its policy-interface record.
    Inbound(Box<QosPolicyIface>),
    /// A `qos policy ... outbound-queue ...` line: the
    /// queue's DSCP rewrite joins its record; the
    /// scheduling parameter is deliberately not
    /// carried (design 11.8 — the converter counts it
    /// in the plan's notes).
    QueueDscp {
        /// The policy name.
        policy: String,
        /// The VPP interface name.
        interface: String,
        /// The queue name.
        queue: String,
        /// The DSCP tag to rewrite to.
        dscp: String,
    },
}

/// Parses one `qos` line; `Ok(None)` for lines of
/// other families. A malformed `qos` line is an
/// error, never a skip.
fn parse_qos_line(line: &str) -> Result<Option<QosLine>, String> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    let err = || {
        format!(
            "vpp api: unparseable plan line `{}`",
            vppgen::redact_secrets(line)
        )
    };
    let number = |tok: &str| tok.parse::<u64>().map_err(|_| err());
    match toks.as_slice() {
        ["qos", "traffic-map", class, importance, queue] => Ok(Some(QosLine::TrafficMap {
            class: class.to_string(),
            importance: importance.to_string(),
            queue: queue.to_string(),
        })),
        ["qos", "policy", name, "interface", interface, "inbound-policer", "high", high, "medium", medium, "low", low, "rx-kbps", rx_kbps] => {
            Ok(Some(QosLine::Inbound(Box::new(QosPolicyIface {
                policy: name.to_string(),
                interface: interface.to_string(),
                inbound: Some(QosInbound {
                    high: number(high)?,
                    medium: number(medium)?,
                    low: number(low)?,
                    rx_kbps: number(rx_kbps)?,
                }),
                queue_dscp: Vec::new(),
                classification_attached: false,
            }))))
        }
        ["qos", "policy", name, "interface", interface, "outbound-queue", queue, "limit-percent", _limit, "dscp-rewrite", dscp] => {
            Ok(Some(QosLine::QueueDscp {
                policy: name.to_string(),
                interface: interface.to_string(),
                queue: queue.to_string(),
                dscp: dscp.to_string(),
            }))
        }
        ["qos", "policy", name, "interface", interface, "outbound-queue", queue, "weight", _weight, "dscp-rewrite", dscp] => {
            Ok(Some(QosLine::QueueDscp {
                policy: name.to_string(),
                interface: interface.to_string(),
                queue: queue.to_string(),
                dscp: dscp.to_string(),
            }))
        }
        ["qos", ..] => Err(err()),
        _ => Ok(None),
    }
}

/// Whether a plan line belongs to the QoS family
/// (dispatched at section level, not per line).
fn is_qos_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("qos")
}

/// Whether a `vpp_cli` line sets an IKEv2 profile's
/// anti-replay window (`ikev2 profile set <name>
/// anti-replay-window <n>`). These lines are deferred
/// until after the `vpp_api` section in
/// [`RealTarget::apply_inner`]: the profile they name is
/// created by that section, and the window has no
/// binary-API setter upstream (CLI only, ED-03 /
/// design 11.8). The match is shape-based (any profile
/// name, any window value) so it stays correct if the
/// converter's chosen window changes. The pre-patch-118
/// spelling (`set ikev2 profile <name>
/// anti-replay-window <n>` — unknown input on the
/// pinned VPP, whose verb order is `ikev2 profile
/// set`) is still recognised, so a displaced old plan's
/// line is deferred/retracted as the same family
/// instead of running in CLI order; the profile name
/// is token 3 in both spellings.
fn is_anti_replay_window_line(line: &str) -> bool {
    (line.starts_with("ikev2 profile set ") || line.starts_with("set ikev2 profile "))
        && line.contains(" anti-replay-window ")
}

/// The marker verdict for one `vppctl` invocation's
/// output text (patch 118 probe of the pinned VPP
/// 27.02: `vppctl` exits 0 even for rejected commands,
/// so the stdout text decides). `Some(Err(marker))` is
/// a hard rejection under either intent;
/// `Some(Ok(()))` is the intent's idempotent success
/// (re-creating what exists on apply, deleting what is
/// already gone on retract); `None` falls back to the
/// exit status. The intent gate is load-bearing: an
/// absent-delete text must not bless an apply line, nor
/// an already-exists text a retract line, if `vppctl`
/// ever starts exiting non-zero.
///
/// Observed texts behind the markers: VXLAN re-create
/// `tunnel already exists...` / re-delete `tunnel does
/// not exist...`; GRE re-create `GRE tunnel already
/// exists...` / re-delete `GRE tunnel doesn't exist`
/// (hence `doesn't exist` beside `does not exist`);
/// loopback re-delete `unknown interface 'loop<N>'`;
/// IPsec SA re-add `ipsec sa add: failed: -116` and
/// Whether an error text says the VPP process itself
/// is absent (F29): the binary-API connect failure
/// (`Connection refused (os error 111)`, a missing
/// socket's `No such file or directory (os error 2)`)
/// and `vppctl`'s own connect report (`connect:
/// Connection refused`, exit 1 — probe-verified
/// against the pinned VPP). A spawn failure (`cannot
/// run vppctl: ...`) is not absence: the tool the
/// deployment promises is missing, which must stay
/// loud even on retraction.
fn vpp_absent_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("cannot run") {
        return false;
    }
    lower.contains("connection refused")
        || lower.contains("no such file or directory")
        || (lower.contains("connect:") && lower.contains("no such file"))
}

/// Whether a retracted VPP CLI line's rejection is
/// the absent-object shape the marker verdict cannot
/// see (F29): deleting the LAN-NAT receive route
/// (`ip route del <prefix> via rx-ip4 <loopback>`)
/// when the loopback is already gone — a VPP variant
/// switch, or the loopback delete running first —
/// is a CLI parse error on the pinned VPP
/// (probe-verified: the `via rx-ip4` form only
/// parses against an existing interface, while the
/// same delete against a present loopback is a
/// silent success, repeated or not). The route
/// cannot outlive its receive interface, so the
/// parse error is the absent state. Apply intent
/// never classifies this way: creating the route
/// against a missing loopback stays a hard failure.
fn vpp_cli_retract_absent(line: &str, text: &str) -> bool {
    let toks: Vec<&str> = line.split_whitespace().collect();
    matches!(
        toks.as_slice(),
        ["ip", "route", "del", _, "via", "rx-ip4", _]
    ) && text.to_ascii_lowercase().contains("parse error")
}

/// SA/protect re-delete `failed: -6` (NO_SUCH_ENTRY).
fn vpp_cli_marker_verdict(text: &str, retract: bool) -> Option<Result<(), &'static str>> {
    let lower = text.to_ascii_lowercase();
    for marker in ["unknown input", "parse error", "incomplete"] {
        if lower.contains(marker) {
            return Some(Err(marker));
        }
    }
    let markers: &[&str] = if retract {
        &[
            "no such",
            "not found",
            "does not exist",
            "doesn't exist",
            "unknown interface",
            "invalid interface",
            "no interface",
            "failed: -6",
        ]
    } else {
        &[
            "already exists",
            "exists already",
            "duplicate",
            "failed: -116",
        ]
    };
    if markers.iter().any(|marker| lower.contains(marker)) {
        return Some(Ok(()));
    }
    None
}

/// One parsed `create vxlan tunnel ..` plan line: the
/// parameters a retraction needs. Deletion on the
/// pinned VPP is this same form plus `del`, repeating
/// src/dst/vni and the src_port when one was rendered
/// (src_port is part of the tunnel identity, dst_port
/// and instance are not — patch 118 probe). Both port
/// spellings parse, so a displaced pre-F20 plan
/// (`src-port`/`dst-port`) retracts too. Equality is
/// over the full normalised parameter set, dst_port
/// included: that is the identical-params guard's
/// comparison (a dst_port-only change must still
/// delete and re-create, since the apply's re-create
/// alone would answer already-exists and keep the old
/// port).
#[derive(PartialEq)]
struct VxlanCreate {
    src: String,
    dst: String,
    src_port: Option<String>,
    dst_port: Option<String>,
    vni: String,
    instance: Option<String>,
    del: bool,
}

fn parse_vxlan_create(toks: &[&str]) -> Option<VxlanCreate> {
    let mut parsed = VxlanCreate {
        src: String::new(),
        dst: String::new(),
        src_port: None,
        dst_port: None,
        vni: String::new(),
        instance: None,
        del: false,
    };
    let mut rest = &toks[3..];
    while let Some((head, tail)) = rest.split_first() {
        match *head {
            "del" => {
                parsed.del = true;
                rest = tail;
            }
            "src" | "dst" | "vni" | "instance" | "src_port" | "src-port" | "dst_port"
            | "dst-port" => {
                let (value, tail) = tail.split_first()?;
                match *head {
                    "src" => parsed.src = value.to_string(),
                    "dst" => parsed.dst = value.to_string(),
                    "vni" => parsed.vni = value.to_string(),
                    "instance" => parsed.instance = Some(value.to_string()),
                    "src_port" | "src-port" => parsed.src_port = Some(value.to_string()),
                    _ => parsed.dst_port = Some(value.to_string()),
                }
                rest = tail;
            }
            _ => return None,
        }
    }
    if parsed.src.is_empty() || parsed.dst.is_empty() || parsed.vni.is_empty() {
        return None;
    }
    Some(parsed)
}

impl VxlanCreate {
    /// The parameter delete for this create: identity
    /// parameters only, dst_port/instance omitted.
    fn delete_line(&self) -> String {
        let mut cmd = format!("create vxlan tunnel src {} dst {}", self.src, self.dst);
        if let Some(port) = &self.src_port {
            cmd.push_str(&format!(" src_port {port}"));
        }
        cmd.push_str(&format!(" vni {} del", self.vni));
        cmd
    }
}

/// One parsed `create gre tunnel ..` plan line.
/// Deletion is the same form plus `del`, and `teb` is
/// part of the identity (a teb tunnel does not delete
/// without it, nor an L3 tunnel with it), so the
/// delete repeats `teb` exactly when the create
/// carried it; instance is not identity.
#[derive(PartialEq)]
struct GreCreate {
    src: String,
    dst: String,
    teb: bool,
    instance: Option<String>,
    del: bool,
}

fn parse_gre_create(toks: &[&str]) -> Option<GreCreate> {
    let mut parsed = GreCreate {
        src: String::new(),
        dst: String::new(),
        teb: false,
        instance: None,
        del: false,
    };
    let mut rest = &toks[3..];
    while let Some((head, tail)) = rest.split_first() {
        match *head {
            "del" => {
                parsed.del = true;
                rest = tail;
            }
            "teb" => {
                parsed.teb = true;
                rest = tail;
            }
            "src" | "dst" | "instance" => {
                let (value, tail) = tail.split_first()?;
                match *head {
                    "src" => parsed.src = value.to_string(),
                    "dst" => parsed.dst = value.to_string(),
                    _ => parsed.instance = Some(value.to_string()),
                }
                rest = tail;
            }
            _ => return None,
        }
    }
    if parsed.src.is_empty() || parsed.dst.is_empty() {
        return None;
    }
    Some(parsed)
}

impl GreCreate {
    fn delete_line(&self) -> String {
        let teb = if self.teb { " teb" } else { "" };
        format!(
            "create gre tunnel src {} dst {}{teb} del",
            self.src, self.dst
        )
    }
}

/// Groups one parsed QoS policy line into the
/// section's policy-interface records (one record per
/// (policy, interface), in first-seen order).
fn qos_group(records: &mut Vec<QosPolicyIface>, parsed: QosLine) {
    match parsed {
        QosLine::TrafficMap { .. } => {}
        QosLine::Inbound(record) => {
            match records.iter_mut().find(|existing| {
                existing.policy == record.policy && existing.interface == record.interface
            }) {
                Some(existing) => existing.inbound = record.inbound,
                None => records.push(*record),
            }
        }
        QosLine::QueueDscp {
            policy,
            interface,
            queue,
            dscp,
        } => {
            let record = match records
                .iter_mut()
                .find(|existing| existing.policy == policy && existing.interface == interface)
            {
                Some(existing) => existing,
                None => {
                    records.push(QosPolicyIface {
                        policy,
                        interface,
                        inbound: None,
                        queue_dscp: Vec::new(),
                        classification_attached: false,
                    });
                    records.last_mut().expect("just pushed")
                }
            };
            record.queue_dscp.push((queue, dscp));
        }
    }
}

/// One application of the plan's `appid` section
/// (ED-11, design 12.6), grouped from its `appid app`
/// and `appid rule` lines: the (service class,
/// importance) pair, the DSCP the converter derived
/// for it through the QoS tables, and its rules in
/// both match forms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdApp {
    /// The application id (the wire key).
    pub id: String,
    /// The service class name.
    pub class: String,
    /// The importance name.
    pub importance: String,
    /// The derived DSCP codepoint the application's
    /// traffic is marked with.
    pub dscp: u8,
    /// The application's rules, both forms.
    pub rules: Vec<AppIdRule>,
}

/// One `appid rule` line: a prefix matched as
/// destination (outbound form) or source (the
/// mirrored return form), with an optional protocol
/// and port range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdRule {
    /// True for the destination form, false for the
    /// source form.
    pub dst_form: bool,
    /// The IPv4 prefix (`a.b.c.d/nn`).
    pub prefix: String,
    /// The IP protocol number (`None` = any).
    pub proto: Option<u8>,
    /// The inclusive port range (`None` = any).
    pub ports: Option<(u16, u16)>,
}

/// Parses one `appid` line into the section's
/// grouping; `Ok(None)` for lines of other families.
/// A malformed `appid` line is an error, never a
/// skip. Rule lines append to their application's
/// record (the `appid app` line precedes them in the
/// converter's rendering; a rule naming an unknown
/// application is an error).
fn parse_appid_line(
    line: &str,
    apps: &mut Vec<AppIdApp>,
    attaches: &mut Vec<String>,
) -> Result<bool, String> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    let err = || {
        format!(
            "vpp api: unparseable plan line `{}`",
            vppgen::redact_secrets(line)
        )
    };
    match toks.as_slice() {
        ["appid", "app", id, "class", class, "importance", importance, "dscp", dscp] => {
            if apps.iter().any(|app| app.id == *id) {
                return Err(err());
            }
            apps.push(AppIdApp {
                id: id.to_string(),
                class: class.to_string(),
                importance: importance.to_string(),
                dscp: dscp.parse().map_err(|_| err())?,
                rules: Vec::new(),
            });
            Ok(true)
        }
        ["appid", "rule", id, form, prefix, "proto", proto, "ports", ports] => {
            let app = apps.iter_mut().find(|app| app.id == *id).ok_or_else(err)?;
            let proto = match *proto {
                "any" => None,
                other => Some(other.parse().map_err(|_| err())?),
            };
            let ports = match *ports {
                "any" => None,
                other => {
                    let (first, last) = other.split_once('-').ok_or_else(err)?;
                    Some((
                        first.parse().map_err(|_| err())?,
                        last.parse().map_err(|_| err())?,
                    ))
                }
            };
            app.rules.push(AppIdRule {
                dst_form: *form == "dst",
                prefix: prefix.to_string(),
                proto,
                ports,
            });
            Ok(true)
        }
        ["appid", "attach", interface] => {
            attaches.push(interface.to_string());
            Ok(true)
        }
        ["appid", ..] => Err(err()),
        _ => Ok(false),
    }
}

/// Whether a plan line belongs to the `appid` family
/// (dispatched at section level, not per line).
fn is_appid_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("appid")
}

/// The name of the marker policer for one (service
/// class, importance) pair (ED-11): deterministic, so
/// convergence finds its own objects again.
fn appid_marker_policer_name(class_id: u8, importance_id: u8) -> String {
    format!("reflexion-appid-mark-{class_id}-{importance_id}")
}

/// The name of the threshold policer for one pair on
/// one policy interface (ED-11).
fn appid_threshold_policer_name(interface: &str, class_id: u8, importance_id: u8) -> String {
    let folded: String = interface
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    format!("reflexion-appid-{folded}-{class_id}-{importance_id}")
}

/// One classify table of the desired state: all its
/// sessions share the table's mask (a classify table
/// has exactly one), and the tables of one scope
/// chain in vector order (the `b->data` window's
/// destination- then source-form tables, then the
/// AF-XDP-offset window's — F36 mechanism 2, see
/// [`crate::vppgen::CLASSIFY_SKIP_VECTORS`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdTable {
    /// The scope: `mark` (interfaces without a QoS
    /// policy) or `police:<interface>`.
    pub scope: String,
    /// The table's `skip_n_vectors`: which packet
    /// placement its window anchors on.
    pub skip_n_vectors: u32,
    /// True for destination-form sessions.
    pub dst_form: bool,
    /// The table's shared match mask (32 bytes).
    pub mask: [u8; 32],
    /// The sessions: (match bytes, policer name).
    pub sessions: Vec<([u8; 32], String)>,
}

/// The desired application-identification state
/// (ED-11), computed purely from the plan's `appid`
/// section and the QoS policy records — the
/// production convergence executes exactly this, so
/// the planning is unit-testable without a dataplane.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppIdDesired {
    /// The policers to exist, by name, sorted.
    pub policers: Vec<(String, vppgen::PolicerConfig)>,
    /// The classify tables, grouped by scope (vector
    /// order is chain order within a scope).
    pub tables: Vec<AppIdTable>,
    /// The interfaces to attach, with the scope whose
    /// chain head they take.
    pub attaches: Vec<(String, String)>,
    /// The DSCP-mark rules per attached interface
    /// (F41), in attach order: the same application
    /// rules the classify sessions encode, for the
    /// reflexion-dscp-mark node downstream of
    /// policer-classify. Destination-form rules come
    /// before source-form ones, mirroring the
    /// classify chain's table order; within a form,
    /// application and rule order is the plan's.
    /// Overlapping rules of different mask shapes can
    /// therefore resolve differently from the
    /// classify chain (which orders by mask within a
    /// form) — the policing decision and the marking
    /// decision could name different applications
    /// for such a packet; disjoint application rules,
    /// the deployed form, are unaffected.
    pub mark_rules: Vec<(String, Vec<vppgen::DscpMarkRule>)>,
}

/// Parses `show classify policer type ip4` output
/// for one interface's bound table (F36): rows are
/// `<intfc idx> <classify table> <interface name>`;
/// the header and the `No tables configured.` form
/// match nothing.
fn parse_classify_binding(text: &str, interface: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        match cols.as_slice() {
            [_, table, name] if *name == interface => table.parse().ok(),
            _ => None,
        }
    })
}

/// Computes the desired classification state. An
/// interface named by an `appid attach` line that
/// also carries a QoS policy record with an inbound
/// section gets the police scope (its sessions point
/// at per-interface threshold policers at the
/// policy's percents); every other attached interface
/// gets the mark scope (marker policers only — the
/// marking is the whole outcome where no policy set
/// thresholds).
pub fn appid_desired(
    apps: &[AppIdApp],
    attaches: &[String],
    policies: &[QosPolicyIface],
) -> Result<AppIdDesired, String> {
    let mut desired = AppIdDesired::default();
    if apps.is_empty() {
        return Ok(desired);
    }
    // The pairs in play, with their policer names per
    // scope kind.
    let mut pairs: Vec<(u8, u8, u8)> = Vec::new(); // (class id, importance id, dscp)
    for app in apps {
        let class_id = vppgen::qos_service_class_id(&app.class)
            .map_err(|err| format!("appid app {}: {err}", app.id))?;
        let importance_id = vppgen::qos_importance_id(&app.importance)
            .map_err(|err| format!("appid app {}: {err}", app.id))?;
        if !pairs.contains(&(class_id, importance_id, app.dscp)) {
            pairs.push((class_id, importance_id, app.dscp));
        }
    }
    let mut policers: Vec<(String, vppgen::PolicerConfig)> = Vec::new();
    for (class_id, importance_id, _dscp) in &pairs {
        policers.push((
            appid_marker_policer_name(*class_id, *importance_id),
            vppgen::appid_marker_policer_config(),
        ));
    }
    // The scopes: one mark scope when any attached
    // interface has no inbound policy, one police
    // scope per policy interface.
    let mut scopes: Vec<String> = Vec::new();
    for interface in attaches {
        let policy = policies
            .iter()
            .find(|policy| &policy.interface == interface)
            .and_then(|policy| policy.inbound.as_ref());
        let scope = match policy {
            Some(inbound) => {
                for (class_id, importance_id, _dscp) in &pairs {
                    let (percent, never_drop) = match *importance_id {
                        0 => (inbound.low, false),
                        1 => (inbound.medium, false),
                        _ => (inbound.high, true),
                    };
                    policers.push((
                        appid_threshold_policer_name(interface, *class_id, *importance_id),
                        vppgen::appid_threshold_policer_config(
                            inbound.rx_kbps,
                            percent,
                            never_drop,
                        ),
                    ));
                }
                format!("police:{interface}")
            }
            None => "mark".to_string(),
        };
        if !scopes.contains(&scope) {
            scopes.push(scope.clone());
        }
        desired.attaches.push((interface.clone(), scope));
    }
    policers.sort_by(|a, b| a.0.cmp(&b.0));
    policers.dedup_by(|a, b| a.0 == b.0);
    desired.policers = policers;
    // Sessions, grouped into tables by (scope, skip,
    // form, mask): every table exists once per
    // classify window (F36 mechanism 2), with
    // identical sessions and policers, chained
    // window by window.
    for scope in &scopes {
        for skip_n_vectors in vppgen::CLASSIFY_SKIP_VECTORS {
            for dst_form in [true, false] {
                // Sessions grouped by their shared table
                // mask (a classify table has exactly one),
                // in mask order.
                let mut by_mask: BTreeMap<[u8; 32], Vec<([u8; 32], String)>> = BTreeMap::new();
                for app in apps {
                    let class_id = vppgen::qos_service_class_id(&app.class)
                        .map_err(|err| format!("appid app {}: {err}", app.id))?;
                    let importance_id = vppgen::qos_importance_id(&app.importance)
                        .map_err(|err| format!("appid app {}: {err}", app.id))?;
                    let policer = if scope == "mark" {
                        appid_marker_policer_name(class_id, importance_id)
                    } else {
                        let interface = scope
                            .strip_prefix("police:")
                            .expect("police scope names carry the interface");
                        appid_threshold_policer_name(interface, class_id, importance_id)
                    };
                    for rule in &app.rules {
                        if rule.dst_form != dst_form {
                            continue;
                        }
                        for (mask, matched) in vppgen::appid_session_matches(
                            &rule.prefix,
                            rule.proto,
                            rule.ports,
                            dst_form,
                        )
                        .map_err(|err| format!("appid app {}: {err}", app.id))?
                        {
                            by_mask
                                .entry(mask)
                                .or_default()
                                .push((matched, policer.clone()));
                        }
                    }
                }
                for (mask, mut sessions) in by_mask {
                    sessions.sort();
                    sessions.dedup();
                    desired.tables.push(AppIdTable {
                        scope: scope.clone(),
                        skip_n_vectors,
                        dst_form,
                        mask,
                        sessions,
                    });
                }
            }
        }
    }
    // The DSCP-mark rules (F41): the same application
    // rules, per attached interface, for the
    // reflexion-dscp-mark node. The policers no
    // longer mark (their mark write is anchored at
    // `b->data` and misses AF-XDP packets), so every
    // attached interface carries the full rule list
    // whatever its scope: on a police-scope interface
    // the threshold policer drops over-rate traffic
    // before the mark node, and the survivors are
    // marked; on a mark-scope interface the marking
    // is the whole outcome, as before.
    let mut mark_rules: Vec<vppgen::DscpMarkRule> = Vec::new();
    for dst_form in [true, false] {
        for app in apps {
            if app.dscp > 63 {
                return Err(format!(
                    "appid app {}: dscp {} is over 63",
                    app.id, app.dscp
                ));
            }
            for rule in &app.rules {
                if rule.dst_form != dst_form {
                    continue;
                }
                mark_rules.push(vppgen::DscpMarkRule {
                    dst_form,
                    prefix: vppgen::LanNatPrefix::parse(&rule.prefix)
                        .map_err(|err| format!("appid app {}: {err}", app.id))?,
                    proto: rule.proto,
                    ports: rule.ports,
                    dscp: app.dscp,
                });
            }
        }
    }
    for interface in attaches {
        if !desired
            .mark_rules
            .iter()
            .any(|(named, _)| named == interface)
        {
            desired
                .mark_rules
                .push((interface.clone(), mark_rules.clone()));
        }
    }
    Ok(desired)
}

/// The LAN NAT loopback's name in a plan: the interface
/// the `vpp_cli` section gives the original's loopback
/// address (`169.254.0.1/32`) to.
fn lan_nat_loopback_name(vpp_cli: &[String]) -> Option<String> {
    vpp_cli.iter().find_map(|line| {
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks.as_slice() {
            ["set", "interface", "ip", "address", name, "169.254.0.1/32"] => Some(name.to_string()),
            _ => None,
        }
    })
}

// ----------------------------------------------------------------
// FRR negation (delta retraction).
// ----------------------------------------------------------------

/// Builds the vtysh command groups that retract `lines`
/// (a retract plan's `frr_config`, diffed context-aware
/// so every child carries its headers — F33). Each group
/// is one vtysh invocation: a block header
/// (`interface ...`, `router ...`, `route-map ...`), its
/// children negated, `exit`; an address-family
/// sub-block stays inside its `router bgp` group with
/// its grandchildren negated between the
/// `address-family` header and `exit-address-family`.
/// Top-level statements negate directly (`ip route ...`
/// -> `no ip route ...`; a line already carrying `no `
/// loses it) and form single-command groups. Structural
/// lines (`!`, `exit`, `exit-address-family`) carry no
/// statement and are dropped. A line with no mechanical
/// negation is an error, so the engine escalates to a
/// full sync instead of silently keeping stale
/// configuration.
///
/// Groups run in reverse render order, and a block's
/// child units reverse within the block: references
/// leave before the things they reference. The LAN NAT
/// advertisement (F27) renders access-list, then
/// route-map, then the OSPF/BGP redistribution, then
/// the Null0 route; tranche 9 retracted it in render
/// order, one command per vtysh invocation, so the
/// access-list removal ran while the route-map still
/// matched it and the block children
/// (`no match ip address ...`,
/// `no redistribute static route-map ...`) ran with no
/// enclosing block at all, failed staged-config
/// validation as unknown commands, and wedged every
/// subsequent apply (F33). Reversed and grouped, the
/// redistribution leaves first, then the route-map
/// match, then the access-list entry, each child inside
/// its block. The same holds for the sibling forms:
/// prefix-lists after the route-maps matching them,
/// address-family deactivation before neighbor
/// definitions, router children before interface
/// children.
pub fn negate_frr(lines: &[String]) -> Result<Vec<Vec<String>>, String> {
    fn is_header(trimmed: &str) -> bool {
        trimmed.starts_with("interface ")
            || trimmed.starts_with("router ")
            || trimmed.starts_with("route-map ")
    }
    fn negate_child(trimmed: &str) -> String {
        match trimmed.strip_prefix("no ") {
            Some(stripped) => stripped.to_string(),
            None => format!("no {trimmed}"),
        }
    }
    // One open block: its header and its child units in
    // render order (a unit is one negated child, or a
    // whole address-family sub-block).
    struct Block {
        header: String,
        units: Vec<Vec<String>>,
        in_address_family: bool,
    }
    impl Block {
        fn close_address_family(&mut self) {
            if self.in_address_family {
                if let Some(unit) = self.units.last_mut() {
                    unit.push("exit-address-family".to_string());
                }
                self.in_address_family = false;
            }
        }
        fn finish(mut self) -> Vec<String> {
            self.close_address_family();
            let mut group = vec![self.header];
            for unit in self.units.into_iter().rev() {
                group.extend(unit);
            }
            group.push("exit".to_string());
            group
        }
    }
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut block: Option<Block> = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "!" || trimmed == "exit" {
            if let Some(open) = block.take() {
                groups.push(open.finish());
            }
            continue;
        }
        if trimmed == "exit-address-family" {
            if let Some(open) = block.as_mut() {
                open.close_address_family();
            }
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some(open) = block.take() {
                groups.push(open.finish());
            }
            if is_header(trimmed) {
                block = Some(Block {
                    header: trimmed.to_string(),
                    units: Vec::new(),
                    in_address_family: false,
                });
            } else if let Some(stripped) = trimmed.strip_prefix("no ") {
                groups.push(vec![stripped.to_string()]);
            } else if trimmed.starts_with("ip route ")
                || trimmed.starts_with("ipv6 route ")
                || trimmed.starts_with("ip prefix-list ")
                || trimmed.starts_with("access-list ")
            {
                groups.push(vec![format!("no {trimmed}")]);
            } else {
                return Err(format!(
                    "frr: cannot mechanically negate top-level line `{trimmed}`; \
                     escalating to a full sync"
                ));
            }
        } else if trimmed.starts_with("address-family ") {
            let Some(open) = block.as_mut() else {
                return Err(format!(
                    "frr: indented line `{trimmed}` outside any block; \
                     cannot negate it"
                ));
            };
            open.close_address_family();
            open.units.push(vec![trimmed.to_string()]);
            open.in_address_family = true;
        } else {
            let Some(open) = block.as_mut() else {
                return Err(format!(
                    "frr: indented line `{trimmed}` outside any block; \
                     cannot negate it"
                ));
            };
            if open.in_address_family && indent >= 2 {
                // A grandchild of the address-family
                // sub-block: negate it inside that unit.
                let unit = open
                    .units
                    .last_mut()
                    .expect("the address-family unit was just pushed");
                unit.push(negate_child(trimmed));
            } else {
                open.close_address_family();
                open.units.push(vec![negate_child(trimmed)]);
            }
        }
    }
    if let Some(open) = block.take() {
        groups.push(open.finish());
    }
    groups.reverse();
    Ok(groups)
}

/// Whether a vtysh outcome is the FRR daemons being
/// unreachable — the exact message tranche 13 observed
/// while systemd restarted a watchdog-killed FRR
/// (`Exiting: failed to connect to any daemons.`, on
/// both the apply and the retract invocation). This is
/// the only vtysh failure the F44 retry rides out;
/// every other failure is a configuration or daemon
/// error and stays immediate and loud.
fn frr_unavailable(text: &str) -> bool {
    text.to_ascii_lowercase()
        .contains("failed to connect to any daemons")
}

/// Whether a `show ip fib <prefix>` rendering carries
/// the prefix as a resolved forwarding entry, in the
/// pinned VPP's shape (probed locally, and tranche
/// 13's diag evidence): the entry line
/// `<prefix> fib:0 index:N` plus an attached nexthop.
/// The absent shape renders the covering default entry
/// instead — including for `0.0.0.0/0` itself, whose
/// drop entry has no attached nexthop — so the prefix
/// line alone never proves the route synced.
fn fib_entry_present(output: &str, prefix: &str) -> bool {
    let entry = format!("{prefix} fib:");
    output.lines().any(|line| line.starts_with(&entry)) && output.contains("attached-nexthop")
}

/// Whether a failed FRR retraction group is the absent
/// state its intent asked for (F33): the daemon or the
/// staged-config validation reports the statement, its
/// block, or its route as not there. Matched
/// case-insensitively on the observed shapes — tranche
/// 9's `% Unknown command[4]: no match ip address ...`
/// validation failure and `% Network not in table` —
/// plus the sibling absent spellings the F5 retraction
/// already classified. Retract intent only: the apply
/// side never consults this.
fn frr_retract_absent(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "unknown command",
        "does not exist",
        "not found",
        "no such",
        "cannot find",
        "not in table",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

// ----------------------------------------------------------------
// Host commands: argv splitting and inversion.
// ----------------------------------------------------------------

/// Splits one `host_commands` line into argv. The
/// translator emits no shell syntax beyond simple quoting
/// (`iifname "vpp1"`, `enc 'cbc(aes)'`), which this
/// splitter resolves; there is no expansion of any kind.
pub fn split_argv(line: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for ch in line.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                ch if ch.is_whitespace() => {
                    if started {
                        out.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                ch => {
                    current.push(ch);
                    started = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err(format!("host command `{line}`: unterminated quote"));
    }
    if started {
        out.push(current);
    }
    if out.is_empty() {
        return Err(format!("host command `{line}` is empty"));
    }
    Ok(out)
}

/// Whether a `host_commands` line is an nftables line
/// (retraction of any nft line is an atomic rebuild of
/// the `ip reflexion` table, never a line inversion).
pub fn is_nft_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("nft")
}

/// Builds the single-transaction nft script that
/// replaces the `ip reflexion` table with `lines`
/// (the resulting plan's nft host-command lines, each
/// in `nft ...` argv form). The create-if-absent then
/// delete pair makes the replacement work whether or
/// not a table already exists, inside the same
/// transaction as the re-creation, so no intermediate
/// absent or partial table is ever visible to traffic
/// (tranche 38 leak window). A line that is not an nft
/// line fails by name rather than entering the script.
pub fn nft_rebuild_script(lines: &[String]) -> Result<String, String> {
    let mut script = String::from("table ip reflexion\ndelete table ip reflexion\n");
    for line in lines {
        let rest = line
            .strip_prefix("nft ")
            .ok_or_else(|| format!("nft rebuild line is not an nft command: `{line}`"))?;
        script.push_str(rest.trim());
        script.push('\n');
    }
    Ok(script)
}

/// Whether a `host_commands` line is a traffic-control
/// line (the kernel-family QoS rendering, ED-07 /
/// design 12.3). Like the nft lines, tc lines are
/// rebuild-managed: a qdisc tree is a unit, so any tc
/// change tears the managed roots down and rebuilds
/// them from the resulting plan rather than inverting
/// lines one by one.
pub fn is_tc_line(line: &str) -> bool {
    line.split_whitespace().next() == Some("tc")
}

/// Whether a failed host command is nevertheless the
/// idempotent success its intent asked for (F5,
/// classification completed by F14): re-creating what
/// exists is success for an add/replace, deleting what
/// is already gone is success for a delete/flush/down.
///
/// Matching is case-insensitive because the tools'
/// spelling is not stable across families or iproute2
/// versions. The shapes seen live (Phase 6 tranches
/// 1–2) and their siblings:
///
/// - address add, present: `Error: ipv6: address
///   already assigned.`, `RTNETLINK answers: Address
///   already assigned`, `RTNETLINK answers: File
///   exists` (IPv4);
/// - address del, absent: `Error: ipv6: address not
///   found.`, `Error: ipv4: Address not found.`,
///   `Cannot assign requested address` (older IPv4);
/// - link/tunnel/tuntap add, present: `File exists`;
///   del, absent: `Cannot find device` / `No such
///   device`;
/// - route/rule/xfrm add, present: `File exists`;
///   del, absent: `No such process` (route), `No such
///   file or directory` (xfrm state/policy, rule);
/// - tc teardown of an absent qdisc: `No such file or
///   directory`, `... does not exist`, `Cannot find
///   specified qdisc ...` (absent ingress, and absent
///   clsact probed on iproute2 6.1.0), and
///   `Cannot delete qdisc with handle of zero` — the
///   root delete on an interface carrying only the
///   default noqueue qdisc, whose handle is zero
///   (F31, Phase 6 tranche 8: the first kernel QoS
///   apply failed 502 on exactly this);
/// - tc teardown of the ingress hook under the other
///   kind's name: `Invalid qdisc name: must match
///   existing qdisc.` — the QoS ingress qdisc and the
///   cradle clsact qdisc (F68) occupy the same
///   `ffff:` hook mutually exclusively, and a delete
///   names the kind it expects, so deleting
///   `ingress` while clsact is installed is refused
///   by name (F69, Phase 6 tranche 28: every apply
///   after the first cradle apply failed 502 on
///   exactly this, restore included). Only a
///   `tc qdisc del` naming `ingress` or `clsact`
///   classifies, and only because teardown always
///   attempts both names: the mismatch means the
///   other kind occupies the hook and its own delete
///   in the same teardown removes it, so a real
///   failure of that delete still fails the apply.
///   The post-retract absent shape `Error: Invalid
///   handle.` (F70, tranche 29) is deliberately not
///   classified here: it is judged in `teardown_tc`
///   only, gated on a `tc qdisc show` readback
///   proving the hook empty.
///
/// The intent gate is what keeps this safe: a delete
/// told `File exists` and an add told `address not
/// found` are real failures, and a `sysctl -w` (neither
/// intent; setting a value is naturally idempotent)
/// tolerates nothing — an unknown key's `No such file
/// or directory` must fail loudly. Read-only commands
/// (`show`) likewise tolerate nothing.
pub(crate) fn host_command_idempotent(argv: &[&str], output: &str) -> bool {
    let deleting = argv
        .iter()
        .any(|tok| matches!(*tok, "del" | "delete" | "flush"))
        || argv.last() == Some(&"down");
    let creating = argv
        .iter()
        .any(|tok| matches!(*tok, "add" | "replace" | "create"));
    if !deleting && !creating {
        return false;
    }
    let lower = output.to_ascii_lowercase();
    // F69: the ingress/clsact kind mismatch (see the
    // classification list above), gated to the exact
    // teardown shape so no other delete — a root
    // delete included — can borrow it.
    if deleting
        && argv.starts_with(&["tc", "qdisc", "del"])
        && matches!(argv.last(), Some(&"ingress" | &"clsact"))
        && lower.contains("invalid qdisc name: must match existing qdisc")
    {
        return true;
    }
    let markers: &[&str] = if deleting {
        &[
            "cannot find",
            "no such device",
            "cannot assign requested address",
            "address not found",
            "no such file",
            "no such process",
            "does not exist",
            "not found",
            "cannot delete qdisc with handle of zero",
        ]
    } else {
        &[
            "file exists",
            "address already assigned",
            "already exists",
            "exists already",
            "duplicate",
        ]
    };
    markers.iter().any(|marker| lower.contains(marker))
}

/// Whether a failed `ip route show table <n>` means
/// the table does not exist yet, as opposed to a real
/// read failure. Probed against iproute2 6.1.0:
/// `ip route show table 200` on an absent table exits
/// 2 with `Error: ipv4: FIB table does not exist.`
/// (plus `Dump terminated`) on stderr; the IPv6 form
/// says `ipv6:`, and the `-json` form additionally
/// leaves a lone `[` on stdout. Phase 6 tranche 23
/// (F58) saw the same message on the VM for the
/// kernel multilink band tables, and tranche 25
/// (F62) for the kernel forwarding table 199. The
/// classification is by intent, not by broadening
/// the shared idempotence rule (which deliberately
/// tolerates nothing for `show`): these reads are
/// the agent checking its own table before the
/// `replace` that creates it, so an absent table is
/// exactly the empty state, while any other failure
/// still fails the apply. Only the one probed marker
/// classifies, case-folded; a generic `does not
/// exist` from some other failure must not read as
/// an empty table.
pub(crate) fn absent_table(output: &CmdOutput) -> bool {
    !output.success
        && format!("{}{}", output.stdout, output.stderr)
            .to_ascii_lowercase()
            .contains("fib table does not exist")
}

/// The interface a tc line addresses (the token after
/// `dev`), for teardown bookkeeping.
fn tc_interface_name(line: &str) -> Option<String> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    toks.windows(2)
        .find(|pair| pair[0] == "dev")
        .map(|pair| pair[1].to_string())
}

/// Construction rank of one tc line, for rebuilding a
/// previous tree whose lines were reconstructed from a
/// delta (see [`previous_family_lines`]): the root qdisc
/// first, then the root class, leaf classes and their
/// filters, then the ingress qdisc and its filters —
/// the translator's rendering order (patch 60). Lines
/// of any other shape rank last, in their given order.
fn tc_line_rank(line: &str) -> u8 {
    let toks: Vec<&str> = line.split_whitespace().collect();
    match toks.as_slice() {
        ["tc", "qdisc", "add", ..] if toks.contains(&"root") => 0,
        ["tc", "class", "add", ..] if toks.windows(2).any(|w| w == ["parent", "1:"]) => 1,
        ["tc", "class", "add", ..] => 2,
        ["tc", "filter", "add", ..] if toks.windows(2).any(|w| w == ["parent", "1:"]) => 3,
        // The clsact qdisc (F68 punt filters) is the
        // ingress root cradle attaches to; it ranks with
        // the ingress qdisc, before its filters.
        ["tc", "qdisc", "add", ..] if toks.contains(&"ingress") || toks.contains(&"clsact") => 4,
        ["tc", "filter", "add", ..] => 5,
        _ => 6,
    }
}

/// Construction rank of one nft line, for rebuilding a
/// previous table whose lines were reconstructed from
/// a delta (see [`previous_family_lines`]): the table
/// first, then its chains, then the rules that name
/// them — the translator's rendering order. Lines of
/// any other shape rank last, in their given order.
fn nft_line_rank(line: &str) -> u8 {
    let toks: Vec<&str> = line.split_whitespace().collect();
    match toks.as_slice() {
        ["nft", "add", "table", ..] => 0,
        ["nft", "add", "chain", ..] => 1,
        ["nft", "add", "rule", ..] => 2,
        _ => 3,
    }
}

/// The previous plan's lines of one rebuild-managed
/// family (tc, ED-18a step 4; nft, F14), reconstructed
/// for a delta apply: the resulting family's lines
/// minus the delta's apply lines, plus the retracted
/// lines, in construction order. A full replacement
/// carries the displaced plan itself, so it passes
/// that plan's family lines directly; a delta's old
/// family is exactly this set difference (the diff is
/// occurrence-counted, so the reconstruction removes
/// one occurrence per apply line). This is the state a
/// partial rebuild failure restores.
fn previous_family_lines(
    apply_lines: &[String],
    retract: &EdgePlan,
    resulting: &EdgePlan,
    family: fn(&str) -> bool,
    rank: fn(&str) -> u8,
) -> Vec<String> {
    let mut lines: Vec<String> = resulting
        .host_commands
        .iter()
        .filter(|line| family(line))
        .cloned()
        .collect();
    for line in apply_lines.iter().filter(|line| family(line)) {
        if let Some(pos) = lines.iter().position(|seen| seen == line) {
            lines.remove(pos);
        }
    }
    lines.extend(
        retract
            .host_commands
            .iter()
            .filter(|line| family(line))
            .cloned(),
    );
    lines.sort_by_key(|line| rank(line));
    lines
}

/// A `sysctl -w <key>=<value>` plan line's assignment
/// (the kernel-family forwarding intent, F3), when the
/// line is one.
pub fn sysctl_assignment(line: &str) -> Option<(String, String)> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    match toks.as_slice() {
        ["sysctl", "-w", assignment] => {
            let (key, value) = assignment.split_once('=')?;
            (!key.is_empty() && !value.is_empty()).then(|| (key.to_string(), value.to_string()))
        }
        _ => None,
    }
}

/// The mechanical inverse of one `host_commands` line,
/// for delta retraction:
///
/// - `Ok(Some(argv))` — run this to undo the line;
/// - `Ok(None)` — a rebuild-managed line (nft or tc):
///   the caller rebuilds that family from the
///   resulting plan;
/// - `Err` — no mechanical inverse exists (the spec of
///   what was created is gone); the engine escalates.
pub fn invert_host_command(line: &str) -> Result<Option<Vec<String>>, String> {
    if is_nft_line(line) || is_tc_line(line) {
        return Ok(None);
    }
    let toks = split_argv(line)?;
    let strs: Vec<&str> = toks.iter().map(String::as_str).collect();
    let owned = |parts: &[&str]| -> Option<Vec<String>> {
        Some(parts.iter().map(|part| part.to_string()).collect())
    };
    let uninvertible =
        || format!("host command `{line}` has no mechanical inverse; escalating to a full sync");
    match strs.as_slice() {
        ["ip", "address", "add", rest @ ..] => {
            let mut inv = vec!["ip", "address", "del"];
            inv.extend_from_slice(rest);
            Ok(owned(&inv))
        }
        ["ip", "address", "del", rest @ ..] => {
            let mut inv = vec!["ip", "address", "add"];
            inv.extend_from_slice(rest);
            Ok(owned(&inv))
        }
        ["ip", "link", "add", name, ..] => Ok(owned(&["ip", "link", "del", name])),
        ["ip", "tunnel", "add", name, ..] => Ok(owned(&["ip", "tunnel", "del", name])),
        // Local interfaces (AG-05): the kernel form creates
        // the device with `ip tuntap add name <n> mode <m>`;
        // its retraction is the matching delete, and back.
        ["ip", "tuntap", verb, ..] if *verb == "add" || *verb == "del" => {
            let pick = |key: &str| -> Option<&str> {
                strs.windows(2)
                    .find(|pair| pair[0] == key)
                    .map(|pair| pair[1])
            };
            match pick("name").or_else(|| pick("dev")) {
                Some(name) => {
                    let mode = pick("mode").unwrap_or("tap");
                    if *verb == "add" {
                        Ok(owned(&["ip", "tuntap", "del", "dev", name, "mode", mode]))
                    } else {
                        Ok(owned(&["ip", "tuntap", "add", "name", name, "mode", mode]))
                    }
                }
                None => Err(uninvertible()),
            }
        }
        ["ip", "link", "set", "dev", name, "mtu", _] => {
            // F47 restore: the prior MTU is not in the
            // line, so retraction restores the 1500
            // default the saved model itself defaults to
            // (the resulting plan's own MTU line, when
            // the interface stays, runs after this and
            // wins). Before this arm the tunnel devices'
            // MTU lines had no inverse and every delta
            // touching one escalated to a full sync.
            Ok(owned(&["ip", "link", "set", "dev", name, "mtu", "1500"]))
        }
        ["ip", "link", "set", ..] => {
            // `... up` <-> `... down` is the other set
            // form the translator emits with a mechanical
            // inverse.
            let mut inv: Vec<&str> = strs.clone();
            match inv.last() {
                Some(&"up") => *inv.last_mut().expect("non-empty") = "down",
                Some(&"down") => *inv.last_mut().expect("non-empty") = "up",
                _ => return Err(uninvertible()),
            }
            Ok(owned(&inv))
        }
        ["ip", "route", "add", rest @ ..] => {
            let mut inv = vec!["ip", "route", "del"];
            inv.extend_from_slice(rest);
            Ok(owned(&inv))
        }
        ["ip", "route", "del", rest @ ..] => {
            let mut inv = vec!["ip", "route", "add"];
            inv.extend_from_slice(rest);
            Ok(owned(&inv))
        }
        ["ip", "xfrm", "state", "add", ..] => {
            // The translator's delete form names the SA by
            // (src, dst, proto, spi) — the first occurrence
            // of each in the add line.
            let pick = |key: &str| -> Option<&str> {
                strs.windows(2)
                    .find(|pair| pair[0] == key)
                    .map(|pair| pair[1])
            };
            match (pick("src"), pick("dst"), pick("proto"), pick("spi")) {
                (Some(src), Some(dst), Some(proto), Some(spi)) => Ok(owned(&[
                    "ip", "xfrm", "state", "delete", "src", src, "dst", dst, "proto", proto, "spi",
                    spi,
                ])),
                _ => Err(uninvertible()),
            }
        }
        ["ip", "xfrm", "policy", "add", ..] => {
            let pick = |key: &str| -> Option<&str> {
                strs.windows(2)
                    .find(|pair| pair[0] == key)
                    .map(|pair| pair[1])
            };
            match (pick("src"), pick("dst"), pick("proto"), pick("dir")) {
                (Some(src), Some(dst), Some(proto), Some(dir)) => Ok(owned(&[
                    "ip", "xfrm", "policy", "delete", "src", src, "dst", dst, "proto", proto,
                    "dir", dir,
                ])),
                _ => Err(uninvertible()),
            }
        }
        ["sysctl", "-w", assignment] => {
            // The mechanical flip; the executor normally
            // restores the recorded prior value instead
            // (see `exec_host_delta`), so an operator
            // value the agent did not set survives.
            match assignment.split_once('=') {
                Some((key, "1")) => Ok(owned(&["sysctl", "-w", &format!("{key}=0")])),
                Some((key, "0")) => Ok(owned(&["sysctl", "-w", &format!("{key}=1")])),
                _ => Err(uninvertible()),
            }
        }
        _ => Err(uninvertible()),
    }
}

// ----------------------------------------------------------------
// The target.
// ----------------------------------------------------------------

/// Parses `ip -6 route show` output for routes carrying
/// an SRv6 encapsulation (`encap seg6 ...`), returning
/// `(prefix, egress device)` pairs. Multipath routes
/// print their nexthops on continuation lines
/// (`nexthop ... encap seg6 ... dev X`); those are
/// attributed to the prefix line above them.
fn seg6_encap_routes(output: &str) -> Vec<(String, String)> {
    let mut routes: Vec<(String, String)> = Vec::new();
    let mut prefix = String::new();
    for line in output.lines() {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        if toks[0] != "nexthop" {
            prefix = toks[0].to_string();
        }
        let has_seg6 = toks
            .windows(2)
            .any(|pair| pair[0] == "encap" && pair[1] == "seg6");
        if !has_seg6 {
            continue;
        }
        let dev = toks
            .windows(2)
            .find(|pair| pair[0] == "dev")
            .map(|pair| pair[1].to_string())
            .unwrap_or_default();
        let entry = (prefix.clone(), dev);
        if !routes.contains(&entry) {
            routes.push(entry);
        }
    }
    routes
}

/// Host-side interface names a plan names: created host
/// devices, linux-cp host pairs, FRR interface blocks and
/// zebra-rs interface entries. Used to keep the
/// management-interface detection and the nexthop
/// preflight from mistaking dataplane interfaces for
/// management (F5).
fn plan_interface_names(plan: &EdgePlan) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        if !names.iter().any(|seen| seen == name) {
            names.push(name.to_string());
        }
    };
    for line in &plan.host_commands {
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks.as_slice() {
            ["ip", "link", "add", name, ..]
            | ["ip", "tunnel", "add", name, ..]
            | ["ip", "address", "add", _, "dev", name]
            | ["ip", "link", "set", "dev", name, ..] => push(name),
            ["ip", "tuntap", "add", "name", name, ..] => push(name),
            _ => {}
        }
    }
    for line in &plan.vpp_cli {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if let ["lcp", "create", _, "host-if", host] = toks.as_slice() {
            push(host);
        }
    }
    for line in &plan.frr_config {
        if let Some(name) = line.trim().strip_prefix("interface ") {
            push(name.trim());
        }
    }
    for conn in &plan.nm_connections {
        push(&conn.ifname);
    }
    for candidate in &plan.default_routes {
        if !candidate.interface.is_empty() {
            push(&candidate.interface);
        }
        if let Some(host) = &candidate.host_interface {
            push(host);
        }
    }
    for interface in &plan.forwarding_interfaces {
        push(interface);
    }
    for line in plan.system_config.iter().chain(plan.routing_yaml.iter()) {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix("- if-name: ")
            .or_else(|| trimmed.strip_prefix("interface: "))
        {
            push(name.trim());
        }
    }
    names
}

/// One interface MTU a plan desires (F47), as
/// `(vpp_name, host_name, mtu)`: `host_name` is the
/// linux-cp pair (`lcp create <vpp> host-if <host>`) or
/// the tapv2 host side (`create tap id <n>
/// host-if-name <host>`), `None` for an interface with
/// no host side (the internal transport loopback).
/// Extracted from the plan's own CLI lines, so the
/// convergence below covers every interface kind the
/// converter renders an MTU for — physical, tunnel and
/// edge loopbacks, the bridge BVI, local taps — without
/// a second list to keep in sync. A later MTU line for
/// the same interface wins, as it does in VPP.
fn plan_interface_mtus(plan: &EdgePlan) -> Vec<(String, Option<String>, u64)> {
    let mut hosts: Vec<(String, String)> = Vec::new();
    let mut mtus: Vec<(String, u64)> = Vec::new();
    for line in &plan.vpp_cli {
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks.as_slice() {
            ["lcp", "create", name, "host-if", host] => {
                hosts.retain(|(seen, _)| seen != name);
                hosts.push((name.to_string(), host.to_string()));
            }
            ["create", "tap", "id", id, "host-if-name", host] => {
                let name = format!("tap{id}");
                hosts.retain(|(seen, _)| seen != &name);
                hosts.push((name, host.to_string()));
            }
            ["set", "interface", "mtu", "packet", mtu, name] => {
                if let Ok(mtu) = mtu.parse::<u64>() {
                    mtus.retain(|(seen, _)| seen != name);
                    mtus.push((name.to_string(), mtu));
                }
            }
            _ => {}
        }
    }
    mtus.into_iter()
        .map(|(name, mtu)| {
            let host = hosts
                .iter()
                .find(|(seen, _)| *seen == name)
                .map(|(_, host)| host.clone());
            (name, host, mtu)
        })
        .collect()
}

/// Parses `vppctl show interface` header lines into
/// `(name, packet MTU)`: the header is `name idx state
/// mtu/...` (the captured tranche-17 shape
/// `p6-wan-a/1 2 up 9000/0/0/0 rx packets ...`), and
/// the first MTU component is the packet/L3 MTU the
/// plan's `set interface mtu packet` line sets.
fn parse_show_interface_mtus(text: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let (Some(name), Some(idx), Some(mtu)) = (parts.first(), parts.get(1), parts.get(3)) else {
            continue;
        };
        if idx.parse::<u32>().is_err() {
            continue;
        }
        if let Some(mtu) = mtu.split('/').next().and_then(|n| n.parse::<u64>().ok()) {
            out.push((name.to_string(), mtu));
        }
    }
    out
}

/// Parses the MTU out of `ip -o link show dev <name>`
/// output (the captured shape `120: vpp0: <...> mtu
/// 9000 qdisc ...`).
fn parse_ip_link_mtu(text: &str) -> Option<u64> {
    let toks: Vec<&str> = text.split_whitespace().collect();
    toks.windows(2)
        .find(|pair| pair[0] == "mtu")
        .and_then(|pair| pair[1].parse::<u64>().ok())
}

/// The static routes a plan installs, as
/// `(prefix, gateway, bound interface)` — FRR `ip route`
/// / `ipv6 route` lines and zebra-rs static nexthops
/// (F5 preflight).
fn plan_static_routes(plan: &EdgePlan) -> Vec<(String, Option<String>, Option<String>)> {
    let mut routes = Vec::new();
    for line in &plan.frr_config {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("ip route ")
            .or_else(|| trimmed.strip_prefix("ipv6 route "))
        else {
            continue;
        };
        let toks: Vec<&str> = rest.split_whitespace().collect();
        if let Some((prefix, rest)) = toks.split_first() {
            let mut via = None;
            let mut interface = None;
            for tok in rest {
                if tok.parse::<std::net::IpAddr>().is_ok() && via.is_none() {
                    via = Some(tok.to_string());
                } else if interface.is_none() {
                    interface = Some(tok.to_string());
                }
            }
            routes.push((prefix.to_string(), via, interface));
        }
    }
    let mut pending_via: Option<String> = None;
    for line in &plan.routing_yaml {
        let trimmed = line.trim();
        if let Some(address) = trimmed.strip_prefix("- address: ") {
            if let Some(via) = pending_via.take() {
                routes.push((String::new(), Some(via), None));
            }
            pending_via = Some(address.trim().to_string());
        } else if let Some(interface) = trimmed.strip_prefix("interface: ") {
            if let Some(via) = pending_via.take() {
                routes.push((String::new(), Some(via), Some(interface.trim().to_string())));
            }
        }
    }
    if let Some(via) = pending_via {
        routes.push((String::new(), Some(via), None));
    }
    routes
}

/// How one apply treats the plan's sections.
enum ApplyMode<'a> {
    /// Every section is applied from the plan itself,
    /// retracting state present only in `previous` (F5).
    Replace { previous: &'a EdgePlan },
    /// Stateful sections converge to the resulting plan;
    /// `host_commands` move line by line.
    Delta {
        apply: &'a EdgePlan,
        retract: &'a EdgePlan,
    },
}

/// The pre-apply snapshot the target restores on failure:
/// the name book and the previous contents of the two
/// files the target owns outright (the host-config sink
/// and the assembled zebra-rs document), plus — ED-10 —
/// the previous bytes and permission bits of every host
/// file the target has provisioned or the incoming plan
/// carries, and of the provisioning record itself. The
/// multilink component snapshots its own state
/// internally, and the file record only moves after
/// everything else succeeded.
struct Snapshot {
    names: NameBook,
    /// The NM connection record's previous bytes (AG-11),
    /// restored on failure like the host-files record:
    /// the next apply then re-converges idempotently
    /// from the authoritative previous record.
    nm_record: Option<Vec<u8>>,
    host_file: Option<Vec<u8>>,
    zebra_file: Option<Vec<u8>>,
    host_files: Vec<HostFileSnapshot>,
    host_files_record: Option<Vec<u8>>,
}

/// One host file's snapshotted state (ED-10): its path
/// and, when the file existed, its previous bytes and
/// permission bits (`None` = the file was absent).
type HostFileSnapshot = (PathBuf, Option<(Vec<u8>, u32)>);

/// The generic real [`PlanTarget`] (ED-01). See the
/// module documentation for the executor discipline.
pub struct RealTarget {
    runner: Box<dyn CommandRunner>,
    vpp: Box<dyn VppApiOps>,
    fallback: FileTarget,
    multilink: Option<MultilinkTarget>,
    kernel_ml: Option<crate::kernelml::KernelMultilinkTarget>,
    cradle_ml: Option<crate::cradleml::CradleMultilinkTarget>,
    /// The cradle tcx punt component (F68/F74),
    /// composed only on the cradle data plane with
    /// the real target. A plan carrying a punt
    /// section without this composed fails by name:
    /// applying cradle without the punt is the F68
    /// blackhole behind a green apply.
    punt: Option<Box<dyn crate::cradlepunt::PuntOps>>,
    cfg: TargetConfig,
    names: NameBook,
    /// Detected management interface, persisted in the
    /// state directory so a later dataplane default
    /// route cannot re-define it (F5).
    detected_management: Option<String>,
    plane: ControlPlane,
    dataplane: DataPlane,
}

impl RealTarget {
    /// A real target over the given seams. `state_dir` is
    /// the agent state directory (the file record and the
    /// name book live there); `multilink` is the composed
    /// multilink component, when the caller built one.
    pub fn new(
        runner: Box<dyn CommandRunner>,
        vpp: Box<dyn VppApiOps>,
        state_dir: impl AsRef<Path>,
        cfg: TargetConfig,
        plane: ControlPlane,
        dataplane: DataPlane,
        multilink: Option<MultilinkTarget>,
    ) -> Result<Self, ApplyError> {
        let state_dir = state_dir.as_ref();
        let detected_management = fs::read_to_string(state_dir.join("management-interface.txt"))
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty());
        // F11: explicit operator mappings seed the book
        // as manual records (lab veth names the inventory
        // cannot derive); the management interface is
        // refused as a mapping target.
        let mut names = NameBook::load(state_dir);
        let management = cfg
            .management_interface
            .as_deref()
            .or(detected_management.as_deref());
        let (changed, refused) = names.seed_explicit_map(&cfg.interface_map, management);
        for refusal in &refused {
            eprintln!("reflexion-agent: {refusal}");
        }
        if changed {
            let _ = names.save(state_dir);
        }
        Ok(RealTarget {
            runner,
            vpp,
            fallback: FileTarget::new(state_dir)?,
            multilink,
            kernel_ml: None,
            cradle_ml: None,
            punt: None,
            cfg,
            names,
            detected_management,
            plane,
            dataplane,
        })
    }

    /// Composes the kernel-plane multilink steering
    /// component (ED-07): on kernel data planes the
    /// plan's multilink lines are converged as route
    /// steering by this component, through this target's
    /// runner, in the same apply position the VPP
    /// multilink component holds on VPP planes.
    pub fn set_kernel_multilink(&mut self, target: crate::kernelml::KernelMultilinkTarget) {
        self.kernel_ml = Some(target);
    }

    /// Composes the cradle-plane multilink steering
    /// component (ED-08): on the cradle data plane the
    /// plan's multilink lines are converged as zebra-rs
    /// static routes merged into the document this
    /// target applies (the sync-engine-owned injection
    /// channel; the document stays single-writer).
    pub fn set_cradle_multilink(&mut self, target: crate::cradleml::CradleMultilinkTarget) {
        self.cradle_ml = Some(target);
    }

    /// Composes the cradle tcx punt component
    /// (F68/F74): on the cradle data plane the plan's
    /// punt section is converged around the zebra-rs
    /// document apply (preflight before anything
    /// moves, attach+map after the host commands and
    /// before the document, detach+order-verify after
    /// it).
    pub fn set_cradle_punt(&mut self, ops: Box<dyn crate::cradlepunt::PuntOps>) {
        self.punt = Some(ops);
    }

    /// The punt desired state for `plan`, with the
    /// runtime-collected local addresses folded in:
    /// the plan record carries the static half, and
    /// DHCP/RA/SLAAC addresses only exist on the host,
    /// so `ip -json addr` (through the runner seam)
    /// contributes every address on the desired
    /// interfaces at converge time. A collection
    /// failure is journaled by name and convergence
    /// proceeds on the static half — the runtime
    /// re-convergence tick retries, and failing the
    /// whole apply over an inventory hiccup would
    /// wedge configuration behind it; the static set
    /// still covers every address the plan programs.
    /// Routed-port MACs (F76) are the exception: a
    /// routed interface whose MAC cannot be collected
    /// would leave its IPv4 on cradle's netfilter-
    /// bypassing stage — the tranche-35 fail-open —
    /// so that fails by name instead of converging
    /// around the hole.
    fn punt_desired(&mut self, plan: &EdgePlan) -> Result<crate::cradlepunt::CradlePunt, String> {
        let mut desired = plan.cradle_punt.clone();
        if desired.is_empty() {
            return Ok(desired);
        }
        let mut routed_collected: Vec<String> = Vec::new();
        match self.run(&["ip", "-json", "addr"]) {
            Ok(output) if output.success => {
                match serde_json::from_str::<serde_json::Value>(&output.stdout) {
                    Ok(value) => {
                        if let Some(items) = value.as_array() {
                            for item in items {
                                let Some(name) =
                                    item.get("ifname").and_then(serde_json::Value::as_str)
                                else {
                                    continue;
                                };
                                let is_svi =
                                    desired.svi_interfaces.iter().any(|svi| svi == name);
                                let is_routed =
                                    desired.routed_interfaces.iter().any(|r| r == name);
                                if !is_svi && !is_routed {
                                    continue;
                                }
                                if let Some(mac) = item
                                    .get("address")
                                    .and_then(serde_json::Value::as_str)
                                    .and_then(crate::cradlepunt::parse_mac)
                                {
                                    if is_svi {
                                        desired.local_macs.push(mac);
                                    }
                                    if is_routed {
                                        desired.routed_macs.push(mac);
                                        routed_collected.push(name.to_string());
                                    }
                                }
                            }
                        }
                        for (name, addresses) in crate::sysinfo::parse_ip_addr_json(&value) {
                            if !desired.interfaces.contains(&name) {
                                continue;
                            }
                            for cidr in addresses {
                                let bare = cidr.split('/').next().unwrap_or(&cidr);
                                if let Ok(addr) = bare.parse::<std::net::IpAddr>() {
                                    desired.local_addresses.push(addr);
                                }
                            }
                        }
                    }
                    Err(err) => eprintln!(
                        "reflexion-agent: cradle punt runtime address collection:                          cannot parse ip -json addr output ({err}); converging on the                          plan-static local set only (F68/F74)"
                    ),
                }
            }
            Ok(output) => eprintln!(
                "reflexion-agent: cradle punt runtime address collection:                  ip -json addr failed ({}); converging on the plan-static local                  set only (F68/F74)",
                output.stderr.trim()
            ),
            Err(err) => eprintln!(
                "reflexion-agent: cradle punt runtime address collection: {err};                  converging on the plan-static local set only (F68/F74)"
            ),
        }
        let missing: Vec<&str> = desired
            .routed_interfaces
            .iter()
            .map(String::as_str)
            .filter(|name| !routed_collected.iter().any(|got| got == name))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "cradle punt: cannot collect the MAC of routed interface(s) {} from ip -json addr; refusing to converge with their IPv4 left on cradle's netfilter-bypassing stage (F76)",
                missing.join(", ")
            ));
        }
        Ok(desired.normalised())
    }

    /// The composed punt ops, or the named refusal
    /// when a plan wants a punt this target cannot
    /// actuate (composition bug — never a silent
    /// skip). An empty desired set needs no ops:
    /// links die with the process that held them, so
    /// a plane switch's new process has nothing to
    /// detach.
    fn punt_ops(
        &mut self,
        desired: &crate::cradlepunt::CradlePunt,
    ) -> Result<Option<&mut (dyn crate::cradlepunt::PuntOps + 'static)>, String> {
        match &mut self.punt {
            Some(ops) => Ok(Some(&mut **ops)),
            None if desired.is_empty() => Ok(None),
            None => Err(format!(
                "plan carries a cradle punt section for {} but no punt component is                  composed on this target; refusing to apply cradle without the                  multicast/ND/local punt (F68/F74)",
                desired.interfaces.join(", ")
            )),
        }
    }

    /// Whole punt convergence for the runtime/startup
    /// path (see `converge_runtime`).
    fn converge_punt(&mut self, plan: &EdgePlan) -> Result<(), String> {
        let desired = self.punt_desired(plan)?;
        match self.punt_ops(&desired)? {
            Some(ops) => crate::cradlepunt::converge_punt(ops, &desired),
            None => Ok(()),
        }
    }

    /// The control plane this target was built for
    /// (each plan also carries its own; the engine forces
    /// a full sync when they diverge).
    pub fn plane(&self) -> ControlPlane {
        self.plane
    }

    /// The data plane this target was built for.
    pub fn dataplane(&self) -> DataPlane {
        self.dataplane
    }

    /// Records a `dev_id <-> name` association the agent
    /// itself created (design 11.5), persisted in the
    /// name book.
    pub fn register_interface(&mut self, dev_id: &str, name: &str) {
        self.names
            .records
            .insert(dev_id.to_string(), name.to_string());
        // F90: the record is proven on this target's
        // plane family, so a later empty dump on the
        // same family cannot drop it.
        self.names
            .families
            .insert(dev_id.to_string(), self.dataplane.as_str().to_string());
        let _ = self.names.save(&self.cfg.state_dir);
    }

    // -- seam helpers -------------------------------------

    fn run(&mut self, argv: &[&str]) -> Result<CmdOutput, String> {
        self.runner.run(argv, None)
    }

    fn check(output: &CmdOutput, what: &str) -> Result<(), String> {
        if output.success {
            return Ok(());
        }
        let detail = if output.stderr.trim().is_empty() {
            output.stdout.trim()
        } else {
            output.stderr.trim()
        };
        // Command echoes and daemon output can carry
        // key material (a rejected `ipsec sa add` line,
        // a profile show); errors never do (F39).
        Err(format!(
            "{} failed: {}",
            vppgen::redact_secrets(what),
            vppgen::redact_secrets(detail)
        ))
    }

    // -- section executors --------------------------------

    /// Converges the plan's `host_files` (ED-10) to the
    /// resulting plan: files whose content or permission
    /// bits moved are staged-written, recorded files the
    /// plan dropped are removed, and a changed swanctl
    /// configuration is pushed into charon — the removed
    /// connections terminated first (best-effort: charon
    /// may be down and the SA may already be gone, so a
    /// failed terminate is journaled loudly, never
    /// fatal), then `swanctl --load-all`, whose failure
    /// *is* fatal (the configuration on disk would
    /// otherwise silently diverge from the daemon's).
    /// Runs on every apply, like the other stateful
    /// sections; an unchanged file is not rewritten.
    /// Converges the plan's NetworkManager connections
    /// (AG-11) through `nmcli`, against the agent's own
    /// record. The management interface identity is the
    /// configured/detected one (F5); a designated
    /// connection bound to it is refused inside
    /// [`crate::nm::converge`] before anything is
    /// programmed. The desired set is the resulting
    /// plan's, in both apply modes — a stateful section,
    /// like the host files.
    fn exec_nm(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Result<(), String> {
        // Nothing designated, nothing retracted, nothing
        // recorded: NetworkManager is not a dependency
        // of this configuration — skip even the
        // management-interface detection. A recorded
        // connection the plans no longer name still
        // retracts through the convergence below.
        if plan.nm_connections.is_empty()
            && retract.nm_connections.is_empty()
            && !crate::nm::has_recorded_connections(&self.cfg.state_dir)
        {
            return Ok(());
        }
        let management = self.management_interface(plan, retract);
        let nmcli = self.cfg.nmcli.display().to_string();
        crate::nm::converge(
            &mut *self.runner,
            &nmcli,
            &self.cfg.state_dir,
            &plan.nm_connections,
            management.as_deref(),
        )
    }

    fn exec_host_files(&mut self, resulting: &EdgePlan) -> Result<(), String> {
        let record = HostFilesRecord::load(&self.cfg.state_dir)?;
        // The resulting plan's files by path. One path
        // carried twice with different content or modes
        // is a converter bug, not a choice to arbitrate.
        let mut wanted: BTreeMap<&str, &HostFile> = BTreeMap::new();
        for file in &resulting.host_files {
            match wanted.get(file.path.as_str()) {
                Some(existing) if *existing != file => {
                    return Err(format!(
                        "host files: {} is carried twice with different content or modes",
                        file.path
                    ));
                }
                Some(_) => {}
                None => {
                    wanted.insert(file.path.as_str(), file);
                }
            }
        }
        let swanctl_path = self.cfg.swanctl_config_path.display().to_string();
        let new_swan = wanted.get(swanctl_path.as_str()).copied();
        let old_swan_content = fs::read(&self.cfg.swanctl_config_path).ok();
        let swan_changed = match new_swan {
            Some(file) => old_swan_content.as_deref() != Some(file.content.as_bytes()),
            None => {
                old_swan_content.is_some()
                    && record.files.iter().any(|entry| entry.path == swanctl_path)
            }
        };
        for (path, file) in &wanted {
            let path = Path::new(path);
            let current = fs::read(path).ok();
            let current_mode = fs::metadata(path)
                .map(|meta| meta.permissions().mode() & 0o7777)
                .ok();
            if current.as_deref() != Some(file.content.as_bytes())
                || current_mode != Some(file.mode)
            {
                staged_write_mode(path, file.content.as_bytes(), file.mode)?;
            }
        }
        for entry in &record.files {
            if !wanted.contains_key(entry.path.as_str()) {
                match fs::remove_file(&entry.path) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        return Err(format!("cannot remove {}: {err}", entry.path));
                    }
                }
            }
        }
        let new_connections: Vec<String> = new_swan
            .map(|file| parse_swanctl_connection_names(&file.content))
            .unwrap_or_default();
        // The local pair mirror (ED-02a.1, P6-13b)
        // heals on every apply that names a local
        // certificate, not only when the swanctl file
        // changed: after a rotation the configuration
        // is identical but the pair under it is new,
        // and charon must reload. A rewritten mirror
        // counts as a swanctl change for the load
        // below; a missing source pair fails by name.
        let mut mirror_rewritten = false;
        if let Some(file) = new_swan {
            for id in parse_swanctl_local_certificate_ids(&file.content) {
                let swan_root = self
                    .cfg
                    .swanctl_config_path
                    .parent()
                    .and_then(|conf_d| conf_d.parent())
                    .map(|root| root.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/etc/swanctl"));
                if crate::ikev2cert::mirror_to_swanctl(
                    &self.cfg.state_dir.join("ikev2"),
                    &swan_root.join("x509"),
                    &swan_root.join("private"),
                    &id,
                )? {
                    mirror_rewritten = true;
                }
            }
        }
        let swan_changed = swan_changed || mirror_rewritten;
        if swan_changed {
            let swanctl = self.cfg.swanctl.display().to_string();
            for name in &record.swanctl_connections {
                if new_connections.contains(name) {
                    continue;
                }
                match self.run(&[&swanctl, "--terminate", "--ike", name]) {
                    Ok(output) if output.success => {}
                    Ok(output) => eprintln!(
                        "reflexion-agent: swanctl --terminate --ike {name} did not \
                         succeed ({}); its SAs may outlive the configuration",
                        output.stderr.trim()
                    ),
                    Err(err) => eprintln!(
                        "reflexion-agent: swanctl --terminate --ike {name} could \
                         not run ({err}); its SAs may outlive the configuration"
                    ),
                }
            }
            if new_swan.is_some() {
                let output = self.run(&[&swanctl, "--load-all"])?;
                Self::check(&output, "swanctl --load-all")?;
            } else if !record.swanctl_connections.is_empty() {
                eprintln!(
                    "reflexion-agent: the strongSwan configuration was removed \
                     and its connections terminated, but swanctl has no unload \
                     command: the connection definitions stay in charon until \
                     it restarts (ED-10)"
                );
            }
        }
        let new_record = HostFilesRecord {
            files: wanted
                .values()
                .map(|file| HostFileEntry {
                    path: file.path.clone(),
                    mode: file.mode,
                })
                .collect(),
            swanctl_connections: new_connections,
        };
        if new_record != record {
            new_record.save(&self.cfg.state_dir)?;
        }
        Ok(())
    }

    fn exec_vpp_cli(&mut self, lines: &[String]) -> Result<(), String> {
        self.exec_vpp_cli_intent(lines, false)
    }

    /// Runs VPP CLI lines with an apply or retract intent
    /// (F5): re-creating what exists is success on apply,
    /// deleting what is already gone is success on
    /// retract. Retraction attempts every line and
    /// aggregates failures, so one stuck object cannot
    /// leave the rest silently behind.
    fn exec_vpp_cli_intent(&mut self, lines: &[String], retract: bool) -> Result<(), String> {
        let socket = self.cfg.vpp_cli_socket.display().to_string();
        let vppctl = self.cfg.vppctl.display().to_string();
        let mut errors: Vec<String> = Vec::new();
        for line in lines {
            let result = (|| -> Result<(), String> {
                let output = self.run(&[&vppctl, "-s", &socket, line])?;
                let text = format!("{}{}", output.stdout, output.stderr);
                // vppctl exits 0 even for rejected commands;
                // the CLI's own error markers decide (see
                // `vpp_cli_marker_verdict`).
                match vpp_cli_marker_verdict(&text, retract) {
                    Some(Ok(())) => return Ok(()),
                    Some(Err(marker)) => {
                        // F29: the receive-route delete
                        // against a gone loopback parse-
                        // errors on the pinned VPP; the
                        // route died with its interface.
                        if retract && vpp_cli_retract_absent(line, &text) {
                            return Ok(());
                        }
                        return Err(format!(
                            "vpp cli line `{}` rejected ({marker}): {}",
                            vppgen::redact_secrets(line),
                            vppgen::redact_secrets(text.trim())
                        ));
                    }
                    None => {}
                }
                Self::check(&output, &format!("vppctl `{line}`"))
            })();
            if let Err(err) = result {
                // F29: VPP itself is gone (stopped by a
                // plane switch, or crashed): its CLI
                // state died with the process, so the
                // remaining retraction is a named skip,
                // never a wedge. The apply side keeps
                // failing loudly against the dead
                // dataplane.
                if retract && vpp_absent_error(&err) {
                    eprintln!(
                        "reflexion-agent: VPP is unreachable ({err});                          skipping the remaining VPP CLI retraction —                          the displaced state died with the process (F29)"
                    );
                    return Ok(());
                }
                if retract {
                    errors.push(err);
                } else {
                    return Err(err);
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "vpp cli retraction incomplete: {}",
                errors.join("; ")
            ))
        }
    }

    /// Retracts the VPP CLI state present only in the
    /// displaced plan (F5), in reverse construction
    /// order. Lines whose effect the resulting plan
    /// overrides (mtu/mac/state-down/bridge membership)
    /// or whose object a delete below removes need no
    /// command; a line with no known inverse is an
    /// aggregated error, never a silent skip.
    ///
    /// Tunnel deletes are parameter-based (patch 118):
    /// the displaced create lines carry the full
    /// parameters textually, so the inverse is parsed
    /// from them (`create vxlan tunnel src .. dst ..
    /// [src_port ..] vni .. del`, `create gre tunnel
    /// src .. dst .. teb del`) — the pinned VPP has no
    /// name-only tunnel delete. A create whose
    /// normalised parameters are identical to a create
    /// in the resulting plan is not deleted: that is
    /// the spelling-upgrade case (a displaced
    /// `src-port` line against a resulting `src_port`
    /// line for the same tunnel), and deleting it would
    /// kill the surviving tunnel before the apply's
    /// re-create answers already-exists. The state-down
    /// lines name their interfaces themselves, so no
    /// device-name recovery is needed for them; GRE
    /// names are still recovered from the displaced
    /// bridge/state lines for one decision only —
    /// whether a protect line's GRE is itself being
    /// deleted (then the GRE delete removes the
    /// protection with it) or survives unprotected
    /// (then a bare `protect del` is synthesised).
    fn exec_vpp_cli_retract(
        &mut self,
        retract: &[String],
        resulting: &[String],
    ) -> Result<(), String> {
        let mut gre_names: Vec<String> = Vec::new();
        for line in retract {
            let toks: Vec<&str> = line.split_whitespace().collect();
            let name = match toks.as_slice() {
                ["set", "interface", "l2", "bridge", name, ..] => Some(*name),
                ["set", "interface", "state", name, _] => Some(*name),
                _ => None,
            };
            if let Some(name) = name {
                if resulting.iter().any(|line| line.contains(name)) {
                    continue;
                }
                if name.starts_with("gre") && !gre_names.iter().any(|seen| seen == name) {
                    gre_names.push(name.to_string());
                }
            }
        }
        // The resulting plan's tunnel creates, parsed
        // once for the identical-params guard.
        let resulting_vxlan: Vec<VxlanCreate> = resulting
            .iter()
            .filter_map(|line| {
                let toks: Vec<&str> = line.split_whitespace().collect();
                match toks.as_slice() {
                    ["create", "vxlan", "tunnel", ..] => parse_vxlan_create(&toks),
                    _ => None,
                }
            })
            .filter(|create| !create.del)
            .collect();
        let resulting_gre: Vec<GreCreate> = resulting
            .iter()
            .filter_map(|line| {
                let toks: Vec<&str> = line.split_whitespace().collect();
                match toks.as_slice() {
                    ["create", "gre", "tunnel", ..] => parse_gre_create(&toks),
                    _ => None,
                }
            })
            .filter(|create| !create.del)
            .collect();
        let mut commands: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        for line in retract.iter().rev() {
            let toks: Vec<&str> = line.split_whitespace().collect();
            let command: Option<Option<String>> = match toks.as_slice() {
                ["create", "loopback", "interface", "instance", instance] => Some(Some(format!(
                    "delete loopback interface intfc loop{instance}"
                ))),
                ["create", "vxlan", "tunnel", ..] => match parse_vxlan_create(&toks) {
                    // Already a delete (a same-set removal
                    // line in the displaced plan), or the
                    // identical tunnel survives in the
                    // resulting plan: nothing to retract.
                    Some(create) if create.del || resulting_vxlan.contains(&create) => Some(None),
                    Some(create) => Some(Some(create.delete_line())),
                    None => None,
                },
                ["create", "gre", "tunnel", ..] => match parse_gre_create(&toks) {
                    Some(create) if create.del || resulting_gre.contains(&create) => Some(None),
                    Some(create) => Some(Some(create.delete_line())),
                    None => None,
                },
                ["create", "tap", "id", id, ..] => Some(Some(format!("delete tap tap{id}"))),
                ["lcp", "create", name, "host-if", _] => Some(Some(format!("lcp delete {name}"))),
                // The LAN NAT mapped-prefix receive route
                // (F27): deletion repeats the add form
                // with `del`, and deleting an absent route
                // is a silent success on the pinned VPP
                // (probe-verified), so retraction is
                // idempotent.
                ["ip", "route", "add", prefix, "via", "rx-ip4", name] => {
                    Some(Some(format!("ip route del {prefix} via rx-ip4 {name}")))
                }
                ["set", "interface", "ip", "address", name, cidr] => {
                    Some(Some(format!("set interface ip address del {name} {cidr}")))
                }
                ["set", "interface", "state", name, "up"] => {
                    Some(Some(format!("set interface state {name} down")))
                }
                ["set", "interface", "span", src, "destination", _] => {
                    Some(Some(format!("set interface span {src} disable")))
                }
                ["ipsec", "sa", "add", id, ..] => Some(Some(format!("ipsec sa del {id}"))),
                // The protect add, in both spellings: the
                // current `protect add <gre> ..` and the
                // pre-patch-118 verb-less `protect <gre>
                // ..` a displaced old plan may carry.
                ["ipsec", "tunnel", "protect", "add", gre, ..]
                | ["ipsec", "tunnel", "protect", gre, ..]
                    if *gre != "del" =>
                {
                    let re_protected = resulting.iter().any(|line| {
                        let toks: Vec<&str> = line.split_whitespace().collect();
                        matches!(
                            toks.as_slice(),
                            ["ipsec", "tunnel", "protect", "add", name, ..]
                                | ["ipsec", "tunnel", "protect", name, ..]
                                if name == gre && *name != "del"
                        )
                    });
                    if re_protected || gre_names.iter().any(|name| name == gre) {
                        // Re-protected by the resulting
                        // plan, or the GRE delete below
                        // removes the protection with it.
                        Some(None)
                    } else {
                        // The GRE survives but its
                        // protection leaves: synthesise
                        // the bare delete (SA arguments
                        // are a parse error on `protect
                        // del`, patch 118 probe).
                        Some(Some(format!("ipsec tunnel protect del {gre}")))
                    }
                }
                // F47 restore: a physical interface's MTU
                // outlives its plan membership (the tap is
                // deleted with the pair, the VPP interface
                // is not), so leaving the plan restores
                // the 1500 default — unless the resulting
                // plan carries its own MTU line for the
                // interface, which overrides. Loopback and
                // tap devices are deleted by their own
                // retract lines and need no restore.
                ["set", "interface", "mtu", "packet", _, name]
                    if !name.starts_with("loop") && !name.starts_with("tap") =>
                {
                    let overridden = resulting.iter().any(|line| {
                        let toks: Vec<&str> = line.split_whitespace().collect();
                        matches!(
                            toks.as_slice(),
                            ["set", "interface", "mtu", "packet", _, seen] if seen == name
                        )
                    });
                    if overridden {
                        Some(None)
                    } else {
                        Some(Some(format!("set interface mtu packet 1500 {name}")))
                    }
                }
                // Overridden by the resulting plan, removed
                // with their interface, or already a delete
                // the resulting plan supersedes. The
                // anti-replay arms accept both spellings
                // (current `ikev2 profile set ..`, the
                // pre-patch-118 `set ikev2 profile ..`).
                ["set", "interface", "ip", "address", "del", ..]
                | ["set", "interface", "state", _, "down"]
                | ["set", "interface", "mac", "address", ..]
                | ["set", "interface", "mtu", ..]
                | ["set", "interface", "tcp-mss-clamp", ..]
                | ["set", "interface", "l2", ..]
                // F45: the protected GRE's unnumbered
                // IP4 enable leaves with the GRE delete
                // (probe-verified on both VPP pins; there
                // is no `unnumbered .. del` form).
                | ["set", "interface", "unnumbered", ..]
                | ["set", "interface", "span", _, "disable"]
                | ["ikev2", "profile", "set", _, "anti-replay-window", _]
                | ["set", "ikev2", "profile", ..]
                | ["delete", ..]
                | ["lcp", "delete", _]
                | ["ipsec", "tunnel", "protect", "del", _]
                | ["ipsec", "sa", "del", _] => Some(None),
                _ => None,
            };
            match command {
                Some(Some(command)) => {
                    if !commands.contains(&command) {
                        commands.push(command);
                    }
                }
                Some(None) => {}
                None => errors.push(format!(
                    "vpp cli line `{}` has no known retraction",
                    vppgen::redact_secrets(line)
                )),
            }
        }
        if let Err(err) = self.exec_vpp_cli_intent(&commands, true) {
            errors.push(err);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "vpp cli retraction incomplete: {}",
                errors.join("; ")
            ))
        }
    }

    /// Executes the `vpp_api` section with two F39
    /// guards. Preflight: every dispatched line parses
    /// and every IKEv2 setting validates before anything
    /// is programmed, so a malformed proposal fails the
    /// apply with no partial state (tranche 11 created
    /// the profile, then failed on its proposal line).
    /// Cleanup: if the section still fails part-way
    /// (a runtime API error), IKEv2 profiles this run
    /// added are deleted again — the plan record does
    /// not advance on failure, so a profile left behind
    /// is named by no later retract set and would
    /// outlive its tunnel (the tranche-11 residue).
    /// Deleting a profile a re-apply found already
    /// present is convergent the same way: the next
    /// apply of a plan carrying the tunnel re-adds and
    /// re-sets it, and a plan without the tunnel finds
    /// it already gone. The delete is the probed
    /// idempotent form (`ikev2_profile_add_del` delete
    /// answers -1 when absent, classified success).
    fn exec_vpp_api(
        &mut self,
        plan: &EdgePlan,
        lan_nat_needed: bool,
        local_control_needed: bool,
    ) -> Result<(), String> {
        for line in &plan.vpp_api {
            if is_multilink_owned(line)
                || is_lan_nat_line(line)
                || is_qos_line(line)
                || is_appid_line(line)
                || is_local_control_line(line)
                || AclRule::parse_plan_line(line).is_some()
            {
                continue;
            }
            if let ApiOp::Ikev2(Ikev2Op::SetProfile(_, rest)) = parse_api_line(line)? {
                match vppgen::parse_ikev2_setting(&rest)? {
                    Ikev2Setting::IkeProposal {
                        crypto,
                        key_size,
                        integ,
                        dh,
                    } => {
                        vppgen::ikev2_validate_proposal(
                            true,
                            &crypto,
                            key_size,
                            integ.as_deref(),
                            dh.as_deref(),
                        )?;
                    }
                    Ikev2Setting::EspProposal {
                        crypto,
                        key_size,
                        integ,
                    } => {
                        vppgen::ikev2_validate_proposal(
                            false,
                            &crypto,
                            key_size,
                            integ.as_deref(),
                            None,
                        )?;
                    }
                    Ikev2Setting::Id { id_type, value, .. } => {
                        vppgen::ikev2_id_data_typed(id_type.as_deref(), &value)?;
                    }
                    _ => {}
                }
            }
        }
        let mut added_profiles: Vec<String> = Vec::new();
        match self.exec_vpp_api_inner(
            plan,
            lan_nat_needed,
            local_control_needed,
            &mut added_profiles,
        ) {
            Ok(()) => self.ikev2_profile_converge(plan),
            Err(err) => {
                let mut cleanup_errors = Vec::new();
                for profile in added_profiles.iter().rev() {
                    if let Err(cleanup) = self.vpp.ikev2(&Ikev2Op::DelProfile(profile.clone())) {
                        cleanup_errors.push(format!(
                            "ikev2 profile {profile} cleanup delete failed: {cleanup}"
                        ));
                    }
                }
                if cleanup_errors.is_empty() {
                    Err(err)
                } else {
                    Err(format!("{err}; {}", cleanup_errors.join("; ")))
                }
            }
        }
    }

    /// Converges the dataplane's agent-owned IKEv2
    /// profiles to the resulting plan (F42, the F18/F21
    /// re-assert pattern): a `tunnel_<id>` profile (or
    /// the pre-patch-118 `tunnel-<id>` spelling) the
    /// plan no longer names is deleted, and the delete
    /// is verified by reading the profile list back --
    /// acceptance is not effect. Tranche 12 left
    /// `tunnel_1` and its IKE/CHILD SAs in place after
    /// the tunnel deletion applies returned success,
    /// although the pinned VPP deletes a profile with
    /// SAs up (binary-API probe: retval 0, profile and
    /// SAs gone; re-delete answers the classified -1),
    /// so the residue is healed here on every apply
    /// whatever step missed it, and a delete that does
    /// not take fails the apply by name instead of
    /// silently persisting. Profiles outside the
    /// agent's naming are the operator's and are never
    /// touched. Only names are read from the dump; the
    /// auth data in the rows is never parsed (F39).
    fn ikev2_profile_converge(&mut self, plan: &EdgePlan) -> Result<(), String> {
        let resulting: Vec<String> = plan
            .vpp_api
            .iter()
            .filter_map(|line| match parse_api_line(line) {
                Ok(ApiOp::Ikev2(op)) => Some(op.profile().to_string()),
                _ => None,
            })
            .collect();
        let held = self.vpp.ikev2_profile_names()?;
        let residue: Vec<String> = held
            .into_iter()
            .filter(|name| agent_owned_ikev2_profile(name) && !resulting.contains(name))
            .collect();
        if residue.is_empty() {
            return Ok(());
        }
        for profile in &residue {
            eprintln!(
                "reflexion-agent: deleting IKEv2 profile {profile}: \
                 the resulting plan no longer names it (F42 convergence)"
            );
            self.vpp.ikev2(&Ikev2Op::DelProfile(profile.clone()))?;
        }
        let remaining: Vec<String> = self
            .vpp
            .ikev2_profile_names()?
            .into_iter()
            .filter(|name| residue.contains(name))
            .collect();
        if remaining.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "ikev2 profile convergence incomplete: {} still present \
                 after delete; the tunnel deletion did not take (F42)",
                remaining.join(", ")
            ))
        }
    }

    fn exec_vpp_api_inner(
        &mut self,
        plan: &EdgePlan,
        lan_nat_needed: bool,
        local_control_needed: bool,
        added_profiles: &mut Vec<String>,
    ) -> Result<(), String> {
        let lines = &plan.vpp_api;
        // LAN NAT lines are paired into rules first and
        // converged once, at section level (the pairing
        // is the translator's rule structure; see
        // LanNatRule).
        let mut lan_rules: Vec<LanNatRule> = Vec::new();
        // QoS lines are grouped the same way: the
        // traffic map is section-global, and a policy's
        // lines for one interface form one record (see
        // QosPolicyIface).
        let mut qos_map: Vec<(String, String, String)> = Vec::new();
        let mut qos_policies: Vec<QosPolicyIface> = Vec::new();
        // Application-identification lines (ED-11) are
        // grouped the same way again (see AppIdApp).
        let mut appid_apps: Vec<AppIdApp> = Vec::new();
        let mut appid_attaches: Vec<String> = Vec::new();
        // Local-control lines (F46) group the same way:
        // the desired interface set for the plugin
        // convergence below.
        let mut local_control_ifaces: Vec<String> = Vec::new();
        for line in lines {
            match parse_lan_nat_line(line)? {
                Some(LanNatLine::Src(rule)) => lan_rules.push(rule),
                Some(LanNatLine::Dst {
                    match_prefix,
                    action_prefix,
                }) => {
                    let rule = lan_rules
                        .last_mut()
                        .filter(|rule| rule.dst_match.is_none())
                        .ok_or_else(|| {
                            format!(
                                "lan-nat: dst line `{}` has no unpaired src line",
                                vppgen::redact_secrets(line)
                            )
                        })?;
                    rule.dst_match = Some(match_prefix);
                    rule.dst_action = Some(action_prefix);
                }
                None => {}
            }
            match parse_qos_line(line)? {
                Some(QosLine::TrafficMap {
                    class,
                    importance,
                    queue,
                }) => qos_map.push((class, importance, queue)),
                Some(other) => qos_group(&mut qos_policies, other),
                None => {}
            }
            parse_appid_line(line, &mut appid_apps, &mut appid_attaches)?;
            if let Some(interface) = parse_local_control_line(line)? {
                if !local_control_ifaces.contains(&interface) {
                    local_control_ifaces.push(interface);
                }
            }
        }
        // A policy interface the appid section attaches
        // classification on has its shared
        // classification policer superseded by the
        // per-importance threshold policers (ED-11).
        if !appid_apps.is_empty() {
            for policy in &mut qos_policies {
                if appid_attaches.contains(&policy.interface) {
                    policy.classification_attached = true;
                }
            }
        }
        // ACL definition lines are grouped per tag and
        // replaced once, at the tag's first line; the
        // multilink-owned lines are not dispatched here.
        let mut groups: Vec<(String, Vec<AclRule>)> = Vec::new();
        for line in lines {
            if is_multilink_owned(line)
                || is_lan_nat_line(line)
                || is_qos_line(line)
                || is_appid_line(line)
                || is_local_control_line(line)
            {
                continue;
            }
            if let Some((tag, rule)) = AclRule::parse_plan_line(line) {
                match groups.iter_mut().find(|(name, _)| *name == tag) {
                    Some((_, rules)) => rules.push(rule),
                    None => groups.push((tag, vec![rule])),
                }
            }
        }
        let mut replaced: Vec<String> = Vec::new();
        for line in lines {
            if is_multilink_owned(line)
                || is_lan_nat_line(line)
                || is_qos_line(line)
                || is_appid_line(line)
                || is_local_control_line(line)
            {
                continue;
            }
            if let Some((tag, _)) = AclRule::parse_plan_line(line) {
                if !replaced.contains(&tag) {
                    let rules = &groups
                        .iter()
                        .find(|(name, _)| *name == tag)
                        .expect("grouped above")
                        .1;
                    self.vpp.acl_replace(&tag, rules)?;
                    replaced.push(tag);
                }
                continue;
            }
            match parse_api_line(line)? {
                ApiOp::AclApply { interface, tag } => self.vpp.acl_apply(&interface, &tag)?,
                ApiOp::NatFeature(feature) => self.vpp.nat44_interface_feature(&feature)?,
                ApiOp::NatMapping(mapping) => self.vpp.nat44_static_mapping(&mapping)?,
                ApiOp::NatIdentity(identity) => self.vpp.nat44_identity_mapping(&identity)?,
                ApiOp::NatInterfaceAddress(interface) => {
                    self.vpp.nat44_interface_address(&interface)?
                }
                ApiOp::NatOutputInterface(interface) => {
                    self.vpp.nat44_output_interface(&interface)?
                }
                ApiOp::Ikev2(op) => {
                    let added = match &op {
                        Ikev2Op::AddProfile(name) => Some(name.clone()),
                        _ => None,
                    };
                    self.vpp.ikev2(&op)?;
                    if let Some(name) = added {
                        if !added_profiles.contains(&name) {
                            added_profiles.push(name);
                        }
                    }
                }
                ApiOp::Vrrp(vr) => self.vpp.vrrp_vr(&vr)?,
            }
        }
        // The LAN NAT convergence runs only when the
        // configuration actually uses the plugin (F6):
        // rules in the resulting plan, rules being
        // retracted, or the applied-state marker saying
        // a previous apply programmed some. With no
        // rules in the resulting plan it converges the
        // plugin to empty, which is what removes a
        // deleted policy from the dataplane; with no
        // use at all the plugin is not touched — its
        // dumps were the tranche-1 failure on a VPP
        // that does not load it.
        if self.dataplane.uses_vpp() {
            if lan_nat_needed {
                let loopback = lan_nat_loopback_name(&plan.vpp_cli);
                self.vpp.lan_nat_converge(&lan_rules, loopback.as_deref())?;
                self.record_lan_nat_applied(!lan_rules.is_empty());
            }
            // The local-control convergence (F46)
            // follows the same discipline: it runs when
            // the resulting or the retracted plan names
            // a NAT WAN, converging the plugin feature
            // to exactly the resulting set (empty when
            // the last NAT WAN leaves, which is what
            // disables it there).
            if local_control_needed {
                self.vpp.local_control_converge(&local_control_ifaces)?;
            }
            // The QoS convergence follows the same
            // discipline: a plan with no qos lines
            // converges the recorded QoS state away.
            self.vpp.qos_converge(&qos_map, &qos_policies)?;
            // The application-identification
            // convergence follows the QoS one (its
            // police scopes read the same policy
            // records; an empty section converges the
            // recorded classification away).
            self.vpp
                .appid_converge(&appid_apps, &appid_attaches, &qos_policies)?;
        }
        Ok(())
    }

    /// Retracts the `vpp_api` state present only in the
    /// displaced plan (F5): ACL detaches and deletes,
    /// NAT44 feature/mapping deletes, IKEv2 profile
    /// deletes, VRRP stop/deletes. The section-converged
    /// families (multilink, LAN NAT, QoS, appid) converge
    /// to the resulting plan in `exec_vpp_api` and need
    /// no line retraction here. Every delete is attempted;
    /// failures aggregate.
    fn exec_vpp_api_retract(
        &mut self,
        retract: &[String],
        resulting: &[String],
    ) -> Result<(), String> {
        let resulting_tags: Vec<String> = resulting
            .iter()
            .filter_map(|line| AclRule::parse_plan_line(line).map(|(tag, _)| tag))
            .collect();
        // Profiles the resulting plan still names (any
        // ikev2 line): a retracted setting for one of
        // these is superseded, never a delete.
        let resulting_profiles: Vec<String> = resulting
            .iter()
            .filter_map(|line| match parse_api_line(line) {
                Ok(ApiOp::Ikev2(op)) => Some(op.profile().to_string()),
                _ => None,
            })
            .collect();
        let mut errors: Vec<String> = Vec::new();
        let mut deleted_tags: Vec<String> = Vec::new();
        let mut deleted_profiles: Vec<String> = Vec::new();
        // F83 (tranche 38): ACL detaches run before any
        // ACL delete. The plan renders definitions before
        // their acl-apply lines, so a single pass in plan
        // order deleted each ACL while it was still
        // applied to its interface and VPP answered -142
        // ACL_IN_USE_INBOUND on every withdrawal, leaving
        // the object behind. Detach every retracted
        // acl-apply first; a tag whose detach genuinely
        // failed is not deleted this round (it would only
        // answer -142 again) and stays recorded for the
        // next apply.
        let mut detach_failed_tags: Vec<String> = Vec::new();
        for line in retract {
            if is_multilink_owned(line)
                || is_lan_nat_line(line)
                || is_qos_line(line)
                || is_appid_line(line)
                || is_local_control_line(line)
            {
                continue;
            }
            if let Ok(ApiOp::AclApply { interface, tag }) = parse_api_line(line) {
                if let Err(err) = self.vpp.acl_detach(&interface, &tag) {
                    if vpp_absent_error(&err) {
                        eprintln!(
                            "reflexion-agent: VPP is unreachable ({err}); \
                             skipping the remaining VPP API retraction — \
                             the displaced state died with the process (F29)"
                        );
                        return Ok(());
                    }
                    if !err.contains("not in the dataplane") {
                        detach_failed_tags.push(tag);
                        errors.push(err);
                    }
                }
            }
        }
        for line in retract {
            if is_multilink_owned(line)
                || is_lan_nat_line(line)
                || is_qos_line(line)
                || is_appid_line(line)
                || is_local_control_line(line)
            {
                continue;
            }
            if let Some((tag, _)) = AclRule::parse_plan_line(line) {
                if !resulting_tags.contains(&tag)
                    && !deleted_tags.contains(&tag)
                    && !detach_failed_tags.contains(&tag)
                {
                    deleted_tags.push(tag.clone());
                    if let Err(err) = self.vpp.acl_delete(&tag) {
                        errors.push(err);
                    }
                }
                continue;
            }
            let result = match parse_api_line(line) {
                // Detached in the first pass above (F83).
                Ok(ApiOp::AclApply { .. }) => Ok(()),
                Ok(ApiOp::NatFeature(feature)) => self.vpp.nat44_interface_feature_delete(&feature),
                Ok(ApiOp::NatMapping(mapping)) => self.vpp.nat44_static_mapping_delete(&mapping),
                Ok(ApiOp::NatIdentity(identity)) => {
                    self.vpp.nat44_identity_mapping_delete(&identity)
                }
                Ok(ApiOp::NatInterfaceAddress(interface)) => {
                    self.vpp.nat44_interface_address_delete(&interface)
                }
                Ok(ApiOp::NatOutputInterface(interface)) => {
                    self.vpp.nat44_output_interface_delete(&interface)
                }
                // Any retracted ikev2 line naming a
                // profile the resulting plan no longer
                // names deletes the profile — not only
                // the add line. A partially created
                // profile (apply failed after the add,
                // F39) can reach retraction through its
                // setting lines alone, with the tunnel
                // already absent; the delete is the
                // probed idempotent form (absent answers
                // -1, classified success), so deleting
                // once per profile is safe.
                // The local key has no unset call
                // upstream; it stays loaded until VPP
                // restarts or a later certificate
                // tunnel replaces it. Retracting the
                // line is a named no-op, not a profile
                // delete.
                Ok(ApiOp::Ikev2(Ikev2Op::SetLocalKey(_))) => Ok(()),
                Ok(ApiOp::Ikev2(op)) => {
                    let profile = op.profile().to_string();
                    if resulting_profiles.contains(&profile) || deleted_profiles.contains(&profile)
                    {
                        Ok(())
                    } else {
                        deleted_profiles.push(profile.clone());
                        self.vpp.ikev2(&Ikev2Op::DelProfile(profile))
                    }
                }
                Ok(ApiOp::Vrrp(vr)) => self.vpp.vrrp_vr_delete(&vr),
                Err(err) => Err(err),
            };
            if let Err(err) = result {
                // F29: VPP itself is gone (stopped by a
                // plane switch, or crashed): every
                // object this retraction names died with
                // the process, so the remaining
                // retraction is a named skip, never a
                // wedge. The apply side keeps failing
                // loudly against the dead dataplane.
                if vpp_absent_error(&err) {
                    eprintln!(
                        "reflexion-agent: VPP is unreachable ({err}); \
                         skipping the remaining VPP API retraction — \
                         the displaced state died with the process (F29)"
                    );
                    return Ok(());
                }
                // F29: the interface the object was
                // attached to is gone (a VPP variant
                // switch renames every interface); the
                // attachment died with it. The delete
                // paths in the production ops already
                // classify this where they resolve the
                // name themselves; this covers the rest.
                if err.contains("not in the dataplane") {
                    continue;
                }
                errors.push(err);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "vpp api retraction incomplete: {}",
                errors.join("; ")
            ))
        }
    }

    /// Stages `commands` as a vtysh config file and
    /// validates it; the daemon is not touched on failure.
    fn frr_validate(&mut self, commands: &[String]) -> Result<(), String> {
        let staging = self.cfg.state_dir.join("frr-staging.conf");
        let mut text = commands.join("\n");
        text.push('\n');
        staged_write(&staging, text.as_bytes())?;
        let vtysh = self.cfg.vtysh.display().to_string();
        let file = staging.display().to_string();
        let output = self.run(&[&vtysh, "-f", &file, "-C"])?;
        Self::check(&output, "vtysh validation of the staged FRR configuration")
    }

    /// Applies `commands` as ONE vtysh invocation
    /// (`configure terminal` + one `-c` per command), then
    /// persists with `write` — only after success.
    fn frr_apply(&mut self, commands: &[String]) -> Result<(), String> {
        if commands.is_empty() {
            return Ok(());
        }
        self.frr_validate(commands)?;
        let vtysh = self.cfg.vtysh.display().to_string();
        let mut argv: Vec<&str> = vec![&vtysh, "-c", "configure terminal"];
        for command in commands {
            argv.push("-c");
            argv.push(command);
        }
        let output = self.frr_daemon_run(&argv)?;
        Self::check(&output, "vtysh apply")?;
        let output = self.frr_daemon_run(&[&vtysh, "-c", "write"])?;
        Self::check(&output, "vtysh write")
    }

    /// Runs one daemon-facing vtysh invocation, riding
    /// out the FRR-unavailable window (finding F44):
    /// tranche 13's tunnel apply landed while systemd
    /// restarted a watchdog-killed FRR, vtysh answered
    /// `failed to connect to any daemons`, and the
    /// apply 502'd with the VPP tunnel already
    /// installed and the DIA route still in place —
    /// half-installed until a later apply happened to
    /// land after FRR stabilised. That exact outcome
    /// is retried within
    /// [`TargetConfig::frr_unavailable_budget`]; the
    /// invocation is idempotent configuration, so a
    /// retry after a partial daemon-side application
    /// converges instead of duplicating. Every other
    /// outcome returns immediately — a configuration
    /// error must not be retried into a timeout.
    fn frr_daemon_run(&mut self, argv: &[&str]) -> Result<CmdOutput, String> {
        let deadline = std::time::Instant::now() + self.cfg.frr_unavailable_budget;
        loop {
            let output = self.run(argv)?;
            if output.success || !frr_unavailable(&format!("{} {}", output.stdout, output.stderr)) {
                return Ok(output);
            }
            if std::time::Instant::now() >= deadline {
                return Ok(output);
            }
            eprintln!(
                "reflexion-agent: FRR is unavailable ({}); retrying vtysh \
                 within the F44 budget",
                output.stderr.trim()
            );
            std::thread::sleep(self.cfg.frr_retry_interval);
        }
    }

    /// The F44 pre-flight: when this apply will retract
    /// or apply FRR lines, prove the daemons answer
    /// before anything is mutated, riding out a
    /// watchdog restart inside the same budget. The
    /// probe is a zebra read (`show ip route summary`)
    /// through the same vtysh connect path the apply
    /// itself uses. Exhausting the budget fails by
    /// name with nothing applied — the tranche-13
    /// shape was the opposite order (VPP tunnel
    /// installed, then the vtysh failure), which left
    /// the tunnel half-installed behind the 502. A
    /// daemon that dies after the pre-flight is still
    /// covered: the retract/apply/write invocations
    /// retry through [`Self::frr_daemon_run`], and the
    /// file record only advances on full success, so
    /// the next sync re-converges the whole plan.
    fn frr_preflight(&mut self, retract: &EdgePlan, apply_frr: &[String]) -> Result<(), String> {
        if self.plane != ControlPlane::Frr
            || (retract.frr_config.is_empty() && apply_frr.is_empty())
        {
            return Ok(());
        }
        let vtysh = self.cfg.vtysh.display().to_string();
        let output = self.frr_daemon_run(&[&vtysh, "-c", "show ip route summary"])?;
        if output.success {
            return Ok(());
        }
        Err(format!(
            "FRR is unavailable (vtysh probe failed: {} {}); nothing applied \
             (finding F44: the routing daemon is restarting or hung; \
             re-apply once it answers)",
            output.stdout.trim(),
            output.stderr.trim()
        ))
    }

    /// The F47 linux-cp MTU convergence: after the VPP
    /// CLI section has created the pairs, every MTU the
    /// plan desires is set on the host side too and
    /// read back on both sides. Tranche 17: the saved
    /// interface MTU (1500) was consumed by nobody, so
    /// the VPP interface and its tap kept VPP's 9000
    /// default, a manual tap correction was reset to
    /// 9000 by the next apply's linux-cp sync, and OSPF
    /// DBD packets advertising MTU 9000 were rejected
    /// by the 1500 peer. The converter now renders the
    /// MTU onto the VPP interface before `lcp create`;
    /// this step does not rely on linux-cp propagating
    /// it — it sets the tap explicitly (idempotent:
    /// re-setting the same MTU is a no-op) and verifies
    /// the tap by `ip -o link` readback and the VPP
    /// interface by `show interface`, failing the apply
    /// by name on a mismatch instead of returning
    /// success over a pair FRR will misjudge. It runs
    /// before the routing apply, so OSPF/BGP start on
    /// the converged MTU, and on every apply, so manual
    /// drift heals the same way the DIA apply used to
    /// reset it to 9000.
    fn lcp_mtu_converge(&mut self, plan: &EdgePlan) -> Result<(), String> {
        let desired = plan_interface_mtus(plan);
        if desired.is_empty() {
            return Ok(());
        }
        for (name, host, mtu) in &desired {
            let Some(host) = host else { continue };
            let mtu_arg = mtu.to_string();
            let output = self.run(&["ip", "link", "set", "dev", host, "mtu", &mtu_arg])?;
            if !output.success {
                return Err(format!(
                    "linux-cp MTU convergence failed: cannot set tap {host} \
                     (pair of {name}) to MTU {mtu}: {} {} (finding F47)",
                    output.stdout.trim(),
                    output.stderr.trim()
                ));
            }
            let output = self.run(&["ip", "-o", "link", "show", "dev", host])?;
            let actual = parse_ip_link_mtu(&output.stdout);
            if !output.success || actual != Some(*mtu) {
                return Err(format!(
                    "linux-cp MTU readback mismatch: tap {host} (pair of \
                     {name}) reads MTU {actual:?}, desired {mtu} (finding F47)"
                ));
            }
        }
        let socket = self.cfg.vpp_cli_socket.display().to_string();
        let vppctl = self.cfg.vppctl.display().to_string();
        let output = self.run(&[&vppctl, "-s", &socket, "show interface"])?;
        if !output.success {
            return Err(format!(
                "linux-cp MTU readback failed: `show interface` failed: {} {} \
                 (finding F47)",
                output.stdout.trim(),
                output.stderr.trim()
            ));
        }
        let actual = parse_show_interface_mtus(&output.stdout);
        for (name, _, mtu) in &desired {
            let read = actual
                .iter()
                .find(|(seen, _)| seen == name)
                .map(|(_, mtu)| *mtu);
            if read != Some(*mtu) {
                return Err(format!(
                    "linux-cp MTU readback mismatch: VPP interface {name} \
                     reads MTU {read:?}, desired {mtu} (finding F47)"
                ));
            }
        }
        Ok(())
    }

    /// The F44 linux-cp readback: after the FRR apply,
    /// every static route the plan carries must be
    /// present in the VPP FIB as a resolved entry,
    /// waited for within
    /// [`TargetConfig::fib_converge_budget`]. Tranche
    /// 13: after the FRR watchdog restart the DIA
    /// route was absent from the FIB, an apply returned
    /// 200 with ping still failing, and only the second
    /// apply (or elapsed time) brought the route back —
    /// a successful apply proved nothing about the
    /// linux-cp sync hop. The route pre-flight already
    /// proved each nexthop resolves through a dataplane
    /// interface, so a route still absent after the
    /// budget is a sync failure, not a legitimately
    /// inactive route: it fails by name, the file
    /// record does not advance, and the next sync
    /// (escalated to a full replacement) re-asserts the
    /// whole FRR configuration. The LAN NAT
    /// advertisement routes are excluded: their FRR
    /// form is a dummy-device route whose VPP form is
    /// the CLI `via rx-ip4` route (F27/F33), not a
    /// linux-cp sync of the FRR line. Kernel/cradle
    /// plans have no VPP FIB to read back.
    ///
    /// Finding F56 (tranche 22): the first apply after
    /// a VPP restart still failed this readback -- the
    /// F53 preflight waited, the interfaces appeared,
    /// the FRR apply succeeded, and the static routes
    /// never reached the VPP FIB inside the whole 30 s
    /// budget (502, configVersion unchanged); the
    /// watchdog restore that started only after that
    /// apply released the transport, and the second
    /// apply, both converged at once, so an
    /// apply/watchdog race is excluded. Patch 175
    /// read that as "re-asserting the FRR configuration
    /// is the convergence trigger" and made this
    /// readback re-assert inside the same apply;
    /// tranche 23 disproved it (both re-asserts fired,
    /// routes never landed). The actual trigger,
    /// proven from the tranche 21/22 VPP journals, is
    /// the next apply's head-of-apply `lcp lcp-sync
    /// on`: on the first apply no linux-cp pair exists
    /// when that re-assert runs and pair creation does
    /// not sync the interface addresses onto the taps
    /// (no `set_interface_addr` in the journal until
    /// the restore), so the taps have no connected
    /// route, the interface-bound statics stay inactive
    /// in zebra and out of the kernel, and linux-cp
    /// copies nothing. (The route pre-flight never
    /// proved otherwise: interface-bound routes skip
    /// its resolution check.) The apply now re-asserts
    /// lcp-sync after the CLI section creates the pairs
    /// (see `lcp_sync_on`), so the first apply performs
    /// the sync itself. This readback's FRR re-assert
    /// stays as the bounded belt for a genuinely missed
    /// kernel route event: routes still
    /// missing at one-third and at two-thirds of the
    /// budget are negated and re-added through the
    /// validated vtysh apply path, at most twice --
    /// the first point is late enough that a normally
    /// syncing route never triggers it (the fast path
    /// is unchanged, no vtysh call, no added latency)
    /// and early enough to leave two-thirds of the
    /// budget to observe the copy; the second covers
    /// a first re-assert landing in residual churn
    /// while still leaving a third to poll. A failed
    /// re-assert is logged by name and polling
    /// continues: the copy may still land on its own,
    /// and the budget-end error names the attempts.
    /// Converges the plan's WAN default-route candidates
    /// (F60) into the data plane's forwarding FIB, after
    /// the routing daemon applied: VPP planes program
    /// the candidate set directly under the agent's FIB
    /// source (never through FRR/zebra, whose static
    /// default loses to the host RA/DHCP default in the
    /// RIB -- the tranche-24 F60 mechanism); the kernel
    /// plane renders candidates plus a mirror of the
    /// main table's non-default routes into the
    /// forwarding table and points LAN/tunnel ingress at
    /// it, leaving the management main table untouched;
    /// cradle renders candidates into the zebra-rs
    /// document (merged before the steering routes, see
    /// [`crate::cradleml`]), so nothing remains here.
    /// Runtime facts (learned gateways, carrier, monitor
    /// verdicts) come from the observers' overlay; this
    /// apply is the only route writer. Notes for
    /// candidates that cannot render yet are journaled
    /// by name, never silently dropped, and never fail
    /// the apply (a learned gateway that has not
    /// arrived yet is a state, not an error).
    fn converge_default_routes(
        &mut self,
        plan: &EdgePlan,
        retract: &EdgePlan,
    ) -> Result<(), String> {
        let runtime = crate::defaultroute::load_runtime_state(&self.cfg.state_dir);
        if plan.dataplane.uses_vpp() {
            let (paths, notes) = crate::defaultroute::vpp_paths(&plan.default_routes, &runtime);
            for note in notes {
                eprintln!("reflexion-agent: {note}");
            }
            // Always converge, even with an empty set:
            // a plane switch or a removed WAN must clear
            // the agent source's previous paths, and a
            // VPP restart must re-assert them.
            return self.vpp.default_route_converge(&paths);
        }
        if plan.dataplane == DataPlane::Cradle {
            return Ok(());
        }
        // Kernel plane. With no candidate in the
        // resulting or displaced plan there is nothing
        // to converge or clean up.
        if plan.default_routes.is_empty() && retract.default_routes.is_empty() {
            return Ok(());
        }
        let management = self.management_interface(plan, retract);
        let mut main_routes = Vec::new();
        for family in [
            crate::defaultroute::DefaultRouteFamily::Ipv4,
            crate::defaultroute::DefaultRouteFamily::Ipv6,
        ] {
            let mut argv: Vec<&str> = vec!["ip"];
            if family.is_ipv6() {
                argv.push("-6");
            }
            argv.extend(["-json", "route", "show", "table", "main"]);
            let output = self.run(&argv)?;
            Self::check(&output, "ip route show table main")?;
            main_routes.extend(crate::defaultroute::parse_kernel_routes(
                &output.stdout,
                family,
            ));
        }
        let (desired, notes) = crate::defaultroute::kernel_forwarding_routes(
            &plan.default_routes,
            &runtime,
            &main_routes,
            management.as_deref(),
        );
        for note in notes {
            eprintln!("reflexion-agent: {note}");
        }
        let mut current = Vec::new();
        for family in [
            crate::defaultroute::DefaultRouteFamily::Ipv4,
            crate::defaultroute::DefaultRouteFamily::Ipv6,
        ] {
            let table = crate::defaultroute::KERNEL_FORWARDING_TABLE.to_string();
            let mut argv: Vec<&str> = vec!["ip"];
            if family.is_ipv6() {
                argv.push("-6");
            }
            argv.extend(["-json", "route", "show", "table", &table]);
            let output = self.run(&argv)?;
            // F62: on the first kernel apply (and on a
            // retract-only apply after a reboot) table
            // 199 does not exist yet, and iproute2
            // answers the read with exit 2 and a lone
            // `[` on stdout instead of an empty dump.
            // That one failure is the empty state — the
            // `replace` below creates the table — and
            // its truncated stdout must never reach the
            // parser. Every other failure still fails
            // the apply. The main-table and rule reads
            // keep the strict check: those tables
            // always exist.
            if output.success {
                current.extend(crate::defaultroute::parse_kernel_routes(
                    &output.stdout,
                    family,
                ));
            } else if !absent_table(&output) {
                Self::check(&output, "ip route show forwarding table")?;
            }
        }
        for argv in crate::defaultroute::kernel_route_commands(&desired, &current) {
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            let output = self.run(&refs)?;
            // A delete of a row that vanished meanwhile
            // (device teardown removes its routes) is
            // the desired state already.
            let is_delete = argv.get(2).map(String::as_str) == Some("del")
                || argv.get(3).map(String::as_str) == Some("del");
            if !output.success && !is_delete {
                Self::check(&output, &argv.join(" "))?;
            }
        }
        // Ingress rules: only while candidates exist.
        // With no candidate the forwarding table holds
        // only the mirror, and pointing ingress at it
        // would change plain routing for nothing.
        let desired_interfaces: &[String] = if plan.default_routes.is_empty() {
            &[]
        } else {
            &plan.forwarding_interfaces
        };
        let mut current_rules = Vec::new();
        for family in [
            crate::defaultroute::DefaultRouteFamily::Ipv4,
            crate::defaultroute::DefaultRouteFamily::Ipv6,
        ] {
            let mut argv: Vec<&str> = vec!["ip"];
            if family.is_ipv6() {
                argv.push("-6");
            }
            argv.extend(["rule", "show"]);
            let output = self.run(&argv)?;
            Self::check(&output, "ip rule show")?;
            current_rules.extend(crate::defaultroute::parse_forwarding_rules(
                &output.stdout,
                family,
            ));
        }
        for argv in crate::defaultroute::kernel_rule_commands(desired_interfaces, &current_rules) {
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            let output = self.run(&refs)?;
            if !output.success && !argv.iter().any(|tok| tok == "del") {
                Self::check(&output, &argv.join(" "))?;
            }
        }
        Ok(())
    }

    fn fib_readback(&mut self, plan: &EdgePlan) -> Result<(), String> {
        if self.plane != ControlPlane::Frr || !plan.dataplane.uses_vpp() {
            return Ok(());
        }
        // The checked routes with their full FRR lines
        // (the F56 re-assert replays the line verbatim;
        // IPv6 statics render as `ipv6 route <prefix>
        // ...`, IPv4 as `ip route ...`). Exclusions
        // match the readback's:
        // Null0 and the LAN NAT dummy-device routes.
        let mut checked: Vec<(String, String)> = Vec::new();
        for line in &plan.frr_config {
            let line = line.trim();
            let Some(rest) = line
                .strip_prefix("ip route ")
                .or_else(|| line.strip_prefix("ipv6 route "))
            else {
                continue;
            };
            let mut toks = rest.split_whitespace();
            let Some(prefix) = toks.next() else {
                continue;
            };
            let interface = toks.find(|tok| tok.parse::<std::net::IpAddr>().is_err());
            if interface == Some("Null0") || interface == Some(crate::edge::LAN_NAT_DUMMY) {
                continue;
            }
            let entry = (prefix.to_string(), line.to_string());
            if !checked.contains(&entry) {
                checked.push(entry);
            }
        }
        if checked.is_empty() {
            return Ok(());
        }
        let mut prefixes: Vec<String> = Vec::new();
        for (prefix, _) in &checked {
            if !prefixes.contains(prefix) {
                prefixes.push(prefix.clone());
            }
        }
        let socket = self.cfg.vpp_cli_socket.display().to_string();
        let vppctl = self.cfg.vppctl.display().to_string();
        let started = std::time::Instant::now();
        let deadline = started + self.cfg.fib_converge_budget;
        let reassert_points = [
            started + self.cfg.fib_converge_budget / 3,
            started + self.cfg.fib_converge_budget * 2 / 3,
        ];
        let mut reasserts = 0usize;
        loop {
            let mut missing: Vec<String> = Vec::new();
            for prefix in &prefixes {
                let show = if prefix.contains(':') {
                    format!("show ip6 fib {prefix}")
                } else {
                    format!("show ip fib {prefix}")
                };
                let output = self.run(&[&vppctl, "-s", &socket, &show])?;
                if !output.success || !fib_entry_present(&output.stdout, prefix) {
                    missing.push(prefix.clone());
                }
            }
            if missing.is_empty() {
                return Ok(());
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return Err(format!(
                    "linux-cp route sync did not converge: static route(s) {} \
                     absent from the VPP FIB after the FRR apply and \
                     {reasserts} in-apply FRR re-assert(s) (findings F44/F56; \
                     the next sync re-asserts the full FRR configuration)",
                    missing.join(", ")
                ));
            }
            if reasserts < reassert_points.len() && now >= reassert_points[reasserts] {
                reasserts += 1;
                let mut commands: Vec<String> = Vec::new();
                for (prefix, line) in &checked {
                    if missing.contains(prefix) {
                        commands.push(format!("no {line}"));
                        commands.push(line.clone());
                    }
                }
                eprintln!(
                    "reflexion-agent: linux-cp route sync: static route(s) {} \
                     absent from the VPP FIB; re-asserting the FRR static \
                     route(s) within this apply (attempt {reasserts}/{}; \
                     finding F56)",
                    missing.join(", "),
                    reassert_points.len()
                );
                if let Err(err) = self.frr_apply(&commands) {
                    eprintln!(
                        "reflexion-agent: linux-cp route sync: FRR re-assert \
                         failed ({err}); continuing to poll the VPP FIB \
                         (finding F56)"
                    );
                }
                continue;
            }
            std::thread::sleep(self.cfg.fib_poll_interval);
        }
    }

    /// Applies the resulting FRR lines (full or delta
    /// apply half) as one validated vtysh sequence.
    fn exec_frr_apply(&mut self, lines: &[String]) -> Result<(), String> {
        let commands: Vec<String> = lines
            .iter()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty() && line != "!")
            .collect();
        self.frr_apply(&commands)
    }

    /// Retracts FRR lines (F5, F33): each negation
    /// group from [`negate_frr`] — a whole block with
    /// its header, or one top-level statement — is
    /// validated and applied as ONE vtysh invocation,
    /// so a block child never runs without its context
    /// (tranche 9 validated `no match ip address ...`
    /// and `no redistribute static route-map ...`
    /// alone, both failed as unknown commands, and
    /// every subsequent apply wedged at 502 until a
    /// manual vtysh session and an agent restart).
    /// Groups run in reverse render order (references
    /// before referents, see [`negate_frr`]). A group
    /// whose validation or apply answers with an
    /// absent-state message — the observed
    /// `% Unknown command[4]: ...` validation shape,
    /// `does not exist` / `not found` / `no such` /
    /// `cannot find`, `% Network not in table` for a
    /// route already gone — is the retraction's intent
    /// already satisfied: it succeeds as a named skip
    /// in the journal (the F29 discipline), never a
    /// wedge. The classification is retract-only; the
    /// apply side stays loud. Other failures aggregate
    /// — one stuck group must not leave the remaining
    /// routes installed (the tranche-1 residue resolved
    /// via the management default route) — and name the
    /// group with both output streams (tranche 9's
    /// access-list failure carried its message outside
    /// stderr and surfaced as an empty detail). Runs
    /// before any interface or tunnel teardown, so a
    /// route never outlives the device its nexthop
    /// resolves through.
    ///
    /// A route-map block the resulting plan no longer
    /// carries is deleted whole (`no route-map ...`)
    /// as its own group after its children are negated:
    /// child negation alone leaves an empty permit
    /// entry, which permits everything if anything
    /// references it again. The deletion is a separate
    /// group so its failure cannot take the child
    /// retraction with it. Empty `interface` /
    /// `router` blocks are left as residue — they
    /// permit nothing and deleting them would remove
    /// configuration the plan does not own.
    fn exec_frr_retract(&mut self, retract: &[String], resulting: &[String]) -> Result<(), String> {
        if retract.is_empty() {
            return Ok(());
        }
        let mut groups = negate_frr(retract)?;
        // Whole route-map deletions for blocks absent
        // from the resulting plan, each directly after
        // its block group in execution order.
        let surviving: Vec<&str> = resulting.iter().map(|line| line.trim()).collect();
        let mut with_deletions: Vec<Vec<String>> = Vec::new();
        for group in groups.drain(..) {
            let header = group.first().cloned().unwrap_or_default();
            with_deletions.push(group);
            if header.starts_with("route-map ") && !surviving.contains(&header.as_str()) {
                with_deletions.push(vec![format!("no {header}")]);
            }
        }
        let vtysh = self.cfg.vtysh.display().to_string();
        let mut errors: Vec<String> = Vec::new();
        let mut applied_any = false;
        for group in &with_deletions {
            let label = group.first().cloned().unwrap_or_default();
            let result = (|| -> Result<bool, String> {
                if let Err(err) = self.frr_validate(group) {
                    if frr_retract_absent(&err) {
                        eprintln!(
                            "reflexion-agent: skipping FRR retraction of \
                             `{label}`: already absent ({}) (F33)",
                            err.lines().next().unwrap_or_default()
                        );
                        return Ok(false);
                    }
                    return Err(err);
                }
                let mut argv: Vec<&str> = vec![&vtysh, "-c", "configure terminal"];
                for command in group {
                    argv.push("-c");
                    argv.push(command);
                }
                let output = self.frr_daemon_run(&argv)?;
                if output.success {
                    return Ok(true);
                }
                let detail = format!("{} {}", output.stdout.trim(), output.stderr.trim());
                if frr_retract_absent(&detail) {
                    eprintln!(
                        "reflexion-agent: skipping FRR retraction of \
                         `{label}`: already absent ({}) (F33)",
                        detail.trim().lines().next().unwrap_or_default()
                    );
                    return Ok(false);
                }
                Err(format!("vtysh retract `{label}` failed: {}", detail.trim()))
            })();
            match result {
                Ok(true) => applied_any = true,
                Ok(false) => {}
                Err(err) => errors.push(err),
            }
        }
        if applied_any {
            let output = self.frr_daemon_run(&[&vtysh, "-c", "write"])?;
            if let Err(err) = Self::check(&output, "vtysh write") {
                errors.push(err);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!("frr retraction incomplete: {}", errors.join("; ")))
        }
    }

    fn zebra_path(&self) -> PathBuf {
        self.cfg.state_dir.join("zebra-config.yaml")
    }

    fn exec_zebra(
        &mut self,
        plan: &EdgePlan,
        routing_yaml: &[String],
        had_previous: bool,
    ) -> Result<(), String> {
        let mut doc: Vec<&str> = Vec::new();
        doc.extend(plan.system_config.iter().map(String::as_str));
        doc.extend(routing_yaml.iter().map(String::as_str));
        if doc.is_empty() && !had_previous && !self.zebra_path().exists() {
            return Ok(());
        }
        // An empty resulting document is applied as an
        // empty mapping (F5): zebra-rs configuration is
        // declarative, so `{}` retracts the whole prior
        // document instead of leaving it running.
        let text = if doc.is_empty() {
            "{}\n".to_string()
        } else {
            let mut text = doc.join("\n");
            text.push('\n');
            text
        };
        let path = self.zebra_path();
        staged_write(&path, text.as_bytes())?;
        let vtyctl = self.cfg.vtyctl.display().to_string();
        let file = path.display().to_string();
        let output = self.run(&[&vtyctl, "apply", "--filename", &file])?;
        // F63: a rejected document still exits 0 with
        // `error reply: ...` on stdout, and the vtysh
        // readback form returns brace syntax, never
        // the YAML lines. The shared helpers judge the
        // apply output and verify the native YAML
        // readback (`vtyctl show "show running-config
        // yaml"`) against the document's top-level
        // lines (design 12.2).
        crate::cradleml::check_apply_output(&output)?;
        let output = self.run(&[&vtyctl, "show", "show running-config yaml"])?;
        Self::check(&output, "vtyctl readback")?;
        crate::cradleml::verify_readback(&doc, &output.stdout)?;
        // F66: apply+readback succeed even when the
        // kernel VRF never came up (module missing);
        // assert the VRF exists in zebra's view. Only a
        // top-level declaration triggers the check
        // (F71): a document carrying nested references
        // alone declares nothing, and asserting `fwd`
        // against it fails a retract that correctly
        // withdrew the VRF.
        if crate::defaultroute::declares_forwarding_vrf(doc.iter().copied()) {
            let output = self.run(&[&vtyctl, "show", "show vrf"])?;
            Self::check(&output, "vtyctl show vrf")?;
            if !output
                .stdout
                .split_whitespace()
                .any(|tok| tok == crate::defaultroute::FORWARDING_VRF)
            {
                return Err(format!(
                    "forwarding VRF {} did not come up (show vrf: {}); kernel vrf module missing?",
                    crate::defaultroute::FORWARDING_VRF,
                    output.stdout.trim()
                ));
            }
        }
        Ok(())
    }

    fn exec_host_config(&mut self, lines: &[String]) -> Result<(), String> {
        let path = self.cfg.host_config_path.clone();
        if lines.is_empty() && !path.exists() {
            // Nothing to retract: the sink was never written.
            return Ok(());
        }
        let content = if lines.is_empty() {
            // Convergent retraction: an empty section leaves
            // a comment-only file, so retracted DHCP
            // configuration disappears.
            "# reflexion-agent: no host (DHCP) configuration\n".to_string()
        } else {
            let mut text = lines.join("\n");
            text.push('\n');
            text
        };
        staged_write(&path, content.as_bytes())?;
        // Reload only when the unit exists (the
        // control.rs skip-uninstalled pattern, through
        // the runner seam so it stays testable).
        let unit = self.cfg.host_config_unit.clone();
        let probe = self.run(&["systemctl", "cat", &unit])?;
        if probe.success {
            let output = self.run(&["systemctl", "reload", &unit])?;
            Self::check(&output, &format!("reload of {unit}"))?;
        }
        Ok(())
    }

    fn run_host_argv(&mut self, argv: &[String], line: &str) -> Result<(), String> {
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        let output = self.run(&refs)?;
        if output.success {
            return Ok(());
        }
        // Idempotence by intent (F5, classification
        // completed by F14): re-creating what exists is
        // success for an add; deleting what is already
        // gone is success for a delete. See
        // `host_command_idempotent` for the live shapes
        // (tranche 2's lowercase IPv6 forms included).
        let combined = format!("{}{}", output.stdout, output.stderr);
        if host_command_idempotent(&refs, &combined) {
            return Ok(());
        }
        Err(format!(
            "host command `{line}` failed: {}",
            output.stderr.trim()
        ))
    }

    /// Tears down the tc state this target manages on
    /// the given interfaces: the root qdisc (the HTB
    /// tree), the ingress qdisc (the policer) — the
    /// roots the kernel-family QoS rendering (ED-07)
    /// creates — and the clsact qdisc carrying the
    /// cradle multicast/ND punt filters (F68), on the
    /// physical ports and bridge SVIs alike, since
    /// both name themselves in tc lines and so join
    /// the teardown set the same way. A root that is
    /// not there is success (the rebuild that follows
    /// installs the resulting plan's trees from a
    /// clean slate, which is also what makes a full
    /// re-apply converge changed rates instead of
    /// tolerating them as "File exists").
    ///
    /// The ingress and clsact qdiscs occupy the same
    /// `ffff:` hook mutually exclusively and a delete
    /// names the kind it expects, so both names are
    /// always attempted, ingress first (F69): with
    /// the QoS ingress qdisc installed its delete
    /// succeeds and the clsact delete then finds
    /// nothing (`Cannot find specified qdisc ...`);
    /// with clsact installed the ingress delete is
    /// refused by name (`Invalid qdisc name: must
    /// match existing qdisc.`, classified idempotent
    /// for exactly this shape) and the clsact delete
    /// removes the occupant, filters included. Either
    /// order alone would wedge one plane's second
    /// apply; attempting both, with the mismatch
    /// tolerated only here, converges both, and a
    /// real failure of the occupying kind's delete
    /// still propagates — including on the restore
    /// path, which re-runs this same teardown.
    fn teardown_tc(
        &mut self,
        interfaces: &std::collections::BTreeSet<String>,
    ) -> Result<(), String> {
        for interface in interfaces {
            // Root first, exactly as before: its absent
            // shapes (handle-zero noqueue, cannot-find)
            // are classified, and an `Invalid handle`
            // here is a real failure (an HTB tree may
            // still be installed), never borrowed by
            // the F70 gate below.
            let argv = ["tc", "qdisc", "del", "dev", interface.as_str(), "root"];
            let output = self.run(&argv)?;
            let combined = format!("{}{}", output.stdout, output.stderr);
            if !output.success && !host_command_idempotent(&argv, &combined) {
                return Err(format!(
                    "tc teardown on {interface} failed: {}: {}",
                    argv.join(" "),
                    output.stderr.trim()
                ));
            }
            // Ingress and clsact share the `ffff:` hook
            // (F69): attempt both names and collect the
            // outcomes instead of aborting on the first
            // failure, because F70's absent shape needs
            // both results before it can be judged.
            let mut removed = false;
            let mut invalid_handle: Option<Vec<String>> = None;
            for kind in ["ingress", "clsact"] {
                let argv = ["tc", "qdisc", "del", "dev", interface.as_str(), kind];
                let output = self.run(&argv)?;
                if output.success {
                    removed = true;
                    continue;
                }
                let combined = format!("{}{}", output.stdout, output.stderr);
                if host_command_idempotent(&argv, &combined) {
                    continue;
                }
                // F70 (Phase 6 tranche 29, live): after
                // a retract removed the clsact qdisc and
                // zebra detached the tcx links, the
                // empty hook answers the absent delete
                // with exactly `Error: Invalid handle.`
                // instead of the never-touched device's
                // `Cannot find specified qdisc ...`.
                // That exact shape, on exactly these two
                // argv, is held for the readback gate
                // below; it is not a generic idempotence
                // marker, and no other delete (root
                // included) can borrow it.
                if output.stderr.trim() == "Error: Invalid handle." {
                    invalid_handle = Some(argv.iter().map(|arg| arg.to_string()).collect());
                    continue;
                }
                return Err(format!(
                    "tc teardown on {interface} failed: {}: {}",
                    argv.join(" "),
                    output.stderr.trim()
                ));
            }
            // The readback gate: an Invalid handle is
            // the absent shape only when the hook is
            // proven empty. If either delete succeeded
            // the occupant is already gone. Otherwise
            // `tc qdisc show` must succeed and name no
            // ingress/clsact occupant; a show failure
            // or a remaining occupant propagates the
            // original failure with its argv, so a
            // still-installed clsact tree (whose flower
            // filters would otherwise survive a rebuild
            // tolerated as "File exists") is never
            // masked.
            if let Some(argv) = invalid_handle {
                if !removed {
                    let show = self.run(&["tc", "qdisc", "show", "dev", interface.as_str()])?;
                    let occupied = show.stdout.lines().any(|line| {
                        let mut toks = line.split_whitespace();
                        toks.next() == Some("qdisc")
                            && matches!(toks.next(), Some("ingress" | "clsact"))
                    });
                    if !show.success || occupied {
                        return Err(format!(
                            "tc teardown on {interface} failed: {}: Error: Invalid handle.",
                            argv.join(" ")
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// The recorded prior values of the forwarding
    /// sysctls this target has set (F3): key -> the
    /// value found before the agent first set it. The
    /// agent owns the runtime value while the applied
    /// plan requires forwarding; retraction restores
    /// exactly this, so an operator/Ansible baseline of
    /// 1 is never switched off by a plan change, and a
    /// baseline of 0 does not stay on after the last
    /// routed plan leaves.
    fn forwarding_prior(&self) -> std::collections::BTreeMap<String, String> {
        let path = self.cfg.state_dir.join("forwarding-prior.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save_forwarding_prior(
        &self,
        record: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let path = self.cfg.state_dir.join("forwarding-prior.json");
        if record.is_empty() {
            match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(format!("forwarding record removal failed: {err}")),
            }
        } else {
            let text = serde_json::to_string(record)
                .map_err(|err| format!("forwarding record encode failed: {err}"))?;
            staged_write(&path, text.as_bytes())
        }
    }

    /// Applies one `sysctl -w key=value` plan line,
    /// recording the prior value first when this target
    /// has not set the key before.
    fn apply_sysctl(&mut self, line: &str) -> Result<(), String> {
        let (key, _value) = sysctl_assignment(line)
            .ok_or_else(|| format!("host command `{line}` is not a sysctl assignment"))?;
        let mut record = self.forwarding_prior();
        if !record.contains_key(&key) {
            let output = self.run(&["sysctl", "-n", &key])?;
            if !output.success {
                return Err(format!(
                    "reading sysctl {key} before setting it failed: {}",
                    output.stderr.trim()
                ));
            }
            record.insert(key.clone(), output.stdout.trim().to_string());
            self.save_forwarding_prior(&record)?;
        }
        let argv = split_argv(line)?;
        self.run_host_argv(&argv, line)
    }

    /// Retracts one `sysctl -w key=value` plan line by
    /// restoring the recorded prior value (0 when no
    /// record exists — the value a host that never
    /// routed carries, and the safe direction).
    fn retract_sysctl(&mut self, line: &str) -> Result<(), String> {
        let (key, _value) = sysctl_assignment(line)
            .ok_or_else(|| format!("host command `{line}` is not a sysctl assignment"))?;
        let mut record = self.forwarding_prior();
        let prior = record.remove(&key).unwrap_or_else(|| "0".to_string());
        let restore = format!("sysctl -w {key}={prior}");
        let argv = split_argv(&restore)?;
        self.run_host_argv(&argv, &restore)?;
        self.save_forwarding_prior(&record)
    }

    /// Rebuilds the `ip reflexion` nft table from
    /// `lines` in one atomic transaction: re-applying
    /// `nft add rule` would duplicate rules, so any nft
    /// change rebuilds the whole table, and tranche 38
    /// measured the old flush, delete, then line-by-line
    /// re-add sequence leaking deny-target traffic
    /// untranslated for about 0.2 s per apply while the
    /// table was absent or incomplete. The whole
    /// replacement — create-if-absent, delete, then the
    /// resulting plan's lines — goes to a single
    /// `nft -f -`, which nftables applies as one
    /// transaction: traffic sees either the previous
    /// table or the resulting one, never a partial
    /// table, and a rejected script leaves the previous
    /// table untouched (the failure is named, never a
    /// fail-open). An empty `lines` leaves no table,
    /// which is both a full retraction and the restore
    /// of a previous plan that had none.
    fn rebuild_nft(&mut self, lines: &[String]) -> Result<(), String> {
        let script = nft_rebuild_script(lines)?;
        let output = self.runner.run(&["nft", "-f", "-"], Some(&script))?;
        if output.success {
            return Ok(());
        }
        Err(format!(
            "nft table rebuild failed: {}",
            vppgen::redact_secrets(output.stderr.trim())
        ))
    }

    /// Host-command convergence for both delta and
    /// full replacement (F5): retracted lines invert in
    /// reverse construction order (a tunnel's address
    /// goes before its device), every retraction is
    /// attempted and failures aggregate, then the apply
    /// lines run, then the rebuild-managed families
    /// rebuild from the resulting plan — tc first, nft
    /// last (F14), after the interfaces they name have
    /// converged. A failed retraction rebuilds neither
    /// family: the previous table and tree stay in
    /// place, matching the recorded previous plan the
    /// sync engine keeps authoritative, instead of the
    /// tranche-2 outcome where a failed apply dropped
    /// the nft table and left inconsistent state.
    ///
    /// `previous_tc` is the displaced tree's lines
    /// (ED-18a step 4) and `previous_nft` the displaced
    /// table's lines (F14); each is restored if its
    /// rebuild fails part-way. `converge_listed_wan`
    /// is set on
    /// a full apply entering or leaving the af-packet
    /// variant: every listed WAN netdev then joins the
    /// teardown set even when neither plan names it in
    /// a tc line, so no orphan HTB tree survives a
    /// plane switch or a policy removal the agent did
    /// not witness.
    fn exec_host_delta(
        &mut self,
        apply_lines: &[String],
        retract: &EdgePlan,
        resulting: &EdgePlan,
        previous_tc: &[String],
        previous_nft: &[String],
        converge_listed_wan: bool,
    ) -> Result<(), String> {
        let mut errors: Vec<String> = Vec::new();
        for line in retract.host_commands.iter().rev() {
            if is_nft_line(line) || is_tc_line(line) {
                continue; // rebuild-managed below
            }
            // A forwarding sysctl restores its recorded
            // prior value, never a blind flip (F3).
            if sysctl_assignment(line).is_some() {
                if let Err(err) = self.retract_sysctl(line) {
                    errors.push(err);
                }
                continue;
            }
            // An mtu set has no inverse: the resulting
            // plan's own set overrides it, or the device
            // delete below removes it.
            let toks: Vec<&str> = line.split_whitespace().collect();
            if matches!(toks.as_slice(), ["ip", "link", "set", "dev", _, "mtu", _]) {
                continue;
            }
            match invert_host_command(line) {
                Ok(Some(argv)) => {
                    if let Err(err) = self.run_host_argv(&argv, line) {
                        errors.push(err);
                    }
                }
                Ok(None) => {}
                Err(err) => errors.push(err),
            }
        }
        for line in apply_lines {
            if is_nft_line(line) || is_tc_line(line) {
                continue; // rebuild-managed below
            }
            if sysctl_assignment(line).is_some() {
                self.apply_sysctl(line)?;
                continue;
            }
            let argv = split_argv(line)?;
            self.run_host_argv(&argv, line)?;
        }
        // tc convergence (ED-07, formalised for the
        // af-packet variant in ED-18a step 4): the
        // teardown set is every interface the old or
        // the new plan names in a tc line, plus — on a
        // full apply entering or leaving the variant —
        // every listed WAN netdev, so a tree orphaned
        // by a crashed apply or an unwitnessed policy
        // removal is removed rather than left shaping
        // a port the plan no longer schedules. The
        // management interface is never a teardown
        // target (design section 3.7): a retracted or
        // listed name that is the management interface
        // is skipped loudly, never touched. A rebuild
        // that fails part-way restores the previous
        // tree (teardown, then the displaced lines)
        // before the failure propagates — the apply
        // still fails hard and the sync rollback
        // re-converges the previous plan, but the WAN
        // is never left with a half-built tree in the
        // meantime. Removing already-absent roots is
        // success throughout (idempotent re-apply).
        let listed_wan: Vec<String> = if converge_listed_wan {
            self.cfg.af_packet_wan_interfaces.clone()
        } else {
            Vec::new()
        };
        let tc_touched = apply_lines.iter().any(|line| is_tc_line(line))
            || retract.host_commands.iter().any(|line| is_tc_line(line))
            || !listed_wan.is_empty();
        if tc_touched && errors.is_empty() {
            let mut interfaces: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for line in retract
                .host_commands
                .iter()
                .chain(resulting.host_commands.iter())
                .filter(|line| is_tc_line(line))
            {
                if let Some(interface) = tc_interface_name(line) {
                    interfaces.insert(interface);
                }
            }
            interfaces.extend(listed_wan);
            let management = self
                .cfg
                .management_interface
                .clone()
                .or_else(|| self.detected_management.clone());
            if let Some(management) = &management {
                if interfaces.remove(management) {
                    eprintln!(
                        "reflexion-agent: tc convergence names the management \
                         interface {management}; skipping it — the management \
                         path is never a qdisc teardown target"
                    );
                }
            }
            let rebuild = |target: &mut Self| -> Result<(), String> {
                target.teardown_tc(&interfaces)?;
                for line in resulting.host_commands.iter().filter(|l| is_tc_line(l)) {
                    if management.as_deref() == tc_interface_name(line).as_deref() {
                        continue;
                    }
                    let argv = split_argv(line)?;
                    target.run_host_argv(&argv, line)?;
                }
                Ok(())
            };
            if let Err(err) = rebuild(self) {
                let restore = (|| -> Result<(), String> {
                    self.teardown_tc(&interfaces)?;
                    for line in previous_tc {
                        if management.as_deref() == tc_interface_name(line).as_deref() {
                            continue;
                        }
                        let argv = split_argv(line)?;
                        self.run_host_argv(&argv, line)?;
                    }
                    Ok(())
                })();
                return Err(match restore {
                    Ok(()) => format!("{err}; previous tc tree restored"),
                    Err(restore_err) => {
                        format!("{err}; restoring the previous tc tree also failed: {restore_err}")
                    }
                });
            }
        }
        // nft convergence last (F14): only once the
        // retraction, the apply lines and the tc
        // rebuild have all succeeded is the previous
        // table dropped, and a rebuild that fails
        // part-way restores the previous table before
        // the failure propagates — the tc discipline,
        // extended to the firewall. The apply still
        // fails hard and the sync engine records it
        // failed/retryable (and rolls a delta back), but
        // the edge is never left forwarding without the
        // previous plan's table in the meantime.
        let nft_touched = apply_lines.iter().any(|line| is_nft_line(line))
            || retract.host_commands.iter().any(|line| is_nft_line(line));
        if nft_touched && errors.is_empty() {
            let resulting_nft: Vec<String> = resulting
                .host_commands
                .iter()
                .filter(|line| is_nft_line(line))
                .cloned()
                .collect();
            if let Err(err) = self.rebuild_nft(&resulting_nft) {
                return Err(match self.rebuild_nft(previous_nft) {
                    Ok(()) => format!("{err}; previous nft table restored"),
                    Err(restore_err) => format!(
                        "{err}; restoring the previous nft table also failed: {restore_err}"
                    ),
                });
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "host command retraction incomplete: {};                  nft/tc rebuild skipped, previous table and tree left in place",
                errors.join("; ")
            ))
        }
    }

    // -- apply orchestration -------------------------------

    fn snapshot(&self, plan: &EdgePlan) -> Snapshot {
        // The host files in play (ED-10): everything the
        // provisioning record names, plus everything the
        // incoming plan carries.
        let mut paths: std::collections::BTreeSet<PathBuf> = std::collections::BTreeSet::new();
        if let Ok(record) = HostFilesRecord::load(&self.cfg.state_dir) {
            for entry in &record.files {
                paths.insert(PathBuf::from(&entry.path));
            }
        }
        for file in &plan.host_files {
            paths.insert(PathBuf::from(&file.path));
        }
        let host_files = paths
            .into_iter()
            .map(|path| {
                let previous = fs::read(&path).ok().map(|bytes| {
                    let mode = fs::metadata(&path)
                        .map(|meta| meta.permissions().mode() & 0o7777)
                        .unwrap_or(0o644);
                    (bytes, mode)
                });
                (path, previous)
            })
            .collect();
        Snapshot {
            names: self.names.clone(),
            nm_record: fs::read(self.cfg.state_dir.join("nm-connections.json")).ok(),
            host_file: fs::read(&self.cfg.host_config_path).ok(),
            zebra_file: fs::read(self.zebra_path()).ok(),
            host_files,
            host_files_record: fs::read(self.cfg.state_dir.join("host-files.json")).ok(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.names = snapshot.names;
        let _ = self.names.save(&self.cfg.state_dir);
        for (path, previous) in [
            (self.cfg.host_config_path.clone(), snapshot.host_file),
            (self.zebra_path(), snapshot.zebra_file),
        ] {
            match previous {
                Some(bytes) => {
                    let _ = staged_write(&path, &bytes);
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        // The host files and their record (ED-10): bytes
        // and permission bits back, or the file away.
        // charon's loaded state is not part of the
        // snapshot — the sync engine's re-apply of the
        // previous plan re-converges it through
        // `exec_host_files`, the host_config discipline.
        for (path, previous) in &snapshot.host_files {
            match previous {
                Some((bytes, mode)) => {
                    let _ = staged_write_mode(path, bytes, *mode);
                }
                None => {
                    let _ = fs::remove_file(path);
                }
            }
        }
        // The NM connection record (AG-11), 0600 like
        // the convergence write: it carries the secrets.
        let nm_record_path = self.cfg.state_dir.join("nm-connections.json");
        match &snapshot.nm_record {
            Some(bytes) => {
                let _ = staged_write_mode(&nm_record_path, bytes, 0o600);
            }
            None => {
                let _ = fs::remove_file(&nm_record_path);
            }
        }
        let record_path = self.cfg.state_dir.join("host-files.json");
        match &snapshot.host_files_record {
            Some(bytes) => {
                let _ = staged_write(&record_path, bytes);
            }
            None => {
                let _ = fs::remove_file(&record_path);
            }
        }
    }

    fn refresh_names_from_dump(&mut self) {
        if !self.dataplane.uses_vpp() {
            return;
        }
        if let Ok(dump) = self.vpp.sw_interface_dump() {
            for (index, name) in dump {
                self.names.indexes.insert(name, index);
            }
            let _ = self.names.save(&self.cfg.state_dir);
        }
    }

    /// The management interface identity (F5): the
    /// configured designation wins, then the persisted
    /// detection, then a fresh detection from the
    /// default route — excluding every interface the
    /// resulting or displaced plan names, so a dataplane
    /// WAN default route is never mistaken for
    /// management. A fresh detection persists, so later
    /// dataplane state cannot re-define it.
    fn management_interface(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Option<String> {
        if let Some(name) = &self.cfg.management_interface {
            return Some(name.clone());
        }
        if let Some(name) = &self.detected_management {
            return Some(name.clone());
        }
        let mut plan_names = plan_interface_names(plan);
        plan_names.extend(plan_interface_names(retract));
        for argv in [
            vec!["ip", "route", "show", "default"],
            vec!["ip", "-6", "route", "show", "default"],
        ] {
            let Ok(output) = self.run(&argv) else {
                continue;
            };
            if !output.success {
                continue;
            }
            for line in output.stdout.lines() {
                let toks: Vec<&str> = line.split_whitespace().collect();
                if let Some(pos) = toks.iter().position(|tok| *tok == "dev") {
                    if let Some(dev) = toks.get(pos + 1) {
                        if !plan_names.iter().any(|name| name == dev) {
                            let dev = dev.to_string();
                            let _ = staged_write(
                                &self.cfg.state_dir.join("management-interface.txt"),
                                format!("{dev}\n").as_bytes(),
                            );
                            self.detected_management = Some(dev.clone());
                            return Some(dev);
                        }
                    }
                }
            }
        }
        None
    }

    /// Nexthop safety preflight (F5), run after the
    /// dataplane interfaces exist and before the routing
    /// daemon is given the resulting routes: a dataplane
    /// route bound to the management interface is
    /// refused, and an unbound gateway must currently
    /// resolve through a non-management interface that
    /// survives this apply — otherwise installing it
    /// would let an unresolved lab nexthop fall back to
    /// the management default route. The translator
    /// already binds gateways inside the resulting
    /// set's connected subnets; this catches the rest
    /// (DHCP-addressed interfaces, recursive routes).
    /// A refusal fails the sync, which the engine
    /// records as failed and retryable.
    fn route_preflight(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Result<(), String> {
        let routes = plan_static_routes(plan);
        if routes.is_empty() {
            return Ok(());
        }
        let Some(management) = self.management_interface(plan, retract) else {
            // No management default route could be
            // identified; there is no management path for
            // a nexthop to leak onto.
            return Ok(());
        };
        // Nexthops the plan itself binds by
        // construction -- candidate gateways and
        // multilink link gateways merged into the
        // zebra-rs document address-only (the model has
        // no interface leaf, F60) -- are not unbound
        // operator gateways: their egress was decided
        // by the translator / steering usable map,
        // which excludes management.
        let mut bound_vias: Vec<String> = plan
            .default_routes
            .iter()
            .filter_map(|candidate| candidate.nexthop.clone())
            .collect();
        for line in &plan.vpp_api {
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.starts_with(&["multilink", "link", "add"]) {
                if let Some(pos) = toks.iter().position(|tok| *tok == "via") {
                    if let Some(via) = toks.get(pos + 1) {
                        bound_vias.push(via.to_string());
                    }
                }
            }
        }
        let resulting_names = plan_interface_names(plan);
        let retract_only: Vec<String> = plan_interface_names(retract)
            .into_iter()
            .filter(|name| !resulting_names.contains(name))
            .collect();
        for (prefix, via, interface) in routes {
            if let Some(interface) = &interface {
                if *interface == management {
                    return Err(format!(
                        "route {prefix} is bound to the management interface {management}; refusing to install a dataplane route on the management path"
                    ));
                }
                continue;
            }
            let Some(via) = via else {
                continue;
            };
            if bound_vias.contains(&via) {
                continue;
            }
            let argv: Vec<&str> = if via.contains(':') {
                vec!["ip", "-6", "route", "get", &via]
            } else {
                vec!["ip", "route", "get", &via]
            };
            let output = self.run(&argv)?;
            let dev = output.stdout.split_whitespace().collect::<Vec<_>>();
            let dev = dev
                .windows(2)
                .find(|pair| pair[0] == "dev")
                .map(|pair| pair[1].to_string());
            match dev {
                Some(dev) if dev == management => {
                    return Err(format!(
                        "route {prefix} via {via} resolves via the management interface {management}; refusing to install it (unresolved dataplane nexthop)"
                    ));
                }
                Some(dev) if retract_only.contains(&dev) => {
                    return Err(format!(
                        "route {prefix} via {via} resolves via {dev}, which this apply removes; refusing to install it (it would fall back to the management default route)"
                    ));
                }
                Some(_) if output.success => {}
                _ => {
                    return Err(format!(
                        "route {prefix} via {via} does not resolve through a dataplane interface; refusing to install it"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Management-path NAT preflight (F4): a general
    /// outbound NAT rule (masquerade/SNAT in the
    /// postrouting chain) bound to the management
    /// interface is refused — LAN traffic must never be
    /// translated onto, or egress, the management path
    /// because a WAN role was misassigned. Specific
    /// 1:1/port-forward rules name their interface the
    /// same way and are checked too. The management
    /// interface is the configured/detected one (F5);
    /// with none identified there is no management path
    /// to protect.
    fn nat_preflight(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Result<(), String> {
        let mut bound: Vec<String> = Vec::new();
        for line in &plan.host_commands {
            if !is_nft_line(line) {
                continue;
            }
            let toks: Vec<&str> = line.split_whitespace().collect();
            if !toks.contains(&"postrouting") {
                continue;
            }
            if let Some(pos) = toks.iter().position(|tok| *tok == "oifname") {
                if let Some(name) = toks.get(pos + 1) {
                    bound.push(name.trim_matches('"').to_string());
                }
            }
        }
        if bound.is_empty() {
            return Ok(());
        }
        let Some(management) = self.management_interface(plan, retract) else {
            return Ok(());
        };
        if bound.contains(&management) {
            return Err(format!(
                "outbound NAT is bound to the management interface {management}; refusing to translate LAN traffic onto the management path"
            ));
        }
        Ok(())
    }

    /// The marker recording that a previous apply
    /// programmed LAN NAT rules into the plugin (F6):
    /// its presence makes an otherwise rule-free apply
    /// converge the plugin to empty (a deleted policy
    /// leaves the dataplane), and its absence lets a
    /// rule-free apply skip the plugin entirely. The
    /// plugin's own dumps remain the ground truth
    /// whenever convergence does run.
    fn lan_nat_marker(&self) -> PathBuf {
        self.cfg.state_dir.join("lan-nat-applied")
    }

    /// Records whether the plugin now holds rules,
    /// after a successful convergence. Best-effort with
    /// a loud log: a lost marker can only make a later
    /// rule-free apply skip an empty-convergence, which
    /// the next rule-carrying apply re-converges from
    /// the plugin's dumps.
    fn record_lan_nat_applied(&self, applied: bool) {
        let marker = self.lan_nat_marker();
        let result = if applied {
            fs::write(&marker, "1\n")
        } else {
            match fs::remove_file(&marker) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err),
            }
        };
        if let Err(err) = result {
            eprintln!(
                "reflexion-agent: cannot update the LAN NAT applied marker {}: {err}",
                marker.display()
            );
        }
    }

    /// The reflexion-plugin preflight (F6), run before
    /// any state is programmed or retracted: a plan
    /// that uses a reflexion VPP plugin — LAN NAT rules
    /// in the resulting or retracted plan, the
    /// applied-state marker, multilink links/policies
    /// desired or recorded — fails cleanly here when
    /// the plugin is not loaded, naming it, instead of
    /// stopping mid-apply with partial state (the
    /// tranche-1 AF-XDP failure). A plan that uses
    /// neither plugin never touches their messages, so
    /// a plugin-less VPP is a valid dataplane for it.
    /// Returns whether LAN NAT convergence and
    /// local-control convergence must run.
    fn plugin_preflight(
        &mut self,
        plan: &EdgePlan,
        retract: &EdgePlan,
    ) -> Result<(bool, bool), String> {
        if !self.dataplane.uses_vpp() {
            return Ok((false, false));
        }
        let lan_nat_needed = plan.vpp_api.iter().any(|line| is_lan_nat_line(line))
            || retract.vpp_api.iter().any(|line| is_lan_nat_line(line))
            || self.lan_nat_marker().exists();
        if lan_nat_needed && !self.vpp.lan_nat_plugin_present()? {
            return Err(
                "the configuration uses LAN NAT 1:1, but the reflexion-lannat \
                 VPP plugin (reflexion_lannat_plugin.so) is not loaded in VPP; \
                 deploy it from the edge tarball's vpp-plugins/ directory \
                 (the Edge Ansible installs and verifies it), or remove the \
                 LAN NAT policy — nothing was applied"
                    .to_string(),
            );
        }
        // F41: application identification now needs
        // the reflexion-dscp-mark node (the policer
        // mark write misses AF-XDP packets), which
        // rides in the same plugin file; an older
        // build without the mark messages fails here,
        // named, instead of mid-apply.
        let appid_needed = plan.vpp_api.iter().any(|line| is_appid_line(line))
            || retract.vpp_api.iter().any(|line| is_appid_line(line));
        if appid_needed && !self.vpp.dscp_mark_plugin_present()? {
            return Err(
                "the configuration uses application identification, but the \
                 reflexion-dscp-mark node is not loaded in VPP (the updated \
                 reflexion_lannat_plugin.so carries it, F41); deploy it from \
                 the edge tarball's vpp-plugins/ directory (the Edge Ansible \
                 installs and verifies it), or remove the application \
                 policies — nothing was applied"
                    .to_string(),
            );
        }
        // F46: a plan with a NAT WAN needs the
        // reflexion-local-control node, or OSPF (and
        // every other protocol NAT44 cannot translate)
        // addressed to the WAN address dies in NAT44
        // out2in as transit. An older plugin build
        // without the local-control messages fails
        // here, named, instead of mid-apply -- and
        // instead of the silent adjacency failure
        // tranche 16 measured.
        let local_control_needed = plan.vpp_api.iter().any(|line| is_local_control_line(line))
            || retract
                .vpp_api
                .iter()
                .any(|line| is_local_control_line(line));
        if local_control_needed && !self.vpp.local_control_plugin_present()? {
            return Err("the configuration has a NAT WAN interface, but the \
                 reflexion-local-control node is not loaded in VPP (the updated \
                 reflexion_lannat_plugin.so carries it, F46); deploy it from \
                 the edge tarball's vpp-plugins/ directory (the Edge Ansible \
                 installs and verifies it), or disable WAN NAT — nothing was applied"
                .to_string());
        }
        // F42: an ESP-carrying plan (IKEv2 profile lines,
        // or static `ipsec sa add` CLI lines) needs a
        // synchronous crypto engine. Without the
        // vpp-crypto-engines package only the async
        // sw_scheduler registers, IPSec async mode is
        // off, and every ESP packet drops with "crypto
        // engine error" while negotiation succeeds
        // (tranche 12, P6-13e) -- refuse by name before
        // anything is programmed, like the plugin checks
        // above. Only the resulting plan is checked: a
        // retraction-only apply must not need crypto.
        // `show crypto engines` prints a header then one
        // line per engine, name first (pinned probe);
        // there is no binary-API engine dump.
        let esp_needed = plan
            .vpp_api
            .iter()
            .any(|line| matches!(parse_api_line(line), Ok(ApiOp::Ikev2(_))))
            || plan
                .vpp_cli
                .iter()
                .any(|line| line.starts_with("ipsec sa add "));
        if esp_needed {
            let socket = self.cfg.vpp_cli_socket.display().to_string();
            let vppctl = self.cfg.vppctl.display().to_string();
            let output = self.run(&[&vppctl, "-s", &socket, "show crypto engines"])?;
            Self::check(&output, "vppctl `show crypto engines`")?;
            let engines: Vec<&str> = output
                .stdout
                .lines()
                .skip(1)
                .filter_map(|line| line.split_whitespace().next())
                .collect();
            if !engines
                .iter()
                .any(|engine| matches!(*engine, "openssl" | "native" | "ipsecmb"))
            {
                return Err(format!(
                    "the configuration carries ESP (IKEv2/IPsec), but VPP \
                     registers no synchronous crypto engine (only: {}); \
                     ESP would drop every packet with \"crypto engine \
                     error\" while IKEv2 negotiation succeeds. Install \
                     the vpp-crypto-engines package at the pinned VPP \
                     version and restart VPP (the Edge Ansible installs \
                     and verifies it, F42), or remove the tunnel -- \
                     nothing was applied",
                    if engines.is_empty() {
                        "none".to_string()
                    } else {
                        engines.join(", ")
                    }
                ));
            }
        }
        if let Some(multilink) = &mut self.multilink {
            if multilink.needs_plugin(plan) && !multilink.plugin_present()? {
                return Err("the configuration uses multilink, but the reflexion-fwabf \
                     VPP plugin (reflexion_fwabf_plugin.so) is not loaded in \
                     VPP; deploy it from the edge tarball's vpp-plugins/ \
                     directory (the Edge Ansible installs and verifies it), \
                     or remove the multilink policy — nothing was applied"
                    .to_string());
            }
        }
        Ok((lan_nat_needed, local_control_needed))
    }

    /// The `dev_id` -> kernel netdev evidence: the host
    /// inventory under the configured sysfs root, with
    /// explicit `REFLEXION_INTERFACE_MAP` entries
    /// overriding it (lab devices the inventory cannot
    /// derive a `dev_id` for, finding F11). On the
    /// ED-18a hybrid plane a mapping for a WAN `dev_id`
    /// names its physical netdev; the VPP name still
    /// resolves through the dumps.
    fn physical_by_dev_id(&self) -> Vec<(String, String)> {
        let mut evidence: Vec<(String, String)> =
            crate::sysinfo::gather_interfaces(&self.cfg.sys_class_net, None)
                .into_iter()
                .filter_map(|iface| iface.dev_id.map(|dev_id| (dev_id, iface.name)))
                .collect();
        for (dev_id, name) in &self.cfg.interface_map {
            // F32: evidence is keyed in lookup form;
            // a key with no lookup form was refused
            // at seeding and proves nothing here.
            let Ok(dev_id) = normalize_interface_map_key(dev_id) else {
                continue;
            };
            let wanted = crate::afpacket::canonical_dev_id(&dev_id);
            evidence
                .retain(|(candidate, _)| crate::afpacket::canonical_dev_id(candidate) != wanted);
            evidence.push((dev_id, name.clone()));
        }
        evidence
    }

    /// Host netdev link-up re-assert (finding F18),
    /// run at the head of every apply on the planes
    /// whose data netdevs stay kernel-owned: AF_XDP
    /// (`edge_af_xdp_interfaces`) and the ED-18a
    /// hybrid's af-packet WANs
    /// (`edge_af_packet_wan_interfaces`). Ansible owns
    /// provisioning and boot (the
    /// `reflexion-af-xdp` / `reflexion-af-packet-wan`
    /// oneshots bring the listed netdevs up before VPP
    /// starts); the agent owns the runtime, because
    /// only an apply-time re-assert heals a link that
    /// went down after provisioning — tranche 3 left
    /// the AF_XDP host netdevs link-DOWN across a plane
    /// switch with XDP attached and every sync
    /// reporting success while VPP transmit failed.
    /// `ip link set dev <name> up` on an already-up
    /// netdev succeeds, so the re-assert is idempotent
    /// and unconditional; every listed netdev is
    /// attempted and failures are aggregated by name.
    /// Only the explicit list is ever touched (see
    /// [`host_netdev_up_targets`]): the management
    /// interface and `tailscale0` are refused even when
    /// listed. On the AF_XDP plane an empty list
    /// refuses the apply — the plane has no data
    /// netdevs to attach to, and silently applying
    /// anyway is the F18 shape; the af-packet empty
    /// list keeps its existing pre-flight refusal.
    /// Other planes (DPDK owns its NICs, kernel/cradle
    /// addressing brings its devices up) are untouched.
    fn host_netdevs_up(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Result<(), String> {
        let (listed, label) = match plan.dataplane {
            DataPlane::VppAfXdp => {
                if self.cfg.af_xdp_interfaces.is_empty() {
                    return Err("dataplane vpp-af-xdp has an empty AF_XDP interface \
                         list (edge_af_xdp_interfaces / \
                         REFLEXION_AF_XDP_INTERFACES); VPP would attach to \
                         no host netdev and no link could be brought up \
                         (finding F18) — list the kernel-owned data \
                         netdevs (nothing applied)"
                        .to_string());
                }
                (self.cfg.af_xdp_interfaces.clone(), "AF_XDP")
            }
            DataPlane::VppDpdkAfPacketWan => {
                (self.cfg.af_packet_wan_interfaces.clone(), "af-packet WAN")
            }
            _ => return Ok(()),
        };
        let management = self.management_interface(plan, retract);
        let targets = host_netdev_up_targets(&listed, management.as_deref(), label)?;
        let mut failures: Vec<String> = Vec::new();
        for name in &targets {
            match self.run(&["ip", "link", "set", "dev", name, "up"]) {
                Ok(output) if output.success => {}
                Ok(output) => failures.push(format!(
                    "{label} host netdev {name}: `ip link set dev {name} up` \
                     failed ({})",
                    output.stderr.trim()
                )),
                Err(err) => failures.push(format!(
                    "{label} host netdev {name}: cannot run `ip` ({err})"
                )),
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "host netdev link-up failed (nothing applied):\n- {}",
                failures.join("\n- ")
            ))
        }
    }

    /// The F53 interface-readiness pre-flight, run
    /// after the F18 link-up re-assert and before the
    /// F23 attachment check: on a VPP plane, every
    /// physical interface the resulting plan names
    /// (kernel-owned devices excluded -- they never
    /// enter VPP; placeholder resolved names excluded
    /// too -- the flattened-dev_id convention is not
    /// a VPP name and can never appear in the dump,
    /// so waiting on it would conflate the
    /// unresolved-name shape with the startup race
    /// and change nothing else about that apply)
    /// must be present in a live
    /// `sw_interface_dump` before anything is
    /// programmed or retracted. The pinned-VPP probe
    /// proved the race: the binary-API socket
    /// answers before the startup-config exec
    /// creates the AF-XDP interfaces (a ~7s window),
    /// so a first apply/restore landing in that
    /// window ran `set interface ...` lines that
    /// silently no-opped as unknown-interface and
    /// then hard-failed on `lcp create` as unknown
    /// input -- a 502 over a half-programmed plan,
    /// the F44 shape on the VPP side. The dump is
    /// polled within
    /// [`TargetConfig::interface_ready_budget`]
    /// (each poll rides the F51 transparent
    /// reconnect, so a socket that is not up yet is
    /// the same not-ready state as an interface
    /// that is not created yet); a dump error is
    /// not-ready, never fatal by itself, and the
    /// last error is remembered for the expiry
    /// message. Waiting is logged once. Exhausting
    /// the budget fails by name with nothing
    /// applied, listing the missing interfaces, the
    /// budget and the last dump error. A plan
    /// naming no VPP physical interface (kernel /
    /// cradle planes, tunnel-only plans,
    /// kernel-owned devices only) never waits and
    /// never dumps.
    fn interface_readiness_preflight(&mut self, plan: &EdgePlan) -> Result<(), String> {
        if !plan.dataplane.uses_vpp() {
            return Ok(());
        }
        let mut wanted: Vec<String> = Vec::new();
        for iface in &plan.physical_interfaces {
            if iface.kernel_owned || iface.resolved_name == iface.dev_id.replace([':', '.'], "-") {
                continue;
            }
            if !wanted.contains(&iface.resolved_name) {
                wanted.push(iface.resolved_name.clone());
            }
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let deadline = std::time::Instant::now() + self.cfg.interface_ready_budget;
        let mut missing: Vec<String> = wanted.clone();
        let mut last_error: Option<String> = None;
        let mut logged = false;
        loop {
            match self.vpp.sw_interface_dump() {
                Ok(dump) => {
                    missing = wanted
                        .iter()
                        .filter(|name| !dump.iter().any(|(_, seen)| seen == *name))
                        .cloned()
                        .collect();
                    if missing.is_empty() {
                        return Ok(());
                    }
                }
                Err(err) => {
                    last_error = Some(err);
                }
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "VPP interface(s) {} not present in sw_interface_dump \
                     within the interface-readiness budget {:?}; nothing \
                     applied (finding F53: the VPP API socket answers \
                     before the startup-config exec creates the \
                     interfaces, so an apply racing a VPP restart must \
                     wait for them instead of programming against \
                     unknown interfaces; last sw_interface_dump error: \
                     {}; check that VPP finished its startup exec and \
                     created the plan's interfaces -- the interface \
                     map / resolved names included -- then re-apply)",
                    missing.join(", "),
                    self.cfg.interface_ready_budget,
                    last_error.as_deref().unwrap_or("none"),
                ));
            }
            if !logged {
                eprintln!(
                    "reflexion-agent: waiting for VPP interface(s) {} to \
                     appear in sw_interface_dump within the F53 \
                     interface-readiness budget {:?}",
                    missing.join(", "),
                    self.cfg.interface_ready_budget,
                );
                logged = true;
            }
            std::thread::sleep(self.cfg.interface_ready_poll_interval);
        }
    }

    /// AF_XDP attachment detection (finding F23,
    /// maintainer decision 2026-12-21: detection only,
    /// no self-recovery), run at the head of every
    /// apply on the AF_XDP plane, after the F18 link-up
    /// re-assert and before anything is programmed.
    /// Tranche 4: the lab veths were deleted and
    /// recreated under a running VPP, whose AF_XDP
    /// sockets stayed bound to the deleted instances;
    /// applies kept returning success while no frame
    /// moved, and an Ansible re-run at `changed=0` did
    /// not restart VPP or heal it. The production
    /// analogue -- a netdev recreated under a running
    /// VPP -- is the same shape. Each listed netdev
    /// must carry an XDP program on its *current*
    /// instance (`ip -details link show dev <name>`,
    /// see [`xdp_attachment`]); a missing program, a
    /// failed query, or output that does not describe
    /// the netdev fails the apply by name with nothing
    /// applied, aggregated over every listed netdev.
    /// The agent does not recreate interfaces or
    /// restart VPP: recovery stays with the operator /
    /// Ansible, and the failure says so. Other planes
    /// are untouched: DPDK owns its NICs outright (no
    /// kernel netdev to interrogate; a vanished PCI
    /// device is a different shape, recorded in the
    /// register), and the af-packet hybrid already
    /// proves its netdevs through the ED-18a
    /// pre-flight (its stale-socket analogue has no
    /// XDP program to read and is recorded, not fixed
    /// here).
    /// Detaches residual XDP programs from the
    /// plan's dataplane netdevs on the kernel and
    /// cradle planes (finding F90's plane-switch
    /// face, tranche 42).
    ///
    /// Neither plane attaches XDP itself (cradle
    /// attaches TC, the punt is tcx), so an XDP
    /// program on a plan port is residue from the
    /// AF-XDP plane: VPP's driver program stayed
    /// attached across AF-XDP -> kernel and
    /// AF-XDP -> cradle switches and blackholed
    /// all traffic while applies returned 200,
    /// until a manual detach. The earlier
    /// AF-XDP -> cradle-only detach (tranche 26)
    /// missed the kernel plane, relied on the
    /// displaced plan naming the old plane (a
    /// switch through an unassigned shape or an
    /// agent restart loses that), read only the
    /// cradle system-config names, detached only
    /// the driver mode, and logged failures
    /// instead of failing. This runs on every
    /// kernel/cradle apply, over the plan's
    /// physical interfaces, system-config ports
    /// and forwarding interfaces (management, `lo`
    /// and `tailscale0` never touched), detaches
    /// the mode `ip -details` actually reports
    /// (all three modes for `xdpmulti`), and
    /// verifies by readback: a program that is
    /// still attached, or a detach that fails, is
    /// a named apply failure, never a successful
    /// apply over a blackhole. Tranche 43 proved
    /// the program is `bpf_link`-held (VPP's AF_XDP
    /// attach), so the netlink detach is refused
    /// with `Can't replace active BPF XDP link` and
    /// every kernel/cradle apply wedged at 502;
    /// that exact refusal routes to the link
    /// force-detach (`detach_residual_xdp_links`)
    /// and the same readback. A netdev the host
    /// does not list yet (a bridge SVI the host
    /// commands have not created on a first apply)
    /// proves nothing and is skipped by name in
    /// the log; the physical ports exist before
    /// any apply that names them.
    fn detach_residual_xdp(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Result<(), String> {
        if !matches!(plan.dataplane, DataPlane::Kernel | DataPlane::Cradle) {
            return Ok(());
        }
        // Only the already-known management name is
        // excluded: probing for it here would run
        // route lookups on every kernel/cradle apply,
        // and a plan port is by construction a
        // dataplane port, never the management
        // interface the plan does not name.
        let _ = retract;
        let management = self
            .cfg
            .management_interface
            .clone()
            .or_else(|| self.detected_management.clone());
        let mut names: Vec<String> = Vec::new();
        let push = |name: &str, names: &mut Vec<String>| {
            if !name.is_empty()
                && !name.contains('/')
                && name != "lo"
                && name != "tailscale0"
                && management.as_deref() != Some(name)
                && !names.iter().any(|seen| seen == name)
            {
                names.push(name.to_string());
            }
        };
        for iface in &plan.physical_interfaces {
            if !iface.kernel_owned {
                push(&iface.resolved_name.clone(), &mut names);
            }
        }
        for line in &plan.system_config {
            if let Some(name) = line.strip_prefix("- if-name: ") {
                push(name.trim(), &mut names);
            }
        }
        for name in &plan.forwarding_interfaces.clone() {
            push(name, &mut names);
        }
        for name in &names {
            let output = self.run(&["ip", "-details", "link", "show", "dev", name])?;
            if !output.success {
                eprintln!(
                    "reflexion-agent: residual XDP check on {name}: \
                     `ip -details link show dev {name}` failed ({}); \
                     skipping (netdev not created yet?)",
                    output.stderr.trim()
                );
                continue;
            }
            let attachment = match xdp_attachment(&output.stdout, name) {
                Ok(attachment) => attachment,
                Err(err) => {
                    eprintln!("reflexion-agent: residual XDP check on {name}: {err}; skipping");
                    continue;
                }
            };
            let Some(attachment) = attachment else {
                continue;
            };
            let modes: Vec<&str> = match attachment.mode.as_deref() {
                Some("xdpmulti") => vec!["xdp", "xdpgeneric", "xdpoffload"],
                Some(mode @ ("xdp" | "xdpgeneric" | "xdpoffload")) => vec![mode],
                _ => vec!["xdp", "xdpgeneric", "xdpoffload"],
            };
            eprintln!(
                "reflexion-agent: detaching residual XDP program on {name} \
                 (mode {}, prog {:?}) on the {} data plane (F90)",
                attachment.mode.as_deref().unwrap_or("unknown"),
                attachment.prog_name,
                plan.dataplane.as_str()
            );
            let mut link_held = false;
            for mode in modes {
                let output = self.run(&["ip", "link", "set", "dev", name, mode, "off"])?;
                if !output.success {
                    // Tranche 43: VPP's AF-XDP program is
                    // held by a `bpf_link`, and the
                    // netlink detach refuses it with
                    // exactly this kernel extack, ten
                    // applies in a row. That shape (and
                    // only that shape) routes to the
                    // link force-detach below; every
                    // other failure stays the named
                    // apply failure it was.
                    if output.stderr.contains("Can't replace active BPF XDP link") {
                        link_held = true;
                        break;
                    }
                    return Err(format!(
                        "residual XDP detach on {name} ({mode} off) failed: {} (F90)",
                        output.stderr.trim()
                    ));
                }
            }
            if link_held {
                self.detach_residual_xdp_links(name, &attachment)?;
            }
            let output = self.run(&["ip", "-details", "link", "show", "dev", name])?;
            if output.success {
                if let Ok(Some(still)) = xdp_attachment(&output.stdout, name) {
                    return Err(format!(
                        "residual XDP program on {name} is still attached \
                         after detach (mode {}) on the {} data plane; \
                         refusing a successful apply over the \
                         blackhole (F90)",
                        still.mode.as_deref().unwrap_or("unknown"),
                        plan.dataplane.as_str()
                    ));
                }
            }
        }
        Ok(())
    }

    /// Force-detaches the `bpf_link`(s) holding a
    /// residual XDP program on `name` (finding F90,
    /// tranche 43). A link-held attachment cannot be
    /// replaced or removed through netlink -- the
    /// kernel answers `Can't replace active BPF XDP
    /// link` and the attachment lives until the last
    /// link fd closes (VPP holds it) -- but
    /// `BPF_LINK_DETACH` force-detaches it without
    /// killing the owner, which is what
    /// `bpftool link detach id <n>` issues. The ids
    /// come from `bpftool -j link show` filtered to
    /// `type:"xdp"` on this netdev alone (see
    /// [`xdp_link_ids`]); management/`lo`/
    /// `tailscale0` never reach here (the caller
    /// excludes them by name) and no other netdev's
    /// link is a candidate. Every failure -- bpftool
    /// absent (the Edge Ansible playbook installs
    /// it), unparseable listing, no matching link,
    /// a refused detach -- is a named apply failure,
    /// never a silent pass over the blackhole; the
    /// caller still verifies by `ip -details`
    /// readback afterwards.
    fn detach_residual_xdp_links(
        &mut self,
        name: &str,
        attachment: &XdpAttachment,
    ) -> Result<(), String> {
        let output = self
            .run(&["bpftool", "-j", "link", "show"])
            .map_err(|err| {
                format!(
                    "residual XDP program on {name} is held by a bpf_link \
                     and `bpftool -j link show` cannot run ({err}); \
                     install bpftool (the Edge Ansible playbook does) \
                     or detach the link manually (F90)"
                )
            })?;
        if !output.success {
            return Err(format!(
                "residual XDP program on {name} is held by a bpf_link \
                 and `bpftool -j link show` failed: {} (F90)",
                output.stderr.trim()
            ));
        }
        let ids = xdp_link_ids(&output.stdout, name, attachment).map_err(|err| {
            format!(
                "residual XDP program on {name} is held by a bpf_link \
                 but its link id cannot be proven: {err} (F90)"
            )
        })?;
        if ids.is_empty() {
            return Err(format!(
                "residual XDP detach on {name} was refused as \
                 link-held but `bpftool -j link show` lists no XDP \
                 link on {name}; refusing a successful apply over \
                 the blackhole (F90)"
            ));
        }
        for id in ids {
            eprintln!(
                "reflexion-agent: force-detaching residual XDP bpf_link \
                 id {id} on {name} (F90)"
            );
            let id = id.to_string();
            let output = self
                .run(&["bpftool", "link", "detach", "id", &id])
                .map_err(|err| {
                    format!(
                        "residual XDP bpf_link detach on {name} \
                         (bpftool link detach id {id}) cannot run: {err} (F90)"
                    )
                })?;
            if !output.success {
                return Err(format!(
                    "residual XDP bpf_link detach on {name} \
                     (bpftool link detach id {id}) failed: {} (F90)",
                    output.stderr.trim()
                ));
            }
        }
        Ok(())
    }

    fn af_xdp_attachment_check(
        &mut self,
        plan: &EdgePlan,
        retract: &EdgePlan,
    ) -> Result<(), String> {
        if plan.dataplane != DataPlane::VppAfXdp {
            return Ok(());
        }
        let management = self.management_interface(plan, retract);
        let targets =
            host_netdev_up_targets(&self.cfg.af_xdp_interfaces, management.as_deref(), "AF_XDP")?;
        let mut failures: Vec<String> = Vec::new();
        for name in &targets {
            match self.run(&["ip", "-details", "link", "show", "dev", name]) {
                Ok(output) if output.success => match xdp_attachment(&output.stdout, name) {
                    Ok(Some(_)) => {}
                    Ok(None) => failures.push(format!(
                        "AF_XDP host netdev {name} carries no XDP program; \
                         VPP's AF_XDP socket is bound to a previous instance \
                         of this netdev (recreated under a running VPP) or \
                         never attached, so no frame can flow (finding F23) \
                         -- restart VPP (or re-run the Edge Ansible plane \
                         selection) so it re-attaches to the current {name}; \
                         the agent detects this and does not heal it"
                    )),
                    Err(err) => failures.push(format!(
                        "AF_XDP host netdev {name}: cannot prove an XDP \
                         program is attached ({err}) (finding F23)"
                    )),
                },
                Ok(output) => failures.push(format!(
                    "AF_XDP host netdev {name}: `ip -details link show dev \
                     {name}` failed ({}); cannot prove an XDP program is \
                     attached (finding F23)",
                    output.stderr.trim()
                )),
                Err(err) => failures.push(format!(
                    "AF_XDP host netdev {name}: cannot run `ip` ({err}); \
                     cannot prove an XDP program is attached (finding F23)"
                )),
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "AF_XDP attachment check failed (nothing applied):\n- {}",
                failures.join("\n- ")
            ))
        }
    }

    /// linux-cp address-sync re-assert (findings
    /// F21/F56), run at the head of every apply and
    /// again after the plan's CLI section on every VPP
    /// plane (DPDK, AF_XDP, the ED-18a hybrid — the
    /// agent creates `lcp create` pairs on all three,
    /// and FRR/zebra-rs nexthops resolve through the
    /// taps on all three). Tranche 4: nothing anywhere
    /// enabled `lcp-sync`, so the taps (`vpp0`/`vpp1`)
    /// carried no addresses, FRR static routes stayed
    /// inactive (`via 10.10.1.2, vpp0 inactive`) and
    /// never entered the kernel/VPP FIB (P6-03b/04b);
    /// a manual `lcp lcp-sync on` put the addresses on
    /// the taps and routes/ping v4+v6/NAT44/firewall
    /// all passed. Ansible owns provisioning: the
    /// rendered startup.conf carries
    /// `linux-cp { lcp-sync }`, which holds at every
    /// VPP start. The agent owns the runtime, mirroring
    /// the F18 two-layer pattern: `lcp lcp-sync on` is
    /// re-asserted before anything is programmed, so a
    /// VPP started without that configuration — an
    /// older startup.conf, a manual start, an operator
    /// `lcp-sync off` — heals on the next apply/full
    /// sync instead of silently persisting behind
    /// successful syncs (the F19 hole an Ansible-only
    /// fix would leave). There is no binary-API message
    /// for the main sync switch in the pinned VPP
    /// 27.02 (only `lcp_sync_unnumbered_set`); the CLI
    /// is the mechanism, run through the same
    /// `exec_vpp_cli` path as the plan's lines, so a
    /// rejected command (plugin not loaded) fails the
    /// apply naming the line (at the head, before any
    /// plan state is applied). Enabling an
    /// already-enabled sync is a
    /// plain setter in the pinned plugin, so the
    /// re-assert is idempotent and unconditional; it
    /// names no interface and touches no host netdev —
    /// the management interface and `tailscale0` are
    /// never involved. Kernel/cradle plans issue no
    /// such command.
    ///
    /// Finding F56 (tranches 21-23): the head re-assert
    /// alone is not enough on the first apply after a
    /// VPP restart, because no pair exists yet when it
    /// runs and creating a pair does not by itself sync
    /// the VPP interface's addresses onto the tap. The
    /// captured VPP journals show `pair create` (with
    /// `linux-cp/router: Early message received` for the
    /// later pairs) and then no `set_interface_addr`
    /// for the whole first apply; the burst appears
    /// only at the next apply's head re-assert
    /// (watchdog restore / second apply), immediately
    /// before that apply converges. The address-less
    /// tap has no connected route, so an
    /// interface-bound static's nexthop never resolves
    /// in zebra, the route stays inactive and out of
    /// the kernel, and linux-cp copies nothing into
    /// the VPP FIB -- re-asserting the FRR line inside
    /// the readback (patch 175) cannot cure an inactive
    /// nexthop, as tranche 23 proved. The apply
    /// therefore re-asserts once more after the CLI
    /// section has created the pairs (see
    /// `apply_inner`), performing in the first apply
    /// exactly the sync the restore used to perform in
    /// the second.
    fn lcp_sync_on(&mut self, plan: &EdgePlan) -> Result<(), String> {
        if !plan.dataplane.uses_vpp() {
            return Ok(());
        }
        self.exec_vpp_cli(&["lcp lcp-sync on".to_string()])
            .map_err(|err| {
                format!(
                    "linux-cp lcp-sync re-assert failed (findings \
                     F21/F56): {err}"
                )
            })
    }

    /// The ED-18a af-packet pre-flight (step 2, design
    /// sections 4.3 and 5), run before anything is
    /// programmed or retracted — the patch 87 plugin
    /// pre-flight's family. Only a plan targeting the
    /// hybrid plane is judged: switching away from the
    /// variant must never be blocked by the state it is
    /// leaving. Every failure found is aggregated and
    /// named; the apply then fails with nothing
    /// applied. The `tc` availability check lands here:
    /// a variant whose purpose is kernel scheduling
    /// must not apply on a host where `tc` cannot even
    /// answer for the WAN netdev. Step 3 extends the
    /// same pre-flight to the plan's rendered HTB
    /// lines: every tc line must target a listed
    /// physical netdev (never the management
    /// interface, a linux-cp tap or a VPP name), carry
    /// no ingress qdisc (inbound policing stays in
    /// VPP, decision D3) and no `pedit` DSCP assertion
    /// (VPP's egress map marks; a second assertion
    /// would mask a broken marking path) — a plan that
    /// violates any of these refuses here, before
    /// partial application, instead of failing or
    /// silently mis-scheduling mid-apply. There is no
    /// note-counted "QoS applied except scheduling"
    /// outcome on this variant (design section 5): a
    /// tc apply failure that still occurs is a hard
    /// apply failure, and the sync engine's rollback
    /// (patch 85) restores the previous plan, whose
    /// tc lines rebuild its tree.
    fn af_packet_preflight(&mut self, plan: &EdgePlan, retract: &EdgePlan) -> Result<(), String> {
        if plan.dataplane != DataPlane::VppDpdkAfPacketWan {
            return Ok(());
        }
        let listed = self.cfg.af_packet_wan_interfaces.clone();
        let mut refusals: Vec<String> = Vec::new();
        let af_rows = match self.vpp.af_packet_dump() {
            Ok(rows) => Some(rows),
            Err(err) => {
                refusals.push(format!("af-packet interfaces cannot be verified: {err}"));
                None
            }
        };
        let sw_rows = match self.vpp.sw_interface_dump() {
            Ok(rows) => Some(rows),
            Err(err) => {
                refusals.push(format!(
                    "VPP interface names cannot be verified \
                     (sw_interface_dump failed: {err})"
                ));
                None
            }
        };
        let management = if listed.is_empty() {
            self.cfg
                .management_interface
                .clone()
                .or_else(|| self.detected_management.clone())
        } else {
            self.management_interface(plan, retract)
        };
        let physical = self.physical_by_dev_id();
        let check = crate::afpacket::cross_check(
            &listed,
            &plan.physical_interfaces,
            &physical,
            af_rows.as_deref().unwrap_or(&[]),
            sw_rows.as_deref().unwrap_or(&[]),
            management.as_deref(),
        );
        refusals.extend(check.refusals.iter().cloned());
        // Per-netdev state (design section 4.3 item 5
        // and section 5). A listed netdev absent from
        // the inventory is refused here and skipped
        // below, so one missing device does not cascade
        // into a failure per check.
        let inventory = crate::sysinfo::gather_interfaces(&self.cfg.sys_class_net, None);
        for name in &listed {
            if !inventory.iter().any(|iface| &iface.name == name) {
                refusals.push(format!(
                    "af-packet WAN interface {name} is absent from the \
                     host inventory ({}); the listed netdev does not \
                     exist on this box",
                    self.cfg.sys_class_net.display()
                ));
                continue;
            }
            // Admin-down refuses; carrier absence alone
            // does not — the host preparation brings the
            // link up, and a WAN circuit that is merely
            // unplugged must surface as link-down through
            // VPP/FRR/multilink (design section 3.3), not
            // brick unrelated configuration changes.
            match self.netdev_admin_up(name) {
                Ok(true) => {}
                Ok(false) => refusals.push(format!(
                    "af-packet WAN interface {name} is still admin-down \
                     after the agent re-asserted link-up on every listed \
                     WAN netdev (finding F18); the host preparation \
                     (reflexion-af-packet-wan) also brings them up \
                     before VPP starts"
                )),
                Err(err) => refusals.push(format!(
                    "af-packet WAN interface {name}: cannot prove the \
                     link is admin-up ({err})"
                )),
            }
            match self.run(&["ip", "-json", "addr", "show", "dev", name]) {
                Ok(output) if output.success => {
                    match crate::afpacket::global_addresses(&output.stdout, name) {
                        Ok(addresses) if addresses.is_empty() => {}
                        Ok(addresses) => refusals.push(format!(
                            "af-packet WAN interface {name} carries global \
                             address(es) {}; the physical WAN netdev must \
                             carry no IP address (addressing lives on the \
                             VPP interface / linux-cp tap)",
                            addresses.join(", ")
                        )),
                        Err(err) => refusals.push(format!("af-packet WAN interface {name}: {err}")),
                    }
                }
                Ok(output) => refusals.push(format!(
                    "af-packet WAN interface {name}: `ip -json addr show \
                     dev {name}` failed ({}); cannot prove it carries no \
                     global address",
                    output.stderr.trim()
                )),
                Err(err) => refusals.push(format!(
                    "af-packet WAN interface {name}: cannot run `ip` \
                     ({err}); cannot prove it carries no global address"
                )),
            }
            match self.run(&["tc", "qdisc", "show", "dev", name]) {
                Ok(output) if output.success => {}
                Ok(output) => refusals.push(format!(
                    "af-packet WAN interface {name}: `tc qdisc show dev \
                     {name}` failed ({}); tc HTB scheduling cannot be \
                     rendered on this netdev",
                    output.stderr.trim()
                )),
                Err(err) => refusals.push(format!(
                    "af-packet WAN interface {name}: cannot run `tc` \
                     ({err}); tc HTB scheduling is this variant's \
                     purpose and must not be silently absent"
                )),
            }
        }
        // Existence in VPP and qdisc-bypass proof, per
        // resolved WAN (design section 5).
        if af_rows.is_some() {
            for wan in &check.resolved {
                if wan.sw_if_index.is_none() {
                    refusals.push(format!(
                        "af-packet interface for WAN netdev {} ({}) is \
                         missing from VPP (af_packet_dump has no row for \
                         it); the startup exec \
                         (/etc/vpp/af-packet-wan.conf) did not create it \
                         — check af_packet_plugin.so is enabled",
                        wan.physical, wan.dev_id
                    ));
                    continue;
                }
                let Some(vpp_name) = &wan.vpp_name else {
                    if sw_rows.is_some() {
                        refusals.push(format!(
                            "af-packet interface for WAN netdev {} ({}) has \
                             sw_if_index {} but no name in \
                             sw_interface_dump; cannot prove its identity",
                            wan.physical,
                            wan.dev_id,
                            wan.sw_if_index.unwrap_or_default()
                        ));
                    }
                    continue;
                };
                let socket = self.cfg.vpp_cli_socket.display().to_string();
                let vppctl = self.cfg.vppctl.display().to_string();
                let detail = format!("show hardware-interfaces {vpp_name}");
                match self.run(&[&vppctl, "-s", &socket, &detail]) {
                    Ok(output) if output.success => {
                        let text = format!("{}{}", output.stdout, output.stderr);
                        match crate::afpacket::bypass_state(&text, &wan.physical) {
                            crate::afpacket::BypassState::Disabled => {}
                            crate::afpacket::BypassState::Enabled => refusals.push(format!(
                                "qdisc bypass is enabled on af-packet WAN \
                                     interface {vpp_name} (netdev {}); transmit \
                                     would skip the kernel qdisc and tc HTB \
                                     would never schedule — the startup exec \
                                     must create it with qdisc-bypass-disable",
                                wan.physical
                            )),
                            crate::afpacket::BypassState::Unproven => refusals.push(format!(
                                "cannot prove qdisc bypass is disabled on \
                                     af-packet WAN interface {vpp_name} (netdev \
                                     {}): `show hardware-interfaces {vpp_name}` \
                                     carries no Linux PACKET socket identity \
                                     for {}; bypass-on would silently skip tc \
                                     HTB scheduling",
                                wan.physical, wan.physical
                            )),
                        }
                    }
                    Ok(output) => refusals.push(format!(
                        "cannot prove qdisc bypass is disabled on af-packet \
                         WAN interface {vpp_name} (netdev {}): `vppctl \
                         {detail}` failed ({})",
                        wan.physical,
                        output.stderr.trim()
                    )),
                    Err(err) => refusals.push(format!(
                        "cannot prove qdisc bypass is disabled on af-packet \
                         WAN interface {vpp_name} (netdev {}): cannot run \
                         vppctl ({err})",
                        wan.physical
                    )),
                }
            }
        }
        // Step 3: the plan's rendered HTB lines are
        // judged before anything moves (see the
        // method documentation). Retracted tc lines
        // are not judged: tearing down a tree the
        // previous plan rendered must never be blocked
        // by the shape it was rendered in.
        for line in plan.host_commands.iter().filter(|line| is_tc_line(line)) {
            match tc_interface_name(line) {
                Some(interface) if listed.contains(&interface) => {}
                Some(interface) => refusals.push(format!(
                    "tc HTB line targets {interface}, which is not a \
                     listed af-packet WAN netdev; scheduling renders \
                     only on the physical WAN netdevs (never the \
                     management interface, a linux-cp tap or a VPP \
                     name): `{line}`"
                )),
                None => refusals.push(format!(
                    "tc HTB line names no device; refusing to apply \
                     an unjudged scheduling line: `{line}`"
                )),
            }
            if line.split_whitespace().any(|tok| tok == "ingress") {
                refusals.push(format!(
                    "tc ingress qdisc is not rendered on \
                     vpp-dpdk-afpacket-wan (inbound policing stays in \
                     VPP, decision D3): `{line}`"
                ));
            }
            if line.split_whitespace().any(|tok| tok == "pedit") {
                refusals.push(format!(
                    "tc pedit DSCP assertion is not rendered on \
                     vpp-dpdk-afpacket-wan (VPP's qos egress map \
                     marks; asserting twice would mask a broken \
                     marking path): `{line}`"
                ));
            }
        }
        if !refusals.is_empty() {
            return Err(format!(
                "{} (nothing applied):\n- {}",
                crate::afpacket::PREFLIGHT_REFUSAL,
                refusals.join("\n- ")
            ));
        }
        // Proven correspondence is recorded: the
        // physical link of the resolution chain and the
        // VPP indexes, for the steps that follow.
        let mut changed = false;
        for wan in &check.resolved {
            if self.names.physical.get(&wan.dev_id) != Some(&wan.physical) {
                self.names
                    .physical
                    .insert(wan.dev_id.clone(), wan.physical.clone());
                changed = true;
            }
            if let (Some(vpp_name), Some(index)) = (&wan.vpp_name, wan.sw_if_index) {
                if self.names.indexes.get(vpp_name) != Some(&index) {
                    self.names.indexes.insert(vpp_name.clone(), index);
                    changed = true;
                }
            }
        }
        if changed {
            let _ = self.names.save(&self.cfg.state_dir);
        }
        Ok(())
    }

    /// Whether the kernel netdev `name` is admin-up
    /// (`IFF_UP` in its sysfs `flags`), read under the
    /// configured sysfs root.
    fn netdev_admin_up(&self, name: &str) -> Result<bool, String> {
        let path = self.cfg.sys_class_net.join(name).join("flags");
        let text = fs::read_to_string(&path)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        let flags = u64::from_str_radix(text.trim().trim_start_matches("0x"), 16)
            .map_err(|_| format!("unparseable flags {text:?} in {}", path.display()))?;
        Ok(flags & 0x1 != 0)
    }

    /// The SRv6 conversion guard (ED-09a): on a VPP data
    /// plane with the zebra-rs control plane, kernel
    /// routes carrying an `encap seg6` nexthop cannot
    /// reach the VPP FIB — the pinned VPP's linux-nl
    /// plugin imports no seg6 handling at all (verified
    /// against the pinned build: its only encap getter
    /// is MPLS), so linux-cp silently leaves such routes
    /// unconverted and VPP forwards without the
    /// encapsulation, or not at all. The agent never
    /// creates these routes (no verb carries
    /// locator/SID fields); they arrive from zebra-rs's
    /// own SRv6 model or the operator. Refusing the
    /// whole apply for state this configuration did not
    /// create would brick unrelated configuration, so
    /// the guard is a loud, counted warning naming every
    /// affected prefix — never a silent drop. Routes
    /// egressing the management interface are the
    /// kernel's own and are not warned about. A failed
    /// route dump is itself logged, never fatal.
    fn seg6_preflight(&mut self, plan: &EdgePlan, retract: &EdgePlan) {
        if !self.dataplane.uses_vpp() || self.plane != ControlPlane::ZebraRs {
            return;
        }
        let output = match self.run(&["ip", "-6", "route", "show", "table", "all"]) {
            Ok(output) if output.success => output,
            Ok(output) => {
                eprintln!(
                    "reflexion-agent: ED-09a seg6 check: `ip -6 route show` failed: {}",
                    output.stderr.trim()
                );
                return;
            }
            Err(err) => {
                eprintln!("reflexion-agent: ED-09a seg6 check: cannot run `ip`: {err}");
                return;
            }
        };
        let management = self.management_interface(plan, retract);
        let affected: Vec<(String, String)> = seg6_encap_routes(&output.stdout)
            .into_iter()
            .filter(|(_, dev)| Some(dev) != management.as_ref())
            .collect();
        for (prefix, dev) in &affected {
            eprintln!(
                "reflexion-agent: WARNING ED-09a: kernel route {prefix} dev {dev} \
                 carries an SRv6 (encap seg6) nexthop, which linux-cp cannot \
                 convert into VPP (the pinned linux-nl plugin has no seg6 \
                 handling); the VPP FIB does not carry this encapsulation. \
                 Use the cradle data plane for SRv6, or remove the route."
            );
        }
        if !affected.is_empty() {
            eprintln!(
                "reflexion-agent: WARNING ED-09a: {} seg6-encap route(s) are not \
                 converted into VPP on this data plane",
                affected.len()
            );
        }
    }

    fn apply_inner(&mut self, plan: &EdgePlan, mode: ApplyMode) -> Result<(), String> {
        // The displaced state this apply retracts (F5):
        // a delta's retract half, or — for a full
        // replacement — everything the previous plan
        // carried that the resulting plan does not.
        let (
            retract,
            apply_host,
            apply_frr,
            had_previous_zebra,
            previous_tc,
            previous_nft,
            converge_listed,
            displaced_dataplane,
        ) = match &mode {
            ApplyMode::Replace { previous } => (
                diff_plans(previous, plan).1,
                plan.host_commands.clone(),
                plan.frr_config.clone(),
                !previous.routing_yaml.is_empty() || !previous.system_config.is_empty(),
                previous
                    .host_commands
                    .iter()
                    .filter(|line| is_tc_line(line))
                    .cloned()
                    .collect::<Vec<String>>(),
                previous
                    .host_commands
                    .iter()
                    .filter(|line| is_nft_line(line))
                    .cloned()
                    .collect::<Vec<String>>(),
                // A full apply entering or leaving the
                // af-packet variant converges every
                // listed WAN netdev's qdiscs, named
                // in a plan or not (ED-18a step 4).
                plan.dataplane == DataPlane::VppDpdkAfPacketWan
                    || previous.dataplane == DataPlane::VppDpdkAfPacketWan,
                previous.dataplane,
            ),
            ApplyMode::Delta { apply, retract } => (
                (*retract).clone(),
                apply.host_commands.clone(),
                apply.frr_config.clone(),
                !retract.routing_yaml.is_empty() || !retract.system_config.is_empty(),
                previous_family_lines(
                    &apply.host_commands,
                    retract,
                    plan,
                    is_tc_line,
                    tc_line_rank,
                ),
                previous_family_lines(
                    &apply.host_commands,
                    retract,
                    plan,
                    is_nft_line,
                    nft_line_rank,
                ),
                false,
                // A delta never crosses planes: the
                // engine forces a full replacement on a
                // plane change, so the displaced state
                // is on the resulting plan's plane.
                plan.dataplane,
            ),
        };
        // Host netdev link-up re-assert (finding F18)
        // before anything moves: on the planes whose
        // data netdevs stay kernel-owned (AF_XDP, and
        // the ED-18a af-packet WANs) the listed netdevs
        // are brought administratively up on every
        // apply, so a link left down — by a plane
        // switch, a reboot ordering gap, or an operator
        // action — cannot silently persist behind an
        // otherwise successful sync.
        self.host_netdevs_up(plan, &retract)?;
        // Interface-readiness pre-flight (finding
        // F53) before anything moves: the VPP API
        // socket answers before the startup-config
        // exec creates the interfaces, so an apply
        // racing a VPP restart waits (bounded) for
        // the plan's physical interfaces to appear
        // in the dump instead of silently no-opping
        // `set interface ...` lines and hard-failing
        // on `lcp create`. It precedes the F23 check:
        // an interface VPP has not created yet has
        // no XDP attachment to judge.
        self.interface_readiness_preflight(plan)?;
        // AF_XDP attachment detection (finding F23,
        // detection only) before anything moves: a
        // listed netdev recreated under a running VPP
        // carries no XDP program on its current
        // instance, and the apply must fail by name
        // instead of reporting success over a dead
        // data plane.
        self.af_xdp_attachment_check(plan, &retract)?;
        // Af-packet pre-flight before anything moves
        // (ED-18a step 2): on the hybrid plane the WAN
        // list, the netdevs, their VPP interfaces and
        // qdisc-bypass-off are all proven here, or the
        // apply fails naming the offender.
        self.af_packet_preflight(plan, &retract)?;
        // Plugin preflight before anything moves (F6):
        // a plan needing a reflexion plugin the VPP does
        // not load fails here, with no partial state.
        let (lan_nat_needed, local_control_needed) = self.plugin_preflight(plan, &retract)?;
        // Cradle punt preflight (F68/F74) before
        // anything moves: kernel >= 6.6 and the
        // embedded object loads, or the apply fails by
        // name with no partial state. Only a non-empty
        // desired set gates; retraction never does.
        if let Some(ops) = self.punt_ops(&plan.cradle_punt)? {
            crate::cradlepunt::preflight_punt(ops, &plan.cradle_punt)?;
        }
        // SRv6 conversion guard (ED-09a): warn loudly
        // about kernel seg6-encap routes linux-cp cannot
        // convert into VPP; never a silent drop.
        self.seg6_preflight(plan, &retract);
        // linux-cp address-sync re-assert (finding
        // F21), after the pre-flights (their refusals
        // issue no VPP command at all) and before
        // anything is programmed or retracted: on
        // every VPP plane the taps must carry the VPP
        // interfaces' addresses or FRR nexthops never
        // resolve and static routes never reach the
        // VPP FIB. Ansible renders
        // `linux-cp { lcp-sync }` into startup.conf;
        // this heals a VPP started without it.
        // F44 pre-flight: prove FRR answers (riding out
        // a watchdog restart) before anything mutates,
        // so an unavailable routing daemon fails by name
        // with nothing applied instead of leaving the
        // VPP side half-installed behind a 502.
        self.frr_preflight(&retract, &apply_frr)?;
        self.lcp_sync_on(plan)?;
        // Retraction first, routing before devices (F5):
        // a route whose nexthop device is about to be
        // deleted must leave the RIB first, or it
        // re-resolves via the management default route
        // (the tranche-1 residue). VPP API objects detach
        // while their interfaces still exist; CLI objects
        // delete in reverse construction order; host
        // devices delete last among the retractions.
        if plan.plane == ControlPlane::Frr {
            self.exec_frr_retract(&retract.frr_config, &plan.frr_config)?;
        } else if !retract.frr_config.is_empty() {
            // F29: a control-plane switch — the Edge
            // Ansible already stopped FRR (ED-09b), so
            // its lines are not negated into a dead
            // daemon. The persisted FRR configuration
            // file is re-retracted by the first full
            // replacement if FRR is selected again.
            eprintln!(
                "reflexion-agent: skipping retraction of {} displaced \
                 FRR line(s): the resulting plan is on the zebra-rs \
                 control plane and FRR is stopped (F29)",
                retract.frr_config.len()
            );
        }
        if plan.dataplane.uses_vpp() {
            self.exec_vpp_api_retract(&retract.vpp_api, &plan.vpp_api)?;
            self.exec_vpp_cli_retract(&retract.vpp_cli, &plan.vpp_cli)?;
        } else {
            // F29: the resulting plan runs no VPP, so
            // the displaced VPP state is never retracted
            // through the API or CLI — the Edge Ansible
            // already stopped VPP (ED-09b) and its
            // runtime state died with the process.
            // Tranche 8 wedged here: the retraction
            // called the stopped VPP (connection
            // refused), and a manually restarted VPP
            // had none of the old interfaces, so
            // `lcp delete` was unknown input. The
            // multilink lines are the kernel/cradle
            // steering components' input, not VPP
            // state, and are not counted.
            let vpp_lines = retract.vpp_cli.len()
                + retract
                    .vpp_api
                    .iter()
                    .filter(|line| !is_multilink_owned(line))
                    .count();
            if vpp_lines > 0 {
                eprintln!(
                    "reflexion-agent: skipping retraction of {vpp_lines} \
                     displaced VPP line(s): the resulting plan is on \
                     the {} data plane and VPP is stopped; the \
                     displaced state died with the process (F29)",
                    plan.dataplane.as_str()
                );
            }
        }
        self.nat_preflight(plan, &retract)?;
        self.exec_host_delta(
            &apply_host,
            &retract,
            plan,
            &previous_tc,
            &previous_nft,
            converge_listed,
        )?;
        // Leaving the kernel plane (F29): the kernel
        // multilink steering (`ip rule` band and its
        // routing tables) is host state that outlives
        // the plane, and the steering component is only
        // composed on the kernel plane — so the first
        // apply on any other plane retracts it here,
        // from the persisted steering record, instead
        // of leaving rules steering traffic into tables
        // the new plane does not own. Entering the
        // kernel plane converges it below as before.
        if displaced_dataplane == DataPlane::Kernel
            && plan.dataplane != DataPlane::Kernel
            && self
                .cfg
                .state_dir
                .join(crate::kernelml::STATE_FILE)
                .exists()
        {
            match &mut self.kernel_ml {
                Some(kernel_ml) => kernel_ml.retract_steering(&mut *self.runner)?,
                None => {
                    let mut kernel_ml =
                        crate::kernelml::KernelMultilinkTarget::load(&self.cfg.state_dir)?;
                    kernel_ml.retract_steering(&mut *self.runner)?;
                }
            }
        }
        // NetworkManager connections (AG-11) converge
        // after the host commands (the devices exist) and
        // before routing is judged: a designated
        // interface's addressing and bearer come up here.
        // With nothing designated or recorded this never
        // invokes nmcli.
        self.exec_nm(plan, &retract)?;
        // Host files next (ED-10): the sections below
        // reference them — the VPP IKEv2 profile's auth
        // call names the certificate path, charon reads
        // the swanctl configuration — so they converge
        // to the resulting plan before either runs.
        self.exec_host_files(plan)?;
        // The anti-replay-window CLI lines are split out
        // and run after the vpp_api section: they name an
        // IKEv2 profile that section creates, and the CLI
        // rejects a window for a profile that does not
        // exist yet. Every other CLI line keeps the
        // established order (before the API section). The
        // line is tied to the profile's lifecycle: a
        // profile the same plan deletes (`ikev2 profile
        // del` in the API section) gets no window line at
        // all, and a profile that has left the plan
        // carries none either, so the delete path never
        // runs one against a gone profile.
        let deleted_profiles: Vec<&str> = plan
            .vpp_api
            .iter()
            .filter_map(|line| line.strip_prefix("ikev2 profile del "))
            .collect();
        let mut deferred_cli: Vec<String> = Vec::new();
        let mut immediate_cli: Vec<String> = Vec::new();
        for line in &plan.vpp_cli {
            if is_anti_replay_window_line(line) {
                let profile = line
                    .split_whitespace()
                    .nth(3)
                    .expect("the shape check guarantees a profile field");
                if !deleted_profiles.contains(&profile) {
                    deferred_cli.push(line.clone());
                }
            } else {
                immediate_cli.push(line.clone());
            }
        }
        if plan.dataplane.uses_vpp() {
            self.exec_vpp_cli(&immediate_cli)?;
            // F56: re-assert lcp-sync now that the CLI
            // section has created the pairs. The head-of-
            // apply re-assert (F21) runs before any pair
            // exists on the first apply after a VPP
            // restart, and pair creation alone does not
            // sync the VPP interfaces' addresses onto the
            // taps: the tranche 21/22 VPP journals show
            // `pair create` with no `set_interface_addr`
            // until the next apply's head re-assert
            // (watchdog restore / second apply), whose
            // `sync_state`/`set_interface_addr` burst is
            // what put the addresses on the taps. Until
            // then the taps carry no connected route, so
            // interface-bound FRR statics stay inactive,
            // never enter the kernel, and linux-cp has
            // nothing to copy into the VPP FIB -- the
            // F44 readback failure patch 175's in-apply
            // FRR re-assert could not cure (tranche 23:
            // both re-asserts fired, routes never
            // landed). This second re-assert performs
            // that same sync inside the first apply,
            // before the routing daemons judge the
            // interfaces; it precedes the MTU converge
            // so the MTU set/readback stays the last
            // word on the tap side (F47: linux-cp sync
            // can reset a tap MTU).
            self.lcp_sync_on(plan)?;
            // F47: the pairs exist now; set and read back
            // the tap side of every desired MTU before
            // the routing daemons judge the interfaces.
            self.lcp_mtu_converge(plan)?;
            self.exec_vpp_api(plan, lan_nat_needed, local_control_needed)?;
            if !deferred_cli.is_empty() {
                self.exec_vpp_cli(&deferred_cli)?;
            }
        } else if !immediate_cli.is_empty()
            || !deferred_cli.is_empty()
            || plan.vpp_api.iter().any(|line| !is_multilink_owned(line))
        {
            // F29: a kernel-family plan carries no VPP
            // sections (its multilink lines are the
            // steering components' input). Anything
            // else here is a converter residue from the
            // displaced plane; it is skipped by name
            // rather than programmed into a stopped
            // VPP, so the new plane still converges.
            eprintln!(
                "reflexion-agent: skipping VPP sections of a {} plan \
                 ({} cli line(s), {} api line(s)): no VPP runs on \
                 this data plane (F29)",
                plan.dataplane.as_str(),
                immediate_cli.len() + deferred_cli.len(),
                plan.vpp_api.len()
            );
        }
        if let Some(multilink) = &mut self.multilink {
            multilink.converge_plan(plan)?;
        }
        if let Some(kernel_ml) = &mut self.kernel_ml {
            kernel_ml.converge_plan(plan, &mut *self.runner)?;
        }
        // Cradle steering (ED-08): the merged document
        // (plan routing YAML + steering static routes)
        // is computed here, inside the target, so the
        // document the sync engine applies stays
        // single-writer; the preflight below judges the
        // merged routes like any other static route.
        let merged_routing_yaml = if self.cradle_ml.is_some() {
            let management = self.management_interface(plan, &retract);
            let cradle_ml = self.cradle_ml.as_mut().expect("checked above");
            cradle_ml.merged_routing_yaml(plan, &mut *self.runner, management.as_deref())?
        } else {
            plan.routing_yaml.clone()
        };
        // Routing last (F5): the interfaces exist, the
        // retracted routes are gone, and the preflight
        // can judge where each resulting nexthop resolves.
        let mut effective = plan.clone();
        effective.routing_yaml = merged_routing_yaml.clone();
        self.route_preflight(&effective, &retract)?;
        // Residual XDP detach (F90 plane-switch
        // face, tranche 42): see
        // `detach_residual_xdp`.
        self.detach_residual_xdp(plan, &retract)?;
        // Cradle punt attach+map (F68/F74): after the
        // host commands created the devices (bridge
        // SVIs) and immediately before the zebra-rs
        // document, so cradle_tc attaches behind an
        // already-first punt and the map already
        // judges local unicast. The runtime-collected
        // local addresses fold in here.
        let punt_desired = self.punt_desired(plan)?;
        if let Some(ops) = self.punt_ops(&punt_desired)? {
            crate::cradlepunt::attach_punt(ops, &punt_desired)?;
        }
        if plan.plane == ControlPlane::ZebraRs {
            self.exec_zebra(plan, &merged_routing_yaml, had_previous_zebra)?;
        } else {
            if had_previous_zebra {
                // F29: a control-plane switch away from
                // zebra-rs — the Ansible stopped it
                // (ED-09b, cradle with it), so the
                // displaced document is not applied
                // into a dead daemon. The persisted
                // document is re-converged declaratively
                // if zebra-rs is selected again.
                eprintln!(
                    "reflexion-agent: skipping retraction of the \
                     displaced zebra-rs document: the resulting plan \
                     is on the FRR control plane and zebra-rs is \
                     stopped (F29)"
                );
            }
            self.exec_frr_apply(&apply_frr)?;
        }
        // Cradle punt finish (F68/F74): detach links
        // the desired set dropped, verify tcx order
        // by query_tcx now that cradle_tc has
        // (re)attached, repair drift by re-attach, and
        // fail by name on a foreign punt or an
        // unrepairable chain.
        if let Some(ops) = self.punt_ops(&punt_desired)? {
            crate::cradlepunt::finish_punt(ops, &punt_desired)?;
        }
        // F44 readback: the plan's static routes must
        // actually reach the VPP FIB through linux-cp;
        // a 200 without them was tranche 13's silent
        // blackhole after the FRR restart.
        self.fib_readback(plan)?;
        // WAN default-route candidates (F60) converge
        // into the forwarding FIB once interfaces,
        // tunnels and the routing daemon are in place.
        self.converge_default_routes(plan, &retract)?;
        self.exec_host_config(&plan.host_config)?;
        self.refresh_names_from_dump();
        // The file record moves LAST: it is the engine's
        // picture of what the edge runs, so it may only
        // advance when everything physical succeeded.
        self.fallback.apply_full(plan)
    }

    fn apply_guarded(&mut self, plan: &EdgePlan, mode: ApplyMode) -> Result<(), String> {
        let snapshot = self.snapshot(plan);
        match self.apply_inner(plan, mode) {
            Ok(()) => Ok(()),
            Err(err) => {
                self.restore(snapshot);
                Err(err)
            }
        }
    }
}

impl PlanTarget for RealTarget {
    fn interface_names(&mut self, dev_ids: &[String]) -> HashMap<String, String> {
        // Kernel-family planes address interfaces by kernel
        // name: seed the book from the live inventory so a
        // real NIC resolves without manual seeding (F1).
        // VPP planes must not record kernel names — there
        // the dump/records below stay authoritative.
        if !self.dataplane.uses_vpp() {
            let ip_json = crate::sysinfo::ip_addr_json();
            let gathered =
                crate::sysinfo::gather_interfaces(&self.cfg.sys_class_net, ip_json.as_ref());
            // F29: a record naming no live netdev is
            // residue from a VPP plane (or a removed
            // device); drop it before seeding so the
            // inventory name for the dev_id can take
            // its place instead of host commands being
            // rendered against a VPP name.
            let proven: std::collections::HashSet<String> =
                gathered.iter().map(|iface| iface.name.clone()).collect();
            let (dropped, converted) = self.names.drop_unproven_records(
                dev_ids,
                &proven,
                &self.cfg.interface_map,
                self.dataplane.as_str(),
            );
            for (dev_id, name) in &dropped {
                eprintln!(
                    "reflexion-agent: dropping name-book record \
                     {dev_id} -> {name}: no such netdev on the {} \
                     data plane (F29 plane-switch residue)",
                    self.dataplane.as_str()
                );
            }
            for (dev_id, old, new) in &converted {
                eprintln!(
                    "reflexion-agent: converting name-book record \
                     {dev_id} -> {old} to {new} on the {} data \
                     plane (F90 plane-switch counterpart)",
                    self.dataplane.as_str()
                );
            }
            let inventory: Vec<(String, String)> = gathered
                .into_iter()
                .filter_map(|iface| iface.dev_id.map(|dev_id| (dev_id, iface.name)))
                .collect();
            if !dropped.is_empty()
                || !converted.is_empty()
                || self
                    .names
                    .seed_from_inventory(&inventory, dev_ids, self.dataplane.as_str())
            {
                let _ = self.names.save(&self.cfg.state_dir);
            }
        }
        // Precedence: placeholder < persisted records <
        // live dump. The trait is infallible: a failed
        // dump falls through silently to the records.
        let mut names = self.fallback.interface_names(dev_ids);
        for dev_id in dev_ids {
            if let Some(name) = self.names.records.get(dev_id) {
                names.insert(dev_id.clone(), name.clone());
            }
        }
        let mut sw_dump: Option<Vec<(u32, String)>> = None;
        if self.dataplane.uses_vpp() {
            if let Ok(dump) = self.vpp.sw_interface_dump() {
                for (index, name) in &dump {
                    self.names.indexes.insert(name.clone(), *index);
                }
                // F29: a record the live dump does not
                // list is residue from a kernel-family
                // plane (or a VPP variant whose
                // interfaces were renamed); drop it so
                // resolution falls back to the explicit
                // map / placeholder instead of rendering
                // a kernel netdev name into VPP lines.
                // A failed dump proves nothing and drops
                // nothing (the records stay, as before).
                let proven: std::collections::HashSet<String> =
                    dump.iter().map(|(_, name)| name.clone()).collect();
                let (dropped, converted) = self.names.drop_unproven_records(
                    dev_ids,
                    &proven,
                    &self.cfg.interface_map,
                    self.dataplane.as_str(),
                );
                for (dev_id, old, new) in &converted {
                    eprintln!(
                        "reflexion-agent: converting name-book record \
                         {dev_id} -> {old} to {new} on the {} data \
                         plane (F90 plane-switch counterpart)",
                        self.dataplane.as_str()
                    );
                    names.insert(dev_id.clone(), new.clone());
                }
                for (dev_id, name) in &dropped {
                    eprintln!(
                        "reflexion-agent: dropping name-book record \
                         {dev_id} -> {name}: not in the VPP interface \
                         dump on the {} data plane (F29 plane-switch \
                         residue)",
                        self.dataplane.as_str()
                    );
                    let placeholder = self.fallback.interface_names(std::slice::from_ref(dev_id));
                    if let Some(name) = placeholder.get(dev_id) {
                        names.insert(dev_id.clone(), name.clone());
                    }
                }
                let _ = self.names.save(&self.cfg.state_dir);
                // A recorded name confirmed by the dump
                // stays authoritative; the dump also
                // confirms placeholder names it lists.
                for dev_id in dev_ids {
                    if let Some(recorded) = self.names.records.get(dev_id) {
                        if dump.iter().any(|(_, name)| name == recorded) {
                            names.insert(dev_id.clone(), recorded.clone());
                        }
                    }
                }
                sw_dump = Some(dump);
            }
        }
        // ED-18a step 2: on the hybrid plane a listed
        // WAN netdev's VPP name resolves through the
        // af_packet_dump chain (dev_id -> physical ->
        // sw_if_index -> VPP name), which outranks the
        // records above — the dumps are the ground truth
        // for which interface the netdev is, and no name
        // spelling is assumed. A chain that cannot prove
        // a device falls through to the precedence above;
        // the apply-time pre-flight then refuses by
        // name. Proven links are recorded (name book:
        // records + physical + indexes).
        if self.dataplane == DataPlane::VppDpdkAfPacketWan
            && !self.cfg.af_packet_wan_interfaces.is_empty()
        {
            if let (Ok(af_rows), Some(sw_rows)) = (self.vpp.af_packet_dump(), &sw_dump) {
                let physical = self.physical_by_dev_id();
                let resolved = crate::afpacket::resolve_vpp_names(
                    &self.cfg.af_packet_wan_interfaces,
                    &physical,
                    &af_rows,
                    sw_rows,
                );
                let mut changed = false;
                for (dev_id, physical_name, vpp_name, index) in resolved {
                    let wanted = crate::afpacket::canonical_dev_id(&dev_id);
                    let Some(requested) = dev_ids
                        .iter()
                        .find(|candidate| crate::afpacket::canonical_dev_id(candidate) == wanted)
                        .cloned()
                    else {
                        continue;
                    };
                    names.insert(requested.clone(), vpp_name.clone());
                    if self.names.records.get(&requested) != Some(&vpp_name) {
                        self.names
                            .records
                            .insert(requested.clone(), vpp_name.clone());
                        changed = true;
                    }
                    if self.names.families.get(&requested).map(String::as_str)
                        != Some("vpp-dpdk-afpacket-wan")
                    {
                        self.names
                            .families
                            .insert(requested.clone(), "vpp-dpdk-afpacket-wan".to_string());
                        changed = true;
                    }
                    if self.names.physical.get(&requested) != Some(&physical_name) {
                        self.names.physical.insert(requested, physical_name);
                        changed = true;
                    }
                    if self.names.indexes.get(&vpp_name) != Some(&index) {
                        self.names.indexes.insert(vpp_name, index);
                        changed = true;
                    }
                }
                if changed {
                    let _ = self.names.save(&self.cfg.state_dir);
                }
            }
        }
        names
    }

    fn physical_interface_names(&mut self, dev_ids: &[String]) -> HashMap<String, String> {
        // ED-18a step 3: only the listed af-packet WAN
        // netdevs, keyed by the requested dev_id
        // spelling (canonical correspondence, as in
        // the name resolution). A device the evidence
        // cannot prove is absent: its QoS rows stay
        // counted as dropped in the plan and the
        // apply-time pre-flight refuses by name.
        let mut names = HashMap::new();
        if self.dataplane != DataPlane::VppDpdkAfPacketWan
            || self.cfg.af_packet_wan_interfaces.is_empty()
        {
            return names;
        }
        let physical = self.physical_by_dev_id();
        for dev_id in dev_ids {
            let wanted = crate::afpacket::canonical_dev_id(dev_id);
            if let Some((_, name)) = physical.iter().find(|(candidate, name)| {
                crate::afpacket::canonical_dev_id(candidate) == wanted
                    && self.cfg.af_packet_wan_interfaces.contains(name)
            }) {
                names.insert(dev_id.clone(), name.clone());
            }
        }
        names
    }

    fn apply_full(&mut self, plan: &EdgePlan) -> Result<(), String> {
        let previous = EdgePlan::default();
        self.apply_guarded(
            plan,
            ApplyMode::Replace {
                previous: &previous,
            },
        )
    }

    fn apply_full_replacing(&mut self, plan: &EdgePlan, previous: &EdgePlan) -> Result<(), String> {
        self.apply_guarded(plan, ApplyMode::Replace { previous })
    }

    fn apply_delta(
        &mut self,
        apply: &EdgePlan,
        retract: &EdgePlan,
        resulting: &EdgePlan,
    ) -> Result<(), String> {
        self.apply_guarded(resulting, ApplyMode::Delta { apply, retract })
    }

    /// Runtime re-convergence (finding F61): only the
    /// WAN default-route candidates re-converge, with
    /// the fresh overlay folded in — no other section
    /// of the applied plan is re-programmed, and the
    /// file record does not move. VPP and kernel
    /// planes converge the candidate set directly;
    /// cradle candidates live in the zebra-rs
    /// document, so the candidate-merged document is
    /// re-applied only when it differs from the saved
    /// one (an overlay tick that changes no rendered
    /// nexthop or winner issues no vtyctl call). The
    /// cradle steering loop is not a second writer
    /// for this: it re-reads the overlay whenever a
    /// selection change makes it apply, and
    /// overlay-only changes converge here, under the
    /// sync engine's target lock.
    fn converge_runtime(&mut self, plan: &EdgePlan) -> Result<(), String> {
        // Cradle punt re-convergence (F68/F74) before
        // any early return: an agent restart dropped
        // the fd-held links, a zebra-rs restart
        // re-attached cradle_tc, and runtime local
        // addresses (DHCP/RA) move without a plan
        // change — none of which the document-diff
        // early return below can see. Startup runs
        // this once via reconverage_runtime.
        self.converge_punt(plan)?;
        if plan.dataplane != DataPlane::Cradle {
            return self.converge_default_routes(plan, &EdgePlan::default());
        }
        let merged_routing_yaml = if self.cradle_ml.is_some() {
            let management = self.management_interface(plan, &EdgePlan::default());
            let cradle_ml = self.cradle_ml.as_mut().expect("checked above");
            cradle_ml.merged_routing_yaml(plan, &mut *self.runner, management.as_deref())?
        } else {
            // No steering component composed: the
            // candidate merge alone is the document.
            let runtime = crate::defaultroute::load_runtime_state(&self.cfg.state_dir);
            let (merged, notes) = crate::defaultroute::merge_zebra_candidates(
                &plan.routing_yaml,
                &plan.default_routes,
                &runtime,
            );
            for note in notes {
                eprintln!("reflexion-agent: {note}");
            }
            merged
        };
        let mut doc: Vec<&str> = Vec::new();
        doc.extend(plan.system_config.iter().map(String::as_str));
        doc.extend(merged_routing_yaml.iter().map(String::as_str));
        let text = if doc.is_empty() {
            "{}\n".to_string()
        } else {
            let mut text = doc.join("\n");
            text.push('\n');
            text
        };
        if fs::read_to_string(self.zebra_path()).ok().as_deref() == Some(text.as_str()) {
            return Ok(());
        }
        // The merged document judges by the same
        // nexthop preflight as an apply's (F5): a
        // learned gateway that resolves onto the
        // management path is refused by name, and the
        // saved document stays authoritative.
        let mut effective = plan.clone();
        effective.routing_yaml = merged_routing_yaml.clone();
        self.route_preflight(&effective, &EdgePlan::default())?;
        let had_previous = self.zebra_path().exists();
        self.exec_zebra(plan, &merged_routing_yaml, had_previous)
    }

    fn multilink_state(&self) -> crate::multilink::MultilinkState {
        self.multilink
            .as_ref()
            .map(|target| target.state().clone())
            .unwrap_or_default()
    }

    fn router_stats(&mut self, reset: bool) -> Result<crate::multilink::MultilinkStats, String> {
        match &mut self.multilink {
            Some(target) => target.collect_stats(reset),
            None => Ok(crate::multilink::MultilinkStats::default()),
        }
    }

    fn interface_counters(
        &mut self,
        wanted: &[crate::edge::StatInterface],
    ) -> std::collections::BTreeMap<String, crate::stats::CounterSet> {
        // Kernel-sourced entries read sysfs directly;
        // VPP-sourced entries share one `show interface`
        // run (the original's counter source). A failed
        // vppctl run leaves the VPP entries absent — zero
        // deltas this sample, baselines kept — rather
        // than failing the statistics poll.
        let mut out = std::collections::BTreeMap::new();
        let mut vpp_counters: Option<std::collections::BTreeMap<String, crate::stats::CounterSet>> =
            None;
        for entry in wanted {
            if entry.kernel {
                if let Some(counters) =
                    crate::stats::read_sysfs_counters(&self.cfg.sys_class_net, &entry.device)
                {
                    out.insert(entry.snapshot_key(), counters);
                }
                continue;
            }
            if vpp_counters.is_none() {
                let vppctl = self.cfg.vppctl.display().to_string();
                let socket = self.cfg.vpp_cli_socket.display().to_string();
                vpp_counters = Some(
                    match self.run(&[&vppctl, "-s", &socket, "show interface"]) {
                        Ok(output) if output.success => {
                            crate::stats::parse_show_interface(&output.stdout)
                        }
                        _ => std::collections::BTreeMap::new(),
                    },
                );
            }
            if let Some(counters) = vpp_counters.as_ref().and_then(|all| all.get(&entry.device)) {
                out.insert(entry.snapshot_key(), *counters);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::{SyncEngine, SyncMode};

    /// F16/F19: the NAT44-ED plugin starts disabled
    /// in the pinned build, so every NAT44 operation
    /// re-asserts the enable before the feature /
    /// address / mapping call (which otherwise answers
    /// -126). Patch 111 enabled once per process;
    /// tranche 4 showed a VPP restart under a running
    /// agent then 502s every NAT44 apply until the
    /// agent restarts. Enable-when-enabled answers
    /// -170 and is tolerated, deletes are gated the
    /// same way, and flipping the fake's enabled flag
    /// off mid-test (the VPP restart) heals on the
    /// next operation of the same process. The fake
    /// answers like the extracted 27.02 tree measured
    /// for F16/F19.
    #[test]
    fn nat44_ops_reassert_the_plugin_enable() {
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        use std::sync::atomic::{AtomicBool, Ordering};
        let enabled = Arc::new(AtomicBool::new(false));
        let fake_enabled = enabled.clone();
        let fake = FakeVpp::start(
            &[
                "sw_interface_dump",
                "sw_interface_details",
                "nat44_ed_plugin_enable_disable",
                "nat44_interface_add_del_feature",
                "nat44_add_del_interface_addr",
                "nat44_add_del_static_mapping",
            ],
            move |name, _body| match name {
                "sw_interface_dump" => {
                    // {sw_if_index, 93 bytes, name[64]}
                    // for p6-lan1/0 (1) and p6-wan-a/1 (2).
                    let row = |index: u32, ifname: &str| {
                        let mut row = crate::vppapi::BeWriter::default();
                        row.u32(index);
                        row.bytes(&[0u8; 93]);
                        row.fixed_string(ifname, 64);
                        row.0
                    };
                    FakeAction::Details(vec![row(1, "p6-lan1/0"), row(2, "p6-wan-a/1")])
                }
                "nat44_ed_plugin_enable_disable" => {
                    if fake_enabled.swap(true, Ordering::SeqCst) {
                        FakeAction::Retval(-170)
                    } else {
                        FakeAction::Retval(0)
                    }
                }
                _ if !fake_enabled.load(Ordering::SeqCst) => FakeAction::Retval(-126),
                _ => FakeAction::Retval(0),
            },
        );
        let feature = |interface: &str, direction: &str| Nat44Feature {
            interface: interface.into(),
            direction: direction.into(),
        };
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_interface_feature(&feature("p6-lan1/0", "in"))
            .unwrap();
        ops.nat44_interface_feature(&feature("p6-wan-a/1", "out"))
            .unwrap();
        ops.nat44_interface_address("p6-wan-a/1").unwrap();
        ops.nat44_static_mapping(&Nat44Mapping {
            proto: Some(6),
            external: "10.10.1.1:8080".into(),
            local: "192.168.50.10:80".into(),
        })
        .unwrap();
        // F19: VPP restarts under the running agent —
        // the plugin is disabled again, and the same
        // process's next NAT44 operation re-enables it
        // instead of failing -126 until an agent
        // restart. The delete path is gated identically.
        enabled.store(false, Ordering::SeqCst);
        ops.nat44_interface_feature(&feature("p6-lan1/0", "in"))
            .unwrap();
        enabled.store(false, Ordering::SeqCst);
        ops.nat44_interface_feature_delete(&feature("p6-lan1/0", "in"))
            .unwrap();
        // A restarted agent against the same VPP:
        // enabling answers -170 and is tolerated.
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_interface_feature_delete(&feature("p6-lan1/0", "in"))
            .unwrap();
        let nat_calls: Vec<String> = fake
            .call_names()
            .into_iter()
            .filter(|name| name.starts_with("nat44"))
            .collect();
        let enable = "nat44_ed_plugin_enable_disable";
        assert_eq!(
            nat_calls,
            vec![
                enable,
                "nat44_interface_add_del_feature",
                enable,
                "nat44_interface_add_del_feature",
                enable,
                "nat44_add_del_interface_addr",
                enable,
                "nat44_add_del_static_mapping",
                enable,
                "nat44_interface_add_del_feature",
                enable,
                "nat44_interface_add_del_feature",
                enable,
                "nat44_interface_add_del_feature",
            ]
        );
        // The enable body is the fixture-pinned one.
        let received = fake.received.lock().unwrap();
        assert_eq!(received[0].1, vppgen::nat44_ed_plugin_enable_body());
    }

    /// The F87 registration model, as probe-measured
    /// on the pinned VPP: per interface exactly one of
    /// no registration, feature-out, or output; adding
    /// the other registration answers -81, re-adding
    /// the output registration -81, re-adding the
    /// feature 0, deleting an absent or cross
    /// registration -6 without clearing the held one.
    /// `seed` is the registration `p6-wan-a/1`
    /// (sw_if_index 2) starts with ("feature",
    /// "output", or "none"); the returned state and
    /// failure switch let a test seed the tranche-40
    /// partial-apply residue and break the recovery
    /// re-add.
    fn nat44_output_fake(
        seed: &str,
    ) -> (
        crate::vppapi::test_support::FakeVpp,
        Arc<Mutex<Option<&'static str>>>,
        Arc<std::sync::atomic::AtomicBool>,
    ) {
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        use std::sync::atomic::{AtomicBool, Ordering};
        let state = Arc::new(Mutex::new(match seed {
            "feature" => Some("feature"),
            "output" => Some("output"),
            _ => None,
        }));
        let fail_readd = Arc::new(AtomicBool::new(false));
        let (fake_state, fake_fail) = (state.clone(), fail_readd.clone());
        let fake = FakeVpp::start(
            &[
                "sw_interface_dump",
                "sw_interface_details",
                "nat44_ed_plugin_enable_disable",
                "nat44_interface_add_del_feature",
                "nat44_ed_add_del_output_interface",
                "nat44_ed_output_interface_get",
                "nat44_ed_output_interface_details",
            ],
            move |name, body| {
                let mut held = fake_state.lock().unwrap();
                match name {
                    "sw_interface_dump" => {
                        let row = |index: u32, ifname: &str| {
                            let mut row = crate::vppapi::BeWriter::default();
                            row.u32(index);
                            row.bytes(&[0u8; 93]);
                            row.fixed_string(ifname, 64);
                            row.0
                        };
                        FakeAction::Details(vec![row(1, "p6-lan1/0"), row(2, "p6-wan-a/1")])
                    }
                    "nat44_ed_plugin_enable_disable" => FakeAction::Retval(0),
                    "nat44_interface_add_del_feature" => {
                        // {is_add, flags, sw_if_index}
                        assert_eq!(body[1], vppgen::NAT_FLAG_OUTSIDE);
                        assert_eq!(&body[2..6], &2u32.to_be_bytes());
                        if body[0] == 1 {
                            if *held == Some("output") {
                                FakeAction::Retval(-81)
                            } else {
                                *held = Some("feature");
                                FakeAction::Retval(0)
                            }
                        } else if *held == Some("feature") {
                            *held = None;
                            FakeAction::Retval(0)
                        } else {
                            FakeAction::Retval(-6)
                        }
                    }
                    "nat44_ed_add_del_output_interface" => {
                        // {is_add, sw_if_index}
                        assert_eq!(&body[1..5], &2u32.to_be_bytes());
                        if body[0] == 1 {
                            if held.is_some() {
                                FakeAction::Retval(-81)
                            } else if fake_fail.swap(false, Ordering::SeqCst) {
                                FakeAction::Retval(-73)
                            } else {
                                *held = Some("output");
                                FakeAction::Retval(0)
                            }
                        } else if *held == Some("output") {
                            *held = None;
                            FakeAction::Retval(0)
                        } else {
                            FakeAction::Retval(-6)
                        }
                    }
                    "nat44_ed_output_interface_get" => {
                        // {u32 cursor} (F89: the empty
                        // body patch 234 sent was
                        // truncated and unanswered).
                        assert_eq!(body.len(), 4, "get body is the cursor");
                        let rows = if *held == Some("output") {
                            vec![2u32.to_be_bytes().to_vec()]
                        } else {
                            Vec::new()
                        };
                        FakeAction::GetDetails(rows)
                    }
                    other => panic!("unexpected call {other}"),
                }
            },
        );
        (fake, state, fail_readd)
    }

    #[test]
    fn nat44_output_add_minus81_with_readback_is_success() {
        // F87: -81 with the output registration in the
        // get readback is the convergent re-apply.
        let (fake, state, _fail) = nat44_output_fake("output");
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_output_interface("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), Some("output"));
        let names = fake.call_names();
        assert!(
            names.contains(&"nat44_ed_output_interface_get".to_string()),
            "{names:?}"
        );
        assert!(
            !names.contains(&"nat44_interface_add_del_feature".to_string()),
            "no recovery delete when the readback confirms: {names:?}"
        );
    }

    #[test]
    fn nat44_output_add_recovers_the_feature_only_residue() {
        // F87: -81 without the output registration in
        // the readback is patch 232's partial-apply
        // residue; feature delete then output re-add,
        // in that order, recovers it.
        let (fake, state, _fail) = nat44_output_fake("feature");
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_output_interface("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), Some("output"));
        let nat_calls: Vec<String> = fake
            .call_names()
            .into_iter()
            .filter(|name| name.starts_with("nat44") && !name.contains("enable"))
            .collect();
        assert_eq!(
            nat_calls,
            vec![
                "nat44_ed_add_del_output_interface",
                "nat44_ed_output_interface_get",
                "nat44_interface_add_del_feature",
                "nat44_ed_add_del_output_interface",
            ]
        );
    }

    #[test]
    fn nat44_output_recovery_failure_is_a_named_error() {
        // F87: the recovery is tried once; a failing
        // re-add stops with the interface and the
        // recovery named, never a silent feature-only
        // (or unregistered) apply.
        let (fake, state, fail) = nat44_output_fake("feature");
        fail.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        let err = ops.nat44_output_interface("p6-wan-a/1").unwrap_err();
        assert!(err.contains("p6-wan-a/1"), "{err}");
        assert!(err.contains("F87"), "{err}");
        assert!(err.contains("-73"), "{err}");
        assert_eq!(*state.lock().unwrap(), None);
    }

    #[test]
    fn nat44_output_apply_twice_and_retract_twice_converge() {
        // F87: the identical desired state applied
        // twice succeeds both times (the second add's
        // -81 is readback-confirmed), and retraction
        // deletes converge from the output state, the
        // feature-only residue, and the empty state.
        let (fake, state, _fail) = nat44_output_fake("none");
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_output_interface("p6-wan-a/1").unwrap();
        ops.nat44_output_interface("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), Some("output"));
        ops.nat44_output_interface_delete("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), None);
        ops.nat44_output_interface_delete("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), None);

        let (fake, state, _fail) = nat44_output_fake("feature");
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_output_interface_delete("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), None);
        ops.nat44_output_interface_delete("p6-wan-a/1").unwrap();
        assert_eq!(*state.lock().unwrap(), None);
    }

    #[test]
    fn nat44_output_readback_follows_the_reply_cursor() {
        // F89: the get body is {u32 cursor}; a reply
        // cursor that is neither 0 nor u32::MAX is a
        // continuation point, and the readback must
        // collect every page -- a truncated list
        // would misread a registered interface as
        // the feature-only residue. The pinned VPP
        // streams all registrations in one page
        // (reply cursor u32::MAX; empty table reply
        // cursor 0), so paging is modelled here.
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(
            &[
                "nat44_ed_output_interface_get",
                "nat44_ed_output_interface_details",
            ],
            move |name, body| {
                assert_eq!(name, "nat44_ed_output_interface_get");
                let cursor = u32::from_be_bytes(body.try_into().unwrap());
                match cursor {
                    0 => FakeAction::GetDetailsPage(vec![2u32.to_be_bytes().to_vec()], 1),
                    1 => FakeAction::GetDetails(vec![3u32.to_be_bytes().to_vec()]),
                    other => panic!("unexpected cursor {other}"),
                }
            },
        );
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        assert_eq!(ops.nat44_output_registered().unwrap(), vec![2, 3]);
        let cursors: Vec<u32> = fake
            .received
            .lock()
            .unwrap()
            .iter()
            .map(|(_, body)| u32::from_be_bytes(body.as_slice().try_into().unwrap()))
            .collect();
        assert_eq!(cursors, vec![0, 1]);
    }

    /// F19 audit: the ACL tag-to-index record is
    /// in-memory state a VPP restart invalidates.
    /// Replacing a nonexistent ACL answers -6
    /// `NO_SUCH_ENTRY` (probe-measured on the
    /// extracted pinned tree); the recorded tag must
    /// then be recreated fresh instead of failing
    /// every apply until the agent restarts.
    #[test]
    fn acl_replace_recreates_a_stale_recorded_index() {
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicBool, Ordering};
        // The fake's ACL table, and a restart switch
        // that empties it (the VPP restart).
        let restart = Arc::new(AtomicBool::new(false));
        let fake_restart = restart.clone();
        let mut existing: HashSet<u32> = HashSet::new();
        let mut next_index = 0u32;
        let fake = FakeVpp::start(&["acl_add_replace"], move |name, body| {
            assert_eq!(name, "acl_add_replace");
            if fake_restart.swap(false, Ordering::SeqCst) {
                existing.clear();
            }
            // Body: {acl_index, tag[64], count, rules};
            // reply: {acl_index, retval}.
            let index = u32::from_be_bytes(body[0..4].try_into().unwrap());
            let (reply_index, retval) = if index == u32::MAX {
                let allocated = next_index;
                next_index += 1;
                existing.insert(allocated);
                (allocated, 0)
            } else if existing.contains(&index) {
                (index, 0)
            } else {
                (index, -6)
            };
            let mut reply = crate::vppapi::BeWriter::default();
            reply.u32(reply_index);
            reply.u32(retval as u32);
            FakeAction::Reply(reply.0)
        });
        let rules = vec![AclRule {
            action: 1,
            src: ("0.0.0.0".parse().unwrap(), 0),
            dst: ("0.0.0.0".parse().unwrap(), 0),
            proto: 0,
            src_ports: (0, 65535),
            dst_ports: (0, 65535),
            tcp_flags: (0, 0),
        }];
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        assert_eq!(ops.acl_replace("fw-in", &rules).unwrap(), 0);
        // Re-apply replaces the recorded index in place.
        assert_eq!(ops.acl_replace("fw-in", &rules).unwrap(), 0);
        // VPP restarts: the recorded index is stale,
        // the replace answers -6, and the ACL is
        // recreated fresh (a new index is recorded).
        restart.store(true, Ordering::SeqCst);
        assert_eq!(ops.acl_replace("fw-in", &rules).unwrap(), 1);
        assert_eq!(ops.acl_replace("fw-in", &rules).unwrap(), 1);
        let indexes: Vec<u32> = fake
            .received
            .lock()
            .unwrap()
            .iter()
            .map(|(_, body)| u32::from_be_bytes(body[0..4].try_into().unwrap()))
            .collect();
        assert_eq!(indexes, vec![u32::MAX, 0, 0, u32::MAX, 1]);
    }

    /// F19 audit: an unchanged appid desired state
    /// must not early-return past a VPP restart —
    /// the recorded classify tables are verified
    /// against `classify_table_ids`, and a missing
    /// table rebuilds the classification wholesale
    /// (the same path a changed desired state
    /// takes). With the tables present, re-converge
    /// is the verification call only.
    #[test]
    fn appid_converge_rebuilds_after_a_vpp_restart() {
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicBool, Ordering};
        let restart = Arc::new(AtomicBool::new(false));
        let fake_restart = restart.clone();
        let mut tables: HashSet<u32> = HashSet::new();
        let mut next_table = 0u32;
        let mut next_policer = 0u32;
        // F36: the policer-classify binding, with the
        // pinned VPP's silent-ignore attach semantics:
        // attach over a binding keeps the old head,
        // detach only works with the old head.
        let mut binding: Option<u32> = Some(99);
        // F41: the reflexion-dscp-mark node's rules,
        // sw_if_index -> rule bodies (13 bytes each).
        let mut mark_rules: std::collections::BTreeMap<u32, Vec<Vec<u8>>> =
            std::collections::BTreeMap::new();
        let fake = FakeVpp::start(
            &[
                "sw_interface_dump",
                "sw_interface_details",
                "policer_add_del",
                "classify_add_del_table",
                "classify_add_del_session",
                "policer_classify_set_interface",
                "classify_table_ids",
                "cli_inband",
                "reflexion_dscp_mark_set",
                "reflexion_dscp_mark_dump",
                "reflexion_dscp_mark_details",
            ],
            move |name, body| {
                if fake_restart.swap(false, Ordering::SeqCst) {
                    tables.clear();
                    mark_rules.clear();
                }
                match name {
                    "sw_interface_dump" => {
                        let mut row = crate::vppapi::BeWriter::default();
                        row.u32(1);
                        row.bytes(&[0u8; 93]);
                        row.fixed_string("GigabitEthernet0/8/0", 64);
                        FakeAction::Details(vec![row.0])
                    }
                    // Reply: {retval, policer_index}.
                    "policer_add_del" => {
                        let index = next_policer;
                        next_policer += 1;
                        let mut reply = crate::vppapi::BeWriter::default();
                        reply.u32(0);
                        reply.u32(index);
                        FakeAction::Reply(reply.0)
                    }
                    // Body: {is_add, del_chain,
                    // table_index, ...}; reply:
                    // {retval, new_table_index, ...}.
                    "classify_add_del_table" => {
                        let mut reply = crate::vppapi::BeWriter::default();
                        if body[0] == 1 {
                            let index = next_table;
                            next_table += 1;
                            tables.insert(index);
                            reply.u32(0);
                            reply.u32(index);
                        } else {
                            let index = u32::from_be_bytes(body[2..6].try_into().unwrap());
                            reply.u32(if tables.remove(&index) {
                                0
                            } else {
                                -65i32 as u32
                            });
                            reply.u32(u32::MAX);
                        }
                        reply.u32(0);
                        reply.u32(0);
                        FakeAction::Reply(reply.0)
                    }
                    // Reply: {retval, count, ids}.
                    "classify_table_ids" => {
                        let mut reply = crate::vppapi::BeWriter::default();
                        reply.u32(0);
                        reply.u32(tables.len() as u32);
                        let mut ids: Vec<u32> = tables.iter().copied().collect();
                        ids.sort_unstable();
                        for id in ids {
                            reply.u32(id);
                        }
                        FakeAction::Reply(reply.0)
                    }
                    // Body: {sw_if_index, ip4_table,
                    // ip6_table, l2_table, is_add}.
                    "policer_classify_set_interface" => {
                        let table = u32::from_be_bytes(body[4..8].try_into().unwrap());
                        if body[16] == 1 {
                            if binding.is_none() {
                                binding = Some(table);
                            }
                            FakeAction::Retval(0)
                        } else if binding == Some(table) {
                            binding = None;
                            FakeAction::Retval(0)
                        } else {
                            FakeAction::Retval(-65)
                        }
                    }
                    // Reply: {retval, string reply}.
                    "cli_inband" => {
                        let text = match binding {
                            Some(table) => format!(
                                " Intfc idx      Classify table\t\tInterface name\n         1                  {table}\t\tGigabitEthernet0/8/0\n"
                            ),
                            None => "No tables configured.\n".to_string(),
                        };
                        let mut reply = crate::vppapi::BeWriter::default();
                        reply.u32(0);
                        reply.string(&text);
                        FakeAction::Reply(reply.0)
                    }
                    // Body: {is_add, sw_if_index,
                    // count, rules[count]} (F41).
                    "reflexion_dscp_mark_set" => {
                        let sw = u32::from_be_bytes(body[1..5].try_into().unwrap());
                        let count = u32::from_be_bytes(body[5..9].try_into().unwrap()) as usize;
                        if body[0] == 1 && count > 0 {
                            mark_rules.insert(
                                sw,
                                body[9..]
                                    .as_chunks::<13>()
                                    .0
                                    .iter()
                                    .map(|chunk| chunk.to_vec())
                                    .collect(),
                            );
                        } else {
                            mark_rules.remove(&sw);
                        }
                        FakeAction::Retval(0)
                    }
                    // Details: {sw_if_index, rule}.
                    "reflexion_dscp_mark_dump" => {
                        let mut rows = Vec::new();
                        for (sw, rules) in &mark_rules {
                            for rule in rules {
                                let mut row = crate::vppapi::BeWriter::default();
                                row.u32(*sw);
                                row.bytes(rule);
                                rows.push(row.0);
                            }
                        }
                        FakeAction::Details(rows)
                    }
                    _ => FakeAction::Retval(0),
                }
            },
        );
        let apps = vec![AppIdApp {
            id: "dns".to_string(),
            class: "low-latency".to_string(),
            importance: "high".to_string(),
            dscp: 34,
            rules: vec![AppIdRule {
                dst_form: true,
                prefix: "8.8.8.8/32".to_string(),
                proto: Some(6),
                ports: Some((53, 53)),
            }],
        }];
        let attaches = vec!["GigabitEthernet0/8/0".to_string()];
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.appid_converge(&apps, &attaches, &[]).unwrap();
        let creates = |fake: &FakeVpp| {
            fake.received
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, body)| name == "classify_add_del_table" && body[0] == 1)
                .count()
        };
        let created = creates(&fake);
        assert!(created > 0);
        // Both classify windows are programmed (F36
        // mechanism 2): table bodies carry skip 1 and
        // skip 17, and the skip-17 sessions carry the
        // 304-byte match.
        {
            let received = fake.received.lock().unwrap();
            let skips: Vec<u32> = received
                .iter()
                .filter(|(name, body)| name == "classify_add_del_table" && body[0] == 1)
                .map(|(_, body)| u32::from_be_bytes(body[14..18].try_into().unwrap()))
                .collect();
            assert!(skips.contains(&1) && skips.contains(&17), "{skips:?}");
            let match_lens: Vec<u32> = received
                .iter()
                .filter(|(name, _)| name == "classify_add_del_session")
                .map(|(_, body)| u32::from_be_bytes(body[22..26].try_into().unwrap()))
                .collect();
            assert!(
                match_lens.contains(&48) && match_lens.contains(&304),
                "{match_lens:?}"
            );
        }
        // F41: the mark rules were programmed too.
        assert!(
            fake.received
                .lock()
                .unwrap()
                .iter()
                .any(|(name, body)| name == "reflexion_dscp_mark_set" && body[0] == 1),
            "mark set missing"
        );
        // Unchanged desired state, tables present:
        // verification only, no rebuild.
        ops.appid_converge(&apps, &attaches, &[]).unwrap();
        assert_eq!(creates(&fake), created);
        // VPP restarts under the running agent: the
        // tables are gone, the desired state is
        // unchanged, and the converge rebuilds
        // instead of silently leaving classification
        // unprogrammed.
        restart.store(true, Ordering::SeqCst);
        ops.appid_converge(&apps, &attaches, &[]).unwrap();
        assert_eq!(creates(&fake), created * 2);
        // And the rebuilt state verifies clean again.
        ops.appid_converge(&apps, &attaches, &[]).unwrap();
        assert_eq!(creates(&fake), created * 2);
    }

    /// F17: a full sync re-applies the NAT44 state, so
    /// the interface-address and static-mapping adds
    /// answer -81 `VALUE_EXIST` and the deletes answer
    /// -6 `NO_SUCH_ENTRY` when the desired state
    /// already holds (measured on the extracted pinned
    /// tree; tranche 3's every-re-apply 502). Both are
    /// success under their intent — and only under
    /// their intent: -6 on an add and -81 on a delete
    /// stay errors.
    #[test]
    fn nat44_reapply_tolerates_already_in_desired_state() {
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        let start = |addr_add: i32, addr_del: i32| {
            FakeVpp::start(
                &[
                    "sw_interface_dump",
                    "sw_interface_details",
                    "nat44_ed_plugin_enable_disable",
                    "nat44_interface_add_del_feature",
                    "nat44_add_del_interface_addr",
                    "nat44_add_del_static_mapping",
                ],
                move |name, body| match name {
                    "sw_interface_dump" => {
                        let mut row = crate::vppapi::BeWriter::default();
                        row.u32(2);
                        row.bytes(&[0u8; 93]);
                        row.fixed_string("p6-wan-a/1", 64);
                        FakeAction::Details(vec![row.0])
                    }
                    // The body's first byte is is_add for
                    // the feature / address / mapping calls.
                    "nat44_add_del_interface_addr" => {
                        FakeAction::Retval(if body[0] == 1 { addr_add } else { addr_del })
                    }
                    "nat44_add_del_static_mapping" => {
                        FakeAction::Retval(if body[0] == 1 { -81 } else { -6 })
                    }
                    "nat44_interface_add_del_feature" => {
                        FakeAction::Retval(if body[0] == 1 { 0 } else { -6 })
                    }
                    _ => FakeAction::Retval(0),
                },
            )
        };
        let mapping = Nat44Mapping {
            proto: Some(6),
            external: "10.10.1.1:8080".into(),
            local: "192.168.50.10:80".into(),
        };
        // Re-apply against state VPP already holds.
        let fake = start(-81, -6);
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.nat44_interface_address("p6-wan-a/1").unwrap();
        ops.nat44_static_mapping(&mapping).unwrap();
        ops.nat44_interface_address_delete("p6-wan-a/1").unwrap();
        ops.nat44_static_mapping_delete(&mapping).unwrap();
        // Cross-intent retvals are real errors.
        let fake = start(-6, -81);
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        let err = ops.nat44_interface_address("p6-wan-a/1").unwrap_err();
        assert!(err.contains("nat44_add_del_interface_addr"), "{err}");
        assert!(err.contains("-6"), "{err}");
        let err = ops
            .nat44_interface_address_delete("p6-wan-a/1")
            .unwrap_err();
        assert!(err.contains("-81"), "{err}");
        assert!(err.contains("VALUE_EXIST"), "{err}");
    }

    #[test]
    fn nat44_identity_address_reapply_and_retract_are_idempotent() {
        // F33: the address-only identity mapping's
        // second apply answers -81 and its repeated
        // retract -6 on the pinned VPP (combined
        // probe); both are the desired state, not
        // errors. The fake also checks the encoding
        // shape: flags 8, mapped address, proto/port
        // 0, sw_if_index ~0, VRF 0 — the by-interface
        // shape with the address filled in is inert
        // on the real dataplane.
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(
            &[
                "nat44_ed_plugin_enable_disable",
                "nat44_add_del_identity_mapping",
            ],
            move |name, body| match name {
                "nat44_add_del_identity_mapping" => {
                    let shape_ok = body.len() == 81
                        && body[1] == 8
                        && body[2..6] == [10, 10, 1, 10]
                        && body[6] == 0
                        && body[7..9] == [0, 0]
                        && body[9..13] == u32::MAX.to_be_bytes()
                        && body[13..17] == [0, 0, 0, 0];
                    if !shape_ok {
                        return FakeAction::Retval(-123);
                    }
                    FakeAction::Retval(if body[0] == 1 { -81 } else { -6 })
                }
                _ => FakeAction::Retval(0),
            },
        );
        let identity = Nat44Identity::Address {
            address: "10.10.1.10".into(),
        };
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        // Second apply and repeated retract.
        ops.nat44_identity_mapping(&identity).unwrap();
        ops.nat44_identity_mapping_delete(&identity).unwrap();
    }
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// A runner shared with the test, so call counts stay
    /// observable after the runner moves into the target.
    #[derive(Clone, Default)]
    struct SharedRunner(Arc<Mutex<FakeRunner>>);

    impl SharedRunner {
        fn calls(&self) -> Vec<(Vec<String>, Option<String>)> {
            self.0.lock().expect("runner lock").calls.clone()
        }
        fn calls_matching(&self, needle: &str) -> usize {
            self.0.lock().expect("runner lock").calls_matching(needle)
        }
        fn fail_on(&self, needle: &str) {
            self.0.lock().expect("runner lock").add_failure(needle);
        }
        fn respond(&self, needle: &str, stdout: &str) {
            let mut runner = self.0.lock().expect("runner lock");
            let taken = std::mem::take(&mut *runner);
            *runner = taken.respond(
                needle,
                CmdOutput {
                    stdout: stdout.to_string(),
                    stderr: String::new(),
                    success: true,
                },
            );
        }
    }

    impl CommandRunner for SharedRunner {
        fn run(&mut self, argv: &[&str], stdin: Option<&str>) -> Result<CmdOutput, String> {
            self.0.lock().expect("runner lock").run(argv, stdin)
        }
    }

    fn cfg_for(dir: &Path) -> TargetConfig {
        TargetConfig {
            state_dir: dir.to_path_buf(),
            host_config_path: dir.join("dhcpd.conf"),
            // F44 budgets at test scale: the retry and
            // readback loops must never wait out the
            // production budgets in a unit test.
            frr_unavailable_budget: std::time::Duration::from_millis(60),
            frr_retry_interval: std::time::Duration::from_millis(10),
            // Headroom for the F56 re-assert points at
            // one-/two-thirds of the budget: scheduler
            // jitter must not skip a point between polls.
            fib_converge_budget: std::time::Duration::from_millis(300),
            fib_poll_interval: std::time::Duration::from_millis(10),
            // F53 budget at test scale, same reason.
            interface_ready_budget: std::time::Duration::from_millis(60),
            interface_ready_poll_interval: std::time::Duration::from_millis(10),
            ..TargetConfig::default()
        }
    }

    fn make_target(
        dir: &Path,
        runner: Box<dyn CommandRunner>,
        vpp: Box<dyn VppApiOps>,
        dataplane: DataPlane,
    ) -> RealTarget {
        RealTarget::new(
            runner,
            vpp,
            dir,
            cfg_for(dir),
            ControlPlane::Frr,
            dataplane,
            None,
        )
        .unwrap()
    }

    fn boxed(runner: FakeRunner) -> Box<dyn CommandRunner> {
        Box::new(runner)
    }

    // -- vpp_cli ------------------------------------------

    #[test]
    fn vpp_cli_runs_one_invocation_per_line_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "set interface state loop0 up".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let calls = runner.calls();
        // The F21 lcp-sync re-assert heads every VPP
        // apply and the F56 re-assert repeats it after
        // the plan's CLI section (the pairs that section
        // created are only synced then); the plan's
        // lines run between them, one invocation per
        // line, in order.
        assert_eq!(calls.len(), 4, "{calls:?}");
        assert!(calls[0].0.join(" ").contains("lcp lcp-sync on"));
        assert!(calls[1]
            .0
            .join(" ")
            .contains("create loopback interface instance 0"));
        assert!(calls[2]
            .0
            .join(" ")
            .contains("set interface state loop0 up"));
        assert!(calls[3].0.join(" ").contains("lcp lcp-sync on"));
        assert!(calls[1].0.join(" ").contains("/run/vpp/cli.sock"));
    }

    #[test]
    fn vpp_cli_error_markers_fail_and_name_the_line() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "bogus command",
            CmdOutput::ok("bogus command\nunknown input `bogus'"),
        );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_cli: vec!["bogus command".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("bogus command"), "{err}");
        // The file record must not move on failure.
        assert!(!dir.path().join("plan-current.txt").exists());
    }

    // -- SRv6 conversion guard (ED-09a) ----------------

    #[test]
    fn seg6_encap_routes_parses_single_and_multipath() {
        let output = "\
fd00:1::/64 encap seg6 mode encap segs fd00:2::1 dev wan0 proto zebra metric 20 pref medium
fd00:3::/64 via fe80::1 dev wan0 proto zebra metric 20 pref medium
fd00:4::/64 proto zebra metric 20 pref medium
\tnexthop encap seg6 mode encap segs fd00:5::1 dev wan1 weight 1
\tnexthop via fe80::2 dev wan1 weight 1
local fd00:6::1 dev lo table local proto kernel metric 0 pref medium
";
        assert_eq!(
            seg6_encap_routes(output),
            vec![
                ("fd00:1::/64".to_string(), "wan0".to_string()),
                ("fd00:4::/64".to_string(), "wan1".to_string()),
            ]
        );
        assert!(seg6_encap_routes("").is_empty());
    }

    #[test]
    fn seg6_guard_runs_only_on_vpp_with_zebra_rs() {
        let dir = tempfile::tempdir().unwrap();
        let seg6_dump = "fd00:1::/64 encap seg6 mode encap segs fd00:2::1 dev wan0 proto zebra\n";
        // VPP + zebra-rs: the guard dumps the kernel
        // routes (and warns; the apply still succeeds —
        // the route is not this configuration's doing).
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new().respond("route show table all", CmdOutput::ok(seg6_dump)),
        )));
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::ZebraRs,
            DataPlane::VppDpdk,
            None,
        )
        .unwrap();
        target.apply_full(&EdgePlan::default()).unwrap();
        assert_eq!(runner.calls_matching("route show table all"), 1);
        // VPP + FRR: no seg6 source, no dump.
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        target.apply_full(&EdgePlan::default()).unwrap();
        assert_eq!(runner.calls_matching("route show table all"), 0);
        // Kernel plane + zebra-rs: seg6 is native there.
        let runner = SharedRunner::default();
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        target.apply_full(&EdgePlan::default()).unwrap();
        assert_eq!(runner.calls_matching("route show table all"), 0);
    }

    // -- ikev2 anti-replay window ----------------------

    #[test]
    fn anti_replay_window_line_shape() {
        // The current spelling (patch 118).
        assert!(is_anti_replay_window_line(
            "ikev2 profile set tunnel_3 anti-replay-window 512"
        ));
        assert!(is_anti_replay_window_line(
            "ikev2 profile set gw anti-replay-window 64"
        ));
        // The pre-patch-118 spelling is still recognised
        // as the same family, for displaced old plans.
        assert!(is_anti_replay_window_line(
            "set ikev2 profile tunnel-3 anti-replay-window 512"
        ));
        assert!(!is_anti_replay_window_line(
            "ikev2 profile set tunnel_3 replay-check on"
        ));
        assert!(!is_anti_replay_window_line("set interface state loop0 up"));
        assert!(!is_anti_replay_window_line(
            "ikev2 profile set tunnel_3 anti-replay-window"
        ));
        assert!(!is_anti_replay_window_line(
            "set ikev2 profile tunnel-3 anti-replay-window"
        ));
    }

    /// A runner and an ops pair sharing one ordered
    /// event log, so a test can assert ordering across
    /// the CLI/API seam.
    #[derive(Clone, Default)]
    struct EventLog(Arc<Mutex<Vec<String>>>);

    impl EventLog {
        fn events(&self) -> Vec<String> {
            self.0.lock().expect("log lock").clone()
        }
        fn clear(&self) {
            self.0.lock().expect("log lock").clear();
        }
    }

    struct EventRunner(EventLog);

    impl CommandRunner for EventRunner {
        fn run(&mut self, argv: &[&str], _stdin: Option<&str>) -> Result<CmdOutput, String> {
            self.0
                 .0
                .lock()
                .expect("log lock")
                .push(format!("cmd {}", argv.join(" ")));
            // The deployed shape: a synchronous crypto
            // engine is registered (F42 preflight).
            if argv.join(" ").contains("show crypto engines") {
                return Ok(CmdOutput::ok(
                    "Name Prio Description\nopenssl 50 OpenSSL Engine\n",
                ));
            }
            Ok(CmdOutput::ok(""))
        }
    }

    struct EventOps {
        log: EventLog,
        inner: FakeVppApiOps,
    }

    impl EventOps {
        fn sync_log(&mut self, before: usize) {
            for call in &self.inner.calls[before..] {
                self.log
                    .0
                    .lock()
                    .expect("log lock")
                    .push(format!("api {call}"));
            }
        }
    }

    impl VppApiOps for EventOps {
        fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
            let before = self.inner.calls.len();
            let out = self.inner.acl_replace(tag, rules);
            self.sync_log(before);
            out
        }
        fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.acl_apply(interface, tag);
            self.sync_log(before);
            out
        }
        fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.nat44_interface_feature(feature);
            self.sync_log(before);
            out
        }
        fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.nat44_static_mapping(mapping);
            self.sync_log(before);
            out
        }
        fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.ikev2(op);
            self.sync_log(before);
            out
        }
        fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.vrrp_vr(vr);
            self.sync_log(before);
            out
        }
        fn lan_nat_converge(
            &mut self,
            rules: &[LanNatRule],
            loopback: Option<&str>,
        ) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.lan_nat_converge(rules, loopback);
            self.sync_log(before);
            out
        }
        fn qos_converge(
            &mut self,
            traffic_map: &[(String, String, String)],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.qos_converge(traffic_map, policies);
            self.sync_log(before);
            out
        }
        fn appid_converge(
            &mut self,
            apps: &[AppIdApp],
            attaches: &[String],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            let before = self.inner.calls.len();
            let out = self.inner.appid_converge(apps, attaches, policies);
            self.sync_log(before);
            out
        }
        fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
            let before = self.inner.calls.len();
            let out = self.inner.sw_interface_dump();
            self.sync_log(before);
            out
        }
    }

    fn event_target(dir: &Path, log: &EventLog) -> RealTarget {
        make_target(
            dir,
            Box::new(EventRunner(log.clone())),
            Box::new(EventOps {
                log: log.clone(),
                inner: FakeVppApiOps::default(),
            }),
            DataPlane::VppDpdk,
        )
    }

    #[test]
    fn anti_replay_window_runs_after_profile_creation() {
        let dir = tempfile::tempdir().unwrap();
        let log = EventLog::default();
        let mut target = event_target(dir.path(), &log);
        // The converter emits the window line in the
        // vpp_cli section, ahead of nothing in
        // particular; the applier must still run it
        // only after the binary API created the profile,
        // while ordinary CLI lines keep their
        // before-the-API order.
        let plan = EdgePlan {
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "ikev2 profile set tunnel_3 anti-replay-window 512".to_string(),
            ],
            vpp_api: vec!["ikev2 profile add tunnel_3".to_string()],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let events = log.events();
        let pos = |needle: &str| {
            events
                .iter()
                .position(|event| event.contains(needle))
                .unwrap_or_else(|| panic!("{needle} missing in {events:?}"))
        };
        assert!(
            pos("create loopback interface instance 0") < pos("api ikev2"),
            "{events:?}"
        );
        assert!(pos("api ikev2") < pos("anti-replay-window"), "{events:?}");
    }

    #[test]
    fn anti_replay_window_delete_paths_never_run_it() {
        let dir = tempfile::tempdir().unwrap();
        let log = EventLog::default();
        let mut target = event_target(dir.path(), &log);
        // Same-plan delete: the plan deletes the profile
        // it would set the window on, so the window line
        // is suppressed entirely.
        let plan = EdgePlan {
            vpp_cli: vec!["ikev2 profile set tunnel_3 anti-replay-window 512".to_string()],
            vpp_api: vec!["ikev2 profile del tunnel_3".to_string()],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        assert!(
            !log.events()
                .iter()
                .any(|event| event.contains("anti-replay-window")),
            "{:?}",
            log.events()
        );
        // Resulting-plan delete: after the profile plan
        // applied, a delta whose resulting plan no longer
        // carries the tunnel applies cleanly and runs no
        // window line against the gone profile.
        let with_profile = EdgePlan {
            vpp_cli: vec!["ikev2 profile set tunnel_3 anti-replay-window 512".to_string()],
            vpp_api: vec!["ikev2 profile add tunnel_3".to_string()],
            ..Default::default()
        };
        target.apply_full(&with_profile).unwrap();
        log.clear();
        let empty = EdgePlan::default();
        target.apply_delta(&empty, &empty, &empty).unwrap();
        assert!(
            !log.events()
                .iter()
                .any(|event| event.contains("anti-replay-window")),
            "{:?}",
            log.events()
        );
        // Displaced old plan: a pre-patch-118 plan (old
        // window spelling, hyphenated profile) replaced
        // by an empty plan retracts cleanly — the window
        // line is a retraction no-op in either spelling
        // and the profile delete comes from the API
        // retraction of its add line.
        let old_plan = EdgePlan {
            vpp_cli: vec!["set ikev2 profile tunnel-3 anti-replay-window 512".to_string()],
            vpp_api: vec!["ikev2 profile add tunnel-3".to_string()],
            ..Default::default()
        };
        log.clear();
        target.apply_full_replacing(&empty, &old_plan).unwrap();
        assert!(
            !log.events()
                .iter()
                .any(|event| event.contains("anti-replay-window")),
            "{:?}",
            log.events()
        );
        assert!(
            log.events().iter().any(|event| event.contains("api ikev2")),
            "{:?}",
            log.events()
        );
    }

    // -- patch 118: parameter tunnel deletes ------------

    /// The `vppctl` command lines a runner saw, in
    /// order (the line is the last argv element).
    fn vppctl_lines(runner: &SharedRunner) -> Vec<String> {
        runner
            .calls()
            .iter()
            .filter(|(argv, _)| argv.first().map(String::as_str) == Some("vppctl"))
            .map(|(argv, _)| argv.last().expect("vppctl line").clone())
            .collect()
    }

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    #[test]
    fn vpp_cli_retract_synthesises_parameter_tunnel_deletes() {
        // A displaced pre-patch-118 PSK tunnel plan: old
        // port spellings, verb-less protect, old
        // anti-replay spelling. The retraction parses
        // the create lines and renders the parameter
        // deletes the pinned VPP accepts — src_port
        // repeated (identity), dst_port omitted (not
        // identity), GRE `teb del`, loopback `intfc` —
        // in reverse construction order. The protect
        // line needs no delete of its own: its GRE is
        // being deleted.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let retract = lines(&[
            "create loopback interface instance 1",
            "ipsec sa add 100 spi 1020 esp crypto-alg aes-cbc-128 crypto-key aa integr-alg sha1-96 integr-key bb",
            "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb",
            // F45: the unnumbered IP4 enable leaves with
            // the GRE delete; no retraction of its own.
            "set interface unnumbered gre0 use loop1",
            "ipsec tunnel protect gre0 sa-in 100 sa-out 101",
            "set interface state gre0 up",
            "set interface l2 bridge gre0 1",
            "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src-port 1234 dst-port 5678 vni 5",
            "set interface state vxlan_tunnel0 up",
            "set interface l2 bridge vxlan_tunnel0 2",
            "set ikev2 profile tunnel-3 anti-replay-window 512",
        ]);
        target.exec_vpp_cli_retract(&retract, &[]).unwrap();
        assert_eq!(
            vppctl_lines(&runner),
            lines(&[
                "set interface state vxlan_tunnel0 down",
                "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 1234 vni 5 del",
                "set interface state gre0 down",
                "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb del",
                "ipsec sa del 100",
                "delete loopback interface intfc loop1",
            ])
        );
    }

    #[test]
    fn vpp_cli_retract_identical_params_in_resulting_plan_survive() {
        // The spelling-upgrade case: the displaced plan
        // carries the hyphenated create, the resulting
        // plan the underscore create for the identical
        // tunnel. Retraction must not delete the
        // surviving tunnel. A dst_port-only change is
        // not identical, though: it deletes (and the
        // apply re-creates), because a re-create alone
        // would answer already-exists and keep the old
        // port.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let retract = lines(&[
            "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb",
            "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src-port 1234 dst-port 5678 vni 5",
        ]);
        let resulting = lines(&[
            "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb",
            "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 1234 dst_port 5678 vni 5",
        ]);
        target.exec_vpp_cli_retract(&retract, &resulting).unwrap();
        assert!(
            vppctl_lines(&runner).is_empty(),
            "{:?}",
            vppctl_lines(&runner)
        );

        let resulting = lines(&[
            "create gre tunnel src 10.101.0.7 dst 10.101.0.6 teb",
            "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 1234 dst_port 9999 vni 5",
        ]);
        target.exec_vpp_cli_retract(&retract, &resulting).unwrap();
        assert_eq!(
            vppctl_lines(&runner),
            lines(&[
                "create vxlan tunnel src 203.0.113.2 dst 198.51.100.2 src_port 1234 vni 5 del",
            ])
        );
    }

    #[test]
    fn vpp_cli_retract_deletes_lan_nat_receive_route_first() {
        // F27: the displaced LAN NAT plan's mapped-prefix
        // receive route deletes before the loopback it
        // names (reverse construction order), so the
        // route never outlives its interface.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let retract = lines(&[
            "create loopback interface instance 0",
            "set interface ip address loop0 169.254.0.1/32",
            "set interface state loop0 up",
            "ip route add 100.64.0.0/24 via rx-ip4 loop0",
        ]);
        target.exec_vpp_cli_retract(&retract, &[]).unwrap();
        assert_eq!(
            vppctl_lines(&runner),
            lines(&[
                "ip route del 100.64.0.0/24 via rx-ip4 loop0",
                "set interface state loop0 down",
                "set interface ip address del loop0 169.254.0.1/32",
                "delete loopback interface intfc loop0",
            ])
        );
    }

    #[test]
    fn vpp_cli_retract_protect_delete_synthesis() {
        // The GRE survives (its state/bridge lines are in
        // the resulting plan) but the protection leaves:
        // a bare `protect del` is synthesised, for both
        // the current and the pre-patch-118 protect
        // spelling. Re-protected in the resulting plan
        // (either spelling) needs no delete, and a
        // displaced `protect del` line itself is a no-op.
        let surviving = lines(&[
            "set interface state gre0 up",
            "set interface l2 bridge gre0 1",
        ]);
        for protect in [
            "ipsec tunnel protect add gre0 sa-in 100 sa-out 101",
            "ipsec tunnel protect gre0 sa-in 100 sa-out 101",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let runner = SharedRunner::default();
            let mut target = make_target(
                dir.path(),
                Box::new(runner.clone()),
                Box::new(FakeVppApiOps::default()),
                DataPlane::VppDpdk,
            );
            // The real diff shape: only the protect line
            // is displaced; the GRE's own lines survive
            // in the resulting plan.
            target
                .exec_vpp_cli_retract(&lines(&[protect]), &surviving)
                .unwrap();
            assert_eq!(
                vppctl_lines(&runner),
                lines(&["ipsec tunnel protect del gre0"]),
                "{protect}"
            );
        }
        for re_protect in [
            "ipsec tunnel protect add gre0 sa-in 102 sa-out 103",
            "ipsec tunnel protect gre0 sa-in 102 sa-out 103",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let runner = SharedRunner::default();
            let mut target = make_target(
                dir.path(),
                Box::new(runner.clone()),
                Box::new(FakeVppApiOps::default()),
                DataPlane::VppDpdk,
            );
            let retract = lines(&["ipsec tunnel protect add gre0 sa-in 100 sa-out 101"]);
            let mut resulting = surviving.clone();
            resulting.push(re_protect.to_string());
            target.exec_vpp_cli_retract(&retract, &resulting).unwrap();
            assert!(vppctl_lines(&runner).is_empty(), "{re_protect}");
        }
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        target
            .exec_vpp_cli_retract(&lines(&["ipsec tunnel protect del gre0"]), &[])
            .unwrap();
        assert!(vppctl_lines(&runner).is_empty());
    }

    #[test]
    fn vpp_cli_marker_verdict_covers_the_probe_texts() {
        // The exact pinned-VPP texts (patch 118 probe),
        // intent-gated: an absent-delete text blesses
        // only a retract, an already-exists text only an
        // apply, and a hard rejection neither.
        let absent = [
            "create vxlan tunnel: tunnel does not exist...",
            "create gre tunnel: GRE tunnel doesn't exist",
            "delete loopback interface: unknown interface 'loop5'",
            "ipsec sa del: failed: -6",
            "ipsec tunnel protect del: IPsec tunnel protection failed: -6",
        ];
        for text in absent {
            assert_eq!(vpp_cli_marker_verdict(text, true), Some(Ok(())), "{text}");
            assert_eq!(vpp_cli_marker_verdict(text, false), None, "{text}");
        }
        let present = [
            "create vxlan tunnel: tunnel already exists...",
            "create gre tunnel: GRE tunnel already exists...",
            "ipsec sa add: failed: -116",
        ];
        for text in present {
            assert_eq!(vpp_cli_marker_verdict(text, false), Some(Ok(())), "{text}");
            assert_eq!(vpp_cli_marker_verdict(text, true), None, "{text}");
        }
        for text in [
            "delete: unknown input `vxlan tunnel vxlan_tunnel0'",
            "create vxlan tunnel: parse error: 'name myvxlan'",
        ] {
            assert!(matches!(vpp_cli_marker_verdict(text, true), Some(Err(_))));
            assert!(matches!(vpp_cli_marker_verdict(text, false), Some(Err(_))));
        }
        // Success output is often empty; no marker, the
        // exit status decides.
        assert_eq!(vpp_cli_marker_verdict("", true), None);
        assert_eq!(vpp_cli_marker_verdict("DELETED (1)", true), None);
    }

    // -- NetworkManager connections (AG-11) ---------------

    fn nm_plan() -> EdgePlan {
        EdgePlan {
            dataplane: DataPlane::Kernel,
            nm_connections: vec![crate::nm::NmConnection {
                name: "reflexion-usb-1-2-gsm".to_string(),
                dev_id: "usb:1-2".to_string(),
                ifname: "wwan0".to_string(),
                kind: crate::nm::NmKind::Gsm,
                properties: vec![
                    crate::nm::NmProperty::new("gsm.apn", "internet.example"),
                    crate::nm::NmProperty::secret("gsm.pin", "1234"),
                ],
            }],
            ..Default::default()
        }
    }

    #[test]
    fn nm_connections_converge_and_retract_through_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        target.apply_full(&nm_plan()).unwrap();
        assert_eq!(runner.calls_matching("nmcli connection add type gsm"), 1);
        assert_eq!(
            runner.calls_matching("nmcli connection up reflexion-usb-1-2-gsm"),
            1
        );
        assert_eq!(file_mode(&dir.path().join("nm-connections.json")), 0o600);
        // The persisted plan text never carries the PIN.
        let plan_text = fs::read_to_string(dir.path().join("plan-current.txt")).unwrap();
        assert!(!plan_text.contains("1234"), "{plan_text}");
        // Dropping the connection from the plan retracts
        // it through the record.
        target.apply_full(&EdgePlan::default()).unwrap();
        assert_eq!(
            runner.calls_matching("nmcli connection delete reflexion-usb-1-2-gsm"),
            1
        );
    }

    #[test]
    fn nm_connection_on_the_management_interface_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut cfg = cfg_for(dir.path());
        cfg.management_interface = Some("wwan0".to_string());
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg,
        );
        let err = target.apply_full(&nm_plan()).unwrap_err();
        assert!(err.contains("management interface"), "{err}");
        assert_eq!(runner.calls_matching("nmcli"), 0);
    }

    // -- host files (ED-10) ------------------------------

    fn cfg_with_swanctl(dir: &Path) -> TargetConfig {
        let mut cfg = cfg_for(dir);
        cfg.swanctl_config_path = dir.join("swanctl/conf.d/reflexion.conf");
        cfg
    }

    fn make_target_with_cfg(
        dir: &Path,
        runner: Box<dyn CommandRunner>,
        vpp: Box<dyn VppApiOps>,
        dataplane: DataPlane,
        cfg: TargetConfig,
    ) -> RealTarget {
        RealTarget::new(runner, vpp, dir, cfg, ControlPlane::Frr, dataplane, None).unwrap()
    }

    fn file_mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn swanctl_local_pair_mirror_heals_before_load_all() {
        // Generation ran on a VPP plane (pair in the
        // state IKEv2 directory only); the first
        // kernel-family apply mirrors cert+key into
        // strongSwan's directories before --load-all,
        // key 0600, and a missing pair fails by name.
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_with_swanctl(dir.path());
        let conf_path = cfg.swanctl_config_path.clone();
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg,
        );
        let plan = EdgePlan {
            host_files: vec![HostFile {
                path: conf_path.display().to_string(),
                mode: 0o600,
                content: "connections {\n    tunnel-3 {\n        local {\n            auth = pubkey\n            certs = local_certificate_edge-a.pem\n        }\n    }\n}\n".to_string(),
            }],
            ..Default::default()
        };
        // No pair yet: named failure, no load.
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("get-device-certificate"), "{err}");
        assert_eq!(runner.calls_matching("swanctl --load-all"), 0);
        // Pair generated on-device: mirror heals.
        let ikev2 = dir.path().join("ikev2");
        fs::create_dir_all(&ikev2).unwrap();
        fs::write(ikev2.join("local_certificate_edge-a.pem"), "CERT").unwrap();
        fs::write(ikev2.join("local_key_edge-a.pem"), "KEY").unwrap();
        target.apply_full(&plan).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("swanctl/x509/local_certificate_edge-a.pem"))
                .unwrap(),
            "CERT"
        );
        let key = dir.path().join("swanctl/private/local_key_edge-a.pem");
        assert_eq!(fs::read_to_string(&key).unwrap(), "KEY");
        assert_eq!(file_mode(&key), 0o600);
        assert_eq!(runner.calls_matching("swanctl --load-all"), 1);
    }

    #[test]
    fn host_files_write_rotate_and_remove_with_the_plan() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let cert_path = dir.path().join("ikev2/remote_certificate_edge-b.pem");
        let plan = EdgePlan {
            host_files: vec![HostFile {
                path: cert_path.display().to_string(),
                mode: 0o644,
                content: "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
                    .to_string(),
            }],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        assert_eq!(
            fs::read_to_string(&cert_path).unwrap(),
            "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
        );
        assert_eq!(file_mode(&cert_path), 0o644);
        // The record names the provisioned file.
        let record: HostFilesRecord =
            serde_json::from_str(&fs::read_to_string(dir.path().join("host-files.json")).unwrap())
                .unwrap();
        assert_eq!(record.files.len(), 1);
        assert_eq!(record.files[0].mode, 0o644);

        // Rotation: same path, new content and mode.
        let rotated = EdgePlan {
            host_files: vec![HostFile {
                path: cert_path.display().to_string(),
                mode: 0o600,
                content: "-----BEGIN CERTIFICATE-----\nREVG\n-----END CERTIFICATE-----\n"
                    .to_string(),
            }],
            ..Default::default()
        };
        target.apply_full(&rotated).unwrap();
        assert_eq!(
            fs::read_to_string(&cert_path).unwrap(),
            "-----BEGIN CERTIFICATE-----\nREVG\n-----END CERTIFICATE-----\n"
        );
        assert_eq!(file_mode(&cert_path), 0o600);

        // Removal: the empty plan retracts the file.
        target.apply_full(&EdgePlan::default()).unwrap();
        assert!(!cert_path.exists());
        let record: HostFilesRecord =
            serde_json::from_str(&fs::read_to_string(dir.path().join("host-files.json")).unwrap())
                .unwrap();
        assert!(record.files.is_empty());
        // No swanctl configuration was ever in play, so
        // swanctl is never invoked.
        assert_eq!(runner.calls_matching("swanctl"), 0);
    }

    #[test]
    fn swanctl_loads_on_change_terminates_removed_and_is_quiet_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_with_swanctl(dir.path());
        let conf_path = cfg.swanctl_config_path.clone();
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg,
        );
        let conf = |names: &[&str]| -> EdgePlan {
            let mut content = String::from("connections {\n");
            for name in names {
                content.push_str(&format!("    {name} {{\n        version = 2\n    }}\n"));
            }
            content.push_str("}\n");
            EdgePlan {
                host_files: vec![HostFile {
                    path: conf_path.display().to_string(),
                    mode: 0o600,
                    content,
                }],
                ..Default::default()
            }
        };
        target.apply_full(&conf(&["tunnel-3", "tunnel-4"])).unwrap();
        assert!(conf_path.exists());
        assert_eq!(file_mode(&conf_path), 0o600);
        assert_eq!(runner.calls_matching("swanctl --load-all"), 1);
        assert_eq!(runner.calls_matching("--terminate"), 0);

        // An unchanged re-apply runs nothing.
        target.apply_full(&conf(&["tunnel-3", "tunnel-4"])).unwrap();
        assert_eq!(runner.calls_matching("swanctl --load-all"), 1);
        assert_eq!(runner.calls_matching("--terminate"), 0);

        // tunnel-4 leaves: its SAs are terminated, then
        // the new set is loaded.
        target.apply_full(&conf(&["tunnel-3"])).unwrap();
        assert_eq!(runner.calls_matching("--terminate --ike tunnel-4"), 1);
        assert_eq!(runner.calls_matching("swanctl --load-all"), 2);
        let calls = runner.calls();
        let terminate_at = calls
            .iter()
            .position(|(argv, _)| argv.join(" ").contains("--terminate"))
            .unwrap();
        let second_load_at = calls
            .iter()
            .rposition(|(argv, _)| argv.join(" ").contains("--load-all"))
            .unwrap();
        assert!(terminate_at < second_load_at, "{calls:?}");

        // The last tunnel leaves: the file is removed and
        // its SAs terminated; there is nothing to load.
        target.apply_full(&EdgePlan::default()).unwrap();
        assert!(!conf_path.exists());
        assert_eq!(runner.calls_matching("--terminate --ike tunnel-3"), 1);
        assert_eq!(runner.calls_matching("swanctl --load-all"), 2);
    }

    #[test]
    fn swanctl_connection_names_come_from_the_connections_section() {
        let names = parse_swanctl_connection_names(
            "# comment\nconnections {\n    tunnel-3 {\n        children {\n            \
             tunnel-3 {\n            }\n        }\n    }\n    tunnel-4 {\n    }\n}\n\
             secrets {\n    ike-tunnel-3 {\n    }\n}\n",
        );
        assert_eq!(names, vec!["tunnel-3".to_string(), "tunnel-4".to_string()]);
        assert!(parse_swanctl_connection_names("").is_empty());
    }

    /// Ops that read the certificate file at the moment
    /// the IKEv2 profile operations run, so the test can
    /// prove the file was already provisioned.
    struct CertProbeOps {
        inner: FakeVppApiOps,
        cert_path: PathBuf,
        seen: Arc<Mutex<Option<String>>>,
    }

    impl VppApiOps for CertProbeOps {
        fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
            self.inner.acl_replace(tag, rules)
        }
        fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
            self.inner.acl_apply(interface, tag)
        }
        fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
            self.inner.nat44_interface_feature(feature)
        }
        fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
            self.inner.nat44_static_mapping(mapping)
        }
        fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
            *self.seen.lock().expect("probe lock") = fs::read_to_string(&self.cert_path).ok();
            self.inner.ikev2(op)
        }
        fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
            self.inner.vrrp_vr(vr)
        }
        fn lan_nat_converge(
            &mut self,
            rules: &[LanNatRule],
            loopback: Option<&str>,
        ) -> Result<(), String> {
            self.inner.lan_nat_converge(rules, loopback)
        }
        fn qos_converge(
            &mut self,
            traffic_map: &[(String, String, String)],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            self.inner.qos_converge(traffic_map, policies)
        }
        fn appid_converge(
            &mut self,
            apps: &[AppIdApp],
            attaches: &[String],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            self.inner.appid_converge(apps, attaches, policies)
        }
        fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
            self.inner.sw_interface_dump()
        }
    }

    #[test]
    fn the_certificate_file_lands_before_the_ikev2_profile_runs() {
        let dir = tempfile::tempdir().unwrap();
        let cert_path = dir.path().join("ikev2/remote_certificate_edge-b.pem");
        let seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let ops = CertProbeOps {
            inner: FakeVppApiOps::default(),
            cert_path: cert_path.clone(),
            seen: seen.clone(),
        };
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(ops),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec![
                "ikev2 profile add tunnel_3".to_string(),
                "ikev2 profile set tunnel_3 auth certificate edge-b".to_string(),
            ],
            host_files: vec![HostFile {
                path: cert_path.display().to_string(),
                mode: 0o644,
                content: "-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"
                    .to_string(),
            }],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        // At the moment the profile's auth call ran, the
        // certificate it names was already on disk.
        assert_eq!(
            seen.lock().expect("probe lock").as_deref(),
            Some("-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n")
        );
    }

    // -- frr ----------------------------------------------

    #[test]
    fn frr_validate_precedes_apply_precedes_write() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            frr_config: vec![
                "router ospf".to_string(),
                " ospf router-id 1.1.1.1".to_string(),
                "!".to_string(),
                "ip route 10.0.0.0/8 192.0.2.1".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        // The nexthop preflight's management detection
        // runs first (F5); the vtysh sequence follows.
        let calls: Vec<_> = runner
            .calls()
            .into_iter()
            .filter(|(argv, _)| argv[0] == "vtysh")
            .collect();
        assert_eq!(calls.len(), 4, "{calls:?}");
        // The F44 pre-flight probe precedes everything:
        // FRR must answer before anything mutates.
        assert_eq!(calls[0].0.join(" "), "vtysh -c show ip route summary");
        let validate = calls[1].0.join(" ");
        assert!(
            validate.contains("-C") && validate.contains("frr-staging.conf"),
            "{validate}"
        );
        let apply = calls[2].0.join(" ");
        assert!(apply.contains("configure terminal"), "{apply}");
        assert!(apply.contains("ospf router-id 1.1.1.1"), "{apply}");
        assert!(apply.contains("ip route 10.0.0.0/8 192.0.2.1"), "{apply}");
        assert!(!apply.contains(" ! "), "{apply}");
        assert_eq!(calls[3].0.join(" "), "vtysh -c write");
    }

    #[test]
    fn frr_validation_failure_never_touches_the_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::failing("-C"))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            frr_config: vec!["ip route 10.0.0.0/8 192.0.2.1".to_string()],
            ..Default::default()
        };
        assert!(target.apply_full(&plan).is_err());
        let vtysh: Vec<_> = runner
            .calls()
            .into_iter()
            .filter(|(argv, _)| argv[0] == "vtysh")
            .collect();
        // The F44 read-only probe and the offline
        // validation ran; no configuration invocation
        // ever touched the daemon.
        assert_eq!(vtysh.len(), 2, "{vtysh:?}");
        assert!(
            vtysh
                .iter()
                .all(|(argv, _)| !argv.join(" ").contains("configure terminal")),
            "{vtysh:?}"
        );
    }

    #[test]
    fn frr_unavailable_and_fib_entry_classifiers_match_observed_shapes() {
        // F44: the exact tranche-13 vtysh message, and
        // only that message, is the retryable outcome.
        assert!(frr_unavailable(
            "Exiting: failed to connect to any daemons."
        ));
        assert!(!frr_unavailable("% Unknown command[4]: ip route"));
        assert!(!frr_unavailable(""));
        // The pinned VPP FIB shapes (probed): a synced
        // route carries an attached nexthop; the absent
        // shape renders the covering drop default.
        let present = "192.168.60.0/24 fib:0 index:25 locks:2\n  \
            lcp-rt-dynamic refs:1 src-flags:added,contributing,active,\n      \
            path:[54] pl-index:38 ip4 weight=1 pref=20 attached-nexthop:  \
            oper-flags:resolved,\n        10.10.1.2 p6-wan-a/1\n";
        assert!(fib_entry_present(present, "192.168.60.0/24"));
        let absent = "0.0.0.0/0 fib:0 index:0 locks:2\n  \
            default-route refs:1 entry-flags:drop,\n      \
            path:[0] pl-index:0 ip4 weight=1 pref=0 special:  cfg-flags:drop,\n        \
            [@0]: dpo-drop ip4\n";
        assert!(!fib_entry_present(absent, "192.168.60.0/24"));
        assert!(!fib_entry_present(absent, "0.0.0.0/0"));
    }

    #[test]
    fn frr_restart_window_is_ridden_out_and_apply_converges() {
        // F44 tranche-13 shape: vtysh answers
        // `failed to connect to any daemons` while FRR
        // restarts, then answers. The pre-flight rides
        // the window out and the apply converges in one
        // sync instead of 502ing half-installed.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().failing_first(
            "show ip route summary",
            3,
            "Exiting: failed to connect to any daemons.",
        ))));
        let mut cfg = cfg_for(dir.path());
        cfg.frr_unavailable_budget = std::time::Duration::from_secs(5);
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
            cfg,
        );
        let plan = EdgePlan {
            frr_config: vec!["ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string()],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        assert_eq!(runner.calls_matching("show ip route summary"), 4);
        // Second apply (daemon stable) is a no-op
        // success: idempotence after the restart.
        target.apply_full(&plan).unwrap();
    }

    #[test]
    fn frr_unavailable_past_budget_fails_named_with_nothing_applied() {
        // F44: FRR never comes back inside the budget.
        // The apply fails by name at the pre-flight and
        // no VPP CLI line runs — nothing half-installs.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().failing_first(
            "show ip route summary",
            usize::MAX,
            "Exiting: failed to connect to any daemons.",
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_cli: vec!["create loopback interface instance 7".to_string()],
            frr_config: vec!["ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("FRR is unavailable"), "{err}");
        assert!(err.contains("nothing applied"), "{err}");
        assert!(err.contains("F44"), "{err}");
        assert_eq!(
            runner.calls_matching("create loopback"),
            0,
            "no VPP state was programmed"
        );
        assert_eq!(runner.calls_matching("configure terminal"), 0);
    }

    #[test]
    fn lcp_mtu_converges_both_sides_and_fails_named_on_mismatch() {
        // F47 tranche-17 shape: the tap sat at MTU 9000
        // against a saved 1500 and the next apply reset a
        // manual correction. The apply now sets the tap
        // side after the CLI section and reads both
        // sides back; a mismatch on either side fails by
        // name instead of returning success.
        let plan = EdgePlan {
            vpp_cli: vec![
                "set interface ip address p6-wan-a/1 10.10.1.1/30".to_string(),
                "set interface mtu packet 1500 p6-wan-a/1".to_string(),
                "set interface state p6-wan-a/1 up".to_string(),
                "lcp create p6-wan-a/1 host-if vpp0".to_string(),
            ],
            ..Default::default()
        };
        // Converged: tap set + both readbacks run, in
        // that order, and the apply succeeds. A second
        // apply re-asserts the same MTU (idempotent).
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
        );
        target.apply_full(&plan).unwrap();
        target.apply_full(&plan).unwrap();
        let calls: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        let position = |needle: &str| {
            calls
                .iter()
                .position(|call| call.contains(needle))
                .unwrap_or_else(|| panic!("{needle} in {calls:?}"))
        };
        assert!(
            position("lcp create p6-wan-a/1") < position("ip link set dev vpp0 mtu 1500"),
            "{calls:?}"
        );
        assert!(
            position("ip link set dev vpp0 mtu 1500") < position("ip -o link show dev vpp0"),
            "{calls:?}"
        );
        assert_eq!(runner.calls_matching("ip link set dev vpp0 mtu 1500"), 2);
        // Tap readback mismatch (the tranche-17 9000):
        // named failure.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "ip -o link show dev vpp0",
            CmdOutput {
                stdout: "120: vpp0: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 9000 \
                         qdisc fq_codel state UNKNOWN mode DEFAULT group default qlen 1000\n"
                    .to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
        );
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("tap vpp0"), "{err}");
        assert!(err.contains("9000"), "{err}");
        assert!(err.contains("F47"), "{err}");
        // VPP-side readback mismatch: named failure too.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "show interface",
            CmdOutput {
                stdout: "              Name               Idx    State  MTU (L3/IP4/IP6/MPLS)     Counter          Count\n\
                         p6-wan-a/1                        2      up          9000/0/0/0     rx packets                   165\n"
                    .to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
        );
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("VPP interface p6-wan-a/1"), "{err}");
        assert!(err.contains("F47"), "{err}");
    }

    #[test]
    fn lcp_mtu_retract_restores_the_physical_default() {
        // F47 restore: a physical interface leaving the
        // plan returns to the 1500 default (its tap dies
        // with the pair); a resulting MTU line overrides
        // the restore; loopback/tap devices are deleted
        // by their own lines and get no restore.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
        );
        let displaced = vec![
            "set interface mtu packet 9000 p6-wan-a/1".to_string(),
            "set interface mtu packet 1420 loop0".to_string(),
            "lcp create p6-wan-a/1 host-if vpp0".to_string(),
            "lcp create loop0 host-if vpp1".to_string(),
        ];
        target.exec_vpp_cli_retract(&displaced, &[]).unwrap();
        assert_eq!(
            runner.calls_matching("set interface mtu packet 1500 p6-wan-a/1"),
            1
        );
        assert_eq!(runner.calls_matching("mtu packet 1500 loop0"), 0);
        // Overridden by the resulting plan: no restore.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
        );
        target
            .exec_vpp_cli_retract(
                &displaced,
                &["set interface mtu packet 1492 p6-wan-a/1".to_string()],
            )
            .unwrap();
        assert_eq!(
            runner.calls_matching("set interface mtu packet 1500 p6-wan-a/1"),
            0
        );
        // Host-command inverse: restore the default.
        assert_eq!(
            invert_host_command("ip link set dev eth1 mtu 9000").unwrap(),
            Some(vec![
                "ip".to_string(),
                "link".to_string(),
                "set".to_string(),
                "dev".to_string(),
                "eth1".to_string(),
                "mtu".to_string(),
                "1500".to_string(),
            ])
        );
    }

    #[test]
    fn fib_readback_fails_named_when_linux_cp_route_never_syncs() {
        // F44 tranche-13 diag shape: the FRR apply
        // succeeds but the static route never reaches
        // the VPP FIB. The apply must not return
        // success over the blackhole. F56: the readback
        // re-asserts the missing route in FRR exactly
        // twice (at one-/two-thirds of the budget)
        // before failing by name.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        runner.respond(
            "show ip fib 192.168.60.0/24",
            "0.0.0.0/0 fib:0 index:0 locks:2\n  \
             default-route refs:1 entry-flags:drop,\n        \
             [@0]: dpo-drop ip4\n",
        );
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            frr_config: vec!["ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("linux-cp route sync"), "{err}");
        assert!(err.contains("192.168.60.0/24"), "{err}");
        assert!(err.contains("F44"), "{err}");
        assert!(err.contains("F56"), "{err}");
        assert!(err.contains("2 in-apply FRR re-assert(s)"), "{err}");
        assert_eq!(
            runner.calls_matching("no ip route 192.168.60.0/24 10.10.1.2 vpp0"),
            2
        );
    }

    #[test]
    fn fib_readback_reasserts_missing_route_within_the_same_apply() {
        // F56 tranche-22 shape: the static route
        // reaches the VPP FIB only once the FRR
        // configuration is re-asserted. The first apply
        // must converge by re-asserting the missing
        // route itself (negate + re-add, exactly the
        // plan's line, exactly once here because the
        // copy then lands) instead of 502ing and
        // leaving convergence to the watchdog restore
        // or a second apply.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new().fib_missing_until_reassert("192.168.60.0/24"),
        )));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            frr_config: vec![
                "ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string(),
                "ipv6 route fd00:60::/64 fd00::2 vpp0".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        // Exactly one re-assert, for the missing route
        // only: the IPv6 route was already present and
        // is not negated.
        assert_eq!(
            runner.calls_matching("no ip route 192.168.60.0/24 10.10.1.2 vpp0"),
            1
        );
        assert_eq!(runner.calls_matching("no ipv6 route fd00:60::/64"), 0);
        let reassert: Vec<Vec<String>> = runner
            .calls()
            .into_iter()
            .map(|(argv, _)| argv)
            .filter(|argv| {
                argv.iter()
                    .any(|arg| arg == "no ip route 192.168.60.0/24 10.10.1.2 vpp0")
            })
            .collect();
        assert_eq!(
            reassert,
            vec![vec![
                "vtysh".to_string(),
                "-c".to_string(),
                "configure terminal".to_string(),
                "-c".to_string(),
                "no ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string(),
                "-c".to_string(),
                "ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string(),
            ]]
        );
    }

    #[test]
    fn fib_readback_present_route_never_reasserts() {
        // F56 fast path: a route already in the FIB on
        // the first poll costs no vtysh re-assert and
        // no added latency.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            frr_config: vec!["ip route 192.168.60.0/24 10.10.1.2 vpp0".to_string()],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        assert_eq!(runner.calls_matching("no ip route"), 0);
    }

    #[test]
    fn negate_frr_handles_the_translators_forms() {
        // F33: negation groups whole blocks (header,
        // negated children, exit) and reverses group
        // order, so references retract before their
        // referents and no child ever runs context-less.
        let lines: Vec<String> = [
            "ip prefix-list rm_x permit 8.8.8.8/24",
            "route-map rm permit 10",
            " match ip address prefix-list rm_x",
            "!",
            "interface vpp1",
            " ip ospf cost 10",
            "!",
            "router ospf",
            " redistribute static",
            "!",
            "ip route 10.0.0.0/8 192.0.2.1",
            "no ip route 10.9.0.0/16 192.0.2.1",
            // The gateway6-derived default (F57).
            "ipv6 route ::/0 fe80::1 vpp0",
            // The LAN NAT advertisement forms (F27).
            "access-list flexiwan-redist-lan-nat-acl permit 100.64.0.0/24",
            "ip route 100.64.0.0/24 Null0",
        ]
        .iter()
        .map(|line| line.to_string())
        .collect();
        let negated = negate_frr(&lines).unwrap();
        let groups: Vec<Vec<&str>> = negated
            .iter()
            .map(|group| group.iter().map(String::as_str).collect())
            .collect();
        assert_eq!(
            groups,
            vec![
                vec!["no ip route 100.64.0.0/24 Null0"],
                vec!["no access-list flexiwan-redist-lan-nat-acl permit 100.64.0.0/24"],
                vec!["no ipv6 route ::/0 fe80::1 vpp0"],
                vec!["ip route 10.9.0.0/16 192.0.2.1"],
                vec!["no ip route 10.0.0.0/8 192.0.2.1"],
                vec!["router ospf", "no redistribute static", "exit"],
                vec!["interface vpp1", "no ip ospf cost 10", "exit"],
                vec![
                    "route-map rm permit 10",
                    "no match ip address prefix-list rm_x",
                    "exit",
                ],
                vec!["no ip prefix-list rm_x permit 8.8.8.8/24"],
            ]
        );
    }

    #[test]
    fn negate_frr_bgp_address_family_stays_in_its_block() {
        // The sibling nested form: address-family
        // grandchildren negate inside the sub-block, and
        // the sub-block unit reverses before the neighbor
        // definitions it activates.
        let lines: Vec<String> = [
            "router bgp 65001",
            " neighbor 203.0.113.1 remote-as 65002",
            " address-family ipv4 unicast",
            "  redistribute static route-map flexiwan-redist-lan-nat-rm",
            "  neighbor 203.0.113.1 activate",
            " exit-address-family",
            "!",
        ]
        .iter()
        .map(|line| line.to_string())
        .collect();
        let negated = negate_frr(&lines).unwrap();
        let groups: Vec<Vec<&str>> = negated
            .iter()
            .map(|group| group.iter().map(String::as_str).collect())
            .collect();
        assert_eq!(
            groups,
            vec![vec![
                "router bgp 65001",
                "address-family ipv4 unicast",
                "no redistribute static route-map flexiwan-redist-lan-nat-rm",
                "no neighbor 203.0.113.1 activate",
                "exit-address-family",
                "no neighbor 203.0.113.1 remote-as 65002",
                "exit",
            ]]
        );
    }

    #[test]
    fn negate_frr_rejects_unnegatable_lines() {
        let err = negate_frr(&["hostname edge-1".to_string()]).unwrap_err();
        assert!(err.contains("cannot mechanically negate"), "{err}");
        let err = negate_frr(&[" stray child".to_string()]).unwrap_err();
        assert!(err.contains("outside any block"), "{err}");
    }

    /// A vtysh fake faithful to the tranche-9 failure
    /// (F33): staged-config validation and apply both
    /// reject a block child that arrives without its
    /// enclosing header in the same invocation, with
    /// the observed `% Unknown command[4]: ...` shape,
    /// and the running state is tracked so a test can
    /// assert what a retraction actually removed.
    #[derive(Clone, Default)]
    struct VtyshFake {
        inner: Arc<Mutex<VtyshFakeState>>,
    }

    #[derive(Default)]
    struct VtyshFakeState {
        calls: Vec<Vec<String>>,
        present: Vec<String>,
    }

    impl VtyshFake {
        fn calls(&self) -> Vec<Vec<String>> {
            self.inner.lock().expect("vtysh fake lock").calls.clone()
        }
        fn present(&self) -> Vec<String> {
            self.inner.lock().expect("vtysh fake lock").present.clone()
        }
        fn context_error(command: &str) -> CmdOutput {
            CmdOutput {
                stdout: format!("% Unknown command[4]: {command}"),
                stderr: String::new(),
                success: false,
            }
        }
        fn run_commands(state: &mut VtyshFakeState, commands: &[String]) -> CmdOutput {
            let mut context: Vec<String> = Vec::new();
            for command in commands {
                let trimmed = command.trim();
                if trimmed == "configure terminal" || trimmed == "write" {
                    continue;
                }
                if trimmed == "exit" {
                    context.clear();
                    continue;
                }
                if trimmed == "exit-address-family" {
                    context.truncate(1);
                    continue;
                }
                let is_header = trimmed.starts_with("interface ")
                    || trimmed.starts_with("router ")
                    || trimmed.starts_with("route-map ")
                    || trimmed.starts_with("address-family ");
                // Block children are only known commands
                // inside their block.
                let is_child = [
                    "match ",
                    "no match ",
                    "redistribute ",
                    "no redistribute ",
                    "neighbor ",
                    "no neighbor ",
                    "ip ospf ",
                    "no ip ospf ",
                    "network ",
                    "no network ",
                    "set ",
                    "no set ",
                    "description ",
                    "no description ",
                ]
                .iter()
                .any(|prefix| trimmed.starts_with(prefix));
                if is_child && context.is_empty() {
                    return Self::context_error(trimmed);
                }
                if is_header {
                    if trimmed.starts_with("address-family ") {
                        context.truncate(1);
                    } else {
                        context.clear();
                    }
                    context.push(trimmed.to_string());
                    if !state.present.iter().any(|seen| seen == trimmed) {
                        state.present.push(trimmed.to_string());
                    }
                } else if let Some(stripped) = trimmed.strip_prefix("no ") {
                    state.present.retain(|seen| seen != stripped);
                } else if !state.present.iter().any(|seen| seen == trimmed) {
                    state.present.push(trimmed.to_string());
                }
            }
            CmdOutput::default_ok()
        }
    }

    impl CommandRunner for VtyshFake {
        fn run(&mut self, argv: &[&str], _stdin: Option<&str>) -> Result<CmdOutput, String> {
            let owned: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
            let mut state = self.inner.lock().expect("vtysh fake lock");
            state.calls.push(owned.clone());
            if owned.iter().any(|arg| arg == "-C") {
                // Validation reads the staged file and
                // judges it without touching state: the
                // same context rule, on a scratch copy.
                let file = owned
                    .iter()
                    .position(|arg| arg == "-f")
                    .map(|pos| owned[pos + 1].clone())
                    .expect("validation stages a file");
                let text = fs::read_to_string(&file).expect("staged file readable");
                let commands: Vec<String> = text.lines().map(str::to_string).collect();
                let mut scratch = VtyshFakeState {
                    calls: Vec::new(),
                    present: state.present.clone(),
                };
                return Ok(Self::run_commands(&mut scratch, &commands));
            }
            let commands: Vec<String> = owned
                .windows(2)
                .filter(|pair| pair[0] == "-c")
                .map(|pair| pair[1].clone())
                .collect();
            Ok(Self::run_commands(&mut state, &commands))
        }
    }

    /// The exact LAN NAT advertisement lines tranche 9
    /// applied (mapped prefix 10.10.1.10/32), in render
    /// order.
    fn lan_nat_advertisement_plan() -> EdgePlan {
        EdgePlan {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::Kernel,
            frr_config: [
                "access-list flexiwan-redist-lan-nat-acl permit 10.10.1.10/32",
                "!",
                "route-map flexiwan-redist-lan-nat-rm permit 1",
                " match ip address flexiwan-redist-lan-nat-acl",
                "!",
                "router ospf",
                " redistribute static route-map flexiwan-redist-lan-nat-rm",
                "!",
                "ip route 10.10.1.10/32 Null0",
                "!",
            ]
            .iter()
            .map(|line| line.to_string())
            .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn frr_lan_nat_advertisement_retracts_without_wedging() {
        // F33 tranche 9: apply the advertisement, retract
        // it by replacing with the empty plan, apply it
        // again, apply it again. Every step succeeds
        // against the context-faithful vtysh fake; the
        // old per-command retraction failed validation
        // on `no match ip address ...` and
        // `no redistribute static route-map ...` and
        // wedged all later applies.
        let dir = tempfile::tempdir().unwrap();
        let vtysh = VtyshFake::default();
        let mut target = make_target(
            dir.path(),
            Box::new(vtysh.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let advertisement = lan_nat_advertisement_plan();
        target.apply_full(&advertisement).unwrap();
        target
            .apply_full_replacing(&EdgePlan::default(), &advertisement)
            .unwrap();
        let present = vtysh.present();
        for gone in [
            "access-list flexiwan-redist-lan-nat-acl permit 10.10.1.10/32",
            "match ip address flexiwan-redist-lan-nat-acl",
            "route-map flexiwan-redist-lan-nat-rm permit 1",
            "redistribute static route-map flexiwan-redist-lan-nat-rm",
            "ip route 10.10.1.10/32 Null0",
        ] {
            assert!(
                !present.iter().any(|seen| seen == gone),
                "{gone} still present: {present:?}"
            );
        }
        // Retraction order: redistribution before the
        // route-map match before the access-list entry.
        let joined: Vec<String> = vtysh.calls().iter().map(|call| call.join(" ")).collect();
        let position = |needle: &str| {
            joined
                .iter()
                .position(|call| call.contains(needle))
                .unwrap_or_else(|| panic!("no call containing {needle}: {joined:?}"))
        };
        assert!(
            position("no redistribute static route-map")
                < position("no match ip address flexiwan-redist-lan-nat-acl"),
            "{joined:?}"
        );
        assert!(
            position("no match ip address flexiwan-redist-lan-nat-acl")
                < position("no access-list flexiwan-redist-lan-nat-acl"),
            "{joined:?}"
        );
        // Each block child travelled with its header in
        // one invocation.
        assert!(
            joined.iter().any(|call| {
                call.contains("route-map flexiwan-redist-lan-nat-rm permit 1")
                    && call.contains("no match ip address flexiwan-redist-lan-nat-acl")
            }),
            "{joined:?}"
        );
        assert!(
            joined.iter().any(|call| {
                call.contains("router ospf") && call.contains("no redistribute static route-map")
            }),
            "{joined:?}"
        );
        // Apply after retract is not wedged, and a second
        // apply of the same plan is idempotent.
        target.apply_full(&advertisement).unwrap();
        target.apply_full(&advertisement).unwrap();
        let present = vtysh.present();
        assert!(
            present
                .iter()
                .any(|seen| seen == "match ip address flexiwan-redist-lan-nat-acl"),
            "{present:?}"
        );
    }

    #[test]
    fn frr_delta_child_only_retract_carries_its_header() {
        // The delta form of F33: the `router ospf` block
        // survives (a network statement remains), only
        // the redistribution child leaves. The diff must
        // carry the header into the retract plan and the
        // group must run inside the block; a second,
        // identical delta is a no-op.
        let dir = tempfile::tempdir().unwrap();
        let vtysh = VtyshFake::default();
        let mut target = make_target(
            dir.path(),
            Box::new(vtysh.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = |lines: &[&str]| EdgePlan {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::Kernel,
            frr_config: lines.iter().map(|line| line.to_string()).collect(),
            ..Default::default()
        };
        let old = plan(&[
            "router ospf",
            " redistribute static route-map flexiwan-redist-lan-nat-rm",
            " network 192.168.50.0/24 area 0",
            "!",
        ]);
        let new = plan(&["router ospf", " network 192.168.50.0/24 area 0", "!"]);
        target.apply_full(&old).unwrap();
        let (apply, retract) = diff_plans(&old, &new);
        target.apply_delta(&apply, &retract, &new).unwrap();
        let present = vtysh.present();
        assert!(
            !present
                .iter()
                .any(|seen| seen.starts_with("redistribute static")),
            "{present:?}"
        );
        assert!(
            present
                .iter()
                .any(|seen| seen == "network 192.168.50.0/24 area 0"),
            "{present:?}"
        );
        // Second apply of the same desired state: the
        // delta is empty and succeeds.
        let (apply, retract) = diff_plans(&new, &new);
        assert!(apply.frr_config.is_empty() && retract.frr_config.is_empty());
        target.apply_delta(&apply, &retract, &new).unwrap();
        // And re-adding the child through a delta carries
        // the header on the apply side.
        let (apply, retract) = diff_plans(&new, &old);
        target.apply_delta(&apply, &retract, &old).unwrap();
        assert!(
            vtysh
                .present()
                .iter()
                .any(|seen| seen.starts_with("redistribute static")),
            "{:?}",
            vtysh.present()
        );
    }

    #[test]
    fn frr_retract_when_absent_is_a_named_skip() {
        // Retracting the advertisement from a daemon that
        // never had it (manual cleanup, a restart, the
        // tranche-9 recovery state): validation answers
        // the observed unknown-command shape and the
        // retraction succeeds as a named skip instead of
        // wedging the apply.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "-C",
            CmdOutput {
                stdout: "line 1: % Unknown command[4]: no match ip address \
                         flexiwan-redist-lan-nat-acl\nConfiguration \
                         file[/etc/frr/frr.conf] processing failure: 2"
                    .to_string(),
                stderr: String::new(),
                success: false,
            },
        );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        target
            .apply_full_replacing(&EdgePlan::default(), &lan_nat_advertisement_plan())
            .unwrap();
    }

    #[test]
    fn frr_retract_absent_route_is_a_named_skip() {
        // The route half of the same discipline: the
        // Null0 route already gone answers
        // `% Network not in table` on apply.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "no ip route 10.10.1.10/32 Null0",
            CmdOutput {
                stdout: "% Network not in table".to_string(),
                stderr: String::new(),
                success: false,
            },
        );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        target
            .apply_full_replacing(&EdgePlan::default(), &lan_nat_advertisement_plan())
            .unwrap();
    }

    // -- zebra-rs ------------------------------------------

    fn zebra_plan() -> EdgePlan {
        EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Kernel,
            system_config: vec![
                "system:".to_string(),
                "  ebpf:".to_string(),
                "    enabled: true".to_string(),
            ],
            routing_yaml: vec![
                "router:".to_string(),
                "  static:".to_string(),
                "    ipv4:".to_string(),
                "      route:".to_string(),
                "      - prefix: 10.20.0.0/16".to_string(),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn zebra_assembles_one_document_and_verifies_readback() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond("show vrf", CmdOutput::ok("fwd 1\n"))
            .respond(
                "show running-config",
                CmdOutput::ok("system:\n  ebpf:\n    enabled: true\nrouter:\n  static:\n"),
            );
        let shared = SharedRunner(Arc::new(Mutex::new(runner)));
        let mut target = make_target(
            dir.path(),
            Box::new(shared.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        target.apply_full(&zebra_plan()).unwrap();
        let calls = shared.calls();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(
            calls[0].0.join(" ").split(' ').take(3).collect::<Vec<_>>(),
            ["vtyctl", "apply", "--filename"]
        );
        let assembled = fs::read_to_string(dir.path().join("zebra-config.yaml")).unwrap();
        assert_eq!(
            assembled,
            "system:\n  ebpf:\n    enabled: true\nrouter:\n  static:\n    ipv4:\n      route:\n      - prefix: 10.20.0.0/16\n"
        );
    }

    #[test]
    fn zebra_readback_mismatch_fails() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond("show vrf", CmdOutput::ok("fwd 1\n"))
            .respond(
                "show running-config",
                CmdOutput::ok("system:\n  ebpf:\n    enabled: true\n"),
            );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let err = target.apply_full(&zebra_plan()).unwrap_err();
        assert!(err.contains("readback"), "{err}");
        assert!(err.contains("router:"), "{err}");
    }

    #[test]
    fn zebra_nested_vrf_reference_alone_never_asserts_show_vrf() {
        // F71: a document carrying only nested
        // references declares nothing; the `show vrf`
        // assertion must not fire against it (it failed
        // the retract that correctly withdrew `fwd`).
        // The scripted `show vrf` answer has no `fwd`,
        // so a firing assertion would fail the apply.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond("show vrf", CmdOutput::ok("default 0\n"))
            .respond(
                "show running-config",
                CmdOutput::ok("router:\n  static:\n    vrf:\n    - name: fwd\n"),
            );
        let shared = SharedRunner(Arc::new(Mutex::new(runner)));
        let mut target = make_target(
            dir.path(),
            Box::new(shared.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Kernel,
            routing_yaml: vec![
                "router:".to_string(),
                "  static:".to_string(),
                "    vrf:".to_string(),
                "    - name: fwd".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        assert_eq!(shared.calls_matching("show vrf"), 0);
    }

    #[test]
    fn zebra_declared_vrf_missing_from_show_vrf_fails_by_name() {
        // F71/F66: the declaration pair still asserts,
        // and a `fwd` that never came up fails naming
        // it.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond("show vrf", CmdOutput::ok("default 0\n"))
            .respond(
                "show running-config",
                CmdOutput::ok("vrf:\n- name: fwd\nrouter:\n"),
            );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Kernel,
            system_config: vec!["vrf:".to_string(), "- name: fwd".to_string()],
            routing_yaml: vec!["router:".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("forwarding VRF fwd did not come up"), "{err}");
    }

    // -- host_config ---------------------------------------

    #[test]
    fn host_config_writes_the_sink_and_reloads_an_installed_unit() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            host_config: vec![
                "subnet 192.168.1.0 netmask 255.255.255.0 {".to_string(),
                "}".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let written = fs::read_to_string(dir.path().join("dhcpd.conf")).unwrap();
        assert_eq!(written, "subnet 192.168.1.0 netmask 255.255.255.0 {\n}\n");
        // systemctl cat succeeded in the fake, so a reload
        // must have followed the write.
        assert_eq!(runner.calls_matching("systemctl reload isc-dhcp-server"), 1);
    }

    #[test]
    fn host_config_empty_section_truncates_and_failure_restores() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("dhcpd.conf"), "old dhcp config\n").unwrap();
        // Empty plan: convergent write leaves a comment-only
        // file (retracted DHCP configuration disappears).
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        target.apply_full(&EdgePlan::default()).unwrap();
        let written = fs::read_to_string(dir.path().join("dhcpd.conf")).unwrap();
        assert!(written.starts_with("# reflexion-agent"), "{written}");

        // A failing reload restores the previous content.
        fs::write(dir.path().join("dhcpd.conf"), "old dhcp config\n").unwrap();
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::failing("reload")),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            host_config: vec!["subnet 10.0.0.0 netmask 255.0.0.0 {".to_string()],
            ..Default::default()
        };
        assert!(target.apply_full(&plan).is_err());
        let restored = fs::read_to_string(dir.path().join("dhcpd.conf")).unwrap();
        assert_eq!(restored, "old dhcp config\n");
    }

    // -- host_commands -------------------------------------

    #[test]
    fn split_argv_resolves_the_translators_quoting() {
        assert_eq!(
            split_argv("nft add rule ip reflexion forward iifname \"vpp1\" accept").unwrap(),
            [
                "nft",
                "add",
                "rule",
                "ip",
                "reflexion",
                "forward",
                "iifname",
                "vpp1",
                "accept"
            ]
        );
        let argv = split_argv("ip xfrm state add src 10.0.0.1 dst 10.0.0.2 proto esp spi 7 mode tunnel enc 'cbc(aes)' 0xaa").unwrap();
        assert!(argv.contains(&"cbc(aes)".to_string()));
        assert!(split_argv("ip link set dev 'x up").is_err());
    }

    #[test]
    fn host_commands_tolerate_file_exists_but_not_other_failures() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "ip link add",
            CmdOutput::failed("RTNETLINK answers: File exists"),
        );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "ip link add fwvx1 type vxlan id 1 local 10.0.0.1 remote 10.0.0.2 dstport 4789"
                    .to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();

        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::failing("ip link add")),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("ip link add fwvx1"), "{err}");
    }

    #[test]
    fn invert_host_command_covers_the_translators_forms() {
        let inv = |line: &str| invert_host_command(line).unwrap();
        let v = |parts: &[&str]| -> Option<Vec<String>> {
            Some(parts.iter().map(|part| part.to_string()).collect())
        };
        assert_eq!(
            inv("ip address add 10.0.0.1/24 dev fwvx1"),
            v(&["ip", "address", "del", "10.0.0.1/24", "dev", "fwvx1"])
        );
        assert_eq!(
            inv("ip link add fwvx1 type vxlan id 1 local 10.0.0.1 remote 10.0.0.2 dstport 4789"),
            v(&["ip", "link", "del", "fwvx1"])
        );
        assert_eq!(
            inv("ip link set dev fwvx1 up"),
            v(&["ip", "link", "set", "dev", "fwvx1", "down"])
        );
        assert_eq!(
            inv("ip xfrm state add src 10.0.0.1 dst 10.0.0.2 proto esp spi 2010 mode tunnel enc 'cbc(aes)' 0xaa"),
            v(&[
                "ip", "xfrm", "state", "delete", "src", "10.0.0.1", "dst", "10.0.0.2", "proto",
                "esp", "spi", "2010"
            ])
        );
        assert_eq!(
            inv("ip xfrm policy add src 10.0.0.1 dst 10.0.0.2 proto gre dir out tmpl src 10.0.0.1 dst 10.0.0.2 proto esp mode tunnel"),
            v(&[
                "ip", "xfrm", "policy", "delete", "src", "10.0.0.1", "dst", "10.0.0.2", "proto",
                "gre", "dir", "out"
            ])
        );
        // Local interfaces (AG-05): the tuntap create and
        // its delete invert into each other.
        assert_eq!(
            inv("ip tuntap add name vpp-vpn1 mode tun"),
            v(&["ip", "tuntap", "del", "dev", "vpp-vpn1", "mode", "tun"])
        );
        assert_eq!(
            inv("ip tuntap del dev vpp-vpn1 mode tap"),
            v(&["ip", "tuntap", "add", "name", "vpp-vpn1", "mode", "tap"])
        );
        // The forwarding sysctl's mechanical flip (the
        // executor restores the recorded prior instead).
        assert_eq!(
            inv("sysctl -w net.ipv4.ip_forward=1"),
            v(&["sysctl", "-w", "net.ipv4.ip_forward=0"])
        );
        // nft lines are the atomic-rebuild case.
        assert_eq!(inv("nft add table ip reflexion"), None);
        // tc lines are the teardown-and-rebuild case
        // (ED-07), likewise without a line inverse.
        assert_eq!(
            inv("tc qdisc add dev eth1 root handle 1: htb default 14"),
            None
        );
        // No mechanical inverse: the created thing's spec
        // is not in the line.
        assert!(invert_host_command("ip link del fwvx1").is_err());
        assert!(invert_host_command(
            "ip xfrm state delete src 10.0.0.1 dst 10.0.0.2 proto esp spi 1"
        )
        .is_err());
    }

    #[test]
    fn delta_nft_retraction_atomically_rebuilds_from_the_resulting_plan() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion forward accept".to_string(),
                "ip address add 10.0.0.1/24 dev eth0".to_string(),
            ],
            ..Default::default()
        };
        let apply = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add rule ip reflexion forward accept".to_string(),
                "ip address add 10.0.0.1/24 dev eth0".to_string(),
            ],
            ..Default::default()
        };
        let retract = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add rule ip reflexion forward drop".to_string(),
                "ip address add 10.0.0.9/24 dev eth0".to_string(),
            ],
            ..Default::default()
        };
        target.apply_delta(&apply, &retract, &resulting).unwrap();
        let calls = runner.calls();
        let joined: Vec<String> = calls.iter().map(|(argv, _)| argv.join(" ")).collect();
        // The rebuild is one atomic `nft -f -`
        // transaction (tranche 38 leak window): no
        // separate flush/delete/add invocations, and the
        // script carries the delete and the resulting
        // plan's lines exactly once.
        let nft_calls: Vec<&(Vec<String>, Option<String>)> = calls
            .iter()
            .filter(|(argv, _)| argv.first().map(String::as_str) == Some("nft"))
            .collect();
        assert_eq!(nft_calls.len(), 1, "{joined:?}");
        assert_eq!(nft_calls[0].0.join(" "), "nft -f -");
        let script = nft_calls[0].1.as_deref().unwrap_or_default();
        assert!(script.contains("delete table ip reflexion\n"), "{script}");
        assert_eq!(
            script
                .matches("add rule ip reflexion forward accept")
                .count(),
            1,
            "{script}"
        );
        // The non-nft retraction was inverted, the apply
        // line ran.
        assert!(
            joined
                .iter()
                .any(|c| c == "ip address del 10.0.0.9/24 dev eth0"),
            "{joined:?}"
        );
        assert!(
            joined
                .iter()
                .any(|c| c == "ip address add 10.0.0.1/24 dev eth0"),
            "{joined:?}"
        );
    }

    #[test]
    fn delta_tc_change_tears_down_and_rebuilds_from_the_resulting_plan() {
        // ED-07: tc lines are rebuild-managed. A delta
        // that changes a class rate must tear the tree
        // down and rebuild it from the resulting plan —
        // a line-by-line apply would run `tc class add`
        // against the existing class, a tolerated
        // "File exists" that changes nothing.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let tree = |rate: u64| -> Vec<String> {
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
                format!(
                    "tc class add dev eth1 parent 1:1 classid 1:14 htb rate {rate}kbit ceil 100000kbit prio 4"
                ),
                "tc qdisc add dev eth1 handle ffff: ingress".to_string(),
            ]
        };
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: tree(30000),
            ..Default::default()
        };
        let apply = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![tree(30000)[1].clone()],
            ..Default::default()
        };
        let retract = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![tree(20000)[1].clone()],
            ..Default::default()
        };
        target.apply_delta(&apply, &retract, &resulting).unwrap();
        let calls = runner.calls();
        let joined: Vec<String> = calls.iter().map(|(argv, _)| argv.join(" ")).collect();
        // Teardown of the roots precedes the rebuild,
        // and every resulting tc line ran exactly once
        // (the apply set's class line was not run a
        // second time).
        let pos = |needle: &str| {
            joined
                .iter()
                .position(|call| call == needle)
                .unwrap_or_else(|| panic!("{needle} missing in {joined:?}"))
        };
        assert!(
            pos("tc qdisc del dev eth1 root")
                < pos("tc qdisc add dev eth1 root handle 1: htb default 14"),
            "{joined:?}"
        );
        assert!(
            pos("tc qdisc del dev eth1 ingress")
                < pos("tc qdisc add dev eth1 handle ffff: ingress"),
            "{joined:?}"
        );
        // F69: the clsact delete is attempted after
        // the ingress delete (so a QoS tree's ingress
        // delete succeeds first) and before the
        // rebuild.
        assert!(
            pos("tc qdisc del dev eth1 ingress") < pos("tc qdisc del dev eth1 clsact")
                && pos("tc qdisc del dev eth1 clsact")
                    < pos("tc qdisc add dev eth1 handle ffff: ingress"),
            "{joined:?}"
        );
        assert_eq!(
            joined
                .iter()
                .filter(|call| call.contains("tc class add"))
                .count(),
            1,
            "{joined:?}"
        );
        assert!(
            joined.iter().any(|call| call.contains("rate 30000kbit")),
            "{joined:?}"
        );
        assert!(
            !joined.iter().any(|call| call.contains("rate 20000kbit")),
            "{joined:?}"
        );
    }

    #[test]
    fn delta_tc_removal_tears_down_without_rebuilding() {
        // The policy left the plan: the delta retracts
        // tc lines and applies none, so the roots are
        // torn down and nothing is rebuilt.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            ..Default::default()
        };
        let retract = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
                "tc qdisc add dev eth1 handle ffff: ingress".to_string(),
            ],
            ..Default::default()
        };
        target
            .apply_delta(&EdgePlan::default(), &retract, &resulting)
            .unwrap();
        let calls = runner.calls();
        let joined: Vec<String> = calls.iter().map(|(argv, _)| argv.join(" ")).collect();
        assert_eq!(
            joined,
            vec![
                "tc qdisc del dev eth1 root".to_string(),
                "tc qdisc del dev eth1 ingress".to_string(),
                // F69: clsact is always attempted too;
                // absent here, its cannot-find answer
                // is the idempotent success.
                "tc qdisc del dev eth1 clsact".to_string(),
            ]
        );
    }

    #[test]
    fn full_apply_tears_tc_down_before_building() {
        // A full (re-)apply builds the trees from a
        // clean slate, so changed rates take effect
        // instead of being tolerated as "File exists".
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "ip address add 203.0.113.2/30 dev eth1".to_string(),
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let calls = runner.calls();
        let joined: Vec<String> = calls.iter().map(|(argv, _)| argv.join(" ")).collect();
        let pos = |needle: &str| {
            joined
                .iter()
                .position(|call| call == needle)
                .unwrap_or_else(|| panic!("{needle} missing in {joined:?}"))
        };
        assert!(
            pos("tc qdisc del dev eth1 root")
                < pos("tc qdisc add dev eth1 root handle 1: htb default 14"),
            "{joined:?}"
        );
        // The teardown names only interfaces the plan
        // carries tc lines for: the addressing line's
        // interface is the same one here, so no second
        // teardown appears.
        // Root, ingress and clsact (F69).
        assert_eq!(
            joined
                .iter()
                .filter(|call| call.starts_with("tc qdisc del"))
                .count(),
            3,
            "{joined:?}"
        );
    }

    #[test]
    fn first_qos_apply_tolerates_default_noqueue_root() {
        // F31 (Phase 6 tranche 8, live): the first
        // kernel QoS apply on an interface carrying
        // only the default noqueue qdisc failed 502 —
        // teardown's root delete answered `Cannot
        // delete qdisc with handle of zero` and the
        // classifier did not know the shape. Deleting
        // the absent tree is success; the rebuild
        // then installs the HTB tree.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond(
                "tc qdisc del dev eth1 root",
                CmdOutput::failed("Error: Cannot delete qdisc with handle of zero."),
            )
            .respond(
                "tc qdisc del dev eth1 ingress",
                CmdOutput::failed("Error: Cannot find specified qdisc on specified device."),
            )
            // F69: the clsact delete teardown now
            // also attempts answers the same absent
            // shape on a QoS-only interface.
            .respond(
                "tc qdisc del dev eth1 clsact",
                CmdOutput::failed("Error: Cannot find specified qdisc on specified device."),
            );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
                "tc qdisc add dev eth1 handle ffff: ingress".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        // A second apply (teardown now deleting a real
        // tree, answered success) also converges.
        target.apply_full(&plan).unwrap();
    }

    /// The legacy pre-tcx cradle punt shape (patch
    /// 199's clsact flower filters) on a physical port
    /// and a bridge SVI. edge.rs no longer renders it
    /// (the typed cradle_punt section replaced it,
    /// F68/F74); these tests keep the shape as the
    /// migration teardown contract: an edge upgrading
    /// from a flower plan must still tear the clsact
    /// tree down cleanly (F69/F70), restore included.
    fn clsact_plan() -> EdgePlan {
        EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "tc qdisc add dev eth1 clsact".to_string(),
                "tc filter add dev eth1 ingress protocol ipv6 pref 1 flower dst_ip ff00::/8 action pass"
                    .to_string(),
                "tc qdisc add dev br1 clsact".to_string(),
                "tc filter add dev br1 ingress protocol ipv6 pref 1 flower dst_ip ff00::/8 action pass"
                    .to_string(),
            ],
            ..Default::default()
        }
    }

    /// A runner answering teardown the way tranche 28's
    /// VM did with clsact installed (F69): the root
    /// delete meets the default noqueue qdisc, the
    /// ingress delete is refused by name, and the
    /// clsact delete succeeds (the fake's default).
    fn clsact_installed_runner() -> SharedRunner {
        SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "tc qdisc del dev eth1 root",
                    CmdOutput::failed("Error: Cannot delete qdisc with handle of zero."),
                )
                .respond(
                    "tc qdisc del dev br1 root",
                    CmdOutput::failed("Error: Cannot delete qdisc with handle of zero."),
                )
                .respond(
                    "tc qdisc del dev eth1 ingress",
                    CmdOutput::failed("Error: Invalid qdisc name: must match existing qdisc."),
                )
                .respond(
                    "tc qdisc del dev br1 ingress",
                    CmdOutput::failed("Error: Invalid qdisc name: must match existing qdisc."),
                ),
        )))
    }

    #[test]
    fn clsact_reapply_and_retract_converge() {
        // F69 (Phase 6 tranche 28, live): teardown
        // deleted only root+ingress, so with the F68
        // clsact qdisc installed the ingress delete
        // was refused by name and every apply after
        // the first failed 502, restore included, the
        // version never advancing and retraction
        // never landing. Teardown now attempts clsact
        // too: re-apply converges, and retracting the
        // punt shape tears both interfaces down with
        // no rebuild.
        let dir = tempfile::tempdir().unwrap();
        let runner = clsact_installed_runner();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = clsact_plan();
        target.apply_full(&plan).unwrap();
        target.apply_full(&plan).unwrap();
        // Order per interface: root, ingress (refused
        // by name, tolerated), clsact, then the
        // rebuild's clsact add.
        let joined: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        let pos = |needle: &str| {
            joined
                .iter()
                .position(|call| call == needle)
                .unwrap_or_else(|| panic!("{needle} missing in {joined:?}"))
        };
        assert!(
            pos("tc qdisc del dev eth1 root") < pos("tc qdisc del dev eth1 ingress")
                && pos("tc qdisc del dev eth1 ingress") < pos("tc qdisc del dev eth1 clsact")
                && pos("tc qdisc del dev eth1 clsact") < pos("tc qdisc add dev eth1 clsact"),
            "{joined:?}"
        );
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 clsact"), 2);
        assert_eq!(runner.calls_matching("tc qdisc del dev br1 clsact"), 2);
        // Retraction: the empty plan over the clsact
        // plan tears down and rebuilds nothing.
        target
            .apply_full_replacing(&EdgePlan::default(), &plan)
            .unwrap();
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 clsact"), 3);
        assert_eq!(runner.calls_matching("tc qdisc del dev br1 clsact"), 3);
        assert_eq!(runner.calls_matching("tc qdisc add dev eth1 clsact"), 2);
        assert_eq!(runner.calls_matching("tc qdisc add dev br1 clsact"), 2);
    }

    #[test]
    fn clsact_partial_rebuild_failure_restores_the_previous_tree() {
        // The restore path re-runs the same teardown
        // (tranche 28's restore failed on the same
        // ingress delete): a rebuild that fails
        // part-way must restore the previous clsact
        // tree, not wedge on the kind mismatch a
        // second time.
        let dir = tempfile::tempdir().unwrap();
        let runner = clsact_installed_runner();
        runner.fail_on("dst_ip 10.0.0.255/32");
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let mut changed = clsact_plan();
        changed.host_commands.push(
            "tc filter add dev eth1 ingress protocol ip pref 4 flower dst_ip 10.0.0.255/32 action pass"
                .to_string(),
        );
        let err = target
            .apply_full_replacing(&changed, &clsact_plan())
            .unwrap_err();
        assert!(err.contains("previous tc tree restored"), "{err}");
        // Teardown + rebuild attempt, then teardown +
        // previous-tree restore.
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 clsact"), 2);
        assert_eq!(runner.calls_matching("tc qdisc add dev eth1 clsact"), 2);
        assert_eq!(runner.calls_matching("tc qdisc add dev br1 clsact"), 2);
    }

    #[test]
    fn clsact_delete_real_failure_is_not_masked_by_the_mismatch() {
        // The tolerated mismatch must not swallow a
        // real failure of the occupying kind's own
        // delete: clsact refusing deletion fails the
        // apply, and the restore teardown failing the
        // same way is reported, not hidden.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "tc qdisc del dev eth1 ingress",
                    CmdOutput::failed("Error: Invalid qdisc name: must match existing qdisc."),
                )
                .respond(
                    "tc qdisc del dev eth1 clsact",
                    CmdOutput::failed("RTNETLINK answers: Operation not permitted"),
                ),
        )));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let err = target.apply_full(&clsact_plan()).unwrap_err();
        assert!(err.contains("tc teardown on eth1 failed"), "{err}");
        assert!(
            err.contains("restoring the previous tc tree also failed"),
            "{err}"
        );
        assert!(err.contains("Operation not permitted"), "{err}");
        // Both the rebuild teardown and the restore
        // teardown attempted the clsact delete.
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 clsact"), 2);
    }

    /// Shared fake punt ops, so a test can read the
    /// recorded calls after the target owns the box.
    #[derive(Clone, Default)]
    struct SharedPunt(Arc<Mutex<crate::cradlepunt::FakePuntOps>>);

    impl SharedPunt {
        fn calls(&self) -> Vec<String> {
            self.0.lock().expect("punt lock").calls.clone()
        }
    }

    impl crate::cradlepunt::PuntOps for SharedPunt {
        fn preflight(&mut self, desired: &crate::cradlepunt::CradlePunt) -> Result<(), String> {
            self.0.lock().expect("punt lock").preflight(desired)
        }
        fn attach(&mut self, interface: &str) -> Result<(), String> {
            self.0.lock().expect("punt lock").attach(interface)
        }
        fn detach(&mut self, interface: &str) -> Result<(), String> {
            self.0.lock().expect("punt lock").detach(interface)
        }
        fn set_local_addresses(&mut self, addresses: &[std::net::IpAddr]) -> Result<(), String> {
            self.0
                .lock()
                .expect("punt lock")
                .set_local_addresses(addresses)
        }
        fn set_local_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String> {
            self.0.lock().expect("punt lock").set_local_macs(macs)
        }
        fn set_routed_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String> {
            self.0.lock().expect("punt lock").set_routed_macs(macs)
        }
        fn query_tcx(
            &mut self,
            interface: &str,
        ) -> Result<Vec<crate::cradlepunt::TcxProgram>, String> {
            self.0.lock().expect("punt lock").query_tcx(interface)
        }
        fn attached(&self) -> Vec<String> {
            self.0.lock().expect("punt lock").attached()
        }
        fn own_program_id(&self) -> Option<u32> {
            self.0.lock().expect("punt lock").own_program_id()
        }
    }

    #[test]
    fn cradle_punt_converges_around_the_zebra_document() {
        // F68/F74 wiring: preflight before anything
        // moves, attach+map (runtime addresses folded
        // in, management interface excluded) before
        // the zebra-rs document, order verify after
        // it; retraction detaches; a punt plan without
        // the component composed fails by name; and
        // runtime re-convergence re-attaches ahead of
        // the document-diff early return.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "ip -json addr",
                    CmdOutput::ok(
                        "[{\"ifname\":\"br1\",\"address\":\"02:00:00:00:50:01\",\"addr_info\":[]},{\"ifname\":\"eth1\",\"address\":\"02:00:00:00:99:99\",\"addr_info\":[{\"family\":\"inet\",\"local\":\"192.168.50.1\",\"prefixlen\":24},{\"family\":\"inet6\",\"local\":\"fe80::1\",\"prefixlen\":64}]},{\"ifname\":\"enp0s17\",\"addr_info\":[{\"family\":\"inet\",\"local\":\"10.99.0.5\",\"prefixlen\":24}]}]",
                    ),
                )
                .respond(
                    "show running-config",
                    CmdOutput::ok("system:\ninterface:\n"),
                ),
        )));
        let punt = SharedPunt::default();
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            None,
        )
        .unwrap();
        target.set_cradle_punt(Box::new(punt.clone()));
        let plan = EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Cradle,
            system_config: vec!["system:".to_string(), "interface:".to_string()],
            cradle_punt: crate::cradlepunt::CradlePunt {
                interfaces: vec!["br1".to_string(), "eth1".to_string()],
                local_addresses: vec!["192.168.50.1".parse().unwrap()],
                svi_interfaces: vec!["br1".to_string()],
                local_macs: vec![],
                routed_interfaces: vec!["eth1".to_string()],
                routed_macs: vec![],
            },
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        assert_eq!(
            punt.calls(),
            [
                "preflight br1,eth1",
                // fe80::1 folded from runtime; the
                // management address stays out.
                "map 192.168.50.1,fe80::1",
                // SVI MAC in the local map; the routed
                // eth1 MAC in the routed map, so its
                // IPv4 punts to the kernel stack (F76)
                // while IPv6 transit keeps cradle.
                "macmap 02:00:00:00:50:01",
                "routedmacmap 02:00:00:00:99:99",
                "attach br1",
                "attach eth1",
                "query br1",
                "query eth1",
            ]
        );
        // Runtime re-convergence (agent restart: links
        // gone with the old process) re-attaches even
        // though the document is unchanged.
        let punt2 = SharedPunt::default();
        target.set_cradle_punt(Box::new(punt2.clone()));
        target.converge_runtime(&plan).unwrap();
        assert!(
            punt2.calls().contains(&"attach eth1".to_string()),
            "{:?}",
            punt2.calls()
        );
        // Retraction detaches everything.
        target
            .apply_full_replacing(&EdgePlan::default(), &plan)
            .unwrap();
        assert!(
            punt2.calls().contains(&"detach br1".to_string())
                && punt2.calls().contains(&"detach eth1".to_string()),
            "{:?}",
            punt2.calls()
        );
        // No component composed: named refusal, never
        // a silent cradle apply without the punt.
        let dir2 = tempfile::tempdir().unwrap();
        let mut bare = RealTarget::new(
            Box::new(SharedRunner::default()),
            Box::new(FakeVppApiOps::default()),
            dir2.path(),
            cfg_for(dir2.path()),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            None,
        )
        .unwrap();
        let err = bare.apply_full(&plan).unwrap_err();
        assert!(err.contains("no punt component"), "{err}");
    }

    /// A runner answering teardown the way tranche
    /// 29's VM did after a retract (F70): root meets
    /// noqueue, both hook deletes answer the exact
    /// Invalid handle absent shape, and the readback
    /// shows only noqueue (or, when `occupied`, a
    /// still-installed clsact).
    fn post_retract_runner(occupied: bool) -> SharedRunner {
        let show = if occupied {
            "qdisc noqueue 0: root refcnt 2\nqdisc clsact ffff: parent ffff:fff1\n"
        } else {
            "qdisc noqueue 0: root refcnt 2\n"
        };
        SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "tc qdisc del dev eth1 root",
                    CmdOutput::failed("Error: Cannot delete qdisc with handle of zero."),
                )
                .respond(
                    "tc qdisc del dev eth1 ingress",
                    CmdOutput::failed("Error: Invalid handle."),
                )
                .respond(
                    "tc qdisc del dev eth1 clsact",
                    CmdOutput::failed("Error: Invalid handle."),
                )
                .respond("tc qdisc show dev eth1", CmdOutput::ok(show)),
        )))
    }

    #[test]
    fn post_retract_invalid_handle_reapply_converges() {
        // F70 (Phase 6 tranche 29, live): retract
        // landed, then every re-apply failed 502 on
        // the empty hook's Invalid handle absent
        // shape, restore included; only an apply with
        // no tc lines on either side succeeded,
        // because teardown never ran. The readback
        // gate proves the hook empty and the rebuild
        // proceeds.
        let dir = tempfile::tempdir().unwrap();
        let runner = post_retract_runner(false);
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "tc qdisc add dev eth1 clsact".to_string(),
                "tc filter add dev eth1 ingress protocol ipv6 pref 1 flower dst_ip ff00::/8 action pass"
                    .to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        target.apply_full(&plan).unwrap();
        assert!(runner.calls_matching("tc qdisc show dev eth1") >= 1);
        assert_eq!(runner.calls_matching("tc qdisc add dev eth1 clsact"), 2);
    }

    #[test]
    fn invalid_handle_with_occupant_still_fails() {
        // The gate must not mask a still-installed
        // clsact tree: Invalid handle plus a readback
        // naming the occupant fails, with the argv.
        let dir = tempfile::tempdir().unwrap();
        let runner = post_retract_runner(true);
        let mut target = make_target(
            dir.path(),
            Box::new(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec!["tc qdisc add dev eth1 clsact".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("tc qdisc del dev eth1 clsact"), "{err}");
        assert!(err.contains("Invalid handle"), "{err}");
    }

    #[test]
    fn root_invalid_handle_is_not_borrowed() {
        // Root Invalid handle stays a real failure
        // even when the hook readback is empty: the
        // F70 shape belongs to ingress/clsact only.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "tc qdisc del dev eth1 root",
            CmdOutput::failed("Error: Invalid handle."),
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec!["tc qdisc add dev eth1 clsact".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("tc qdisc del dev eth1 root"), "{err}");
        assert!(!host_command_idempotent(
            &["tc", "qdisc", "del", "dev", "eth1", "root"],
            "Error: Invalid handle."
        ));
        assert!(!host_command_idempotent(
            &["tc", "qdisc", "add", "dev", "eth1", "clsact"],
            "Error: Invalid handle."
        ));
        assert!(!host_command_idempotent(
            &["tc", "qdisc", "del", "dev", "eth1", "ingress"],
            "Error: Invalid handle."
        ));
    }

    #[test]
    fn delta_uninvertible_retraction_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            ..Default::default()
        };
        let retract = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec!["ip link del fwvx1".to_string()],
            ..Default::default()
        };
        let err = target
            .apply_delta(&EdgePlan::default(), &retract, &resulting)
            .unwrap_err();
        assert!(err.contains("no mechanical inverse"), "{err}");
    }

    // -- vpp_api -------------------------------------------

    #[test]
    fn vpp_api_dispatches_the_golden_line_families() {
        let dir = tempfile::tempdir().unwrap();
        // Keep the ops in a shared cell by using a target
        // built around a recording fake we inspect via a
        // second target run below; here the fake is moved
        // in, so assert through a wrapper instead.
        struct SharedOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for SharedOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn nat44_interface_feature(&mut self, f: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(f)
            }
            fn nat44_static_mapping(&mut self, m: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(m)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                self.0.lock().unwrap().ikev2(op)
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(SharedOps(ops.clone())),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec![
                "acl fw-r1 deny src 192.168.1.0/24 sport any dst 203.0.113.0/24 proto 6 dport 80-80".to_string(),
                "acl fw-r1 permit src any sport any dst any proto any dport any".to_string(),
                "acl-apply GigabitEthernet0/9/0 input fw-r1".to_string(),
                "nat44 interface feature GigabitEthernet0/8/0 out".to_string(),
                "nat44 static-mapping proto 6 external 203.0.113.2:8080 local 192.168.1.10:80".to_string(),
                "nat44 static-mapping local 192.168.1.10 external 203.0.113.2".to_string(),
                "ikev2 profile add tunnel_3".to_string(),
                "ikev2 profile set tunnel_3 auth shared-key shared-secret".to_string(),
                "ikev2 initiate tunnel_3".to_string(),
                "vrrp vr add interface GigabitEthernet0/8/0 vr-id 51 priority 110 interval 100 virtual-ip 203.0.113.1 preempt true accept false".to_string(),
                // Multilink-owned lines in the same plan:
                // never dispatched here.
                "acl ml-r1 permit src any sport any dst 8.8.8.8/32 proto any dport any".to_string(),
                "multilink link add pci:1 labels gold via 192.0.2.1 if GigabitEthernet0/8/0".to_string(),
                "multilink policy rule r1 priority 10 acl ml-r1 fallback drop order priority attach lan-rx override-default-route false class default groups g".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        // Both fw-r1 rules went in ONE replace.
        assert!(
            calls.contains(&"acl_replace fw-r1 rules=2".to_string()),
            "{calls:?}"
        );
        assert!(calls.contains(&"acl_apply GigabitEthernet0/9/0 fw-r1".to_string()));
        assert!(calls
            .iter()
            .any(|c| c.starts_with("nat44_interface_feature")));
        assert_eq!(
            calls
                .iter()
                .filter(|c| c.starts_with("nat44_static_mapping"))
                .count(),
            2
        );
        assert_eq!(calls.iter().filter(|c| c.starts_with("ikev2")).count(), 3);
        assert!(calls.iter().any(|c| c.starts_with("vrrp_vr")));
        // The tag-prefix boundary: nothing multilink-owned
        // was dispatched.
        assert!(!calls.iter().any(|c| c.contains("ml-r1")), "{calls:?}");
        assert!(!calls.iter().any(|c| c.contains("multilink")), "{calls:?}");
    }

    /// A shared-cell fake for the F39 tests below.
    struct F39Ops(Arc<Mutex<FakeVppApiOps>>);
    impl VppApiOps for F39Ops {
        fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
            self.0.lock().unwrap().acl_replace(tag, rules)
        }
        fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
            self.0.lock().unwrap().acl_apply(interface, tag)
        }
        fn nat44_interface_feature(&mut self, f: &Nat44Feature) -> Result<(), String> {
            self.0.lock().unwrap().nat44_interface_feature(f)
        }
        fn nat44_static_mapping(&mut self, m: &Nat44Mapping) -> Result<(), String> {
            self.0.lock().unwrap().nat44_static_mapping(m)
        }
        fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
            self.0.lock().unwrap().ikev2(op)
        }
        fn ikev2_profile_names(&mut self) -> Result<Vec<String>, String> {
            self.0.lock().unwrap().ikev2_profile_names()
        }
        fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
            self.0.lock().unwrap().vrrp_vr(vr)
        }
        fn lan_nat_converge(
            &mut self,
            rules: &[LanNatRule],
            loopback: Option<&str>,
        ) -> Result<(), String> {
            self.0.lock().unwrap().lan_nat_converge(rules, loopback)
        }
        fn qos_converge(
            &mut self,
            traffic_map: &[(String, String, String)],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            self.0.lock().unwrap().qos_converge(traffic_map, policies)
        }
        fn appid_converge(
            &mut self,
            apps: &[AppIdApp],
            attaches: &[String],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .appid_converge(apps, attaches, policies)
        }
        fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
            self.0.lock().unwrap().sw_interface_dump()
        }
    }

    #[test]
    fn ikev2_partial_create_is_cleaned_up_on_apply_failure() {
        // F39: the profile add succeeds, a later
        // setting fails at runtime; the apply must
        // delete the profile it created, or it outlives
        // its tunnel (no later retract set names it).
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(
            FakeVppApiOps::default().failing("ike-crypto-alg"),
        ));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(F39Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec![
                "ikev2 profile add tunnel_1".to_string(),
                "ikev2 profile set tunnel_1 auth shared-key topsecret-psk".to_string(),
                "ikev2 profile set tunnel_1 ike-crypto-alg aes-cbc 256 ike-integ-alg hmac-sha2-256-128 ike-dh modp-2048".to_string(),
            ],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(calls.iter().any(|c| c.contains("AddProfile")), "{calls:?}");
        assert!(
            calls
                .last()
                .is_some_and(|c| c.contains("DelProfile") && c.contains("tunnel_1")),
            "{calls:?}"
        );
        // Neither the error nor the recorded calls
        // carry the PSK.
        assert!(!err.contains("topsecret-psk"), "{err}");
        assert!(
            calls.iter().all(|c| !c.contains("topsecret-psk")),
            "{calls:?}"
        );
    }

    #[test]
    fn ikev2_bad_proposal_fails_before_the_profile_exists() {
        // F39 preflight: the tranche-11 line shape
        // (non-AEAD, no integrity) is rejected before
        // the add is dispatched.
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(F39Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec![
                "ikev2 profile add tunnel_1".to_string(),
                "ikev2 profile set tunnel_1 auth shared-key topsecret-psk".to_string(),
                "ikev2 profile set tunnel_1 ike-proposal crypto aes-cbc dh modp-2048".to_string(),
            ],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("without an integ-alg"), "{err}");
        assert!(!err.contains("topsecret-psk"), "{err}");
        let calls = ops.lock().unwrap().calls.clone();
        assert!(!calls.iter().any(|c| c.contains("AddProfile")), "{calls:?}");
    }

    #[test]
    fn ikev2_retract_deletes_a_profile_named_only_by_settings() {
        // F39 residue: retraction reaching the profile
        // through setting/initiate lines alone (the
        // tunnel and its add line already absent) still
        // deletes it, once; a profile the resulting
        // plan still names is never deleted.
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(F39Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let retract = vec![
            "ikev2 profile set tunnel_1 auth shared-key topsecret-psk".to_string(),
            "ikev2 initiate tunnel_1".to_string(),
        ];
        target.exec_vpp_api_retract(&retract, &[]).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert_eq!(
            calls.iter().filter(|c| c.contains("DelProfile")).count(),
            1,
            "{calls:?}"
        );
        assert!(
            calls.iter().all(|c| !c.contains("topsecret-psk")),
            "{calls:?}"
        );
        // Resulting plan still names the profile: no
        // delete.
        ops.lock().unwrap().calls.clear();
        target
            .exec_vpp_api_retract(
                &retract,
                &["ikev2 profile set tunnel_1 replay-check on".to_string()],
            )
            .unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(!calls.iter().any(|c| c.contains("DelProfile")), "{calls:?}");
    }

    #[test]
    fn ikev2_profile_convergence_deletes_residue_and_spares_operators() {
        // F42: tranche 12's tunnel deletion applies
        // returned success with profile tunnel_1 and
        // its SAs still in VPP. Whatever step missed the
        // retraction, the next apply converges agent-
        // owned profiles the resulting plan no longer
        // names -- and never an operator's profile, and
        // never a profile the plan still names.
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default().with_ikev2_profiles(&[
            "tunnel_1",
            "tunnel-2",
            "operator_profile",
            "tunnel_3",
        ])));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(F39Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec![
                "ikev2 profile add tunnel_3".to_string(),
                "ikev2 profile set tunnel_3 replay-check on".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let held = ops.lock().unwrap().ikev2_profiles.clone();
        assert_eq!(held, vec!["operator_profile", "tunnel_3"], "{held:?}");
        // A second apply of the same plan is a no-op
        // success (convergence is idempotent), and an
        // empty plan then removes tunnel_3 too.
        target.apply_full(&plan).unwrap();
        target.apply_full(&EdgePlan::default()).unwrap();
        let held = ops.lock().unwrap().ikev2_profiles.clone();
        assert_eq!(held, vec!["operator_profile"], "{held:?}");
    }

    #[test]
    fn ikev2_profile_convergence_fails_when_the_delete_does_not_take() {
        // F42 readback: a delete VPP accepts but does
        // not effect (the fake keeps the profile) fails
        // the apply by name instead of silently
        // persisting as residue.
        struct StickyOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for StickyOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn nat44_interface_feature(&mut self, f: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(f)
            }
            fn nat44_static_mapping(&mut self, m: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(m)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                // Record but never delete: the accepted-
                // but-not-effected shape.
                if matches!(op, Ikev2Op::DelProfile(_)) {
                    return self.0.lock().unwrap().record(format!("ikev2 {op:?}"));
                }
                self.0.lock().unwrap().ikev2(op)
            }
            fn ikev2_profile_names(&mut self) -> Result<Vec<String>, String> {
                self.0.lock().unwrap().ikev2_profile_names()
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(
            FakeVppApiOps::default().with_ikev2_profiles(&["tunnel_1"]),
        ));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(StickyOps(ops)),
            DataPlane::VppDpdk,
        );
        let err = target.apply_full(&EdgePlan::default()).unwrap_err();
        assert!(err.contains("tunnel_1"), "{err}");
        assert!(err.contains("still present"), "{err}");
    }

    #[test]
    fn esp_plan_without_a_synchronous_crypto_engine_is_refused() {
        // F42: only the async sw_scheduler registered
        // (the vpp-crypto-engines package missing) --
        // the apply refuses by name before programming
        // anything, for both ESP shapes (IKEv2 profile
        // and static SA). With a synchronous engine the
        // same plan applies; a plan without ESP never
        // asks.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "show crypto engines",
            CmdOutput {
                stdout: "Name                Prio    Description\n\
                         sw_scheduler        100     SW Scheduler Async Engine\n"
                    .to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(F39Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec!["ikev2 profile add tunnel_1".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("vpp-crypto-engines"), "{err}");
        assert!(err.contains("sw_scheduler"), "{err}");
        assert!(
            ops.lock().unwrap().calls.is_empty(),
            "nothing was programmed: {:?}",
            ops.lock().unwrap().calls
        );
        let plan = EdgePlan {
            vpp_cli: vec!["ipsec sa add 10 spi 1000 esp crypto-alg aes-cbc-256".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("vpp-crypto-engines"), "{err}");
        // No ESP in the plan: no refusal.
        target.apply_full(&EdgePlan::default()).unwrap();
    }

    #[test]
    fn ikev2_errors_never_carry_the_psk() {
        // A malformed line echoing the auth setting,
        // and the op's Debug rendering.
        let dir = tempfile::tempdir().unwrap();
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let plan = EdgePlan {
            vpp_api: vec!["frobnicate auth shared-key topsecret-psk".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(!err.contains("topsecret-psk"), "{err}");
        assert!(err.contains("<redacted>"), "{err}");
        let op = Ikev2Op::SetProfile(
            "tunnel_1".to_string(),
            vec![
                "auth".to_string(),
                "shared-key".to_string(),
                "topsecret-psk".to_string(),
            ],
        );
        assert!(!format!("{op:?}").contains("topsecret-psk"));
    }

    #[test]
    fn vpp_api_malformed_lines_are_errors_never_skips() {
        let dir = tempfile::tempdir().unwrap();
        for line in [
            "acl-apply onlyone",
            "frobnicate the lot",
            "nat44 static-mapping sideways",
        ] {
            let mut target = make_target(
                dir.path(),
                boxed(FakeRunner::new()),
                Box::new(FakeVppApiOps::default()),
                DataPlane::VppDpdk,
            );
            let plan = EdgePlan {
                vpp_api: vec![line.to_string()],
                ..Default::default()
            };
            let err = target.apply_full(&plan).unwrap_err();
            assert!(err.contains("unparseable"), "{line}: {err}");
        }
    }

    #[test]
    fn prod_ops_no_longer_report_ed03_pending() {
        // With no dataplane behind the socket, the
        // ED-03 families now fail at interface
        // resolution / connection — never with the old
        // "pending ED-03" placeholder.
        let mut ops = ProdVppApiOps::new("/nonexistent/api.sock");
        let err = ops
            .nat44_interface_feature(&Nat44Feature {
                interface: "loop0".to_string(),
                direction: "out".to_string(),
            })
            .unwrap_err();
        assert!(!err.contains("pending ED-03"), "{err}");
        let err = ops
            .vrrp_vr(&VrrpVr {
                interface: "loop0".to_string(),
                vr_id: "1".to_string(),
                priority: "100".to_string(),
                interval: "100".to_string(),
                virtual_ip: "192.0.2.1".to_string(),
                preempt: "true".to_string(),
                accept: "false".to_string(),
            })
            .unwrap_err();
        assert!(!err.contains("pending ED-03"), "{err}");
        let err = ops
            .ikev2(&Ikev2Op::AddProfile("tunnel_3".to_string()))
            .unwrap_err();
        assert!(!err.contains("pending ED-03"), "{err}");
    }

    #[test]
    fn qos_lines_converge_through_the_seam() {
        struct SharedOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for SharedOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(feature)
            }
            fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(mapping)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                self.0.lock().unwrap().ikev2(op)
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(SharedOps(ops.clone())),
            DataPlane::VppDpdk,
        );
        // The translator's example QoS set (edge.rs
        // `translates_qos_policy_and_traffic_map`).
        let plan = EdgePlan {
            vpp_api: vec![
                "qos traffic-map default low bestEffortQueue".to_string(),
                "qos traffic-map telephony high realtimeQueue".to_string(),
                "qos policy gold interface GigabitEthernet0/8/0 inbound-policer high 90 medium 70 low 50 rx-kbps 100000"
                    .to_string(),
                "qos policy gold interface GigabitEthernet0/8/0 outbound-queue realtimeQueue limit-percent 30 dscp-rewrite CS0"
                    .to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(
            calls.contains(
                &"qos_converge traffic-map=2 policies=1 ifaces=GigabitEthernet0/8/0".to_string()
            ),
            "{calls:?}"
        );

        // A removed policy converges to empty: an apply
        // with no qos lines still converges, with zero
        // policies (the delete path).
        target.apply_full(&EdgePlan::default()).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(
            calls.contains(&"qos_converge traffic-map=0 policies=0 ifaces=".to_string()),
            "{calls:?}"
        );

        // A malformed qos line is an error, never a
        // silent skip.
        let plan = EdgePlan {
            vpp_api: vec!["qos policy gold interface".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("unparseable"), "{err}");
    }

    #[test]
    fn appid_lines_dispatch_to_the_section_convergence() {
        struct SharedOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for SharedOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(feature)
            }
            fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(mapping)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                self.0.lock().unwrap().ikev2(op)
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(SharedOps(ops.clone())),
            DataPlane::VppDpdk,
        );
        // A QoS policy for the WAN interface plus the
        // appid section attaching classification on it:
        // the convergence receives both, and the policy
        // record carries the classification flag (its
        // shared classification policer is superseded).
        let plan = EdgePlan {
            vpp_api: vec![
                "qos policy gold interface GigabitEthernet0/8/0 inbound-policer high 90 medium 70 low 50 rx-kbps 200000"
                    .to_string(),
                "appid app dns class low-latency importance high dscp 34".to_string(),
                "appid rule dns dst 8.8.8.8/32 proto 6 ports 53-53".to_string(),
                "appid rule dns src 8.8.8.8/32 proto 6 ports 53-53".to_string(),
                "appid attach GigabitEthernet0/8/0".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(
            calls.contains(
                &"appid_converge apps=1 attaches=1 policies=1 classified=GigabitEthernet0/8/0"
                    .to_string()
            ),
            "{calls:?}"
        );
        // An empty plan still converges (the delete
        // path), with no classification flag anywhere.
        target.apply_full(&EdgePlan::default()).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(
            calls.contains(&"appid_converge apps=0 attaches=0 policies=0 classified=".to_string()),
            "{calls:?}"
        );
        // A malformed appid line is an error, never a
        // silent skip.
        let plan = EdgePlan {
            vpp_api: vec!["appid rule dns dst".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("unparseable"), "{err}");
    }

    #[test]
    fn appid_grouping_parses_apps_rules_and_attaches() {
        let mut apps: Vec<AppIdApp> = Vec::new();
        let mut attaches: Vec<String> = Vec::new();
        // A rule before its app line is an error.
        assert!(parse_appid_line(
            "appid rule dns dst 8.8.8.8/32 proto 6 ports 53-53",
            &mut apps,
            &mut attaches
        )
        .is_err());
        parse_appid_line(
            "appid app dns class low-latency importance high dscp 34",
            &mut apps,
            &mut attaches,
        )
        .unwrap();
        parse_appid_line(
            "appid rule dns dst 8.8.8.8/32 proto 6 ports 53-53",
            &mut apps,
            &mut attaches,
        )
        .unwrap();
        parse_appid_line(
            "appid rule dns src 8.8.8.8/32 proto any ports any",
            &mut apps,
            &mut attaches,
        )
        .unwrap();
        parse_appid_line(
            "appid attach GigabitEthernet0/8/0",
            &mut apps,
            &mut attaches,
        )
        .unwrap();
        // Other families are not this parser's business.
        assert!(!parse_appid_line(
            "qos traffic-map default low bestEffortQueue",
            &mut apps,
            &mut attaches
        )
        .unwrap());
        assert_eq!(
            apps,
            vec![AppIdApp {
                id: "dns".to_string(),
                class: "low-latency".to_string(),
                importance: "high".to_string(),
                dscp: 34,
                rules: vec![
                    AppIdRule {
                        dst_form: true,
                        prefix: "8.8.8.8/32".to_string(),
                        proto: Some(6),
                        ports: Some((53, 53)),
                    },
                    AppIdRule {
                        dst_form: false,
                        prefix: "8.8.8.8/32".to_string(),
                        proto: None,
                        ports: None,
                    },
                ],
            }]
        );
        assert_eq!(attaches, vec!["GigabitEthernet0/8/0".to_string()]);
    }

    #[test]
    fn appid_desired_builds_mark_and_police_scopes() {
        let apps = vec![
            AppIdApp {
                id: "dns".to_string(),
                class: "low-latency".to_string(),
                importance: "high".to_string(),
                dscp: 34,
                rules: vec![
                    AppIdRule {
                        dst_form: true,
                        prefix: "8.8.8.8/32".to_string(),
                        proto: Some(6),
                        ports: Some((53, 53)),
                    },
                    AppIdRule {
                        dst_form: false,
                        prefix: "8.8.8.8/32".to_string(),
                        proto: Some(6),
                        ports: Some((53, 53)),
                    },
                ],
            },
            AppIdApp {
                id: "voice".to_string(),
                class: "telephony".to_string(),
                importance: "low".to_string(),
                dscp: 46,
                rules: vec![
                    AppIdRule {
                        dst_form: true,
                        prefix: "10.0.0.0/24".to_string(),
                        proto: None,
                        ports: None,
                    },
                    AppIdRule {
                        dst_form: false,
                        prefix: "10.0.0.0/24".to_string(),
                        proto: None,
                        ports: None,
                    },
                ],
            },
        ];
        let attaches = vec![
            "GigabitEthernet0/8/0".to_string(),
            "GigabitEthernet0/9/0".to_string(),
        ];
        let policies = vec![QosPolicyIface {
            policy: "gold".to_string(),
            interface: "GigabitEthernet0/8/0".to_string(),
            inbound: Some(QosInbound {
                high: 90,
                medium: 70,
                low: 50,
                rx_kbps: 200_000,
            }),
            queue_dscp: Vec::new(),
            classification_attached: true,
        }];
        let desired = appid_desired(&apps, &attaches, &policies).unwrap();
        // Policers: two markers + two thresholds on
        // the policy interface.
        let names: Vec<&str> = desired
            .policers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "reflexion-appid-GigabitEthernet0-8-0-0-0",
                "reflexion-appid-GigabitEthernet0-8-0-5-2",
                "reflexion-appid-mark-0-0",
                "reflexion-appid-mark-5-2",
            ]
        );
        let config = |name: &str| &desired.policers.iter().find(|(n, _)| n == name).unwrap().1;
        // Voice (low) on the WAN: 50% of 200 Mbps,
        // over-rate drops. DNS (high): never drops.
        assert_eq!(
            config("reflexion-appid-GigabitEthernet0-8-0-0-0").cir_kbps,
            100_000
        );
        assert_eq!(
            config("reflexion-appid-GigabitEthernet0-8-0-0-0").exceed,
            vppgen::POLICER_ACTION_DROP
        );
        assert_eq!(
            config("reflexion-appid-GigabitEthernet0-8-0-5-2").exceed,
            vppgen::POLICER_ACTION_TRANSMIT
        );
        // F41: no policer marks; the DSCP lives in the
        // mark rules below.
        assert_eq!(config("reflexion-appid-mark-5-2").conform_dscp, 0);
        assert_eq!(
            config("reflexion-appid-mark-5-2").conform,
            vppgen::POLICER_ACTION_TRANSMIT
        );
        // Mark rules: the same application rules on
        // every attached interface, destination form
        // before source form (the classify chain's
        // order), each with its application's DSCP.
        let mark_rule = |dst_form, prefix: &str, proto, ports, dscp| vppgen::DscpMarkRule {
            dst_form,
            prefix: vppgen::LanNatPrefix::parse(prefix).unwrap(),
            proto,
            ports,
            dscp,
        };
        let expected_rules = vec![
            mark_rule(true, "8.8.8.8/32", Some(6), Some((53, 53)), 34),
            mark_rule(true, "10.0.0.0/24", None, None, 46),
            mark_rule(false, "8.8.8.8/32", Some(6), Some((53, 53)), 34),
            mark_rule(false, "10.0.0.0/24", None, None, 46),
        ];
        assert_eq!(
            desired.mark_rules,
            vec![
                ("GigabitEthernet0/8/0".to_string(), expected_rules.clone()),
                ("GigabitEthernet0/9/0".to_string(), expected_rules),
            ]
        );
        // Attaches: the WAN takes the police scope, the
        // LAN the mark scope.
        assert_eq!(
            desired.attaches,
            vec![
                (
                    "GigabitEthernet0/8/0".to_string(),
                    "police:GigabitEthernet0/8/0".to_string()
                ),
                ("GigabitEthernet0/9/0".to_string(), "mark".to_string()),
            ]
        );
        // Tables: per scope, window and form, grouped
        // by mask. The DNS rule's mask (proto + /32 +
        // port) differs from the voice rule's (address
        // only), so each scope/form has two tables per
        // classify window — and both windows exist
        // (F36 mechanism 2: skip 1 for packets at
        // `b->data`, skip 17 for AF-XDP's 256-byte
        // offset), with identical masks and sessions.
        for scope in ["mark", "police:GigabitEthernet0/8/0"] {
            for dst_form in [true, false] {
                let tables: Vec<&AppIdTable> = desired
                    .tables
                    .iter()
                    .filter(|table| table.scope == scope && table.dst_form == dst_form)
                    .collect();
                assert_eq!(tables.len(), 4, "{scope} dst={dst_form}");
                for skip in vppgen::CLASSIFY_SKIP_VECTORS {
                    assert_eq!(
                        tables
                            .iter()
                            .filter(|table| table.skip_n_vectors == skip)
                            .count(),
                        2,
                        "{scope} dst={dst_form} skip={skip}"
                    );
                }
                let window = |skip: u32| {
                    let mut rows: Vec<_> = tables
                        .iter()
                        .filter(|table| table.skip_n_vectors == skip)
                        .map(|table| (table.mask, table.sessions.clone()))
                        .collect();
                    rows.sort();
                    rows
                };
                assert_eq!(window(1), window(17), "{scope} dst={dst_form}");
            }
        }
        // Chain order within a scope: the whole skip-1
        // window (dst then src) before the skip-17 one.
        let mark_skips: Vec<u32> = desired
            .tables
            .iter()
            .filter(|table| table.scope == "mark")
            .map(|table| table.skip_n_vectors)
            .collect();
        assert_eq!(mark_skips, vec![1, 1, 1, 1, 17, 17, 17, 17]);
        // The mark scope's DNS session points at the
        // marker policer; the police scope's at the
        // threshold policer; the match bytes are the
        // classify layout of the rule.
        let (mask, matched) =
            vppgen::appid_session_matches("8.8.8.8/32", Some(6), Some((53, 53)), true).unwrap()[0];
        let mark_table = desired
            .tables
            .iter()
            .find(|table| table.scope == "mark" && table.dst_form && table.mask == mask)
            .unwrap();
        assert_eq!(
            mark_table.sessions,
            vec![(matched, "reflexion-appid-mark-5-2".to_string())]
        );
        let police_table = desired
            .tables
            .iter()
            .find(|table| {
                table.scope == "police:GigabitEthernet0/8/0" && table.dst_form && table.mask == mask
            })
            .unwrap();
        assert_eq!(
            police_table.sessions,
            vec![(
                matched,
                "reflexion-appid-GigabitEthernet0-8-0-5-2".to_string()
            )]
        );
        // No applications: no desired state at all.
        assert_eq!(
            appid_desired(&[], &attaches, &policies).unwrap(),
            AppIdDesired::default()
        );
    }

    #[test]
    fn prod_appid_converge_tolerates_empty_and_fails_at_the_socket() {
        let mut ops = ProdVppApiOps::new("/nonexistent/api.sock");
        // Nothing desired, nothing recorded: a no-op.
        ops.appid_converge(&[], &[], &[]).unwrap();
        // A desired application fails at interface
        // resolution against the dead socket — never
        // with a placeholder.
        let apps = vec![AppIdApp {
            id: "dns".to_string(),
            class: "low-latency".to_string(),
            importance: "high".to_string(),
            dscp: 34,
            rules: vec![AppIdRule {
                dst_form: true,
                prefix: "8.8.8.8/32".to_string(),
                proto: Some(6),
                ports: Some((53, 53)),
            }],
        }];
        let err = ops
            .appid_converge(&apps, &["GigabitEthernet0/8/0".to_string()], &[])
            .unwrap_err();
        assert!(!err.contains("pending"), "{err}");
    }

    #[test]
    fn qos_grouping_pairs_inbound_and_queue_lines() {
        let mut records: Vec<QosPolicyIface> = Vec::new();
        qos_group(
            &mut records,
            parse_qos_line(
                "qos policy gold interface GigabitEthernet0/8/0 outbound-queue realtimeQueue limit-percent 30 dscp-rewrite EF",
            )
            .unwrap()
            .unwrap(),
        );
        qos_group(
            &mut records,
            parse_qos_line(
                "qos policy gold interface GigabitEthernet0/8/0 inbound-policer high 90 medium 70 low 50 rx-kbps 200000",
            )
            .unwrap()
            .unwrap(),
        );
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.policy, "gold");
        assert_eq!(
            record.inbound,
            Some(QosInbound {
                high: 90,
                medium: 70,
                low: 50,
                rx_kbps: 200_000,
            })
        );
        assert_eq!(
            record.queue_dscp,
            vec![("realtimeQueue".to_string(), "EF".to_string())]
        );
        // The pre-patch-47 line form (no rx-kbps) no
        // longer parses: the converter always emits it.
        assert!(parse_qos_line(
            "qos policy gold interface GigabitEthernet0/8/0 inbound-policer high 90 medium 70 low 50"
        )
        .is_err());
    }

    #[test]
    fn prod_qos_converge_tolerates_empty_and_fails_at_the_socket() {
        let mut ops = ProdVppApiOps::new("/nonexistent/api.sock");
        // Nothing desired, nothing recorded: a no-op.
        ops.qos_converge(&[], &[]).unwrap();
        // A desired policy fails at interface
        // resolution against the dead socket — never
        // with a fork-divergence placeholder.
        let policy = QosPolicyIface {
            policy: "gold".to_string(),
            interface: "GigabitEthernet0/8/0".to_string(),
            inbound: Some(QosInbound {
                high: 90,
                medium: 70,
                low: 50,
                rx_kbps: 100_000,
            }),
            queue_dscp: Vec::new(),
            classification_attached: false,
        };
        let err = ops.qos_converge(&[], &[policy]).unwrap_err();
        assert!(!err.contains("fork-only"), "{err}");
        assert!(!err.contains("pending ED-03"), "{err}");
    }

    #[test]
    fn qos_partial_apply_record_survives_for_withdrawal() {
        // F90: a QoS apply that fails after the
        // interface policer is attached (here the
        // classification policer add fails) must
        // leave a record the withdrawal converge can
        // tear down -- detach before delete, in that
        // order -- instead of an unrecorded attached
        // policer no later apply removes.
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        use std::sync::atomic::{AtomicBool, Ordering};
        let fail_classification = Arc::new(AtomicBool::new(true));
        let fake_fail = fail_classification.clone();
        let mut policer_adds = 0u32;
        let fake = FakeVpp::start(
            &[
                "sw_interface_dump",
                "sw_interface_details",
                "qos_egress_map_update",
                "qos_mark_enable_disable",
                "policer_add_del",
                "policer_input",
                "qos_egress_map_delete",
            ],
            move |name, body| match name {
                "sw_interface_dump" => {
                    let mut row = crate::vppapi::BeWriter::default();
                    row.u32(1);
                    row.bytes(&[0u8; 93]);
                    row.fixed_string("GigabitEthernet0/8/0", 64);
                    FakeAction::Details(vec![row.0])
                }
                "policer_add_del" if body[0] == 1 => {
                    policer_adds += 1;
                    if policer_adds == 2 && fake_fail.swap(false, Ordering::SeqCst) {
                        FakeAction::Retval(-73)
                    } else {
                        FakeAction::Retval(0)
                    }
                }
                _ => FakeAction::Retval(0),
            },
        );
        let policy = QosPolicyIface {
            policy: "gold".to_string(),
            interface: "GigabitEthernet0/8/0".to_string(),
            inbound: Some(QosInbound {
                high: 90,
                medium: 70,
                low: 50,
                rx_kbps: 100_000,
            }),
            queue_dscp: Vec::new(),
            classification_attached: false,
        };
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        assert!(ops.qos_converge(&[], &[policy]).is_err());
        // Withdrawal reaches the partial state.
        ops.qos_converge(&[], &[]).unwrap();
        let names = fake.call_names();
        let detach = names
            .iter()
            .rposition(|name| name == "policer_input")
            .expect("withdrawal detaches the interface policer");
        let delete = names
            .iter()
            .rposition(|name| name == "policer_add_del")
            .expect("withdrawal deletes the policers");
        assert!(detach < delete, "detach before delete: {names:?}");
        assert!(
            names.contains(&"qos_egress_map_delete".to_string()),
            "{names:?}"
        );
    }

    #[test]
    fn qos_reapply_detaches_policer_input_before_reattaching() {
        // F90: policer_input apply twice on one
        // interface corrupts the feature config on
        // the pinned VPP (probe-proven SIGSEGV after
        // detach + delete + packet), so every apply
        // detaches before it attaches and a
        // convergent re-apply never duplicates the
        // binding.
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(
            &[
                "sw_interface_dump",
                "sw_interface_details",
                "qos_egress_map_update",
                "qos_mark_enable_disable",
                "policer_add_del",
                "policer_input",
                "qos_egress_map_delete",
            ],
            move |name, _body| match name {
                "sw_interface_dump" => {
                    let mut row = crate::vppapi::BeWriter::default();
                    row.u32(1);
                    row.bytes(&[0u8; 93]);
                    row.fixed_string("GigabitEthernet0/8/0", 64);
                    FakeAction::Details(vec![row.0])
                }
                _ => FakeAction::Retval(0),
            },
        );
        let policy = QosPolicyIface {
            policy: "gold".to_string(),
            interface: "GigabitEthernet0/8/0".to_string(),
            inbound: Some(QosInbound {
                high: 90,
                medium: 70,
                low: 50,
                rx_kbps: 100_000,
            }),
            queue_dscp: Vec::new(),
            classification_attached: false,
        };
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        ops.qos_converge(&[], std::slice::from_ref(&policy))
            .unwrap();
        ops.qos_converge(&[], &[policy]).unwrap();
        ops.qos_converge(&[], &[]).unwrap();
        // policer_input body: name[64], sw_if_index,
        // apply byte last.
        let applies: Vec<u8> = fake
            .received
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == "policer_input")
            .map(|(_, body)| *body.last().expect("apply byte"))
            .collect();
        assert_eq!(applies, vec![0, 1, 0, 1, 0]);
    }

    #[test]
    fn qos_first_apply_and_partial_withdrawal_tolerate_never_attached() {
        // F90 QoS face (tranche 43): on the pinned
        // VPP, policer_input detach answers -2 when
        // the interface has no policer-input feature
        // config at all (never attached), -73 once a
        // config exists but the policer is not in it,
        // and qos_mark disable answers -54 when the
        // interface was never marked. Patch 239's
        // detach-before-attach therefore wedged the
        // first QoS apply -- and every re-apply and
        // withdrawal after it, since the attach never
        // landed -- at 502. Model that state machine
        // exactly: first apply, identical re-apply
        // and withdrawal all converge, and a
        // withdrawal after an apply that failed
        // before marking/attach (mark disable -54,
        // detach -2, policer deletes -6) converges
        // too instead of wedging.
        use crate::vppapi::test_support::{FakeAction, FakeVpp};
        use std::sync::atomic::{AtomicBool, Ordering};
        // 0 = no feature config, 1 = attached,
        // 2 = config exists, not attached.
        let state = Arc::new(Mutex::new(0u8));
        let marked = Arc::new(AtomicBool::new(false));
        let fail_map = Arc::new(AtomicBool::new(false));
        let (fake_state, fake_marked, fake_fail) =
            (state.clone(), marked.clone(), fail_map.clone());
        let fake = FakeVpp::start(
            &[
                "sw_interface_dump",
                "sw_interface_details",
                "qos_egress_map_update",
                "qos_mark_enable_disable",
                "policer_add_del",
                "policer_input",
                "qos_egress_map_delete",
            ],
            move |name, body| match name {
                "sw_interface_dump" => {
                    let mut row = crate::vppapi::BeWriter::default();
                    row.u32(1);
                    row.bytes(&[0u8; 93]);
                    row.fixed_string("GigabitEthernet0/8/0", 64);
                    FakeAction::Details(vec![row.0])
                }
                "qos_egress_map_update" => {
                    if fake_fail.swap(false, Ordering::SeqCst) {
                        FakeAction::Retval(-73)
                    } else {
                        FakeAction::Retval(0)
                    }
                }
                "qos_mark_enable_disable" => {
                    if body[0] == 1 {
                        fake_marked.store(true, Ordering::SeqCst);
                        FakeAction::Retval(0)
                    } else if fake_marked.swap(false, Ordering::SeqCst) {
                        FakeAction::Retval(0)
                    } else {
                        // Never marked (-54) or
                        // re-disable; the pinned VPP
                        // answers -54 then -81, both
                        // classified success.
                        FakeAction::Retval(-54)
                    }
                }
                "policer_input" => {
                    let mut state = fake_state.lock().unwrap();
                    if *body.last().expect("apply byte") == 1 {
                        *state = 1;
                        FakeAction::Retval(0)
                    } else {
                        match *state {
                            0 => FakeAction::Retval(-2),
                            1 => {
                                *state = 2;
                                FakeAction::Retval(0)
                            }
                            _ => FakeAction::Retval(-73),
                        }
                    }
                }
                _ => FakeAction::Retval(0),
            },
        );
        let policy = QosPolicyIface {
            policy: "gold".to_string(),
            interface: "GigabitEthernet0/8/0".to_string(),
            inbound: Some(QosInbound {
                high: 90,
                medium: 70,
                low: 50,
                rx_kbps: 100_000,
            }),
            queue_dscp: Vec::new(),
            classification_attached: false,
        };
        let mut ops = ProdVppApiOps::new(fake.path.clone());
        // First apply: detach-before-attach meets
        // the never-attached -2 and still attaches.
        ops.qos_converge(&[], std::slice::from_ref(&policy))
            .unwrap();
        assert_eq!(*state.lock().unwrap(), 1, "attach landed");
        // Identical re-apply and withdrawal converge.
        ops.qos_converge(&[], std::slice::from_ref(&policy))
            .unwrap();
        ops.qos_converge(&[], &[]).unwrap();
        assert_eq!(*state.lock().unwrap(), 2, "detached, config remains");
        // Partial apply failing before marking and
        // attach, on a fresh interface state, then
        // withdrawal: mark disable -54 and detach -2
        // must not wedge the teardown.
        *state.lock().unwrap() = 0;
        fail_map.store(true, Ordering::SeqCst);
        assert!(ops.qos_converge(&[], &[policy]).is_err());
        ops.qos_converge(&[], &[]).unwrap();
    }

    #[test]
    fn lan_nat_lines_converge_with_paired_rules_and_loopback() {
        struct SharedOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for SharedOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(feature)
            }
            fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(mapping)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                self.0.lock().unwrap().ikev2(op)
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(SharedOps(ops.clone())),
            DataPlane::VppDpdk,
        );
        // The translator's example policy (edge.rs
        // `translates_lan_nat`), with the loopback its
        // vpp_cli section creates.
        let plan = EdgePlan {
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "set interface ip address loop0 169.254.0.1/32".to_string(),
            ],
            vpp_api: vec![
                "lan-nat 1to1 src match 10.0.0.0/24 action 100.64.0.0/24 interface GigabitEthernet0/9/0"
                    .to_string(),
                "lan-nat 1to1 dst match 100.64.1.0/24 action 10.0.1.0/24".to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(
            calls.contains(&"lan_nat_converge rules=1 loopback=loop0".to_string()),
            "{calls:?}"
        );

        // A dst line with no src line before it is a
        // pairing error, not a silent skip.
        let plan = EdgePlan {
            vpp_api: vec!["lan-nat 1to1 dst match 100.64.1.0/24 action 10.0.1.0/24".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("no unpaired src line"), "{err}");

        // A removed policy converges to empty: an apply
        // with no lan-nat lines still converges, with
        // zero rules.
        let plan = EdgePlan::default();
        target.apply_full(&plan).unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        assert!(
            calls.contains(&"lan_nat_converge rules=0 loopback=-".to_string()),
            "{calls:?}"
        );
    }

    #[test]
    fn lan_nat_plugin_is_conditional_and_preflighted() {
        // F6: a rule-free plan never touches the plugin
        // (the tranche-1 DIA set failed on its dumps); a
        // rule-carrying plan on a plugin-less VPP fails
        // before anything is programmed, naming the
        // missing .so; the applied-state marker makes a
        // later rule-free plan converge to empty exactly
        // once.
        struct SharedOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for SharedOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(feature)
            }
            fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(mapping)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                self.0.lock().unwrap().ikev2(op)
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn lan_nat_plugin_present(&mut self) -> Result<bool, String> {
                self.0.lock().unwrap().lan_nat_plugin_present()
            }
            fn dscp_mark_plugin_present(&mut self) -> Result<bool, String> {
                self.0.lock().unwrap().dscp_mark_plugin_present()
            }
            fn local_control_plugin_present(&mut self) -> Result<bool, String> {
                self.0.lock().unwrap().local_control_plugin_present()
            }
            fn local_control_converge(&mut self, interfaces: &[String]) -> Result<(), String> {
                self.0.lock().unwrap().local_control_converge(interfaces)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(
            FakeVppApiOps::default().without_lan_nat_plugin(),
        ));
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(SharedOps(ops.clone())),
            DataPlane::VppAfXdp,
        );
        let rule_plan = EdgePlan {
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "set interface ip address loop0 169.254.0.1/32".to_string(),
            ],
            vpp_api: vec![
                "lan-nat 1to1 src match 10.0.0.0/24 action 100.64.0.0/24 interface GigabitEthernet0/9/0"
                    .to_string(),
            ],
            ..Default::default()
        };

        // Rule-free on a plugin-less VPP: applies, and
        // the plugin is never converged.
        target.apply_full(&EdgePlan::default()).unwrap();
        assert!(
            !ops.lock()
                .unwrap()
                .calls
                .iter()
                .any(|call| call.contains("lan_nat_converge")),
            "{:?}",
            ops.lock().unwrap().calls
        );

        // Rule-carrying on a plugin-less VPP: clean
        // preflight failure naming the plugin, with no
        // VPP call and no host command issued.
        ops.lock().unwrap().calls.clear();
        let runner_calls = runner.calls().len();
        let err = target.apply_full(&rule_plan).unwrap_err();
        assert!(err.contains("reflexion_lannat_plugin.so"), "{err}");
        assert!(err.contains("nothing was applied"), "{err}");
        assert!(ops.lock().unwrap().calls.is_empty());
        assert_eq!(runner.calls().len(), runner_calls);

        // With the plugin present the rules converge
        // and the marker is recorded.
        ops.lock().unwrap().lan_nat_present = true;
        target.apply_full(&rule_plan).unwrap();
        assert!(dir.path().join("lan-nat-applied").exists());

        // Plugin gone again: even the rule-free plan
        // must fail preflight, because the marker says
        // the plugin holds state to retract.
        ops.lock().unwrap().lan_nat_present = false;
        let err = target.apply_full(&EdgePlan::default()).unwrap_err();
        assert!(err.contains("reflexion_lannat_plugin.so"), "{err}");

        // Present again: the rule-free plan converges
        // to empty and clears the marker; after that a
        // plugin-less VPP applies rule-free plans again.
        ops.lock().unwrap().lan_nat_present = true;
        target.apply_full(&EdgePlan::default()).unwrap();
        assert!(
            ops.lock()
                .unwrap()
                .calls
                .contains(&"lan_nat_converge rules=0 loopback=-".to_string()),
            "{:?}",
            ops.lock().unwrap().calls
        );
        assert!(!dir.path().join("lan-nat-applied").exists());
        ops.lock().unwrap().lan_nat_present = false;
        target.apply_full(&EdgePlan::default()).unwrap();

        // F41: an application-identification plan on a
        // VPP without the reflexion-dscp-mark node (an
        // older plugin build) fails preflight naming
        // the update, with nothing applied; with the
        // node present it converges.
        let appid_plan = EdgePlan {
            vpp_api: vec![
                "appid app dns class low-latency importance high dscp 34".to_string(),
                "appid rule dns dst 8.8.8.8/32 proto 6 ports 53-53".to_string(),
                "appid attach GigabitEthernet0/8/0".to_string(),
            ],
            ..Default::default()
        };
        ops.lock().unwrap().dscp_mark_present = false;
        ops.lock().unwrap().calls.clear();
        let err = target.apply_full(&appid_plan).unwrap_err();
        assert!(err.contains("reflexion-dscp-mark"), "{err}");
        assert!(err.contains("nothing was applied"), "{err}");
        assert!(ops.lock().unwrap().calls.is_empty());
        ops.lock().unwrap().dscp_mark_present = true;
        target.apply_full(&appid_plan).unwrap();

        // F46: a NAT-WAN plan (local-control line) on a
        // VPP without the reflexion-local-control node
        // (an older plugin build) fails preflight
        // naming the update, with nothing applied; with
        // the node present it converges, a second apply
        // converges the same set again, and the
        // following empty plan converges it away.
        let nat_wan_plan = EdgePlan {
            vpp_api: vec![
                "nat44 interface feature GigabitEthernet0/8/0 out".to_string(),
                "nat44 interface address GigabitEthernet0/8/0".to_string(),
                "local-control GigabitEthernet0/8/0".to_string(),
                "nat44 identity-mapping address 203.0.113.2".to_string(),
            ],
            ..Default::default()
        };
        ops.lock().unwrap().local_control_present = false;
        ops.lock().unwrap().calls.clear();
        let err = target.apply_full(&nat_wan_plan).unwrap_err();
        assert!(err.contains("reflexion-local-control"), "{err}");
        assert!(err.contains("nothing was applied"), "{err}");
        assert!(ops.lock().unwrap().calls.is_empty());
        ops.lock().unwrap().local_control_present = true;
        target.apply_full(&nat_wan_plan).unwrap();
        target.apply_full(&nat_wan_plan).unwrap();
        assert_eq!(
            ops.lock()
                .unwrap()
                .calls
                .iter()
                .filter(|call| call.as_str()
                    == "local_control_converge ifaces=GigabitEthernet0/8/0")
                .count(),
            2,
            "{:?}",
            ops.lock().unwrap().calls
        );
        target
            .apply_full_replacing(&EdgePlan::default(), &nat_wan_plan)
            .unwrap();
        assert!(
            ops.lock()
                .unwrap()
                .calls
                .contains(&"local_control_converge ifaces=".to_string()),
            "{:?}",
            ops.lock().unwrap().calls
        );
    }

    #[test]
    fn lannat_desired_state_follows_the_forks_action_pairs() {
        let rules = vec![LanNatRule {
            interface: "GigabitEthernet0/9/0".to_string(),
            src_match: "10.0.0.0/24".to_string(),
            src_action: "100.64.0.0/24".to_string(),
            dst_match: Some("100.64.1.0/24".to_string()),
            dst_action: Some("10.0.1.0/24".to_string()),
        }];
        let (actions, by_name) = lannat_desired_state(&rules, Some("loop0")).unwrap();
        assert_eq!(actions.len(), 2);
        // Forward: (source.action, destination.action).
        assert_eq!(
            actions[0],
            vppgen::LanNatAction {
                nat_src: Some(vppgen::LanNatPrefix::parse("100.64.0.0/24").unwrap()),
                nat_dst: Some(vppgen::LanNatPrefix::parse("10.0.1.0/24").unwrap()),
            }
        );
        // Return: (destination.match, source.match).
        assert_eq!(
            actions[1],
            vppgen::LanNatAction {
                nat_src: Some(vppgen::LanNatPrefix::parse("100.64.1.0/24").unwrap()),
                nat_dst: Some(vppgen::LanNatPrefix::parse("10.0.0.0/24").unwrap()),
            }
        );
        // The forward match is an input match on the LAN
        // interface; the return match an output match on
        // the loopback.
        assert_eq!(by_name.len(), 2);
        assert_eq!(by_name[0].0, "GigabitEthernet0/9/0");
        assert_eq!(by_name[0].1.len(), 1);
        assert_eq!(by_name[0].1[0].action_index, 0);
        assert_eq!(by_name[1].0, "loop0");
        assert_eq!(by_name[1].2.len(), 1);
        assert_eq!(by_name[1].2[0].action_index, 1);

        // Rules without a loopback in the plan are an
        // error; a source-only rule gets a wildcard
        // destination match and no return nat_src.
        assert!(lannat_desired_state(&rules, None).is_err());
        let rules = vec![LanNatRule {
            dst_match: None,
            dst_action: None,
            ..rules[0].clone()
        }];
        let (actions, by_name) = lannat_desired_state(&rules, Some("loop0")).unwrap();
        assert_eq!(actions[0].nat_dst, None);
        assert_eq!(actions[1].nat_src, None);
        assert_eq!(by_name[0].1[0].dst.len, 0);
    }

    #[test]
    fn lannat_converge_plan_diffs_actions_and_attaches() {
        use vppgen::{LanNatAction, LanNatMatch, LanNatPrefix};
        let p = |text: &str| LanNatPrefix::parse(text).unwrap();
        let action = LanNatAction {
            nat_src: Some(p("100.64.0.0/24")),
            nat_dst: None,
        };
        let entry = LanNatMatch {
            src: p("10.0.0.0/24"),
            dst: p("0.0.0.0/0"),
            action_index: 0,
        };
        let mut current = BTreeMap::new();
        current.insert(2u32, (vec![entry], Vec::new()));
        let mut desired = BTreeMap::new();
        desired.insert(2u32, (vec![entry], Vec::new()));

        // Identical states: no calls.
        assert!(lannat_converge_plan(&[action], &current, &[action], &desired).is_empty());

        // Actions changed: detach all, set, re-attach all.
        let changed = LanNatAction {
            nat_src: Some(p("100.64.9.0/24")),
            nat_dst: None,
        };
        let calls = lannat_converge_plan(&[action], &current, &[changed], &desired);
        assert_eq!(
            calls,
            vec![
                LanNatCall::Detach(2),
                LanNatCall::SetActions(vec![changed]),
                LanNatCall::Attach {
                    sw_if_index: 2,
                    input: vec![entry],
                    output: Vec::new(),
                },
            ]
        );

        // Same actions, interface dropped: detach only.
        let calls = lannat_converge_plan(&[action], &current, &[action], &BTreeMap::new());
        assert_eq!(calls, vec![LanNatCall::Detach(2)]);

        // VPP restart (F26 audit): the dumps come back
        // empty, so the plan is a fresh set + attach with
        // no detach - the agent keeps no lannat state of
        // its own to go stale, and the restarted plugin's
        // feature tracking starts disabled, so this attach
        // cannot duplicate the arc entry.
        let calls = lannat_converge_plan(&[], &BTreeMap::new(), &[action], &desired);
        assert_eq!(
            calls,
            vec![
                LanNatCall::SetActions(vec![action]),
                LanNatCall::Attach {
                    sw_if_index: 2,
                    input: vec![entry],
                    output: Vec::new(),
                },
            ]
        );

        // Full removal: detach + the clear-all set.
        let calls = lannat_converge_plan(&[action], &current, &[], &BTreeMap::new());
        assert_eq!(
            calls,
            vec![LanNatCall::Detach(2), LanNatCall::SetActions(Vec::new())]
        );
    }

    // -- F29: plane-switch retraction -------------------

    /// The displaced AF-XDP plan of tranche 8: lcp
    /// pairs and state lines naming the AF-XDP
    /// interfaces, NAT44 API lines, the LAN-NAT
    /// receive route.
    fn tranche8_af_xdp_plan() -> EdgePlan {
        EdgePlan {
            dataplane: DataPlane::VppAfXdp,
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "set interface state p6-lan1/0 up".to_string(),
                "lcp create p6-lan1/0 host-if vpp0".to_string(),
                "set interface state p6-wan-a/1 up".to_string(),
                "lcp create p6-wan-a/1 host-if vpp1".to_string(),
                "ip route add 10.10.1.10/32 via rx-ip4 loop0".to_string(),
            ],
            vpp_api: vec![
                "nat44 interface feature p6-lan1/0 in".to_string(),
                "nat44 interface feature p6-wan-a/1 out".to_string(),
                "nat44 interface address p6-wan-a/1".to_string(),
            ],
            frr_config: vec!["ip route 10.50.0.0/16 10.10.1.2 vpp1".to_string()],
            ..Default::default()
        }
    }

    #[test]
    fn plane_switch_vpp_to_kernel_never_calls_the_stopped_vpp() {
        // Tranche 8 (F29): the kernel Ansible stopped
        // VPP, then the first kernel apply retracted
        // the AF-XDP plan through the VPP API and CLI
        // (connection refused) and wedged until manual
        // state surgery. The resulting kernel plan must
        // converge without touching VPP at all.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new().respond("vppctl", CmdOutput::failed("connect: Connection refused")),
        )));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(
                FakeVppApiOps::default().failing_with("", "Connection refused (os error 111)"),
            ),
            DataPlane::Kernel,
        );
        let kernel = dia_plan();
        target
            .apply_full_replacing(&kernel, &tranche8_af_xdp_plan())
            .unwrap();
        assert_eq!(runner.calls_matching("vppctl"), 0, "{:?}", runner.calls());
        // The kernel plan itself was programmed.
        assert_eq!(
            runner.calls_matching("ip address add 192.168.50.1/24 dev p6-lan1"),
            1
        );
        // And the switch apply is idempotent.
        target.apply_full_replacing(&kernel, &kernel).unwrap();
    }

    #[test]
    fn plane_switch_kernel_to_vpp_tolerates_absent_netdevs() {
        // The reverse switch: the NICs are vfio-bound
        // for DPDK, so the kernel plan's netdevs no
        // longer exist. Host retraction of absent
        // devices is the absent state, not a wedge;
        // the nft table and tc tree still converge
        // away.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "ip address del",
                    CmdOutput::failed("Error: Cannot find device \"p6-lan1\""),
                )
                .respond(
                    "tc qdisc del",
                    CmdOutput::failed("Error: Cannot find device \"p6-wan-a\""),
                ),
        )));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let mut kernel = dia_plan();
        kernel
            .host_commands
            .push("tc qdisc add dev p6-wan-a root handle 1: htb default 10".to_string());
        let dpdk = EdgePlan {
            dataplane: DataPlane::VppDpdk,
            vpp_cli: vec!["set interface state GigabitEthernet0/8/0 up".to_string()],
            ..Default::default()
        };
        target.apply_full_replacing(&dpdk, &kernel).unwrap();
        assert_eq!(runner.calls_matching("nft -f -"), 1);
        assert_eq!(runner.calls_matching("tc qdisc del dev p6-wan-a root"), 1);
    }

    #[test]
    fn vpp_variant_switch_tolerates_renamed_interfaces() {
        // AF-XDP -> DPDK: VPP restarted with different
        // interface names, so every displaced object
        // names an interface that is gone. The
        // receive-route delete parse-errors against
        // the gone loopback (pinned-VPP probe), the
        // API deletes report the interface absent;
        // both are the absent state.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "ip route del 10.10.1.10/32 via rx-ip4 loop0",
                    CmdOutput::ok("ip route: parse error `via rx-ip4 loop0'"),
                )
                .respond(
                    "lcp delete",
                    CmdOutput::ok("lcp delete: unknown interface 'p6-lan1/0'"),
                )
                .respond(
                    "set interface state p6-lan1/0 down",
                    CmdOutput::ok("set interface state: unknown interface 'p6-lan1/0'"),
                )
                .respond(
                    "set interface state p6-wan-a/1 down",
                    CmdOutput::ok("set interface state: unknown interface 'p6-wan-a/1'"),
                )
                .respond(
                    "delete loopback interface intfc loop0",
                    CmdOutput::ok("delete loopback interface: unknown interface 'loop0'"),
                ),
        )));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default().failing_with(
                "nat44_interface_feature_delete",
                "interface p6-lan1/0 not in the dataplane",
            )),
            DataPlane::VppDpdk,
        );
        let dpdk = EdgePlan {
            dataplane: DataPlane::VppDpdk,
            vpp_cli: vec!["set interface state GigabitEthernet0/8/0 up".to_string()],
            ..Default::default()
        };
        target
            .apply_full_replacing(&dpdk, &tranche8_af_xdp_plan())
            .unwrap();
        assert_eq!(
            runner.calls_matching("ip route del 10.10.1.10/32 via rx-ip4 loop0"),
            1
        );
    }

    #[test]
    fn absent_vpp_retraction_is_a_named_skip_apply_stays_loud() {
        // VPP unreachable mid-retraction (stopped by a
        // switch, or crashed): the displaced state
        // died with the process. Both retractors skip
        // by name; the apply side against the dead
        // dataplane still fails.
        let dir = tempfile::tempdir().unwrap();
        let runner =
            FakeRunner::new().respond("vppctl", CmdOutput::failed("connect: Connection refused"));
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(
                FakeVppApiOps::default().failing_with("", "Connection refused (os error 111)"),
            ),
            DataPlane::VppDpdk,
        );
        target
            .exec_vpp_api_retract(&tranche8_af_xdp_plan().vpp_api, &[])
            .unwrap();
        target
            .exec_vpp_cli_retract(&tranche8_af_xdp_plan().vpp_cli, &[])
            .unwrap();
        let dpdk = EdgePlan {
            dataplane: DataPlane::VppDpdk,
            vpp_cli: vec!["set interface state GigabitEthernet0/8/0 up".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&dpdk).unwrap_err();
        assert!(err.contains("lcp-sync"), "{err}");
    }

    #[test]
    fn control_switch_skips_the_stopped_frr_retraction() {
        // FRR -> zebra-rs: the Ansible stopped FRR
        // (ED-09b); its lines are not negated into a
        // dead daemon, and the zebra-rs document
        // applies.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond("show vrf", CmdOutput::ok("fwd 1\n"))
                .respond(
                    "show running-config",
                    CmdOutput::ok("router-id: 10.0.0.1\n"),
                ),
        )));
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let previous = EdgePlan {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::Kernel,
            frr_config: vec!["ip route 10.50.0.0/16 10.10.1.2 p6-wan-a".to_string()],
            ..Default::default()
        };
        let zebra = EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Kernel,
            routing_yaml: vec!["router-id: 10.0.0.1".to_string()],
            ..Default::default()
        };
        target.apply_full_replacing(&zebra, &previous).unwrap();
        assert!(
            runner.calls().iter().all(|(argv, _)| argv[0] != "vtysh"),
            "{:?}",
            runner.calls()
        );
        assert_eq!(runner.calls_matching("vtyctl apply"), 1);
    }

    #[test]
    fn leaving_the_kernel_plane_retracts_multilink_steering() {
        // Kernel -> DPDK: the steering `ip rule` band
        // is host state and the steering component is
        // not composed on the new plane; the first
        // apply there retracts it from the persisted
        // record instead of leaving it steering.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(crate::kernelml::STATE_FILE),
            r#"{"desired":{"links":[],"rules":[]},"quality":{},"selections":{}}"#,
        )
        .unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "rule show",
            CmdOutput::ok(
                "0: from all lookup local\n\
                 20000: from all to 203.0.113.0/24 lookup 200\n\
                 32766: from all lookup main\n",
            ),
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let kernel = EdgePlan {
            dataplane: DataPlane::Kernel,
            ..Default::default()
        };
        let dpdk = EdgePlan {
            dataplane: DataPlane::VppDpdk,
            ..Default::default()
        };
        target.apply_full_replacing(&dpdk, &kernel).unwrap();
        assert!(
            runner.calls_matching("rule del to 203.0.113.0/24 priority 20000 table 200") >= 1,
            "{:?}",
            runner.calls()
        );
        assert!(runner.calls_matching("route flush table 200") >= 1);
    }

    #[test]
    fn name_book_records_are_validated_against_the_plane() {
        // F29/F90: records are not plane-scoped. A
        // VPP name persisted before a switch to
        // kernel converts to the proven netdev
        // counterpart instead of resolving as-is or
        // dropping into placeholder wedge; an
        // explicit operator mapping still wins; a
        // kernel name converts back to the proven
        // VPP form on the way back.
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path().join("net");
        std::fs::create_dir_all(sys.join("p6-wan-a")).unwrap();
        let cfg = TargetConfig {
            sys_class_net: sys.clone(),
            ..cfg_for(dir.path())
        };
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg.clone(),
        );
        target.register_interface("pci:0000:00:08.00", "p6-wan-a/1");
        // The record was proven on the VPP family
        // before the switch (F90 family stamp); on
        // the kernel plane it is F29 residue.
        target
            .names
            .families
            .insert("pci:0000:00:08.00".to_string(), "vpp-af-xdp".to_string());
        let _ = target.names.save(dir.path());
        let names = target.interface_names(&["pci:0000:00:08.00".to_string()]);
        assert_eq!(names["pci:0000:00:08.00"], "p6-wan-a");
        assert_eq!(
            NameBook::load(dir.path())
                .records
                .get("pci:0000:00:08.00")
                .map(String::as_str),
            Some("p6-wan-a"),
            "the record converts, not just resolves once"
        );
        // The explicit map is the operator's current
        // statement and re-seeds over the residue.
        let cfg = TargetConfig {
            interface_map: vec![("pci:0000:00:08.00".to_string(), "p6-wan-a".to_string())],
            ..cfg
        };
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg,
        );
        let names = target.interface_names(&["pci:0000:00:08.00".to_string()]);
        assert_eq!(names["pci:0000:00:08.00"], "p6-wan-a");
        // Back on VPP: the kernel name converts to
        // the dump's proven VPP form instead of
        // dropping into placeholder resolution
        // (tranche 42's wedge).
        let ops = FakeVppApiOps {
            dump_result: Ok(vec![(2, "p6-wan-a/1".to_string())]),
            ..Default::default()
        };
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(ops),
            DataPlane::VppAfXdp,
        );
        let names = target.interface_names(&["pci:0000:00:08.00".to_string()]);
        assert_eq!(names["pci:0000:00:08.00"], "p6-wan-a/1");
    }

    #[test]
    fn kernel_and_cradle_applies_detach_residual_xdp() {
        // F90 tranche 42: VPP's XDP driver program
        // stayed attached across AF-XDP -> kernel
        // and AF-XDP -> cradle switches, blackholing
        // traffic behind 200 applies. Every
        // kernel/cradle apply now detaches the
        // reported mode on the plan ports and
        // verifies by readback; management is never
        // touched.
        for dataplane in [DataPlane::Kernel, DataPlane::Cradle] {
            let dir = tempfile::tempdir().unwrap();
            let runner = SharedRunner::default();
            let mut target = make_target(
                dir.path(),
                Box::new(runner.clone()),
                Box::new(FakeVppApiOps::default()),
                dataplane,
            );
            let plan = EdgePlan {
                dataplane,
                physical_interfaces: vec![
                    crate::edge::PlanInterface {
                        dev_id: "pci:0000:00:08.00".to_string(),
                        iface_type: "WAN".to_string(),
                        resolved_name: "p6-wan-a".to_string(),
                        kernel_owned: false,
                    },
                    crate::edge::PlanInterface {
                        dev_id: "pci:0000:00:09.00".to_string(),
                        iface_type: "LAN".to_string(),
                        resolved_name: "p6-lan1".to_string(),
                        kernel_owned: false,
                    },
                ],
                ..Default::default()
            };
            target
                .detach_residual_xdp(&plan, &EdgePlan::default())
                .unwrap();
            assert_eq!(
                runner.calls_matching("ip link set dev p6-wan-a xdp off"),
                1,
                "{dataplane:?} {:?}",
                runner.calls()
            );
            assert_eq!(runner.calls_matching("ip link set dev p6-lan1 xdp off"), 1);
            // Second apply: readback proves no
            // program, no further detach.
            target
                .detach_residual_xdp(&plan, &EdgePlan::default())
                .unwrap();
            assert_eq!(runner.calls_matching("ip link set dev p6-wan-a xdp off"), 1);
        }
        // VPP planes never detach: the program is
        // theirs.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::VppAfXdp,
            ..Default::default()
        };
        target
            .detach_residual_xdp(&plan, &EdgePlan::default())
            .unwrap();
        assert_eq!(runner.calls_matching("xdp off"), 0);
    }

    #[test]
    fn link_held_residual_xdp_detaches_via_bpftool_link() {
        // F90 tranche 43: the residual program is
        // bpf_link-held, so `xdp off` is refused with
        // "Can't replace active BPF XDP link" and
        // every kernel/cradle apply wedged at 502
        // (ten in a row). The refusal now routes to
        // `bpftool link detach id <n>` for the XDP
        // links on the plan ports only -- the tcx
        // decoy on the same netdev (cradle punt) and
        // the XDP decoy on enp0s17 (management) are
        // never detached -- and readback verifies.
        for dataplane in [DataPlane::Kernel, DataPlane::Cradle] {
            let dir = tempfile::tempdir().unwrap();
            let runner = SharedRunner(Arc::new(Mutex::new(
                FakeRunner::new()
                    .xdp_via_link("p6-wan-a")
                    .xdp_via_link("p6-lan1"),
            )));
            let mut target = make_target(
                dir.path(),
                Box::new(runner.clone()),
                Box::new(FakeVppApiOps::default()),
                dataplane,
            );
            let plan = EdgePlan {
                dataplane,
                physical_interfaces: vec![
                    crate::edge::PlanInterface {
                        dev_id: "pci:0000:00:08.00".to_string(),
                        iface_type: "WAN".to_string(),
                        resolved_name: "p6-wan-a".to_string(),
                        kernel_owned: false,
                    },
                    crate::edge::PlanInterface {
                        dev_id: "pci:0000:00:09.00".to_string(),
                        iface_type: "LAN".to_string(),
                        resolved_name: "p6-lan1".to_string(),
                        kernel_owned: false,
                    },
                ],
                ..Default::default()
            };
            target
                .detach_residual_xdp(&plan, &EdgePlan::default())
                .unwrap();
            assert_eq!(
                runner.calls_matching("bpftool link detach id 100"),
                1,
                "{dataplane:?} {:?}",
                runner.calls()
            );
            assert_eq!(runner.calls_matching("bpftool link detach id 101"), 1);
            assert_eq!(runner.calls_matching("bpftool link detach id 900"), 0);
            assert_eq!(runner.calls_matching("bpftool link detach id 901"), 0);
            // Second apply: readback proves no
            // program, no further detach of any form.
            target
                .detach_residual_xdp(&plan, &EdgePlan::default())
                .unwrap();
            assert_eq!(runner.calls_matching("bpftool link detach"), 2);
            assert_eq!(runner.calls_matching("xdp off"), 2);
        }
    }

    #[test]
    fn link_held_residual_xdp_failures_are_named() {
        // No matching link in the listing, and a
        // failing bpftool, both stay named apply
        // failures -- never a silent pass over the
        // blackhole (F90 tranche 43).
        let plan = |dataplane| EdgePlan {
            dataplane,
            physical_interfaces: vec![crate::edge::PlanInterface {
                dev_id: "pci:0000:00:08.00".to_string(),
                iface_type: "WAN".to_string(),
                resolved_name: "p6-wan-a".to_string(),
                kernel_owned: false,
            }],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new().xdp_via_link("p6-wan-a"),
        )));
        runner.respond("bpftool -j link show", "[]");
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Cradle,
        );
        let err = target
            .detach_residual_xdp(&plan(DataPlane::Cradle), &EdgePlan::default())
            .unwrap_err();
        assert!(err.contains("p6-wan-a"), "{err}");
        assert!(err.contains("no XDP link"), "{err}");
        assert_eq!(runner.calls_matching("bpftool link detach"), 0);

        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new().xdp_via_link("p6-wan-a"),
        )));
        runner.fail_on("bpftool");
        let mut target = make_target(
            dir.path(),
            Box::new(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let err = target
            .detach_residual_xdp(&plan(DataPlane::Kernel), &EdgePlan::default())
            .unwrap_err();
        assert!(err.contains("p6-wan-a"), "{err}");
        assert!(err.contains("bpftool -j link show"), "{err}");
    }

    #[test]
    fn xdp_link_ids_parses_the_bpftool_json_shape() {
        // The documented `bpftool -j link show`
        // shape: id/type/prog_id/devname/ifindex.
        // Only type-xdp entries on this netdev are
        // candidates; tcx on the same netdev, XDP on
        // another netdev and a detached link are
        // not.
        let attachment = XdpAttachment {
            mode: Some("xdp".to_string()),
            prog_id: Some(42),
            prog_name: None,
            ifindex: Some(3),
        };
        let ids = xdp_link_ids(
            "[{\"id\":16,\"type\":\"xdp\",\"prog_id\":42,\
              \"devname\":\"p6-wan-a\",\"ifindex\":3},\
             {\"id\":17,\"type\":\"tcx\",\"prog_id\":43,\
              \"devname\":\"p6-wan-a\",\"ifindex\":3,\
              \"attach_type\":\"tcx_ingress\"},\
             {\"id\":18,\"type\":\"xdp\",\"prog_id\":44,\
              \"devname\":\"enp0s17\",\"ifindex\":2},\
             {\"id\":19,\"type\":\"xdp\",\"prog_id\":45,\
              \"devname\":\"(detached)\",\"ifindex\":0}]",
            "p6-wan-a",
            &attachment,
        )
        .unwrap();
        assert_eq!(ids, vec![16]);
        // Ifindex alone joins when devname does not
        // (a renamed netdev between the two reads).
        let ids = xdp_link_ids(
            "[{\"id\":16,\"type\":\"xdp\",\"prog_id\":42,\
              \"devname\":\"old-name\",\"ifindex\":3}]",
            "p6-wan-a",
            &attachment,
        )
        .unwrap();
        assert_eq!(ids, vec![16]);
        // Malformed output and a matching entry
        // without an id prove nothing and error.
        assert!(xdp_link_ids("not json", "p6-wan-a", &attachment).is_err());
        assert!(xdp_link_ids("{}", "p6-wan-a", &attachment).is_err());
        assert!(xdp_link_ids(
            "[{\"type\":\"xdp\",\"prog_id\":42,\
              \"devname\":\"p6-wan-a\",\"ifindex\":3}]",
            "p6-wan-a",
            &attachment,
        )
        .is_err());
    }

    #[test]
    fn name_book_same_family_record_survives_an_empty_dump() {
        // F90 (tranche 41): a VPP restart's dump is
        // empty/incomplete until the startup exec
        // recreates the interfaces; dropping the
        // same-plane pci: records then wedged every
        // watchdog recovery apply on placeholder
        // resolution. Same-family records survive an
        // unproven dump, legacy records survive
        // empty evidence, other-family and
        // legacy-with-populated-evidence records
        // still drop (F29).
        let dev = vec!["pci:0000:00:08.00".to_string()];
        let empty: std::collections::HashSet<String> = ["local0".to_string()].into_iter().collect();
        let populated: std::collections::HashSet<String> =
            ["local0".to_string(), "p6-wan-a/1".to_string()]
                .into_iter()
                .collect();
        let book_with = |family: Option<&str>| {
            let mut book = NameBook::default();
            book.records
                .insert(dev[0].clone(), "p6-wan-a/1".to_string());
            if let Some(family) = family {
                book.families.insert(dev[0].clone(), family.to_string());
            }
            book
        };
        // Same family, empty dump: kept.
        let mut book = book_with(Some("vpp-af-xdp"));
        assert!(book
            .drop_unproven_records(&dev, &empty, &[], "vpp-af-xdp")
            .0
            .is_empty());
        assert!(book.records.contains_key(&dev[0]));
        // Same family, populated dump without it
        // (interfaces not yet recreated): kept.
        let mut book = book_with(Some("vpp-af-xdp"));
        let other: std::collections::HashSet<String> =
            ["local0".to_string(), "p6-lan1/0".to_string()]
                .into_iter()
                .collect();
        assert!(book
            .drop_unproven_records(&dev, &other, &[], "vpp-af-xdp")
            .0
            .is_empty());
        // Legacy, empty evidence: kept.
        let mut book = book_with(None);
        assert!(book
            .drop_unproven_records(&dev, &empty, &[], "vpp-af-xdp")
            .0
            .is_empty());
        // Legacy kernel-form record, populated VPP
        // evidence with exactly one counterpart:
        // converted and stamped (F90 tranche 42),
        // not dropped into placeholder wedge.
        let mut book = book_with(None);
        book.records.insert(dev[0].clone(), "p6-wan-a".to_string());
        let (dropped, converted) = book.drop_unproven_records(&dev, &populated, &[], "vpp-af-xdp");
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!(
            converted,
            vec![(
                dev[0].clone(),
                "p6-wan-a".to_string(),
                "p6-wan-a/1".to_string()
            )]
        );
        assert_eq!(
            book.records.get(&dev[0]).map(String::as_str),
            Some("p6-wan-a/1")
        );
        // Ambiguous counterpart (two instances):
        // no guess, the F29 drop stands.
        let ambiguous: std::collections::HashSet<String> = [
            "local0".to_string(),
            "p6-wan-a/1".to_string(),
            "p6-wan-a/2".to_string(),
        ]
        .into_iter()
        .collect();
        let mut book = book_with(None);
        book.records.insert(dev[0].clone(), "p6-wan-a".to_string());
        assert_eq!(
            book.drop_unproven_records(&dev, &ambiguous, &[], "vpp-af-xdp")
                .0
                .len(),
            1
        );
        assert!(!book.records.contains_key(&dev[0]));
        // Other family: dropped even on empty
        // evidence (the plane switch is the proof).
        let mut book = book_with(Some("vpp-af-xdp"));
        assert_eq!(
            book.drop_unproven_records(&dev, &empty, &[], "kernel")
                .0
                .len(),
            1
        );
        // Another VPP variant is still residue:
        // af-packet host names do not exist on the
        // DPDK plane (the plane-switch test caught
        // family-granularity keeping them).
        let mut book = book_with(Some("vpp-dpdk-afpacket-wan"));
        assert_eq!(
            book.drop_unproven_records(&dev, &other, &[], "vpp-dpdk")
                .0
                .len(),
            1
        );
        // Proven: kept and family (re)stamped.
        let mut book = book_with(None);
        assert!(book
            .drop_unproven_records(&dev, &populated, &[], "vpp-af-xdp")
            .0
            .is_empty());
        assert_eq!(
            book.families.get(&dev[0]).map(String::as_str),
            Some("vpp-af-xdp")
        );
    }

    #[test]
    fn sync_engine_plane_switch_converges_without_state_surgery() {
        // The tranche-8 wedge at engine level: the
        // persisted applied plan is AF-XDP, the engine
        // now runs the kernel plane (Ansible stopped
        // VPP and restarted the agent), and the first
        // sync must converge — no applied.json surgery.
        let dir = tempfile::tempdir().unwrap();
        let runner =
            FakeRunner::new().respond("vppctl", CmdOutput::failed("connect: Connection refused"));
        let target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(
                FakeVppApiOps::default().failing_with("", "Connection refused (os error 111)"),
            ),
            DataPlane::Kernel,
        );
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::Frr,
            DataPlane::Kernel,
            Box::new(target),
        )
        .unwrap();
        engine
            .applier()
            .save_applied(&crate::applier::AppliedState {
                requests: Vec::new(),
                plan: tranche8_af_xdp_plan(),
                failed: false,
                multilink: Default::default(),
            })
            .unwrap();
        let report = engine.sync(&[], false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        // The persisted plan is now the kernel plan.
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(state.plan.dataplane, DataPlane::Kernel);
        assert!(!state.failed);
    }

    #[test]
    fn plane_switch_vpp_to_cradle_never_calls_the_stopped_vpp() {
        // The cradle direction of the same class: the
        // resulting plan runs no VPP (zebra-rs spawns
        // cradle), so the displaced VPP plan is a named
        // skip and the zebra-rs document applies.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond("vppctl", CmdOutput::failed("connect: Connection refused"))
                .respond(
                    "show running-config",
                    CmdOutput::ok("router-id: 10.0.0.1\n"),
                ),
        )));
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(
                FakeVppApiOps::default().failing_with("", "Connection refused (os error 111)"),
            ),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            None,
        )
        .unwrap();
        let cradle = EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Cradle,
            routing_yaml: vec!["router-id: 10.0.0.1".to_string()],
            ..Default::default()
        };
        target
            .apply_full_replacing(&cradle, &tranche8_af_xdp_plan())
            .unwrap();
        assert_eq!(runner.calls_matching("vppctl"), 0, "{:?}", runner.calls());
        assert_eq!(runner.calls_matching("vtyctl apply"), 1);
    }

    // -- interface names ------------------------------------

    #[test]
    fn name_book_seeds_from_kernel_inventory() {
        // F1: a real NIC resolves by kernel name without
        // manual name-book seeding; unrelated inventory and
        // unrequested dev_ids stay out.
        let mut book = NameBook::default();
        let inventory = vec![
            ("pci:0000:00:08.00".to_string(), "enp0s8".to_string()),
            ("pci:0000:00:09.00".to_string(), "enp0s9".to_string()),
        ];
        let wanted = vec!["pci:0000:00:08.00".to_string()];
        assert!(book.seed_from_inventory(&inventory, &wanted, "kernel"));
        assert_eq!(
            book.records.get("pci:0000:00:08.00").map(String::as_str),
            Some("enp0s8")
        );
        assert!(!book.records.contains_key("pci:0000:00:09.00"));
        assert!(
            !book.seed_from_inventory(&inventory, &wanted, "kernel"),
            "idempotent"
        );
    }

    #[test]
    fn name_book_auto_seed_never_overwrites_manual_records() {
        // F11: the lab seed pci:… -> p6-… must survive the
        // real NIC being kernel-visible under the same
        // dev_id; only absent records are seeded.
        let mut book = NameBook::default();
        book.records
            .insert("pci:0000:00:08.00".to_string(), "p6-wan-a".to_string());
        let inventory = vec![
            ("pci:0000:00:08.00".to_string(), "enp0s8".to_string()),
            ("pci:0000:00:09.00".to_string(), "enp0s9".to_string()),
        ];
        let wanted = vec![
            "pci:0000:00:08.00".to_string(),
            "pci:0000:00:09.00".to_string(),
        ];
        assert!(book.seed_from_inventory(&inventory, &wanted, "kernel"));
        assert_eq!(
            book.records.get("pci:0000:00:08.00").map(String::as_str),
            Some("p6-wan-a"),
            "manual record preserved"
        );
        assert_eq!(
            book.records.get("pci:0000:00:09.00").map(String::as_str),
            Some("enp0s9"),
            "absent record still seeded"
        );
    }

    #[test]
    fn explicit_interface_map_seeds_veth_and_refuses_management() {
        // F11: lab veth names have no derivable dev_id, so
        // the explicit map is their documented path; the
        // management interface can never be a target.
        let map = parse_interface_map(
            "pci:0000:00:08.00=p6-wan-a, pci:0000:00:09.00=p6-lan1,\
             pci:0000:00:0a.00=mgmt0",
        )
        .unwrap();
        assert_eq!(map.len(), 3);
        assert!(parse_interface_map("p6-wan-a").is_err());
        assert!(parse_interface_map("=p6-wan-a").is_err());
        let mut book = NameBook::default();
        let (changed, refused) = book.seed_explicit_map(&map, Some("mgmt0"));
        assert!(changed);
        assert_eq!(refused.len(), 1);
        assert_eq!(
            book.records.get("pci:0000:00:08.00").map(String::as_str),
            Some("p6-wan-a")
        );
        assert!(!book.records.contains_key("pci:0000:00:0a.00"));

        // Construction seeds and persists the map, and
        // resolution returns the veth name on the kernel
        // plane even with no inventory record.
        let dir = tempfile::tempdir().unwrap();
        let cfg = TargetConfig {
            interface_map: map,
            management_interface: Some("mgmt0".to_string()),
            ..cfg_for(dir.path())
        };
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg,
        );
        let names = target.interface_names(&["pci:0000:00:08.00".to_string()]);
        assert_eq!(names["pci:0000:00:08.00"], "p6-wan-a");
        let persisted = NameBook::load(dir.path());
        assert_eq!(
            persisted
                .records
                .get("pci:0000:00:09.00")
                .map(String::as_str),
            Some("p6-lan1")
        );
    }

    #[test]
    fn interface_map_keys_normalize_to_lookup_form() {
        // F32 (tranche 9): lab-guard keys without the
        // `pci:` prefix seeded records no lookup could
        // hit, silently. Bare PCI keys now normalize
        // (existing hand-written maps keep working),
        // the documented form is unchanged, sibling
        // spellings with an unambiguous lookup form
        // normalize the same way, and keys with no
        // lookup form fail loudly at parse time.
        let map = parse_interface_map("0000:00:08.00=p6-wan-a,pci:0000:00:09.00=p6-lan1").unwrap();
        assert_eq!(
            map,
            vec![
                ("pci:0000:00:08.00".to_string(), "p6-wan-a".to_string()),
                ("pci:0000:00:09.00".to_string(), "p6-lan1".to_string()),
            ]
        );
        // The normalized record resolves under the
        // registered dev_id, and the management
        // destination is still refused.
        let mut book = NameBook::default();
        let (changed, refused) = book.seed_explicit_map(&map, Some("mgmt0"));
        assert!(changed && refused.is_empty());
        assert_eq!(
            book.records.get("pci:0000:00:08.00").map(String::as_str),
            Some("p6-wan-a")
        );
        let mgmt = parse_interface_map("0000:00:0a.00=mgmt0").unwrap();
        let (_, refused) = book.seed_explicit_map(&mgmt, Some("mgmt0"));
        assert_eq!(refused.len(), 1);
        assert!(!book.records.contains_key("pci:0000:00:0a.00"));

        // Sibling silent-inert spellings: unpadded or
        // uppercase PCI, bare VLAN tail, bare USB path.
        for (written, lookup) in [
            ("pci:0000:00:08.0", "pci:0000:00:08.00"),
            ("PCI:0000:00:0A.00", "pci:0000:00:0a.00"),
            ("0000:00:08.0", "pci:0000:00:08.00"),
            ("vlan.10.0000:00:08.00", "vlan.10.pci:0000:00:08.00"),
            ("vlan.10.pci:0000:00:08.0", "vlan.10.pci:0000:00:08.00"),
            ("usb1/1-2/1-2:1.0", "usb:usb1/1-2/1-2:1.0"),
            ("usb:usb1/1-2/1-2:1.0", "usb:usb1/1-2/1-2:1.0"),
        ] {
            let parsed = parse_interface_map(&format!("{written}=p6-x")).unwrap();
            assert_eq!(parsed[0].0, lookup, "written {written}");
        }

        // No lookup form: refuse loudly, never seed.
        for written in [
            "p6-wan-a=p6-x",
            "pci:0000:00:08=p6-x",
            "pci:0000:00:08.000=p6-x",
            "pci:zz:00:08.00=p6-x",
            "vlan.0.pci:0000:00:08.00=p6-x",
            "vlan.4095.pci:0000:00:08.00=p6-x",
            "loopback:0=p6-x",
            "app_ntop0=p6-x",
            "pci:0000:00:08.00=p6 wan",
        ] {
            assert!(parse_interface_map(written).is_err(), "written {written}");
        }
        // The same device spelled two ways is a
        // duplicate, not a silent last-wins.
        assert!(parse_interface_map("0000:00:08.00=p6-a,pci:0000:00:08.00=p6-b").is_err());

        // A programmatically built map bypasses the
        // parser; seeding still normalizes and still
        // refuses a key with no lookup form.
        let mut book = NameBook::default();
        let (changed, refused) = book.seed_explicit_map(
            &[
                ("0000:00:08.00".to_string(), "p6-wan-a".to_string()),
                ("bogus".to_string(), "p6-lan1".to_string()),
            ],
            None,
        );
        assert!(changed);
        assert_eq!(refused.len(), 1);
        assert_eq!(
            book.records.get("pci:0000:00:08.00").map(String::as_str),
            Some("p6-wan-a")
        );
        assert!(!book.records.contains_key("bogus"));
    }

    #[test]
    fn interface_names_precedence_records_then_dump_then_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let ops = FakeVppApiOps {
            dump_result: Ok(vec![(3, "GigabitEthernet0/8/0".to_string())]),
            ..Default::default()
        };
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(ops),
            DataPlane::VppDpdk,
        );
        target.register_interface("pci:0000:00:08.0", "GigabitEthernet0/8/0");
        let names = target.interface_names(&[
            "pci:0000:00:08.0".to_string(),
            "pci:0000:00:09.0".to_string(),
        ]);
        // The record beats the placeholder convention.
        assert_eq!(names["pci:0000:00:08.0"], "GigabitEthernet0/8/0");
        // No record: the placeholder convention.
        assert_eq!(names["pci:0000:00:09.0"], "pci-0000-00-09-0");
        // The dump refreshed the name->index records.
        let book = NameBook::load(dir.path());
        assert_eq!(book.indexes.get("GigabitEthernet0/8/0"), Some(&3));

        // A failing dump falls through silently to the
        // records/placeholder (the trait is infallible).
        let ops = FakeVppApiOps {
            dump_result: Err("socket gone".to_string()),
            ..Default::default()
        };
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(ops),
            DataPlane::VppDpdk,
        );
        let names = target.interface_names(&["pci:0000:00:08.0".to_string()]);
        assert_eq!(names["pci:0000:00:08.0"], "GigabitEthernet0/8/0");

        // Kernel planes never dump — and since F29 a
        // VPP name recorded before a plane switch no
        // longer resolves as a netdev there: the
        // record drops and the placeholder answers
        // until the inventory or the explicit map
        // proves a kernel name.
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let names = target.interface_names(&["pci:0000:00:08.0".to_string()]);
        assert_eq!(names["pci:0000:00:08.0"], "pci-0000-00-08-0");
    }

    // -- ED-18a step 2: af-packet resolution + pre-flight --

    /// A fake sysfs with one PCI WAN netdev `eth1`
    /// (dev_id `pci:0000:00:08.00`, admin-up) and the
    /// management netdev `mgmt0`; returns the
    /// `/sys/class/net` root.
    fn af_packet_sysfs(dir: &Path) -> PathBuf {
        use std::os::unix::fs::symlink;
        let sys = dir.join("net");
        std::fs::create_dir_all(&sys).unwrap();
        let write_iface = |path: &Path, flags: &str| {
            std::fs::create_dir_all(path).unwrap();
            std::fs::write(path.join("address"), "52:54:00:aa:bb:01\n").unwrap();
            std::fs::write(path.join("mtu"), "1500\n").unwrap();
            std::fs::write(path.join("operstate"), "up\n").unwrap();
            std::fs::write(path.join("carrier"), "1\n").unwrap();
            std::fs::write(path.join("flags"), format!("{flags}\n")).unwrap();
        };
        let eth1_real = dir.join("devices/pci0000:00/0000:00:08.0/net/eth1");
        write_iface(&eth1_real, "0x1043");
        symlink(&eth1_real, sys.join("eth1")).unwrap();
        write_iface(&sys.join("mgmt0"), "0x1043");
        sys
    }

    fn af_packet_cfg(dir: &Path) -> TargetConfig {
        TargetConfig {
            af_packet_wan_interfaces: vec!["eth1".to_string()],
            management_interface: Some("mgmt0".to_string()),
            sys_class_net: af_packet_sysfs(dir),
            ..cfg_for(dir)
        }
    }

    fn af_packet_ops() -> FakeVppApiOps {
        FakeVppApiOps {
            dump_result: Ok(vec![(3, "host-eth1".to_string())]),
            af_packet_result: Ok(vec![vppgen::AfPacketInterface {
                sw_if_index: 3,
                host_if_name: "eth1".to_string(),
            }]),
            ..Default::default()
        }
    }

    /// A runner answering the pre-flight's probes for a
    /// healthy WAN netdev: no global address, `tc`
    /// answers, bypass proven disabled.
    fn af_packet_runner() -> FakeRunner {
        FakeRunner::new()
            .respond(
                "ip -json addr show dev eth1",
                CmdOutput::ok(
                    r#"[{"ifname":"eth1","addr_info":[{"family":"inet6","local":"fe80::1","prefixlen":64,"scope":"link"}]}]"#,
                ),
            )
            .respond(
                "show hardware-interfaces host-eth1",
                CmdOutput::ok(
                    "host-eth1 3 up host-eth1\n  Linux PACKET socket interface eth1\n  FEATURES:\n    cksum-gso-enabled\n",
                ),
            )
    }

    fn af_packet_plan() -> EdgePlan {
        EdgePlan {
            dataplane: DataPlane::VppDpdkAfPacketWan,
            physical_interfaces: vec![crate::edge::PlanInterface {
                dev_id: "pci:0000:00:08.00".to_string(),
                iface_type: "WAN".to_string(),
                resolved_name: "host-eth1".to_string(),
                kernel_owned: false,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn af_packet_names_resolve_through_the_dump_chain() {
        let dir = tempfile::tempdir().unwrap();
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        // The request spelling is unpadded; the chain
        // still proves the VPP name, and the name book
        // records all three links.
        let names = target.interface_names(&["pci:0000:00:08.0".to_string()]);
        assert_eq!(names["pci:0000:00:08.0"], "host-eth1");
        let book = NameBook::load(dir.path());
        assert_eq!(
            book.records.get("pci:0000:00:08.0").map(String::as_str),
            Some("host-eth1")
        );
        assert_eq!(
            book.physical.get("pci:0000:00:08.0").map(String::as_str),
            Some("eth1")
        );
        assert_eq!(book.indexes.get("host-eth1"), Some(&3));
    }

    #[test]
    fn af_packet_preflight_passes_a_healthy_wan() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        target.apply_full(&af_packet_plan()).unwrap();
        // F18: the listed WAN netdev is re-asserted
        // administratively up on every apply, before
        // the pre-flight judges it.
        assert_eq!(runner.calls_matching("ip link set dev eth1 up"), 1);
        assert_eq!(runner.calls_matching("tc qdisc show dev eth1"), 1);
        assert_eq!(
            runner.calls_matching("show hardware-interfaces host-eth1"),
            1
        );
        let book = NameBook::load(dir.path());
        assert_eq!(
            book.physical.get("pci:0000:00:08.00").map(String::as_str),
            Some("eth1")
        );
    }

    // -- F18: host netdev link-up re-assert --

    fn af_xdp_cfg(dir: &Path, listed: &[&str]) -> TargetConfig {
        TargetConfig {
            af_xdp_interfaces: listed.iter().map(|name| name.to_string()).collect(),
            management_interface: Some("enp0s17".to_string()),
            ..cfg_for(dir)
        }
    }

    fn af_xdp_plan() -> EdgePlan {
        EdgePlan {
            dataplane: DataPlane::VppAfXdp,
            ..Default::default()
        }
    }

    #[test]
    fn host_netdev_up_targets_is_the_explicit_list_only() {
        let listed = vec![
            "p6-lan1".to_string(),
            "p6-wan-a".to_string(),
            "p6-lan1".to_string(),
        ];
        assert_eq!(
            host_netdev_up_targets(&listed, Some("enp0s17"), "AF_XDP").unwrap(),
            vec!["p6-lan1".to_string(), "p6-wan-a".to_string()]
        );
        assert_eq!(
            host_netdev_up_targets(&[], Some("enp0s17"), "AF_XDP").unwrap(),
            Vec::<String>::new()
        );
        // The management interface is refused even when
        // listed, and selection is all-or-nothing.
        let err = host_netdev_up_targets(
            &["p6-lan1".to_string(), "enp0s17".to_string()],
            Some("enp0s17"),
            "AF_XDP",
        )
        .unwrap_err();
        assert!(err.contains("enp0s17 is the management interface"), "{err}");
        for untouchable in ["lo", "tailscale0"] {
            let err = host_netdev_up_targets(&[untouchable.to_string()], Some("enp0s17"), "AF_XDP")
                .unwrap_err();
            assert!(err.contains(untouchable), "{err}");
        }
    }

    #[test]
    fn af_xdp_apply_reasserts_listed_host_netdevs_up() {
        // Tranche 3 (F18): the AF_XDP host netdevs were
        // left link-DOWN across the plane switch while
        // every sync reported success. Every apply now
        // brings exactly the listed netdevs up —
        // idempotently, so a re-apply re-asserts — and
        // never touches the management interface or
        // tailscale0.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &["p6-lan1", "p6-wan-a"]),
        );
        target.apply_full(&af_xdp_plan()).unwrap();
        target.apply_full(&af_xdp_plan()).unwrap();
        assert_eq!(runner.calls_matching("ip link set dev p6-lan1 up"), 2);
        assert_eq!(runner.calls_matching("ip link set dev p6-wan-a up"), 2);
        assert_eq!(runner.calls_matching("enp0s17"), 0);
        assert_eq!(runner.calls_matching("tailscale0"), 0);
    }

    #[test]
    fn af_xdp_apply_refuses_management_empty_and_failed_link_up() {
        // Management listed: refused by name, and no
        // netdev is touched at all.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &["p6-lan1", "enp0s17"]),
        );
        let err = target.apply_full(&af_xdp_plan()).unwrap_err();
        assert!(err.contains("enp0s17 is the management interface"), "{err}");
        assert_eq!(runner.calls_matching("ip link set"), 0);

        // Empty list on the AF_XDP plane: refused, not
        // silently applied interface-less.
        let dir = tempfile::tempdir().unwrap();
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &[]),
        );
        let err = target.apply_full(&af_xdp_plan()).unwrap_err();
        assert!(err.contains("REFLEXION_AF_XDP_INTERFACES"), "{err}");

        // A failed link-up names the netdev, fails the
        // apply, and the other listed netdev is still
        // attempted.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        runner.fail_on("ip link set dev p6-wan-a up");
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &["p6-lan1", "p6-wan-a"]),
        );
        let err = target.apply_full(&af_xdp_plan()).unwrap_err();
        assert!(err.contains("p6-wan-a"), "{err}");
        assert_eq!(runner.calls_matching("ip link set dev p6-lan1 up"), 1);
    }

    #[test]
    fn host_netdev_link_up_is_scoped_to_kernel_owned_planes() {
        // A DPDK plan never issues host link commands,
        // even with a stale AF_XDP list configured:
        // DPDK owns its NICs outright.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
            af_xdp_cfg(dir.path(), &["p6-lan1"]),
        );
        target.apply_full(&EdgePlan::default()).unwrap();
        assert_eq!(runner.calls_matching("ip link set"), 0);
    }

    // -- F23: AF_XDP attachment detection --

    #[test]
    fn xdp_attachment_parses_the_ip_details_shapes() {
        // Driver mode (the lab shape tranche 4 showed
        // through `bpftool net list` before the
        // recreate): header token plus prog detail.
        let attached = xdp_attachment(
            "3: p6-lan1@if2: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 xdp \
             qdisc noqueue state UP mode DEFAULT group default qlen 1000\n    \
             link/ether 4a:18:96:eb:83:b2 brd ff:ff:ff:ff:ff:ff\n    \
             prog/xdp id 42 name xsk_def_prog tag 06f82af79d0adbd4 jited\n",
            "p6-lan1",
        )
        .unwrap()
        .expect("driver program attached");
        assert_eq!(attached.mode.as_deref(), Some("xdp"));
        assert_eq!(attached.prog_id, Some(42));
        assert_eq!(attached.ifindex, Some(3));
        assert_eq!(attached.prog_name.as_deref(), Some("xsk_def_prog"));
        // Generic mode: `xdpgeneric` header token, same
        // prog detail line.
        let generic = xdp_attachment(
            "4: eth2: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 xdpgeneric \
             qdisc fq_codel state UP mode DEFAULT group default qlen 1000\n    \
             link/ether 52:54:00:02:ce:2d brd ff:ff:ff:ff:ff:ff\n    \
             prog/xdp id 52 name xdp_pass tag 3b185187f1855c4c jited\n",
            "eth2",
        )
        .unwrap()
        .expect("generic program attached");
        assert_eq!(generic.mode.as_deref(), Some("xdpgeneric"));
        assert_eq!(generic.prog_id, Some(52));
        // No program: the shape measured locally on a
        // veth in a network namespace (iproute2 6.1.0)
        // -- no header token, no prog line. This is
        // the recreated-under-VPP netdev.
        assert_eq!(
            xdp_attachment(
                "3: v0@v1: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 \
                 qdisc noqueue state UP mode DEFAULT group default qlen 1000\n    \
                 link/ether 4a:18:96:eb:83:b2 brd ff:ff:ff:ff:ff:ff \
                 promiscuity 0 allmulti 0 minmtu 68 maxmtu 65535\n    \
                 veth addrgenmode eui64 numtxqueues 4 numrxqueues 4\n",
                "v0",
            )
            .unwrap(),
            None
        );
        // Output describing another netdev, or nothing,
        // proves nothing and is an error, never
        // "attached".
        assert!(xdp_attachment(
            "3: other: <UP> mtu 1500 xdp qdisc noqueue state UP\n    \
             prog/xdp id 1 tag aa jited\n",
            "p6-lan1",
        )
        .is_err());
        assert!(xdp_attachment("", "p6-lan1").is_err());
    }

    #[test]
    fn af_xdp_apply_fails_by_name_when_the_program_is_gone() {
        // Tranche 4 (F23): the listed netdevs were
        // recreated under a running VPP; the current
        // instances carry no XDP program and every
        // apply reported success over a dead data
        // plane. Detection only: the apply now fails
        // naming every stale netdev, applies nothing,
        // and does not restart or recreate anything.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        for name in ["p6-lan1", "p6-wan-a"] {
            runner.respond(
                &format!("ip -details link show dev {name}"),
                &format!(
                    "3: {name}: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 \
                     qdisc noqueue state UP mode DEFAULT group default \
                     qlen 1000\n    link/ether 4a:18:96:eb:83:b2 brd \
                     ff:ff:ff:ff:ff:ff\n"
                ),
            );
        }
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &["p6-lan1", "p6-wan-a"]),
        );
        let err = target.apply_full(&af_xdp_plan()).unwrap_err();
        assert!(err.contains("p6-lan1 carries no XDP program"), "{err}");
        assert!(err.contains("p6-wan-a carries no XDP program"), "{err}");
        assert!(err.contains("finding F23"), "{err}");
        assert!(err.contains("nothing applied"), "{err}");
        // Nothing beyond the F18 link-up re-assert and
        // the read-only check ran: no VPP command, no
        // restart, no recreation.
        assert_eq!(runner.calls_matching("lcp lcp-sync on"), 0);
        assert_eq!(runner.calls_matching("systemctl"), 0);
        assert_eq!(runner.calls_matching("ip link add"), 0);
        assert_eq!(runner.calls_matching("ip -details link show"), 2);
    }

    #[test]
    fn af_xdp_apply_checks_attachment_on_every_apply() {
        // Healthy host (the fake's default readback):
        // the check runs per listed netdev on every
        // apply, so a recreate between applies is
        // caught by the next one, and a second apply
        // is not a cached success.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &["p6-lan1", "p6-wan-a"]),
        );
        target.apply_full(&af_xdp_plan()).unwrap();
        target.apply_full(&af_xdp_plan()).unwrap();
        assert_eq!(
            runner.calls_matching("ip -details link show dev p6-lan1"),
            2
        );
        assert_eq!(
            runner.calls_matching("ip -details link show dev p6-wan-a"),
            2
        );
        // A failed query cannot prove attachment and
        // fails by name, like a missing program.
        runner.fail_on("ip -details link show dev p6-wan-a");
        let err = target.apply_full(&af_xdp_plan()).unwrap_err();
        assert!(err.contains("p6-wan-a"), "{err}");
        assert!(err.contains("cannot prove an XDP program"), "{err}");
    }

    // -- F53: interface-readiness pre-flight --

    /// A shared-cell fake for the F53 tests below, so
    /// the dump sequence an apply consumed stays
    /// inspectable after the apply.
    struct F53Ops(Arc<Mutex<FakeVppApiOps>>);
    impl VppApiOps for F53Ops {
        fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
            self.0.lock().unwrap().acl_replace(tag, rules)
        }
        fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
            self.0.lock().unwrap().acl_apply(interface, tag)
        }
        fn nat44_interface_feature(&mut self, f: &Nat44Feature) -> Result<(), String> {
            self.0.lock().unwrap().nat44_interface_feature(f)
        }
        fn nat44_static_mapping(&mut self, m: &Nat44Mapping) -> Result<(), String> {
            self.0.lock().unwrap().nat44_static_mapping(m)
        }
        fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
            self.0.lock().unwrap().ikev2(op)
        }
        fn ikev2_profile_names(&mut self) -> Result<Vec<String>, String> {
            self.0.lock().unwrap().ikev2_profile_names()
        }
        fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
            self.0.lock().unwrap().vrrp_vr(vr)
        }
        fn lan_nat_converge(
            &mut self,
            rules: &[LanNatRule],
            loopback: Option<&str>,
        ) -> Result<(), String> {
            self.0.lock().unwrap().lan_nat_converge(rules, loopback)
        }
        fn qos_converge(
            &mut self,
            traffic_map: &[(String, String, String)],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            self.0.lock().unwrap().qos_converge(traffic_map, policies)
        }
        fn appid_converge(
            &mut self,
            apps: &[AppIdApp],
            attaches: &[String],
            policies: &[QosPolicyIface],
        ) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .appid_converge(apps, attaches, policies)
        }
        fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
            self.0.lock().unwrap().sw_interface_dump()
        }
    }

    fn f53_dump_count(ops: &Arc<Mutex<FakeVppApiOps>>) -> usize {
        ops.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| call.as_str() == "sw_interface_dump")
            .count()
    }

    /// A plan naming `interfaces` as its physical
    /// interfaces (`(resolved_name, kernel_owned)`),
    /// with one CLI line naming the first of them, so
    /// a test can prove whether programming ran.
    fn f53_plan(dataplane: DataPlane, interfaces: &[(&str, bool)]) -> EdgePlan {
        EdgePlan {
            dataplane,
            physical_interfaces: interfaces
                .iter()
                .enumerate()
                .map(|(index, (name, kernel_owned))| crate::edge::PlanInterface {
                    dev_id: format!("pci:0000:00:0{index}.0"),
                    iface_type: "WAN".to_string(),
                    resolved_name: name.to_string(),
                    kernel_owned: *kernel_owned,
                })
                .collect(),
            vpp_cli: vec!["set interface state p6-wan-a/1 up".to_string()],
            ..Default::default()
        }
    }

    /// Test-scale F53 budgets with headroom: the
    /// scripted sequence, not the wall clock, decides
    /// these tests, so a loaded test host must not
    /// expire the budget between scripted polls.
    fn f53_cfg(dir: &Path) -> TargetConfig {
        let mut cfg = cfg_for(dir);
        cfg.interface_ready_budget = std::time::Duration::from_secs(5);
        cfg
    }

    #[test]
    fn interface_readiness_waits_out_the_startup_exec_race() {
        // F53: the API socket answers before the
        // startup-config exec creates the interfaces;
        // the dump fills in over the first polls and
        // the apply then programs against interfaces
        // that exist, instead of silently no-opping
        // the `set interface ...` line and
        // hard-failing on `lcp create`.
        let dir = tempfile::tempdir().unwrap();
        let both = vec![(1, "p6-wan-a/1".to_string()), (2, "p6-lan1/1".to_string())];
        let ops = Arc::new(Mutex::new(
            FakeVppApiOps {
                dump_result: Ok(both.clone()),
                ..Default::default()
            }
            .with_dump_script(vec![
                Ok(Vec::new()),
                Ok(vec![(1, "p6-wan-a/1".to_string())]),
                Ok(both),
            ]),
        ));
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::VppDpdk,
            f53_cfg(dir.path()),
        );
        // The duplicate resolved name is one wanted
        // interface, not two.
        let plan = f53_plan(
            DataPlane::VppDpdk,
            &[
                ("p6-wan-a/1", false),
                ("p6-lan1/1", false),
                ("p6-wan-a/1", false),
            ],
        );
        target.apply_full(&plan).unwrap();
        // Three readiness polls, then the end-of-apply
        // name refresh dump.
        assert_eq!(f53_dump_count(&ops), 4);
        assert_eq!(
            runner.calls_matching("set interface state p6-wan-a/1 up"),
            1
        );
    }

    #[test]
    fn interface_readiness_never_appears_fails_by_name_nothing_applied() {
        // F53 expiry: one interface never appears
        // inside the budget. The apply fails by name
        // -- missing interface, budget, last dump
        // error, remedy -- with nothing programmed:
        // no lcp-sync re-assert, no plan CLI line, no
        // file-record advance.
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps {
            dump_result: Ok(vec![(1, "p6-wan-a/1".to_string())]),
            ..Default::default()
        }));
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let plan = f53_plan(
            DataPlane::VppDpdk,
            &[("p6-wan-a/1", false), ("p6-lan1/1", false)],
        );
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("finding F53"), "{err}");
        assert!(err.contains("p6-lan1/1"), "{err}");
        assert!(!err.contains("p6-wan-a/1"), "{err}");
        assert!(err.contains("60ms"), "{err}");
        assert!(err.contains("nothing applied"), "{err}");
        assert!(err.contains("re-apply"), "{err}");
        assert!(f53_dump_count(&ops) >= 2, "polled, not one-shot");
        assert_eq!(runner.calls_matching("lcp lcp-sync on"), 0);
        assert_eq!(runner.calls_matching("set interface state"), 0);
        assert!(!dir.path().join("plan-current.txt").exists());

        // A dump that only ever errors is the same
        // not-ready state, and the expiry message
        // carries the last error.
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps {
            dump_result: Err("Connection refused (os error 111)".to_string()),
            ..Default::default()
        }));
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::VppDpdk,
        );
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("finding F53"), "{err}");
        assert!(err.contains("p6-wan-a/1"), "{err}");
        assert!(err.contains("p6-lan1/1"), "{err}");
        assert!(err.contains("Connection refused"), "{err}");
        assert!(err.contains("nothing applied"), "{err}");
        assert_eq!(runner.calls_matching("set interface state"), 0);
    }

    #[test]
    fn interface_readiness_dump_error_then_ready_converges() {
        // F53/F51: the socket is not up yet, so the
        // first dumps error (each riding the F51
        // reconnect in production); that is not-ready,
        // not fatal, and the apply converges once the
        // dump answers with the interfaces present.
        let dir = tempfile::tempdir().unwrap();
        let both = vec![(1, "p6-wan-a/1".to_string()), (2, "p6-lan1/1".to_string())];
        let ops = Arc::new(Mutex::new(
            FakeVppApiOps {
                dump_result: Ok(both.clone()),
                ..Default::default()
            }
            .with_dump_script(vec![
                Err("Connection refused (os error 111)".to_string()),
                Err("Broken pipe (os error 32)".to_string()),
                Ok(both),
            ]),
        ));
        let runner = SharedRunner::default();
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::VppDpdk,
            f53_cfg(dir.path()),
        );
        let plan = f53_plan(
            DataPlane::VppDpdk,
            &[("p6-wan-a/1", false), ("p6-lan1/1", false)],
        );
        target.apply_full(&plan).unwrap();
        assert_eq!(f53_dump_count(&ops), 4);
        assert_eq!(
            runner.calls_matching("set interface state p6-wan-a/1 up"),
            1
        );
    }

    #[test]
    fn interface_readiness_never_waits_without_vpp_physical_interfaces() {
        // Kernel plane: the physical interfaces are
        // kernel netdevs; no dump is ever issued, even
        // though the fake would only error.
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps {
            dump_result: Err("no VPP here".to_string()),
            ..Default::default()
        }));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::Kernel,
        );
        let mut plan = f53_plan(DataPlane::Kernel, &[("eth1", false)]);
        plan.vpp_cli.clear();
        target.apply_full(&plan).unwrap();
        assert_eq!(f53_dump_count(&ops), 0);

        // Tunnel-only VPP plan and kernel-owned-only
        // VPP plan: nothing to wait for, so the only
        // dump is the end-of-apply name refresh --
        // the scripted errors would expire the
        // test-scale budget if readiness polled.
        for interfaces in [
            Vec::new(),
            vec![("lte0", true)],
            // Placeholder resolved name (the
            // flattened dev_id of index 0): not a VPP
            // name, never waited on.
            vec![("pci-0000-00-00-0", false)],
        ] {
            let dir = tempfile::tempdir().unwrap();
            let ops = Arc::new(Mutex::new(FakeVppApiOps::default().with_dump_script(vec![
                Err("not ready".to_string()),
                Err("not ready".to_string()),
                Err("not ready".to_string()),
            ])));
            let mut target = make_target(
                dir.path(),
                boxed(FakeRunner::new()),
                Box::new(F53Ops(ops.clone())),
                DataPlane::VppDpdk,
            );
            let refs: Vec<(&str, bool)> = interfaces
                .iter()
                .map(|(name, kernel_owned)| (*name, *kernel_owned))
                .collect();
            let plan = f53_plan(DataPlane::VppDpdk, &refs);
            target.apply_full(&plan).unwrap();
            assert_eq!(f53_dump_count(&ops), 1, "{interfaces:?}");
        }
    }

    #[test]
    fn interface_readiness_runs_before_the_f23_attachment_check() {
        // Order: readiness first, F23 after. The
        // interface appears on the second poll; only
        // then is the (missing) XDP attachment
        // judged, and the failure is F23's.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        runner.respond(
            "ip -details link show dev p6-wan-a",
            "3: p6-wan-a: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 \
             qdisc noqueue state UP mode DEFAULT group default \
             qlen 1000\n    link/ether 4a:18:96:eb:83:b2 brd \
             ff:ff:ff:ff:ff:ff\n",
        );
        let ops = Arc::new(Mutex::new(
            FakeVppApiOps {
                dump_result: Ok(vec![(1, "p6-wan-a/1".to_string())]),
                ..Default::default()
            }
            .with_dump_script(vec![
                Ok(Vec::new()),
                Ok(vec![(1, "p6-wan-a/1".to_string())]),
            ]),
        ));
        let mut cfg = af_xdp_cfg(dir.path(), &["p6-wan-a"]);
        cfg.interface_ready_budget = std::time::Duration::from_secs(5);
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::VppAfXdp,
            cfg,
        );
        let plan = f53_plan(DataPlane::VppAfXdp, &[("p6-wan-a/1", false)]);
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("finding F23"), "{err}");
        assert_eq!(f53_dump_count(&ops), 2);
        assert_eq!(runner.calls_matching("ip -details link show"), 1);

        // The converse: the interface never appears,
        // so readiness expires and the F23 check is
        // never reached -- an interface VPP has not
        // created yet has no attachment to judge.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(F53Ops(ops.clone())),
            DataPlane::VppAfXdp,
            af_xdp_cfg(dir.path(), &["p6-wan-a"]),
        );
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("finding F53"), "{err}");
        assert_eq!(runner.calls_matching("ip -details link show"), 0);
        assert_eq!(runner.calls_matching("set interface state"), 0);
    }

    // -- F21: linux-cp lcp-sync re-assert --

    #[test]
    fn vpp_apply_reasserts_lcp_sync_on_every_vpp_plane() {
        // Tranche 4 (F21): nothing enabled lcp-sync, so
        // the linux-cp taps carried no addresses and FRR
        // static routes stayed inactive (P6-03b/04b).
        // Every apply on every VPP plane now re-asserts
        // `lcp lcp-sync on` — idempotently, so a
        // re-apply re-asserts — before the plan's own
        // CLI lines and again after them (F56: on the
        // first apply after a VPP restart no pair exists
        // at the head re-assert and pair creation alone
        // does not sync the tap addresses, so only the
        // post-CLI re-assert puts them on the taps
        // inside that apply), and never touches a host
        // netdev.
        for dataplane in [
            DataPlane::VppDpdk,
            DataPlane::VppAfXdp,
            DataPlane::VppDpdkAfPacketWan,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let runner = if dataplane == DataPlane::VppDpdkAfPacketWan {
                SharedRunner(Arc::new(Mutex::new(af_packet_runner())))
            } else {
                SharedRunner::default()
            };
            let cfg = if dataplane == DataPlane::VppAfXdp {
                af_xdp_cfg(dir.path(), &["p6-lan1"])
            } else if dataplane == DataPlane::VppDpdkAfPacketWan {
                af_packet_cfg(dir.path())
            } else {
                cfg_for(dir.path())
            };
            let ops: Box<dyn VppApiOps> = if dataplane == DataPlane::VppDpdkAfPacketWan {
                Box::new(af_packet_ops())
            } else {
                Box::new(FakeVppApiOps::default())
            };
            let mut target =
                make_target_with_cfg(dir.path(), Box::new(runner.clone()), ops, dataplane, cfg);
            let plan = if dataplane == DataPlane::VppDpdkAfPacketWan {
                af_packet_plan()
            } else {
                EdgePlan {
                    dataplane,
                    vpp_cli: vec!["lcp create loop0 host-if vpp0".to_string()],
                    ..Default::default()
                }
            };
            target.apply_full(&plan).unwrap();
            target.apply_full(&plan).unwrap();
            assert_eq!(
                runner.calls_matching("lcp lcp-sync on"),
                4,
                "{dataplane:?} re-asserts twice on every apply"
            );
            // One re-assert precedes the plan's own
            // lcp create and one follows it: the tap is
            // not born synced (F56), the post-CLI
            // re-assert syncs it.
            let calls: Vec<String> = runner
                .calls()
                .iter()
                .map(|(argv, _)| argv.join(" "))
                .collect();
            if dataplane != DataPlane::VppDpdkAfPacketWan {
                let sync_at = calls
                    .iter()
                    .position(|call| call.contains("lcp lcp-sync on"))
                    .unwrap();
                let create_at = calls
                    .iter()
                    .position(|call| call.contains("lcp create loop0"))
                    .unwrap();
                assert!(sync_at < create_at, "{dataplane:?}: {calls:?}");
                let resync_at = calls
                    .iter()
                    .enumerate()
                    .skip(create_at + 1)
                    .find(|(_, call)| call.contains("lcp lcp-sync on"))
                    .map(|(at, _)| at)
                    .expect("post-CLI lcp-sync re-assert");
                assert!(
                    create_at < resync_at,
                    "{dataplane:?}: no post-CLI lcp-sync re-assert: {calls:?}"
                );
            }
            assert_eq!(runner.calls_matching("enp0s17"), 0);
            assert_eq!(runner.calls_matching("tailscale0"), 0);
        }
    }

    #[test]
    fn lcp_sync_is_scoped_to_vpp_planes_and_failure_applies_nothing() {
        // Kernel/cradle plans issue no lcp command.
        for dataplane in [DataPlane::Kernel, DataPlane::Cradle] {
            let dir = tempfile::tempdir().unwrap();
            let runner = SharedRunner::default();
            let mut target = make_target_with_cfg(
                dir.path(),
                Box::new(runner.clone()),
                Box::new(FakeVppApiOps::default()),
                dataplane,
                cfg_for(dir.path()),
            );
            let plan = EdgePlan {
                dataplane,
                ..Default::default()
            };
            target.apply_full(&plan).unwrap();
            assert_eq!(runner.calls_matching("lcp lcp-sync"), 0, "{dataplane:?}");
        }

        // A rejected re-assert (linux_cp plugin not
        // loaded) fails the apply naming F21 and the
        // line, and no plan state is applied.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        runner.fail_on("lcp lcp-sync on");
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
            cfg_for(dir.path()),
        );
        let plan = EdgePlan {
            dataplane: DataPlane::VppDpdk,
            vpp_cli: vec!["lcp create loop0 host-if vpp0".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("F21"), "{err}");
        assert!(err.contains("lcp lcp-sync on"), "{err}");
        assert_eq!(runner.calls_matching("lcp create"), 0);
        assert!(!dir.path().join("plan-current.txt").exists());
    }

    #[test]
    fn af_packet_preflight_refusals_name_the_offender_and_apply_nothing() {
        // Bypass enabled: the silent-no-op trap.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond(
                "ip -json addr show dev eth1",
                CmdOutput::ok(r#"[{"ifname":"eth1","addr_info":[]}]"#),
            )
            .respond(
                "show hardware-interfaces host-eth1",
                CmdOutput::ok(
                    "host-eth1 3 up host-eth1\n  Linux PACKET socket interface eth1\n  FEATURES:\n    qdisc-bpass-enabled\n",
                ),
            );
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(runner),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("qdisc bypass is enabled"), "{err}");
        assert!(err.contains("eth1"), "{err}");
        assert!(!dir.path().join("plan-current.txt").exists());

        // Bypass state unproven (no identity line).
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond(
                "ip -json addr show dev eth1",
                CmdOutput::ok(r#"[{"ifname":"eth1","addr_info":[]}]"#),
            )
            .respond(
                "show hardware-interfaces host-eth1",
                CmdOutput::ok("host-eth1 3 up host-eth1\n"),
            );
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(runner),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("cannot prove qdisc bypass"), "{err}");

        // A global address on the physical netdev.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond(
                "ip -json addr show dev eth1",
                CmdOutput::ok(
                    r#"[{"ifname":"eth1","addr_info":[{"family":"inet","local":"203.0.113.2","prefixlen":24,"scope":"global"}]}]"#,
                ),
            )
            .respond(
                "show hardware-interfaces host-eth1",
                CmdOutput::ok(
                    "host-eth1 3 up host-eth1\n  Linux PACKET socket interface eth1\n",
                ),
            );
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(runner),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("203.0.113.2/24"), "{err}");

        // tc cannot answer for the netdev.
        let dir = tempfile::tempdir().unwrap();
        let mut runner = af_packet_runner();
        runner.add_failure("tc qdisc show");
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(runner),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("tc qdisc show dev eth1"), "{err}");

        // The af-packet interface is missing from VPP:
        // the sw dump carries the resolved name (so
        // the F53 readiness pre-flight passes) but
        // af_packet_dump has no row for the netdev.
        let dir = tempfile::tempdir().unwrap();
        let ops = FakeVppApiOps {
            dump_result: Ok(vec![(3, "host-eth1".to_string())]),
            af_packet_result: Ok(vec![]),
            ..Default::default()
        };
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(af_packet_runner()),
            Box::new(ops),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("missing from VPP"), "{err}");
        assert!(err.contains("eth1"), "{err}");
    }

    #[test]
    fn af_packet_preflight_refuses_list_configuration_disagreement() {
        // Rule 4: the type-WAN netdev is not listed.
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = af_packet_cfg(dir.path());
        cfg.af_packet_wan_interfaces = vec!["eth9".to_string()];
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(af_packet_runner()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            cfg,
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("eth1") && err.contains("not in"), "{err}");
        // The listed-but-absent netdev is named too.
        assert!(err.contains("eth9") && err.contains("absent"), "{err}");

        // Rule 1: the management interface listed.
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = af_packet_cfg(dir.path());
        cfg.af_packet_wan_interfaces = vec!["eth1".to_string(), "mgmt0".to_string()];
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(af_packet_runner()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            cfg,
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("mgmt0") && err.contains("management"), "{err}");

        // Rule 3: an empty list on the hybrid plane.
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = af_packet_cfg(dir.path());
        cfg.af_packet_wan_interfaces = Vec::new();
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(af_packet_runner()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            cfg,
        );
        let err = target.apply_full(&af_packet_plan()).unwrap_err();
        assert!(err.contains("empty"), "{err}");

        // A plan for another plane is not judged: leaving
        // the variant is never blocked by its state.
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = af_packet_cfg(dir.path());
        cfg.af_packet_wan_interfaces = Vec::new();
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdkAfPacketWan,
            cfg,
        );
        target.apply_full(&EdgePlan::default()).unwrap();
    }

    #[test]
    fn af_packet_physical_names_cover_only_listed_wans() {
        // Step 3: the translator's physical mapping
        // carries the listed WAN netdev keyed by the
        // requested dev_id spelling, and nothing else
        // (the LAN device in the inventory is not a
        // scheduling target).
        let dir = tempfile::tempdir().unwrap();
        let mut target = make_target_with_cfg(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let names = target.physical_interface_names(&[
            "pci:0000:00:08.0".to_string(),
            "pci:0000:00:09.0".to_string(),
        ]);
        assert_eq!(
            names,
            HashMap::from([("pci:0000:00:08.0".to_string(), "eth1".to_string())])
        );
    }

    #[test]
    fn af_packet_preflight_judges_the_rendered_htb_lines() {
        // Step 3 hard failure: a plan whose tc lines
        // target a non-listed device (the management
        // interface, a tap, a VPP name), carry an
        // ingress qdisc, or assert DSCP with pedit
        // refuses in the pre-flight, before anything
        // is applied — there is no note-counted
        // unscheduled outcome on this variant.
        for (line, needle) in [
            (
                "tc qdisc add dev mgmt0 root handle 1: htb default 14",
                "not a listed af-packet WAN netdev",
            ),
            (
                "tc qdisc add dev vpp0 root handle 1: htb default 14",
                "not a listed af-packet WAN netdev",
            ),
            (
                "tc qdisc add dev host-eth1 root handle 1: htb default 14",
                "not a listed af-packet WAN netdev",
            ),
            (
                "tc qdisc add dev eth1 handle ffff: ingress",
                "ingress qdisc is not rendered",
            ),
            (
                "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 184 0xfc flowid 1:10 action pedit ex munge ip dsfield set 46 retain 0x3",
                "pedit DSCP assertion is not rendered",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut target = make_target_with_cfg(
                dir.path(),
                boxed(af_packet_runner()),
                Box::new(af_packet_ops()),
                DataPlane::VppDpdkAfPacketWan,
                af_packet_cfg(dir.path()),
            );
            let mut plan = af_packet_plan();
            plan.host_commands = vec![line.to_string()];
            let err = target.apply_full(&plan).unwrap_err();
            assert!(err.contains(needle), "{line}: {err}");
            assert!(err.contains("nothing applied"), "{err}");
            assert!(!dir.path().join("plan-current.txt").exists());
        }
        // The rendered shape itself applies: the tree
        // lines run through the rebuild-managed tc
        // convergence on the physical netdev.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let mut plan = af_packet_plan();
        plan.host_commands = vec![
            "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
            "tc class add dev eth1 parent 1: classid 1:1 htb rate 100000kbit ceil 100000kbit"
                .to_string(),
            "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 0 0xfc flowid 1:14"
                .to_string(),
        ];
        target.apply_full(&plan).unwrap();
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            1
        );
    }

    // -- ED-18a step 4: retraction + convergence --

    fn af_packet_tree(rate: u64) -> Vec<String> {
        vec![
            "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
            "tc class add dev eth1 parent 1: classid 1:1 htb rate 100000kbit ceil 100000kbit"
                .to_string(),
            format!(
                "tc class add dev eth1 parent 1:1 classid 1:14 htb rate {rate}kbit ceil 100000kbit prio 4"
            ),
            "tc filter add dev eth1 parent 1: protocol ip prio 1 u32 match ip dsfield 0 0xfc flowid 1:14"
                .to_string(),
        ]
    }

    fn af_packet_plan_with_tree(rate: u64) -> EdgePlan {
        let mut plan = af_packet_plan();
        plan.host_commands = af_packet_tree(rate);
        plan
    }

    #[test]
    fn af_packet_htb_apply_remove_reapply_is_idempotent() {
        // Step 4 convergence: apply, re-apply the same
        // plan, remove the QoS policy (the tree goes),
        // remove again (already-absent is success), and
        // re-apply. Every full apply tears
        // root+ingress+clsact down before rebuilding;
        // the management
        // interface is never a tc target.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let tree = af_packet_plan_with_tree(30000);
        let no_qos = af_packet_plan();
        target
            .apply_full_replacing(&tree, &EdgePlan::default())
            .unwrap();
        target.apply_full_replacing(&tree, &tree).unwrap();
        target.apply_full_replacing(&no_qos, &tree).unwrap();
        target.apply_full_replacing(&no_qos, &no_qos).unwrap();
        target.apply_full_replacing(&tree, &no_qos).unwrap();
        // Five full applies, five teardowns of all
        // three roots (F69: clsact included, so an
        // orphaned punt qdisc converges away too);
        // three of them rebuild the tree.
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 5);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 ingress"), 5);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 clsact"), 5);
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            3
        );
        assert_eq!(runner.calls_matching("tc qdisc del dev mgmt0"), 0);
        assert_eq!(runner.calls_matching("dev mgmt0 root"), 0);
        // Teardown precedes the first rebuild.
        let joined: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        let pos = |needle: &str| {
            joined
                .iter()
                .position(|call| call == needle)
                .unwrap_or_else(|| panic!("{needle} missing in {joined:?}"))
        };
        assert!(
            pos("tc qdisc del dev eth1 root")
                < pos("tc qdisc add dev eth1 root handle 1: htb default 14"),
            "{joined:?}"
        );
    }

    #[test]
    fn af_packet_full_apply_converges_an_orphaned_tree() {
        // Neither plan carries tc lines, but a tree
        // orphaned by a crashed apply (or a policy
        // removed while the agent was down) must not
        // survive a full apply on the variant: the
        // listed WAN netdev is converged anyway.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        target.apply_full(&af_packet_plan()).unwrap();
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 1);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 ingress"), 1);
        assert_eq!(runner.calls_matching("tc qdisc add"), 0);
    }

    #[test]
    fn af_packet_plane_switch_away_and_back_converges() {
        // Leaving the variant: the displaced hybrid
        // plan's tree is torn down even though the new
        // process carries no WAN list (the Ansible unit
        // no longer passes it) — the old plan names the
        // interface. No orphan tree, no rebuild.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::VppDpdk,
        );
        let dpdk_plan = EdgePlan::default();
        target
            .apply_full_replacing(&dpdk_plan, &af_packet_plan_with_tree(30000))
            .unwrap();
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 1);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 ingress"), 1);
        assert_eq!(runner.calls_matching("tc qdisc add"), 0);

        // Entering it again: teardown, then the tree
        // rebuilds on the physical netdev.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        target
            .apply_full_replacing(&af_packet_plan_with_tree(30000), &dpdk_plan)
            .unwrap();
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 1);
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            1
        );
    }

    #[test]
    fn tc_convergence_never_touches_the_management_interface() {
        // A retracted tree naming the management
        // interface (a foreign or stale plan) is
        // skipped, never torn down: the management
        // path is untouched throughout (design 3.7).
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let cfg = TargetConfig {
            management_interface: Some("mgmt0".to_string()),
            ..cfg_for(dir.path())
        };
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
            cfg,
        );
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            ..Default::default()
        };
        let retract = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
                "tc qdisc add dev mgmt0 root handle 1: htb default 14".to_string(),
            ],
            ..Default::default()
        };
        target
            .apply_delta(&EdgePlan::default(), &retract, &resulting)
            .unwrap();
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 1);
        assert_eq!(runner.calls_matching("tc qdisc del dev mgmt0"), 0);
    }

    #[test]
    fn af_packet_partial_rebuild_failure_restores_the_previous_tree() {
        // Patch-85-style partial failure: the new
        // tree's leaf class fails mid-rebuild. The
        // apply fails hard, but the previous tree is
        // restored first — the WAN is never left with
        // a half-built tree.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        runner.fail_on("rate 30000kbit");
        let mut target = make_target_with_cfg(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            DataPlane::VppDpdkAfPacketWan,
            af_packet_cfg(dir.path()),
        );
        let err = target
            .apply_full_replacing(
                &af_packet_plan_with_tree(30000),
                &af_packet_plan_with_tree(20000),
            )
            .unwrap_err();
        assert!(err.contains("previous tc tree restored"), "{err}");
        // Teardown + rebuild attempt, then teardown +
        // previous-tree restore: two root adds, the
        // old leaf rate re-applied after the failure.
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 2);
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            2
        );
        assert_eq!(runner.calls_matching("rate 20000kbit"), 1);
        let joined: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        let failed = joined
            .iter()
            .position(|call| call.contains("rate 30000kbit"))
            .unwrap();
        let restored = joined
            .iter()
            .position(|call| call.contains("rate 20000kbit"))
            .unwrap();
        assert!(failed < restored, "{joined:?}");
    }

    #[test]
    fn delta_partial_rebuild_failure_restores_the_previous_tree() {
        // The same discipline on the delta path, where
        // the previous tree is reconstructed from the
        // resulting plan minus the apply lines plus
        // the retracted lines.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        runner.fail_on("rate 30000kbit");
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let tree = |rate: u64| -> Vec<String> {
            vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
                format!(
                    "tc class add dev eth1 parent 1:1 classid 1:14 htb rate {rate}kbit ceil 100000kbit prio 4"
                ),
            ]
        };
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: tree(30000),
            ..Default::default()
        };
        let apply = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![tree(30000)[1].clone()],
            ..Default::default()
        };
        let retract = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![tree(20000)[1].clone()],
            ..Default::default()
        };
        let err = target
            .apply_delta(&apply, &retract, &resulting)
            .unwrap_err();
        assert!(err.contains("previous tc tree restored"), "{err}");
        assert_eq!(runner.calls_matching("rate 20000kbit"), 1);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 2);
    }

    #[test]
    fn af_packet_engine_policy_removal_and_plane_switch_converge() {
        // Step 4 through the sync engine: a QoS policy
        // renders the tree, removing the policy (a
        // delta) tears it down with no rebuild,
        // re-adding it rebuilds, and switching the
        // engine to vpp-dpdk over the same state (the
        // plane-switch full sync) tears the tree down
        // and renders none — no orphan HTB tree on the
        // physical netdev, management untouched.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(af_packet_runner())));
        let target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(af_packet_ops()),
            dir.path(),
            af_packet_cfg(dir.path()),
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
            None,
        )
        .unwrap();
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::Frr,
            DataPlane::VppDpdkAfPacketWan,
            Box::new(target),
        )
        .unwrap();
        let interface = json!({"entity": "agent", "message": "add-interface", "params": {
            "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
            "dhcp": "no", "addr": "203.0.113.2/30", "addr6": "",
            "bandwidthMbps": {"tx": 300, "rx": 200}
        }});
        let policy = json!({"entity": "agent", "message": "add-qos-policy", "params": {
            "policies": [{
                "name": "gold", "interfaces": ["pci:0000:00:08.0"],
                "inbound": {"policerBandwidthLimitPercent": {"high": 90, "medium": 70, "low": 50}},
                "outbound": {"scheduling": {
                    "realtimeQueue": {"bandwidthLimitPercent": 30, "dscpRewrite": "EF"},
                    "bestEffortQueue": {"weight": 10, "dscpRewrite": "CS0"}
                }}
            }]
        }});
        let with_policy = vec![interface.clone(), policy];
        engine.sync(&with_policy, false).unwrap();
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            1
        );
        // Policy removal: a delta whose retract carries
        // the tree; teardown, no rebuild.
        let report = engine.sync(&[interface], false).unwrap();
        assert_eq!(report.mode, SyncMode::Smart);
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            1,
            "policy removal must not rebuild the tree"
        );
        let teardowns_after_removal = runner.calls_matching("tc qdisc del dev eth1 root");
        assert!(teardowns_after_removal >= 2);
        // Re-adding the policy rebuilds it.
        engine.sync(&with_policy, false).unwrap();
        assert_eq!(
            runner.calls_matching("tc qdisc add dev eth1 root handle 1: htb default 14"),
            2
        );
        assert_eq!(runner.calls_matching("tc qdisc del dev mgmt0"), 0);
        drop(engine);

        // Plane switch away: a vpp-dpdk engine over
        // the same state, its target carrying no WAN
        // list. The full sync retracts the hybrid
        // plan's tree and renders none.
        let runner = SharedRunner::default();
        let target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::Frr,
            DataPlane::VppDpdk,
            None,
        )
        .unwrap();
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::Frr,
            DataPlane::VppDpdk,
            Box::new(target),
        )
        .unwrap();
        let report = engine.sync(&with_policy, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 root"), 1);
        assert_eq!(runner.calls_matching("tc qdisc del dev eth1 ingress"), 1);
        assert_eq!(runner.calls_matching("tc qdisc add"), 0);
    }

    // -- engine level ----------------------------------------

    fn iface(dev_id: &str, addr: &str) -> serde_json::Value {
        json!({
            "entity": "interfaces", "message": "add-interface",
            "params": {
                "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                "addr": addr, "isAssigned": true,
            },
        })
    }

    fn engine_with(dir: &Path, runner: SharedRunner) -> SyncEngine {
        let cfg = cfg_for(dir);
        let target = RealTarget::new(
            Box::new(runner),
            Box::new(FakeVppApiOps::default()),
            dir,
            cfg,
            ControlPlane::Frr,
            DataPlane::VppDpdk,
            None,
        )
        .unwrap();
        SyncEngine::with_options_and_target(
            dir,
            ControlPlane::Frr,
            DataPlane::VppDpdk,
            Box::new(target),
        )
        .unwrap()
    }

    // -- kernel multilink steering (ED-07) ------------

    /// A link-state source reporting every device
    /// usable (the test host has no such devices).
    struct AllUsable;

    impl crate::kernelml::LinkStateSource for AllUsable {
        fn usable(&mut self, _if_name: &str) -> bool {
            true
        }
    }

    #[test]
    fn engine_kernel_plane_converges_multilink_steering() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let cfg = cfg_for(dir.path());
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::Frr,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let steering = crate::kernelml::KernelMultilinkTarget::with_link_states(
            dir.path(),
            Box::new(AllUsable),
        )
        .unwrap();
        target.set_kernel_multilink(steering);
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::Frr,
            DataPlane::Kernel,
            Box::new(target),
        )
        .unwrap();
        let wan = |dev_id: &str, addr: &str, gateway: &str, label: &str| {
            json!({
                "entity": "interfaces", "message": "add-interface",
                "params": {
                    "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                    "addr": addr, "gateway": gateway, "isAssigned": true,
                    "multilink": {"labels": [label]},
                },
            })
        };
        let set = vec![
            wan("pci:1", "203.0.113.2/24", "203.0.113.1", "gold"),
            wan("pci:2", "198.51.100.2/24", "198.51.100.1", "backup"),
            // The LAN the lan-rx policy steers from
            // (F92: the steering rule is restricted to
            // this ingress; without it no rule installs).
            json!({
                "entity": "interfaces", "message": "add-interface",
                "params": {
                    "dev_id": "pci:3", "deviceType": "dpdk", "type": "LAN",
                    "addr": "192.168.50.1/24", "isAssigned": true,
                },
            }),
            json!({
                "entity": "agent", "message": "add-multilink-policy",
                "params": {
                    "id": "mlp1",
                    "rules": [{
                        "id": "mlr1", "priority": 10,
                        "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                        "apply-on-wan-rx": false, "override-default-route": false,
                        "action": {"links": ["gold", "backup"], "fallback": "by-destination", "order": "priority"}
                    }],
                },
            }),
        ];
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        // The steering component installed its rule
        // through the target's runner and persisted its
        // state next to the applied state.
        assert!(
            runner.calls_matching("ip rule add iif pci-3 to 10.50.0.0/16 priority 20000 table 200")
                >= 1,
            "{:?}",
            runner.calls()
        );
        // F92: no unrestricted steering rule, and none
        // restricted to a WAN ingress either.
        assert_eq!(runner.calls_matching("ip rule add to 10.50.0.0/16"), 0);
        assert_eq!(runner.calls_matching("ip rule add iif pci-1"), 0);
        assert_eq!(runner.calls_matching("ip rule add iif pci-2"), 0);
        assert!(dir.path().join("kernel-multilink.json").exists());
        // A second identical sync is a noop and issues
        // no further steering commands.
        let before = runner.calls_matching("ip rule");
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);
        assert_eq!(runner.calls_matching("ip rule"), before);
    }

    // -- cradle multilink steering (ED-08) ------------

    #[test]
    fn engine_cradle_plane_merges_steering_routes_into_the_document() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond("show vrf", CmdOutput::ok("fwd 1\n")).respond("ip -json addr", CmdOutput::ok("[{\"ifname\":\"pci-1\",\"address\":\"02:00:00:00:00:01\",\"addr_info\":[]},{\"ifname\":\"pci-2\",\"address\":\"02:00:00:00:00:02\",\"addr_info\":[]}]")).respond(
            "show running-config",
            CmdOutput::ok("system:\nvrf:\n- name: fwd\ninterface:\n- if-name: pci-1\n- if-name: pci-2\nrouter:\n"),
        ))));
        let mut cfg = cfg_for(dir.path());
        cfg.management_interface = Some("mgmt0".to_string());
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            None,
        )
        .unwrap();
        let steering = crate::cradleml::CradleMultilinkTarget::with_link_states(
            dir.path(),
            Box::new(AllUsable),
        )
        .unwrap();
        target.set_cradle_multilink(steering);
        target.set_cradle_punt(Box::new(crate::cradlepunt::FakePuntOps::new()));
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            Box::new(target),
        )
        .unwrap();
        let wan = |dev_id: &str, addr: &str, gateway: &str, label: &str| {
            json!({
                "entity": "interfaces", "message": "add-interface",
                "params": {
                    "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                    "addr": addr, "gateway": gateway, "isAssigned": true,
                    "multilink": {"labels": [label]},
                },
            })
        };
        let set = vec![
            wan("pci:1", "203.0.113.2/24", "203.0.113.1", "gold"),
            wan("pci:2", "198.51.100.2/24", "198.51.100.1", "backup"),
            json!({
                "entity": "agent", "message": "add-multilink-policy",
                "params": {
                    "id": "mlp1",
                    "rules": [{
                        "id": "mlr1", "priority": 10,
                        "classification": {"prefix": {"ip": "10.50.0.0/16", "ports": "", "protocols": []}},
                        "apply-on-wan-rx": false, "override-default-route": true,
                        "action": {"links": ["gold", "backup"], "fallback": "by-destination", "order": "priority"}
                    }],
                },
            }),
        ];
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        // The applied zebra-rs document carries the
        // steering static route (priority: gold first),
        // merged by the target — the plan itself does
        // not.
        let document = fs::read_to_string(dir.path().join("zebra-config.yaml")).unwrap();
        assert!(document.contains("- prefix: 10.50.0.0/16"), "{document}");
        assert!(document.contains("- address: 203.0.113.1"), "{document}");
        assert!(dir.path().join("cradle-multilink.json").exists());
        // Removing the policy retracts the steering
        // route by absence in the next document.
        let report = engine.sync(&set[..2], false).unwrap();
        assert_ne!(report.mode, SyncMode::Noop);
        let document = fs::read_to_string(dir.path().join("zebra-config.yaml")).unwrap();
        assert!(!document.contains("10.50.0.0/16"), "{document}");
    }

    #[test]
    fn cradle_overlay_only_change_reconverges_the_document() {
        // F61: with the request set unchanged, a
        // carrier-down overlay fact must re-render the
        // candidate merge (the backup WAN becomes the
        // winning default) through runtime
        // re-convergence; a second re-convergence with
        // the same overlay applies nothing again.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond("show vrf", CmdOutput::ok("fwd 1\n")).respond("ip -json addr", CmdOutput::ok("[{\"ifname\":\"pci-1\",\"address\":\"02:00:00:00:00:01\",\"addr_info\":[]},{\"ifname\":\"pci-2\",\"address\":\"02:00:00:00:00:02\",\"addr_info\":[]}]")).respond(
            "show running-config",
            CmdOutput::ok("system:\nvrf:\n- name: fwd\ninterface:\n- if-name: pci-1\n- if-name: pci-2\nrouter:\n"),
        ))));
        let mut cfg = cfg_for(dir.path());
        cfg.management_interface = Some("mgmt0".to_string());
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            None,
        )
        .unwrap();
        let steering = crate::cradleml::CradleMultilinkTarget::with_link_states(
            dir.path(),
            Box::new(AllUsable),
        )
        .unwrap();
        target.set_cradle_multilink(steering);
        target.set_cradle_punt(Box::new(crate::cradlepunt::FakePuntOps::new()));
        let engine = SyncEngine::with_options_and_target(
            dir.path(),
            ControlPlane::ZebraRs,
            DataPlane::Cradle,
            Box::new(target),
        )
        .unwrap();
        let wan = |dev_id: &str, addr: &str, gateway: &str, metric: u64| {
            json!({
                "entity": "interfaces", "message": "add-interface",
                "params": {
                    "dev_id": dev_id, "deviceType": "dpdk", "type": "WAN",
                    "addr": addr, "gateway": gateway, "isAssigned": true,
                    "metric": metric,
                },
            })
        };
        let set = vec![
            wan("pci:1", "203.0.113.2/24", "203.0.113.1", 100),
            wan("pci:2", "198.51.100.2/24", "198.51.100.1", 200),
        ];
        engine.sync(&set, false).unwrap();
        let document = fs::read_to_string(dir.path().join("zebra-config.yaml")).unwrap();
        assert!(document.contains("- address: 203.0.113.1"), "{document}");
        assert!(!document.contains("198.51.100.1"), "{document}");
        let applies = runner.calls_matching("apply --filename");

        // Carrier down on the winning WAN, overlay
        // only: the request set does not change.
        let applied = engine.applier().applied_state().unwrap().unwrap();
        let winner = applied
            .plan
            .default_routes
            .iter()
            .find(|candidate| candidate.nexthop.as_deref() == Some("203.0.113.1"))
            .expect("winning candidate");
        let mut runtime = crate::defaultroute::RuntimeState::default();
        runtime.carrier.insert(winner.key(), false);
        crate::defaultroute::save_runtime_state(dir.path(), &runtime).unwrap();
        engine.reconverage_runtime().unwrap();
        let document = fs::read_to_string(dir.path().join("zebra-config.yaml")).unwrap();
        assert!(document.contains("- address: 198.51.100.1"), "{document}");
        assert!(!document.contains("203.0.113.1"), "{document}");
        assert_eq!(runner.calls_matching("apply --filename"), applies + 1);

        // Same overlay again: the merged document is
        // unchanged, so nothing is re-applied.
        engine.reconverage_runtime().unwrap();
        assert_eq!(runner.calls_matching("apply --filename"), applies + 1);
        // The applied record never moved.
        let applied = engine.applier().applied_state().unwrap().unwrap();
        assert_eq!(applied.requests, set);
    }

    // -- kernel forwarding table 199 (F62) ------------

    fn kernel_candidate_plan() -> EdgePlan {
        use crate::defaultroute::{DefaultRouteCandidate, DefaultRouteFamily, DefaultRouteOrigin};
        let candidate = |family, nexthop: &str, metric| DefaultRouteCandidate {
            family,
            origin: DefaultRouteOrigin::StaticWan,
            dev_id: "pci:0000:00:08.0".to_string(),
            nexthop: Some(nexthop.to_string()),
            interface: "wan0".to_string(),
            host_interface: Some("wan0".to_string()),
            metric,
            monitor_id: None,
            monitored: false,
        };
        EdgePlan {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::Kernel,
            default_routes: vec![
                candidate(DefaultRouteFamily::Ipv4, "192.0.2.1", 100),
                candidate(DefaultRouteFamily::Ipv6, "fe80::1", 200),
            ],
            forwarding_interfaces: vec!["lan0".to_string()],
            ..Default::default()
        }
    }

    fn kernel_target(dir: &Path, runner: SharedRunner) -> RealTarget {
        let mut cfg = cfg_for(dir);
        cfg.management_interface = Some("mgmt0".to_string());
        RealTarget::new(
            Box::new(runner),
            Box::new(FakeVppApiOps::default()),
            dir,
            cfg,
            ControlPlane::Frr,
            DataPlane::Kernel,
            None,
        )
        .unwrap()
    }

    #[test]
    fn absent_table_classifies_only_the_probed_marker() {
        // F62: both families' probed strings classify,
        // including the -json form's lone `[` stdout;
        // a success, and a generic does-not-exist from
        // another failure, do not.
        for family in ["ipv4", "ipv6"] {
            let output = CmdOutput {
                stdout: "[".to_string(),
                stderr: format!("Error: {family}: FIB table does not exist.\nDump terminated"),
                success: false,
            };
            assert!(absent_table(&output), "{family}");
        }
        assert!(!absent_table(&CmdOutput::ok("[]")));
        assert!(!absent_table(&CmdOutput::failed(
            "Error: ipv4: route does not exist."
        )));
        assert!(!absent_table(&CmdOutput::failed(
            "RTNETLINK answers: No such file or directory"
        )));
    }

    #[test]
    fn first_kernel_apply_creates_forwarding_table_199() {
        // F62 (tranche 25): table 199 does not exist
        // on the first kernel apply, in either family;
        // the read failure is the empty state and the
        // replaces/rules still land. The fake models
        // the probed absent shape until a replace
        // creates the table.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = kernel_target(dir.path(), runner.clone());
        target.apply_full(&kernel_candidate_plan()).unwrap();
        let calls: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        for want in [
            "ip -json route show table 199",
            "ip -6 -json route show table 199",
            "ip route replace 0.0.0.0/0 via 192.0.2.1 onlink dev wan0 table 199 metric 100",
            "ip -6 route replace ::/0 via fe80::1 onlink dev wan0 table 199 metric 200",
            "ip rule add pref 21000 iif lan0 lookup 199",
            "ip -6 rule add pref 21000 iif lan0 lookup 199",
        ] {
            assert!(calls.iter().any(|call| call == want), "{want} in {calls:?}");
        }
        // Second apply over the now-existing table
        // reads the modeled rows back and succeeds.
        target.apply_full(&kernel_candidate_plan()).unwrap();
    }

    #[test]
    fn other_forwarding_table_read_failure_fails_without_installing() {
        // F62: the absent tolerance is narrow — any
        // other failure of the same read fails the
        // apply by name, and no route or rule is
        // installed behind it.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "route show table 199",
            CmdOutput::failed("Error: ipv4: permission denied"),
        ))));
        let mut target = kernel_target(dir.path(), runner.clone());
        let err = target.apply_full(&kernel_candidate_plan()).unwrap_err();
        assert!(err.contains("ip route show forwarding table"), "{err}");
        assert_eq!(runner.calls_matching("route replace"), 0);
        assert_eq!(runner.calls_matching("rule add"), 0);
    }

    #[test]
    fn retract_only_apply_on_absent_forwarding_table_succeeds() {
        // F62: removing the last candidate after a
        // reboot (table 199 absent again) converges:
        // the absent read is the empty state, nothing
        // installs, and the ingress rules retract.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = kernel_target(dir.path(), runner.clone());
        let empty = EdgePlan {
            plane: ControlPlane::Frr,
            dataplane: DataPlane::Kernel,
            ..Default::default()
        };
        target
            .apply_full_replacing(&empty, &kernel_candidate_plan())
            .unwrap();
        assert_eq!(runner.calls_matching("route show table 199"), 2);
        assert_eq!(runner.calls_matching("route replace"), 0);
        assert_eq!(runner.calls_matching("rule add"), 0);
    }

    // -- zebra-rs apply/readback (F63) ----------------

    fn zebra_doc_plan() -> EdgePlan {
        EdgePlan {
            plane: ControlPlane::ZebraRs,
            dataplane: DataPlane::Kernel,
            system_config: vec![
                "system:".to_string(),
                "  ebpf:".to_string(),
                "    enabled: true".to_string(),
            ],
            routing_yaml: vec!["router:".to_string()],
            ..Default::default()
        }
    }

    #[test]
    fn zebra_apply_verifies_the_native_yaml_readback() {
        // F63: the readback is `vtyctl show "show
        // running-config yaml"` (the vtysh form is
        // brace syntax on 26.12.1 and 26.12.4 alike),
        // and the measured YAML section order
        // (router before system) verifies.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "show running-config yaml",
            CmdOutput::ok("router:\n  static:\n    ipv4:\n      route:\n      - prefix: 0.0.0.0/0\n        nexthop:\n        - address: 127.0.0.1\n          metric: 100\nsystem:\n  ebpf:\n    enabled: true\n"),
        ))));
        let mut cfg = cfg_for(dir.path());
        cfg.management_interface = Some("mgmt0".to_string());
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        target.apply_full(&zebra_doc_plan()).unwrap();
        let vtyctl_calls: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .filter(|call| call.contains("vtyctl"))
            .collect();
        assert_eq!(vtyctl_calls.len(), 2, "{vtyctl_calls:?}");
        assert!(
            vtyctl_calls[0].contains("apply --filename"),
            "{vtyctl_calls:?}"
        );
        assert!(
            vtyctl_calls[1].ends_with("show show running-config yaml"),
            "{vtyctl_calls:?}"
        );
    }

    #[test]
    fn zebra_error_reply_fails_even_with_a_complete_readback() {
        // F63: apply exits 0 with `error reply: ...`
        // on a rejected document; the rejection fails
        // the apply by name even though the readback
        // (the previous document) contains every
        // top-level line.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond(
                    "apply --filename",
                    CmdOutput::ok(
                        "error reply: line 19: router bgp afi-safi ipv4 redistribute: unknown key `kernel`\n",
                    ),
                )
                .respond(
                    "show running-config yaml",
                    CmdOutput::ok("system:\nrouter:\n"),
                ),
        )));
        let mut cfg = cfg_for(dir.path());
        cfg.management_interface = Some("mgmt0".to_string());
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let err = target.apply_full(&zebra_doc_plan()).unwrap_err();
        assert!(err.contains("error reply:"), "{err}");
        assert!(err.contains("unknown key `kernel`"), "{err}");
    }

    #[test]
    fn zebra_brace_form_readback_fails() {
        // F63: a brace-form readback contains none of
        // the YAML top-level lines and fails by name.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "show running-config yaml",
            CmdOutput::ok("system {\n  ebpf {\n    enabled true;\n  }\n}\nrouter {\n}\n"),
        ))));
        let mut cfg = cfg_for(dir.path());
        cfg.management_interface = Some("mgmt0".to_string());
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let err = target.apply_full(&zebra_doc_plan()).unwrap_err();
        assert!(err.contains("does not contain the applied line"), "{err}");
    }

    #[test]
    fn engine_first_sync_full_second_noop_then_smart_delta() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let engine = engine_with(dir.path(), runner.clone());
        let set = vec![iface("pci:0000:00:08.0", "10.0.0.1/24")];
        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Full);
        let after_first = runner.calls().len();
        assert!(after_first > 0);
        // The file record moved (store-last succeeded).
        assert!(dir.path().join("plan-current.txt").exists());

        let report = engine.sync(&set, false).unwrap();
        assert_eq!(report.mode, SyncMode::Noop);
        assert_eq!(
            runner.calls().len(),
            after_first,
            "a noop must not run any command"
        );

        let changed = vec![iface("pci:0000:00:08.0", "10.0.0.2/24")];
        let report = engine.sync(&changed, false).unwrap();
        assert_eq!(report.mode, SyncMode::Smart);
        assert!(runner.calls().len() > after_first);
    }

    #[test]
    fn engine_delta_failure_rolls_back_with_the_old_plans_commands() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let engine = engine_with(dir.path(), runner.clone());
        let set = vec![iface("pci:0000:00:08.0", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        let before = runner.calls().len();
        // The new address's commands fail; the old plan's
        // do not.
        runner.fail_on("address pci-0000-00-08-0 10.0.0.2");
        let changed = vec![iface("pci:0000:00:08.0", "10.0.0.2/24")];
        let err = engine.sync(&changed, false).unwrap_err();
        assert!(err.contains("previous plan restored"), "{err}");
        let rollback_calls = &runner.calls()[before..];
        assert!(
            rollback_calls
                .iter()
                .any(|(argv, _)| argv.join(" ").contains("10.0.0.1")),
            "rollback must re-issue the OLD plan's commands: {rollback_calls:?}"
        );
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert!(
            state.failed,
            "a rolled-back delta is recorded retryable (F5)"
        );
        assert_eq!(state.requests, set);
    }

    #[test]
    fn engine_total_failure_marks_the_state_failed() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let engine = engine_with(dir.path(), runner.clone());
        let set = vec![iface("pci:0000:00:08.0", "10.0.0.1/24")];
        engine.sync(&set, false).unwrap();
        // Every interface command fails now: delta,
        // rollback and the escalated full sync all fail.
        runner.fail_on("set interface");
        let changed = vec![iface("pci:0000:00:08.0", "10.0.0.2/24")];
        let err = engine.sync(&changed, false).unwrap_err();
        assert!(err.contains("full sync"), "{err}");
        let state = engine.applier().applied_state().unwrap().unwrap();
        assert!(state.failed, "a total failure persists failed:true");
    }

    // -- F5: retraction idempotence + nexthop safety --

    fn tunnel_plan() -> EdgePlan {
        EdgePlan {
            host_commands: vec![
                "ip link add fwvx1 type vxlan id 1 local 203.0.113.2 remote 198.51.100.2 dstport 4789".to_string(),
                "ip address add 10.100.0.2/31 dev fwvx1".to_string(),
                "ip link set dev fwvx1 mtu 1420".to_string(),
                "ip link set dev fwvx1 up".to_string(),
            ],
            frr_config: vec!["ip route 10.50.0.0/16 10.100.0.3 fwvx1".to_string()],
            vpp_cli: vec![
                "create loopback interface instance 0".to_string(),
                "set interface ip address loop0 10.100.0.2/31".to_string(),
                "set interface state loop0 up".to_string(),
                "lcp create loop0 host-if vpp0".to_string(),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn full_replacement_retracts_routes_before_devices_in_reverse_order() {
        // The tranche-1 tunnel-removal scenario: the FRR
        // route leaves before the tunnel device, and host
        // retraction runs in reverse construction order
        // (address before device).
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        target
            .apply_full_replacing(&EdgePlan::default(), &tunnel_plan())
            .unwrap();
        let calls: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        let pos = |needle: &str| {
            calls
                .iter()
                .position(|call| call.contains(needle))
                .unwrap_or_else(|| panic!("{needle} not in {calls:?}"))
        };
        assert!(
            pos("no ip route 10.50.0.0/16") < pos("ip link del fwvx1"),
            "route retracts before device delete: {calls:?}"
        );
        assert!(
            pos("ip address del 10.100.0.2/31 dev fwvx1") < pos("ip link del fwvx1"),
            "address retracts before device delete: {calls:?}"
        );
        assert!(calls.iter().any(|call| call.contains("lcp delete loop0")));
        assert!(calls
            .iter()
            .any(|call| call.contains("delete loopback interface intfc loop0")));
    }

    #[test]
    fn removing_absent_state_and_reapplying_present_state_are_success() {
        // Idempotence by intent: deletes of absent state
        // and adds of present state both succeed, so a
        // removal can run twice and a full sync can run
        // over partial state.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond(
                "ip address del 10.100",
                CmdOutput::failed("Cannot assign requested address"),
            )
            .respond("ip link del", CmdOutput::failed("Cannot find device"))
            .respond(
                "ip link set dev fwvx1 down",
                CmdOutput::failed("No such device"),
            )
            .respond(
                "ip address add",
                CmdOutput::failed("RTNETLINK answers: Address already assigned"),
            )
            .respond(
                "ip link add",
                CmdOutput::failed("RTNETLINK answers: File exists"),
            );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        // Remove, then remove again.
        target
            .apply_full_replacing(&EdgePlan::default(), &tunnel_plan())
            .unwrap();
        target
            .apply_full_replacing(&EdgePlan::default(), &tunnel_plan())
            .unwrap();
        // Re-apply over the (already present) state.
        target.apply_full(&tunnel_plan()).unwrap();
    }

    // -- F14: idempotence classification + nft safety --

    #[test]
    fn host_idempotence_classification_covers_the_live_shapes() {
        // The exact tranche-2 strings first (lowercase
        // IPv6, capitalised IPv4), then the sibling host
        // families, then the intent-gate negatives.
        let cases: &[(&[&str], &str, bool)] = &[
            (
                &["ip", "address", "add", "fd00:a::1/64", "dev", "p6-wan-a"],
                "Error: ipv6: address already assigned.",
                true,
            ),
            (
                &["ip", "address", "add", "10.10.1.1/30", "dev", "p6-wan-a"],
                "RTNETLINK answers: File exists",
                true,
            ),
            (
                &["ip", "address", "add", "10.10.1.1/30", "dev", "p6-wan-a"],
                "Error: ipv4: Address already assigned.",
                true,
            ),
            (
                &["ip", "address", "del", "fd00:a::1/64", "dev", "p6-wan-a"],
                "Error: ipv6: address not found.",
                true,
            ),
            (
                &["ip", "address", "del", "10.10.1.1/30", "dev", "p6-wan-a"],
                "Error: ipv4: Address not found.",
                true,
            ),
            (
                &["ip", "address", "del", "10.10.1.1/30", "dev", "p6-wan-a"],
                "Cannot assign requested address",
                true,
            ),
            (
                &["ip", "link", "add", "fwvx1", "type", "vxlan"],
                "RTNETLINK answers: File exists",
                true,
            ),
            (
                &["ip", "link", "del", "fwvx1"],
                "Cannot find device \"fwvx1\"",
                true,
            ),
            (&["ip", "tunnel", "del", "fwgre1"], "No such device", true),
            (
                &["ip", "tuntap", "del", "dev", "vpp-vpn1", "mode", "tun"],
                "Cannot find device",
                true,
            ),
            (
                &["ip", "route", "add", "192.168.60.0/24", "via", "10.0.0.2"],
                "RTNETLINK answers: File exists",
                true,
            ),
            (
                &["ip", "route", "del", "192.168.60.0/24", "via", "10.0.0.2"],
                "RTNETLINK answers: No such process",
                true,
            ),
            (
                &["ip", "rule", "add", "to", "10.50.0.0/16", "table", "200"],
                "RTNETLINK answers: File exists",
                true,
            ),
            (
                &["ip", "rule", "del", "to", "10.50.0.0/16", "table", "200"],
                "RTNETLINK answers: No such file or directory",
                true,
            ),
            (
                &["ip", "xfrm", "state", "add", "src", "10.0.0.1"],
                "RTNETLINK answers: File exists",
                true,
            ),
            (
                &["ip", "xfrm", "state", "delete", "src", "10.0.0.1"],
                "RTNETLINK answers: No such file or directory",
                true,
            ),
            (
                &["ip", "xfrm", "policy", "delete", "src", "10.0.0.1"],
                "RTNETLINK answers: No such file or directory",
                true,
            ),
            (
                &["nft", "delete", "table", "ip", "reflexion"],
                "Error: No such file or directory; did you mean table \
                 'reflexion' in table ip reflexion?",
                true,
            ),
            (
                &["nft", "flush", "table", "ip", "reflexion"],
                "Error: table ip reflexion does not exist",
                true,
            ),
            (
                &["tc", "qdisc", "del", "dev", "eth1", "root"],
                "Error: Cannot find specified qdisc on specified device.",
                true,
            ),
            // F31 (tranche 8, live): the root delete on
            // an interface with only the default
            // noqueue qdisc.
            (
                &["tc", "qdisc", "del", "dev", "p6-wan-a", "root"],
                "Error: Cannot delete qdisc with handle of zero.",
                true,
            ),
            (
                &["tc", "qdisc", "del", "dev", "eth1", "ingress"],
                "Error: Cannot find specified qdisc on specified device.",
                true,
            ),
            // F69: absent clsact answers the same
            // cannot-find shape (probed on iproute2
            // 6.1.0), and the ingress delete against
            // an installed clsact qdisc is refused by
            // name (tranche 28, live) — idempotent
            // only because teardown also attempts the
            // clsact delete that removes the occupant.
            // The clsact-named mirror classifies the
            // same way; teardown's ingress-first order
            // means it is not the shape a QoS tree
            // produces (its ingress delete succeeds
            // first, leaving the absent shape above).
            (
                &["tc", "qdisc", "del", "dev", "eth1", "clsact"],
                "Error: Cannot find specified qdisc on specified device.",
                true,
            ),
            (
                &["tc", "qdisc", "del", "dev", "p6-lan1", "ingress"],
                "Error: Invalid qdisc name: must match existing qdisc.",
                true,
            ),
            (
                &["tc", "qdisc", "del", "dev", "p6-lan1", "clsact"],
                "Error: Invalid qdisc name: must match existing qdisc.",
                true,
            ),
            (
                &["ip", "link", "set", "dev", "fwvx1", "down"],
                "Cannot find device",
                true,
            ),
            // Intent-gate negatives: the same words under
            // the opposite intent, a permission failure, a
            // sysctl unknown key and a read-only command
            // are all real failures.
            (
                &["ip", "address", "add", "fd00:a::1/64", "dev", "p6-wan-a"],
                "Error: ipv6: address not found.",
                false,
            ),
            (
                &["ip", "address", "del", "fd00:a::1/64", "dev", "p6-wan-a"],
                "RTNETLINK answers: File exists",
                false,
            ),
            (
                &["ip", "address", "add", "fd00:a::1/64", "dev", "p6-wan-a"],
                "RTNETLINK answers: Operation not permitted",
                false,
            ),
            (
                &["sysctl", "-w", "net.ipv4.ip_forward=1"],
                "sysctl: cannot stat /proc/sys/net/ipv4/ip_forward: \
                 No such file or directory",
                false,
            ),
            (&["ip", "rule", "show"], "File exists", false),
            (
                &[
                    "tc", "qdisc", "add", "dev", "eth1", "root", "handle", "1:", "htb",
                ],
                "Error: Cannot delete qdisc with handle of zero.",
                false,
            ),
            // F69 negatives: the kind-mismatch shape
            // tolerates nothing outside the exact
            // ingress/clsact teardown delete — not an
            // add, not a root delete (which names no
            // kind and must not leave an HTB tree
            // behind), not another family's delete.
            (
                &["tc", "qdisc", "add", "dev", "eth1", "clsact"],
                "Error: Invalid qdisc name: must match existing qdisc.",
                false,
            ),
            (
                &["tc", "qdisc", "del", "dev", "eth1", "root"],
                "Error: Invalid qdisc name: must match existing qdisc.",
                false,
            ),
            (
                &["ip", "link", "del", "eth1"],
                "Error: Invalid qdisc name: must match existing qdisc.",
                false,
            ),
            (
                &["ip", "link", "set", "dev", "fwvx1", "up"],
                "Cannot find device",
                false,
            ),
        ];
        for (argv, output, expected) in cases {
            assert_eq!(
                host_command_idempotent(argv, output),
                *expected,
                "{argv:?} / {output:?}"
            );
        }
    }

    fn dia_plan() -> EdgePlan {
        EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "ip address add 192.168.50.1/24 dev p6-lan1".to_string(),
                "ip address add fd00:50::1/64 dev p6-lan1".to_string(),
                "ip address add 10.10.1.1/30 dev p6-wan-a".to_string(),
                "ip address add fd00:a::1/64 dev p6-wan-a".to_string(),
                "nft add table ip reflexion".to_string(),
                "nft add chain ip reflexion forward { type filter hook forward priority 0 ; }"
                    .to_string(),
                "nft add rule ip reflexion forward accept".to_string(),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn dia_apply_apply_and_retract_retract_are_idempotent() {
        // The tranche-2 kernel DIA scenario: the second
        // apply (routes added to the set) failed on the
        // already-assigned IPv6 address, and cleanup
        // retraction failed on the absent addresses.
        // Both directions now converge twice.
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new()
            .respond(
                "ip address add fd00:",
                CmdOutput::failed("Error: ipv6: address already assigned."),
            )
            .respond(
                "ip address add",
                CmdOutput::failed("RTNETLINK answers: File exists"),
            )
            .respond(
                "ip address del fd00:",
                CmdOutput::failed("Error: ipv6: address not found."),
            )
            .respond(
                "ip address del",
                CmdOutput::failed("Error: ipv4: Address not found."),
            );
        let mut target = make_target(
            dir.path(),
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        target.apply_full(&dia_plan()).unwrap();
        target.apply_full(&dia_plan()).unwrap();
        target
            .apply_full_replacing(&EdgePlan::default(), &dia_plan())
            .unwrap();
        target
            .apply_full_replacing(&EdgePlan::default(), &dia_plan())
            .unwrap();
    }

    #[test]
    fn failed_retraction_leaves_the_previous_nft_table_in_place() {
        // F14: a retraction that genuinely fails must
        // not drop/rebuild the nft table on its way out
        // — the recorded previous plan stays
        // authoritative and its table stays installed.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "ip address del",
            CmdOutput::failed("RTNETLINK answers: Operation not permitted"),
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let previous = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "ip address add 192.168.50.1/24 dev p6-lan1".to_string(),
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion forward drop".to_string(),
            ],
            ..Default::default()
        };
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion forward accept".to_string(),
            ],
            ..Default::default()
        };
        let err = target
            .apply_full_replacing(&resulting, &previous)
            .unwrap_err();
        assert!(err.contains("retraction incomplete"), "{err}");
        assert!(err.contains("rebuild skipped"), "{err}");
        assert!(
            !runner
                .calls()
                .iter()
                .any(|(argv, _)| argv.first().map(String::as_str) == Some("nft")),
            "no nft command may run on a failed retraction: {:?}",
            runner.calls()
        );
    }

    #[test]
    fn failed_nft_rebuild_restores_the_previous_table() {
        // F14 + tranche 38: the rebuild is one atomic
        // `nft -f -` transaction, so a rejected script
        // leaves the previous table untouched in the
        // kernel; the restore re-asserts the previous
        // table in a second atomic transaction instead
        // of leaving no firewall.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().failing_first(
            "nft -f -",
            1,
            "Error: syntax error",
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let previous = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion forward drop".to_string(),
            ],
            ..Default::default()
        };
        let resulting = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion forward accept".to_string(),
            ],
            ..Default::default()
        };
        let err = target
            .apply_full_replacing(&resulting, &previous)
            .unwrap_err();
        assert!(err.contains("previous nft table restored"), "{err}");
        let nft_calls: Vec<(String, String)> = runner
            .calls()
            .iter()
            .filter(|(argv, _)| argv.first().map(String::as_str) == Some("nft"))
            .map(|(argv, stdin)| (argv.join(" "), stdin.clone().unwrap_or_default()))
            .collect();
        assert_eq!(nft_calls.len(), 2, "{nft_calls:?}");
        assert!(nft_calls.iter().all(|(argv, _)| argv == "nft -f -"));
        assert!(
            nft_calls[0]
                .1
                .contains("add rule ip reflexion forward accept"),
            "{nft_calls:?}"
        );
        assert!(
            nft_calls[1]
                .1
                .contains("add rule ip reflexion forward drop"),
            "{nft_calls:?}"
        );
    }

    #[test]
    fn nft_rebuild_script_is_one_atomic_replacement() {
        // Tranche 38: create-if-absent, delete and the
        // resulting lines in one script, so the kernel
        // never exposes an absent or partial table.
        let script = nft_rebuild_script(&[
            "nft add table ip reflexion".to_string(),
            "nft add chain ip reflexion forward { type filter hook forward priority 0 ; }"
                .to_string(),
            "nft add rule ip reflexion forward drop".to_string(),
        ])
        .unwrap();
        assert_eq!(
            script,
            "table ip reflexion\n\
             delete table ip reflexion\n\
             add table ip reflexion\n\
             add chain ip reflexion forward { type filter hook forward priority 0 ; }\n\
             add rule ip reflexion forward drop\n"
        );
        // Empty lines: atomic removal only.
        assert_eq!(
            nft_rebuild_script(&[]).unwrap(),
            "table ip reflexion\ndelete table ip reflexion\n"
        );
        // A non-nft line fails by name, never enters
        // the script.
        assert!(nft_rebuild_script(&["ip route add default dev eth0".to_string()]).is_err());
    }

    #[test]
    fn acl_retraction_detaches_before_delete() {
        // F83 (tranche 38): the plan renders ACL
        // definitions before their acl-apply lines, and
        // the single-pass retraction deleted each ACL
        // while still applied (-142 ACL_IN_USE_INBOUND
        // on every withdrawal). Every detach now runs
        // before any delete, and the delete runs once.
        struct SharedOps(Arc<Mutex<FakeVppApiOps>>);
        impl VppApiOps for SharedOps {
            fn acl_replace(&mut self, tag: &str, rules: &[AclRule]) -> Result<u32, String> {
                self.0.lock().unwrap().acl_replace(tag, rules)
            }
            fn acl_apply(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_apply(interface, tag)
            }
            fn acl_detach(&mut self, interface: &str, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_detach(interface, tag)
            }
            fn acl_delete(&mut self, tag: &str) -> Result<(), String> {
                self.0.lock().unwrap().acl_delete(tag)
            }
            fn nat44_interface_feature(&mut self, feature: &Nat44Feature) -> Result<(), String> {
                self.0.lock().unwrap().nat44_interface_feature(feature)
            }
            fn nat44_static_mapping(&mut self, mapping: &Nat44Mapping) -> Result<(), String> {
                self.0.lock().unwrap().nat44_static_mapping(mapping)
            }
            fn ikev2(&mut self, op: &Ikev2Op) -> Result<(), String> {
                self.0.lock().unwrap().ikev2(op)
            }
            fn vrrp_vr(&mut self, vr: &VrrpVr) -> Result<(), String> {
                self.0.lock().unwrap().vrrp_vr(vr)
            }
            fn lan_nat_converge(
                &mut self,
                rules: &[LanNatRule],
                loopback: Option<&str>,
            ) -> Result<(), String> {
                self.0.lock().unwrap().lan_nat_converge(rules, loopback)
            }
            fn qos_converge(
                &mut self,
                traffic_map: &[(String, String, String)],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0.lock().unwrap().qos_converge(traffic_map, policies)
            }
            fn appid_converge(
                &mut self,
                apps: &[AppIdApp],
                attaches: &[String],
                policies: &[QosPolicyIface],
            ) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .appid_converge(apps, attaches, policies)
            }
            fn sw_interface_dump(&mut self) -> Result<Vec<(u32, String)>, String> {
                self.0.lock().unwrap().sw_interface_dump()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let ops = Arc::new(Mutex::new(FakeVppApiOps::default()));
        let mut target = make_target(
            dir.path(),
            boxed(FakeRunner::new()),
            Box::new(SharedOps(ops.clone())),
            DataPlane::VppAfXdp,
        );
        // Generation order: definition, then applies on
        // two interfaces.
        let previous = EdgePlan {
            vpp_api: vec![
                "acl fw-pf1 permit src any sport any dst any proto 6 dport 5201-5201".to_string(),
                "acl-apply GigabitEthernet0/8/0 input fw-pf1".to_string(),
                "acl-apply GigabitEthernet0/9/0 input fw-pf1".to_string(),
            ],
            ..Default::default()
        };
        target
            .apply_full_replacing(&EdgePlan::default(), &previous)
            .unwrap();
        let calls = ops.lock().unwrap().calls.clone();
        let acl_calls: Vec<&String> = calls
            .iter()
            .filter(|call| call.starts_with("acl_"))
            .collect();
        assert_eq!(
            acl_calls,
            [
                "acl_detach GigabitEthernet0/8/0 fw-pf1",
                "acl_detach GigabitEthernet0/9/0 fw-pf1",
                "acl_delete fw-pf1",
            ],
            "{calls:?}"
        );
    }

    #[test]
    fn failed_tc_rebuild_leaves_the_nft_table_untouched() {
        // F14 ordering: tc rebuilds before nft, so a tc
        // failure (previous tree restored) never reaches
        // the table drop.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::failing(
            "tc class add dev eth1 parent 1:1 classid 1:14 htb rate 30000kbit",
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = |rate: u64| {
            EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "tc qdisc add dev eth1 root handle 1: htb default 14".to_string(),
                format!(
                    "tc class add dev eth1 parent 1:1 classid 1:14 htb rate {rate}kbit ceil 100000kbit prio 4"
                ),
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion forward accept".to_string(),
            ],
            ..Default::default()
        }
        };
        let err = target
            .apply_full_replacing(&plan(30000), &plan(20000))
            .unwrap_err();
        assert!(err.contains("previous tc tree restored"), "{err}");
        assert!(
            !runner
                .calls()
                .iter()
                .any(|(argv, _)| argv.first().map(String::as_str) == Some("nft")),
            "nft must not be touched when tc fails: {:?}",
            runner.calls()
        );
    }

    #[test]
    fn route_resolving_via_management_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new().respond(
            "ip route get 192.0.2.1",
            CmdOutput {
                stdout: "192.0.2.1 via 10.0.0.1 dev mgmt0 src 10.0.0.2\n".to_string(),
                stderr: String::new(),
                success: true,
            },
        );
        let cfg = TargetConfig {
            management_interface: Some("mgmt0".to_string()),
            ..cfg_for(dir.path())
        };
        let mut target = RealTarget::new(
            boxed(runner),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::Frr,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let plan = EdgePlan {
            frr_config: vec!["ip route 10.60.0.0/16 192.0.2.1".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("management interface mgmt0"), "{err}");
        // A route bound to the management interface is
        // refused outright, without a resolution query.
        let plan = EdgePlan {
            frr_config: vec!["ip route 10.60.0.0/16 192.0.2.1 mgmt0".to_string()],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("bound to the management interface"), "{err}");
    }

    #[test]
    fn forwarding_sysctls_record_and_restore_the_prior_value() {
        // F3 ownership: the agent sets forwarding while
        // the plan requires it and restores exactly what
        // it found — an operator baseline of 1 survives
        // retraction, a baseline of 0 is restored.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(
            FakeRunner::new()
                .respond("sysctl -n net.ipv4.ip_forward", CmdOutput::ok("0\n"))
                .respond(
                    "sysctl -n net.ipv6.conf.all.forwarding",
                    CmdOutput::ok("1\n"),
                ),
        )));
        let mut target = make_target(
            dir.path(),
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "sysctl -w net.ipv4.ip_forward=1".to_string(),
                "sysctl -w net.ipv6.conf.all.forwarding=1".to_string(),
                "ip address add 192.168.50.1/24 dev lan0".to_string(),
                "nft add table ip reflexion".to_string(),
                "nft add chain ip reflexion postrouting { type nat hook postrouting priority 100 ; }"
                    .to_string(),
                "nft add rule ip reflexion postrouting oifname \"wan0\" ip saddr 192.168.50.0/24 masquerade"
                    .to_string(),
            ],
            ..Default::default()
        };
        target.apply_full(&plan).unwrap();
        // Re-apply is idempotent and does not re-read or
        // overwrite the recorded priors.
        target.apply_full(&plan).unwrap();
        let joined: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        assert_eq!(
            joined
                .iter()
                .filter(|c| c.as_str() == "sysctl -n net.ipv4.ip_forward")
                .count(),
            1,
            "{joined:?}"
        );
        assert!(dir.path().join("forwarding-prior.json").exists());

        // Retracting the whole plan restores the priors.
        target
            .apply_full_replacing(&EdgePlan::default(), &plan)
            .unwrap();
        let joined: Vec<String> = runner
            .calls()
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect();
        assert!(
            joined
                .iter()
                .any(|c| c == "sysctl -w net.ipv4.ip_forward=0"),
            "{joined:?}"
        );
        assert!(
            joined
                .iter()
                .any(|c| c == "sysctl -w net.ipv6.conf.all.forwarding=1"),
            "{joined:?}"
        );
        assert!(!dir.path().join("forwarding-prior.json").exists());
        // Retracting again is success (absent state).
        target
            .apply_full_replacing(&EdgePlan::default(), &plan)
            .unwrap();
    }

    #[test]
    fn masquerade_bound_to_management_is_refused() {
        // F4 safety: outbound NAT on the management
        // interface never runs.
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let cfg = TargetConfig {
            management_interface: Some("mgmt0".to_string()),
            ..cfg_for(dir.path())
        };
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg,
            ControlPlane::Frr,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let plan = EdgePlan {
            dataplane: DataPlane::Kernel,
            host_commands: vec![
                "nft add table ip reflexion".to_string(),
                "nft add rule ip reflexion postrouting oifname \"mgmt0\" ip saddr 192.168.50.0/24 masquerade"
                    .to_string(),
            ],
            ..Default::default()
        };
        let err = target.apply_full(&plan).unwrap_err();
        assert!(err.contains("management interface mgmt0"), "{err}");
        assert!(
            !runner
                .calls()
                .iter()
                .any(|(argv, _)| argv.first().map(String::as_str) == Some("nft")),
            "no nft command may run"
        );
    }

    #[test]
    fn management_interface_is_detected_and_persisted() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner(Arc::new(Mutex::new(FakeRunner::new().respond(
            "ip route show default",
            CmdOutput {
                stdout: "default via 203.0.113.1 dev wan0 proto static\ndefault via 10.0.0.1 dev mgmt0 proto dhcp metric 100\n".to_string(),
                stderr: String::new(),
                success: true,
            },
        ))));
        let mut target = make_target(
            dir.path(),
            Box::new(runner),
            Box::new(FakeVppApiOps::default()),
            DataPlane::Kernel,
        );
        // wan0 is a plan interface; mgmt0 is not.
        let plan = EdgePlan {
            host_commands: vec!["ip address add 203.0.113.2/30 dev wan0".to_string()],
            ..Default::default()
        };
        let detected = target.management_interface(&plan, &EdgePlan::default());
        assert_eq!(detected.as_deref(), Some("mgmt0"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("management-interface.txt"))
                .unwrap()
                .trim(),
            "mgmt0"
        );
    }

    #[test]
    fn zebra_empty_document_retracts_the_previous_one() {
        let dir = tempfile::tempdir().unwrap();
        let runner = SharedRunner::default();
        let mut target = RealTarget::new(
            Box::new(runner.clone()),
            Box::new(FakeVppApiOps::default()),
            dir.path(),
            cfg_for(dir.path()),
            ControlPlane::ZebraRs,
            DataPlane::Kernel,
            None,
        )
        .unwrap();
        let previous = EdgePlan {
            plane: ControlPlane::ZebraRs,
            routing_yaml: vec!["router:".to_string()],
            ..Default::default()
        };
        let empty = EdgePlan {
            plane: ControlPlane::ZebraRs,
            ..Default::default()
        };
        target.apply_full_replacing(&empty, &previous).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("zebra-config.yaml")).unwrap(),
            "{}\n"
        );
        assert!(runner.calls_matching("vtyctl apply") >= 1);
    }
}
