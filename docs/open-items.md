# reflexion open items

Consolidated register of everything in reflexion that is deferred,
undecided, unimplemented, intentionally different from the original
flexiWAN surface, or implemented but not yet validated where it
matters. This document is the single list to work from; older
documents and the maintainer journal (`PLAN.md`, outside this
repository) mention many of these items in passing, and several of
those mentions are stale.

Compiled: 2026-12-05, from `PLAN.md` (all sections including the
2026-12-05 appendices), this repository's docs (`architecture.md`,
`internal-design.md` including the section 4 fwagent CLI parity
table, `user-guide.md`, `LICENSING.md`, the Phase 5 design and
multilink design documents, `golden-master-decisions.md`), source
markers (`TODO`/`FIXME`/`unimplemented`/`not supported`/`deferred`/
`placeholder`) in the first-party sources, and a page-by-page walk
of the flexiWAN 6.5.1 documentation (see "Documentation-walk
findings" integrated into the areas below; the walk's coverage
table lives in the separate reflexion documentation site
repository).

How to read an entry:

- **Missing / deferred / undecided / validation pending** is stated
  in the entry itself; entries flagged `intentional-deviation` are
  conscious, documented differences from the original, kept here so
  parity audits do not rediscover them as surprises.
- **Why deferred** records the reason at the time; **What unblocks
  it** is the smallest next step that closes the item.
- Confidence `needs coordinator check` means the evidence is
  ambiguous or split between sources; those entries say what to
  check. Do not act on them blindly.

Counts (2026-12-05; updated 2026-12-07): Backend 3, Frontend 3,
Agent 7, Edge and dataplane 13, Multilink 5, Deployment and
operations 8, Project/process and licensing 4 — 43 open entries,
plus a resolved appendix. Patch 45 (2026-12-07) narrowed ED-03 to
the QoS decision only (its LAN-NAT half is resolved — see the
appendix); the entry count is unchanged because ED-03 stays open
for QoS. Patch 46 (2026-12-08) then recorded the ED-03
investigation and a recommended coping strategy in phase5-design
§11.8; ED-03 now waits only on the maintainer's confirmation of
that strategy (count unchanged). Patch 47 (2026-12-08) lands the
QoS half of that strategy — the maintainer confirmed both §11.8
recommendations — so ED-03 now waits only on the anti-replay
window line (patch 48); the count is still unchanged. The item that gates almost everything else on the
edge side was **ED-01** (no generic real PlanTarget), resolved by
patch 39 — what remains on the edge side is its live execution on
the VM, **ED-02**.

---

## Backend

### BE-01 — Live captcha verification against a key-configured backend never performed
- Missing: End-to-end Turnstile check with real `CAPTCHA_KEY` + site key set. Code exists
  (frontend widget + backend `captcha.rs` verification, fail-closed).
- Evidence: PLAN §5.16 — "live captcha verification (against a Backend configured with CAPTCHA_KEY and a site key) has not been performed; to be done when the environment is rebuilt"; verify-full `backend/src/captcha.rs`, `docs/golden-master-decisions.md` item 20.
- Why deferred: Needed a rebuilt environment with real keys; local work used `CAPTCHA_ENFORCED=false`.
- Unblocks: A backend instance configured with a Turnstile key pair + one login/register run.
- Confidence: high.

### BE-03 — No generated-OpenAPI / CI diff of the Rust backend against the golden master
- Missing: PLAN §6 step 2 proposed utoipa-generated OpenAPI diffed in CI against the golden master.
  No such generation/diff was found; compatibility is instead held by `tests/contract.rs` + `tests/agent_e2e.rs`.
- Evidence: PLAN §6 "the Rust side generates an OpenAPI (with utoipa or similar) and detects diffs against the golden master in CI"; `docs/internal-design.md` §1 lists contract tests, no OpenAPI generation.
- Why deferred: Contract-test route was chosen in practice during Phase 3; generation route never landed.
- Unblocks: Decision to either implement the diff or formally drop §6 step 2.
- Confidence: needs coordinator check (absence-of-evidence finding).

### BE-05 — SQLite standalone form: IMPLEMENTED, but no packaged/operational deployment for it
- Missing: Not the code — the store is dual-backend (`PgPool`/`SqlitePool`, default
  `sqlite://reflexion.db`, bundled libsqlite3) and contract+E2E tests pass on both.
  What is missing is any operational validation of the standalone form (the deployment
  packaging half was OP-02, resolved by patch 41 — the playbook exists but has no live
  run yet) and any scale/statistics-ingest validation under the
  single-writer constraint noted in PLAN §5.1.
- Evidence: PLAN §5.1 design constraints + §5.17/§5.28 (SQLite tests all passing);
  `docs/user-guide.md` §1.1 store selection; `backend/src/store.rs`.
- Why deferred: Design constraints were applied from Phase 1; operational proof was never a Phase gate.
- Unblocks: A standalone install actually being deployed/operated.
- Confidence: high on implementation status; needs coordinator check on whether operational validation is wanted.

---


## Frontend

### FE-01 — Mobile target deferred (platform shell separation only)
- Missing: Dioxus mobile (iOS/Android) build/target. Initial targets are Web + desktop (WebView shell) only.
- Evidence: PLAN §0 item 9 "mobile comes later", §3.1 "mobile is out of the initial scope… only the shell separation is preserved", §4 Phase 2.
- Why deferred: Explicit user decision 2026-11-27; web+desktop first.
- Unblocks: User re-prioritising mobile; shell separation is already kept.
- Confidence: high.

### FE-02 — Rich per-field editors for loosely-typed collections not implemented
- Missing: Path-selection/QoS/firewall policies, IPsec peers, app identifications, VRRP groups,
  jobs, app store, invoices are shown as named collections with raw-JSON detail only.
- Evidence: `docs/user-guide.md` §5.3 "rich per-field editors for those are not implemented"; `docs/internal-design.md` §3 (second tier is "a deliberate staging choice"); `docs/user-guide.md` §4.
- Why deferred: Deliberate staging; golden master is the authoritative shape for those resources.
- Unblocks: Operator need / a frontend-polish phase.
- Confidence: high.

### FE-05 — Management dashboards parity: only summary counters exist
- Missing: The original's dashboards (network connectivity view, world map, traffic PPS/BPS dashboards) have no reflexion equivalent. The frontend has an organization summary with counters, and the backend computes per-device/aggregate rx/tx bps/pps series from stored statistics, but no dashboard screens present them.
- Evidence: flexiWAN docs walk, Management > Dashboards (Network Connectivity; World Map; Traffic PPS/BPS); `frontend/src/app.rs` View set (Summary is counters); `backend/src/resources.rs` organization summary; `backend/src/generic.rs` bps/pps aggregation exists server-side.
- Why deferred: Phase 2/3 prioritised the resource surface over presentation dashboards.
- Unblocks: A frontend slice for statistics dashboards (the server-side aggregation already exists); a world map additionally needs device coordinates presentation (the `coords` device sub-resource exists).
- Confidence: high.

## Agent

### AG-03 — Agent UI: System Checker has no auto-fix
- Missing: Checker is read-only PASS/WARN/FAIL with advice text; the original flexiEdge checker could fix.
- Evidence: `docs/internal-design.md` §4 `ui.rs` — "System Checker at `/checker` (read-only; no auto-fix, unlike the original)"; PLAN patch-17 and patch-18 residuals both list "automatic repair (auto-fix)".
- Why deferred: Explicitly scoped out of patches 17/18.
- Unblocks: A UI follow-up slice defining which checks are safely auto-fixable.
- Confidence: high.

### AG-04 — Agent UI: no TLS (plain HTTP only)
- Missing: The `:8080` setup UI speaks plain HTTP; safety relies on loopback-only bind when no
  password is set, login+session cookie when one is, and "trusted management segment" positioning.
- Evidence: `docs/internal-design.md` §4 `ui.rs` — "Plain HTTP only; TLS is out of scope for a setup tool on the management segment"; `docs/user-guide.md` §3.1; PLAN patch-17/18 residuals "TLS".
- Why deferred: Conscious scope decision for a setup tool, repeatedly re-listed as residual.
- Unblocks: A requirement to expose the UI beyond a trusted segment.
- Confidence: high.

### AG-05 — fwagent `configure` tree not implemented (intentional-deviation)
- Missing: `configure router interfaces create/delete`, `configure router span create/delete`,
  `configure pppoe interfaces create/delete`, `configure jobs update …` — all report
  "not supported" with reasons. `configure agent connection recovery stop` reports "not applicable".
- Evidence: `docs/internal-design.md` §4 parity table (last rows); `edge/agent/src/cli.rs` (~1477–1494) "not supported: …" handlers; PLAN patch-19 "the approach of not implementing the configure tree live and stating the reasons instead".
- Why deferred: Deliberate — interfaces/spans are owned by the sync engine's declarative translation; a second imperative writer would fight it. No PPPoE subsystem, no local jobs DB exist.
- Unblocks: Nothing short of reversing that design decision. Listed so parity audits don't rediscover it.
- Confidence: high.

### AG-06 — Missing subsystems vs the original: applications, LTE/WiFi ownership, connection-recovery watchdog (intentional-deviation)
- Missing: No container add-on ("applications") subsystem (so `start/stop -a` are no-ops, `show --database applications` reports nonexistent, `add-application` verb → `EdgeError::Unsupported`),
  no LTE/WiFi ownership, no connection-recovery netplan watchdog.
- Evidence: `docs/internal-design.md` §4 "Missing subsystems…"; parity rows for `start -a`, `show --watchdog connection`; `edge/agent/src/edge.rs` test asserting `Unsupported("add-application")`.
- Why deferred: Subsystems not ported; options are accepted and reported not-applicable rather than silently ignored.
- Unblocks: A product requirement for add-on apps / modem ownership / watchdog recovery.
- Confidence: high.

### AG-07 — `cli` command is offline-only; `daemon -c/-d` configs accepted but not read; dump breadth not replicated
- Missing: (a) `reflexion-agent cli … inject_requests` translates/validates but applies nothing to a
  running daemon (no Pyro RPC exists); `-t` templates are JSON, not the original's YAML.
  (b) `daemon -c/-d` flags are "accepted and noted, not read".
  (c) `dump` does not replicate the original's ~100-probe breadth or the keep-last-3 retention.
- Evidence: `docs/internal-design.md` §4 parity table rows `cli`, `daemon`, `dump`.
- Why deferred: No-RPC architecture decision (state-dir + stop-flag + systemd instead).
- Unblocks: Only an operator requirement for live-daemon injection / full fwdump parity.
- Confidence: high.

### AG-08 — LTE / Linux-owned device types are notes-only in the translator
- Missing: `add-interface` with LTE/WiFi (Linux-owned) deviceType, and `add-lte`, produce plan
  `notes` ("deferred to a later slice" / "modem is configured on the host by the applier") — but
  no applier currently performs that host configuration (the generic real target exists since patch 39 / ED-01, but modem configuration is not one of its sections).
- Evidence: `edge/agent/src/edge.rs:494` "deviceType {device_type} is Linux-owned; deferred to a later slice"; `edge.rs` `add_lte` note (~3156); module doc "notes: decisions… (deferred device types, DHCP direction, lifecycle verbs)".
- Why deferred: LTE/WiFi stay kernel-owned by design (tap to VPP); host-side modem config was left to a future applier.
- Unblocks: Modem tooling decisions, now that the real PlanTarget exists (ED-01, patch 39).
- Confidence: high.

---


### AG-09 — Live device-read verbs: the host-collectable half is implemented; traces, zebra-rs BGP and modem-present reads remain
- Implemented (patch 38): `get-device-os-routes` returns the host's `ip -json route show` tables (v4 + v6, entries passed through; any failure degrades to `[]`). `get-device-logs` reads the journal for the whitelisted filters (`fwagent` → reflexion-agent, `agentui` → reflexion-agent-ui, `vpp` → vpp, `ospf` → frr, `syslog`/`all` → unfiltered journal; `lines` parsed from its string form, default 100, clamped to 500) and answers an error for filters with no collector (`dhcp`, `hostapd`, `application_ids`, `application`, …) so the backend emits its filter-specific failure instead of a fake empty success. `get-bgp-status` passes `vtysh -c "show bgp summary json"` through on the FRR plane (vtysh absent/failing/malformed → `{}`). `reset-lte` / `modify-lte-pin` now fail with "no LTE modem on this device" instead of fake success shapes. Collectors live in `edge/agent/src/sysinfo.rs` (pure parsers + thin `Command` runners, all fast and bounded — the channel handler is synchronous).
- Still missing: (1) `get-device-packet-traces` on a VPP dataplane — the verb now answers `err("packet traces not implemented")` there (non-VPP planes keep `[]`); a real implementation needs a live-VPP-verified trace add/show/clear sequence (node names unverified) and an async/out-of-band collection design, because the trace wait cannot run inside the synchronous channel handler. (2) `get-bgp-status` on the zebra-rs plane — still `{}`; no verified vtyctl show-bgp surface exists in this repository, and none will be fabricated. (3) The LTE/WiFi verbs on modem-present hosts: `get-lte-info` / `get-wifi-info` keep the empty shapes (byte-identical to the backend's own no-modem defaults, and truthful on modem-less hosts); real answers belong with the AG-08 modem tooling.
- Evidence: `edge/agent/src/sysinfo.rs` live-read collectors and their parser tests; `edge/agent/src/client.rs` dispatch and the rewritten `runtime_reads_answer_the_empty_shapes` handler test; `backend/src/generic.rs` device sub-resource routes (`device_logs`, `device_traces`, …).
- Why deferred: Phase 3 closed the *backend* side of these operations against the fork's shapes; the agent-side collection was left as stubs. Patch 38 closed the half that is collectable from the host today; the remainder each waits on something outside the agent (a live VPP, a zebra-rs surface, modem hardware/tooling).
- Unblocks: For traces, a Phase 6 live-VPP session to verify the trace sequence plus an out-of-band collection design; for zebra-rs BGP, a verified vtyctl show-bgp surface (Phase 6); for LTE/WiFi, the AG-08 modem tooling decision.
- Confidence: high.

## Edge and dataplane

### ED-02 — Real-traffic / real-VM validation (Phase 6) — the umbrella open item ★ core item
- Missing, as sub-items (all need a real VM/hardware, most need a LAN peer the current VM lacks —
  its LAN NIC is an internal network with no counterpart, link down):
  - ED-02a End-to-end traffic through the edge (forwarding, NAT, tunnels) — never observed.
  - ED-02b Multilink under traffic: per-packet counters moving, enforcement direction, fallback
    under traffic, quality-driven re-selection, carrier-down failover. Sandbox traffic injection
    was blocked (tap `TUNSETIFF` not permitted; packet-generator stream syntax rejected on both
    26.06 and 27.02), so only ml-core unit tests + live control plane were verified.
  - ED-02c DPDK PMD binding: `dpdk_mode=vm-nic` (vfio-pci whitelist) on a real/VM NIC.
  - ED-02d FRR live application: generated FRR text applied via vtysh to a *running* FRR and read
    back (in-sandbox only `vtysh -C` syntax acceptance was reached; daemons couldn't run under
    the sandbox's capability limits).
  - ED-02e `FRR_NAME_PREFIX` on hardware: the constant `"flexiwan"` (from the original's
    `frr.config_prefix`) is assumed, not confirmed on a real device.
  - ED-02f zebra-rs YAML live readback beyond a static route (OSPF/BGP/prefix/policy YAML —
    see ED-04).
  - ED-02g zebra-rs apt repository end-to-end via `apt` on a real VM (see ED-05).
  - ED-02h Edge Ansible full run + generated-plan VPP CLI syntax check on a real 26.04 VM —
    partially overtaken by the 2026-12-05 first VM run (playbook ran, bugs 15/16 found/fixed,
    backend+agent+apply path verified), but the verify-full docs still carry the pre-run status
    (see Appendix note) and the dataplane-traffic parts above remain undone.
- Evidence: `README.md` Project status — "What remains is Phase 6: verification on real hardware / a real VM — actual traffic through the multilink node, DPDK on physical NICs, the Edge Ansible run end to end"; `docs/user-guide.md` §5.3; phase5-design §9/§10; PLAN §5.38 "verification on real hardware is Phase 6", §5.52 (FRR vtysh cross-check not performed), multilink D3/D4 notes (traffic injection blocked; "leftovers handed to real hardware: forwarding and counter verification under real traffic, real-NIC/DPDK forwarding, real traffic over tunnel loopbacks, failover on carrier down").
- Why deferred: Sandbox cannot do tap/DPDK/real-NIC traffic; the user's VM work only started 2026-12-05 and its LAN segment has no peer yet.
- Unblocks: A LAN peer (second VM/host on the internal network), `vm-nic` PCI passthrough config, and Phase 6 run time.
- Confidence: high for a–g; ED-02h = needs coordinator check (how much of the 2026-12-05 run closes it).

### ED-03 — QoS resolved in degraded form (patch 47); only the IKEv2 anti-replay window CLI line remains (nat44/ikev2/vrrp built; LAN-NAT resolved by reflexion's own plugin, patch 45)
- Resolved majority (patch 43, 2026-12-07): the generated-client slice for the `nat44`,
  `ikev2` and `vrrp` families is built in `edge/agent/src/vppgen.rs` — typed body builders
  transcribed from the pinned VPP's `.api.json` (message CRCs recorded in the module doc),
  following the shape patch 39 established for the ACL family (the vendored api-gen generates
  plugin-side types, not client encoders, so generation is by hand, byte-fixture-tested).
  `ProdVppApiOps` now executes: `nat44_interface_add_del_feature` (in = NAT_IS_INSIDE,
  out = NAT_IS_OUTSIDE), `nat44_add_del_static_mapping` (port-forward form STATIC; the
  address-only 1:1 form STATIC|ADDR_ONLY; `ENTRY_ALREADY_EXISTS` tolerated for convergent
  re-apply), the IKEv2 profile set (add/del, auth — shared-key, or RSA with the original's
  remote-certificate path rule — id with the original's type table, traffic selectors with
  the original's defaults, tunnel interface, responder for the `gateway` line, IKE/ESP
  transforms with the original's algorithm tables, child-SA lifetime with the original's
  jitter/handover constants, initiate), and VRRP (`vrrp_vr_add_del` then
  `vrrp_vr_start_stop`, the original's sequence). Plans using those verbs no longer fail
  with "pending ED-03". Three IKEv2 plan settings are fork-only messages with no upstream
  binary-API counterpart (`ikev2_profile_replay_check_update`, `ikev2_set_ike_lifetime`,
  `ikev2_set_pfs`): they are accepted with a loud journal note rather than failing every
  IKEv2 tunnel over them; what upstream does instead differs per setting and was pinned
  down in the patch-46 investigation (design §11.8, summarised under Missing below).
  Unit-verified only
  (byte fixtures + grammar/table tests); live execution on a real VPP remains ED-02.
- LAN-NAT half resolved (patch 45, 2026-12-07): the maintainer chose the plugin route —
  neither an approximation on upstream nat44 nor a VPP patch. LAN NAT 1:1 is implemented
  by reflexion's own VPP plugin `edge/vpp-plugin-lannat/` (AGPL-3.0-or-later, the
  multilink plugin's model): a `reflexion-lannat` node on the ip4-unicast arc after
  `acl-plugin-in-ip4-fa` and before `ip4-lookup` (the original's ordering), with the
  plugin holding the (src, dst) prefix-pair → action table internally. The fork's
  encoding could not be reproduced — upstream's `acl_rule` has no `user_value` field to
  carry the action index — so matching is done inside the plugin from the configured
  prefix pairs, while the fork's semantics are kept exactly (two actions per rule,
  forward/return; the return action's prefix lengths taken from the action side, the
  fork's quirk included). The plugin API mirrors the fork's two messages in reflexion's
  namespace (`reflexion_lannat_action_add_del`,
  `reflexion_lannat_attach_detach_match_acls`) plus dump pairs; the agent converges it
  from the plan (`vppgen` encoders + `realtarget` `lan_nat_converge`, dump-truth
  convergence, policy removal = converge to empty). Verified: warning-free builds against
  both pinned trees (26.06 / 27.02) and a live smoke on the extracted VPP (plugin load,
  API answers, configure → dump readback byte-equal, detach + clear-all converging to
  empty, feature-arc order measured on 27.02). Packet-level traffic verification remains
  Phase 6 (ED-02). See the appendix row.
- Missing (what remains): the anti-replay window CLI line (patch 48). The
  maintainer confirmed both coping strategies recorded in phase5-design
  §11.8 (patch 46, 2026-12-08) on 2026-12-08, and patch 47 (2026-12-08)
  implemented the QoS half; what remains is the converter emitting
  `set ikev2 profile <name> anti-replay-window 512` after the profile's
  binary-API creation. The §11.8 investigation itself, against the pinned
  upstream source (FDio/vpp `84d995637c1db026c7095730933af8dbe27263f2`,
  the pin's own commit), stands as recorded; findings, per gap:
  - **IKEv2 replay-check is not actually lost.** Upstream IKE child SAs always carry
    anti-replay (`ikev2.c:2665` sets `IPSEC_SA_FLAG_USE_ANTI_REPLAY` unconditionally;
    `ipsec_sa.c:900-904` gives a window of 64 unless the profile's window is larger).
    The original's window 448 is not expressible (upstream windows are powers of two)
    and its setter is CLI-only (`set ikev2 profile … anti-replay-window`, `ikev2.c:5400`,
    `ikev2_cli.c:581` — no binary-API message). Coping: keep warn-and-accept; the
    converter emits the window (512) as a `vpp_cli` line ordered after the profile's
    binary-API creation (patch 48).
  - **IKEv2 IKE SA lifetime is genuinely absent upstream** — no profile field, no
    API/CLI/startup-config setter (the profile's only lifetime is the child SA's,
    `ikev2.c:5378`), and upstream never initiates IKE SA rekey (its expiry scan covers
    child SAs only, `ikev2.c:6080`). Coping: warn-and-accept with the upstream behaviour
    named (IKE rekey timing is the peer's).
  - **IKEv2 PFS cannot be initiated, but is honoured when the peer initiates it.** The
    profile's ESP transform set has no DH field (`ikev2_set_profile_esp_transforms`,
    `ikev2.c:5282`; the initiator proposal builder adds a DH transform only for IKE,
    `ikev2.c:4674`, and child proposals are built from that transform set, `ikev2.c:5558`),
    so there is **no transform-set equivalent** for the original's `ikev2_set_pfs` — the
    earlier hope that PFS might be expressible through the transforms the agent already
    sends does not hold. As responder, upstream accepts an optional DH transform in ESP
    proposals (`ikev2.c:260-264`) and performs the KE exchange on rekey
    (`ikev2_process_create_child_sa_rekey`, `ikev2.c:1605, 1621, 1645`). Coping:
    warn-and-accept with the narrowed wording. Patch 46 also corrected the agent's
    replay-check and PFS journal notes, which previously implied the protections were
    simply absent.
  - **QoS: roughly two thirds of the surface is reproducible; the scheduler is not.**
    Classification (traffic-map), DSCP rewrite and inbound importance policing map onto
    upstream primitives present in the pinned tree. As implemented (patch 47): the
    egress classification map (`qos_egress_map_update`) + per-interface marking
    (`qos_mark_enable_disable`) carry class×importance → DSCP, and the inbound
    policers are `policer_add_del` wired with `policer_input`; `qos_record` is
    deliberately not enabled (it would feed recorded DSCP values into the map as
    (class, importance) indices — the original does not enable it either). One
    precision fix from patch 47: `policer_classify_set_interface` sets a classify
    *table index*, not the fork's by-name `classifier_acls_set_interface_policer`
    attach, so the classification policers are created but their attach is counted
    in the degradation note rather than wired. The outbound HQoS hierarchy
    (subport = sub-interface, pipe = tunnel, realtime limit-percent as a reservation,
    queue weights) has no upstream counterpart — upstream VPP has no egress scheduler at
    all; substitutes are drop-based policer caps (a ceiling, not scheduling: no queueing,
    no borrowing, no minimum guarantee) and DSCP preservation for a downstream
    scheduler. The full-equivalent route is tc HTB on the kernel plane, which is ED-07's
    design space (cross-referenced in §11.8, not designed there). The HQoS re-port
    (20.01-era DPDK-plugin code; Meta Terragraph's patch series as precedent) is recorded
    in §11.8 as considered-and-deferred: DPDK-plugin surgery plus rte_sched maintenance,
    against the pinned-binary procurement policy (design §8). Coping (§11.8,
    maintainer-confirmed 2026-12-08, implemented in patch 47): QoS plans degrade to
    classification+marking+policing with the unapplied lines counted in a conversion
    note, instead of failing the whole plan; the hard fork-only error
    (`fork_only_family`) is gone.
  - Structural alternatives recorded in §11.8: WireGuard (the upstream plugin ships in
    the pinned tree; forward secrecy and anti-replay are protocol-inherent, so the three
    IKEv2 knobs have nothing to configure) for reflexion-to-reflexion tunnels, with
    IPsec kept for external interop; and the Kernel-plane + strongSwan route under
    ED-10 for deployments needing strict IKE control (kernel XFRM exposes all three
    knobs) — a documented deployment alternative, not an implementation.
- Evidence: phase5-design §11 item 2 + §11.6 (incl. the 2026-12-07 patch-43 and patch-45
  updates) + §11.8 (the patch-46 investigation, with per-finding source citations at the
  pinned commit); PLAN §5.48 (decision B); the pinned tree's `usr/share/vpp/api`
  (absence of `hqos.api.json`, checked 2026-12-07; presence of `qos.api.json`,
  `policer.api.json`, `classify.api.json`); the original's `fwqos.py` and
  `fwtranslate_add_tunnel.py` (replay-check at :1165 with window 448 from :33,
  `ikev2_set_ike_lifetime` at :1392, `ikev2_set_pfs` at :1407, an ESP transform set
  without a DH group at :1349); patch 43 (`vppgen.rs`, `realtarget.rs` `ProdVppApiOps`);
  patch 46 (the corrected journal-note texts in `realtarget.rs`/`vppgen.rs`); patch 47
  (the QoS encoders and `qos_converge` in `vppgen.rs`/`realtarget.rs`, the converter's
  `rx-kbps` derivation in `edge.rs`, `fork_only_family` removed).
- Why deferred: Both §11.8 recommendations were confirmed by the maintainer on
  2026-12-08 and the QoS half landed in patch 47 the same day; the entry stays open
  only until patch 48 (the anti-replay window line) lands, at which point it closes
  into the resolved appendix with the residual limitations recorded (no outbound
  hierarchical scheduling, no IKE SA lifetime concept, PFS not initiator-enforceable).
- Unblocks: Patch 48.
- Confidence: high.

### ED-04 — zebra-rs targets: only a static route ever verified live (the one-document apply + readback is implemented)
- Missing: Only the live half. Live verification to date covers only a static-route YAML;
  OSPF, BGP, prefix-set/policy, and the un-mappable knobs that the translator drops to
  `notes` (send-community, keepalive, multipath-relax, priority, custom lines, route-map
  redistribution) have never been read back on a real zebra-rs.
- Implemented (patch 39, with ED-01): the real target assembles `system_config` +
  `routing_yaml` into ONE document, stages it with fsync+rename, runs
  `vtyctl apply --filename`, and verifies by `vtyctl vtysh -c 'show running-config'`
  readback — the document's normalised top-level lines must all be present, else the
  apply fails (unit-verified with a fake runner, incl. the mismatch case).
- Evidence: PLAN §5.50 "cross-checking the YAML form on real hardware… is Phase 6"; §5.52 + phase5-design §12.2 (static route applied + read back in a 26.04 container; "readback is required, because the apply exit code alone cannot decide the result"); phase5-design §11.7 "cross-checking on real hardware is Phase 6"; patch 39 (`realtarget.rs` `exec_zebra`).
- Why deferred: Container verification was the Muse-side limit; full readback needs the VM.
- Unblocks: ED-02f — a `--plane zebrars` run on the VM exercising OSPF/BGP/prefix/policy YAML.
- Confidence: high.

### ED-05 — zebra-rs apt-repo: end-to-end `apt` install on a real VM not yet confirmed
- Missing: In the sandbox, `apt` could not fetch the zebra-rs repo through the proxy redirect, so
  verification used directly-downloaded `.deb`s. The playbook's keyring+deb822+pin flow has not
  been run end-to-end by apt on a real VM.
- Evidence: PLAN §5.52 "an end-to-end apt run on a real VM is a Phase 6 leftover"; phase5-design §12.2 same.
- Why deferred: Sandbox proxy limitation.
- Unblocks: One Edge Ansible run with `edge_control_plane=zebrars` on the VM.
- Confidence: high.

### ED-07 — Kernel dataplane: QoS and multilink are notes-only
- Missing: On `kernel` (and `cradle`) planes, QoS policies and multilink policies are not rendered
  at all — the translator counts the un-generated lines into plan `notes`. No `tc` mapping exists.
- Evidence: phase5-design §12 "the remaining unsupported items (QoS, multilink) are made explicit in the notes as a count of the lines not generated"; §12.1 "remaining unsupported: QoS/multilink (the mapping to tc is designed separately)"; `docs/user-guide.md` §4.2/§5.3; `docs/architecture.md` §6.
- Why deferred: tc mapping needs its own design; VPP planes were the priority base.
- Unblocks: A design + implementation slice for tc (HTB/CAKE etc.), if kernel-plane feature parity is wanted.
- Confidence: high.

### ED-08 — Cradle dataplane: only enablement is wired; no SRv6/EVPN/tunnel verb wiring
- Missing: For `cradle`, the agent's plan only emits the eBPF enablement (`system_config`:
  system + per-interface `ebpf: enabled`). No flexiWAN verb is translated into cradle-native
  SRv6/EVPN behaviour, VXLAN, NAT or policy stages; IPsec tunnels have no cradle form (its
  comparison doc notes cradle has no ESP, NAT is immature for router use). SRv6 in general was
  deferred project-wide (ED-09).
- Evidence: phase5-design §12 / §12.1; `phase5-dataplane-comparison.md` reading points 1–2 ("cradle has two gaps…"); `edge/agent/src/edge.rs` cradle tests (enablement only).
- Why deferred: Cradle was added as a selectable plane with enablement; native feature wiring was never sliced.
- Unblocks: A design decision (SRv6/VXLAN-centric tunnels vs kernel-XFRM hybrid) + translator slices.
- Confidence: high.

### ED-09 — SRv6 deferred project-wide (incl. linux-cp conversion-range question)
- Missing: SRv6 is out of Phase 5 scope; whether zebra-rs nexthop-object / seg6-encap routes
  survive linux-cp's conversion into VPP is unverified, and cradle-tee + linux-cp must remain
  mutually exclusive (double programming).
- Evidence: PLAN §5.33 user decision "deferred on the premise that SRv6 is not used"; phase5-design §1 (out of scope), §10; `phase5-frr-vpp-sync-findings.md` item 1.
- Why deferred: Explicit user decision 2026-12-01; flexiWAN's own scope doesn't exercise it.
- Unblocks: A requirement that uses SRv6 on a VPP plane.
- Confidence: high.

### ED-10 — IKEv2 on the kernel dataplane is notes-only (no IKE daemon integration)
- Missing: VPP-plane IKEv2 tunnels are fully translated (profile lines in `vpp_api`), but on
  kernel/cradle planes an ikev2 tunnel renders only a note — it needs a userspace IKE daemon
  (e.g. strongSwan) integration that doesn't exist. Also on the VPP plane, IKEv2 certificate
  *files* are noted as "provisioned on the host by the applier" — the generic real target exists since patch 39 (ED-01) but certificate provisioning is not one of its executors yet.
- Evidence: `edge/agent/src/edge.rs` (~1434) "ikev2 tunnels need a userspace IKE daemon on the kernel data plane; not generated"; (~1112) certificate-provisioning note; phase5-design §12.1 "ikev2 is… notes only".
- Why deferred: PSK/none modes covered the base; IKE daemon coupling was left as a later slice (original slice-2 note).
- Unblocks: IKE-daemon selection + host-command/config rendering for the kernel plane.
- Confidence: high.

### ED-11 — Application identification / classification is not designed into any plane
- Missing: App-ID rules fall to plan `notes` on every plane (VPP and kernel alike); the design
  position is that classification belongs outside the dataplane (agent-side classification +
  marking), but that agent-side piece has no design or implementation.
- Evidence: phase5-design §1 (out of scope) "application identification (outside the dataplane; designed separately as agent-side classification + marking)"; `edge.rs` app-classification notes (~2202, ~2219); `phase5-dataplane-comparison.md` point 3.
- Why deferred: Scoped out of Phase 5 from the start.
- Unblocks: A separate design for agent-side classification/marking.
- Confidence: high.

### ED-14 — FRR live-daemon verification gap carries into the VM era
- Missing: Beyond ED-02d: in-sandbox, FRR daemons could not be started at all (cap_net_admin /
  cap_net_raw / cap_sys_admin absent), so no live load or readback of *any* generated FRR config
  exists from the sandbox phase; the VM (Dec 5) runs FRR 10.5.1 but a generated-config live
  apply+readback cycle is not recorded in the sources inspected.
- Evidence: PLAN §5.52 "the FRR-side vtysh cross-check has not been performed (…Podman cannot be used in this VM)"; alignment record of `vtysh -C` exit-0-only verification.
- Why deferred: Capability limits in sandbox; VM Phase 6 just started.
- Unblocks: One apply of a translator-generated OSPF+static config on the VM's FRR with readback.
- Confidence: needs coordinator check.

---


### ED-15 — Link monitors: backend records exist, no edge monitor implementation
- Missing: The golden master and backend carry link-monitor resources (a fork addition), but no translator verb renders a link monitor and no agent component performs WAN link monitoring (probing a next hop / address and reporting state). The translator's dispatch has no `add-link-monitor` handling.
- Evidence: flexiWAN docs walk, Management > Link Monitors (How it works; Configuration; Deployment); `backend/src/generic.rs` collection list includes link monitors as documents; `edge/agent/src/edge.rs` dispatch (no link-monitor verb).
- Why deferred: Never sliced; the multilink work (D1-D5) built the consumer of quality data, not this monitor.
- Unblocks: A design for the monitor (probe target/interval, where state is reported) plus translator and agent runtime work. Related to ML-07.
- Confidence: high.

### ED-16 — "Edge Loopback" as a management feature is not separately implemented
- Missing: The original offers an explicit per-edge loopback (added from the device's Interfaces actions, advertised to other edges over OSPF). reflexion creates loopbacks only as internal machinery (tunnel routing/transport loopbacks, the LAN NAT anchor) — there is no operator-facing edge-loopback configuration flow in the frontend, backend device logic, or translator.
- Evidence: flexiWAN docs walk, Management > Edge Loopback (Overview; Use Case; Configuration); `edge/agent/src/edge.rs` loopback uses are tunnel/NAT internals (lines ~263-288, ~813-817, ~2624-2652).
- Why deferred: Never sliced; tunnel loopbacks covered the internal need.
- Unblocks: A device-level loopback verb + frontend action, reusing the translator's loopback machinery.
- Confidence: high.

### ED-17 — AI-based network healing is absent
- Missing: The original's tunnel AI healing (automatic remediation of degraded tunnels) has no reflexion counterpart in any component.
- Evidence: flexiWAN docs walk, Management > AI Based Network Healing (Overview; Tunnel AI Healing); no healing subsystem in backend/agent sources.
- Why deferred: Never sliced; depends on monitoring inputs that are themselves open (ED-15, ML-07).
- Unblocks: Monitoring first, then a scoped design.
- Confidence: high.

## Multilink

### ML-01 — Real-traffic verification of the plugin (D4 proper) is the only thing left — and it is entirely open
- Missing: Packet-level verification on a real VM: forwarding through `reflexion-fwabf`,
  counter increments (policy matched/applied/dropped/fallback; label hits/misses/enforced_*),
  enforcement direction, tunnel-loopback traffic, quality-driven re-selection, carrier-down failover.
  Control plane, CLI, binary-API round-trip, full-sync/no-op/revoke cycles were all verified live
  against extracted VPP 26.06 and pinned 27.02 in the sandbox — with all counters at 0.
- Evidence: PLAN D3 note ("traffic injection is blocked in this sandbox… leftovers handed to real hardware"), D4/D5 notes ("all that remains is the real-traffic verification on the user's VM, shared with the main body of D4 (including counter movement and quality-driven re-selection)"); `edge/vpp-plugin-multilink/README.md` (~108–114); multilink design status header (said "D5 open" until patch 22 corrected it).
- Why deferred: Traffic injection is impossible in the sandbox (see ED-02b).
- Unblocks: ED-02 VM setup with two interfaces/links and a traffic generator or peer.
- Confidence: high.

### ML-02 — IPv6 multilink is out of scope
- Missing: Policies attach `ip4` only; there is no IPv6 attach/forwarding path.
- Evidence: multilink design §1/§2 — "IPv6 is out of scope until the original grows it or a separate requirement appears"; `docs/architecture.md` §7 "Policies attach to interfaces (IPv4 only)".
- Why deferred: Matches the original fwabf.
- Unblocks: Original growing IPv6, or a new requirement.
- Confidence: high.

### ML-03 — Per-policy quality-requirement overrides are not in the plugin API surface
- Missing: Requirement profiles are global/plugin-level (`fwabf quality-requirements`, runtime-replaceable);
  a per-policy override was noted as "a possible later extension and is not in the .api surface yet".
- Evidence: multilink design §3 (quality policy) final paragraph.
- Why deferred: Global G.1010-derived table was sufficient for D1–D5.
- Unblocks: An operator need for per-rule thresholds.
- Confidence: high.

### ML-04 — Plugin data path uses a single global mutex (recorded simplification)
- Missing: The design's per-worker sharding was not implemented; plugin state sits behind one
  mutex taken once per frame. Throughput impact on multicore is unmeasured (and unmeasurable
  until ML-01 traffic exists).
- Evidence: `docs/internal-design.md` §7 — "a recorded simplification of the design's per-worker sharding (design section 4, D3 notes)"; PLAN D3 note (same, with revisit condition "revisit if multicore throughput becomes a problem").
- Why deferred: Simplicity/safety for D3; revisit only if multicore throughput becomes a problem.
- Unblocks: ML-01 performance results showing contention.
- Confidence: high.

### ML-06 — CLI transport cannot create ACLs / reset stats on this VPP build (binary API is the only full path)
- Missing: The `vppctl` (CLI) fallback transport returns precise errors for ACL creation and
  stats reset (those CLIs don't exist on the pinned build); only ACL-less policies work fully
  over CLI. This is a limitation to keep visible, not a bug.
- Evidence: PLAN D5 note; `docs/internal-design.md` §4 `multilink.rs` — "CLI transport for bring-up, which cannot create ACLs on this VPP build and says so".
- Why deferred: VPP build limitation; binary API is the primary transport by design (§5.3).
- Unblocks: Nothing on reflexion's side unless the VPP build gains those CLIs.
- Confidence: high.

## Deployment and operations

### OP-01 — reflexion's own deployment is undecided / deferred
- Missing: No decision on how/where reflexion itself is deployed in production: free domain /
  free VPS options were explicitly left undecided, and "deployment is considered last".
- Evidence: Project decision recorded 2026-12-01 (deployment last; free domain/VPS undecided) — carried in project memory; no deployment section exists in verify-full docs beyond local run instructions.
- Why deferred: Explicit user decision to defer deployment until the implementation/verification phases finish.
- Unblocks: User decision on domain/hosting, after Phase 6.
- Confidence: needs coordinator check (evidence is in project memory/PLAN context, not in verify-full docs).

### OP-03 — aikonlee (Node) Ansible: live-host full run of setup-26.04.yml and teardown.yml never done
- Missing: For the *reference* aikonlee environment (`~/workspace/reflexion/ansible/aikonlee/`, not in
  verify-full): setup-24.04.yml had a full live run; setup-26.04.yml was verified only to the
  container package layer (distro Node/npm/Redis install, noble-suite MongoDB 8.0.38 install +
  mongod start); teardown.yml was syntax-checked only.
- Evidence: PLAN §5.14 verification results; §5.22 residual list — "an end-to-end run of setup-26.04.yml on a real host, a live run of teardown.yml" (still listed as residual there; no later PLAN section closes it).
- Why deferred: 24.04 run sufficed to rebuild the live-interop environment (§5.22).
- Unblocks: One real-host (or fresh VM) run of each. Note: this is the *Node reference* env, not reflexion itself — low product value unless the interop rig is rebuilt on 26.04.
- Confidence: high.

### OP-04 — Edge Ansible teardown.yml live run not recorded
- Missing: The reflexion Edge playbook's teardown has no recorded live execution (setup got its
  first live run on 2026-12-05, producing patches 15/16; teardown is not mentioned).
- Evidence: PLAN 2026-12-05 patch-15/16 section (setup only); `ansible/edge/README.md` verification-status section (rewritten in patch 22 after the first live run; teardown itself still has no live run).
- Why deferred: Setup verification took priority in the first VM run.
- Unblocks: Running teardown on the VM after Phase 6 testing.
- Confidence: needs coordinator check.

### OP-05 — VPP pin is a master daily; switch to fdio/2702 on the 27.02 release is future work
- Missing: The playbook pins `27.02-rc0~975-g84d995637` from `fdio/master` (apt pin + hold).
  When VPP 27.02 ships, `fdio_repo` must be switched to `2702` and the pin dropped/re-pinned —
  and the multilink plugin's in-tree build is currently 27.02-only (the 26.06 build requires
  the D3-state tree).
- Evidence: `ansible/edge/README.md` VPP section; phase5-design §8; PLAN §5.43, D4-prep note ("the in-tree build is 27.02-only; the 26.06 build uses the tree as of D3").
- Why deferred: 27.02 had not shipped at decision time.
- Unblocks: The 27.02 release appearing in fdio/2702.
- Confidence: high.

### OP-06 — No production secrets story beyond "set real values"
- Missing: Backend defaults for `USER_SECRET_KEY`/`DEVICE_SECRET_KEY` are development
  placeholders; docs instruct setting real values, but there is no provisioning/rotation
  mechanism. One deployment path now does refuse them: the management Ansible
  (patch 41, the OP-02 resolution) assert-fails on unset or placeholder secrets, so
  the check exists for Ansible installs — what remains open is provisioning/rotation
  and every non-Ansible install route.
- Evidence: `docs/user-guide.md` §1.1 — "Set real values; the built-in defaults are development placeholders."; `ansible/management/setup.yml` secret asserts (patch 41).
- Why deferred: Development-phase posture; OP-01 undecided.
- Unblocks: OP-01 + a hardening pass.
- Confidence: needs coordinator check (may be acceptable as-is for a self-hosted tool).

---


### OP-07 — No installation media, virtual-appliance images, or download distribution
- Missing: reflexion ships no ISO installer, no pre-built virtual appliances (VMware/KVM/VirtualBox), and no download page/checksum distribution, all of which the original's installation section is built around. The only install routes are building from source and the Edge Ansible on an already-installed Ubuntu 26.04 VM.
- Evidence: flexiWAN docs walk, Installation (System Requirements; Supported platforms; Getting & Installing; Installing) and Guides > Baremetal / VM installation; this repository has no image-building tooling.
- Why deferred: OP-01 (deployment considered last); source + Ansible sufficed for development and Phase 6.
- Unblocks: OP-01 decision, then an image/packaging slice.
- Confidence: high.

### OP-08 — Baremetal installation path is neither provided nor validated
- Missing: The Edge Ansible asserts an Ubuntu 26.04 VM target; running the same stack on baremetal (real NICs, installer flow, serial console) has never been done, and no baremetal-specific guidance exists.
- Evidence: `ansible/edge/setup.yml` target assertion; flexiWAN docs walk, Guides > Baremetal / VM installation.
- Why deferred: Phase 6 uses the user's VirtualBox VM by design.
- Unblocks: One baremetal host run (shares most of ED-02's validation).
- Confidence: high.

### OP-09 — Device software upgrade mechanism is absent (only schedule records exist)
- Missing: The backend carries upgrade-schedule documents (`upgdSched` device sub-resources and bulk routes) as data, but no component downloads, applies, or verifies an agent/OS upgrade on a device, and there is no reflexion version-compatibility policy for upgrades (the original documents one-major-back compatibility and scheduled/host-OS upgrades).
- Evidence: flexiWAN docs walk, Management > Device Upgrade (Upgrade now; Scheduled Upgrades; Host OS Upgrade); `backend/src/app.rs`/`generic.rs` upgdSched handlers are document storage; no upgrade code in `edge/agent/src/`.
- Why deferred: Never sliced; deployment (OP-01) is undecided.
- Unblocks: OP-01 plus an upgrade design (package source, signing, rollback).
- Confidence: high.

## Project / process and licensing

### PP-02 — Phase 0: two physical checks were never closed in the sources
- Missing: (a) The original flexiEdge's base Ubuntu version **from real hardware** — PLAN Phase 0
  lists "the current Edge's base Ubuntu version" as its remaining item; later knowledge of the flexiEdge VM
  appliance (6.4.32) layout does not by itself close the *real-hardware* base-OS check.
  (b) Whether the user's own earlier flexiEdge experiments ever got a **device actually connected**
  — PLAN §5.6 records the verification guides exist but "whether it ever went all the way to a device connection awaits the user's confirmation", and no later section closes it.
- Evidence: PLAN §1.2, §4 Phase 0 ("almost complete… what remains is the current Edge's base Ubuntu version and…"), §5.6, §8 item 1 ("the Edge's base Ubuntu version and the actual record of device registration and connection still require separate confirmation").
- Why deferred: Both need the user / real hardware, not more desk research.
- Unblocks: Asking the user; (a) may now be moot given the VM-appliance route taken for Phase 6 — coordinator to confirm mootness before re-asking.
- Confidence: needs coordinator check (esp. whether (a) is moot).

### PP-04 — Golden-master spec-cleanup candidates (for any future generator re-evaluation)
- Missing: The golden master still contains the shapes that broke the generators in Phase 1b
  (`GET /version` missing operationId, `AppIdentification` `_id`/`id` collision, 9 YAML-contaminated
  enums). Deliberately left unchanged ("not changed for now, because measured behaviour takes priority"), but they block any future
  return to generated clients (BE-02 was instead resolved with
  hand-written coverage — patch 26).
- Evidence: PLAN §5.17 Phase 1b; `reference/api-client-spike/FINDINGS.md` (cited there).
- Why deferred: Measured behaviour wins over spec tidiness for the contract of record.
- Unblocks: A decision to clean the spec *and* re-verify against both Node backends.
- Confidence: high.

---

---

## Documentation-walk additions (process)

### PP-07 — No release-notes / compatibility-matrix publication for reflexion itself
- Missing: The original publishes per-release notes and a flexiManage/flexiEdge compatibility matrix. reflexion has version pins scattered in docs (protocol 6.5.1, VPP 27.02 daily pin, FRR 10.5, zebra-rs 26.12.1, cradle-rs 1.1.10) but no release process, no compatibility matrix of its own, and no changelog discipline for the components.
- Evidence: flexiWAN docs walk, Overview (Features Overview and Roadmap; Compatibility Matrix); this repository's README/docs carry pins but no matrix.
- Why deferred: No reflexion release has been cut yet.
- Unblocks: A first tagged release; the documentation site is the natural home for the matrix.
- Confidence: high.

### PP-09 — Documentation screenshots not yet produced
- Missing: Proper screenshots of the management frontend and the agent local UI for the
  documentation. The reflexion documentation site and the repository docs are currently
  text-only; no deliberate capture set exists (representative screens, representative data,
  consistent viewport/resolution, kept in step with UI changes).
- Evidence: reflexion-docs site pages (management UI and agent local UI topics) carry no
  images; this repository's `docs/user-guide.md` is likewise text-only. Maintainer decision
  2026-12-06 (when closing PP-08): video material is not needed; properly produced input
  images — screenshots — are what is needed instead.
- Why deferred: Captures only make sense against a running UI with representative data;
  the agent UI reached its full form only with patches 17/18 (2026-12-05), and screenshot
  production was never sliced as its own task.
- Unblocks: A capture pass over the running frontend and agent UI on the Phase 6 VM
  (or a local stack), with a small convention for naming, size, and where images live
  in the documentation site repository.
- Confidence: high.

## Appendix — Resolved / not open (mentioned as pending in older text, later completed)

Do not re-add these. Each was closed by a later PLAN section / verify-full evidence:

| Item (as it appeared when open) | Closed by |
|---|---|
| Login route / JWT mechanics unknown; APIKEY-OR question | PLAN §6 (2026-11-28 measured: `POST /api/users/login`, JWT in `Refresh-JWT` header, APIKEY alone = 401) |
| aikonlee fork as base — undecided | PLAN §5.5 update (2026-11-29 user decision; superset verified 91→96 paths) |
| Registration validation strictness (item 21) + captcha timing (item 20) | PLAN §5.16 (strict validation adopted; captcha brought forward and implemented in frontend+backend — only the *live key test* remains, BE-01) |
| `numSites` vs `numberSites` wire name | PLAN §5.53 (golden master corrected to `numberSites`; backend accepts legacy alias) |
| DB query strategy + SQLite embedding choice (Phase 1c) | PLAN §5.1 items 5/7 decisions (sqlx runtime queries + typed pools, no AnyPool; bundled libsqlite3) — implemented, see BE-05 |
| Phase 1b (api-client crate) / 1c (DB spike) "not started" | PLAN §5.17 (both completed; generators rejected on evidence) |
| Phase 2 frontend scope; Phase 2.5 design | PLAN §5.13, §5.15 (completed, pushed) |
| Phase 3 remaining resources (147→155 ops), runtime reads (8 ops), SMTP, CORS defaults, PostgreSQL live check | PLAN §5.23, §5.25, §5.26, §5.27, §5.28 ("Phase 3 has zero remaining items") |
| Frontend ↔ Rust Backend acceptance (Phase 3 gate) | PLAN §5.24 (full flow incl. agent registration/apply via UI) |
| Agent↔Node live interop; job payload shape; stats envelope; devId validation; `ok:1` integer; seq string form; registration path `/api/connect/register`; Origin header; TLS cert shape | PLAN §5.21 (source-verified) + §5.22 (live-verified, "this resolves Phase 4's unverified items") |
| zlib+base64 response compression "may remain unimplemented" | PLAN §5.52(2) (implemented both sides; Phase 4 leftover closed) |
| Incremental verbs folded into sync engine | PLAN §5.49 (incremental verbs converge through the applied-set path) |
| ikev2 translator "not implemented" (slice 2) | PLAN §5.40 (ikev2 slice completed for the VPP plane; kernel-plane ikev2 remains open as ED-10) |
| VPP version/resolute availability; A-plan vs master-daily | PLAN §5.42–§5.43 (fdio/master daily pinned; A-plan superseded — fallback only) |
| FRR→VPP transfer mechanism unknown | PLAN §5.32 (VPPSB tap-inject in the original; linux-cp adopted) |
| zebra-rs route installation method / SRv6 concern scoping | PLAN §5.32 (plain netlink confirmed) + §5.33 (SRv6 deferred by decision — ED-09) |
| Control-plane / dataplane selectability | PLAN §5.50–§5.52 (implemented: FRR/zebra-rs × kernel/cradle/AF-XDP/DPDK) |
| Kernel-plane translator (VXLAN/GRE+xfrm, nftables) "not implemented" | PLAN §5.52(1) (implemented; only QoS/multilink/ikev2 remain notes — ED-07/ED-10) |
| zebra-rs distribution form (".deb from releases") | PLAN §5.52(3) (corrected: flat apt repo; playbook rewritten — end-to-end apt run remains ED-05) |
| Multilink D1–D5 "not started" at each stage; score mode | PLAN 2026-12-04 notes (D1–D5 implemented and live-verified to the sandbox limit; score mode *dropped by decision*, SLA-only — not an open item) |
| Licensing layout; api-client AGPL→Apache change; `reference/` provenance README | PLAN 2026-12-04 licensing note; `LICENSING.md` (the golden-master question it left open was PP-01, resolved 2026-12-06 — see below) |
| PP-01: golden-master-derived AGPL question for backend/frontend | Maintainer decision 2026-12-06: the stance stands. The Rust code was re-created against the API contract without referencing or copying the original source, so backend/frontend/api-client remain Apache-2.0. `LICENSING.md` now records this as decided (patch 22) |
| PP-03: stale status lines in the docs | Patch 22 (2026-12-06): multilink design status header, `ansible/edge/README.md` verification status, and `docs/user-guide.md` §2 (EN/JA) updated to the 2026-12-05 first live VM run. Sub-item (c) needed no change: internal-design §4 (EN/JA) already describes patch 18's form login and server-side sessions correctly |
| PP-05: fleximanage-ui `prompt.md` never read; hirino-fork diff never taken | Closed as won't-do, maintainer decision 2026-12-06: the reference assets never need to be consulted (the React UI was already ruled out as a spec source, and the aikonlee fork is the reference) |
| PP-06: no vulnerability-reporting process | Maintainer decision 2026-12-06: reporting is private. `SECURITY.md` at the repository root points reporters to GitHub private vulnerability reporting / Security Advisories on irino/reflexion (latest `main` only, no e-mail route) |
| PP-08: no video / academy material | Closed as not needed, maintainer decision 2026-12-06: no video material will be produced. What is needed instead is properly produced documentation screenshots — tracked as the new open item PP-09 |
| BE-02: api-client scope was auth + one read only | Patch 26 (2026-12-06): all 155 golden-master operations now have typed client methods (150 added, grouped by resource; free-form bodies stay `serde_json::Value`, marked untyped-by-spec). The operation-by-operation checklist, incl. every golden-master vs Rust-backend disagreement found on the way, is `docs/api-client-coverage.md`. The divergences themselves are backend-side approximations tracked under BE-04/BE-07, not client gaps |
| BE-04: documented Phase 3 approximations (policy `/meta`, appstore seeding, members options, VRRP status, logs filter, LTE reset dispatch, `mailerService`) | Patch 29 (2026-12-06): all seven closed against the fork's source. (a) `/meta` computes per-policy device install counts (firewall entries also carry `rules`, as the fork sends; QoS matches interface references and skips interface-less devices, as its pipeline does). (b) The catalogue is the fork's remote feed: a startup + hourly poll of `applicationsUrl` upserts by `identifier` (no local seed exists in the fork; a failed poll leaves the catalogue as it was). (c) Members options are computed (`account` / visible `organization` / distinct `group`, `{id, value}`; the fork's three membership tiers collapse to this backend's per-organization memberships). (d) VRRP status returns the fork's group shape with per-device status objects from the statistics poll's stored raw entries (`{}` when never polled). (e) The logs filter resolves catalogue identifiers through the installed-app lookup (404 `Application is not installed`, then the request is rewritten to `filter: "application"`). (f) LTE reset records a queued job with its task and answers `200 {deviceStatus, error}`; the queue processor delivers it over the channel when the device is connected (agent e2e: a reset queued offline completes on connect). (g) `mailerService` resolves nodemailer's well-known presets (host/port/TLS/auth-method; host/port ignored when set; credentials only when both user and password are set, as in the fork). The /meta and reset client-visible changes are recorded in `docs/api-client-coverage.md` |
| BE-07: no operation-by-operation audit that the backend route set equals the golden master's 155 operations | Patch 30 (2026-12-06): the audit now exists as a mechanical test, `backend/tests/route_audit.rs` (re-run: `cargo test --test route_audit` in the backend crate), which parses both artifacts and compares `(method, path)` sets with path parameters normalized. Result: all 155 golden-master operations over 100 paths are served with matching method coverage — no missing routes, nothing to implement. The backend serves 157 operations over 102 paths; the two extras are the deliberate agent-facing device surface, `POST /api/connect/register` (device registration) and `GET /{machine_id}` (device WebSocket channel), which are not part of the user API the golden master derives from; both are allowlisted in the test, so future drift in either direction fails the suite. The entry's earlier "four non-golden routes" estimate resolves to these two operations. Full record: `docs/backend-route-audit.md` |
| `backend/tests/agent_e2e.rs` did not compile (stale 4-argument `client::run` call after patch 19 added the `stop_flag` parameter) | Patch 27 (2026-12-06): both call sites pass `None` for `stop_flag` (no local-control stop in the test, matching `simulate`'s usage); backend suite green again (27 tests incl. the e2e test). Never registered as an open item — found during BE-02 (patch 26) |
| BE-06: the Rust backend has no TLS listener (HTTPS is config-only) | Patch 31 (2026-12-06): native TLS, the option the maintainer chose and the fork's own design — the backend process itself terminates TLS (axum-server + rustls, no system OpenSSL), serving the same router on `httpsPort` (3443), so the device channel runs as WSS and the frontend/agent default `https://localhost:3443` is correct as shipped. Config keys are the fork's (`httpsCert` / `httpsCertKey`, env `HTTPS_CERT` / `HTTPS_CERT_KEY`); the fork's vendor-path defaults are not adopted — unset means *not configured* (HTTP only, logged), a set-but-broken pair (or only one of them set) fails startup naming the file, and a loaded pair enables HTTPS. The fork's redirect behaviour is mirrored: `shouldRedirectHttps` (base default true) makes the HTTP listener answer `307` to `https://<host>:<redirectHttpsPort>` (default 3443), exempting `/.well-known/acme-challenge`; false serves both listeners, as the fork's production profile does. The rustls server config pins the `ring` provider explicitly — the graph compiles in two providers and the process-default shortcut panics on the success path. Evidence: `backend/tests/tls.rs` (HTTPS serves the app, redirect on/off, a full device registration + WSS channel flow with real certificate verification against a fixture CA) plus the `tls` unit tests for the startup tri-state; the binary was also smoke-run in all three modes |
| AG-02: `REFLEXION_AGENT_STATE` set by the units but never read by the agent | Patch 33 (2026-12-06): the agent now honours the variable. State-directory resolution order is `--state-dir`, then `REFLEXION_AGENT_STATE` (an empty value counts as unset), then `/var/lib/reflexion-agent` — so renaming the units' `StateDirectory` stays in step instead of silently desynchronising. Resolution order is unit-tested in `edge/agent/src/main.rs`; user guide §3/§5.2 (EN/JA) updated |
| AG-01: registration sent placeholder interfaces instead of the host inventory | Patch 37 (2026-12-06): registration now sends the host's real inventory. `sysinfo::InterfaceInfo` gained a `dev_id` derived from the canonical sysfs path by the pure `dev_id_from_sysfs_path` (PCI with the function zero-padded to two hex digits — `0000:00:08.0` → `pci:0000:00:08.00` — USB chains, and the name-based VLAN overlay `vlan.<tag>.<parent devId>` over a PCI parent; USB parents and virtual interfaces get none, matching the original agent's skip rule). `client::registration_interfaces` builds the payload: loopback and devId-less interfaces excluded, devIds deduplicated, driver/MAC/MTU/link/IPv4/IPv6 reported, `deviceType` `vlan` or `dpdk`, no gateway/metric sent (so the backend classifies all reported interfaces as LAN — a known limitation), and `ip_list` from the surviving interfaces' distinct IPv4 addresses (cap 4; IPv6 fallback, then `127.0.0.1`). The list is never padded: exactly one usable interface registers as one. Only a host with zero usable interfaces falls back to the placeholder pair, with a warning on stderr. The load simulator keeps registering with the placeholder pair via an explicit entry point (`register_simulated`, empty inventory, no warning) — its wire payload is unchanged. `get-device-info` / `get-device-stats` re-probe per call and report the same real interfaces (placeholder pair under the fallback), since the backend compares channel-reported interfaces against the registered ones. Internal design §4 and user guide §3 (EN/JA) updated; the sandbox's agent_e2e exercises the fallback path (this host has only `lo` plus a virtual interface) |
| ED-01: generic real PlanTarget does not exist (only FileTarget + MultilinkTarget for multilink lines) ★ core item | Patch 39 (2026-12-06): the generic real target is implemented in `edge/agent/src/realtarget.rs` and is code-complete and unit-verified. Every plan section has an executor behind two seams (`CommandRunner` for processes, `VppApiOps` for the VPP binary API): `host_commands` first on kernel/cradle planes (argv execution, "File exists" tolerated; deltas invert lines mechanically and flush-and-rebuild the `ip reflexion` nft table), `vpp_cli` via one `vppctl` invocation per line with output error-marker scanning, `vpp_api` parsed into typed ops (ACL family implemented over the fwabf transport's encodings; `multilink ...` and `acl ml-*` lines are owned by the composed MultilinkTarget, which converges from the whole plan — the tag-prefix boundary is unit-tested; malformed lines error, never skip), `frr_config` via vtysh (stage + `vtysh -f -C` validate before touching the daemon, one `-c` apply sequence, `write` only after success; delta retraction via the mechanical `negate_frr`), zebra-rs via the ED-04 one-document apply + readback, `host_config` staged-written to the configurable sink (default `/etc/dhcp/dhcpd.conf`) with reload only when the unit exists, and the FileTarget store LAST. Deltas converge stateful sections to the resulting plan; failure restores the name book and the target-owned files (the multilink component snapshots itself). Wiring: `SyncEngine::with_options_and_target` (the old `with_target` plane hard-coding is fixed by rebasing both constructors on it), `--target file|real` (default file; bad values error), the daemon builds the Applier first, restores `MultilinkState` from the applied state, and composes the MultilinkTarget over `ApiTransport`; `simulate` stays on FileTarget; the Edge Ansible agent unit passes `--target real`. Tests are fake-first: argv-sequence assertions per executor, zebra assembly + readback match/mismatch, host-config sink/rollback/truncation, host-command inversion and nft rebuild, vpp_api golden lines, name precedence, and engine-level full/noop (zero runner calls)/smart/rollback/total-failure (`failed:true` persisted). Scope boundary: live execution on the VM remains ED-02 — nothing here was run against a live VPP/FRR/zebra-rs |
| ED-12: real `sw_interface_dump` name resolution exists only on the multilink path | Patch 39 (2026-12-06), with the premise correction: the multilink path never did dump-based dev_id resolution — `MultilinkTarget::interface_names` merges only its registered-name records over the placeholder map, and the real `sw_interface_dump` lived in the fwabf transports (`ApiTransport::interfaces`, used for multilink's name→index resolution). What patch 39 generalised is that transport dump into the real target's resolution chain: `RealTarget::interface_names` resolves placeholder < persisted NameBook records (`dev_id<->name`, `name->index`, stored as `name-book.json` in the state dir, populated from agent-registered interfaces and successful dump matches) < live `sw_interface_dump` via `VppApiOps` (skipped on kernel/cradle planes; one dump per call; dump errors fall through silently, as the trait is infallible). Unit-verified for precedence and the dump-error fallback |
| ED-06: zebra-rs apt-repo patch version bump (26.12.1 / cradle-rs 1.1.10) confirmation ambiguous | Patch 34 (2026-12-06): confirmed against the pushed tree — `ansible/edge/group_vars/all.yml` at the pushed HEAD carries `zebrars_version: "26.12.1"` and `cradle_version: "1.1.10"`, and the user guide / Edge Ansible README agree. The bump did land in the final tree (the 22:03-generated patch file alone lacked it, but the versions were in the tree that was actually pushed); no re-bump was needed or done. The end-to-end `apt` install run itself remains ED-05 |
| FE-03: desktop build not compile-verified in the Muse VM | Patch 36 (2026-12-06): resolved by CI evidence. Local verification in the Muse VM remains impossible (GTK/WebKit dev packages uninstallable — libzstd conflict), which is an environment property, not a code gap. The `desktop` job in `.github/workflows/frontend.yml` (Ubuntu runner; installs libgtk-3-dev / libwebkit2gtk-4.1-dev / libayatana-appindicator3-dev / librsvg2-dev; `cargo check --features desktop --all-targets`) ran green in workflow run #5 (2026-12-04, head `66d8880`, https://github.com/irino/reflexion/actions/runs/47342473864 — both `gates` and `desktop` jobs success), and the `frontend/` tree at that head is identical to the current pushed HEAD, so the green check covers today's frontend code. Scope of that verification: type-check of lib+bin+tests under `--features desktop`. It does not link a binary, run the app, or exercise `dx` desktop packaging; those remain unverified and are not claimed |
| ML-05: PSK/IKEv2 transport loopbacks could be misclassified as switch BVIs in attach sets | Patch 35 (2026-12-06): `update_inventory` in `edge/agent/src/multilink.rs` now also treats `vxlan_tunnel*` bridge members as tunnel-bridge markers and classifies three ways — a `gre*`-bridged BVI is a tunnel loopback; a `vxlan_tunnel*`-bridged BVI is a tunnel loopback when it has an `lcp create` line (routing loopbacks and switch BVIs are always mirrored to Linux; the unencrypted mode's routing loopback is) and the new `IfKind::PeerTunnel` otherwise (the internal transport loopback is created with no Linux mirror), which `attach_set` never includes. Because the BVI classification is recomputed unconditionally, persisted state that recorded a transport loopback as a switch BVI self-repairs on the next converge; policies currently attached to transport loopbacks will be detached on the first fixed converge — that is the intended correction, matching the original's `peer-tunnel` exclusion. Downgrade caveat: adding the `PeerTunnel` variant means an older binary cannot read a state file containing it, relevant only on downgrade. Design doc §2.3 updated; covered by unit tests (PSK-shaped inventory, stale-state repair, unencrypted-mode loopback) and translator end-to-end tests over the PSK and IKEv2 fixtures |
| OP-02: no Ansible playbook for the Rust management side (backend+frontend) | Patch 41 (2026-12-06): `ansible/management/` now exists, following the edge tree's conventions — setup/teardown, a `reflexion` system user, the binary copied in (`reflexion_backend_src`, empty = skip, the edge pattern), all configuration rendered into a mode-0600 EnvironmentFile (the token secrets, the database URL and the mailer password never enter the 0644 unit — the split the edge UI unit's in-unit password does not make), and a unit ordered after the network (and after a locally installed PostgreSQL when that branch is used). The play assert-fails on unset or `CHANGE_ME_IN_PRODUCTION` secrets and on a missing `AGENT_BROKER_URL`; that assert also closes the OP-06 inspection for this deployment path (OP-06 itself stays open — provisioning/rotation and the non-Ansible routes are untouched, and its entry is narrowed to say so). Database: SQLite by default with an ABSOLUTE path in `DATABASE_URL` (the backend's own `sqlite://reflexion.db` default is relative to the working directory — a trap under systemd), PostgreSQL as a variable-selected branch with an optional local-server install; only the variables the backend actually reads are wired. TLS: the pair is placed only when BOTH cert and key sources are given, mirroring the backend's all-or-nothing startup contract (one-sided fails the play, as it fails the backend's startup; both absent = HTTP only). A frontend dist can be placed (`reflexion_frontend_dist_src`), but the backend serves no static files — the playbook README and user guide §1.2 state plainly that serving it needs the operator's own static server plus `CORS_WHITELIST`. Verification level, stated honestly: `--syntax-check` on both playbooks, line-by-line render checks of both templates across sqlite/postgres × TLS/no-TLS, and localhost runs (distribution facts spoofed to 26.04) confirming each assert stops the play — NO live run yet; the first run on a real host (the maintainer's VM, where the management side is currently hand-installed) is still pending, the same posture as OP-04's precedent |
| FE-04: the frontend does not use the shared api-client crate | Patch 42 (2026-12-06): the frontend now consumes the crate. `frontend/Cargo.toml` depends on `reflexion-api-client` and the hand-rolled client and models are deleted (`frontend/src/api.rs`, 655 lines, and `frontend/src/models.rs`, 697 lines; the display helpers for loosely-typed documents — `doc_str`/`doc_title`/`doc_id`/`mask_secret` — moved into `app.rs` as private functions, and the summary counters are read from the crate's untyped summary sections). Every screen was rewired to the crate's typed methods and request structs (login/verify-account included; device approval goes through `update_device` with `isApproved`, static-route creation through the typed request with the session's organization as the `org` query parameter, notification resolving through `update_notification` with `resolve: true`, the summary through `get_organization_summary`), and the loosely-typed screens use the crate's new `get_value`/`list_values`/`delete_value` helpers, added to `Client` for exactly this. Two enabling changes in the crate: `danger_accept_invalid_certs` is now cfg-gated off wasm32 (the same pattern the frontend's own client used), and a new `.github/workflows/api-client.yml` runs the crate's gates plus a wasm32 check (the frontend workflow also re-runs on `api-client/**` changes, since the frontend now builds against it). One deliberate behaviour change, an improvement: error text — the crate extracts the backend's `error`/`message` fields into `ApiError::Http`, where the old frontend client surfaced the raw response body. Two screen adaptations forced by the crate's golden-master shapes: the tunnel list shows the tunnel status instead of an encryption method (the crate's `Tunnel` model has no such field), and member/token/account identifiers are optional in the crate's models, so rows fall back to empty strings where the old models required them. `docs/architecture.md` §1 (EN/JA) now states the frontend consumes the crate — which is finally true. Verification: full hook gate for both crates (api-client 255 tests, frontend 7 tests) plus `cargo check --target wasm32-unknown-unknown` for both crates locally; the desktop feature check remains CI's job (this VM cannot install the GTK/WebKit dev packages — see FE-03) |
| ML-07: no monitor feeder for multilink quality values (no ICMP probing) | Patch 40 (2026-12-06): the producer side is implemented in `edge/agent/src/monitor.rs`, modelled on the original's `fwwan_monitor.py` / `fwtunnel_stats.py` (measured from the reference sources). One ICMP echo probe per link per 1 s tick, 1000 ms timeout, hand-rolled over a raw socket (`socket2`, the patch's only new dependency) instead of the original's external `fping`; sliding loss window (tunnel 30 / WAN 20 samples, loss = window failure rate, empty start as on the original's tunnel side); RTT as an EWMA with divisor 16 seeded by the first sample; feeds over the binary API only on change (Δloss ≥ 1 pt or ΔRTT ≥ 30 ms against the last fed values) plus always on a link's first cycle — an un-probed interface reads as perfect quality to ml-core, so a never-fed link would silently win every quality selection. Targets come from the persisted `MultilinkState.links` (tunnel links probe `next_hop`, the peer loopback; WAN links probe `next_hop`, the gateway; `0.0.0.0`/unparseable next hops are skipped), and the monitor runs only while some applied policy carries a `link-quality` group (the original's quality-rule-count gate). The feeder owns its own `ApiTransport` (a second binary-API connection) and runs on a dedicated thread re-reading the persisted applied state each tick — never synchronous IO in the channel-loop task; it starts only on the `--target real` VPP daemon path (no-op on kernel/cradle planes, absent from the file target and `simulate`). Two conscious deviations, recorded in the multilink design doc §2.4: (1) jitter is estimated with the RFC 3550 estimator and actually fed (the original's constant 0 left the G.1010 jitter bound in the requirement table dead; the feed trigger stays loss/RTT-only, jitter rides along); (2) a failed probe never folds 0 ms into the RTT EWMA (the original WAN monitor's quirk) — unified with the tunnel side: a failure adds only a loss-window drop point. ml-core stays pure logic; all monitor math and scheduling is unit-tested against a `FakeProbeTransport`/`FakeFeed` (17 tests: checksum/packet round-trip, EWMA seeding and smoothing, window sliding, jitter estimator values, hysteresis and first-cycle feed, gate, target derivation, failed-feed retry, vanished/new links). NOT live-verified, and not claimed: live probing against a real tunnel peer, quality-driven re-selection under real traffic, coexistence of the feeder's second binary-API connection with the target's, and dual-WAN source binding (the original binds `fping -I <dev>`; this probe binds no source device) all remain with ML-01 / Phase 6 on the user's VM. ED-15 stays open: it is about link-monitor configuration (translator verbs and WAN monitoring configuration), of which this prober is only the quality-feeding part |
| ED-13: VPP-restart re-application / agent watchdog not present | Patch 44 (2026-12-07): the watchdog is implemented in `edge/agent/src/watchdog.rs`. Detection watches the VPP API socket (a `sw_interface_dump` probe over a dedicated connection every 2 s) with two triggers: the socket stops answering and later answers again, or the applied plan's agent-created interfaces (GRE/VXLAN tunnels, loopbacks beyond `loop0` — objects VPP never creates at startup) are all absent from the dump, which covers a restart too fast for the poll and a VPP that booted empty before the agent started (the device-reboot case). A restore is a full sync of the current saved request set through the shared sync engine (the engine's target mutex serialises it against channel-driven syncs), so it converges to the current plan, never a superseded one. Loop protection: at most 5 attempts per episode with exponential backoff (~6/10/20/40 s), then the watchdog stalls until the next down→up transition re-arms it. Conscious divergence from the original, recorded in phase5-design §2: the original watched the VPP *process* (pidof) and restarted VPP itself after cleaning its derived-state DBs; here process supervision is systemd's (the design's boot order), so the watchdog never starts or stops VPP. The state machine is pure and unit-tested with fake probe/restorer seams (8 tests: steady state, down→up, empty boot, missed restart, backoff schedule and stall/re-arm, marker derivation, driver glue); it spawns only on the `--target real` VPP daemon path, under the quality monitor's gate. The Edge Ansible README's promise ("VPP API socket watchdog") needed no wording change — it is now simply true. NOT live-verified: a restore against a real restarted VPP remains ED-02 / Phase 6 |
| ED-03 (LAN-NAT half): LAN NAT 1:1 has no upstream VPP mapping (fork-only `nat44_1to1_*`) | Patch 45 (2026-12-07): resolved by reflexion's own VPP plugin `edge/vpp-plugin-lannat/` (AGPL-3.0-or-later), per the maintainer's decision to implement it the plugin way (the multilink model) — not an approximation on upstream nat44 and not a VPP patch. The plugin's `reflexion-lannat` node sits on the ip4-unicast arc after `acl-plugin-in-ip4-fa`, before `ip4-lookup` (the original's ordering: after firewall, before route lookup); the shared-loopback de-NAT falls out of the same node seeing the return matches as output matches on the loopback. The fork's encoding is NOT reproduced: upstream's `acl_rule` has no `user_value` field, so the plugin keeps the (src, dst) prefix-pair -> action table internally and matches in-plugin; the fork's semantics are reproduced exactly (actions array replaced as a whole, clear-all delete; two actions per rule — forward (source.action, destination.action), return (destination.match, source.match) with the return lengths taken from the ACTION prefixes, the fork's quirk; forward matches are input matches on the LAN interface, return matches output matches on the loopback). API: `reflexion_lannat_action_add_del` / `reflexion_lannat_attach_detach_match_acls` + `reflexion_lannat_action_dump` / `reflexion_lannat_attach_dump` (CRCs in the plugin's `.api.json`, mirrored in the `vppgen` module doc). Agent side: `vppgen` typed encoders (byte fixtures) and `realtarget`'s `lan_nat_converge` seam (plan src/dst lines paired into rules, loopback name resolved from the plan's `169.254.0.1/32` vpp_cli line, convergence planned as a pure function from the plugin's dumps; a plan with no lan-nat lines converges the plugin to empty, which is the delete path). Evidence: warning-free plugin builds against BOTH pinned trees (26.06 and 27.02) and a live smoke against the extracted VPP of each tree (13 checks: load, API registration, configure the translator's example policy, dump readback byte-equal, show CLI, detach + clear-all converging to empty; on 27.02 the arc order acl-plugin-in-ip4-fa -> reflexion-lannat -> ip4-lookup was measured via `show features`). Agent gate: fmt / clippy -D warnings / 216 lib + 4 bin tests / cargo doc gate all green. NOT traffic-verified: packet translation under real traffic remains ED-02 / Phase 6. ED-03 itself stays open for the QoS decision only |
| Organisation-create 500 (`reading 'rules'` / notifications seed) | PLAN §5.13 (root-caused; Rust backend does not reproduce it — golden-master-decisions item 14) |
| defaultOrg-absent 500s as "measured behaviour" | PLAN §5.24 (found to be a wrong contract-test assumption; fixed to fork's real empty/aggregate behaviour) |
| Official-compose Node version question; mongo-init TODO (§5.8) | PLAN §5.10 (Node 16 works) + §5.13 (seed ported into Ansible) |
| Agent local web UI "queued, not started" (2026-12-05 queue note) | PLAN patches 17+18 (implemented: checker/interfaces/settings, then full flexiEdge-style UI with form login, Home/Troubleshoot/Advanced — residuals are AG-03/AG-04/AG-01 only) |
| fwagent CLI parity | PLAN patch 19 (implemented incl. fwkill; remaining gaps are the documented deviations AG-05/AG-06/AG-07) |
| Edge Ansible playbook bugs found on first VM run | PLAN patches 15 (fdio keyring) + 16 (agent-unit Jinja newline) — fixed and formalised |
| SQLite standalone "option to keep" (§0 item 5) as a *design-only* item | Implemented (BE-05) — only its deployment/operations side remains |

*End of inventory.*

