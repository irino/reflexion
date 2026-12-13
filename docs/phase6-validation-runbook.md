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
archaeology: every test names the register item(s) it closes or
narrows, its pass/fail criteria, and the exact evidence to
capture.

Status at this writing: **prepared, not yet run.** No result in
this document is a claim; the results template in section 9 is
empty until a run fills it.

Section 12 is the single-VM variant of this runbook: when only
the existing edge VM is available, the other machines become
network namespaces inside it and everything except the DPDK
path (and performance numbers) can still be exercised there.

Two honesty rules govern the whole runbook:

- A test that cannot be executed as designed (a missing peer, an
  unimplemented verb, a tool that does not exist) is recorded as
  **blocked** with the reason, never silently skipped or marked
  passed on partial evidence.
- Where the implementation is known not to exist yet, the
  procedure says so and limits itself to capturing the surface a
  future implementation needs (P6-15 and P6-16 are the two cases).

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
  (`10.5.1-1ubuntu4.1` observed), zebra-rs `26.12.1`,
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

In addition to the bundle, each test below lists its specific
captures (iperf3 JSON output with `-J`, timestamped ping logs,
counter before/after pairs). Counter evidence is always a
**pair**: capture counters, run the traffic, capture again —
a single snapshot proves nothing about movement.

Results are recorded in the template in section 9, one row per
test, and from there into the register and compatibility doc
(section 10). Raw bundles are kept with the run's records, not
committed to this repository.

## 4. Preparation

### P6-01 — Lab bring-up and baseline

- **Items:** none directly; precondition for all. Partially
  discharges ED-02h (Edge Ansible full run on a real 26.04 VM —
  first run 2026-12-05; this re-run records the current tree).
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
- **Procedure:**
  1. Configure a tunnel `edge1`↔`edge2` over WAN-A through the
     management workflow (the tunnel type the current
     configuration model defaults to; record which). Route
     `lan1`↔`lan2` through it.
  2. iperf3 + ping both directions, v4; then v6 if the tunnel
     form carries it (record the answer either way).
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

### P6-09 — Multilink failover and quality re-selection

- **Items:** ML-01 (failover/quality), ED-02b, ML-04
  (observation leg — see P6-10).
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

### P6-10 — Plugin throughput / mutex observation

- **Items:** ML-04 (observation only — the item closes or
  stays open on whether contention is visible, per its own
  unblock condition).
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
- **Procedure:**
  1. With the FRR plane applied (OSPF between the edges over
     WAN-A plus a static route), on `edge1`:
     `vtysh -c 'show running-config'`,
     `vtysh -c 'show ip ospf neighbor'`,
     `vtysh -c 'show ip route'`; confirm the generated
     configuration is what the daemons run, the OSPF adjacency
     is Full, and routes are installed in the kernel FIB and
     visible in VPP (`vppctl show ip fib` — the linux-cp path).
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
  verb returns real data.
- **Evidence:** vtysh captures before/after change, FIB
  captures, frontend BGP view capture.

## 6. Kernel-plane block

Snapshot point (b) first. Switch `edge1` (and `edge2` where the
test needs both ends) with `edge_dataplane: kernel`, playbook
re-run, agent `--dataplane kernel`, full sync on plane change
(user guide section 5.1). Management NIC untouched throughout.

### P6-12 — Kernel plane: tunnels, NAT/firewall, tc HTB, multilink steering

- **Items:** ED-02a kernel-plane legs (the compatibility matrix
  marks kernel rendering verified, live behaviour ED-02).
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
- **Pass:** each leg behaves as its VPP counterpart did, with
  the two disclosed differences (ECMP flow hashing, wan-rx
  counted-not-applied) observed as documented, not as
  surprises.
- **Evidence:** tcpdump encapsulation excerpt, nft/tc/ip-rule
  captures, iperf3 JSON, timed ping log for re-steering.

### P6-13 — strongSwan IKEv2 negotiation

- **Items:** ED-02 (IKEv2 leg; compatibility doc: no live
  26.04 negotiation run yet).
- **Precondition:** `edge_strongswan: true` on both edges,
  kernel (or cradle) plane — strongSwan is the kernel-family
  IKEv2 form; the VPP plane's ikev2 plugin is a separate leg
  (step 4).
- **Procedure:**
  1. IPsec peer configured through the management workflow
     (PSK form first; certificate form if time permits — record
     which). Apply.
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

## 7. zebra-rs block

Snapshot point (c) first.

### P6-14 — zebra-rs apt install end to end

- **Items:** ED-05, ED-02g.
- **Procedure:** On a fresh edge VM (or `edge2` reverted to a
  pre-zebra snapshot): run the Edge Ansible with
  `edge_control_plane: zebrars`. The playbook's keyring +
  deb822 + pin flow must fetch zebra-rs `26.12.1` (and
  cradle-rs `1.1.10` if the cradle plane is selected) from the
  project's apt repository through apt itself — no manually
  downloaded `.deb`s. `apt-cache policy zebra-rs cradle-rs`
  afterwards; confirm the pin holds against `apt-get upgrade
  --dry-run`.
- **Pass:** apt installs the pinned versions unaided; pin
  survives an upgrade dry-run; zebra-rs service running.
- **Evidence:** playbook output, `apt-cache policy` capture,
  service status.

### P6-15 — zebra-rs live readback beyond static routes; BGP read surface

- **Items:** ED-04, ED-02f; AG-09 (zebra-rs BGP half —
  surface capture only, see below).
- **Procedure:**
  1. Agent on `--plane zebrars`. Apply, in sequence, through
     the management workflow: static route (known-good
     baseline), OSPF, BGP session to the peer, prefix-set /
     policy constructs. After each apply:
     `vtyctl vtysh -c 'show running-config'` readback must
     contain the document's normalised lines (the agent already
     verifies this and fails the apply otherwise — the test
     confirms the agent's verdict matches reality), plus
     daemon state (adjacency/session) and kernel FIB.
  2. The un-mappable knobs (send-community, keepalive,
     multipath-relax, priority, custom lines, route-map
     redistribution) are counted in plan notes — confirm the
     notes name them and nothing else silently vanished.
  3. **AG-09 surface capture:** with BGP Established, explore
     the verified read surface: `vtyctl --help`, candidate
     `vtyctl vtysh -c 'show bgp summary'` (and JSON variants if
     offered). Record the exact commands and output shapes.
     The agent's `get-bgp-status` on this plane still returns
     `{}` — **that is not yet implemented**, so this leg
     cannot close AG-09; it produces the verified surface the
     implementation needs. Record it as such.
- **Pass:** OSPF/BGP/policy YAML live-applies and reads back;
  notes account for every dropped knob; BGP read surface
  captured verbatim.
- **Evidence:** readback captures per step, plan-notes capture,
  vtyctl surface transcript.

### P6-16 — VPP packet traces: sequence verification

- **Items:** AG-09 (trace half — sequence capture only).
- **Reality check:** `get-device-packet-traces` on a VPP plane
  currently answers `err("packet traces not implemented")` by
  design; a real implementation needs a live-verified
  add/show/clear sequence plus an out-of-band collection design
  (the trace wait cannot run inside the synchronous channel
  handler). This test verifies the sequence by hand so the
  implementation can be built on fact.
- **Procedure:** On `edge1` (VPP plane, traffic running from
  P6-03/P6-08 shape): determine the correct trace commands on
  the pinned build — candidate shape
  `vppctl trace add <node> <count>`, generate traffic,
  `vppctl trace show`, `vppctl trace clear` — and record which
  node names exist on this build (`vppctl show node` /
  graph), what the output format is, how long collection
  blocks, and what happens with no traffic. Confirm the
  frontend trace view currently surfaces the named error.
- **Pass:** a working, recorded trace sequence with real
  output, or a recorded finding that the pinned build's trace
  surface differs (with the transcript). AG-09's trace half
  closes only after the verb is implemented on this evidence
  and re-tested — not by this test alone.
- **Evidence:** full vppctl transcript, trace output sample,
  frontend error capture.

## 8. Applications, upgrade, and Ansible live runs

### P6-17 — Docker addon live start (remotevpn form)

- **Items:** ED-02 (applications leg; compatibility doc: real
  Docker/ntopng startup is a real-host confirmation item).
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

- **Items:** ED-02 (applications leg).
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

### P6-21 — Edge teardown live run (last)

- **Items:** OP-04.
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

One row per test per run. Copy this table into the run record
(a dated file kept with the evidence bundles); do not edit
results into this runbook.

Run header (once per run):

| Field | Value |
|---|---|
| Date / operator | |
| reflexion commit (agent/backend built from) | |
| reflexion version / protocol / golden-master revision | `0.1.0` / `6.5.1` / `6.5.1-reflexion.1` (update if changed) |
| Pins observed | VPP / FRR / zebra-rs / cradle-rs versions as installed |
| VM shapes | vCPU/RAM per machine, VirtualBox version |
| Snapshot names taken | |

Per test:

| Test | Date | Plane (control × data) | Outcome (pass / fail / blocked) | Key measurements | Evidence bundle(s) | Register effect |
|---|---|---|---|---|---|---|
| P6-01 | | | | | | |
| P6-02 | | | | | | |
| … | | | | | | |

"Register effect" is written at recording time, in the
register's own terms: e.g. "ED-02c closed", "ML-01 narrowed to
quality re-selection (impairment VM absent)", "AG-09 unchanged —
surface captured, implementation still required". A fail records
the finding and the follow-up item it creates; a blocked records
the blocker. Measurements carry their conditions (packet size,
streams, vCPUs) or they are not measurements.

## 10. Feeding results back

After a run (or a partial run — record partial runs too):

1. Update [open-items.md](open-items.md) / `.ja.md`: close or
   narrow each item per the results table's register-effect
   column, citing the run date and evidence location. Counts
   change only when an entry actually closes.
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

| Register item | Test(s) | Closes when |
|---|---|---|
| ED-02a forwarding/NAT/tunnels/IPv6 | P6-03, P6-04, P6-05, P6-12 | All legs pass |
| ED-02b multilink under traffic | P6-08, P6-09 | Counters, failover, quality legs pass |
| ED-02c DPDK PMD binding | P6-02 | Binding survives reboot |
| ED-02d / ED-14 FRR live | P6-11 | Apply + readback + adjacency/session live |
| ED-02e `FRR_NAME_PREFIX` | P6-11 step 3 | Names confirmed on live daemons |
| ED-02f / ED-04 zebra-rs readback | P6-15 | OSPF/BGP/policy read back live |
| ED-02g / ED-05 zebra-rs apt | P6-14 | apt installs pinned versions unaided |
| ED-02h Edge Ansible full run | P6-01 (re-run), P6-21 | Current tree converges + teardown recorded |
| ML-01 plugin real traffic | P6-08, P6-09 | Forwarding/counters/failover/quality observed |
| ML-04 single mutex | P6-10 | Measurement table recorded; closes or stays per its condition |
| AG-09 traces | P6-16 | **Not by this run alone** — sequence captured; verb implementation + re-test required |
| AG-09 zebra-rs BGP | P6-15 step 3 | **Not by this run alone** — surface captured; implementation required |
| OP-03 aikonlee Ansible | P6-20 step 2 | setup-26.04 + teardown live |
| OP-04 Edge teardown | P6-21 | Teardown live-recorded |
| OP-09 live upgrade | P6-19 | Upgrade + rollback drill live (host-OS half stays open) |
| Management Ansible live run (BE-05 appendix remainder) | P6-20 step 1 | setup live + assert proven |

Not covered by Phase 6, by design: BE-01 (needs real Turnstile
keys), ED-08 (cradle multilink steering — no surface exists),
ED-09 (SRv6 conversion range — needs a requirement), ED-18
(proposal), FE-01/AG-11/ML-06/OP-01/OP-05/OP-07/OP-08 (decisions,
triggers, or hardware this lab does not have). The cradle plane
itself can be smoke-run inside P6-12's slot
(`edge_dataplane: cradle`, requires zebra-rs) to record its
first live behaviour, but no register item closes on it beyond
narrowing ED-02's plane coverage — record it as an extra row if
run.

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

Record variant runs as such in the results template (VM shapes
row: "single-VM netns variant, section 12"), because several
register effects below are "narrowed", not "closed", precisely
because of the medium.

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
policies are adapted in section 12.5 and their register
effect is recorded as narrowed accordingly.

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
refusal checked explicitly. Impairment and carrier control:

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
that instead and do not seed.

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

### 12.5 Per-test mapping (P6-01–P6-21)

Categories: **as-is** (procedure unchanged), **adapted**
(same test, medium changed as stated), **hardware** (still
needs real hardware or a second VM to close; a variant run
may still record an observation).

| Test | Category | Adaptation / criteria meaning in this variant |
|---|---|---|
| P6-01 bring-up | adapted | `phase6-netns.sh setup` replaces building client/edge2 VMs; one registered device, peer is plain Linux (12.2). Baseline pings from `p6-client1`. Idempotence leg: re-run `setup`, no duplicates. |
| P6-02 DPDK PMD | as-is | Runs on the VM's virtio NICs before plane switch; no peer needed. Binding/reboot criteria unchanged. |
| P6-03 forwarding/NAT/firewall | adapted | Kernel plane over veth (or VPP-af-xdp, 12.1); peer namespace is the far side, tcpdump there proves NAT source rewriting. iperf3 rates are functional only. DPDK form: hardware. |
| P6-04 IPv6 forwarding | adapted | As P6-03 over `fd00:50::/64` → `fd00:60::/64`. |
| P6-05 tunnels | adapted | Tunnel terminates on plain Linux in `p6-edge2` (kernel VXLAN/GRE or IPsec); wire-format tcpdump on host veth end is available here, unlike DPDK. Managed-both-ends shape not proven; register effect narrowed. |
| P6-06 LAN-NAT 1:1 | adapted, conditional | Needs the VPP plane: `vpp-af-xdp` over veth. If AF_XDP on veth fails on the pinned build, blocked in this variant; DPDK form is hardware. |
| P6-07 VPP QoS subset | adapted, conditional | As P6-06; policer cap set below observed unshaped veth rate (12.4) or the leg measures the VM. |
| P6-08 multilink forwarding | adapted, conditional | VPP-af-xdp over `p6-wan-a`/`p6-wan-b`; counters and egress-follows-policy criteria unchanged; load-balancing split is functional evidence only. Reverse-direction independence leg reduces to peer plain routing — record as narrowed. |
| P6-09 failover/quality | adapted | Carrier-down = `carrier wan-a down`; quality re-selection via `netem wan-a delay400` — **no longer blocked** on an impairment VM. Interruption timing is meaningful; IPv6 and per-policy override legs as written. |
| P6-10 throughput/mutex | hardware | Observation may be recorded, but veth/CPU bounds arrive first; ML-04 does not close on variant numbers. |
| P6-11 FRR live | adapted | FRR on edge1, peer FRR in `p6-edge2` for OSPF/BGP adjacency; readback and name-prefix legs unchanged. The linux-cp-into-VPP leg needs the VPP plane (conditional as P6-06); kernel-FIB leg stands alone. |
| P6-12 kernel plane | adapted | Native to the variant: tunnels/NAT/nft/tc HTB/`ip rule` steering over veth; re-steering timed with `carrier`. Procedures otherwise as written. |
| P6-13 strongSwan IKEv2 | adapted | Peer strongSwan in `p6-edge2`; ESP tcpdump on host veth end. VPP ikev2 leg conditional as P6-06. |
| P6-14 zebra-rs apt | as-is | On the VM itself, snapshot first; no peer involved. |
| P6-15 zebra-rs readback | adapted | zebra-rs on edge1, peer daemon in `p6-edge2`; readback/notes/BGP-surface legs unchanged. AG-09 still surface-only. |
| P6-16 VPP traces | adapted, conditional | Trace sequence on the af-xdp VPP with veth traffic; still surface capture only, AG-09 does not close. |
| P6-17 Docker addon | as-is | Docker on the VM; functional smoke reaches `p6-client1`'s LAN address. |
| P6-18 ntopng addon | adapted | Host-resident form as written; tap observes the `p6-lan1` segment. Backend-half blocker unchanged. |
| P6-19 upgrade drill | as-is | On the VM; ping interruption measured from `p6-client1`. |
| P6-20 Ansible live runs | adapted, conditional | No fresh VM: run in a systemd container if available, else sequentially on this VM between snapshots. A container without systemd cannot prove unit behaviour — record which form ran; the fresh-host aspect stays open if only the sequential form was possible. |
| P6-21 Edge teardown | as-is | On the VM, last, snapshot first; also tear the namespace lab down and record both. |

### 12.6 Recording variant results

Use the section 9 template with the variant noted in the run
header, and write register effects at the strength the
medium supports, for example: "ED-02a kernel-plane legs
closed (single-VM netns variant); DPDK legs remain",
"ML-01 forwarding/counters/failover/quality closed on
vpp-af-xdp over veth; performance remains ML-04/hardware",
"P6-09 quality re-selection unblocked and passed via netem".
A variant pass never upgrades a throughput, PMD or
baremetal claim, and the compatibility doc's
verification-boundary wording must keep the medium attached
to the claim ("verified over veth in a single VM", not
"verified on hardware").
