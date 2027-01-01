# reflexion architecture (external design)

This document describes the system as seen from its boundaries:
the components, the contracts between them, and the models
those contracts carry. Component internals are in
`internal-design.md`. Where a contract decision came from an
investigation, the record is cited; the records live under
`docs/` and are the evidence, this document is the
specification.

```
                Northbound REST API (golden master)
  browser / desktop ─────────────►┌──────────────┐
  (frontend, Dioxus)              │   backend    │ PostgreSQL + JSONB
                                  │              │ or embedded SQLite
  edge agent ── register (HTTPS)─►│  device API  │
  edge agent ══ device channel ══►│  (WSS jobs)  │
                (WebSocket)       └──────────────┘
                     │
              sync-device request sets
                     ▼
  ┌─────────────────────────────────────────────────┐
  │ agent: translator ─► EdgePlan ─► sync engine    │
  │        ─► PlanTarget ─► control plane (FRR /    │
  │        zebra-rs) ─► kernel FIB ─► linux-cp ─►   │
  │        VPP (DPDK / AF_XDP)   or: kernel FIB     │
  │        forwards directly, or cradle-rs (eBPF)   │
  │        multilink: ml-core ◄─► reflexion-fwabf   │
  │        VPP plugin (VPP data planes only)        │
  └─────────────────────────────────────────────────┘
```

## 1. Components and their contracts

| Component | Contract it offers | Contract it consumes |
|---|---|---|
| backend | The Northbound API (golden master); the device API (registration + channel) | The store (PostgreSQL/SQLite); SMTP for verification mail |
| frontend | The operator UI | The Northbound API via the `api-client` crate |
| api-client | Typed Rust access to the Northbound API | The golden master shapes |
| agent | Converges an edge host to the backend's request sets; reports statistics | The device API; the dataplane surfaces (VPP CLI/binary API, vtysh, `vtyctl`, host commands) |
| ml-core | The multilink decision: given ACL/FIB results and quality inputs, a per-packet decision and the control tables | Nothing (pure, VPP-independent) |
| vpp-plugin-multilink | The `reflexion-fwabf` feature node; an fwabf-compatible CLI and binary API | VPP (26.06 / 27.02), the acl plugin, `ml-core` |
| Edge Ansible | A boot-ordered edge host on Ubuntu 26.04 | The packaged layouts of VPP / FRR / zebra-rs; the agent binary |

## 2. The Northbound API and the golden master

The management API contract is a single OpenAPI document, the
**golden master** (`reference/golden-master.yaml`): **155
operations, 100 paths, 171 schemas**, version string
`6.5.1-reflexion.1`. It was derived from the aikonlee fork's
OpenAPI (v6.5.1, commit `0fc7616`) — chosen because the fork is
a strict superset of upstream v6.3.37 — and then corrected,
item by item, against the *measured* behaviour of both real
backends. It is a contract, not a copy of either backend's
document: where the two backends disagreed, the fork's
behaviour is the reference; where both documents were wrong
against their own code, the code won.

Compatibility is enforced, not asserted:

- the backend's contract tests (`backend/tests/contract.rs`)
  exercise the operations against the golden master shapes;
- the API client's model tests pin the exact wire shapes of
  the types it carries, so spec drift surfaces as test
  failures;
- the frontend was built first, against the *Node* backends,
  as the reference client — the Rust backend then had to
  satisfy a client that had never seen it.

How each of the 21 measured differences was resolved is
recorded in `docs/golden-master-decisions.md`, on top of
the raw measurements in `docs/golden-master-diffs.md`;
the fork-vs-upstream comparison that selected the base is
`docs/aikonlee-vs-upstream-diff.md`.

### 2.1 Authentication (measured, partly undocumented upstream)

- Login is `POST /api/users/login` with `{username, password}`.
  The upstream OpenAPI does not describe this operation at all.
- The JWT is returned in the **`Refresh-JWT` response header**;
  the body is only `{name, status}`. Any later response may
  carry a rotated token in the same header; an **empty** header
  value means "no rotation" and must be ignored (adopting it
  erases the session).
- Authenticated requests use `Authorization: Bearer <jwt>`.
  An `APIKEY` header alone does **not** authenticate user
  endpoints (401, measured) — despite the OpenAPI security
  scheme suggesting an OR.
- Registration is `POST /api/users/register`, followed by
  e-mail verification (`POST /api/users/verify-account`).
  The registration site count travels on the wire as
  `numberSites` (the fork's route maps it to its `numSites`
  model field); the backend also accepts the legacy name.
- Successful DELETEs may answer with an empty body.

The measurement record is `docs/auth-verification.md`.

## 3. The device protocol (backend ⇄ agent)

The device-facing contract is the original flexiEdge
protocol, reimplemented on both sides.

**Registration.** The agent posts to
`POST /api/connect/register` with the organization
registration token, its machine id/name, the agent (protocol)
version and its interface list. Interface `devId`s are
validated server-side (PCI / USB / VLAN forms); unsupported
ones are filtered out, and registration fails if none survive.
The answer carries the device token and the broker (`server`)
to connect to. The agent presents the *protocol* version it
implements (6.5.1) as its version: backends gate registration
and the channel handshake on that version's major.

**Channel.** A plain WebSocket (no socket.io) to
`wss://<broker>/<machineId>?token=<deviceToken>`, with
`User-Agent: <name>/<version>` and an `Origin` header set to
the broker's own origin — the Node backend's handshake checks
the origin and closes the upgraded socket with a stray 401
without one. Only registered *and approved* devices are
accepted. The backend keeps the channel with WebSocket
ping/pong and polls statistics; statistics are never pushed.

**Frames.** JSON envelopes `{seq, hostId, msg, jobid}`.
`seq` is an opaque string (`"<counter>:<random8>"` in the
original) echoed verbatim. Requests are `{entity, message,
params}` objects; responses carry `msg = {"ok": 1, ...}` on
success and `ok: 0` on failure — integers, compared strictly
by the job broker. The verbs the agent answers include:

- `sync-device` — a configuration job; `params` holds the
  **request set** (section 4) and optionally a full-sync
  directive;
- `get-device-stats` — answered with statistics entries
  carrying `ok`, `period`, `utc`;
- `get-router-stats` — answered with the path-selection
  (multilink) statistics in the original agent's shape.

**Compression.** Agent responses use the original agent's
format: the whole response body is zlib-compressed and
base64-encoded, the frame carries `"compressed": 1`, and
encoded bodies over **8192 characters** are split into
`chunk` / `lastChunk` frames. The format is one-way (agent →
backend), exactly as in the original `fwagent`.

## 4. The sync model

Configuration flows as **request sets**: arrays of
`{entity, message, params}` verbs in the original backend's
deviceLogic vocabulary (`add-interface`, `add-tunnel`,
`add-route`, `add-multilink-policy`, ...). The backend's
desired state for a device *is* its request set; the agent
persists the last applied set as its applied state
(`applied.json`: the requests, the plan they produced, a
failed flag, the multilink registry).

The sync engine converges desired → applied:

- **Diff (smart sync):** per entity, unchanged request
  entries are skipped, changed ones re-applied, missing ones
  retracted. The dataplane is not restarted for a delta.
- **Full sync:** the whole plan is applied. Triggers: an
  explicit `full-sync` job, the first sync, a failed applied
  state, a control-plane or data-plane change, and escalation.
- **Failure ladder:** a failed delta is rolled back by
  re-applying the previous plan in full; if the rollback also
  fails, the engine escalates to a full sync of the desired
  set and marks the state failed so the next sync is full too.

The design this follows — the original agent's smart sync
with full-sync fallback, measured from its code — is
`docs/edge/phase5/phase5-design.md` section 11.

## 5. The Edge plan model

Translation and application are separated by the **plan**:
the sync engine's translator turns a request set into an
`EdgePlan`, a deterministic, side-effect-free value; a
`PlanTarget` applies plans to a concrete dataplane. The plan
is the contract between the two halves, and it is what
`reflexion-agent plan` prints.

Plan sections:

| Section | Contents |
|---|---|
| `plane`, `dataplane` | The control/data plane the plan targets |
| `vpp_cli` | VPP CLI commands, in application order — dataplane constructs only (interfaces, tunnels, NAT, ACLs) |
| `vpp_api` | Operations the original agent performs via the VPP binary API (ACL plugin, NAT44), in textual form |
| `frr_config` | Routing-daemon configuration, FRR text form |
| `routing_yaml` | The same routing configuration as zebra-rs YAML |
| `system_config` | zebra-rs system-level YAML (cradle enablement) |
| `host_config` | Host service configuration in native syntax (DHCP) |
| `host_commands` | Host commands (`ip`, `nft`, `ip xfrm`) for the kernel-family planes |
| `notes` | Decisions the operator/applier must know (deferred constructs, unsupported-on-this-plane features) |
| `default_routes` | The WAN default-route candidate set (gateway/gateway6, learned and operator defaults with metrics; section 7) |

Two rules define the model:

- **Non-default routes are never programmed into VPP by
  the agent.** They are configured on the routing daemon,
  which installs them into the kernel FIB; on the VPP
  planes, linux-cp mirrors the kernel FIB into VPP. This
  mirrors the original flexiEdge, where the same job was
  done by the forked VPP's VPPSB tap-inject (record:
  `docs/edge/phase5/phase5-frr-vpp-sync-findings.md`).
  The one exception is the WAN default-route candidate
  set (F60): a derived default rendered as an FRR static
  loses to the host RA/DHCP kernel default and never
  reaches the VPP FIB, so candidates are programmed
  directly into the forwarding FIB under the agent's own
  FIB source (kernel: forwarding table 199; cradle:
  zebra-rs winning-group metric), while the host
  management default is never taken. Overlay changes
  (carrier, monitor verdict, learned gateway)
  re-converge through a dedicated runtime path under
  the target lock, not the request-set diff, and
  carrier is read from the physical netdev, not the
  linux-cp tap (F61/F65, PASSed tranches 26-27;
  cradle cold-state IPv6 FAILed again in tranche 28
  as F68 continued: the tc flower punt sits behind
  cradle's tcx ingress attach and never sees the NS
  -- ordering, not match condition; bpftool
  confirmed in tranche 29 (tranche 33: leg 1 F74 PARTIAL, transit core established live -- SVI echo and client1/client2 transit IPv4/IPv6 both directions all 5/5, also after retract/re-apply, iperf about 338 Mbit/s IPv4 / 296 Mbit/s IPv6 sender SUM, TTL/hop-limit decrement across the WAN-A L3 hop, patch 214 datapath effect proven for the transit core -- but one LAN ARP request and one NS flooded to the other bridge member (wan-b), so the 'no LAN ARP/NS leak' criterion is unmet; leg 2 MLD PARTIAL/unproven, no kernel-generated report captured in the widened join/query/delayed window, crafted report LAN-only as supplement only; leg 3 RA PARTIAL/unproven, no RA daemon present in the shape, RS captured on the LAN with no RA response and no WAN escape; leg 4 direct-.deb fallback not run, apt candidate matched the pin so the fallback path was not exercised; leg 5 F75 VLAN recorded limitation only, no re-validation leg; VM cleanup done, configVersion 1129; the flood copy is assessed, near-conclusively, as post-punt kernel-bridge flooding -- cradle XDP does not flood plain-bridge BUM (pinned disassembly) and TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain -- and BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the no-leak criterion cannot be met under switch semantics and member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and the tranche-33 host-originated non-leak not reproduced (host-originated BUM reached both members in tranche 34); F75 remains a recorded limitation only, fix not started, decision at VLAN implementation time)).
- **An unknown verb fails the whole translation.** Silently
  applying half a configuration is worse than applying none.

Interface names are resolved *before* translation, through
the target (its interface dump and the agent's records):
VPP interface names depend on the machine's PCI topology and
are unknowable at translation time.

## 6. Plane selection matrix

Control plane (who owns routing configuration) × data plane
(who forwards):

|  | kernel | cradle | VPP+AF_XDP | VPP+DPDK |
|---|---|---|---|---|
| **FRR** | ✓ | — | ✓ | ✓ (default) |
| **zebra-rs** | ✓ | ✓ | ✓ | ✓ |

- `cradle` requires the zebra-rs control plane (zebra-rs
  spawns and supervises the cradle engine, and tees its
  routes into it).
- On `kernel`, the plan's VPP sections stay empty: interfaces
  and tunnels become host commands (native VXLAN, GRE + xfrm
  for PSK tunnels), NAT and firewall become an nftables table.
- On `cradle`, routes reach the engine from zebra-rs itself;
  the agent's plan carries the system-level enablement. Tranche 35 (2026-12-27, cradle completion legs) ran: A2 IPv6 PASS, B1 multilink core PASS, B2 quality PASS, B3 carrier PASS, B5 ECMP PASS; A1 NAT/firewall FAIL (F76), A4 LAN-NAT FAIL (F76), A3 tunnel FAIL (F77), A7 IKEv2 FAIL (F78), A5 QoS FAIL (F79: HTB caps effective, DSCP marking and reverse-policer distinction absent), A6 PARTIAL, B4 IPv6 multilink PARTIAL (priority leg unproven; lab peer address loss), B6 tunnel egress blocked (A3 premise), B7 PARTIAL with BGP FAIL (F80: zebra-rs document rejection), B8 blocked. Disclosure notes appeared in no apply (F81). VM cleanup done, configVersion 1270. No closure is claimed (ED-02a.4/b.4, ED-08, ED-02f.4, ED-04d and AG-09b are not all-legs-pass); 21 parents unchanged. Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push.
  Tranche 36 (2026-12-27, F76-F78 bridge-punt probe; a probe tranche -- manual establishment is method proof only, not a product pass) ran: leg 0 guard/F81 established (masquerade alone applies with its disclosure note matching reality; firewall deny / LAN-NAT / tunnel / IKEv2 refused by name with HTTP 502, configVersion unchanged, no partial apply, DIA kept); F76 PARTIAL -- bridge core established (manual tcx punt of routed-port-destination IPv4 ahead of cradle_tc made masquerade and LAN-NAT work in both directions, fragment/ICMP-error, priority/swap steering and bridge regression established, no plaintext or untranslated egress in the relevant captures), but firewall deny in the product rendering did not work: under the fwd VRF the nftables forward hook sees IN=fwd rather than the physical ingress name, so the iifname rendering must be corrected (F76 sub-mechanism, no new finding number); load-balancing did not distribute (single-nexthop kernel table, egress WAN-B only; disclosed, not established); with punt combined DSCP marking reached the wire (EF) while reverse-policer distinction remained absent (F79 remainder), HTB caps stayed effective; transition leak-window quantification was not run (disclosed). F77 not established: tunnel decapsulation is consumed at the XDP stage (cradle_xdp) and never reaches the TC punt, and enslavement / static-neighbour / port / GRE forms all failed to carry traffic. F78 PARTIAL: charon started in the fwd VRF established the SA and re-established after restart, but inner traffic failed (F77-dependent) and peer-origin initiate did not establish; fail-closed held (no plaintext egress). No new findings. VM cleanup done, configVersion 1388, all interfaces unassigned, AF-XDP restored, no residue. No closure is claimed; 21 parents unchanged, and the guard is not lifted. Concurrent product work (separate owner) implements the F76 punt extension A -- routed-port-destination IPv4 punted to the kernel via reflexion_punt, with the nftables forward/input/classify iifname rendering corrected to work under the fwd VRF -- but guard lifting waits for that implementation plus a passing re-verification; the tunnel/IKEv2 guards stay. F77/F78 remain a next-stage decision (D probe, disabling eBPF on routed ports, or formalising the restriction), undecided here.
  Tranche 37 (2026-12-27, F76 punt re-verification; the guard was temporarily lifted only in a verification build, the product build guard intact) ran all legs: leg 0 guard PASS (deny outbound/inbound, port-forward, LAN-NAT, tunnel none and IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept); leg 1 masquerade PASS; leg 2 punt direct proof PASS (tcx order reflexion_punt before cradle_tc, routed_macs, run_cnt rising); leg 3 QoS PASS (HTB caps effective, DSCP EF on the wire; reverse-policer distinction appeared and is recorded only, with no upgrade of F79); leg 4 steering PASS after a lab-shape supplement (priority/swap), load-balancing single-egress only as a disclosed remainder; leg 5 bridge PASS; leg 6 transition/restart PASS; leg 7 transition leak window: leak present, no pass claimed (1,044 packets in 10 clusters of about 0.19-0.24 s each, all untranslated, steady-state deny effective, mechanism undetermined); leg 8a deny PASS, 8b LAN-NAT 1:1 PASS, 8c inbound deny-all PASS, 8d port-forward FAIL (new F82), 8e deny+LAN-NAT PASS. F82: backend syncgen flattened `classification.destination.ipProtoPort`'s contents into `destination` while the agent reads `destination.ipProtoPort.interface`, so port-forward (and nat1to1 in the same shape) in the saved shape always failed apply on every plane; fixed in patch 225, live re-verification pending, no pass claimed. VM cleanup done, configVersion 1482, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay); the transition leak-window mechanism and the guard-lifting decision are the next stage.
  Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.
  Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); leg 1 leak-window re-quantification PASS (deny-target UDP 500 pps plus masquerade 500 pps across 12 rebuild applies: 0 untranslated leak packets, 39,924 masquerade captures all translated, no LAN source, nft sampler 4,512 samples with the table never absent -- patch 227 closed the window live); leg 2 AF-XDP ACL withdrawal: withdrawal PASS (port-forward / nat1to1 / edgeAccess withdrawal applies all 200, no ACL residue, traffic refused after withdrawal -- F83 resolved live; edgeAccess other-WAN reachability 607 Mbit/s recorded as the same semantics observation, not mixed into the judgement), outbound policy withdrawal 200 with no residue but deny enforcement itself failed, so the leg is PARTIAL (new F85); leg 3 regression PARTIAL (cradle verification-build deny / LAN-NAT / port-forward / nat1to1 and kernel port-forward / nat1to1 PASS with no untranslated egress; bridge member L2 v4 and transit v4 blackholed on the unassigned-to-bridge transition, new F84; multilink steering with wanNatEnabled egressed untranslated with the LAN source and replies undelivered, new F86, while wanNat off passed); leg 4 multilink rules-to-empty probe clean (apply 200, no ml ACL residue, ping recovered). F84: entering a cradle bridge from the WAN-B unassigned (link DOWN) state left cradle_tc/cradle_egress/XDP attached to the bridge member and blackholed member L2 v4 and transit v4 (ARP resolved, v6/SVI fine, apply 200); entering from an assigned state worked, and a zebra-rs restart plus apply recovered -- convergence depended on transition history; fixed in patch 231 (bridge members render ebpf disabled), live re-verification pending. F85: the VPP outbound deny ACL was created but not applied to the LAN (deny-target iperf passed at 489 Mbit/s): applying fw-default-allow after the rule ACL replaced the interface input ACL list; fixed in patch 230 (one chain ACL per interface, inbound likewise), live re-verification pending. F86: AF-XDP multilink steering combined with wanNatEnabled egressed steered packets untranslated (LAN source on the wire, replies undelivered, apply 200, no disclosure note) because the steered packet leaves the feature arc by DPO imposition ahead of NAT44 in2out; fixed in patch 232 (NAT44 output-feature translation plus fwabf arc-order pin), live re-verification pending. Guard-lifting material is in place (leak window zero, F83 resolved, cradle steady-state deny/LAN-NAT/port-forward/nat1to1 enforced and withdrawn cleanly in the verification build), but the guard is not lifted: guard lifting and the edgeAccess other-WAN semantics remain maintainer decisions, undecided here, and whether F84 joins that bundle is part of the same decision; the tunnel/IKEv2 guards stay. VM cleanup done, configVersion 1775, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
  Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
  Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.
  Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
  Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
  Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
  Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
  Tranche 46 on the KVM lab (2027-01-01, patches 248-249 arrival and touched-file blob match confirmed at origin/main afa84f4; a KVM lab, not a substitute for tranche 45 proper on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM) ran legs 0-5 exactly as judged, no upgrades: leg 0 LAN-NAT alone with the peer return route asserted PASS, F91 resolved live (apply/re-apply/withdrawal/re-apply all 200, identity mapping with the loopback-rx FIB forwarding, ping 5/5 both ways including inbound to the mapped address, iperf about 1.67 Gbit/s outbound and 2.22 Gbit/s inbound, translated egress captured, no LAN-source leak; wanNat=false and a non-overlapping mapped prefix also passed, no residue after withdrawal); leg 1 LAN-NAT with multilink FAIL (priority and swap applies 200, translated egress and the reply captured at the peer, but ping 0/5 and iperf unreachable both ways, the reply re-egressing the WAN with the LAN destination unchanged; the isolation probe reproduced it with the multilink policy alone, wanNat=false and no LAN-NAT, so it is neither F91 nor F88, the latter remaining a separate observation in the multilink + wanNat shape); leg 2 nat1to1 regression and overlap shape PARTIAL (nat1to1 with wanNat inbound/outbound ping 5/5 and iperf established, withdrawal behaviour correct, so the F90 identity suppression is unbroken; the overlapping LAN-NAT + nat1to1 shape keeps nat1 inbound working but the nat1 inbound ACL deny-all tail drops the LAN-NAT reply, a combined-semantics remainder for the maintainer, not numbered); leg 3 QoS policing distinction and EF PASS (EF marking tos 0xb8 observed on the wire, reverse iperf 9.78 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward about 1.60 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer_input -2 recurrence, no residue after withdrawal); leg 4 cradle guard PASS (tunnel VXLAN and IKEv2 shapes refused by name with the F77/F78 fail-closed messages, configVersion unchanged, no plaintext or LAN-source egress; the other five guard shapes likewise named 502; separately observed, not numbered: cradle DIA apply answers 502 on the IPv6 static route whose destination renders empty, and unassigned-interface residual XDP continues outside the pass bar); leg 5 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL or mapped-FIB residue, AF-XDP restored, management intact, final configVersion 72, no secret material). The leg 1 mechanism is numbered F92 (product defect, proven from the code and a failing probe: nothing recorded the WAN category in the multilink interface inventory -- classify_interface had no caller and lcp-create/link-line defaults classified every WAN as LAN -- so a lan-rx policy attached on WAN ingress and re-steered replies matching the classification prefix back out the WAN; the kernel form's unrestricted to-prefix ip rule shared the mechanism, the cradle static-route form does not); patch 250 classifies physical interfaces from the plan's typed records and restricts kernel steering rules per ingress interface, live re-verification pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
- The two VPP planes differ only in how VPP attaches to the
  NICs (DPDK poll-mode drivers vs AF_XDP sockets); the plan
  is identical.
- **Multilink's full form is a VPP feature** (section 7):
  on the kernel plane the same policies take a route-level
  form (agent-owned `ip rule`s and tables driven by the
  same ml-core eligibility — design 12.3); on cradle,
  multilink steers through zebra-rs static routes (ED-08; tranche 35
  B1/B2/B3/B5 PASS, B4 PARTIAL, B6 blocked).
  QoS on those planes is rendered as host `tc` (HTB)
  commands (design 12.3).
- Changing the plane or dataplane selection forces a full
  sync.

Performance expectations per plane are collected in
`docs/edge/phase5/phase5-dataplane-performance.md`;
the comparison that framed the choice is
`docs/edge/phase5/phase5-dataplane-comparison.md`.

## 7. Multilink

Multilink (flexiWAN's Path Selection) steers classified
traffic across labelled paths. The architecture:

- **Labels are agent-side names; the data plane sees u8 IDs.**
  The agent's label registry allocates name → ID with
  reference counts and a vacant pool, and persists inside the
  applied state, so IDs survive restarts.
- **Links** are (label set, next hop, interface) triples
  programmed into the plugin; **policies** are group lists —
  each group has its own selection order (priority /
  load-balancing / link-quality) — with a policy-level
  fallback (by-destination or drop) and a default-route
  override gate. Policies attach to interfaces per
  address family: on the IPv4 arc for rules with IPv4
  prefixes, and — as a reflexion extension beyond the
  original, which is IPv4-only (ML-02) — on the IPv6 arc
  for rules with IPv6 prefixes.
- **Quality selection is threshold eligibility** (there is no
  score mode): a policy carries a service-class profile; a
  link is eligible while its smoothed loss / RTT / jitter are
  at or under the profile's ceilings; among eligible links the
  profile's best-effort metric decides, and when none is
  eligible the best link by that metric is used anyway.
  Eligibility flips only after 3 consecutive evaluations
  (hysteresis). The default profiles are derived from ITU-T
  G.1010 and are replaceable at runtime through the plugin's
  `fwabf quality-requirements` surface, and a policy may
  carry a per-policy override merged field by field over
  its class profile (a reflexion extension, ML-03); the
  management side stays threshold-free.
- **The plugin is a VPP feature node** (`reflexion-fwabf`) on
  the `ip4-unicast` arc before `ip4-lookup`, and — for the
  IPv6 extension — on the `ip6-unicast` arc before
  `ip6-lookup`; its CLI and
  binary API are fwabf-compatible, so the original agent's CLI
  fixtures serve as golden tests, and its statistics keep the
  original shapes (policy matched/applied/dropped/fallback;
  label hits/misses/enforced hits/misses), which the agent
  maps back to management IDs for `get-router-stats`.
- **On the kernel data plane the same policies steer routes
  instead of packets**: the agent owns a band of `ip rule`
  priorities and routing tables (20000+ / 200+, allocated
  clear of the routing daemons' own use — design 12.3), one
  rule + table per policy rule, and a resident steering loop
  re-evaluates the selections from the quality monitor
  through the same ml-core engine (priority / link-quality /
  load-balancing, with by-destination = rule removal and
  drop = a blackhole route). Load-balancing becomes ECMP
  multipath — the kernel distributes flows by hash, not
  packets as the plugin does; the difference is documented
  wherever the policy is described. wan-rx attach is not
  expressible at route level and degrades to a counted note.
  IPv6 rules steer the same way in the `ip -6` rule/table
  space, with band slots allocated per family. Cradle has
  no multilink form: its eBPF forwarding never consults
  kernel policy routes.

The full specification is
`docs/edge/phase5/phase5-multilink-node-design.md`.
