<!-- SPDX-License-Identifier: Apache-2.0 -->

# Phase 6 real-traffic validation runbook

Phase 6 is the verification level this project has not reached:
edge forwarding under real traffic, on real (virtual) NICs, with a
LAN peer. Everything before it — translator fixtures, plugin
control-plane exercise against extracted VPP, FRR syntax
acceptance, the maintainer VM's Ansible convergence and agent
registration — is recorded in
[compatibility.md](compatibility.md#verification-boundary). This
runbook is the ordered procedure set that closes the
real-machine-pending entries in [open-items.md](open-items.md),
written so a run produces evidence that can be recorded without
archaeology: every test names the register sub-entries it can
pass, its pass/fail criteria per required variant, and the
exact evidence to capture.

Status at this writing: **prepared, not yet run.** No result in
this document is a claim; the results template in section 9 is
empty until a run fills it.

Section 12 is the single-VM variant of this runbook: when only
the existing edge VM is available, the other machines become
network namespaces inside it and everything except the DPDK
path (and performance numbers) can still be exercised there.

Three honesty rules govern the whole runbook:

- A test that cannot be executed as designed (a missing peer, an
  unimplemented verb, a tool that does not exist) is recorded as
  **blocked** with the reason, never silently skipped or marked
  passed on partial evidence.
- Where the implementation is known not to exist yet, the
  procedure says so and limits itself to capturing the surface a
  future implementation needs (P6-15 and P6-16 are the two cases).
- **No item closes on a subset of its required variants**
  (patch 83, maintainer instruction 2026-12-13). Where closure
  requires several data-plane variants (kernel, VPP+AF-XDP,
  VPP+DPDK, cradle), control-plane forms (FRR, zebra-rs) or
  other forms, the test and the register item carry lettered
  sub-entries — one per required variant, each with its own
  pass state — and the parent closes only when every required
  sub-entry has passed. In particular, passing the kernel path
  never closes an item that also requires the DPDK/VPP path,
  and passing VPP+AF-XDP (including over veth in the single-VM
  variant) never closes the VPP+DPDK requirement. A variant
  that is genuinely not applicable is marked N/A with its
  reason in the sub-entry list, never silently dropped.

## 1. Topology and addressing plan

### 1.1 Machines

| Machine | Role | Spec |
|---|---|---|
| `edge1` | The existing maintainer edge VM: Edge Ansible stack, backend, registered agent | Ubuntu 26.04, 4 vCPU (2 vCPU starved under VPP polling — do not go below 4), ≥8 GiB RAM, hugepages 1024 × 2 MiB |
| `client1` | **New.** LAN peer behind `edge1` | Ubuntu 26.04 (desktop or server), 2 vCPU, 2–4 GiB RAM |
| `edge2` | **New.** Tunnel/multilink peer edge, second registered device | Same shape as `edge1` minus the backend; 4 vCPU |
| `client2` | **New.** LAN peer behind `edge2` (tunnel far-end target) | Same as `client1` |
| `mgmt` (optional) | Fresh VM for the management-Ansible and aikonlee-Ansible live runs (P6-20) | Ubuntu 26.04, 2 vCPU, 4 GiB |
| `impair` (optional) | Linux bridge VM inserted in one WAN path for deterministic delay/loss (P6-09 quality re-selection) | Ubuntu 26.04, 1–2 vCPU, 2 GiB, two NICs bridged |

`edge2`/`client2` are required for the tunnel and multilink
tests; without them P6-05 and P6-08/P6-09 degrade to
single-edge DIA tests and the register items stay open. A
physical second host can substitute for `edge2`+`client2`, but
the VirtualBox shape below is the one the addressing plan
assumes.

### 1.2 NIC layout

All NICs virtio-net. The management NIC is kernel-owned forever
and is never given to VPP — the same rule the baremetal checks
enforce (user guide section 2.3).

`edge1`:

| NIC | VirtualBox mode | Role | Owner |
|---|---|---|---|
| NIC1 | NAT | Management (SSH, backend reachability) | kernel |
| NIC2 | Internal network `wan-a` | WAN link A to `edge2` | VPP (DPDK) or kernel, per plane under test |
| NIC3 | Internal network `lan1` | LAN to `client1` | VPP (DPDK) or kernel |
| NIC4 | Internal network `wan-b` | WAN link B to `edge2` (multilink) | VPP (DPDK) or kernel |

`edge2` mirrors this (`wan-a`, `wan-b`, `lan2`, NAT management).
`client1` has one NIC on `lan1` plus an optional NAT NIC for
package installation — **disconnect or disable the NAT NIC
during traffic tests**, or the client's default route may bypass
the edge and every result is void. Same for `client2`.

The original VM shape had the WAN bridged to the home LAN. For
Phase 6 the WANs move to internal networks on purpose: addressing
is deterministic, carrier-down is a VirtualBox cable disconnect,
and no test traffic leaks onto the home LAN. DIA (direct
internet access) tests that need a real upstream (P6-03's
internet leg) can re-bridge NIC2 for that test only, or accept
`edge2`'s LAN as the "internet" side and verify NAT source
rewriting there, which is the part reflexion owns.

### 1.3 Addressing (fictional, fixed for all tests)

| Segment | IPv4 | IPv6 |
|---|---|---|
| `lan1` (`edge1` ↔ `client1`) | `192.168.50.0/24`, edge `.1`, client `.10` | `fd00:50::/64`, edge `::1`, client `::10` |
| `lan2` (`edge2` ↔ `client2`) | `192.168.60.0/24`, edge `.1`, client `.10` | `fd00:60::/64`, edge `::1`, client `::10` |
| `wan-a` (`edge1` ↔ `edge2`) | `10.10.1.0/30`, edge1 `.1`, edge2 `.2` | `fd00:a::/64`, edge1 `::1`, edge2 `::2` |
| `wan-b` (`edge1` ↔ `edge2`) | `10.10.2.0/30`, edge1 `.1`, edge2 `.2` | `fd00:b::/64`, edge1 `::1`, edge2 `::2` |

Management addresses are whatever NAT/DHCP assigns; record them
in the results template, do not publish them. LAN addresses are
configured through the management workflow (device interface
configuration), not by hand on the edge — hand-configuring the
edge would bypass the sync engine that is under test. Client
addresses are static, set in the client VM, with the edge LAN
address as default gateway (v4 and v6).

### 1.4 Traffic tools

Install on both clients and both edges (kernel side):
`iperf3`, `iputils-ping`, `mtr-tiny` or `traceroute`,
`tcpdump`, `curl`. On the edges also: `ethtool`, `lspci`
(pciutils). Record tool versions in the results template
(`iperf3 --version` etc. — the evidence script captures package
versions).

Where they run:

- `iperf3 -s` on `client2` (tunnel far end) and on `edge2`'s LAN
  address as a secondary target; `iperf3 -c` on `client1`.
- `ping -i 0.2` (or `-f` in short bursts) from `client1` during
  failover tests, timestamped (`ping -D` on iputils, or pipe
  through `ts` from moreutils) — the failover timing measurement
  is derived from this log, so the clock discipline matters:
  all VMs NTP-synced, and the log's own timestamps are the
  record.
- `tcpdump` on `client2` (decapsulated side) and, for the
  kernel-plane tests, on the edge WAN netdev (encapsulated
  side). On DPDK-bound NICs there is no kernel netdev to capture
  on; VPP-side observation is `vppctl show interface` counters
  and, once implemented, packet traces (P6-15).

### 1.5 Software state under test

Record before P6-01 and whenever it changes:

- reflexion version (tree `0.1.0`, unreleased; record the git
  commit the agent/backend binaries were built from).
- Pins, from [compatibility.md](compatibility.md#pinned-component-versions):
  VPP `27.02-rc0~975-g84d995637` (fdio/master daily, apt pin +
  hold), FRR 10.5.x from the Ubuntu 26.04 archive
  (`10.5.1-1ubuntu4.1` observed), zebra-rs `26.12.4`,
  cradle-rs `1.1.10`, strongSwan/Docker/ntopng opt-in host
  packages.
- Plane selection per test (`edge_control_plane`,
  `edge_dataplane`, `dpdk_mode` and the agent's matching
  `--plane`/`--dataplane` flags — user guide sections 2.1, 3).

## 2. Safety and rollback

Read this before P6-01. The failure mode that matters is losing
management access to an edge VM mid-test.

- **Management path is sacred.** NIC1 (NAT) is never in any
  WAN/LAN/AF_XDP/DPDK list, in any plane, in any test. Before
  each plane switch, re-check the playbook variables against
  section 1.2. Keep a second SSH session open during applies,
  and keep the VirtualBox console reachable — it is the
  out-of-band path when networking wedges.
- **Snapshot points.** Take a VirtualBox snapshot of `edge1`
  (and `edge2`) at each of: (a) before P6-01, the known-good
  registered state; (b) after the FRR/VPP traffic block
  (P6-02–P6-10) passes, before the kernel-plane block;
  (c) before the zebra-rs block (P6-13–P6-16); (d) before the
  upgrade drill (P6-19); (e) before teardown (P6-21) — teardown
  is itself under test and is expected to dismantle the stack.
  Name snapshots `phase6-<test-id>-<date>`. Snapshot the clients
  once, after addressing is set.
- **Backend state.** The backend and its database live on
  `edge1` in the current shape. Back up the store before P6-01
  (user guide section 5.5 for the SQLite form; a `pg_dump` for
  PostgreSQL) and keep the organization registration token
  recorded somewhere that is not only inside the VM. Losing the
  backend mid-run invalidates device state for every later test.
- **Recovering a wedged edge.** In escalating order:
  1. `reflexion-agent rollback` (previous configuration
     snapshot; user guide section 3).
  2. `systemctl stop reflexion-agent vpp` from the console —
     stops the data plane, keeps the host.
  3. `fwkill` (installed by the Edge Ansible) — returns the host
     to plain netplan.
  4. `ansible-playbook -i inventory teardown.yml` with the same
     `vpp_pci_devices` list — unbinds DPDK NICs to kernel
     drivers (also P6-21's subject; using it early is fine,
     record it).
  5. Restore the VirtualBox snapshot. This is the last resort
     because it also rolls back evidence on the VM — copy
     evidence bundles off first if the management path allows.
- **One change at a time.** Plane switches, playbook re-runs and
  configuration pushes are separate steps with an evidence
  capture between them. A test that changes two variables
  produces evidence that closes nothing.

## 3. Evidence discipline

Every test ends with an evidence bundle per machine it touched:

```sh
sh scripts/phase6-evidence.sh P6-07 ~/phase6-results
```

The script ([../scripts/phase6-evidence.sh](../scripts/phase6-evidence.sh))
captures versions/pins, service states, bounded journals, agent
status, kernel addressing/routes/rules, nftables, tc, PCI/driver
state, hugepages, and — where present — VPP interface/FIB/fwabf/
LAN-NAT state, FRR and zebra-rs running configuration, swanctl
and Docker state, then seals the directory with `SHA256SUMS` and
tars it. It captures no secrets by construction (no
`identity.json`, no environment files, no keys); review before
sharing regardless, because addresses and hostnames are in there
by design.

**Exposed device token.** If a device token appears in tool
output, a log, or an evidence bundle despite the discipline
above, treat it as compromised and rotate it before the next
tranche (user guide section 5.6): with the device connected,
`POST /api/devices/{id}/rotate-token` delivers the new token
over the channel and the old one is refused once the agent
reconnects with it. Record the rotation id and completion in
the run record — never either token value. While a rotation
is still pending the old token remains usable by design, so
an offline device's exposed token is only retired when it
next connects; unapprove the device if that window is not
acceptable.

In addition to the bundle, each test below lists its specific
captures (iperf3 JSON output with `-J`, timestamped ping logs,
counter before/after pairs). Counter evidence is always a
**pair**: capture counters, run the traffic, capture again —
a single snapshot proves nothing about movement.

Results are recorded in the template in section 9, **one row
per sub-entry** (not one row per test), and from there into the
register and compatibility doc (section 10). Raw bundles are
kept with the run's records, not committed to this repository.

**Closure discipline (patch 83).** Every test below lists its
**Sub-entries**: the required variants, each mapped to the
register sub-entry it passes. The procedure as written is
usually spelled out for one variant (the block's plane); unless
a leg says otherwise, the same procedure and pass criteria are
repeated for every required sub-entry, with the plane selection
changed and an evidence bundle captured per sub-entry. All
topical legs of a test are required within each variant — a
variant does not pass on the legs that happened to be run.
Recording rules:

- A sub-entry's outcome is pass / fail / blocked / N/A (with
  reason). "Partially passed" is not an outcome: the legs that
  passed are recorded in the measurements column, the sub-entry
  stays open, and the missing legs are named.
- The register effect column names sub-entries ("ED-02a.1
  passed; ED-02 remains open on a.2–a.5"), never the parent
  alone, unless every required sub-entry of that parent has
  now passed and the parent genuinely closes.
- The medium is part of the result: a sub-entry passed in the
  single-VM netns variant is recorded as such, and a pass on
  one medium/attachment is never transcribed as a pass on
  another (kernel ≠ AF-XDP ≠ DPDK ≠ cradle; netns peer ≠
  managed second edge; VM NIC ≠ physical NIC).
- Alternatives are the only exception, and only where the
  register says so (ED-18, OP-01): one alternative done plus
  the other recorded superseded/N/A by decision.

## 4. Preparation

### P6-01 — Lab bring-up and baseline

- **Items:** none directly; precondition for all. Partially
  discharges ED-02h (Edge Ansible full run on a real 26.04 VM —
  first run 2026-12-05; this re-run records the current tree).
- **Sub-entries (patch 83):** **P6-01a** FRR + VPP+DPDK
  bring-up as written (passes ED-02h.1); **P6-01b** kernel-plane
  convergence (ED-02h.2, executed at the section 6 plane
  switch); **P6-01c** VPP+AF-XDP convergence (ED-02h.3);
  **P6-01d** zebra-rs + cradle convergence (ED-02h.4, at the
  section 7 switch). Each requires playbook convergence +
  idempotence + agent apply on that selection; convergence on
  one selection passes only its own sub-entry.
- **Procedure:**
  1. Build `client1`, `edge2`, `client2` per section 1.1/1.2;
     set client static addressing and gateways (section 1.3);
     disable client NAT NICs.
  2. Snapshot `edge1` (point (a), section 2). Back up the
     backend store.
  3. Re-run the Edge Ansible on `edge1` with the section 1.2
     layout (`edge_control_plane: frr`,
     `edge_dataplane: vpp-dpdk`, `dpdk_mode: vm-nic`,
     `vpp_pci_devices` = WAN-A/LAN/WAN-B PCI addresses) and on
     `edge2` likewise. Confirm convergence and idempotence
     (second run: no changes).
  4. Register `edge2` as a second device in the same
     organization (user guide section 3), approve both devices,
     confirm both show connected in the frontend and on the
     connectivity dashboard.
  5. Configure LAN interfaces and WAN addressing through the
     management workflow; apply; confirm applied config version
     advances on both agents (`reflexion-agent status`).
  6. Baseline captures: evidence bundle on all four machines;
     `vppctl show interface` counters at rest; client→edge-LAN
     ping (v4+v6) as the pre-traffic sanity check.
- **Pass:** both devices registered, approved, connected;
  applied versions current; playbook idempotent; client pings
  its edge LAN address v4 and v6.
- **Evidence:** bundles; playbook output (both runs); frontend
  connectivity screenshot; baseline counter captures.

## 5. VPP+DPDK / FRR block (the default plane)

### P6-02 — DPDK PMD binding

- **Items:** ED-02c.
- **Sub-entries (patch 83):** **P6-02a** DPDK binding on VM
  (virtio) NICs as written (ED-02c.1); **P6-02b** binding on
  physical NICs (ED-02c.2 / OP-08b — baremetal host, outside
  this lab's VM topology). P6-02a passing does not pass
  P6-02b; the previous "real/VM NIC" wording let either close
  ED-02c.
- **Procedure:** On `edge1`/`edge2`: `lspci -k` for the three
  data NICs; `vppctl show hardware-interfaces`;
  `vppctl show interface`; `grep HugePages /proc/meminfo`;
  reboot `edge1` and repeat (binding and hugepages must survive
  reboot via unit ordering).
- **Pass:** WAN/LAN NICs on `vfio-pci`, management NIC on its
  kernel driver (`virtio_net`), VPP interfaces up with link,
  hugepage reservation present, all still true after reboot,
  agent reconnects and re-applies without operator action.
- **Evidence:** bundle before/after reboot; `lspci -k` output;
  journal excerpt showing unit order (VPP → FRR → agent).

### P6-03 — LAN client traffic: forwarding, NAT, firewall

- **Items:** ED-02a (forwarding/NAT half).
- **Sub-entries (patch 83):** **P6-03a** VPP+DPDK as written;
  **P6-03b** VPP+AF-XDP (repeat); **P6-03c** kernel (executed
  as P6-12 leg 2); **P6-03d** cradle (repeat with
  zebra-rs + cradle; NAT/firewall in the disclosed
  kernel-hybrid form). Together with P6-04–P6-07, P6-12 and
  P6-13 these pass ED-02a.1–a.4 respectively; no single plane's
  pass closes ED-02a.
- **Procedure:**
  1. DIA configuration: `client1` → `client2`'s LAN via WAN-A
     routed (no tunnel), with LAN NAT (masquerade) on `edge1`.
     `iperf3` client1→client2, TCP and UDP, both directions;
     `ping` v4.
  2. Observe source rewriting: `tcpdump` on `client2` shows
     `edge1`'s WAN-A address as source, not `192.168.50.10`.
  3. Firewall: add a firewall policy denying the iperf3 port
     (or ICMP) from LAN; re-apply; repeat traffic — must fail.
     Remove the policy; traffic passes again. (Policy editing
     via the frontend field editor, user guide section 4.)
  4. Counter pairs: `vppctl show interface` on both edges
     before/after each leg.
- **Pass:** iperf3 completes both directions with zero or
  near-zero retransmits on an uncongested virtual link; NAT
  source rewriting observed; deny policy blocks, removal
  restores; interface counters move on the expected interfaces
  only.
- **Evidence:** iperf3 `-J` JSON per leg; tcpdump excerpt
  showing rewritten source; counter pairs; the applied policy
  document.

### P6-04 — IPv6 forwarding

- **Items:** ED-02a (IPv6 half).
- **Sub-entries (patch 83):** **P6-04a** VPP+DPDK as written;
  **P6-04b** VPP+AF-XDP; **P6-04c** kernel (P6-12 leg 5 — this
  leg did not exist before patch 83, so kernel IPv6 forwarding
  had no test); **P6-04d** cradle. IPv6 forwarding must pass
  on every plane, not only the DPDK block's.
- **Procedure:** Repeat P6-03 leg 1 over IPv6
  (`fd00:50::10` → `fd00:60::10`): ping6, iperf3 `-6`.
  `vppctl show ip6 fib` on both edges before/after.
- **Pass:** IPv6 traffic forwards end to end; FIB entries match
  the configured addressing; no IPv4 fallback masking a v6
  failure (capture proves v6 on the wire).
- **Evidence:** iperf3 JSON, ping6 log, FIB captures, tcpdump
  excerpt.

### P6-05 — Tunnel traffic

- **Items:** ED-02a (tunnel half).
- **Sub-entries (patch 83):** **P6-05a** VPP+DPDK tunnel as
  written; **P6-05b** VPP+AF-XDP; **P6-05c** kernel VXLAN
  (P6-12 leg 1); **P6-05d** kernel GRE+xfrm (P6-12 leg 1 —
  previously "if configured", i.e. skippable while ED-02a
  closed; both kernel tunnel forms are required);
  **P6-05e** cradle hybrid tunnel form; **P6-05f**
  managed-both-ends tunnel (two registered edges; ED-02a.5).
  The IPv6-in-tunnel answer is recorded per sub-entry: a form
  that does not carry v6 is a recorded limitation of that
  sub-entry, not a silent omission.
- **Procedure:**
  1. Configure a tunnel `edge1`↔`edge2` over WAN-A through the
     management workflow (the tunnel type the current
     configuration model defaults to; record which). Route
     `lan1`↔`lan2` through it.
  2. iperf3 + ping both directions, v4; then v6 — if the tunnel
     form does not carry v6, record that as a limitation of
     this sub-entry (it does not silently drop the leg).
  3. Verify encapsulation is real: on the kernel side there is
     nothing to tcpdump on a DPDK NIC, so verify by counter
     accounting — tunnel interface counters on both edges move
     by the traffic volume, and removing the tunnel (or its
     route) breaks the path. If a kernel-plane repeat is
     planned (P6-11), the wire-format capture happens there.
  4. Tunnel statistics: confirm the backend statistics reply
     and the traffic dashboard show the tunnel's rates moving
     (closes the "counters at zero" gap for tunnels).
- **Pass:** traffic passes only via the tunnel (breaks when the
  tunnel is removed), tunnel counters move in proportion,
  dashboard/statistics reflect it.
- **Evidence:** counter pairs (physical + tunnel interfaces),
  iperf3 JSON, statistics/dashboard capture, tunnel document.

### P6-06 — LAN-NAT 1:1 under traffic

- **Items:** ED-02a (LAN-NAT leg; the plugin half of ED-03's
  resolution).
- **Sub-entries (patch 83):** **P6-06a** LAN-NAT plugin on
  VPP+DPDK as written; **P6-06b** plugin on VPP+AF-XDP;
  **P6-06c** kernel nftables 1:1 (P6-12 leg 5 — previously
  untested: P6-12's NAT leg was masquerade only);
  **P6-06d** cradle nftables hybrid 1:1.
- **Procedure:**
  1. Configure a LAN-NAT 1:1 mapping for `client1`
     (`192.168.50.10` ↔ a WAN-side address) through the
     management workflow; apply.
  2. `vppctl show reflexion-lannat` on `edge1` — the rule must
     be present; `vppctl show features ip4-unicast` — node
     order `acl-plugin-in-ip4-fa` → `reflexion-lannat` →
     `ip4-lookup`.
  3. Traffic both directions (outbound iperf3 client1→client2;
     inbound connection initiated from `client2` to the mapped
     address). tcpdump on `client2` verifies the mapped source;
     tcpdump on `client1` verifies return traffic arrives
     de-translated.
  4. Delete the policy; apply; `show reflexion-lannat` must
     converge to empty and inbound initiation must fail.
- **Pass:** 1:1 translation both directions, arc order as
  designed, delete converges to empty.
- **Evidence:** `show reflexion-lannat` before/during/after,
  feature-arc capture, tcpdump excerpts, iperf3 JSON.

### P6-07 — QoS on the VPP plane (applied subset)

- **Items:** ED-02a (QoS leg). Scope is the applied subset only:
  classification, DSCP marking, inbound policing. Outbound
  hierarchical scheduling is counted-and-disclosed, not applied,
  on VPP planes (compatibility doc) — this test must not be
  recorded as verifying it.
- **Sub-entries (patch 83):** **P6-07a** VPP QoS applied
  subset on VPP+DPDK as written; **P6-07b** same on VPP+AF-XDP;
  **P6-07c** kernel tc HTB (P6-12 leg 3); **P6-07d** cradle
  tc HTB. VPP outbound hierarchical scheduling remains
  disclosed-not-applied on a/b — it is not a passable leg on
  the VPP planes, and a/b passing must not be recorded as
  egress scheduling verified. Egress scheduling on the hybrid
  `vpp-dpdk-afpacket-wan` plane is P6-22c (ED-18a.3), a
  separate sub-entry set, not a P6-07 variant (decision D7).
- **Procedure:**
  1. Application identification + QoS policy classifying the
     iperf3 flow; apply. Confirm the plan notes count the
     outbound scheduling rows as disclosed (agent journal /
     applied plan), not silently dropped.
  2. DSCP: tcpdump on `client2` shows the expected DSCP mark
     on the classified flow and not on an unclassified flow.
  3. Inbound policing: set an inbound cap below link rate;
     iperf3 into `client1` saturates at the cap (±10%), and
     removing the cap restores line rate.
- **Pass:** marks present/absent as classified; policer caps at
  the configured rate; disclosure notes present.
- **Evidence:** tcpdump DSCP excerpts, iperf3 JSON for
  capped/uncapped, plan-notes capture.

### P6-08 — Multilink forwarding and counters

- **Items:** ML-01 (forwarding/counters/enforcement direction),
  ED-02b.
- **Sub-entries (patch 83):** **P6-08a** plugin forwarding/
  counters on VPP+DPDK as written (ML-01b / ED-02b.3 topical
  set with P6-09a); **P6-08b** plugin on VPP+AF-XDP (ML-01a /
  ED-02b.2); **P6-08c** kernel steering form (P6-12 leg 4;
  ED-02b.1 — load balancing in ECMP form, recorded as such);
  **P6-08d** cradle steering form (ED-08 implemented,
  patch 98, zebra-rs static-route injection;
  ED-02b.4 -- required live leg, tranche 35);
  **P6-08e** managed-both-ends direction independence (leg 4
  with two registered edges; ML-01c / ED-02a.5). The
  load-balancing leg (5) is required within a, b and c (in
  each form's semantics), not an optional variant.
- **Procedure:**
  1. Both WANs up. Path labels on both tunnel/DIA paths;
     path-selection policy for the `lan2` destination with a
     priority group (WAN-A first, WAN-B second); apply.
  2. `vppctl show fwabf policy`, `show fwabf label` on
     `edge1` — policy attached, labels present.
  3. Traffic client1→client2 (iperf3 + ping). Counter pairs:
     fwabf policy/label counters (matched/applied/dropped/
     fallback) and physical interface counters. Traffic must
     leave via WAN-A only.
  4. Enforcement direction: reverse traffic (client2→client1
     initiated) follows `edge2`'s policy independently; a
     policy change on `edge1` does not move `edge2`'s egress.
  5. Load-balancing group variant: switch the group to
     load-balancing, run parallel iperf3 streams (`-P 8`),
     confirm both WANs carry traffic (per-packet selection is
     the VPP form's claim — record the split).
- **Pass:** counters move from zero in the expected buckets,
  egress follows policy, direction independence holds,
  load-balancing uses both links.
- **Evidence:** fwabf show output before/after each leg,
  interface counter pairs, iperf3 JSON.
- **Tranche 20 result (2026-12-22):** P6-08b FAIL (finding
  F52). The policy installed and the matched/applied counters
  and label hits moved in priority and swap order, but
  steered traffic blackholed out of neither WAN (ping 100%
  loss both directions, iperf unable to connect, nothing
  captured at the peer); plain DIA without the policy was
  healthy (incl. `wanNatEnabled=false` reverse reachability)
  and retract restored traffic. ED-02b.2 / ML-01a do not
  pass. F52 is fixed in code in patch 167; re-run P6-08b (and
  P6-09b) in tranche 21 -- counters moving alone is not a
  pass, egress must be captured at the peer.
- **Tranche 21 result (2026-12-22):** the multilink
  AF-XDP core re-verify PASSed (the F52 leg conditions:
  neighbor-unresolved ml-on with no re-apply, bidirectional
  ping, priority/swap label hits and peer-captured egress
  4/4 on the selected WAN and 0 on the other, iperf about
  315/364 Mbit/s, adjacency resolved with no ip4-arp
  "ARP requests resolved" signature, ml-off retract with
  DIA recovery). The F54 referenced-label deletion refusal
  PASSed alongside (DELETE 400 by name, document intact,
  apply and traffic maintained, ordered teardown clean).
  This passes the core leg conditions only: ED-02b.2 /
  ML-01a closure is not claimed -- P6-09b's carrier timed
  leg, quality re-selection, IPv6, overrides and
  load-balancing, and the kernel leg, remain.
- **Tranche 23 result (2026-12-23):** the
  load-balancing leg of P6-08b PASSed (load-balancing
  group, `iperf3 -P 8` about 94 Mbit/s within the
  100 Mbps basis, both labels took hits -- WAN-A
  about +140k, WAN-B about +22k -- so both WANs
  carried traffic). The kernel form P6-08c FAILed as
  new findings F58/F59: the first kernel multilink
  apply answered HTTP 502 on the absent steering
  table (`ip route show table 200`: `Error: ipv4:
  FIB table does not exist.`, configVersion
  unchanged), and kernel load-balancing answered 502
  on the ECMP argv (`table` trailed after the
  nexthop sections). With table 200 pre-created by
  hand, priority and swap steered correctly (ping
  5/5 each way). Both are fixed in code in patch
  179; live re-verify pending. ED-02b.1 is not
  closed.
- **Tranche 24 result (2026-12-24):** kernel
  P6-08c PASSed (priority/swap and load-balancing
  ECMP effective; caveat: the IPv4 table 200
  already existed empty, so F58's absent-table
  condition was not reproduced for IPv4, while the
  IPv6 table was absent and its first apply
  returned 200). IPv6 steering split: kernel PASS
  (gateway6 both WANs, priority/swap, ping6/iperf6
  both ways, retract clean), AF-XDP FAIL as new
  finding F60 (every gateway6 apply HTTP 502;
  derived `::/0` loses to the host RA default and
  never reaches the VPP FIB). ED-02b.2 / ML-01a
  and ED-02b.1 are not closed.
- **Tranche 25 result (2026-12-25):** WAN
  default-route candidates, exactly as judged, no
  upgrades. AF-XDP static-candidate core PASS
  (metric order and swap, equal-metric ECMP,
  link-local gateway6, host main default unchanged,
  the F60 502 gone). Carrier/monitor/restart/retract
  PARTIAL as new finding F61 (carrier exclusion and
  the monitor watermark never actuated; fixed in
  code in patch 191 -- runtime re-convergence path,
  carrier from the physical netdev). Kernel PARTIAL
  as F62 (absent table 199 read failed the first
  apply; traffic established in the supplement once
  pre-created; fixed in code in patch 192 -- absent
  reads as empty, classifier unified). Cradle FAIL
  as F63 (pinned zebra-rs 26.12.1 gone from the apt
  index, readback 502 on 26.12.4; mechanism
  corrected -- not a version difference but the
  readback command form, vtysh brace syntax vs
  native YAML, probed on both versions; fixed in
  code in patch 193 -- native-YAML readback, error
  reply rejection, BGP redistribute connected in
  place of kernel, pin 26.12.4 with direct-.deb
  fallback and hold). Operator/Tunnel/learned
  PARTIAL as F64 candidate (learned overlay empty;
  lab injection failure -- RA collision, DHCP
  onlink missing -- plus an unverified area behind
  F61; no product fix; tunnel non-recursion not
  run). Plane switch PARTIAL. ED-02b.1/b.2 and
  ML-01a are not closed; 21 parents unchanged.
- **Tranche 26 legs (F61-F64 re-validation):** (a) F61 carrier/monitor actuation on
  AF-XDP and kernel: carrier-down exclusion and
  failback with timed ping, monitor watermark
  demotion and recovery, capturing the state file
  and sysfs carrier of both netdevs *inside* the
  monitor window (`cat` during the window, not only
  after). (b) F62 first kernel apply from the absent
  table 199 state: a flush does not remove the
  table, so reboot or explicitly delete it first,
  then apply and confirm table 199, ingress rules
  and traffic. (c) Cradle candidate set: metric
  order/swap, equal-metric ECMP, link-local
  gateway6, carrier exclusion, operator metric 0 vs
  WAN metric 300, retract residue, zebra document
  and native-YAML readback. (d) Learned candidates
  (F64 reproduction shape): RA with a metric change
  or gateway fe80::3 so the injected default cannot
  collide with the host RA default, injection
  assertions that fail the leg setup by name if the
  injected default is absent, DHCP route with
  onlink; captures: default-route display with
  return codes before and after injection, `ip
  -json` main table for both families, the runtime
  overlay, plan candidates, FIB/table 199, journal,
  and the state file plus sysfs carrier of both
  netdevs inside the monitor window. (e) Tunnel
  default non-recursion: endpoint host route
  present, tunnel default effective, and the
  recursive shape failing by name. Host main
  default unchanged throughout; DPDK form separate.
- **Tranche 26 result (2026-12-25):** exactly as
  judged, no upgrades. PASS: F62 kernel absent
  table 199 first apply, F61 kernel carrier/monitor,
  F61 AF-XDP monitor watermark, cradle rendering and
  native-YAML readback (F63), RA learned candidate,
  Tunnel default non-recursion and recursive-shape
  named failure. FAIL: AF-XDP carrier exclusion
  (F65, interface-map bridged candidate fell back to
  the tap), cradle traffic (F66, candidates lost to
  the management default on admin distance),
  DHCP learned candidate (F67, uptake and FIB win
  but unresolved adjacency). Plane switch PARTIAL
  (leftover XDP blocked cradle attach). F65-F67 are
  fixed in code in patches 195-197 (F66 by the `fwd`
  forwarding VRF; direct cradle FIB was probed and
  rejected for lack of owner/preference/replay
  contract), live re-validation pending tranche 27.
  ED-02b.1/b.2 and ML-01a are not closed; no parent
  closes, 21 parents unchanged.
- **Tranche 27 result (2026-12-25):** exactly as
  judged, no upgrades. PASS: F65 AF-XDP carrier
  exclusion in the interface-map shape (1 lost,
  about 0.41 s, overlay false in the down window,
  failback), F67 DHCP learned candidate in a real
  lease shape (uncovered shape withheld by name,
  dhcp+gateway6), plane-switch residue (no manual
  XDP detach either way). PARTIAL: F66 cradle
  traffic in the `fwd` VRF -- IPv4 all shapes PASS
  (iperf about 489 Mbit/s, management default
  unchanged, retract clean) but IPv6 all shapes 0/5
  (new F68: no ND/multicast punt in the cradle eBPF
  datapath, so with `::/0` in the forwarding FIB
  the solicited-node multicast NS is forwarded
  toward the WAN nexthop and cold IPv6 never
  starts; cradle-general, not VRF-specific; no
  config knob in pinned zebra-rs 26.12.4 /
  cradle-rs 1.1.10). Direct-.deb fallback not run
  (apt pin path only). Patch 199 renders tc flower
  punt filters (ff00::/8, 224.0.0.0/4, broadcast)
  ahead of the cradle program; ordering is
  live-unproven and the upstream datapath punt
  remains the proper fix. ED-02b.1/b.2 and ML-01a
  are not closed; no parent closes, 21 parents
  unchanged.
- **Tranche 28 result (2026-12-25):** exactly as
  judged, no upgrades. Leg 1 cold-state ND core
  FAIL (F68 continued; IPv4 PASS, management
  default unchanged). Leg 2 filter order / WAN
  escape FAIL: the flower filters were rendered on
  every cradle port, but over 12 cold-state NS the
  pref-1 counter did not rise, no NS escaped toward
  the WAN and no NA came back -- the TC ingress
  flower never sees the NS. Leg 3 non-VRF control /
  same-shape surfaces and leg 4 bridge SVI /
  restart and plane-switch cold start / retract
  residue were not run (stop condition); the
  direct-.deb fallback was not run. New finding
  F69: every apply after the first failed 502 on
  the tc teardown ingress/clsact name mismatch
  (`Invalid qdisc name: must match existing
  qdisc`), retract and restore included, so the
  retract apply never took effect and cleanup
  carries that caveat; fixed in code in patch 201
  (teardown attempts root, ingress and clsact),
  live re-validation pending. Ordering analysis
  for F68: cradle TC is a tcx link attach, not a
  clsact filter (aya 0.14 auto-selects tcx on
  kernel >= 6.6), tcx ingress runs before clsact
  filters, XDP passes the NS and tcx
  `l3_forward_v6` consumes it, so the flower pref 1
  is behind it in order and unreachable -- ordering,
  not match condition. Confidence is high but
  unconfirmed: no `bpftool` measurement was taken.
  An own tcx prepend is the leading workaround but
  needs embedded eBPF and link lifecycle handling,
  is locally unproven and is not implemented; a FIB
  `ff02::/16` LOCAL entry rests on an unproven
  contract, an AF_PACKET ND responder is next-best,
  and nft / bridge / proxy ND / flower
  match-condition changes do not work; the upstream
  datapath punt remains the proper fix.
  ED-02b.1/b.2 and ML-01a are not closed; no parent
  closes, 21 parents unchanged.
- **Tranche 29 results (2026-12-26, all legs):**
  leg 1 ordering PASS (`bpftool net show` measured
  `tcx/ingress cradle_tc` / `tcx/egress
  cradle_egress` link attach on every cradle port,
  kernel 7.0.0-48-generic, confirming tcx runs
  before clsact flower); leg 2 PARTIAL (seven
  re-applies and the retract all 200, F69
  re-apply wedge resolved, but recovery 502 on new
  F70); leg 3 cold-state ND FAIL (F68 continued,
  ping6 0/5, pref-1 counter 0); leg 4 FAIL /
  unproven (F70 blocked the shapes); direct-.deb
  fallback not run; br1 (DOWN) residue; VM cleanup
  done, configVersion 985. F70 is the post-retract
  empty-hook `Error: Invalid handle.` absent shape;
  fixed in code in patch 203 (both hook deletes
  attempted, exact shape accepted only on a
  `tc qdisc show` readback proving the hook empty),
  and patch 204 omits the fwd VRF from empty cradle
  shapes. ED-02b.1/b.2 and ML-01a not closed; 21
  parents unchanged.
- **Tranche 30 results (2026-12-26, all legs):**
  run after one deployment-scp approval-timeout
  stop and resume, exactly as judged, no
  upgrades. Leg 1 F70 PARTIAL (Invalid handle
  resolved, recovery applies 200 in both cycles,
  but retract cand-off 502 four times on new
  F71); kernel QoS same-shape surface PASS
  (every apply 200); leg 2 A tcx-prepend PARTIAL
  with the core proven (attach order, cold-state
  ND, no WAN escape, unicast unregressed, all
  measured; pin adopt unproven and bridge SVI
  unproven, so the strict criteria are unmet;
  no B switch needed); leg 3 cold-state ND /
  same-shape surfaces PARTIAL (all shapes 5/5,
  same-shape surfaces proven, retract 502 on
  F71, MLD unproven); direct-.deb fallback not
  run; VM cleanup done, configVersion 1031, br1
  residue resolved. F71 (declaration vs nested
  reference confusion: trimmed `vrf:` match,
  `routing_yaml` unconditional nested references)
  is fixed in code in patch 206 (one shared
  predicate drives declaration and references,
  declaration-pair gate, merge/readback
  same-shape surfaces). F72 (zebra-rs restart
  evaporates document/VRF/tcx, no re-convergence
  path) is fixed in patch 207 by a zebra
  watchdog restoring through the engine full
  sync, single applier kept; reservation: empty
  running-config after restart is unmeasured,
  tranche 31 capture confirms it. F73 (bridge
  addr6 never crossed add-switch) is fixed in
  patch 208 (syncgen -> add-switch -> cradle/VPP
  SVI rendering); kernel bridge non-rendering
  stays a named parity residue. A production
  prerequisites: predicate extension
  (multicast-only lets the unicast NA be
  consumed; link-local-destination plus NS/NA
  passed cold state end to end), bpffs pins
  uniformly EPERM (cause undetermined; hold the
  link fd, re-attach in order on restart),
  VLAN-local-destination unicast design
  decision, eBPF license decision consistent
  with the agent AGPL-3.0-or-later layout.
  ED-02b.1/b.2 and ML-01a not closed; no parent
  closes, 21 parents unchanged.
- **Tranche 31 results (2026-12-26, all legs):**
  exactly as judged, no upgrades. Leg 1 F71 PASS
  (cand-off 200 three times, empty shape no fwd
  VRF residue, routing-only OSPF declaration plus
  nested reference rendered and applied 200,
  re-apply 200); leg 2 F72 PASS (zebra-rs restart
  recovered with no manual apply, post-restart
  running-config measured empty {}, agent-restart
  tick path recovered, empty shape no loop); leg 3
  F73 PARTIAL (br1 addr6 rendered, cold-state ND
  NA proven, retract/re-apply 200, but SVI echo
  and bridge traffic all 0/5 on new F74); leg 4 A
  prerequisites PARTIAL (predicate contrast
  re-confirmed -- punt4 gateway ping6 5/5 but
  client2/reverse 0/5, punt5 all 5/5 -- bpffs
  prog pin succeeded so the tranche-30 uniform
  EPERM was not reproduced, cause undetermined
  and the fd-hold premise unchanged, MLD
  unproven, VLAN-local-destination unicast
  unmeasured); direct-.deb fallback not run; VM
  cleanup done, configVersion 1070. F74's
  mechanism is established by the evidence:
  member ingress L2 consumes SVI-destination
  unicast/ARP before local delivery. Patches
  210-212 then implemented the SVI-address
  document rendering and the A tcx punt component
  and wiring in code, live-unproven. ED-02b.1/b.2,
  ML-01a and ED-02a.4/b.4 closure is not claimed;
  no parent closes, 21 parents unchanged.
- **Tranche 32 results (2026-12-26, all legs):**
  exactly as judged, no upgrades. Leg 1 F74
  PARTIAL (SVI echo IPv4/IPv6 5/5 in both rounds,
  SVI half resolved; bridge transit client1 to
  client2 and reverse and iperf all 0/5, LAN
  frames L2-flooded to another bridge member
  instead of L3-forwarded via the WAN, LAN ARP/NS
  also leaking to that member); leg 2 A cold-state
  ND PASS (gateway/client2/reverse ping6, IPv4
  both directions and the WAN gateway all 5/5, no
  WAN-B escape, iperf about 373 Mbit/s IPv4 / 395
  Mbit/s IPv6 sender SUM on single-VM veth; F68
  cold-state ND resolved, the F68 leg only); leg 3
  same-shape PARTIAL (ARP and ff02::1/ff02::2
  answered, no broadcast/DHCP/multicast WAN
  escape, plain DIA all 5/5, kernel QoS HTB with
  retract/re-apply all 5/5, RS captured on the LAN
  but RA response unproven; broadcast ping and
  224.0.0.1 no answer with no responder present,
  outside the judgement); leg 4 MLD unproven (no
  report captured in the join/query windows; one
  delayed MLDv2 report observed during the leg 5
  capture, not judged a product defect); leg 5
  VLAN FAIL as recorded limitation F75 (tagged
  ARP/NS punted and answered, tagged
  local-destination unicast echo not punted and
  forwarded out WAN-A, 0/5); leg 6 restart order
  PASS (zebra-rs/agent restarts in both orders
  recovered with no manual apply, iperf about
  456/426 Mbit/s); leg 7 retract residue PASS (no
  VRF/br1/punt-or-cradle tc/bpffs residue);
  direct-.deb fallback not run; VM cleanup done,
  configVersion 1106. Patch 214 then implemented
  the F74 transit fix in code (SVI-MAC destination
  punt via a local_macs map, SVI MACs only
  collected at runtime, routed-port MACs excluded,
  VRRP virtual-MAC transit not covered),
  live-unproven. F75 is a recorded limitation
  only, fix not started. ED-02b.1/b.2, ML-01a and
  ED-02a.4/b.4 closure is not claimed; no parent
  closes, 21 parents unchanged.
- **Tranche 33 results (2026-12-26, all legs):**
  exactly as judged, no upgrades. Leg 1 F74
  PARTIAL (transit core established live: SVI
  echo and client1/client2 transit IPv4/IPv6
  both directions all 5/5, also after
  retract/re-apply, iperf about 338 Mbit/s IPv4
  / 296 Mbit/s IPv6 sender SUM, transit
  L3-forwarded via WAN-A with TTL/hop-limit
  decrement, no transit-unicast leak to wan-b;
  but one LAN ARP request and one NS flooded to
  the other bridge member, so the 'no LAN ARP/NS
  leak' criterion is unmet; patch 214 datapath
  effect proven for the transit core); leg 2 MLD
  PARTIAL/unproven (widened join/query/delayed
  window, no kernel-generated report captured,
  crafted report LAN-only as supplement only);
  leg 3 RA PARTIAL/unproven (no RA daemon
  present in the shape, RS LAN-captured, no RA
  response, no WAN escape); leg 4 direct-.deb
  fallback not run (apt candidate matched the
  pin, fallback path not exercised, not counted
  in any pass); leg 5 F75 VLAN recorded
  limitation only, no re-validation leg; VM
  cleanup done, configVersion 1129. Mechanism
  investigation (read-only): the flood copy is
  assessed, near-conclusively, as post-punt
  kernel-bridge flooding -- cradle XDP does not
  flood plain-bridge BUM (pinned disassembly)
  and TC l2_switch is not reached because the
  punt TCX_PASS ends the tcx chain; one
  host-originated BUM non-leak remains
  unexplained as a possible counter-example.
  BUM flooding to all members is the switch
  semantics shared by the VPP bridge domain,
  cradle L2_MEMBERS and the kernel bridge, so
  the no-leak criterion cannot be met under
  switch semantics; member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (result below), with no datapath change made. F74 is
  closed on that evidence (closure audit below);
  ED-02b.1/b.2, ML-01a and ED-02a.4/b.4 closure
  is not claimed; no parent closes, 21 parents
  unchanged.
- **Tranche 34 result (2026-12-26, all legs run,
  exactly as judged, no upgrades):** leg 1
  member-to-member L2 PASS (cold-state ARP/NS both
  directions, unicast replies only to the
  requester; IPv4/IPv6 unicast both directions 5/5
  at L2; broadcast/multicast member delivery, no
  routed-WAN escape; FDB/cradle L2 learning on the
  correct member ports; no needless known-unicast
  flooding; SVI/transit unregressed, iperf sender
  SUM about 349/389 Mbit/s; retract residue-free,
  re-apply restored traffic; unknown unicast to
  members only, switch semantics); leg 2 direct
  mechanism proof PASS (flood flags on, isolated
  off; cradle ebpf stats and punt/cradle_tc
  run_cnt unchanged across BUM injection, so the
  flooding subject is the post-punt kernel bridge;
  host-originated and crafted BUM -- DHCP, MLDv2
  report, RA, IPv4 multicast, tagged ARP/NS --
  all reached the other member, no routed-WAN
  escape, tranche-33 non-leak not reproduced);
  leg 3 MLD/RA PARTIAL/unproven (no
  kernel-generated MLD report captured in the
  join/query/delayed window; no RA daemon present,
  no RA response; crafted/RS material supplement
  only); leg 4 direct-.deb fallback not run (apt
  candidate matched both pins, fallback path not
  exercised, not counted); leg 5 F75 VLAN recorded
  limitation only; no new finding; VM cleanup
  done, configVersion 1171. Closure audit (patch
  218): **F74 is closed** (tranche-32 SVI,
  tranche-33 transit core, tranche-34 member L2
  plus mechanism proof); MLD/RA unproven and F75
  are separated remainders. ED-02b.1 is not closed
  (no post-fix kernel quality re-selection pass;
  IPv4 absent-table condition unreproduced),
  ED-02b.2/ML-01a are not closed (no
  post-gateway6 AF-XDP IPv6 multilink pass;
  tunnel-loopback/enforcement legs missing),
  ED-02g/ED-05 and ED-02h.4 are not formally
  passed (no fresh apt install / upgrade dry-run
  / changed=0 second run on record), and
  ED-02a.4/b.4 stay open for tranche 35. No parent
  closes; 21 parents unchanged.
- **Tranche 35 ran (2026-12-27, cradle completion legs):** Tranche 35 (2026-12-27, cradle completion legs) ran: A2 IPv6 PASS, B1 multilink core PASS, B2 quality PASS, B3 carrier PASS, B5 ECMP PASS; A1 NAT/firewall FAIL (F76), A4 LAN-NAT FAIL (F76), A3 tunnel FAIL (F77), A7 IKEv2 FAIL (F78), A5 QoS FAIL (F79: HTB caps effective, DSCP marking and reverse-policer distinction absent), A6 PARTIAL, B4 IPv6 multilink PARTIAL (priority leg unproven; lab peer address loss), B6 tunnel egress blocked (A3 premise), B7 PARTIAL with BGP FAIL (F80: zebra-rs document rejection), B8 blocked. Disclosure notes appeared in no apply (F81). VM cleanup done, configVersion 1270. No closure is claimed (ED-02a.4/b.4, ED-08, ED-02f.4, ED-04d and AG-09b are not all-legs-pass); 21 parents unchanged. Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push.
  The plan as fixed beforehand follows as the record of what was run.
- **Tranche 35 plan (as fixed before the run):** the single-VM cradle remainder as
  one tranche. MLD/RA and the direct-.deb fallback
  are decision-pending: whether they ride along
  is undecided, and unless a decision fixes their
  pass criteria beforehand they are not pass
  conditions of this tranche and a not-run leg is
  never counted. The ED-02b.1 kernel quality and
  ED-02b.2/ML-01a AF-XDP IPv6/tunnel-loopback
  remainders from the closure audit are not in
  this tranche's core (different planes); they
  ride a later tranche or a decided ride-along.
  0. **Preconditions (closure-audit remainders):**
     formal P6-14 apt leg (fresh/pre-zebra shape:
     apt installs pinned zebra-rs 26.12.4 and
     cradle-rs 1.1.10 unaided, `apt-cache policy`
     capture, pin survives
     `apt-get upgrade --dry-run`, record apt vs
     direct-.deb path) for ED-02g.1/g.2 / ED-05a/b,
     and P6-01d idempotence (Ansible cradle
     convergence plus a second run changed=0 plus
     agent apply) for ED-02h.4. Supporting evidence
     through tranche 34 does not substitute.
  1. **ED-02a.4 topical-set remainder** (P6-03d,
     P6-04d, P6-05e, P6-06d, P6-07d, P6-12g,
     P6-13c): cradle hybrid forms under traffic --
     NAT/firewall, IPv6, tunnels, LAN-NAT 1:1,
     tc HTB QoS, strongSwan IKEv2 on the cradle
     forwarding path -- each with apply, traffic
     both directions, counters/captures,
     idempotent re-apply and clean retract.
     Bridge/SVI/transit/cold-state ND/DIA already
     proven through tranche 34 are sanity checks,
     not re-claimed as the topical set.
  2. **ED-02b.4 / ED-08 cradle multilink**
     (P6-08d, P6-09d): zebra-rs static-route
     injection steering under traffic -- priority/
     swap egress captured at the peer, quality
     re-selection under impairment, carrier-down
     timed failover and failback, IPv6 steering,
     load-balancing ECMP form recorded as such,
     and the tunnel-link egress question (kernel
     tunnel device is not an eBPF port: punt or
     drop, recorded as observed). All topical legs
     are required; static nexthop selection alone
     does not pass ED-08a/b.
  3. **ED-02f.4 / AG-09b ride-along** (P6-15d/e):
     zebra-rs + cradle readback set (OSPF/BGP/
     prefix/policy, dropped-knob notes) and the
     `get-bgp-status` verb returning the
     Established peer through the management
     workflow, raw vtyctl surface captured.
  Pass criteria are the numbered items as written;
  never claim a leg ran that did not run, never
  close a parent on one variant, and record
  sub-entry outcomes only (ED-02a.4, ED-02b.4,
  ED-08a/b, ED-02f.4, AG-09b, ED-02g.1/g.2,
  ED-05a/b, ED-02h.4 as their legs prove).
- **Tranche 36 ran (2026-12-27, fail-closed guard, F81 notes,
  bridge-punt probe):** Tranche 36 (2026-12-27, F76-F78 bridge-punt probe; a probe tranche -- manual establishment is method proof only, not a product pass) ran: leg 0 guard/F81 established (masquerade alone applies with its disclosure note matching reality; firewall deny / LAN-NAT / tunnel / IKEv2 refused by name with HTTP 502, configVersion unchanged, no partial apply, DIA kept); F76 PARTIAL -- bridge core established (manual tcx punt of routed-port-destination IPv4 ahead of cradle_tc made masquerade and LAN-NAT work in both directions, fragment/ICMP-error, priority/swap steering and bridge regression established, no plaintext or untranslated egress in the relevant captures), but firewall deny in the product rendering did not work: under the fwd VRF the nftables forward hook sees IN=fwd rather than the physical ingress name, so the iifname rendering must be corrected (F76 sub-mechanism, no new finding number); load-balancing did not distribute (single-nexthop kernel table, egress WAN-B only; disclosed, not established); with punt combined DSCP marking reached the wire (EF) while reverse-policer distinction remained absent (F79 remainder), HTB caps stayed effective; transition leak-window quantification was not run (disclosed). F77 not established: tunnel decapsulation is consumed at the XDP stage (cradle_xdp) and never reaches the TC punt, and enslavement / static-neighbour / port / GRE forms all failed to carry traffic. F78 PARTIAL: charon started in the fwd VRF established the SA and re-established after restart, but inner traffic failed (F77-dependent) and peer-origin initiate did not establish; fail-closed held (no plaintext egress). No new findings. VM cleanup done, configVersion 1388, all interfaces unassigned, AF-XDP restored, no residue. No closure is claimed; 21 parents unchanged, and the guard is not lifted. Concurrent product work (separate owner) implements the F76 punt extension A -- routed-port-destination IPv4 punted to the kernel via reflexion_punt, with the nftables forward/input/classify iifname rendering corrected to work under the fwd VRF -- but guard lifting waits for that implementation plus a passing re-verification; the tunnel/IKEv2 guards stay. F77/F78 remain a next-stage decision (D probe, disabling eBPF on routed ports, or formalising the restriction), undecided here.
  The plan as fixed beforehand follows as the record of what was run.
- **Tranche 37 ran (2026-12-27, F76 punt re-verification, F82):** Tranche 37 (2026-12-27, F76 punt re-verification; the guard was temporarily lifted only in a verification build, the product build guard intact) ran all legs: leg 0 guard PASS (deny outbound/inbound, port-forward, LAN-NAT, tunnel none and IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept); leg 1 masquerade PASS; leg 2 punt direct proof PASS (tcx order reflexion_punt before cradle_tc, routed_macs, run_cnt rising); leg 3 QoS PASS (HTB caps effective, DSCP EF on the wire; reverse-policer distinction appeared and is recorded only, with no upgrade of F79); leg 4 steering PASS after a lab-shape supplement (priority/swap), load-balancing single-egress only as a disclosed remainder; leg 5 bridge PASS; leg 6 transition/restart PASS; leg 7 transition leak window: leak present, no pass claimed (1,044 packets in 10 clusters of about 0.19-0.24 s each, all untranslated, steady-state deny effective, mechanism undetermined); leg 8a deny PASS, 8b LAN-NAT 1:1 PASS, 8c inbound deny-all PASS, 8d port-forward FAIL (new F82), 8e deny+LAN-NAT PASS. F82: backend syncgen flattened `classification.destination.ipProtoPort`'s contents into `destination` while the agent reads `destination.ipProtoPort.interface`, so port-forward (and nat1to1 in the same shape) in the saved shape always failed apply on every plane; fixed in patch 225, live re-verification pending, no pass claimed. VM cleanup done, configVersion 1482, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay); the transition leak-window mechanism and the guard-lifting decision are the next stage.
- **Tranche 38 ran (2026-12-28, F82 live re-verification, leak-window mechanism, F83):** Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.
- **Tranche 40 ran (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression):** Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
- **Tranche 41 ran (2026-12-29, F87 re-verification, F88 observation, regression):** Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.
- **Tranche 42 ran (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression):** Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
- **Tranche 43 ran (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression):** Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
- **Tranche 44 ran (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression):** Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
- **Tranche 45 equivalent ran on the new KVM lab (2027-01-01, patch 247, F91):** Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
- **Tranche 46 (2027-01-01, KVM lab, patches 248-249):**
  leg 0 LAN-NAT alone PASS (F91 resolved live), leg 1
  LAN-NAT with multilink FAIL (reply re-steered out the
  WAN; reproduced by the multilink policy alone, neither
  F91 nor F88), leg 2 nat1to1 regression / overlap
  PARTIAL, leg 3 QoS policing distinction and EF PASS,
  leg 4 cradle guard PASS (tunnel VXLAN/IKEv2 named
  refusal; cradle IPv6 static-route 502 a separate
  observation), leg 5 cleanup/secret scan PASS (final
  configVersion 72). The leg 1 mechanism is F92 (WAN
  classified LAN in the multilink inventory, lan-rx
  policy attached on WAN ingress; kernel unrestricted
  steering rule the same shape); patch 250 fixes both.
  A KVM lab, not a substitute for tranche 45 proper on
  the original VM. No parent closed; 21 parents
  unchanged.
- **Next (not run):** tranche 47 on the KVM lab -- F92
  re-verification at patch 250 (multilink policy alone
  priority and swap, LAN-NAT with multilink, the
  apply-on-wan-rx shape, kernel-plane multilink ingress
  restriction, nat1to1/QoS regression spot checks,
  cleanup). Separately, when the original VM returns,
  tranche 45 proper there (prestate configVersion 2492,
  residual-XDP observation) still runs as its own
  tranche; the KVM results do not substitute for it.
  The nat1-overlap combined semantics and the cradle
  IPv6 static-route 502 stay remainders for the
  maintainer, recorded not mixed into the pass bar
  unless separated beforehand. Guard lifting, the
  edgeAccess other-WAN semantics and the F88 fix
  direction stay maintainer decisions. No parent closes
  on tranche 46 alone.
- **Tranche 36 plan (as fixed before the run; fail-closed guard, F81 notes, bridge-punt probe):** (1) guard legs -- cradle apply with firewall
  deny, LAN-NAT 1:1, port-forward, tunnel (none/psk) and IKEv2 (PSK and
  certificate) shapes is refused by name, each also combined with
  masquerade; masquerade alone applies with its disclosure note visible
  in the apply response; DIA/IPv6/multilink/bridge shapes still apply;
  retract-to-empty and re-apply converge, and a plane switch away from
  cradle with a tunnel shape is not wedged. (2) F81 leg -- disclosure
  notes (hybrid/ECMP/QoS/masquerade) appear verbatim in the apply
  response on first apply and on idempotent re-apply. (3) Bridge-punt
  probe (design memo section 4): manual punt-all-IPv4 for F76
  (masquerade/deny/LAN-NAT both directions, conntrack, egress
  interference, steering coexistence, bridge regression, transition
  windows) and decap-stage/enslavement/charon-in-fwd probes for
  F77/F78. Common pass bar: no plaintext or untranslated egress and no
  deny-target passage in any WAN capture; a failed probe formalises
  the restriction instead of lifting the guard. F79 is judged
  separately in its disclosed-acceptance frame; F80 (BGP document) is
  a separate rendering fix. No parent closes on tranche 36 alone.
### P6-09 — Multilink failover and quality re-selection

- **Items:** ML-01 (failover/quality), ED-02b, ML-04
  (observation leg — see P6-10).
- **Sub-entries (patch 83):** **P6-09a** failover / quality
  re-selection / IPv6 / per-policy overrides on VPP+DPDK as
  written; **P6-09b** same set on VPP+AF-XDP; **P6-09c**
  kernel steering failover **and quality re-selection**
  (P6-12 leg 6 — previously only cable-disconnect re-steering
  was tested on kernel, so kernel quality re-selection had no
  leg); **P6-09d** cradle failover/quality/IPv6 form as
  P6-08d (ED-02b.4, tranche 35).
  All four topical legs are required within a and within b;
  e.g. carrier-down passing without the quality leg leaves
  that sub-entry open.
- **Procedure:**
  1. **Carrier-down failover, timed.** Continuous timestamped
     ping client1→client2 (`ping -D -i 0.2`) plus a long
     iperf3. Disconnect `edge1` NIC2's cable in VirtualBox
     (WAN-A). Record: time of disconnect, last successful ping
     via WAN-A, first successful ping via WAN-B (interface
     counters confirm the path), iperf3 behaviour (stall vs
     reset). Reconnect; record failback behaviour (immediate,
     damped, or none — whichever the implementation does, the
     record states it).
  2. **Quality-driven re-selection.** Requires deterministic
     impairment: insert the `impair` bridge VM in the WAN-A
     path and apply `tc qdisc add dev <wan-a-side> root netem
     delay 400ms loss 5%` (above the default profile ceilings,
     user guide section 4.1), with a link-quality group in the
     policy. Traffic must re-select WAN-B within a bounded
     time (record it; eligibility flips after 3 consecutive
     evaluations). Remove impairment; record re-selection back
     or its absence.
     Without the impairment VM this leg is **blocked** in the
     multi-VM topology, not passed (the single-VM variant,
     section 12, unblocks it with `tc netem` on the peer
     namespace): injecting quality values via the plugin CLI
     (`fwabf quality …`) exercises the selector but not the
     measurement path, and is recorded as a partial substitute
     only if explicitly labelled as such.
  3. **IPv6 multilink** (reflexion extension): repeat leg 1
     with IPv6 traffic and an ip6-attached policy;
     `vppctl show fwabf policy6` / `label6` captures.
  4. **Per-policy quality overrides** (extension): tighten one
     policy's ceilings so the impaired link becomes ineligible
     for that policy only; a second policy on defaults keeps
     using it. `vppctl show fwabf quality-requirements`
     captures.
- **Pass:** failover completes with a measured interruption
  (report the number; there is no pre-committed target — the
  first run establishes the baseline, and any interruption
  beyond a few seconds is a finding, not a pass), quality
  impairment moves traffic, IPv6 form behaves as IPv4,
  overrides scope per policy.
- **Evidence:** timestamped ping logs spanning each event,
  counter pairs proving path change, fwabf show captures,
  impairment commands used, measured interruption times.
- **Tranche 20 result (2026-12-22):** the carrier-down leg of
  P6-09b FAILed with P6-08b (F52): with WAN-A carrier down,
  label hits kept rising on the down WAN (+17) and never
  moved to WAN-B -- no failover, on top of the F52 traffic
  blackhole. Carrier-down failover is a separate
  unimplemented design decision recorded under F52 in the
  register (AF-XDP carrier is not propagated to VPP hardware
  link state); the patch-167 F52 fix heals resolution
  changes, not carrier loss, so tranche 21 must record
  failover behaviour as observed, not assume it.
- **Tranche 21 result (2026-12-22):** carrier-down was
  observation only (not a pass/fail leg): with priority
  established and WAN-A carrier down, ping lost 10/10,
  label hits kept rising on the down WAN (+17) and never
  moved, and carrier up restored traffic immediately --
  failover absent as implemented then. Patches 172-173
  implement the host-carrier feed (maintainer decision
  2026-12-23, option (a)); tranche 22 runs procedure 1
  as the timed leg (ping -D -i 0.2 interruption
  measurement, failback recorded). Quality, IPv6 and
  override legs were not run in tranche 21.
- **Tranche 22 result (2026-12-23):** P6-09b carrier
  timed leg PASS. Priority established first
  (bidirectional ping 5/5, iperf about 303/355
  Mbit/s); WAN-A carrier down during `ping -D -i 0.2`
  plus a long iperf3 (45 s, 333 Mbit/s sender)
  interrupted replies for 1.03 s (4 lost), label hits
  moved to WAN-B (0 -> 11 -> 56) and froze on WAN-A,
  reverse ping stayed 5/5 during failover, and
  carrier up failed back within about 3 s (WAN-A hits
  resumed, WAN-B froze; bidirectional ping 5/5). The
  host-carrier feed (patches 172-173) is confirmed
  live. This passes the carrier leg only:
  ED-02b.2 / ML-01a closure is not claimed -- quality
  re-selection, IPv6, overrides, load-balancing and
  the kernel leg remain for tranche 23.
- **Tranche 23 result (2026-12-23):** quality
  re-selection PASSed (link-quality group, netem
  delay400 = 400 ms + 5% loss on WAN-A: re-selected
  to WAN-B in about 15 s -- WAN-A hits froze, WAN-B
  hits rose -- and back to WAN-A about 30 s after
  removal; bidirectional ping 5/5, iperf about 272
  Mbit/s). The per-policy override PASSed (plugin
  CLI `fwabf quality-requirements policy 31 rtt 10`
  tightened only the /24-side rule; under mild
  impairment the tightened side's pings moved to
  WAN-B +10 / WAN-A +0 while the default side stayed
  WAN-A +10 / WAN-B +0; clear removed the override).
  IPv6 multilink FAILed as new finding F57:
  fd00:60::/64 priority and swap applied 200 and
  ping6/iperf6 passed, but policy6 matched 113,920 /
  applied 0 / fallback 113,920 with label6 hits 0 --
  plain routing only, no steering. There is no
  gateway6 in the original, so the v6 next-hop
  source is a maintainer design decision; patch 178
  names unsteerable rules and does not add steering.
  Kernel quality re-selection (P6-09c) worked with
  the steering table pre-created (about 15 s to
  WAN-B under delay400, back on removal), but the
  kernel leg FAILed overall as F58/F59 (P6-08
  above) and its carrier timed leg is unmeasured.
  ED-02b.2 / ML-01a and ED-02b.1 are not closed.
- **Tranche 24 result (2026-12-24):** kernel
  carrier timed failover PASSed (carrier-down
  re-steer with 1 lost ping, 0.42 s maximum reply
  gap, failback on carrier up). AF-XDP IPv6
  failover was unreached (F60, P6-08 above).
  ED-02b.2 / ML-01a and ED-02b.1 are not closed.

### P6-10 — Plugin throughput / mutex observation

- **Items:** ML-04 (observation only — the item closes or
  stays open on whether contention is visible, per its own
  unblock condition).
- **Sub-entries (patch 83):** **P6-10a** measurement on
  VPP+DPDK (ML-04a, the only sub-entry that can close or
  sustain ML-04); **P6-10b** VPP+AF-XDP — **N/A, with reason**
  (register ML-04: common plugin frame path, DPDK bound
  covers the lower-ceiling form). Kernel/cradle N/A (no
  plugin). Numbers from any other attachment or medium
  (AF-XDP, netns veth) are observations, not ML-04 evidence.
- **Procedure:** During P6-08/P6-09 traffic, run iperf3 at
  increasing parallel-stream counts and packet sizes (UDP,
  small packets for pps pressure: `iperf3 -u -l 256 -b 0`).
  Record achieved throughput/pps, VPP worker CPU
  (`vppctl show runtime`, host `top`/`mpstat`), and whether
  throughput scales with streams or plateaus early. Compare
  policy-attached vs policy-detached forwarding on the same
  path.
- **Pass/fail:** none pre-committed. The deliverable is the
  measurement table with conditions (vCPUs, packet size,
  streams). If a plateau attributable to the single mutex is
  visible, ML-04 stays open with the numbers attached; if
  forwarding is NIC/VM-bound first, ML-04 can be closed as
  "unmeasurable below the platform ceiling" with the same
  numbers.
- **Evidence:** iperf3 JSON per step, `show runtime` captures,
  CPU utilisation record.

### P6-11 — FRR live daemon behaviour

- **Items:** ED-14, ED-02d, ED-02e.
- **Sub-entries (patch 83):** **P6-11a** FRR live apply +
  readback + adjacency/session + BGP read verb, kernel FIB
  (ED-02d.1 / ED-14a); **P6-11b** FRR + VPP+AF-XDP linux-cp
  leg (ED-02d.2 / ED-14b); **P6-11c** FRR + VPP+DPDK linux-cp
  leg (ED-02d.3 / ED-14c); **P6-11d** `FRR_NAME_PREFIX` check
  (ED-02e, leg 3); **P6-11e** FRR + cradle — **N/A, with
  reason**: cradle requires zebra-rs. The BGP read verb's
  zebra-rs form is P6-15e / AG-09b, not this test; FRR passing
  it does not close AG-09.
- **Procedure:**
  1. With the FRR plane applied (OSPF between the edges over
     WAN-A plus a static route), on `edge1`:
     `vtysh -c 'show running-config'`,
     `vtysh -c 'show ip ospf neighbor'`,
     `vtysh -c 'show ip route'`; confirm the generated
     configuration is what the daemons run, the OSPF adjacency
     is Full, and routes are installed in the kernel FIB and
     visible in VPP (`vppctl show ip fib` — the linux-cp path; this leg is
     P6-11b or P6-11c depending on attachment, and both
     attachments are required sub-entries).
  2. Change the configuration through the management workflow
     (add/remove a static route, change an OSPF parameter);
     apply; read back again — the running config must track
     the change without daemon restart.
  3. `FRR_NAME_PREFIX` check (ED-02e): inspect generated
     route-map/prefix-list names in the running config for the
     assumed `"flexiwan"` prefix and record whether the live
     daemons accept and retain them as generated.
  4. BGP leg: configure a BGP session edge1↔edge2, advertise
     the LAN prefixes, verify `vtysh -c 'show bgp summary'`
     Established and prefixes exchanged; the agent's
     `get-bgp-status` read (frontend device BGP view) returns
     the live summary, not `{}`.
- **Pass:** generated config live-applies and reads back,
  adjacency/session states healthy, changes converge, BGP read
  verb returns real data. For P6-11b the criteria are forward
  traffic plus advertisement/convergence: reverse-initiated
  traffic toward an advertised LAN under `wanNatEnabled=true`
  is dropped by NAT44 as original semantics (maintainer
  decision 2026-12-21, register ED-02d.2) and is N/A for the
  leg, not a failure. Optional confirmation leg (not a pass
  condition): repeat with `wanNatEnabled=false` (routed WAN)
  and confirm reverse-initiated ping passes.
- **Evidence:** vtysh captures before/after change, FIB
  captures, frontend BGP view capture.

## 6. Kernel-plane block

Snapshot point (b) first. Switch `edge1` (and `edge2` where the
test needs both ends) with `edge_dataplane: kernel`, playbook
re-run, agent `--dataplane kernel`, full sync on plane change
(user guide section 5.1). Management NIC untouched throughout.

### P6-12 — Kernel plane: tunnels, NAT/firewall, tc HTB, multilink steering

- **Items:** ED-02a.1 / ED-02b.1 kernel-plane legs and, in
  leg 7, ED-02a.4 cradle (the compatibility matrix marks
  kernel rendering verified, live behaviour ED-02).
- **Sub-entries (patch 83):** **P6-12a** kernel tunnels
  (VXLAN and GRE+xfrm, leg 1); **P6-12b** kernel NAT/firewall
  (leg 2); **P6-12c** kernel tc HTB QoS (leg 3); **P6-12d**
  kernel multilink steering (leg 4); **P6-12e** kernel IPv6
  forwarding + LAN-NAT 1:1 (leg 5, new in patch 83);
  **P6-12f** kernel quality-driven re-selection (leg 6, new);
  **P6-12g** cradle repeat of the applicable legs (leg 7 —
  previously an optional smoke that closed nothing; now the
  required ED-02a.4 evidence run; cradle multilink
  steering itself is P6-08d/09d, ED-02b.4). Passing
  P6-12a–f passes the kernel sub-entries only; it says
  nothing about the VPP planes, and vice versa.
- **Procedure:**
  1. **Tunnels + wire format.** VXLAN (and GRE+xfrm if
     configured) tunnel edge1↔edge2; traffic client1↔client2;
     `tcpdump` on the edge WAN netdev proves encapsulation on
     the wire (this is the capture the DPDK plane cannot give).
  2. **NAT/firewall.** Repeat P6-03's NAT-source and
     deny-policy legs; `nft list ruleset` shows the
     `reflexion` table carrying them.
  3. **tc HTB QoS.** QoS policy applied; `tc qdisc/class/filter
     show dev <wan>` shows the HTB tree; iperf3 under a capped
     class saturates at the class rate; a realtime-class flow
     keeps latency bounded while a bulk flow saturates the
     link (ping RTT during bulk transfer, with and without the
     policy).
  4. **Multilink steering.** Path-selection policy applied;
     `ip rule show` shows agent-owned rules in the 20000+
     priority band and `ip route show table 200` (and up) the
     steering tables; traffic follows the selected link;
     cable-disconnect WAN-A and confirm re-steering to WAN-B
     with timed ping as in P6-09; load-balancing group renders
     as ECMP (record the flow-hash split, the disclosed
     semantic difference).
  5. **IPv6 + LAN-NAT 1:1 (patch 83).** Repeat P6-04 over the
     kernel plane (ping6/iperf3 `-6`, kernel FIB captures) and
     P6-06's 1:1 mapping in nftables form (both directions,
     delete converges to empty).
  6. **Quality-driven re-selection (patch 83).** As P6-09
     leg 2 (impairment on WAN-A), traffic must re-steer to
     WAN-B by eligibility, not only on carrier loss; IPv6
     steering likewise.
  7. **Cradle repeat (patch 83).** Switch to
     `edge_dataplane: cradle` (zebra-rs control) and repeat
     legs 1–6 in cradle form: native bridge forwarding,
     hybrid tunnels/firewall/LAN-NAT, tc HTB, IPv6. Multilink
     steering is the ED-08 injection form, proved by
     P6-08d/09d (ED-02b.4), not by this leg. This leg is required evidence for ED-02a.4, not
     an optional smoke.
- **Pass:** each leg behaves as its VPP counterpart did, with
  the two disclosed differences (ECMP flow hashing, wan-rx
  counted-not-applied) observed as documented, not as
  surprises. Each sub-entry P6-12a–g passes or fails on its
  own legs.
- **Evidence:** tcpdump encapsulation excerpt, nft/tc/ip-rule
  captures, iperf3 JSON, timed ping log for re-steering.

### P6-13 — strongSwan IKEv2 negotiation

- **Items:** ED-02a IKEv2 legs per plane.
- **Sub-entries (patch 83):** **P6-13a** strongSwan PSK form,
  kernel plane; **P6-13b** strongSwan certificate form, kernel
  plane (previously "if time permits" — a PSK pass could
  close the IKEv2 leg with the certificate form untested;
  both are required); **P6-13c** strongSwan on cradle (same
  rendering, cradle forwarding path); **P6-13d** VPP ikev2
  plugin on VPP+DPDK (step 4); **P6-13e** VPP ikev2 on
  VPP+AF-XDP. "Both forms" in the pass criteria means all
  five sub-entries, not one kernel form plus one VPP form.
- **Precondition:** `edge_strongswan: true` on both edges,
  kernel (or cradle) plane — strongSwan is the kernel-family
  IKEv2 form; the VPP plane's ikev2 plugin is a separate leg
  (step 4).
- **Procedure:**
  1. IPsec peer configured through the management workflow
     (PSK form for P6-13a, certificate form for P6-13b — both
     required, in that order). Apply.
  2. `swanctl --list-conns` shows the rendered connection
     (`/etc/swanctl/conf.d/reflexion.conf`, mode 0600);
     `swanctl --list-sas` shows IKE SA established and CHILD SA
     installed with the expected traffic selectors.
  3. Traffic client1↔client2 through the IPsec tunnel;
     tcpdump on the WAN netdev shows ESP, not plaintext;
     byte counters in `--list-sas` move.
  4. VPP-plane leg (separate apply, VPP dataplane): IKEv2
     tunnel via the VPP ikev2 plugin against the same peer;
     record SA establishment and the replay-window CLI state
     (512, per the recorded ED-03 resolution). The known
     residual limitations (peer-driven SA lifetime, PFS not
     initiator-enforceable) are not re-litigated here; the test
     records behaviour, not wishes.
  5. Rekey/teardown: remove the peer, apply, confirm SAs are
     gone or recorded as lingering until charon restart (the
     documented swanctl no-unload behaviour) — whichever
     happens is the record.
- **Pass:** IKE+CHILD SAs establish on both forms, traffic is
  ESP on the wire, counters move, removal behaviour matches
  the documentation.
- **Evidence:** swanctl captures, tcpdump ESP excerpt, iperf3
  JSON, VPP ikev2 show captures.
- **Tranche 19 result (2026-12-21):** P6-13b PARTIAL on both
  planes -- generation/storage/secrecy, VPP local-key load
  and clean retract proven live, negotiation failed on the
  F50 identity form (fixed in code in patch 164). Remaining:
  kernel negotiation re-verify in the single-VM netns scope,
  VPP-to-VPP certificate negotiation and full redistribution
  proof (multi-VM). ED-02a.1 stays partial.
- **Tranche 20 result (2026-12-22):** P6-13b kernel PASS
  (F50 confirmed live): rendered `remote.id`
  `CN=p6-peer-machine`, both ends ESTABLISHED/INSTALLED,
  bidirectional tunnel ping/iperf, ESP counters rising,
  idempotent re-apply holding the SA, secrecy re-confirmed,
  clean retract. ED-02a.1's single-VM remainder is closed;
  it stays partial on VPP-to-VPP certificate negotiation and
  full redistribution proof (multi-VM), with the
  kernel-to-VPP certificate limitation standing.

## 7. zebra-rs block

Snapshot point (c) first.

### P6-14 — zebra-rs apt install end to end

- **Items:** ED-05, ED-02g.
- **Sub-entries (patch 83):** **P6-14a** zebra-rs package by
  apt (ED-05a / ED-02g.1); **P6-14b** cradle-rs package by apt
  (ED-05b / ED-02g.2 — required, no longer conditional on the
  cradle plane being selected for other tests).
- **Procedure:** On a fresh edge VM (or `edge2` reverted to a
  pre-zebra snapshot): run the Edge Ansible with
  `edge_control_plane: zebrars`. The playbook's keyring +
  deb822 + pin flow must fetch zebra-rs `26.12.4` and
  cradle-rs `1.1.10` (both required sub-entries, patch 83) from the
  project's apt repository through apt itself. Since patch 193
  the playbook falls back to the direct `.deb` under the same
  URI with SHA256 verification when the pin has left the apt
  index (F63), and holds the installed package; record which
  path was taken. `apt-cache policy zebra-rs cradle-rs`
  afterwards; confirm the pin holds against `apt-get upgrade
  --dry-run`.
- **Pass:** apt installs the pinned versions unaided; pin
  survives an upgrade dry-run; zebra-rs service running.
- **Evidence:** playbook output, `apt-cache policy` capture,
  service status.

### P6-15 — zebra-rs live readback beyond static routes; BGP read surface

- **Items:** ED-04, ED-02f; AG-09 (zebra-rs BGP half —
  surface capture only, see below).
- **Sub-entries (patch 83):** **P6-15a** zebra-rs readback
  set (OSPF, BGP, prefix/policy, dropped-knob notes) on
  kernel (ED-04a / ED-02f.1); **P6-15b** same set zebra-rs +
  VPP+AF-XDP (ED-04b / ED-02f.2); **P6-15c** zebra-rs +
  VPP+DPDK (ED-04c / ED-02f.3); **P6-15d** zebra-rs + cradle
  (ED-04d / ED-02f.4); **P6-15e** AG-09 BGP read-surface
  capture (step 3 — passes no register sub-entry by itself).
  This test previously named no data plane, so any single
  combination could have closed ED-04.
- **Procedure:**
  1. Agent on `--plane zebrars`. Apply, in sequence, through
     the management workflow: static route (known-good
     baseline), OSPF, BGP session to the peer, prefix-set /
     policy constructs. After each apply:
     `vtyctl show "show running-config yaml"` readback must
     contain the document's normalised lines (the native YAML
     form; the vtysh form answers CLI brace syntax in both
     zebra-rs 26.12.1 and 26.12.4 -- finding F63. The agent already
     verifies this and fails the apply otherwise — the test
     confirms the agent's verdict matches reality), plus
     daemon state (adjacency/session) and kernel FIB.
  2. The un-mappable knobs (send-community, keepalive,
     multipath-relax, priority, custom lines, route-map
     redistribution) are counted in plan notes — confirm the
     notes name them and nothing else silently vanished.
  3. **AG-09b verb re-test (implemented in patch 95):** with
     BGP Established, read the status through the management
     workflow (`GET /api/devices/{id}/bgp/status?getEdgeData=true`)
     and confirm the peer shows Established with its prefix
     count. Also capture the raw surface for the record —
     `vtyctl vtysh -c 'show bgp summary json'` and
     `vtyctl vtysh -c 'show bgp summary'` — and record which
     form zebra-rs 26.12.4 actually answers; if neither
     matches what the agent parses, that is a defect against
     AG-09b, not a pass.
- **Pass:** OSPF/BGP/policy YAML live-applies and reads back;
  notes account for every dropped knob; the BGP status verb
  returns the Established peer through the management
  workflow (AG-09b), with the raw vtyctl surface captured.
- **Evidence:** readback captures per step, plan-notes capture,
  vtyctl surface transcript.

### P6-16 — VPP packet traces: verb re-test

- **Items:** AG-09 (trace half — sequence capture only).
- **Sub-entries (patch 83):** **P6-16a** trace verb on
  VPP+AF-XDP (AG-09a.1); **P6-16b** trace verb on VPP+DPDK
  (AG-09a.2 — node names/input arc differ by attachment, so
  one does not prove the other).
- **Implemented (patch 95):** `get-device-packet-traces`
  runs the original agent's sequence through vppctl —
  `clear trace`, `trace add <input-node> N` per candidate
  node for the attachment, a bounded wait (`timeout`
  default 5 s, max 7 s, inside the backend's 10 s channel
  wait), `show trace max N`, `clear trace` — and returns the
  capture lines without the header. This test re-tests that
  verb live; it is no longer surface capture.
- **Procedure:** On `edge1` (VPP plane, traffic running from
  P6-03/P6-08 shape): request traces through the management
  workflow (`GET /api/devices/{id}/traces?packets=10&timeout=5`)
  and confirm real captured packets come back; repeat with
  no traffic (empty list, not an error); confirm tracing is
  off afterwards (`vppctl show trace` shows no armed trace
  collecting new packets). Record which candidate node the
  running VPP accepted (`vppctl show node` for the record).
- **Pass:** the verb returns real trace lines for the
  attachment under test under ping-rate traffic, the
  no-traffic form is an empty list, and tracing is left
  off. High-rate capture is not a pass condition and is
  not guaranteed (F49: VPP AF-XDP-input capture behaviour,
  probe-proven 2026-12-21 not a verb defect; register
  AG-09). Optional discriminator, not a pass condition:
  arm 1000 during iperf, small-packet high-rate and
  full-size low-rate runs to separate rate from size on
  the AF-XDP attachment. A named error or a node name the
  pinned build does not have is a defect against
  AG-09a.1/a.2, recorded with the transcript. AG-09 also
  needs AG-09b (P6-15e).
- **Evidence:** full vppctl transcript, trace output sample,
  frontend error capture.

## 8. Applications, upgrade, and Ansible live runs

### P6-17 — Docker addon live start (remotevpn form)

- **Items:** ED-02i.1 (compatibility doc: real Docker/ntopng
  startup is a real-host confirmation item).
- **Sub-entries (patch 83):** single form (ED-02i.1). The
  host-resident form is P6-18 / ED-02i.2–i.3; P6-17 passing
  does not narrow those.
- **Precondition:** `edge_docker: true` on `edge1`.
- **Procedure:** Install a container-form application through
  the management workflow (app store purchase / `add-app-install`
  job path); confirm the agent pulls/starts the container
  (`docker ps`, image present), injects its configuration,
  wires its networking, and reports lifecycle state back;
  exercise the application's function at smoke level (for a
  remote-access VPN form: a client connects and reaches
  `client1`'s LAN address); uninstall and confirm the
  container and its wiring are removed.
- **Pass:** lifecycle (install → running → functional →
  removed) completes through the job path with state reported
  at each step.
- **Evidence:** docker captures per step, job records,
  functional smoke output, journal excerpts.

### P6-18 — ntopng host-resident addon

- **Items:** ED-02i.2 (agent half) and ED-02i.3
  (management-triggered half, blocked).
- **Sub-entries (patch 83):** **P6-18a** agent half,
  cli-injected (ED-02i.2); **P6-18b** management-triggered
  half (ED-02i.3 — blocked until a backend sends the job).
  A cli-injected pass is P6-18a only and must not be recorded
  as the applications leg closing.
- **Precondition:** `edge_ntop: true` (PF_RING DKMS + ntopng
  maintained host-side by the playbook; the agent never
  apt-installs them). Note the Secure Boot / DKMS caveat from
  the user guide if the VM enforces it.
- **Reality check:** the fork backend has no monitorntop logic
  and never sends the job, so the management workflow cannot
  trigger this addon today. The exercisable path is agent-side:
  inject the install request set with
  `reflexion-agent cli -f requests.json` (user guide section 3)
  and verify lifecycle + tap wiring; or record the leg as
  blocked on the backend half. Either outcome is recorded
  plainly — a cli-injected run proves the agent half only.
- **Procedure:** Playbook run with `edge_ntop: true`; confirm
  PF_RING module loads (`lsmod`, `dmesg` tail) and ntopng
  service state; inject the application install; confirm the
  agent starts/wires the tap, ntopng sees LAN traffic during
  an iperf3 run (its UI or counters), then uninstall and
  confirm clean removal. Absent-package behaviour: on a host
  without the packages, the agent must error by name, not
  attempt installation.
- **Pass:** module + service + tap + observed traffic, or a
  precisely recorded blocker (DKMS build failure, missing
  backend path) with transcripts.
- **Evidence:** lsmod/dmesg/service captures, injection
  request/response, ntopng traffic evidence, journal excerpts.

### P6-19 — First live agent upgrade + forced-rollback drill

- **Items:** OP-09 (live-run half; host-OS upgrade remains
  open regardless).
- **Sub-entries (patch 83):** **P6-19a** happy-path upgrade
  (OP-09a.1); **P6-19b** checksum refusal (OP-09a.2);
  **P6-19c** forced rollback (OP-09a.3); **P6-19d** downgrade
  refusal (OP-09a.4). All four are required; host-OS upgrade
  (OP-09b) is not in this test and OP-09 stays open on it
  regardless of P6-19's outcome.
- **Precondition:** a release tarball pair to upgrade between.
  Until the first tag exists (OP-07 remainder), build two
  versioned edge tarballs locally with
  `scripts/package-release.sh` (the running version and a
  locally bumped one) and serve them from a local release base
  (`releaseBase` in the instruction or
  `REFLEXION_RELEASE_BASE` on the device — user guide
  section 5.4). Snapshot point (d) first.
- **Procedure:**
  1. **Happy path.** Post the upgrade schedule
     (`POST /api/devices/<id>/upgdSched` with `version` +
     `sha256` from the tarball's `SHA256SUMS` entry). Observe:
     download, checksum verification, staged `--version`
     check, `current` swap, launcher restart, reconnect within
     the health window (`edge_upgrade_health_secs`, default
     300), `upgrade.json` history, local-UI Home row, device
     document `upgrade` field. Traffic (ping) interruption
     measured across the restart.
  2. **Checksum refusal.** Schedule an upgrade with a wrong
     `sha256`; the agent must refuse, keep running the old
     binary, and audit the refusal.
  3. **Forced rollback.** Schedule an upgrade to a tarball
     whose agent cannot reconnect (e.g. built with a broken
     broker default, or block the backend port during the
     health window). The launcher must restore `previous`
     and restart it without operator action; device reconnects
     on the old version; audit shows rolled-back.
  4. **Downgrade refusal** (unforced), then forced downgrade
     succeeds if the drill wants the fleet back on the
     original version.
- **Pass:** all four behaviours as designed, audit trail
  complete at each step, no stranded device, interruption
  times recorded.
- **Evidence:** `upgrade.json` after each leg, journal
  excerpts, layout listing (`versions/`, `current`/`previous`
  links) before/after, ping log across restarts, schedule
  request/response pairs (checksums are public; tokens are
  not — redact).

### P6-20 — Management and reference Ansible live runs

- **Items:** OP-03 (aikonlee reference Ansible), plus the
  management-Ansible first live run recorded as a remainder in
  the register's BE-05 appendix row (it is not OP-03 — OP-03 is
  the Node reference environment; the two are run together
  here because both want a fresh VM).
- **Sub-entries (patch 83):** **P6-20a** management Ansible
  live run (step 1; BE-05 appendix remainder — setup +
  placeholder assert + registration + idempotence, all
  required); **P6-20b** aikonlee `setup-26.04.yml` (OP-03a);
  **P6-20c** aikonlee `teardown.yml` (OP-03b). No sub-entry's
  pass substitutes for another's.
- **Procedure:**
  1. On `mgmt` (fresh Ubuntu 26.04): run
     `ansible/management/setup.yml` end to end; backend service
     up, placeholder-secret assert proven (run once with
     placeholders and confirm the play fails; then with real
     values), frontend served, an edge registers against it
     (point `edge2` at it temporarily or register a throwaway
     device), idempotent re-run.
  2. On a second fresh VM (or `mgmt` reverted): run the
     aikonlee `setup-26.04.yml` full run, confirm the Node
     stack serves and a reflexion agent can register against it
     (the interop shape), then `teardown.yml` and confirm
     clean removal. The aikonlee playbooks live outside this
     repository (`ansible/aikonlee/` in the maintainer tree);
     record the commit/state they were run from.
- **Pass:** both playbooks converge live, asserts fire as
  designed, teardown removes what setup created.
- **Evidence:** playbook outputs, service states, registration
  proof, teardown output.

### P6-22 — Hybrid plane `vpp-dpdk-afpacket-wan`: bring-up, live shaping, retraction, performance (ED-18a)

- **Items:** ED-18a.2 (implementation evidence), ED-18a.3 (live
  shaping), ED-18a.4 (retraction/persistence), ED-18a.5
  (performance). Design:
  [edge/phase5/ed18-wan-af-packet-tc-design.md](edge/phase5/ed18-wan-af-packet-tc-design.md)
  sections 1, 5 and 8; operator surface in user guide
  section 2.1.1. The number was allocated after P6-21, but
  execution order is before it: run P6-22 before the P6-21
  teardown, which remains last. Per decision D7 this plane is
  not a fifth ED-02 variant: no P6-22 result passes any ED-02
  sub-entry, and P6-07a/b passing must not be recorded as
  hybrid shaping verified (or vice versa).
- **Sub-entries (patch 83):** **P6-22a** bring-up/boot
  convergence on the hybrid selection (precondition leg; passes
  no register sub-entry by itself); **P6-22b** ED-18a.2
  implementation-evidence audit at the tested commit;
  **P6-22c** ED-18a.3 live shaping under traffic; **P6-22d**
  ED-18a.4 retraction, plane switch, reboot and watchdog
  persistence; **P6-22e** ED-18a.5 performance measurement on
  target-class hardware plus the D9 acceptance decision.
  ED-18 itself additionally needs the ED-18b disposition
  (decision D8: superseded only when ED-18a validates), which
  no P6-22 leg passes — it is a maintainer decision recorded
  in the register.
- **Common setup:** snapshot first (section 2). Configure per
  user guide section 2.1.1: `edge_dataplane:
  vpp-dpdk-afpacket-wan`, `dpdk_mode: vm-nic`,
  `vpp_pci_devices` = LAN devices only,
  `edge_af_packet_wan_interfaces` = every WAN netdev,
  `edge_af_packet_wan_mtu` and `edge_af_packet_wan_offloads`
  recorded as run (the offload state is part of every result
  below — decision D4 keeps offloads on by default, so HTB
  accounting distortion under GSO is expected and must be
  visible in the record, not averaged away). Management
  interface designated and in no list. WAN addressing and the
  QoS policy go through the management workflow, never by hand
  on the edge. Record the policy as run: interface TX rate,
  realtime limit percent, queue weights and DSCP rewrites, from
  the applied plan.
- **Evidence (every sub-entry):** one bundle per sub-entry,
  `sh scripts/phase6-evidence.sh P6-22a ~/phase6-results` (and
  likewise b-e), plus the leg-specific captures below. The
  bundle's tc capture lists qdiscs/classes/filters without
  statistics, so class-counter evidence is always an explicit
  pair around the traffic:
  `tc -s class show dev <wan-netdev>`,
  `tc -s qdisc show dev <wan-netdev>` and
  `tc -s filter show dev <wan-netdev>`, before and after.
  Also capture `ethtool -k <wan-netdev>` (offload state),
  `ip -d link show <wan-netdev>` (MTU, driver state) and
  `vppctl show hardware-interfaces` (af-packet identity and
  enabled-features list) at each leg's start. Counter pairs,
  iperf3 `-J` output and DSCP tcpdump excerpts follow
  section 3; no bundle or excerpt may carry a device token.

**P6-22a — bring-up/boot.** Procedure: (1) Edge Ansible run on
the hybrid selection; convergence plus idempotence (second run:
no changes). (2) Verify ownership: LAN NICs on `vfio-pci`
(`lspci -k`), listed WAN netdevs on their kernel drivers with
no global IP address, MTU and offloads as configured, management
SSH answering throughout. (3) Verify in VPP: each af-packet
interface exists, `show hardware-interfaces` carries the
`Linux PACKET socket interface <netdev>` identity with no
`qdisc-bpass-enabled` feature (bypass disabled is proven from
this detail, not assumed from creation), and the linux-cp tap
pair exists. (4) Apply WAN addressing and a QoS policy through
the management workflow; applied version advances, the plan
renders the HTB tree on the physical netdev name, and the plan
notes do **not** count the af-packet WAN's scheduling rows as
dropped. (5) Baseline traffic: client to peer ping (v4, and v6
where configured) across the WAN. Pass: all of the above, with
the management path untouched. A refusal at any step is
recorded verbatim — the refusal naming its offender is correct
behaviour for a misconfiguration, and a bring-up that only
succeeds after hand-fixing host state the playbook owns is a
finding, not a pass. Evidence: playbook output (both runs),
ownership/MTU/offload captures, VPP interface detail, applied
plan excerpt.

**P6-22b — ED-18a.2 evidence audit.** At the exact commit under
test, re-run and record the implementation gates: agent unit
tests (enum/parse, dump parsing, pre-flight refusals, HTB
translator golden fixtures and note counts,
retraction/watchdog convergence and named-error fixtures),
Ansible syntax/render/refusal fixtures
(`scripts/test-af-packet-wan-ansible.sh`) and the vfio-bind
script checks. Pass: every gate green at the recorded commit,
with test counts recorded; the register effect is then
"ED-18a.2 passed" and nothing more — this leg is
unit/render evidence and passes no live leg. Medium is recorded
(sandbox/CI is legitimate for this leg; it is the only P6-22
leg for which that is true). Evidence: gate command output or
CI run reference, commit hash.

**P6-22c — ED-18a.3 live shaping.** The mechanism leg: a
single VM plus netns lab suffices (section 12.5), with the
medium recorded; performance numbers from this leg mean
nothing (that is P6-22e). Set the policy TX rate well below the
observed unshaped WAN rate first (measure and record the
unshaped rate), or every cap below measures the lab, not HTB.
All legs are required; class counters (`tc -s class show`
pairs) are the proof in every leg — **tree existence
(`tc qdisc/class show` without traffic) proves nothing and
passes nothing**, because qdisc bypass left enabled would show
the same tree while scheduling nothing.

1. *Class counters move per DSCP.* Run classified flows for at
   least the realtime queue, two data queues and unmarked
   traffic, one at a time; each flow's bytes land in its leaf
   class (1:10-1:14 in fixed queue order) and not in the
   others.
2. *Realtime limit percent.* Saturate the WAN with a data flow
   while a realtime-classified flow offers more than its limit:
   the realtime class counter rate holds at limit% × TX rate
   (record the measured rate and the tolerance judged; with
   offloads on per D4, use small-packet traffic or record why
   GSO distortion does not decide this leg — if distortion
   makes the cap unjudgeable, the leg is blocked with that
   reason, not passed). Realtime latency under the competing
   load is recorded (ping with the realtime DSCP) as supporting
   evidence.
3. *Borrowing.* One data class alone exceeds its guaranteed
   share (rate × weight/Σweight) up toward the TX rate when the
   other classes are idle; two data classes saturating together
   share in proportion to their weights. Both halves required.
4. *Default class.* Unmarked traffic (DSCP 0, no classification)
   lands in the best-effort/default class counters, not in a
   marked queue.
5. *Bypass-off counter proof.* Over a measured interval, the
   HTB root/class byte counters account for the WAN egress
   bytes (compare against the physical netdev TX counters and
   the peer's received bytes; record all three). Traffic
   flowing while class counters stand still is the
   silent-no-op failure: fail, and record the
   `show hardware-interfaces` feature list with it.
6. *Tunnel outer-header marking, per form.* For each tunnel
   form in use on this deployment (VXLAN, GRE, IPsec — name the
   forms), send a classified inner flow through the tunnel and
   prove both halves: tcpdump on the WAN netdev shows the
   expected DSCP on the **outer** header, and the expected HTB
   class counters move. A form not in use is recorded N/A by
   name; a form whose outer header does not carry the mark
   falls to the default class and is a finding — that form's
   leg does not pass until the mark propagates or the counted
   disclosure note for it exists and is observed in the plan.
7. *Probe marking.* The quality monitor's probes egress with
   CS6 (tcpdump on the WAN netdev and/or control-class counter
   movement), recording the policy's control-signaling rewrite
   as run — a policy rewriting it away from CS6 does not
   capture the probes, and that bound is recorded, not hidden.

Pass: legs 1-7 all proven by counter pairs (and wire captures
where stated). Evidence: counter pairs per leg, iperf3 JSON,
DSCP tcpdump excerpts (inner classification and outer tunnel
header), unshaped-rate baseline, policy as run.

**P6-22d — ED-18a.4 retraction and persistence.** Procedure,
management SSH monitored throughout (it must never drop, and
no HTB tree may ever appear on the management netdev — capture
`tc qdisc show dev <mgmt>` at each step): (1) Remove the QoS
policy through the management workflow; the HTB tree is gone
from the physical netdev (`tc qdisc/class show`), traffic still
flows unshaped, and re-applying the policy restores the tree
(apply/remove/re-apply idempotence live). (2) Plane switch
away: Ansible re-run selecting `vpp-dpdk` with
`edge_af_packet_wan_interfaces` kept populated for the switch
run and the former WAN device re-listed in `vpp_pci_devices`;
no orphan HTB qdisc remains on the netdev, the af-packet
interface is gone, vfio binding is restored, and the agent's
full sync converges. Switch back to the hybrid selection and
re-apply; tree and shaping return (spot-check with one
counter pair from P6-22c leg 1). (3) Reboot: af-packet
interfaces are recreated by the startup exec, the agent
resyncs and the HTB tree is re-applied without operator
intervention, addressing and traffic recover. (4) Watchdog:
restart VPP without the af-packet interfaces (or delete one
under the running VPP); the agent enters the named
`af-packet-unverified` error state, attempts no partial
restore, and restores — pre-flight re-verifying bypass-off —
when the interfaces return. Pass: all four legs, management
path untouched throughout. Evidence: qdisc captures before/
after each leg, playbook output for both switches, journal
excerpts for the watchdog entry/exit (no token values),
post-reboot bundle.

**P6-22e — ED-18a.5 performance and the D9 decision.**
Target-class hardware only: a VM or netns number is an
observation and **does not pass this leg**, however good it
looks. On the same box and the same NICs, measure WAN
throughput, packets per second and CPU for three selections —
`vpp-dpdk`, `vpp-af-xdp`, and `vpp-dpdk-afpacket-wan` (shaped
with the QoS policy applied, and unshaped; the
`edge_af_packet_wan_offloads: "off"` variant additionally if
the D4 default is to be revisited). CPU is recorded for the
VPP workers and for kernel softirq/HTB separately, since the
hybrid's cost sits in both. Packet sizes at least 64, 512 and
1500 bytes (plus the configured MTU if jumbo), stream counts
and tunnel form (if any) stated per measurement. Results are
recorded in the format of
[edge/phase5/phase5-dataplane-performance.md](edge/phase5/phase5-dataplane-performance.md):
one row per measurement with the measured value and its
conditions/source beside it — box and CPU, NIC and driver,
kernel and pinned VPP versions, core placement and IRQ
affinity, queue counts, MTU, offload state, circuit/link rate
the WAN was measured against. A number without its conditions
is not a measurement (section 9). The D9 acceptance criterion
is deliberately unset until this evidence exists; record it
here at measurement time:

| Field | Value |
|---|---|
| D9 acceptance criterion (maintainer, set with the a.5 evidence) | |
| Measured hybrid ceiling vs criterion | |
| Verdict: supported / experimental (maintainer decision, date) | |

Pass: the comparable measurement set is complete and recorded
with conditions, **and** the D9 criterion and verdict are
recorded above and in the register. Measurements recorded with
the D9 fields still blank leave ED-18a.5 open, named as
awaiting the D9 decision — the numbers alone do not pass the
leg, and no "supported" claim may be transcribed into
[compatibility.md](compatibility.md) before the verdict exists.
Evidence: measurement table as above, iperf3/pps tool output,
CPU captures, bundle per selection.

### P6-21 — Edge teardown live run (last)

- **Items:** OP-04.
- **Sub-entries (patch 83):** **P6-21a** teardown after a
  DPDK-bound install as written (OP-04a); **P6-21b** teardown
  after a non-DPDK install — kernel / VPP+AF-XDP / cradle
  (OP-04b). Recording only the DPDK form leaves OP-04 open.
- **Precondition:** all other edge tests complete or explicitly
  abandoned; evidence copied off the VMs; snapshot point (e).
- **Procedure:** `ansible-playbook -i inventory teardown.yml`
  on `edge1` with the same `vpp_pci_devices` list. Verify:
  services stopped and units removed, DPDK NICs unbound back
  to kernel drivers (`lspci -k`), agent layout/state handled
  as the playbook documents, management SSH unaffected
  throughout, host back to plain netplan networking
  (`fwkill` equivalence). Then re-run `setup.yml` once to
  prove the cycle is repeatable, or record why not.
- **Pass:** teardown completes, NICs return to the kernel,
  management access never lost, state matches documentation.
- **Evidence:** playbook output, `lspci -k` before/after,
  service/unit listings, journal excerpts.

## 9. Results-recording template

One row per **sub-entry** per run (patch 83) — every required
variant gets its own row, including N/A sub-entries (outcome
pre-filled N/A with the reason, so the variant is visibly
disposed of, not absent). Copy this table into the run record
(a dated file kept with the evidence bundles); do not edit
results into this runbook. A run that executed only some
sub-entries leaves the others blank/blocked; blank never
means passed.

Run header (once per run):

| Field | Value |
|---|---|
| Date / operator | |
| reflexion commit (agent/backend built from) | |
| reflexion version / protocol / golden-master revision | `0.1.0` / `6.5.1` / `6.5.1-reflexion.1` (update if changed) |
| Pins observed | VPP / FRR / zebra-rs / cradle-rs versions as installed |
| Topology / medium | multi-VM, or single-VM netns variant (section 12) |
| VM shapes | vCPU/RAM per machine, VirtualBox version |
| Snapshot names taken | |

Per sub-entry:

| Sub-entry | Date | Plane (control × data) / form | Outcome (pass / fail / blocked / N/A) | Key measurements | Evidence bundle(s) | Register effect |
|---|---|---|---|---|---|---|
| P6-01a | | FRR × VPP+DPDK | | | | |
| P6-01b | | FRR × kernel | | | | |
| P6-01c | | FRR × VPP+AF-XDP | | | | |
| P6-01d | | zebra-rs × cradle | | | | |
| P6-02a | | VPP+DPDK, VM NIC | | | | |
| P6-02b | | VPP+DPDK, physical NIC | | | | |
| P6-03a | | FRR × VPP+DPDK | | | | |
| P6-03b | | FRR × VPP+AF-XDP | | | | |
| P6-03c | | FRR × kernel | | | | |
| P6-03d | | zebra-rs × cradle | | | | |
| P6-04a | | FRR × VPP+DPDK | | | | |
| P6-04b | | FRR × VPP+AF-XDP | | | | |
| P6-04c | | FRR × kernel | | | | |
| P6-04d | | zebra-rs × cradle | | | | |
| P6-05a | | FRR × VPP+DPDK | | | | |
| P6-05b | | FRR × VPP+AF-XDP | | | | |
| P6-05c | | FRR × kernel VXLAN | | | | |
| P6-05d | | FRR × kernel GRE+xfrm | | | | |
| P6-05e | | zebra-rs × cradle | | | | |
| P6-05f | | managed both ends | | | | |
| P6-06a | | FRR × VPP+DPDK | | | | |
| P6-06b | | FRR × VPP+AF-XDP | | | | |
| P6-06c | | FRR × kernel | | | | |
| P6-06d | | zebra-rs × cradle | | | | |
| P6-07a | | FRR × VPP+DPDK | | | | |
| P6-07b | | FRR × VPP+AF-XDP | | | | |
| P6-07c | | FRR × kernel | | | | |
| P6-07d | | zebra-rs × cradle | | | | |
| P6-08a | | FRR × VPP+DPDK | | | | |
| P6-08b | | FRR × VPP+AF-XDP | | | | |
| P6-08c | | FRR × kernel | | | | |
| P6-08d | | zebra-rs × cradle multilink (ED-02b.4) | | | | |
| P6-08e | | managed both ends | | | | |
| P6-09a | | FRR × VPP+DPDK | | | | |
| P6-09b | | FRR × VPP+AF-XDP | | | | |
| P6-09c | | FRR × kernel | | | | |
| P6-09d | | zebra-rs × cradle failover/quality (ED-02b.4) | | | | |
| P6-10a | | VPP+DPDK | | | | |
| P6-10b | | VPP+AF-XDP — N/A (ML-04) | | | | |
| P6-11a | | FRR × kernel | | | | |
| P6-11b | | FRR × VPP+AF-XDP | | | | |
| P6-11c | | FRR × VPP+DPDK | | | | |
| P6-11d | | FRR name prefix | | | | |
| P6-11e | | FRR × cradle — N/A | | | | |
| P6-12a | | FRR × kernel tunnels | | | | |
| P6-12b | | FRR × kernel NAT/FW | | | | |
| P6-12c | | FRR × kernel tc HTB | | | | |
| P6-12d | | FRR × kernel steering | | | | |
| P6-12e | | FRR × kernel IPv6/LAN-NAT | | | | |
| P6-12f | | FRR × kernel quality | | | | |
| P6-12g | | zebra-rs × cradle | | | | |
| P6-13a | | strongSwan PSK × kernel | | | | |
| P6-13b | | strongSwan cert × kernel | | | | |
| P6-13c | | strongSwan × cradle | | | | |
| P6-13d | | VPP ikev2 × DPDK | | | | |
| P6-13e | | VPP ikev2 × AF-XDP | | | | |
| P6-14a | | zebra-rs apt | | | | |
| P6-14b | | cradle-rs apt | | | | |
| P6-15a | | zebra-rs × kernel | | | | |
| P6-15b | | zebra-rs × VPP+AF-XDP | | | | |
| P6-15c | | zebra-rs × VPP+DPDK | | | | |
| P6-15d | | zebra-rs × cradle | | | | |
| P6-15e | | AG-09 BGP surface | | | | |
| P6-16a | | VPP+AF-XDP traces | | | | |
| P6-16b | | VPP+DPDK traces | | | | |
| P6-17 | | Docker addon | | | | |
| P6-18a | | ntopng agent half | | | | |
| P6-18b | | ntopng mgmt half | | | | |
| P6-19a | | upgrade happy path | | | | |
| P6-19b | | checksum refusal | | | | |
| P6-19c | | forced rollback | | | | |
| P6-19d | | downgrade refusal | | | | |
| P6-20a | | management Ansible | | | | |
| P6-20b | | aikonlee setup-26.04 | | | | |
| P6-20c | | aikonlee teardown | | | | |
| P6-22a | | FRR × VPP+DPDK/af-packet WAN bring-up | | | | |
| P6-22b | | ED-18a.2 evidence audit (commit: ) | | | | |
| P6-22c | | ED-18a.3 live shaping (medium: ) | | | | |
| P6-22d | | ED-18a.4 retraction/persistence | | | | |
| P6-22e | | ED-18a.5 performance + D9 (hardware: ) | | | | |
| P6-21a | | teardown, DPDK install | | | | |
| P6-21b | | teardown, non-DPDK install | | | | |

"Register effect" is written at recording time, in the
register's own terms and at sub-entry granularity: e.g.
"ED-02c.1 passed; ED-02 remains open on c.2 and the .3
sub-entries", "ML-01a passed (netns, veth); ML-01 remains open
on ML-01b/ML-01c", "AG-09 unchanged — surface captured,
implementation still required". Writing a parent item as
closed is allowed only when the row completes its last
required sub-entry, and the effect column then lists the
sub-entries that closed it. A fail records the finding and
the follow-up item it creates; a blocked records the blocker.
Measurements carry their conditions (packet size, streams,
vCPUs, medium) or they are not measurements.

## 10. Feeding results back

After a run (or a partial run — record partial runs too):

1. Update [open-items.md](open-items.md) / `.ja.md`: mark each
   **sub-entry** passed/failed/blocked per the results table,
   citing the run date, medium and evidence location. A parent
   item moves to the resolved appendix only when every
   required sub-entry has passed (or been recorded N/A by
   decision with its claim narrowed); until then the parent
   stays in place with its remaining sub-entries named.
   Headline counts change only when a parent actually closes.
2. Update [compatibility.md](compatibility.md) / `.ja.md`:
   the verification-boundary section and the plane/feature
   tables move claims from "not verified" to the measured
   statement with its date and conditions — never beyond what
   the evidence shows.
3. Add a CHANGELOG `[Unreleased]` entry if a user-visible
   claim changed (the changelog's own discipline).
4. File defects found as new register entries or issues with
   the evidence bundle attached; a Phase 6 failure is a
   finding, not an embarrassment to omit.

## 11. Coverage map

| Register sub-entry | Test sub-entry | Passes when |
|---|---|---|
| ED-02a.1 kernel traffic set | P6-03c, P6-04c, P6-05c, P6-05d, P6-06c, P6-07c, P6-12a–f, P6-13a, P6-13b | Forwarding/NAT/firewall/IPv6/both tunnel forms/LAN-NAT/QoS/strongSwan PSK+cert all pass on kernel |
| ED-02a.2 VPP+AF-XDP traffic set | P6-03b, P6-04b, P6-05b, P6-06b, P6-07b, P6-13e | Same topical set in VPP form on AF-XDP attachment |
| ED-02a.3 VPP+DPDK traffic set | P6-03a, P6-04a, P6-05a, P6-06a, P6-07a, P6-13d | Same topical set in VPP form on DPDK attachment |
| ED-02a.4 cradle traffic set | P6-03d, P6-04d, P6-05e, P6-06d, P6-07d, P6-12g, P6-13c | Native bridge + disclosed hybrid forms pass live |
| ED-02a.5 managed both ends | P6-05f, P6-08e | Two registered edges, mirrored apply, direction independence |
| ED-02b.1 kernel multilink | P6-08c, P6-09c | Steering, failover, quality re-selection, IPv6, ECMP form recorded |
| ED-02b.2 / ML-01a AF-XDP multilink | P6-08b, P6-09b | Full topical set on AF-XDP attachment |
| ED-02b.3 / ML-01b DPDK multilink | P6-08a, P6-09a | Full topical set on DPDK attachment |
| ED-02b.4 cradle multilink | P6-08d, P6-09d | Required since ED-08a/b are implemented (patch 98): quality/failover/IPv6/ECMP/tunnel-egress topical set on cradle |
| ML-01c both-ends direction | P6-08e | As ED-02a.5 |
| ED-02c.1 DPDK binding, VM NIC | P6-02a | Binding survives reboot |
| ED-02c.2 / OP-08b DPDK binding, physical NIC | P6-02b | PMD/IOMMU/hugepages on baremetal |
| ED-02d.1 / ED-14a FRR kernel FIB | P6-11a | Apply + readback + adjacency/session + BGP verb live |
| ED-02d.2 / ED-14b FRR + AF-XDP | P6-11b | linux-cp routes visible in VPP (AF-XDP) |
| ED-02d.3 / ED-14c FRR + DPDK | P6-11c | linux-cp routes visible in VPP (DPDK) |
| ED-02e `FRR_NAME_PREFIX` | P6-11d | Names confirmed on live daemons |
| ED-02f.1–f.4 / ED-04a–d zebra-rs readback | P6-15a–d | OSPF/BGP/policy/notes read back live on **each** of kernel, AF-XDP, DPDK, cradle |
| ED-02g.1 / ED-05a zebra-rs apt | P6-14a | apt installs pinned zebra-rs unaided |
| ED-02g.2 / ED-05b cradle-rs apt | P6-14b | apt installs pinned cradle-rs unaided |
| ED-02h.1–h.4 Edge Ansible convergence | P6-01a–d | Current tree converges + idempotent on **each** plane selection |
| ED-02i.1 Docker addon | P6-17 | Lifecycle through job path |
| ED-02i.2 ntopng agent half | P6-18a | cli-injected lifecycle + tap + observed traffic |
| ED-02i.3 ntopng management half | P6-18b | Backend-triggered install — **blocked** today |
| ML-04a mutex measurement (DPDK) | P6-10a | Measurement table recorded; closes or stays per its condition |
| ML-04b mutex (AF-XDP) | P6-10b | **N/A** — reason in register ML-04 |
| AG-09a.1 traces AF-XDP | P6-16a + implementation | **Not by this run alone** — sequence, then verb + re-test |
| AG-09a.2 traces DPDK | P6-16b + implementation | **Not by this run alone** — as a.1, DPDK attachment |
| AG-09b zebra-rs BGP verb | P6-15e + implementation | **Not by this run alone** — surface, then verb + re-test |
| OP-03a aikonlee setup-26.04 | P6-20b | Full live run |
| OP-03b aikonlee teardown | P6-20c | Live teardown removes what setup created |
| OP-04a Edge teardown (DPDK install) | P6-21a | Teardown live, NICs unbound |
| OP-04b Edge teardown (non-DPDK install) | P6-21b | Teardown live, host restored |
| OP-09a.1–a.4 live upgrade drill | P6-19a–d | All four behaviours live (host-OS half OP-09b stays open) |
| ED-18a.2 implementation evidence | P6-22b | Steps 1-4 gates green at the recorded commit; passes no live leg |
| ED-18a.3 live shaping | P6-22c (after P6-22a) | HTB class counters prove per-DSCP scheduling, realtime limit%, borrowing, default class, bypass-off, per-tunnel-form outer-header marking |
| ED-18a.4 retraction/persistence | P6-22d | Policy removal, plane switch away/back, reboot, watchdog named-error state; management untouched |
| ED-18a.5 performance + D9 | P6-22e | Comparable measurement on target-class hardware with conditions recorded, and the maintainer D9 criterion/verdict recorded; VM numbers do not pass |
| Management Ansible live run (BE-05 appendix remainder) | P6-20a | Setup live + assert proven + registration + idempotence |

Parent items (ED-02, ML-01, ED-04, ED-05, ED-14, AG-09,
OP-03, OP-04, OP-09) close only when every row above that
belongs to them has passed; the table is the checklist, and
a partially passed parent is recorded by its remaining
sub-entries, not as "narrowed" without naming them.

Not covered by Phase 6, by design: BE-01a/b (need real
Turnstile keys), ED-08a/b (cradle multilink steering — no
surface exists), ED-09a–c (SRv6 conversion range — needs a
requirement), the ED-18b disposition (a maintainer decision
under D8, taken when ED-18a validates; ED-18a.2-a.5 are
P6-22 above), FE-01a/b,
AG-11a/b, ML-06a/b, OP-01, OP-05a–c, OP-07a–e, OP-08a/c
(decisions, triggers, or hardware this lab does not have;
OP-08b appears above as ED-02c.2). The cradle plane is no
longer an optional smoke inside P6-12's slot: P6-12g and the
cradle sub-entries above are required evidence for
ED-02a.4, recorded in their own template rows.

## 12. Single-VM variant (network namespaces)

The multi-VM topology of section 1 assumes `client1`, `edge2`
and `client2` exist as VirtualBox machines. When only the
existing edge VM is available, everything except the DPDK path
can still be exercised inside that one VM: the other machines
become network namespaces joined to the host namespace by veth
pairs, and link impairment becomes `tc netem` on the peer side
instead of a separate bridge VM. This section is that variant.
It extends the procedures above; it does not fork them. The
addressing plan (section 1.3), the evidence discipline
(section 3), the results template (section 9) and the pass
criteria stand unless the mapping table in section 12.5 says
the medium changes what a number means.

Record variant runs as such in the results template (topology
row: "single-VM netns variant, section 12"). Under the closure
rule (section 3) a variant run can pass kernel (.1) and
VPP+AF-XDP (.2) sub-entries, and the ED-18a.3/a.4 mechanism
legs (P6-22c/d, conditional per section 12.5) — with the
medium recorded — but
it can never pass a VPP+DPDK (.3) sub-entry, ED-02a.5/ML-01c
(managed both ends), ED-02c.2 (physical NIC) or ML-04a
(performance). Those stay open, named, after a fully
successful variant run; the parent items do not close.

### 12.1 What the variant can and cannot prove

- **Functional behaviour: yes.** Forwarding, NAT, firewall,
  QoS marking/policing, tunnel encapsulation, multilink
  selection/failover/quality re-selection, routing-daemon
  adjacency and readback, IKEv2 negotiation, addon lifecycle
  and the upgrade drill all run over veth pairs exactly as
  over virtual NICs; the code paths under test do not know
  the difference.
- **Performance numbers: no.** veth throughput, namespace
  scheduling and a shared 4-vCPU budget bound every rate long
  before a NIC or the multilink plugin's mutex does. Failover
  *interruption timing* is meaningful (it measures detection
  and re-selection, not bandwidth); throughput, pps and
  mutex-contention numbers are not, and must not be recorded
  as if they were (P6-10 stays a hardware/second-VM item).
- **DPDK: no.** A DPDK-bound NIC has no kernel netdev to
  bridge or veth into a namespace. P6-02 (PMD binding itself)
  still runs as-is on the VM's virtio NICs; every traffic leg
  that wants the DPDK data plane needs the multi-VM topology
  or real hardware. The VPP-plane legs below therefore run on
  the `vpp-af-xdp` plane over the veth host ends, subject to
  the preflight in section 12.3 — if AF_XDP on veth does not
  come up on the pinned build, those legs are **blocked** in
  this variant, recorded as such, not silently converted to
  kernel-plane passes.

### 12.2 Topology

The host namespace is `edge1`, unchanged: backend, registered
agent, management NAT NIC (kernel-owned, never in any lab
list — the script below cannot touch it by construction).
Three namespaces play the other machines:

| Namespace | Plays | Interfaces |
|---|---|---|
| `p6-client1` | `client1` | `eth0` ↔ host `p6-lan1` |
| `p6-edge2` | `edge2` (plain Linux, see below) | `wan-a` ↔ host `p6-wan-a`, `wan-b` ↔ host `p6-wan-b`, `lan2` ↔ `p6-client2:eth0` |
| `p6-client2` | `client2` | `eth0` ↔ `p6-edge2:lan2` |

Addressing is section 1.3 verbatim: `client1`
`192.168.50.10/24` + `fd00:50::10/64` via edge `.1`/`::1`;
peer `wan-a` `10.10.1.2/30` + `fd00:a::2/64`, `wan-b`
`10.10.2.2/30` + `fd00:b::2/64`, `lan2` `192.168.60.1/24` +
`fd00:60::1/64`; `client2` `192.168.60.10/24` +
`fd00:60::10/64`. The peer namespace forwards between its LAN
and both WANs, with return routes to `lan1` on both WANs
(`wan-b` at a higher metric — path selection under test is
edge1's egress policy, the peer side is plain routing).

**The peer is not a second registered device.** A veth
interface has no PCI/USB sysfs path, so it derives no `devId`
and the agent skips it at registration (the same rule the
original agent applies to virtual interfaces); there is no
interface-override configuration to invent one. `p6-edge2`
therefore terminates tunnels, routing adjacencies and IKEv2
as plain Linux (kernel VXLAN/GRE, FRR or zebra-rs, strongSwan
in the namespace), configured by hand as the far end. What
this variant cannot prove is the *managed-both-ends* shape:
two reflexion devices applying mirrored configuration from
one backend. Tests whose pass criteria mention both edges'
policies are adapted in section 12.5; the both-ends
sub-entries (ED-02a.5, ML-01c, P6-05f, P6-08e) stay open
after a variant run and are named as remaining.

Traffic tools (section 1.4) run inside the namespaces:
`iperf3 -s` in `p6-client2`, `iperf3 -c` and the timestamped
failover `ping` in `p6-client1`, `tcpdump` on the namespace
interfaces and on the host veth ends. All namespaces share
the host clock, so the failover timing discipline of
section 1.4 is easier here, not weaker.

### 12.3 Bring-up, plane choice, teardown

```sh
sudo sh scripts/phase6-netns.sh setup     # idempotent
sh scripts/phase6-netns.sh status
sudo sh scripts/phase6-netns.sh teardown  # deletes exactly what setup recorded
```

The helper ([../scripts/phase6-netns.sh](../scripts/phase6-netns.sh))
creates the namespaces and veth pairs, sets peer-side
addressing/routes/forwarding, and leaves the host veth ends
(`p6-lan1`, `p6-wan-a`, `p6-wan-b`) up but **unaddressed**:
addressing edge interfaces is the management workflow's job,
as in section 1.3. It records every object it creates in
`/run/phase6-netns.state`; teardown deletes exactly the
recorded objects and restores the prior state. It refuses to
adopt pre-existing `p6-` objects it did not record, and it
never operates on any interface outside its fixed `p6-`
names — set `P6_MGMT_IF=<management-if>` if you want the
refusal checked explicitly.

**Lab veth offloads are off (finding F22).** `setup` disables
tx checksum / TSO / GSO / GRO (`ethtool -K <if> tx off tso
off gso off gro off`) on every lab veth end, host and
namespace sides, re-asserted on every run, and fails loudly
if it cannot. This is load-bearing, not cosmetic: a veth
peer advertises checksum offload, so a namespace kernel
emits TCP/UDP frames with a partial checksum
(`CHECKSUM_PARTIAL` — the field holds only the
pseudo-header sum) expecting the receiving side to complete
it. The kernel plane understands that metadata, so P6-03c
passed; the AF-XDP program takes the frame before the host
stack sees it, VPP NAT44 incrementally updates the partial
field as if it were a full checksum, and the far client
drops the SYN (`cksum incorrect`, no SYN-ACK; ICMP, which
has no pseudo-header, still passes — tranche 4). That is a
lab artifact, not a product defect: on a real NIC the
sender completes the checksum on the wire before AF-XDP
receives the frame. Verify before AF-XDP traffic legs:
`ethtool -k p6-lan1` (and the namespace ends) show
tx-checksumming / TSO / GSO / GRO off, and capture the SYN
at the far client with `tcpdump -vv` — the checksum must
verify. Impairment and carrier control:

```sh
sudo sh scripts/phase6-netns.sh netem wan-a delay400   # 400ms + 5% loss, peer egress
sudo sh scripts/phase6-netns.sh netem wan-a clear
sudo sh scripts/phase6-netns.sh carrier wan-a down     # cable-pull simulation
sudo sh scripts/phase6-netns.sh carrier wan-a up
sudo sh scripts/phase6-netns.sh exec client1 ping -D -i 0.2 192.168.60.10
```

Netem profiles: `mild` (50ms±10ms, 0.5% loss), `delay400`
(400ms, 5% loss — above the default quality ceilings, the
P6-09 leg), `jitter` (100ms±50ms), `loss` (10%). Impairment
applies on the peer namespace's egress toward edge1 by
default, which is what the quality monitor measures and
leaves edge1's own tc tree (P6-12's HTB leg) untouched;
`--both` also impairs edge1's egress and replaces any qdisc
on the host veth end, so never combine `--both` with the
HTB leg.

**Plane choice and ordering.** Run P6-02 first, while the
virtio NICs are still DPDK-bound as installed. Then, before
the traffic legs, move the VM to the plane under test with
the Edge Ansible as in section 6 (`edge_dataplane: kernel`
for the kernel block; `edge_dataplane: vpp-af-xdp` with
`edge_af_xdp_interfaces: [p6-lan1, p6-wan-a, p6-wan-b]` for
the VPP-plane legs), unbinding the DPDK NICs via teardown
with the same `vpp_pci_devices` list if the playbook run
does not. Snapshot before each plane switch (section 2);
the namespace lab itself is recreated by `setup` after any
reboot and needs no snapshot.

**Recreated lab veths need a VPP restart (finding F23).** AF_XDP sockets bind to the veth instances
that existed when VPP started. If the lab is torn down and
recreated (new veth instances, same names) while VPP keeps
running, VPP stays bound to the deleted instances: applies
keep returning success, the host netdevs are up, but no
frame moves and `bpftool net list` shows no XDP program on
the current veths (tranche 4). An Ansible re-run with
`changed=0` does not restart VPP and does not heal this.
So: after any lab teardown/recreate, restart VPP before
the traffic legs, and confirm `bpftool net list` shows a
driver XDP program on `p6-lan1` / `p6-wan-a` / `p6-wan-b`
before applying. Since patch 160 (finding F23,
maintainer decision 2026-12-21: detection only) the
agent also detects this itself: every AF_XDP-plane
apply checks each listed netdev for an XDP program
(`ip -details link show dev <name>`) before
programming anything and fails by name, applying
nothing, when one is missing. It does not heal --
restart VPP as above. The tranche-19 confirmation
leg PASSed (2026-12-21): recreating `p6-wan-a` under
a running VPP made the apply fail by name with
nothing applied (healthy shape `prog/xdp
xdp_dispatcher`, tag captured), and after the VPP
restart the program reattached and traffic recovered
-- the first apply after that restart failed on the
stale API socket (finding F51, fixed in code in
patch 165). Tranche 20 (2026-12-22) re-ran the restart
leg as PARTIAL: F51's broken pipe did not recur (the
first apply reconnected and reached CLI execution),
the patch-159 dump-reconcile re-injected the multilink
policy in full and the watchdog restore converged in
about 52 s, but the first apply still returned 502 on
the F53 interface-creation race (`lcp create` unknown
input -- the API socket answers before the startup
config creates the AF-XDP interfaces), and traffic
stayed blackholed by F52. F52/F53 are fixed in code in
patches 167/168; tranche 21 re-verifies the first apply
after a VPP restart under a running agent succeeding
with traffic restored. Tranche 21 result (2026-12-22):
PARTIAL as new finding F55 -- F51/F53 mechanisms gone
(reconnect, interface-readiness preflight, dump-reconcile
re-inject all worked) and watchdog restore converged in
about 38 s with traffic restored, but the first apply
(and a diagnostic retry, 2/2) answered HTTP 502 at the
backend's fixed 10 s device-job timeout, so
configVersion never advanced and the converged apply
was recorded as failed. F55 is fixed in code in patch
171 (original jobTimeout 180 s / directMessageTimeout
15 s, classified per call site); tranche 22 re-verifies
the first apply succeeding with its version advancing.
Tranche 22 result (2026-12-23): PARTIAL as new finding
F56 -- F51/F53/F55 mechanisms confirmed gone (the first
apply ran 36.0 s to a named answer, no 10 s timeout;
preflight waited, interfaces appeared, dump-reconcile
re-inject worked), but it answered HTTP 502 on the F44
linux-cp readback (static routes absent from the VPP
FIB after the FRR apply) with configVersion unchanged;
the watchdog restore, starting only after that apply
released the transport, and the second apply both
converged at once with traffic restored (iperf
294 Mbit/s, bidirectional ping 5/5). F56 is fixed in
code in patch 175 (in-apply FRR re-assert of missing
routes during the readback); tranche 23 re-verifies
the first apply succeeding with its version advancing.
Tranche 23 result (2026-12-23): PARTIAL, F56
continued -- both patch-175 in-apply re-asserts
fired (journal attempts 1/2 and 2/2) and the static
routes still never landed in the VPP FIB (HTTP 502
after 35.8 s, configVersion unchanged); a later
apply answered 200 and traffic recovered (iperf
about 286 Mbit/s). The root cause is now proven:
the head-of-apply `lcp lcp-sync on` re-assert ran
before any linux-cp pair existed and pair creation
alone does not sync the VPP interfaces' addresses
onto the taps, so the taps had no connected route
and the interface-bound statics stayed inactive.
Fixed in code in patch 177 (second `lcp-sync`
re-assert after pair creation); tranche 24
re-verifies the first apply succeeding with its
version advancing and no watchdog restore needed.
Tranche 24 result (2026-12-24): PASS -- first
apply after VPP restart answered HTTP 200 in
5.1 s, configVersion 773 to 774, the patch-175
re-assert insurance did not fire, static routes in
the VPP FIB as `lcp-rt-dynamic`; the gateway6-less
shape, because the gateway6 shape could not apply
(F60). F56 is confirmed fixed live; no parent
closes, count stays 21 parents.
Self-recovery remains not
implemented by decision. A
run that skipped the ordering rule still proves
nothing about the data plane.

**Interface-name resolution preflight.** Management
configuration references the registered PCI `dev_id`s; the
agent resolves them to interface names through its persisted
name book (`name-book.json` in the agent state directory,
`/var/lib/reflexion-agent`) over placeholder names. Before
the first apply in this variant, confirm from the applied
plan / agent journal that the names resolve to the lab
interfaces (`p6-lan1` etc. on the kernel plane; the VPP
interface names `vppctl show interface` reports for the
AF_XDP attachments on the VPP plane). If placeholder names
(`pci-0000-…`) appear instead, seed the records as a lab
step — stop the agent, back up any existing `name-book.json`,
write `{"records": {"<lan-dev-id>": "p6-lan1", "<wan-a-dev-id>": "p6-wan-a", "<wan-b-dev-id>": "p6-wan-b"}, "indexes": {}}`
with the device's real `dev_id`s from the frontend, restart —
and record that seeding was required: the name book's
population path is itself unverified until a run like this
exercises it, and "seeding was necessary" is a finding, not
a step to hide. If resolution already works unaided, record
that instead and do not seed. Since patch 93 (finding
F11) the documented seeding path is
`REFLEXION_INTERFACE_MAP=<lan-dev-id>=p6-lan1,<wan-a-dev-id>=p6-wan-a,<wan-b-dev-id>=p6-wan-b`
in the agent unit environment, seeded as manual records
at startup; inventory auto-seeding never overwrites an
existing record, so the real NICs being kernel-visible no
longer clobbers the lab mapping. **Caution (tranche 20 lab
mistake):** the map values are plane-specific -- on the
kernel plane they are the host netdev names
(`p6-lan1`/`p6-wan-a`/`p6-wan-b`), on the AF-XDP plane the
VPP interface names (`p6-lan1/0`, `p6-wan-a/1`,
`p6-wan-b/2`). Writing the host names into the AF-XDP
drop-in made every apply fail 502 (`lcp create p6-wan-a
... unknown input`); that is a lab configuration error,
not a product finding -- check the name form against
`vppctl show interface` before the first apply of each
plane block.

### 12.4 CPU guidance (4 vCPU)

- **One VPP instance at a time.** The variant never runs a
  second VPP (the peer is plain Linux), which is what makes
  it viable on 4 vCPU at all. Keep the playbook's CPU shape
  (`vpp_main_core: 0`, `vpp_workers` empty = main core only)
  for functional legs; adding a worker (`vpp_workers: "1"`)
  is for the P6-10 observation only and starves the
  namespaces that generate the traffic, which is one more
  reason its numbers do not close ML-04 here.
- Kernel-plane legs are light: the forwarding, namespaces
  and traffic generators share the 4 vCPUs without polling
  threads. Expect iperf3 to saturate CPU before any
  configured cap above a few hundred Mbit/s; set QoS caps
  (P6-07/P6-12) well below the observed unshaped rate or the
  cap test measures the VM, not the policer.
- Backend, agent and frontend share the VM throughout, as
  they already do; do not run the BE-05 load harness or
  package builds during timed legs.

### 12.5 Per-test mapping (P6-01–P6-22)

Categories: **as-is** (procedure unchanged), **adapted**
(same test, medium changed as stated), **hardware** (still
needs real hardware or a second VM to close; a variant run
may still record an observation).

| Test | Category | Adaptation / criteria meaning in this variant |
|---|---|---|
| P6-01 bring-up | adapted | `phase6-netns.sh setup` replaces building client/edge2 VMs; one registered device, peer is plain Linux (12.2). Baseline pings from `p6-client1`. Idempotence leg: re-run `setup`, no duplicates. Plane-selection convergence sub-entries P6-01b/c/d can pass here as the VM is switched; P6-01a (FRR+DPDK selection) is the installed state recorded before switching. |
| P6-02 DPDK PMD | as-is | P6-02a runs on the VM's virtio NICs before plane switch; no peer needed. Binding/reboot criteria unchanged. P6-02b (physical NIC) remains hardware. |
| P6-03 forwarding/NAT/firewall | adapted | **Both** forms are required sub-entries: kernel over veth (P6-03c) **and** VPP-af-xdp over veth (P6-03b) — the previous "(or VPP-af-xdp)" let one plane's pass stand for both. Peer namespace is the far side, tcpdump there proves NAT source rewriting. iperf3 rates are functional only. DPDK form (P6-03a): hardware. Cradle form (P6-03d): adapted likewise (zebra-rs + cradle over veth). |
| P6-04 IPv6 forwarding | adapted | As P6-03 over `fd00:50::/64` → `fd00:60::/64`. |
| P6-05 tunnels | adapted | Tunnel terminates on plain Linux in `p6-edge2` (kernel VXLAN/GRE or IPsec); wire-format tcpdump on host veth end is available here, unlike DPDK. P6-05b/c/d/e can pass here; P6-05a (DPDK) is hardware and P6-05f (managed both ends, ED-02a.5) cannot pass in this variant. |
| P6-06 LAN-NAT 1:1 | adapted, conditional | P6-06b needs the VPP plane: `vpp-af-xdp` over veth. If AF_XDP on veth fails on the pinned build, blocked in this variant. P6-06c (kernel nft) and P6-06d (cradle) are native to the variant; P6-06a (DPDK) is hardware. |
| P6-07 VPP QoS subset | adapted, conditional | P6-07b as P6-06b; P6-07c/d (tc HTB) native; P6-07a (DPDK) hardware. Policer cap set below observed unshaped veth rate (12.4) or the leg measures the VM. |
| P6-08 multilink forwarding | adapted, conditional | VPP-af-xdp over `p6-wan-a`/`p6-wan-b` (P6-08b); counters and egress-follows-policy criteria unchanged; load-balancing split is functional evidence only. Kernel form P6-08c likewise adapted. Reverse-direction independence (P6-08e / ML-01c) cannot pass here — peer is plain routing — and P6-08a (DPDK) is hardware. |
| P6-09 failover/quality | adapted | Carrier-down = `carrier wan-a down`; quality re-selection via `netem wan-a delay400` — **no longer blocked** on an impairment VM. P6-09b (AF-XDP) and P6-09c (kernel) can pass here; P6-09a (DPDK) is hardware. Interruption timing is meaningful; IPv6 and per-policy override legs as written, within each sub-entry. |
| P6-10 throughput/mutex | hardware | Observation may be recorded, but veth/CPU bounds arrive first; ML-04 does not close on variant numbers. |
| P6-11 FRR live | adapted | FRR on edge1, peer FRR in `p6-edge2` for OSPF/BGP adjacency; readback and name-prefix legs unchanged. P6-11a (kernel FIB) and P6-11d can pass here; the linux-cp-into-VPP leg passes P6-11b only on the af-xdp plane (conditional as P6-06) — P6-11c (DPDK attachment) remains hardware. The kernel-FIB leg passing alone closes neither ED-02d nor ED-14. |
| P6-12 kernel plane | adapted | Native to the variant: P6-12a–f (tunnels/NAT/nft/tc HTB/`ip rule` steering/IPv6/LAN-NAT/quality) over veth; re-steering timed with `carrier`. P6-12g (cradle repeat) likewise adapted over veth. Procedures otherwise as written. |
| P6-13 strongSwan IKEv2 | adapted | Peer strongSwan in `p6-edge2`; ESP tcpdump on host veth end. P6-13a/b/c can pass here; VPP ikev2 leg P6-13e conditional as P6-06b; P6-13d (DPDK) is hardware. |
| P6-14 zebra-rs apt | as-is | P6-14a and P6-14b on the VM itself, snapshot first; no peer involved. |
| P6-15 zebra-rs readback | adapted | zebra-rs on edge1, peer daemon in `p6-edge2`; readback/notes/BGP-surface legs unchanged. P6-15a (kernel), P6-15b (AF-XDP, conditional as P6-06b), P6-15d (cradle) and P6-15e can pass here; P6-15c (DPDK) is hardware. AG-09 still surface-only. |
| P6-16 VPP traces | adapted, conditional | P6-16a trace sequence on the af-xdp VPP with veth traffic; P6-16b (DPDK) is hardware. Still surface capture only, AG-09 does not close. |
| P6-17 Docker addon | as-is | Docker on the VM; functional smoke reaches `p6-client1`'s LAN address. |
| P6-18 ntopng addon | adapted | P6-18a host-resident form as written; tap observes the `p6-lan1` segment. P6-18b backend-half blocker unchanged. |
| P6-19 upgrade drill | as-is | On the VM; ping interruption measured from `p6-client1`. |
| P6-20 Ansible live runs | adapted, conditional | No fresh VM: run in a systemd container if available, else sequentially on this VM between snapshots. A container without systemd cannot prove unit behaviour — record which form ran; if only the sequential/container form was possible, P6-20a/b/c are recorded as partial evidence and their sub-entries stay open on the fresh-host aspect. |
| P6-22 hybrid plane (ED-18a) | adapted, conditional | P6-22b (evidence audit) as-is anywhere. P6-22a/c/d mechanism legs may run here with the WAN as a veth af-packet netdev (`edge_af_packet_wan_interfaces: [p6-wan-a]`, name-book/interface-map seeding per 12.3) and the LAN side on the VM's virtio NIC DPDK-bound — a veth host end cannot be the DPDK LAN, so if that topology cannot be assembled the legs are **blocked** in this variant, recorded as such, never converted to kernel-plane passes. Shaping caps set below the observed unshaped veth rate (12.4). A pass here passes ED-18a.3/a.4 with the netns medium recorded; it passes no ED-02 leg. P6-22e is hardware: variant numbers are observations and do not pass ED-18a.5 or settle D9. |
| P6-21 Edge teardown | as-is | On the VM, last, snapshot first; also tear the namespace lab down and record both. Which of P6-21a/P6-21b it passes depends on the install form torn down; the other remains. |

### 12.6 Recording variant results

Use the section 9 template with the variant noted in the run
header, one row per sub-entry, and write register effects at
sub-entry granularity, for example: "ED-02a.1 passed
(single-VM netns variant); ED-02 remains open on a.2–a.5",
"ML-01a passed on vpp-af-xdp over veth; ML-01 remains open on
ML-01b (DPDK) and ML-01c (both ends); performance remains
ML-04a/hardware", "P6-09b quality re-selection unblocked and
passed via netem; P6-09a remains". The pre-patch-83 examples
("ML-01 … closed on vpp-af-xdp over veth") are exactly the
single-variant closure the closure rule forbids. A variant
pass never upgrades a throughput, PMD or baremetal claim, and
the compatibility doc's verification-boundary wording must
keep the medium attached to the claim ("verified over veth
in a single VM", not "verified on hardware") and must move
only the matrix cell whose sub-entry passed.
