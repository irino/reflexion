# ED-18 design: WAN af-packet + tc HTB egress scheduling (LAN stays DPDK)

Status: **design recorded** (2026-12-13, patch 97);
**implementation steps 1–5 landed** (2026-12-13, patches 101,
102, 103, 104 and 105) on the maintainer's go-ahead, with the
§9 decision points settled as recorded at the end of §9 —
**implemented, live validation pending** (ED-18a.3–a.5,
runbook P6-22). Step 5 (patch 105) is the user-guide section,
compatibility-matrix column and runbook entry; it changes no
code and records no pass. Since
step 3 a QoS policy bound to an af-packet WAN interface renders
its HTB tree on the physical netdev and its scheduling rows are
applied, not counted as dropped; rows bound to a non-af-packet
interface keep the counted disclosure. No live-traffic claim is
made by steps 1–4: whether the tree actually schedules under
traffic (including tunnel outer-header marking and the probe
mark's survival through VPP egress marking) is ED-18a.3. This document designs variant **ED-18a** (the
maintainer's leading candidate, 2026-12-08); variant ED-18b
(AF-XDP receive-only + tap egress) stays recorded as the fallback
in the register and is not designed here.

Background: `phase5-design.md` §11.8 (why upstream VPP cannot
schedule egress: HQoS was removed upstream in 20.01 and re-porting
it means forking the DPDK plugin), patch 47 (VPP-plane QoS
degraded to classification + DSCP marking + policing, scheduling
rows counted in notes), patch 60 (kernel/cradle tc HTB mapping,
design §12.3), patch 64 (ED-11 application identification →
DSCP → QoS loop, design §12.6).

## 1. Problem and variant rationale

The QoS policy model carries outbound scheduling: a realtime
queue with a limit-percent (guarantee and cap, served first) and
data queues with WRR weights (guaranteed share, borrowing idle
capacity). On the kernel and cradle planes patch 60 renders this
faithfully as a tc HTB tree. On the VPP planes patch 47 cannot:
upstream VPP has no egress scheduler, so the scheduling rows are
counted and dropped with a note, and only classification, DSCP
marking and policing are applied. A deployment that hard-requires
egress scheduling on a VPP plane therefore has no faithful option
today short of leaving VPP entirely (kernel plane) or forking VPP
(HQoS re-port, examined and set aside in §11.8).

ED-18a restores scheduling on exactly the interfaces that need
it — the WAN ports — by moving those ports' transmit path back
through the kernel, where tc HTB lives, while keeping everything
else (LAN ports, tunnels, NAT, firewall, multilink) in VPP:

- The WAN NIC stays kernel-owned (not vfio-bound). VPP attaches
  to it with an **af-packet** host interface. Transmit from VPP
  enters the kernel through a packet socket and leaves via
  `dev_queue_xmit`, so the root qdisc on the physical netdev —
  an HTB tree rendered by the agent — schedules it natively.
- AF-XDP cannot do this: its transmit path bypasses the kernel
  qdisc (verified 2026-12-08, register ED-18), which is why the
  existing `vpp-af-xdp` plane shares patch 47's degradation.
- Classification stays where it already is: VPP classifies
  (traffic map, ED-11 application identification), marks DSCP
  via the qos egress map (patch 47), and the HTB filters key on
  that DSCP — the same self-consistent DiffServ edge patch 60
  renders on the kernel plane, with the marking done by VPP
  instead of tc `pedit`.

### What is given up on the WAN port

Qualitatively (no numbers are claimed; §8 defines the
measurement that would produce them):

- **Throughput ceiling.** af-packet is a copy-based kernel
  socket path: every packet crosses the kernel network stack's
  transmit path and a socket ring, where DPDK/AF-XDP move
  packets between VPP and the NIC with no per-packet kernel
  involvement. The WAN port's packets-per-second ceiling drops
  to kernel-stack rates, and small-packet workloads hit it
  first. The variant is therefore only sound when the WAN line
  rate (typically a carrier circuit well below NIC rate) is the
  binding ceiling — the condition recorded when the variant was
  proposed.
- **CPU.** The kernel transmit path and HTB consume host CPU per
  packet on top of VPP's polling cores. On a small edge box this
  competes with the VPP workers; core assignment (§3.6) matters
  in a way it does not on the DPDK plane.
- **Zero-copy and offloads.** No zero-copy transmit; TSO/GSO
  interaction with HTB accounting needs an explicit choice
  (§3.5, decision point D4).
- **One more managed hop.** The physical WAN netdev, its qdisc,
  and the af-packet interface are host state Ansible and the
  agent must create, verify and retract (§5, §6).

What is *not* given up: LAN-side DPDK forwarding, tunnel
encapsulation/decapsulation, NAT44, ACL firewall, LAN-NAT and
multilink steering all stay in VPP exactly as on `vpp-dpdk`. The
only traffic that pays the kernel path is traffic leaving (and
entering) through a WAN port — which, on an SD-WAN edge, is
precisely the traffic the QoS policy exists to schedule.

### When to choose this variant

- Choose ED-18a when egress scheduling on the WAN is a hard
  requirement *and* the WAN circuit rate is comfortably below
  what the kernel path sustains on the target hardware (§8
  measurement decides "comfortably").
- Stay on `vpp-dpdk`/`vpp-af-xdp` when WAN throughput or CPU
  headroom matters more than scheduling; patch 47's policing
  caps still bound the realtime class from above.
- Stay on the kernel plane when VPP features (multilink plugin,
  LAN-NAT, VPP tunnel forms) are not needed at all; it already
  has faithful HTB with no hybrid topology.

## 2. Topology

```
LAN NIC ──vfio-pci── VPP (DPDK) ──┐
                                  │  tunnels / NAT44 / ACL /
WAN NIC ──kernel── af-packet ──── VPP  multilink / qos-mark
   │                              │
   └─ root qdisc: HTB tree        └─ linux-cp pair (tap vpp<N>)
      (agent-rendered,               for FRR/zebra-rs, as today
       DSCP-keyed classes)
```

Per-interface ownership in this variant:

| Interface | Owner | VPP attachment | Scheduling |
|---|---|---|---|
| LAN (type `LAN`) | VPP via vfio-pci | DPDK PMD | none (as today) |
| WAN (type `WAN`, listed) | kernel | af-packet host interface | tc HTB on physical netdev |
| WAN (type `WAN`, not listed) | — | — | refused (§4.3) |
| LTE/WiFi | kernel | none (kernel-owned, AG-08) | existing kernel treatment |
| Management | kernel | none | never touched (§3.7) |
| Tunnels, loopbacks, BVI | VPP | as today | via WAN egress |

## 3. Architecture

### 3.1 Interface creation and naming

The pinned VPP (27.02-rc0~975-g84d995637) ships
`af_packet_plugin.so` with binary API `af_packet_create_v3`
(host_if_name, hw_addr, mode, ring sizes, flags, queue counts),
`af_packet_delete` and `af_packet_dump`, and CLI
`create host-interface name <ifname> [num-rx-queues <n>]
[num-tx-queues <n>] [hw-addr <mac>] [mode ip]
[qdisc-bypass-disable] [cksum-gso-disable]` (verified against
the extracted pinned tree, 2026-12-13).

Two creation details are load-bearing:

- **`qdisc-bypass-disable` is mandatory.** The plugin exposes a
  qdisc-bypass flag (`AF_PACKET_API_FLAG_QDISC_BYPASS`, the
  packet socket's `PACKET_QDISC_BYPASS` option) and the CLI
  spelling implies bypass is on unless disabled. With bypass
  on, transmit skips the qdisc and the entire variant silently
  does nothing. Creation must disable it explicitly, and
  validation (§8) must prove scheduling actually engages, not
  merely that the tree exists.
- **MAC identity.** `hw-addr` is set to the physical NIC's MAC
  (not random), so the VPP interface, ARP/ND identity and any
  MAC-bound carrier service see one address. The physical
  netdev itself carries no IP address (§3.3).

Ownership of creation follows the AF-XDP precedent: Ansible
creates the af-packet interfaces from a VPP startup exec file
(like `edge_af_xdp_interfaces` today), because interface
existence is host setup, not policy. The agent resolves
dev_id → VPP interface name through `af_packet_dump`
(host_if_name → sw_if_index) rather than assuming a name
spelling, the same way name resolution already avoids guessing
DPDK names. As landed in step 2 (patch 102) the chain is
dev_id → physical netdev (host inventory, or the explicit
`REFLEXION_INTERFACE_MAP` for lab devices with no derivable
dev_id) → sw_if_index (`af_packet_dump`) → VPP name
(`sw_interface_dump`); the proven links are recorded in the
agent's name book. The pinned `af_packet_details` carries
only sw_if_index and host_if_name — no flags — so bypass
state is proven from CLI detail output instead (§5). Queue counts start at 1 RX / 1 TX (the API
defaults); multi-queue af-packet with RSS interaction is out of
scope until measurement says otherwise (§9, D6).

### 3.2 linux-cp interaction

Unchanged. Each af-packet WAN interface gets the usual
`lcp create <vpp-if> host-if vpp<N>` pair; FRR/zebra-rs see
`vpp<N>`, addresses are programmed on the VPP interface and
mirrored to the tap, DHCP (where used) is learned on the tap
and synced back by linux-nl — all exactly as on `vpp-dpdk`.
The alternative (routing daemon on the physical netdev, no lcp
pair for WAN) was considered and rejected as the default: it
splits the interface model in two, makes kernel-FIB nexthop
resolution point at a device VPP does not own, and breaks the
uniform "routes reach VPP via linux-nl" invariant the sync
safety work (patch 85) relies on. It remains decision point D2
if measurement shows the tap hop matters for control traffic
(it should not: only locally originated/terminated traffic —
routing adjacencies, DHCP, ICMP probes — crosses the tap;
forwarded traffic never does).

### 3.3 The physical netdev's kernel presence

The WAN netdev is a real kernel interface again, which creates
hazards the DPDK plane does not have. The design rules:

- **No IP address on the physical netdev.** Addressing lives on
  the VPP interface / lcp tap. Ansible must not configure the
  WAN netdev via netplan/NetworkManager, and validation refuses
  a listed WAN interface that already carries a global address
  (it would attract kernel-originated traffic and ARP replies
  that bypass VPP).
- **Kernel forwarding stays off** for this variant (patch 86's
  forwarding ownership applies to kernel/cradle only). The
  kernel must never forward between the physical WAN netdev and
  a tap or LAN device; that path would bypass NAT, firewall
  and multilink. The agent's existing management-route safety
  (patch 85: dataplane routes must not resolve via management)
  extends by analogy: no route may resolve via the physical WAN
  netdev either — routes resolve via `vpp<N>` taps.
- **Ingress copies.** A packet socket receives copies of frames
  the kernel also processes. With no address on the netdev, the
  kernel IP stack drops what it cannot deliver locally; VPP is
  the only consumer that forwards. Promiscuous-mode and
  `rp_filter` behaviour on the netdev must be verified in
  validation (§8) rather than assumed, because a too-eager
  kernel stack answering ARP/ND for VPP's addresses would
  corrupt the WAN adjacency.
- **Link state.** Carrier loss on the physical netdev must
  surface as VPP interface down (af-packet propagates link
  state; to be verified, §8) so multilink quality steering and
  FRR see the failure through the existing paths.

### 3.4 QoS rendering: reuse patch 60's tree, keep patch 47's marking

The translator change is deliberately small:

- For a QoS policy bound to an af-packet WAN interface, render
  the HTB tree with patch 60's existing mapping
  (`render_qos_htb`: root class 1:1 at TX rate, leaf classes
  1:10–1:14 in fixed queue order, realtime rate=ceil=
  TX×limit%, data queues rate=TX×weight/Σweight with ceil=TX,
  DSCP-keyed u32 filters, bestEffort default class). The tree
  is rendered on the **physical netdev name**, not the tap and
  not the VPP name — this is the one place the variant's plan
  differs from both existing renderings, and the translator
  needs the dev_id → physical-name mapping (from the same
  inventory/name-book machinery, §4.2).
- The tc `pedit` DSCP assertion patch 60 renders is dropped in
  this variant: VPP's qos egress map already rewrites DSCP
  (patch 47), and asserting it twice would mask a broken VPP
  marking path during validation. The filters classify on the
  DSCP VPP wrote; if marking breaks, traffic lands in the
  default class visibly instead of being silently repaired.
- **Ingress policing stays in VPP** (patch 47's interface
  policer). Patch 60's tc ingress qdisc is not rendered:
  policing twice (kernel ingress + VPP) would double-drop, and
  the kernel ingress point sees pre-NAT, pre-classification
  traffic the policy model does not describe. (Decision point
  D3 records the alternative.)
- The scheduling-rows note patch 47 emits ("outbound
  scheduling dropped, N rows") is not emitted for af-packet WAN
  interfaces — the rows are now applied — and remains for any
  QoS policy bound to a non-af-packet interface. Note-counting
  discipline is unchanged: whatever is not applied is counted
  and disclosed, never silently dropped. The classification
  policer attach limitation and traffic-map handling are
  exactly patch 47's; this variant changes scheduling only.
- **ED-11 path.** Application identification classifies and
  marks in VPP as today (design §12.6); the marked DSCP is
  what HTB keys on, so app-classified traffic schedules into
  its queue with no new machinery. The known granularity bound
  stands: classes key on DSCP, not on tunnel or application
  objects, so two applications sharing a DSCP share a class.
- **Tunnel outer headers.** Scheduling sees the outer packet
  on the WAN netdev. The design requires the qos egress mark
  to be present on the outer header at WAN egress (patch 47
  marks with output_source=IP on the egress interface; whether
  that lands on the outer header for VXLAN/GRE/IPsec forms in
  the pinned VPP is a validation item, §8, not an assumption).
  If some tunnel form does not propagate the mark, that form's
  traffic falls to the default class and the translator must
  count it in a note until fixed — disclosed degradation, per
  standing discipline. *Step 3 status (patch 103): no tunnel
  form is known not to propagate the mark, and translation
  cannot prove propagation either way, so no note is counted
  yet; per-form outer-header marking is an ED-18a.3 live
  verification item, and a form found not to propagate gets
  the counted note then.*

### 3.5 MTU and offloads

- Host MTU must be ≥ VPP interface MTU; Ansible sets the
  physical netdev MTU from the same variable that sizes the
  VPP side, and validation refuses a mismatch that would
  black-hole jumbo frames. af-packet ring frame sizes
  (`rx_frame_size`/`tx_frame_size` in the API) must cover the
  MTU; defaults are assumed adequate for 1500 and verified for
  jumbo in §8.
- TSO/GSO: a GSO superpacket entering HTB is accounted as one
  large packet, distorting class rates and burst behaviour.
  The plugin's `cksum-gso` flag and the netdev's offload
  settings interact here. The design's default is to disable
  tso/gso/gro on the WAN netdev (Ansible, ethtool) so HTB sees
  wire-sized packets, accepting the CPU cost; decision point
  D4 lets the maintainer choose accounting distortion over CPU
  if measurement favours it. Either way the choice is explicit
  and recorded in the deployment, never left to driver defaults.

### 3.6 CPU placement

VPP workers poll; the kernel transmit path and HTB run in
softirq on whichever CPU the packet socket wakes. Ansible's
existing core variables (`vpp_main_core`, `vpp_workers`) gain a
documented recommendation for this variant: leave at least one
core outside the VPP worker set for kernel WAN processing, and
pin the WAN netdev's IRQs there. Exact pinning mechanics
(irqbalance interaction) are implementation detail; the design
requirement is that the deployment records the choice and §8
measures with it in place.

### 3.7 Management-interface exclusion

Absolute, as everywhere: the management interface can never be
an af-packet WAN interface. The existing identity machinery is
reused — `edge_mgmt_interface` / `REFLEXION_MANAGEMENT_INTERFACE`
and patch 85's detection — and both Ansible (pre-flight assert,
patch 78 style) and the agent (plan-time refusal, patch 85/86
style) reject a configuration that lists it. HTB trees are
likewise never rendered on the management netdev.

### 3.8 NAT, firewall, multilink

- **NAT44 / LAN-NAT / ACL** stay in VPP, applied before WAN
  egress as today. Kernel nftables is not involved on this
  variant (unlike the kernel plane); the physical netdev must
  not accumulate operator nftables rules that double-NAT —
  validation notes this as an operator responsibility, the
  agent does not police foreign rules.
- **Multilink** steering stays in the VPP plugin (per-packet
  path selection by label/quality). Two interactions to note:
  (1) HTB shaping adds queueing delay on a shaped WAN, which
  the quality monitor will observe as RTT — that is correct
  behaviour (the SLA thresholds judge the path as experienced),
  but deployments shaping far below circuit rate should expect
  quality re-selection to react to self-inflicted delay;
  (2) probe traffic itself egresses through HTB — probes should
  carry the control-signaling DSCP so they are not queued
  behind bulk data, or measurement will report the queue, not
  the path. Whether probes already mark that way is an
  implementation check (§7 step 3), not an assumption.
  *Step 3 finding (patch 103): they did not — the quality
  monitor's ICMP probe set no TOS/traffic-class, so probes
  carried DSCP 0 into the best-effort/default class. The
  probe socket now marks CS6 (48) at origin, for both
  families and on every plane (the kernel plane's HTB tree
  has the same interaction). Two bounds are recorded: the
  control-signaling queue's rewrite is policy-configured, so
  a policy rewriting it to something other than CS6 does not
  capture the probes; and whether VPP's qos egress mark
  preserves a locally-originated probe's DSCP at WAN egress
  or rewrites it from the packet's QoS metadata is an
  ED-18a.3 live item.*

## 4. Configuration surface

### 4.1 Dataplane selection: a fifth enum value (proposed)

Proposed: `DataPlane::VppDpdkAfPacketWan`, spelled
`vpp-dpdk-afpacket-wan` in `--dataplane` and `edge_dataplane`.
Justification over a per-interface mode flag on `vpp-dpdk`:

- The plan genuinely differs (HTB host commands on physical
  names, note suppression), and the sync engine already forces
  full sync on dataplane change — plane identity is the
  existing mechanism for "the same requests render differently".
- Ansible validation, startup.conf rendering and teardown all
  branch on `edge_dataplane` today; a fifth value slots into
  every existing branch point, where a side flag would need a
  second dimension in each.
- Operator intent is deployment-level ("this box shapes WAN
  egress in kernel"), matching how the four existing planes are
  chosen. Per-interface freedom is preserved where it matters:
  *which* WAN interfaces are af-packet is a list (§4.2).

The cost is real and recorded: a fifth plane multiplies the
validation matrix, and every future `uses_vpp()`-style branch
must classify it (it uses VPP; it is not kernel-family). The
alternative (per-interface mode under `vpp-dpdk`) is decision
point D1.

### 4.2 Interface list

New Ansible variable `edge_af_packet_wan_interfaces` (host
netdev names, mirroring `edge_af_xdp_interfaces`), passed to
the agent in its unit as `REFLEXION_AF_PACKET_WAN_INTERFACES`
(comma-separated, following the `REFLEXION_INTERFACE_MAP`
precedent; landed step 2) so the translator can map
dev_id → physical name for HTB rendering and the real target
can pre-flight the netdevs. The plan carries the request
set's typed physical interfaces (`physical_interfaces`) for
the cross-check; a kernel-owned (LTE/WiFi) type-`WAN`
interface keeps its existing kernel treatment and is not an
af-packet candidate. The agent cross-checks the list
against the request set: every listed interface must correspond
to a type-`WAN` interface in the applied configuration, and
every type-`WAN` DPDK-type interface must be listed (§4.3).

### 4.3 Refusal rules (fail before applying, name the offender)

Ansible pre-flight (before touching VPP) and agent plan-time,
whichever can see the condition first:

1. Management interface in the af-packet list → refuse.
2. Same PCI device in `vpp_pci_devices` and its netdev in the
   af-packet list → refuse (a device cannot be both vfio-bound
   and kernel-owned).
3. Variant selected with an empty af-packet list → refuse
   (that is just `vpp-dpdk` with extra steps).
4. A type-`WAN` interface in the configuration not in the list
   → refuse at apply time (mixed scheduled/unscheduled WANs
   would make QoS semantics per-interface invisible in the
   management model; subset operation is decision point D5).
5. Listed netdev absent, down with no carrier expectation, or
   carrying a global IP address → refuse (§3.3). As landed in
   step 2, "down" is admin-down (`IFF_UP` clear — the host
   preparation brings listed netdevs up, so admin-down means
   preparation did not run or an operator downed it); carrier
   absence alone does not refuse, because an unplugged WAN
   circuit must surface as link-down through VPP/FRR/multilink
   (§3.3), not brick unrelated configuration changes.
6. `edge_dataplane: vpp-dpdk-afpacket-wan` with
   `dpdk_mode: no-pci` → refuse (LAN side needs its DPDK
   devices; a no-LAN box is the kernel or AF-XDP plane's job).

## 5. Failure and degradation behaviour

The variant's purpose is scheduling; silently not scheduling is
the one unacceptable failure. Hence:

- **tc unavailable or HTB render/apply failure → hard fail.**
  The apply fails cleanly before partial application
  (pre-flight in the patch 87 style: verify `tc` exists and the
  netdev accepts a root qdisc, or fail naming the interface),
  and patch 85's rollback discipline restores the previous
  plan. The availability half landed in step 2 (`tc qdisc
  show dev <netdev>` must answer for every listed netdev, in
  the same pre-flight step 3 extends with render/apply). There is no note-counted "QoS applied except
  scheduling" outcome on this variant — that outcome is what
  `vpp-dpdk` already honestly provides.
- **af-packet interface missing at apply time** (VPP restarted
  without the startup exec, plugin not loaded) → hard fail
  naming the interface, same pre-flight family as patch 87's
  plugin check. The watchdog's VPP-restart resync must
  re-verify af-packet interfaces exist before re-applying; if
  VPP came back without them, that is a named error state, not
  a silent partial restore. *Step 4 status (patch 104): the
  watchdog expects the saved hybrid plan's af-packet
  interfaces by VPP name; VPP up without them — empty boot, a
  restart the socket poll missed, or an interface deleted
  under a running VPP — enters the named
  `af-packet-unverified` error state, logged with the missing
  interfaces and the remedy, and no restore is attempted
  while they are absent. Their return releases the restore,
  whose pre-flight re-verifies existence and bypass-off
  before anything is programmed. A restore whose pre-flight
  refuses (bypass enabled or unproven, list disagreement)
  enters the same named state; present-but-refused waits for
  a VPP restart rather than spinning a restore/refusal loop.
  A saved plan belonging to a plane the process is switching
  away from expects nothing, so the switch is never blocked
  by the state it leaves.*
- **qdisc bypass found enabled** on a created interface →
  hard fail. This is the silent-no-op trap (§3.1); the agent
  verifies the state it can read at apply time. Correction
  recorded in step 2: the pinned build has no
  `show host-interface` command (verified against the pinned
  binary, which answers `unknown input`), and
  `af_packet_details` carries no flags. The readable state is
  `show hardware-interfaces <vpp-name>`: a
  `Linux PACKET socket interface <netdev>` identity line plus
  a `FEATURES:` list naming only enabled features, including
  the upstream-spelled `qdisc-bpass-enabled`. Bypass disabled
  is proven by identity present and no enabled-bypass feature;
  anything else is unproven and refuses. Step 1's Ansible
  post-start verification was corrected to the same proof in
  patch 102.
- **Retraction** follows patch 85/60 discipline: HTB trees are
  rebuild-managed host commands (remove root+ingress qdiscs of
  every interface named by old or new plan, then rebuild);
  removing the QoS policy removes the tree; switching dataplane
  away removes trees and (via Ansible teardown/re-run) the
  af-packet interfaces and restores vfio binding if the
  operator re-lists the device under `vpp_pci_devices`.
  Removal of already-absent state is success (idempotent).
  *Step 4 status (patch 104): formalised and fixture-tested.
  A full apply entering or leaving the variant additionally
  converges every listed WAN netdev even when neither plan
  carries tc lines, so a tree orphaned by a crashed apply or
  a policy removed while the agent was down does not survive
  the next full sync; the management interface is never a
  teardown target, even if a stale plan or list names it; a
  rebuild that fails part-way restores the previous tree
  before the apply fails hard (delta and full alike), ahead
  of the sync rollback. On the Ansible side, a setup re-run
  selecting another plane now also removes the HTB qdiscs
  from the listed netdevs (keep the list populated for the
  switch run so the netdevs are known; the agent's
  displaced-plan retraction is the second layer), and the
  vfio bind script's WAN exclusion renders only on the
  hybrid plane, so re-listing a former WAN device under
  `vpp_pci_devices` restores its binding even while the WAN
  list is still populated. Live retraction/persistence
  remains ED-18a.4.*
- **Note-counted, as today:** classification-policer attach
  limits, traffic-map metadata limits, DSCP-shadowed queues,
  tunnel forms that do not propagate the mark (§3.4) — each
  counted and disclosed in plan notes, none silently dropped.

## 6. Ansible changes (design level)

- `edge_dataplane` accepts `vpp-dpdk-afpacket-wan`; every
  existing `in ['vpp-dpdk', 'vpp-af-xdp']` branch classifies it
  as a VPP plane, with the DPDK device list covering LAN only.
- startup.conf: `af_packet_plugin.so { enable }`; dpdk section
  lists LAN PCI devices only; startup exec file creates the
  af-packet interfaces with `qdisc-bypass-disable` and the
  physical MACs; post-start verification (`show interface`
  contains each af-packet interface, bypass disabled) fails the
  playbook loudly, mirroring patch 87's plugin verification.
- Host prep: WAN netdev MTU/offloads per §3.5, no IP
  configuration, IRQ affinity per §3.6; vfio binding (patch 88)
  explicitly excludes listed WAN devices.
- Teardown: remove HTB trees, af-packet creation exec, offload
  changes; restore nothing implicitly — returning a WAN device
  to DPDK is an explicit re-run with it in `vpp_pci_devices`.

## 7. Implementation plan (ordered, each its own patch)

1. **Plane identity + Ansible.** `DataPlane` variant, CLI
   spelling, `uses_vpp` classification, sync full-sync on
   change; Ansible variable, startup rendering, validation
   asserts (§4.3 items 1–3, 6), teardown. Tests: enum/parse,
   Ansible syntax + render fixtures, refusal fixtures.
2. **Name resolution + pre-flight.** dev_id → physical name →
   VPP name via `af_packet_dump`; agent unit plumbing of the
   interface list; real-target pre-flight (interface exists,
   bypass disabled, management exclusion, §4.3 items 4–5).
   Tests: dump parsing fixtures, refusal unit tests.
   *Landed patch 102 (2026-12-13), including the `tc`
   availability check and the Ansible verify correction
   (§5); no live claim.*
3. **QoS rendering.** Extract/reuse `render_qos_htb` for the
   variant (physical name, no pedit, no tc ingress), note
   suppression for af-packet WANs, probe DSCP check (§3.8).
   Tests: translator golden fixtures per queue shape,
   note-count assertions, regression that `vpp-dpdk` rendering
   is byte-identical. *Landed patch 103 (2026-12-13): the
   translator takes the `dev_id` -> physical-name mapping
   from the target (listed WANs only; `plan
   --physical-ifname` offline), `render_qos_htb` gained the
   pedit-assertion switch, the pre-flight additionally judges
   the plan's tc lines (listed physical netdev only, no
   ingress, no pedit) before partial application, and the
   probe marking finding is recorded in §3.8. The tc lines
   are rebuild-managed host commands like the kernel
   planes', so policy removal already tears the tree down;
   step 4 formalises retraction/watchdog convergence and
   its tests. No live claim.*
4. **Retraction + watchdog.** Rebuild-managed HTB convergence
   on this variant, plane-switch cleanup, watchdog af-packet
   verification. Tests: apply/remove/re-apply idempotence,
   partial-failure rollback fixtures (patch 85 style).
   *Landed patch 104 (2026-12-13): old-or-new-plan teardown
   plus listed-netdev convergence on a full apply entering
   or leaving the variant, management never a teardown
   target, partial-rebuild failure restoring the previous
   tree, Ansible plane-switch HTB removal and the
   hybrid-only vfio exclusion, and the watchdog's named
   `af-packet-unverified` error state (§5). Fixtures:
   apply/remove/re-apply idempotence, orphan convergence,
   plane switch away and back (target and sync-engine
   level), policy removal through the engine, partial
   failure rollback on delta and full paths, watchdog
   named-error entry/exit. With steps 1–4 landed the
   ED-18a.2 implementation evidence is complete; no pass is
   recorded by the patch itself and no live claim is made —
   a.3–a.5 are Phase 6.*
5. **Docs + runbook.** User guide (when to choose, §1),
   compatibility matrix row, Phase 6 runbook entry (§8),
   register update. EN+JA throughout. *Landed patch 105
   (2026-12-13): user guide §2.1.1 (choice conditions,
   operator configuration, refusals, hard-failure behaviour,
   the D4 consequence), the compatibility matrix's hybrid
   column with per-cell implemented-vs-verified claims, and
   runbook P6-22a–e (bring-up, a.2 evidence audit, a.3 live
   shaping by class counters, a.4 retraction/persistence,
   a.5 performance with the D9 slot). Docs only; no pass is
   recorded and no live claim is made.*

## 8. Validation: closing ED-18 under patch-83 rules

ED-18's existing sub-entries are alternatives: **ED-18a**
(this design) and **ED-18b** (fallback). Closure requires one
alternative designed + implemented + validated under traffic
**and** the other recorded as superseded/N/A by maintainer
decision. Proposed sub-numbering under ED-18a, each a pass
gate, none closing the parent alone:

- **ED-18a.1** Design recorded (this document). *Done by this
  patch; no traffic claim.*
- **ED-18a.2** Implementation unit/render evidence (steps 1–4
  gates green; translator fixtures prove the tree, pre-flight
  proves refusals).
- **ED-18a.3** Live shaping under traffic (single VM + netns
  lab suffices for the mechanism): HTB class counters move per
  DSCP, realtime class capped at limit%, data classes borrow
  idle capacity, default class catches unmarked traffic,
  qdisc-bypass-off proven by counters (not by tree presence),
  tunnel outer-header marking verified per tunnel form used.
- **ED-18a.4** Retraction and persistence: policy removal
  removes the tree, plane switch away and back converges,
  reboot restores af-packet interfaces + tree (Ansible +
  agent resync), management path untouched throughout.
- **ED-18a.5** Performance measurement on target-class
  hardware: WAN throughput/pps/CPU for af-packet+HTB vs
  `vpp-dpdk` and `vpp-af-xdp` on the same box and NICs,
  recorded with conditions in
  `phase5-dataplane-performance.md`. This is the evidence the
  §1 "line rate is the ceiling" condition is judged by; a VM
  number does not pass this leg.
- **ED-18b disposition**: maintainer decision recorded
  (superseded by ED-18a, or kept open with reason). Without
  this, ED-18 stays open even if a.1–a.5 all pass.

Runbook: entry **P6-22** (a bring-up, b mirroring a.2,
c a.3, d a.4, e a.5 plus the D9 slot), written in
implementation step 5 (patch 105). Note the ED-02
variant numbering (.1 kernel / .2 AF-XDP / .3 DPDK / .4
cradle) is *not* extended with a .5 by this design: ED-18a is
a QoS-motivated hybrid, not a fifth general-purpose plane, and
its legs live under ED-18. If the maintainer prefers it
treated as a full fifth plane in ED-02 as well, that is
decision point D7 — it multiplies ED-02's matrix and should be
a deliberate choice.

## 9. Decision points for the maintainer

Nothing below is decided by this document. Recommendations are
the design's, for the maintainer to accept or override.

- **D1 — Selection surface.** Fifth `DataPlane` enum value
  (recommended, §4.1) vs per-interface mode flag under
  `vpp-dpdk`. The enum makes plan differences and full-sync
  semantics explicit; the flag is less matrix growth but a
  second configuration dimension everywhere.
- **D2 — linux-cp for WAN.** Keep the lcp pair (recommended,
  §3.2) vs routing daemon on the physical netdev. Uniformity
  and patch-85 route safety vs one less tap hop for control
  traffic.
- **D3 — Ingress policing point.** Keep patch 47's VPP
  interface policer (recommended, §3.4) vs move ingress
  policing to tc ingress on the physical netdev (patch 60
  form). VPP policing sees post-classification context; tc
  ingress sees wire traffic before VPP spends CPU on it.
- **D4 — Offloads.** Disable tso/gso/gro on WAN netdevs for
  honest HTB accounting (recommended default, §3.5) vs keep
  offloads and accept GSO accounting distortion for lower CPU.
  Measurement (a.5) can revisit.
- **D5 — Subset WANs.** Require every WAN interface af-packet
  (recommended, §4.3 item 4) vs allow mixed scheduled DPDK WAN
  + af-packet WAN on one box. Mixed operation is technically
  easy and semantically invisible in the management model —
  the QoS policy would apply on one WAN and degrade on the
  other with only a note to say so.
- **D6 — Queue counts.** Single RX/TX queue until measurement
  (recommended) vs multi-queue af-packet from the start.
  Multi-queue interacts with RSS, HTB class accounting across
  queues, and CPU placement; it should be evidence-driven.
- **D7 — Register treatment.** ED-18-local sub-entries only
  (recommended, §8) vs also extending ED-02 with a .5 variant
  leg across its a–i subjects.
- **D8 — ED-18b disposition timing.** Record ED-18b as
  superseded when ED-18a validates (recommended; keeps the
  fallback honest until then) vs supersede now on design
  strength alone.
- **D9 — Performance acceptance bar.** What measured WAN
  ceiling (a.5) makes the variant "supported" vs
  "experimental": e.g. a stated fraction of a reference
  circuit rate on reference hardware. The design deliberately
  sets no number; the maintainer's deployment target should.

### Decision record (maintainer, 2026-12-13)

Settled on the maintainer's instruction of 2026-12-13, which
also gave the go-ahead for implementation step 1 (patch 101):

- **D1 — decided as recommended:** fifth `DataPlane` enum value
  `VppDpdkAfPacketWan`, spelled `vpp-dpdk-afpacket-wan`.
- **D2 — decided as recommended:** keep the linux-cp pair for
  WAN interfaces.
- **D3 — decided as recommended:** ingress policing stays in
  VPP (patch 47's interface policer); no tc ingress qdisc.
- **D4 — decided AGAINST the recommendation (maintainer
  override, performance priority):** tso/gso/gro stay
  **enabled** on the WAN netdevs, accepting GSO accounting
  distortion in HTB, over the CPU cost of wire-sized packets.
  The choice is still explicit and recorded in the deployment
  (`edge_af_packet_wan_offloads`, default `"on"`, applied by
  ethtool on every listed netdev — never left to driver
  defaults), and the a.5 measurement can revisit it.
- **D5 — decided as recommended:** every WAN interface must be
  af-packet; mixed scheduled/unscheduled WANs are refused
  (enforced at apply time from step 2, §4.3 item 4).
- **D6 — decided as recommended:** single RX/TX queue until
  measurement (pinned explicitly in the startup exec).
- **D7 — decided as recommended:** ED-18-local sub-entries
  only; ED-02 is not extended with a .5 variant leg.
- **D8 — decided as recommended:** ED-18b is recorded as
  superseded only when ED-18a validates; until then it stays
  open as the fallback.
- **D9 — deferred to the measurement leg:** no performance
  acceptance bar is set now; it is settled with the a.5
  evidence in hand.
