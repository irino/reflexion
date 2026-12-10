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

Counts (2026-12-05; updated 2026-12-09): Backend 2, Frontend 3,
Agent 2, Edge and dataplane 12, Multilink 5, Deployment and
operations 8, Project/process and licensing 2 — 34 open entries,
plus a resolved appendix. Patch 45 (2026-12-07) narrowed ED-03 to
the QoS decision only (its LAN-NAT half is resolved — see the
appendix); the entry count was unchanged because ED-03 stayed open
for QoS. Patch 46 (2026-12-08) then recorded the ED-03
investigation and a recommended coping strategy in phase5-design
§11.8. The maintainer confirmed both §11.8 recommendations the
same day: patch 47 landed the QoS half (graceful degradation) and
patch 48 the IKEv2 anti-replay window line, so ED-03 is closed —
see the appendix row, which also records the residual limitations
(no outbound hierarchical scheduling on the VPP planes, no IKE SA
lifetime concept upstream, PFS not initiator-enforceable).
Patch 49 (2026-12-08) closed BE-03 (the generated-OpenAPI CI
diff now exists — see the appendix) and opened ED-18 (a
maintainer proposal for VPP-plane egress scheduling via a
kernel tc hop, recorded as a future candidate, not a design),
so the total is unchanged: Backend −1, Edge +1.
Patch 51 (2026-12-08) closed PP-02 on the maintainer's answers
(see the appendix), so Project/process drops to 3 and the total
to 41. Patch 52 (2026-12-08) closed PP-04 (the golden-master
cleanup — see the appendix), so Project/process drops to 2 and
the total to 40. Patch 53 (2026-12-08) closed AG-03 (the System
Checker gained its safe-scope auto-fix — see the appendix), so
Agent drops to 6 and the total to 39. Patch 54 (2026-12-09)
closed AG-04 (the agent UI gained HTTPS in the backend's
certificate scheme — see the appendix), so Agent drops to 5
and the total to 38. Patch 55 (2026-12-09) closed AG-05 (the
`configure` tree's router branches are implemented through
the sync engine — see the appendix), so Agent drops to 4
and the total to 37. Patch 56 (2026-12-09) closed AG-06's
applications part (the hybrid host-resident/container
applications subsystem — see the appendix) and split its two
remaining subsystems — LTE/WiFi ownership and the
connection-recovery watchdog — into the new entry AG-10, so
Agent stays at 4 and the total at 37. Patch 57 (2026-12-09)
closed AG-07 (live `cli` injection through the state-dir
inbox, YAML templates, the daemon `-c`/`-d` files read with
per-setting dispositions, and the full fwdump probe breadth
with keep-last-3 retention — see the appendix), so Agent
drops to 3 and the total to 36. Patch 58 (2026-12-09)
closed AG-08 — by the maintainer's kernel-delegation
decision and the resulting behaviour alignment, not by
implementing modem support (see the appendix) — and
opened AG-11 (a NetworkManager channel for kernel-owned
interfaces: permitted by the same decision, registered
for when a concrete bring-up need appears), so Agent
stays at 3 and the total at 36. Patch 59 (2026-12-09)
closed AG-10 (the connection-recovery watchdog,
implemented as a rollback to the previous applied
configuration through the sync engine — see the
appendix), so Agent drops to 2 and the total to 35.
Patch 60 (2026-12-09) resolved ED-07's QoS half (the
tc HTB mapping for the kernel/cradle planes — see the
narrowed entry) and recorded the precise
kernel-multilink design proposal in phase5-design
§12.3, so ED-07 stays open, narrowed to multilink,
and the total stays at 35. Patch 61 (2026-12-09)
closed ED-07 (the kernel-plane multilink steering —
see the appendix) on the maintainer's decision to
implement it in the §12.3 proposal's direction, so
Edge and dataplane drops to 12 and the total to 34.
The item that gates almost everything else on the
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

### AG-09 — Live device-read verbs: the host-collectable half is implemented; traces and zebra-rs BGP remain (modem reads decided by design)
- Implemented (patch 38): `get-device-os-routes` returns the host's `ip -json route show` tables (v4 + v6, entries passed through; any failure degrades to `[]`). `get-device-logs` reads the journal for the whitelisted filters (`fwagent` → reflexion-agent, `agentui` → reflexion-agent-ui, `vpp` → vpp, `ospf` → frr, `syslog`/`all` → unfiltered journal; `lines` parsed from its string form, default 100, clamped to 500) and answers an error for filters with no collector (`dhcp`, `hostapd`, `application_ids`, `application`, …) so the backend emits its filter-specific failure instead of a fake empty success. `get-bgp-status` passes `vtysh -c "show bgp summary json"` through on the FRR plane (vtysh absent/failing/malformed → `{}`). `reset-lte` / `modify-lte-pin` fail instead of returning fake success shapes (since patch 58 the failure names the kernel-delegation policy). Collectors live in `edge/agent/src/sysinfo.rs` (pure parsers + thin `Command` runners, all fast and bounded — the channel handler is synchronous).
- Still missing: (1) `get-device-packet-traces` on a VPP dataplane — the verb now answers `err("packet traces not implemented")` there (non-VPP planes keep `[]`); a real implementation needs a live-VPP-verified trace add/show/clear sequence (node names unverified) and an async/out-of-band collection design, because the trace wait cannot run inside the synchronous channel handler. (2) `get-bgp-status` on the zebra-rs plane — still `{}`; no verified vtyctl show-bgp surface exists in this repository, and none will be fabricated. (3) The LTE/WiFi verbs: **decided by design** (AG-08 kernel delegation, patch 58) — not a remainder. `get-lte-info` / `get-wifi-info` keep the backend's no-modem shapes permanently (generic kernel interface state remains available through the ordinary interface reads), and `reset-lte` / `modify-lte-pin` fail naming the policy instead of implying missing hardware.
- Evidence: `edge/agent/src/sysinfo.rs` live-read collectors and their parser tests; `edge/agent/src/client.rs` dispatch and the rewritten `runtime_reads_answer_the_empty_shapes` handler test; `backend/src/generic.rs` device sub-resource routes (`device_logs`, `device_traces`, …).
- Why deferred: Phase 3 closed the *backend* side of these operations against the fork's shapes; the agent-side collection was left as stubs. Patch 38 closed the half that is collectable from the host today; the remainder each waits on something outside the agent (a live VPP, a zebra-rs surface).
- Unblocks: For traces, a Phase 6 live-VPP session to verify the trace sequence plus an out-of-band collection design; for zebra-rs BGP, a verified vtyctl show-bgp surface (Phase 6). For LTE/WiFi, nothing — decided by design in AG-08.
- Confidence: high.

### AG-11 — NetworkManager channel for kernel-owned interfaces (future candidate)
- Permitted, not implemented: the AG-08 kernel-delegation decision (2026-12-09) allows NetworkManager (`nmcli`) as the channel for instructing the kernel for LTE/WiFi — and kernel-owned interfaces in general — in particular where raw `ip` commands cannot express connection bring-up. The range the translation currently emits (addresses, link state) is fully covered by the existing host `ip` path, so no `nmcli` lines are generated today.
- The boundary stands: ModemManager/QMI/AT-command modem tooling is not introduced under any reading of the permission — the agent's scope is what NetworkManager can treat as a kernel network device.
- Unblocks: A concrete deployment need for NM-style bring-up (e.g. a modem or WiFi device whose connection the `ip` path cannot raise), at which point the translator gains an `nmcli` form and the real target the matching execution/inversion arms.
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

### ED-08 — Cradle dataplane: verb wiring is done (patch 62); multilink steering has no cradle form
- Resolved part (patch 62, 2026-12-09): the per-verb wiring is fixed in phase5-design §12.4.
  `add-switch` renders cradle-native — the bridge domain is declared in the zebra-rs document
  (`bridge:` list + member ports' `bridge:` leaves, a staged bind) and forwarding runs in the
  eBPF engine; the bridge device and its address are host commands (zebra-rs drops `interface`
  addresses for a device created in the same commit — its YANG documents the limitation — and
  its bridge create, NLM_F_CREATE | NLM_F_REPLACE, adopts the host-created device). Routing
  verbs are native by construction (zebra-rs's routes are what the tee feeds cradle). Tunnels
  (none/psk), firewall and LAN-NAT stay the kernel hybrid of §12.1, now with cradle-specific
  counted disclosure notes (cradle has no ESP and no routed-tunnel form; its policy stage is
  Kubernetes-oriented with flexiWAN equivalence unverified; its NAT is immature for router
  use — `phase5-dataplane-comparison.md` reading points 1–2). EVPN extension of a bridge
  domain is not rendered: no flexiWAN verb carries a VNI or a fabric peer.
- Still missing: multilink steering on cradle (folded in from ED-07 by patch 61). Steering
  would need an agent-owned write channel into zebra-rs's RIB / config document; the document
  is owned by the sync engine (a steering loop writing it would be a second writer), and
  zebra-rs's config model has no quality-driven nexthop-selection surface. The per-rule note
  in the plan names this precisely.
- Evidence: phase5-design §12.4 (the per-verb mapping table); zebra-rs `config.yang` (bridge
  / vxlan lists, the interface `bridge` leaf, the same-commit address limitation) and the
  `bgp-evpn-*` playset fixtures; `edge/agent/src/edge.rs` cradle fixtures (native bridge,
  late join, FRR fallback, tunnel/firewall/NAT disclosures).
- Why deferred: The remaining piece waits on a steering surface that does not exist yet.
- Unblocks: A zebra-rs/cradle steering surface (e.g. SR-policy programming over the tee), or
  a sync-engine-owned injection channel the steering loop can drive.
- Confidence: high.

### ED-09 — SRv6: deferral lifted for the cradle plane (patch 62); VPP conversion range and any verb-level requirement remain
- Narrowed by patch 62 (2026-12-09): the cradle plane's control plane (zebra-rs) is
  SRv6-native (locators, EVPN-over-SRv6 encapsulation), and the cradle verb wiring of
  design §12.4 sits on that same model, so the project-wide "SRv6 is not used" deferral no
  longer applies to the cradle plane. No flexiWAN verb renders SRv6 constructs on any
  plane: the verb set carries no locator/SID/VNI fields, so there is nothing to map from.
- Still missing: (1) whether zebra-rs nexthop-object / seg6-encap routes survive linux-cp's
  conversion into VPP is unverified, and cradle-tee + linux-cp must remain mutually
  exclusive (double programming); (2) a design for any future verb-level SRv6 requirement.
- Evidence: PLAN §5.33 user decision "deferred on the premise that SRv6 is not used";
  phase5-design §1, §10, §12.4; `phase5-frr-vpp-sync-findings.md` item 1.
- Why deferred: (1) is a VPP-plane verification question; (2) has no requirement behind it.
- Unblocks: A requirement that uses SRv6 on a VPP plane, or a verb-level SRv6 requirement.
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

### ED-18 — VPP+DPDK egress scheduling via a kernel tc hop (proposal, not designed)
- Missing: A route to real egress scheduling on the VPP+DPDK plane without forking VPP. Sketch (maintainer proposal, 2026-12-08): the WAN port stays kernel-owned instead of DPDK-bound; VPP reaches it over a tap interface bridged/routed in the kernel; tc HTB on the physical WAN netdev schedules egress, classifying by the DSCP marks the VPP side already writes (patch 47), with HTB classes standing in for the original's subport/pipe hierarchy. Recorded as a proposal only — nothing is designed or implemented.
- Variants noted (maintainer question, 2026-12-08; verified against how each interface type transmits): AF-XDP transmit bypasses the kernel qdisc, so a mixed "LAN=DPDK, WAN=AF-XDP" layout alone does NOT let tc shape VPP's egress. Two workable mixed variants keep the LAN on DPDK: (a) the WAN as a VPP af-packet interface — its transmit goes through the kernel's `dev_queue_xmit` path, so tc HTB on the host netdev applies natively, at af-packet speeds (sufficient when the WAN line rate is the ceiling); (b) AF-XDP kept receive-only, with egress via tap → kernel bridge → WAN netdev (tc on egress) — preserves fast receive at the cost of a much more complex topology. Both are notes on this proposal, not designs. The maintainer designated variant (a) as the current leading candidate ("for now, option 1", 2026-12-08); variant (b) stays recorded as the fallback. The item's status is unchanged: proposal, not designed.
- Evidence: phase5-design §11.8's QoS alternatives (this proposal sits between "policer caps" and the HQoS re-port in weight: no VPP fork, but the WAN port exits the DPDK fast path).
- Why deferred: Proposal only, a future candidate. Recorded costs: that port leaves the DPDK fast path, so the WAN path's throughput ceiling becomes kernel+tap rates; an extra managed hop for Ansible and the watchdog; per-tunnel granularity bounded by DSCP keying (classes key on marks, not on tunnel objects).
- Unblocks: A deployment that hard-requires egress scheduling on the VPP plane (the §11.8 re-examination condition). Design work starts only then.
- Confidence: high (that this is a proposal record, not a design).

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
| Kernel-plane translator (VXLAN/GRE+xfrm, nftables) "not implemented" | PLAN §5.52(1) (implemented; QoS rendered as tc HTB since patch 60 and multilink steered at route level since patch 61 — only ikev2 remains notes — ED-10) |
| zebra-rs distribution form (".deb from releases") | PLAN §5.52(3) (corrected: flat apt repo; playbook rewritten — end-to-end apt run remains ED-05) |
| Multilink D1–D5 "not started" at each stage; score mode | PLAN 2026-12-04 notes (D1–D5 implemented and live-verified to the sandbox limit; score mode *dropped by decision*, SLA-only — not an open item) |
| Licensing layout; api-client AGPL→Apache change; `reference/` provenance README | PLAN 2026-12-04 licensing note; `LICENSING.md` (the golden-master question it left open was PP-01, resolved 2026-12-06 — see below) |
| PP-01: golden-master-derived AGPL question for backend/frontend | Maintainer decision 2026-12-06: the stance stands. The Rust code was re-created against the API contract without referencing or copying the original source, so backend/frontend/api-client remain Apache-2.0. `LICENSING.md` now records this as decided (patch 22) |
| PP-03: stale status lines in the docs | Patch 22 (2026-12-06): multilink design status header, `ansible/edge/README.md` verification status, and `docs/user-guide.md` §2 (EN/JA) updated to the 2026-12-05 first live VM run. Sub-item (c) needed no change: internal-design §4 (EN/JA) already describes patch 18's form login and server-side sessions correctly |
| PP-05: fleximanage-ui `prompt.md` never read; hirino-fork diff never taken | Closed as won't-do, maintainer decision 2026-12-06: the reference assets never need to be consulted (the React UI was already ruled out as a spec source, and the aikonlee fork is the reference) |
| PP-06: no vulnerability-reporting process | Maintainer decision 2026-12-06: reporting is private. `SECURITY.md` at the repository root points reporters to GitHub private vulnerability reporting / Security Advisories on irino/reflexion (latest `main` only, no e-mail route) |
| PP-02: Phase 0 physical checks (real-hardware base OS; earlier experiments' device connection) | Patch 51 (2026-12-08), closed on the maintainer's answers: (a) settled as a requirement, not a discovery task — reflexion supports Ubuntu 26.04, as already implemented and verified on the VM route, so the original appliance's base OS on real hardware does not need to be discovered. (b) Confirmed fact: the maintainer's earlier flexiEdge experiments never reached an actual device connection (not performed) |
| PP-04: golden master still contains the shapes that broke the Phase 1b generators (missing `operationId`, `AppIdentification` `_id`/`id`, YAML-contaminated enums) | Patch 52 (2026-12-08): cleaned, representation hygiene only — every change justified against the fork's source (full record in `docs/golden-master-decisions.md`, PP-04 section). (1) `GET /version` gained `operationId: versionGET`; all 155 operations now carry one. (2) The contaminated enums (6 locations, 10 values — the Phase 1b "9 repairs" was the spike's own count) were the golden master's own build artefact: `reference/build-golden-master.py`'s PyYAML (YAML 1.1) round-trip boolified the fork spec's unquoted `yes`/`no`/`on`/`off`; restored as quoted strings matching the fork's models/services (`Interface.dhcp`/`internetAccess` → yes/no, `DeviceSyncStatus.autoSync` → on/off, the dhcp-delete `force` parameter → yes/no). `DeviceResponseStatus` lost its null enum member (the fork emits `error: 'timeout'` or `null`; `nullable: true` already sanctions null, so the accepted set is unchanged). `PeerCryptoAlg`'s null turned out to be real behaviour as a *string*: the fork's `models/peers.js` `cryptoAlgsValues` contains `'null'` (ESP NULL encryption), so it stays, quoted. The api-client's three doc comments that had absorbed the contaminated readings were corrected and a unit test pins the real wire values (types were already `String`; no wire change). (3) `AppIdentification`'s `_id`/`id` were NOT deleted: the fork's model and POST handler show both are real, distinct wire fields (`_id` = the MongoDB (sub)document ObjectId, exactly 24 hex; `id` = the identification's own identifier — the lookup key of the custom/imported operations and the field projected in list responses; equal to `_id` for custom entries, the imported list's identifier for imported ones). Deleting either would have changed consumers' reading of actual payloads. The spec change is hygiene only (the missing `type: string` on both, plus descriptions), and the mapping + codegen guidance are recorded in the decisions doc: generators that keep `_id`/`id` distinct (e.g. openapi-typescript) generate the schema as-is; progenitor/typify still collide on this one schema, where the recorded mapping is the hand-written client's (`_id` → `id`, `id` → `legacy_id`). Re-verification: openapi-spec-validator 0.9.0 validates the cleaned spec; openapi-typescript 7.13.0 generates the full document; progenitor 0.17.1 on reduced documents passes the previously-breaking shapes (the `/version` contrast pair reproduces the original "missing operation ID" error without the fix and generates with it; the enum schemas and the dhcp-delete operation generate) and fails only on the documented `AppIdentification` name collision — plus its separate pre-existing `response_types.len() <= 1` limitation on multi-body operations, whose trigger this work isolated (not a spec defect; error bodies are real). Backend and api-client suites green (no deviations reconciliation was needed — the cleaned shapes do not intersect the annotated comparison surface). Verification level, stated plainly: fork source + parser + generator evidence; no live Node-backend run was performed. The same patch also fixes two pre-existing patch-50 doc comments in `backend/src/resources.rs` that failed the backend doc gate (private intra-doc links, the patch-32 class), with `backend/openapi.json` regenerated (the two description strings only — doc comments feed the utoipa descriptions) |
| AG-03: System Checker has no auto-fix (checker was read-only) | Patch 53 (2026-12-08), on the maintainer's decision to implement within a safe scope: the checker now offers a per-check auto-fix for exactly the lines whose fix is reversible, idempotent and non-disruptive. Fixable: **Hugepages** — write 1024 to `/proc/sys/vm/nr_hugepages` at runtime (the runtime half of the original's fix; the granted value is read back and reported), gated: withheld while the `vpp` service is active, because a running VPP only takes pages at start and allocating 2 GiB under it buys nothing until it restarts; **Service \<unit\>** — `systemctl start` for a probed unit (`vpp` / `frr` / `zebra-rs` / `reflexion-agent`) that is inactive or failed (transitional states get an explanatory note, not a button). All fixes are decided by `sysinfo::evaluate` from the gathered facts (`Check.fix` / `fix_note`), need root (withheld with a note when the UI does not run as root), and run only from the checker's Fix button through a POST confirmation page (`GET`/`POST /checker/fix`, the Advanced danger-zone pattern); the POST re-evaluates and resolves the posted check name to the currently offered fix, so no client-supplied value reaches a command, and the unit name is additionally refused unless it is one the checker probes. After an attempt the line is re-evaluated and its fresh verdict is flashed with the fix's summary; failures report the command's error verbatim. Everything else stays advice-only, by the settled scope rule: Operating system (an upgrade is not reversible), CPU cores / Memory / Network interfaces (hardware), Disk (freeing space means deleting data), Management backend (network configuration or a server-side change). Internal design §4 and user guide §3 (EN/JA) updated |
| AG-04: Agent UI has no TLS (plain HTTP only) | Patch 54 (2026-12-09), on the maintainer's decision to mirror the backend's certificate scheme: the UI's single port now serves HTTPS when a certificate pair is configured — `--https-cert` / `--https-cert-key` flags, or `REFLEXION_UI_HTTPS_CERT` / `REFLEXION_UI_HTTPS_CERT_KEY` environment variables (flag wins, the agent's usual order; the Edge playbook feeds the env form via `edge_agent_ui_https_cert` / `edge_agent_ui_https_cert_key`). The tri-state is the backend's (`backend/src/tls.rs`, BE-06): neither set → plain HTTP only, stated in the startup log; both set and loadable → HTTPS; only one set, or a file unreadable / unparseable / not pairing → startup fails with the file named. TLS terminates with rustls in front of the unchanged hand-rolled HTTP/1.1 handling (`UiTlsSettings` in `ui.rs`; the crypto provider is pinned to `ring` from the start, the backend's patch-31 lesson), via tokio-rustls — no axum/hyper, no system OpenSSL. Deliberate difference from the backend, forced by the shape: the backend has two listeners and redirects HTTP→HTTPS 307; the UI has one port, so while a pair is configured the port speaks TLS only (no plain HTTP alongside, no redirect — an `http://` bookmark stops working). Session cookies gain the `Secure` attribute while TLS is active; login/session behaviour is otherwise unchanged, and the bind rules are untouched (a password-less UI with a pair still binds loopback only, now over HTTPS). Tests: the tri-state and path resolution as unit tests, plus end-to-end — a verified rustls handshake against the fixture CA, the login flow over TLS asserting the `Secure` session cookie, and a plain-HTTP regression run; fixtures mirror the backend's (`edge/agent/tests/fixtures/tls/`). Internal design §4 and user guide §3.1 (EN/JA) updated |
| AG-05: fwagent `configure` tree not implemented | Patch 55 (2026-12-09), reversing the patch-19 decision on the maintainer's instruction: the router branches are implemented — as a second *producer* of desired state, not a second writer. `configure router interfaces create/delete` and `configure router span create/delete` edit the local request store (`local-requests.json` in the state directory, `edge/agent/src/localcfg.rs`) and converge the union of the applied (backend) set and the store through the same sync engine the channel uses; the engine construction moved to `cli::build_engine`, shared verbatim with the daemon. New local-only verbs (`add-local-interface` / `remove-local-interface`, `add-local-span` / `remove-local-span`) render through the normal translation layer: on VPP data planes a tapv2 device with a store-allocated id (`create tap id <n> host-if-name …` — the explicit id, verified against the pinned 27.02 tree, makes the name `tap<n>` deterministic, and the self-describing request lets a delete render its teardown standalone, which is how the delete converge's resulting plan carries `delete tap tap<n>` to the target), on kernel-family planes an `ip tuntap` device whose create/delete lines invert mechanically in the real target; the interface registers in the translation's interface table, so same-set policies and spans can reference it. OSPF announces the address into area 0.0.0.0 and BGP into the set's BGP configuration when one exists (noted when none), mirroring the original's unconditional announcements against its live daemons; on the zebra-rs plane both land in the YAML document. Precedence mirrors the original's actual relationship to flexiManage — the original's imperative changes (`fwagent.py`'s `handle_cli_command` → `fwutils` / `fwrouter_api`) never enter the stored configuration, and a start-router rebuild drops them: backend configuration is authoritative; a backend `sync-device` push retracts the local slice in the engine diff and clears the store, incremental jobs leave it in place, and `reset` / clear-configuration remove the store with the rest of the applied state. Disclosed differences, each noted in the affected plan: the fork's VPPSB tun flavour (its default) and `--no-vppsb` have no upstream equivalent (tapv2 is always a tap with a host side; upstream has no tun device type — the pinned tree ships no tun plugin); the original's create-time feature attach (NAT/firewall/QoS/multilink via `apply_features_on_interface`) is imperative, here features are declarative; the delete is keyed by `--dev-id` (the original keys on `--vpp-if-name` — that spelling is accepted and resolved against the store); `--addr NONE` with OSPF on announces nothing instead of failing against the daemon. The branches whose target genuinely does not exist keep patch 19's per-path answers: `pppoe interfaces …` (no PPPoE subsystem — the original writes the daemon's pppoe manager state), `jobs update` (no local jobs database — the original updates `.jobs.sqlite` rows), `agent connection recovery stop` (no recovery-netplan watchdog — AG-10). Tests: store round-trip/upsert/merge, the four verbs' translation on VPP/kernel/zebra planes (incl. NONE address, overlong host name, in-set and standalone teardown, span source resolution via name map and interface table), CLI end-to-end create/delete/span against the file target, validation errors, the not-supported paths, and the channel's store-clearing on a configuration push. (Span source resolution order: the local device's own name, then the name map, then the interface table.) Internal design §4 (EN/JA) updated. Live execution of the new plan lines against a real VPP remains ED-02's, like every other plan section |
| AG-06 (applications part): no applications (add-on) subsystem | Patch 56 (2026-12-09), on the maintainer's decision for the hybrid form: applications are a job-driven lifecycle beside the sync engine (`edge/agent/src/applications.rs`), as in the original — the five verbs (`add-app-install` / `remove-app-install` / `add-app-config` / `remove-app-config` / `exec-app-action`) run against a registry persisted in the state directory (`applications.json`); the backend's `aggregated` wrapper is dispatched sub-request by sub-request; application requests inside a sync set are partitioned out and run after the configuration converged; statistics ride `get-device-stats` as `application_stats`; `start/stop -a`, the default application stop in `stop`, `show --database applications` and the reset uninstall are wired. Two kinds. *Host-resident* (monitorntop only): the ntop package set and the PF_RING module are host provisioning (the opt-in `edge_ntop` role of the Edge Ansible — keyring + deb822 sources, not the original's apt-key flow, which 26.04's apt no longer ships); the agent manages the ntopng service, `ntopng.conf`/`ntopng_db.json` and the tap/SPAN mirroring through the AG-05 local request store, fails install explicitly when the packages are absent, uses PF_RING when the module is loaded and notes a plain-capture fallback when it is not, and proxies the original's five REST actions for `exec-app-action`. *Container* (remotevpn and general add-ons): Docker (the opt-in `edge_docker` role installs docker.io), driven through the `docker` CLI; for remotevpn the agent generates the configuration directory from the job parameters (server.conf, the five certificate files at 0600 for key material, the auth/up/down/client-connect hooks, a client-routes snapshot) and runs OpenVPN in a host-network container with the original's tap + tc-mirror wiring through the local store; the user-auth hook is a shell port of the original's `auth.py` (JWT `server` claim allow-list, POST to `{server}/api/auth/tokens/verify` with the device info merged in, TLS verification skipped for `local` servers). The hybrid form was chosen after an obtainability survey: flexiWAN's application catalog is a backend database behind its defunct cloud service (no living store), only the two bundled Python plug-ins exist, and both break on 26.04 as-is (apt-key installers, a dead package repository). Conscious deviations, recorded in internal-design §4: no cross-API rollback for aggregated jobs or sync sets; client routes are a configure/start-time snapshot (no per-connection OSPF/BGP-learned routes); monitorntop's uninstall leaves the host packages (the playbook's shared provisioning) where the original removed them; the remotevpn default image `kylemanna/openvpn` is unverified (no Docker daemon in the development environment — lifecycle logic is covered by scripted fakes: fake docker/systemctl runners and a fake REST client, install→configure→start→stats→stop→remove for both kinds plus the absent-prerequisite error paths; agent gate green at 277 lib + 4 bin tests). AG-06's other two subsystems (LTE/WiFi ownership, connection-recovery watchdog) were split into the new open entry AG-10, so the open count is unchanged. A register correction: AG-06's evidence named the `add-application` verb — that verb is the router API's traffic-identification (application classification) verb, not an add-on verb; the add-on surface is the five verbs above (ED-11's area is the classification side) |
| AG-07: `cli` offline-only; `daemon -c/-d` accepted but not read; dump breadth not replicated | Patch 57 (2026-12-09), implementing all three parts on the maintainer's decision. (a) **Live injection** (`edge/agent/src/inject.rs`): the no-RPC architecture stands — `cli … inject_requests` writes the request set to `<state-dir>/inbox/<id>.json` (stage + rename); the daemon's watcher thread dispatches each request through `client::handle_request`, the same entry as a backend job, and writes `<id>.result.json` with per-request replies and the original's return-value shapes (a set → `{"ok": 1}`, a single request → its reply body, a failure without `ignore_errors` → `{"ok": 0, "error": …}` and the rest unexecuted, exactly the original's semantics); the CLI waits 10 s (interactive lines 3 s, then queueing mode) and prints the established report lines and the `return-value-start … return-value-end` line. Documented deltas vs the synchronous Pyro RPC: the inbox is a queue (a set injected with no daemon running is processed at the next start instead of refused "Device management not running"), delivery is at-least-once (safe: every verb is idempotent through the sync engine), and the daemon translates with its own plane settings, so the CLI's `--plane`/`--dataplane`/`--ifname` are validated and noted, no longer tuning anything (offline validation stays with `plan`; the old offline `execute_requests` path is removed). `-t` templates now accept the original's YAML in addition to JSON: structural substitution over the parsed `params` replicating `fwutils.replace_file_variables` (`__NAME__` whole-object replacement with `name`/`tamper` removed, `__NAME__field…` walks with any string prefix kept), with the `devices:` hardware section selected from DMI vendor/product (the data `lshw` reported) merged over `devices.globals`. (b) **Daemon files** (`edge/agent/src/daemonconf.rs`): both files are now read (YAML; the debug conf deep-updates the same key space). Applied: `agent.server` (flag wins), `agent.uuid` (machine-id override), `agent.message_transmission.delay_between_chunks` (clamped 10–5000 ms as the original's `calc_msg_chunk_interval`, pacing chunked replies), `daemon.standalone` (no connection, no registration needed, injections still processed), `agent.requests.ignored` (answered `ok: 1` unprocessed at the receive point — channel loop and inbox — as the original's loop does). Settings requesting the state this agent is already in (certificate verification kept on, debug off, the UI enabled, absent subsystems' switches off, empty debugger list, profiling off) are accepted with a printed note. Everything else fails the daemon start, each naming the setting and reason: `agent.token`, `bypass_certificate: true`, `debug: true`, `daemon_socket`, `logical_interface_ip`, `monitor_wan.*`, `fqdn_resolver.*`, `watchdog.deadlock.*`, `watchdog.connection.enabled: true` (AG-10), `vrouter.api_read_timeout`, `edgeui.enabled: false`, the STUN/PPPoE/autosense/wan-monitor feature switches, a non-empty debugger-interface list, `profiling.enabled: true`, and any unknown key at any depth. `client::run` keeps its signature (the backend e2e harness calls it); the settings ride the new `run_with_settings`. (c) **Dump breadth** (`edge/agent/src/dump.rs`): the original's full probe table (111 probes: `g_dumpers` + the `dump_all` additions) is reproduced through the `CommandRunner` seam (fake-scriptable in tests). VPP command spellings are the pinned 27.02 upstream ones (`show ikev2 …`, `show classify tables`, nat44 without `verbose`, `resolvectl` for the removed `systemd-resolve`); `vpp_acl_dump` maps to `show acl-plugin acl`, the 1:1-actions probe to the LAN-NAT plug-in's `show reflexion-lannat`; the `fwagent show …` probes reuse the CLI's own renderers; `fwagent_conf` is a state-dir whitelist copy (identity/token/password/simulator/inbox material excluded by construction and stated in its `_contents.txt`). Every probe yields a member: failures carry the failure text, empty copies a `_missing.txt`, oversize files (>16 MiB cap) a `_skipped.txt`, VPP probes with VPP down a recorded "vpp not running" (the original silently skips them), and subsystems that do not exist here a recorded unavailable with reason (autosense, PPPoE, hostapd ×2, LTE files, application dump hooks, fwagent_logs' file layout, tap-inject ×2, DPDK HQoS ×2, fwabf link/attach listings). `probe-index.txt` lists all dispositions; full-only additions are the rotated-log copies and the VPP core-dump *listing* (binaries never copied). Full dumps are named `fwdump-<host>-full-<ts>.tar.gz`; `write_dump` applies the original's keep-last-3 retention per type after the write (the original prunes before creating, so its on-disk count can transiently reach 4). Verified: agent gate green (fmt/clippy/test/doc) at 301 lib + 4 bin tests — injection round-trip/failure-ordering/ignore-errors/ignored-verb/watcher tests against a fake-daemon harness, daemonconf disposition tests over the original's sample files, probe tests over a fake runner (gate on/off, unavailable recording, retention) — plus a live-binary smoke (standalone daemon processing queued and fresh injections, bad conf refused by name, dump with probe index) |
| AG-08: LTE / Linux-owned device types are notes-only in the translator | Patch 58 (2026-12-09), resolved by the maintainer's policy decision and the resulting behaviour alignment — **not** by implementing modem support. The decision: no specific modem hardware is targeted, so LTE/WiFi is delegated to the kernel; the agent grows no modem tooling (no ModemManager/QMI/AT commands, no SIM/APN/band control, no WiFi mode/SSID management). Behaviour aligned to it: `add-interface` with deviceType `lte`/`wifi` no longer emits the misleading "deferred to a later slice" note (the other non-DPDK types keep it — they were never this item's subject); the device registers in the translation's interface table under its kernel name and is configured like any other kernel-owned interface — static v4/v6 addresses and link-up as host `ip` commands on every data plane (the device never enters VPP), DHCP noted as acquired on the device itself, multilink labels noted as not generated (a VPP-plane feature), and a same-set `remove-interface` renders the mirror teardown. `add-lte` — modem control end to end in the original (validate the modem and the SIM, apply the slot configuration, connect to the provider) — is answered with the policy itself in the plan notes, not with a promise that an applier configures the modem. The LTE/WiFi read/action verbs keep their shapes by design (AG-09's item (3) closed the same way): `get-lte-info` / `get-wifi-info` return the backend's no-modem shapes permanently, and `reset-lte` / `modify-lte-pin` fail naming the policy instead of implying missing hardware support. AG-10 is narrowed to the connection-recovery watchdog. NetworkManager reservation, recorded with the decision: using NetworkManager (`nmcli`) as the channel for instructing the kernel — above all for connection bring-up that raw `ip` commands cannot express — is permitted; the range the translation currently emits is covered by the existing host path, so the NM implementation itself is registered as the new open item AG-11, to be taken up when a concrete need appears. Modem-specific tooling stays out under any reading of that permission: the agent's scope is what NetworkManager can treat as a kernel network device. Tests: translator tests for the LTE/WiFi treatment on the VPP and kernel planes (incl. DHCP, same-set remove, the `add-lte` answer, and the untouched note for other non-DPDK types) and the client handler test for the reworded modem answers; agent gate green at 307 lib + 4 bin tests |
| AG-10: missing subsystem vs the original: connection-recovery watchdog (intentional-deviation) | Patch 59 (2026-12-09): the watchdog is implemented (`edge/agent/src/recovery.rs`), in the reflexion mapping of the original's design (traced in `fwwatchdog.py` / `fwrecover_connection.py`: the connection loop reports every connect attempt's outcome; a persisted failure counter ignores the first failure; from the second, a recovery ladder starts — stop-router within `watchdog.connection.router_cfg_window` (default 240 s, 0 disabling the whole recovery), recovery netplan, autosense factory reset, reboot — each rung granted two further failed attempts, the state persisted throughout). The ladder collapses to the one recovery this architecture has: the previous applied configuration. The sync engine now snapshots the displaced applied state on every successful change (`applied-previous.json`) and fires a configuration-applied hook the daemon uses to stamp the watchdog's change time; the channel feeds each attempt's outcome to the watchdog (its record, `recovery.json`, is re-read on every feed and persisted on every transition, so an armed episode survives an agent restart, including one the bad configuration causes); from the second consecutive failure, with the change inside the window and a snapshot present, it re-converges to the snapshot through the engine (`SyncEngine::rollback_to_previous` — the watchdog is a trigger, never a second writer; the rollback neither rotates the snapshot nor fires the hook) and is judged by the reconnect outcomes (two more failures → FAILED; a success → RECOVERED, cleared when a backend push supersedes the rolled-back configuration). `watchdog.connection.enabled` / `router_cfg_window` move from patch 57's startup-failure list to APPLIED in `daemonconf` (defaults unchanged: on, 240 s; a negative window fails the load by name). `show --watchdog connection` reports the persisted state name and record; `configure agent connection recovery stop` disarms the record and, while a rollback is in effect, re-applies the displaced request set through the engine — the original's standalone stop-recovery operation (which restores the netplan files recovery silenced without touching the daemon's state machine) over this agent's stores. Conscious deviations, recorded in the module and internal-design §4: the netplan / autosense / reboot rungs have no equivalent (no agent-owned netplan files, no autosense subsystem, no host-reboot authority), so a rung that cannot start or exhausts its trials lands in FAILED, the original's exhausted-ladder state; the original's WAN-monitor veto (no recovery while the internet is reachable) has no probe to consult here (the ML-07 quality monitor measures link quality, not internet reachability), so recovery proceeds on reconnect failures alone; every failed handshake counts as an attempt, where the original counts only attempts that drew no response; RECOVERED arms like IDLE for a fresh failure sequence, where the original's update path has no active rung left to feed (and its dispatcher swallows the exception, so nothing happens there either). Verification boundary: the flows are covered by the pure state-machine tests, the sync snapshot/rollback tests, and the channel-feed test over the file target (arm → rollback → reconnect → recovered; arm → two trials → failed; window expiry; window 0; operator stop restoring the displaced set) — no real network was reconfigured in the development environment; live behaviour on a device is ED-02's. Agent gate green at 327 lib + 4 bin tests |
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
| ED-03 (LAN-NAT half): LAN NAT 1:1 has no upstream VPP mapping (fork-only `nat44_1to1_*`) | Patch 45 (2026-12-07): resolved by reflexion's own VPP plugin `edge/vpp-plugin-lannat/` (AGPL-3.0-or-later), per the maintainer's decision to implement it the plugin way (the multilink model) — not an approximation on upstream nat44 and not a VPP patch. The plugin's `reflexion-lannat` node sits on the ip4-unicast arc after `acl-plugin-in-ip4-fa`, before `ip4-lookup` (the original's ordering: after firewall, before route lookup); the shared-loopback de-NAT falls out of the same node seeing the return matches as output matches on the loopback. The fork's encoding is NOT reproduced: upstream's `acl_rule` has no `user_value` field, so the plugin keeps the (src, dst) prefix-pair -> action table internally and matches in-plugin; the fork's semantics are reproduced exactly (actions array replaced as a whole, clear-all delete; two actions per rule — forward (source.action, destination.action), return (destination.match, source.match) with the return lengths taken from the ACTION prefixes, the fork's quirk; forward matches are input matches on the LAN interface, return matches output matches on the loopback). API: `reflexion_lannat_action_add_del` / `reflexion_lannat_attach_detach_match_acls` + `reflexion_lannat_action_dump` / `reflexion_lannat_attach_dump` (CRCs in the plugin's `.api.json`, mirrored in the `vppgen` module doc). Agent side: `vppgen` typed encoders (byte fixtures) and `realtarget`'s `lan_nat_converge` seam (plan src/dst lines paired into rules, loopback name resolved from the plan's `169.254.0.1/32` vpp_cli line, convergence planned as a pure function from the plugin's dumps; a plan with no lan-nat lines converges the plugin to empty, which is the delete path). Evidence: warning-free plugin builds against BOTH pinned trees (26.06 and 27.02) and a live smoke against the extracted VPP of each tree (13 checks: load, API registration, configure the translator's example policy, dump readback byte-equal, show CLI, detach + clear-all converging to empty; on 27.02 the arc order acl-plugin-in-ip4-fa -> reflexion-lannat -> ip4-lookup was measured via `show features`). Agent gate: fmt / clippy -D warnings / 216 lib + 4 bin tests / cargo doc gate all green. NOT traffic-verified: packet translation under real traffic remains ED-02 / Phase 6. (ED-03's remainder was closed by patches 46–48 — see the next row.) |
| ED-03 (remainder): IKEv2 fork-only settings (replay-check window, IKE lifetime, PFS) and the QoS upstream mapping | Patches 46–48 (2026-12-08). Patch 46 investigated the gaps against the pinned upstream source (FDio/vpp `84d995637`) and recorded the coping strategies in phase5-design §11.8; the maintainer confirmed both recommendations on 2026-12-08. Patch 47: QoS plans degrade gracefully instead of failing — the converter derives the inbound bandwidth (`rx-kbps`) from the add-interface `bandwidthMbps` params (fork default 100 Mbps, disclosed when used), and the real target converges classification (egress map), DSCP marking and inbound policing for real at the `VppApiOps::qos_converge` seam (typed `vppgen` encoders, byte fixtures; record-based convergence, delete = converge to empty). The unapplied lines — outbound scheduling parameters and the classification-policer attaches (the fork's `classifier_acls_set_interface_policer` has no upstream counterpart; `policer_classify_set_interface` sets a table index instead) — are counted in a conversion note naming why. Patch 48: the converter emits `set ikev2 profile <name> anti-replay-window 512` as a `vpp_cli` line (512 = the power of two nearest the original's 448; disclosed in the plan notes), and the real target defers that line family until after the profile's binary-API creation, suppressing it for a profile the same plan deletes — so the delete path never runs it against a gone profile. RESIDUAL LIMITATIONS (accepted, recorded here so they are not rediscovered): (1) no outbound hierarchical scheduling on the VPP planes — upstream VPP has no egress scheduler (the HQoS code was removed upstream after 20.01); policers cap, they do not schedule. The designated equivalent for the non-VPP+DPDK planes is tc HTB under ED-07 (maintainer decision 2026-12-08). (2) No IKE SA lifetime concept upstream — IKE rekey timing is the peer's; warn-and-accept kept. (3) PFS cannot be initiator-enforced from the profile's ESP transforms (no DH field); peer-initiated PFS is honoured; warn-and-accept kept. Live execution on a real VPP remains ED-02, as for the rest of ED-03's surface |
| BE-03: no generated-OpenAPI / CI diff of the Rust backend against the golden master | Patch 49 (2026-12-08): implemented. The backend generates its own OpenAPI with utoipa (`backend/src/openapi.rs`; committed artifact `backend/openapi.json`, regenerated by `cargo run --bin gen-openapi -- openapi.json`) and `backend/tests/openapi_diff.rs` diffs it in CI (`.github/workflows/backend.yml`): operation sets must equal the golden master's (155 ops; the two deliberate device extras allowlisted) and the literal `app.rs` router (157 ops / 102 paths), and the annotated surface's schema shapes and success statuses must match. Annotation is precise where Rust types exist — the auth handlers (register/verify/login request bodies, the fixed response shapes as DTOs), the typed create/select bodies in `resources.rs`, device registration — and honestly free-form everywhere else: the document collections exchange schemaless JSON, so their generated schemas are empty and only paths/methods are compared (no precision is faked for the generic CRUD machinery). The initial diff's triage: no clear backend bug surfaced (nothing was bent to match the spec); ten divergences are recorded as deliberate in `backend/openapi-deviations.yaml` (required-ness enforced in validation code rather than types — register, the two select bodies, login and public-config responses; the response bodies the golden master leaves undeclared — register, verify-account; and the previously recorded api-client-coverage disagreements — organizations create, tokens create, organizations summary), and one is recorded as UNDECIDED for a maintainer decision: POST /api/members' request shape (the fork's invite fields `userRole`/`userPermissionTo` are silently dropped by the backend's reduced `CreateMemberBody`; also listed in `docs/golden-master-decisions.md`). Unrecorded divergences and stale deviation records both fail the diff. Patch 50 (2026-12-08) then resolved that UNDECIDED item by implementation, on the maintainer's decision: `POST /api/members` adopts the fork's invitation payload, with the userRole mapping and per-field handling recorded in `docs/golden-master-decisions.md`; the only members divergence left is the deliberate record for the legacy free-form `role`/`group` fields the generated schema additionally declares |
| ED-07: Kernel/cradle dataplane QoS and multilink are notes-only | QoS half: patch 60 (2026-12-09) — the tc HTB mapping recorded in phase5-design §12.3 (egress HTB tree per WAN interface, DSCP classification with pedit marking, ingress policer at the RX rate; the traffic map and the classification policer's per-importance thresholds counted as notes — traffic-identification metadata, ED-11; tc lines converge by teardown-and-rebuild in the real target). Multilink half: patch 61 (2026-12-09), on the maintainer's decision that the kernel plane should have multilink too, resolving the §12.3 proposal's three open points in the proposal's direction. (1) Routing authority: agent-owned `ip rule`s and dedicated tables are accepted, in an allocated band documented in design §12.3 — rule priorities 20000–20052 and tables 200–252 (53 steered rules; the kernel's own rules sit at 0/32766/32767 and tables 253/254/255 are reserved; FRR and zebra-rs install routes into main only and allocate no fib rules in anything this repository generates); a larger rule set is a conversion error, never a silent drop. (2) Load balancing: ECMP (kernel flow-hash multipath) is the route-level equivalent of the VPP form's per-packet selection; the semantic difference is disclosed wherever the policy is described — design §12.3 and a conversion note on every load-balancing policy — not hidden. (3) wan-rx attach: not expressible at route level; such rules degrade with a counted note, as with other unmappable elements. Implementation (`edge/agent/src/kernelml.rs`): the translator keeps the policy and tunnel-link lines on kernel plans as the steering input; per prefix rule, one agent-owned rule + table whose route is the selected link (tunnel peer or WAN gateway as `via`), ECMP nexthop lists for load-balancing, a blackhole route for the drop fallback, and rule removal for by-destination. Selection reuses ml-core (the agent now depends on it): priority = first usable label, link-quality = the shared Engine (same SLA eligibility, hysteresis and best-effort fallback as the VPP form), load-balancing = the usable set; usability is the device operstate, quality feeds link-quality only. The override-default-route gate is ml-core's. Two application paths: at sync time through the real target (quality from persisted samples no older than 10 s), and a resident steering loop re-reading the applied state each ML-07 monitor tick and reconciling idempotently — the loop only ever touches its own band. Steering state persists in `kernel-multilink.json`. Fail-safe: quality older than 10 s is never used; an unreadable applied state or three consecutive failed reconciles retract the whole band back to plain routing rather than leaving stale steering. Policy-level load-balancing group rotation is not reproduced (a packet-level mechanism; groups are tried in declaration order) — recorded in design §12.3. CRADLE: the steering is NOT applied — cradle's forwarding is its own eBPF pipeline (XDP→TC→egress) fed routes by zebra-rs over the gRPC tee and never consults kernel policy rules (`phase5-dataplane-comparison.md`), so cradle keeps a precise note and its multilink remainder is folded into ED-08. Verification: steering decisions and reconcile are tested against a stateful fake kernel and fake quality feeds (priority install + idempotent reconcile, link-quality hysteresis switch and best-effort fallback, by-destination/drop, ECMP set tracking, band-external rules never touched, fresh-vs-stale quality at the target, steering-cycle install/retract) plus a sync-engine integration test; agent gate green at 348 lib + 4 bin tests. NOT live-verified: real route manipulation is impossible in this environment (no cap_net_admin); live behaviour joins ED-02 / Phase 6 |
| Organisation-create 500 (`reading 'rules'` / notifications seed) | PLAN §5.13 (root-caused; Rust backend does not reproduce it — golden-master-decisions item 14) |
| defaultOrg-absent 500s as "measured behaviour" | PLAN §5.24 (found to be a wrong contract-test assumption; fixed to fork's real empty/aggregate behaviour) |
| Official-compose Node version question; mongo-init TODO (§5.8) | PLAN §5.10 (Node 16 works) + §5.13 (seed ported into Ansible) |
| Agent local web UI "queued, not started" (2026-12-05 queue note) | PLAN patches 17+18 (implemented: checker/interfaces/settings, then full flexiEdge-style UI with form login, Home/Troubleshoot/Advanced — residuals are AG-03/AG-04/AG-01 only) |
| fwagent CLI parity | PLAN patch 19 (implemented incl. fwkill); the `configure` tree followed in patch 55 (AG-05, see above), the applications subsystem in patch 56 (AG-06, see above), live injection / daemon config files / dump breadth in patch 57 (AG-07, see above) and the connection-recovery watchdog in patch 59 (AG-10, see above) — no documented deviation remains on this surface |
| Edge Ansible playbook bugs found on first VM run | PLAN patches 15 (fdio keyring) + 16 (agent-unit Jinja newline) — fixed and formalised |
| SQLite standalone "option to keep" (§0 item 5) as a *design-only* item | Implemented (BE-05) — only its deployment/operations side remains |

*End of inventory.*

