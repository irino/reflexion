<!-- SPDX-License-Identifier: Apache-2.0 -->

# Compatibility matrix

What reflexion is compatible with, what it runs on, which component
versions are pinned, and — stated as plainly as the claims — what has
actually been verified where. Every claim here traces to a record in
this repository (a design document, a verification note, the
open-items register); where verification is pending, the matrix says
so instead of upgrading the claim.

Status at this writing (2026-12-25): **pre-release**. No reflexion
release has been cut or tagged; the tree carries version `0.1.0`.
The management plane and the agent's control paths are exercised
live, and edge forwarding under traffic has now been observed on
the kernel and VPP+AF-XDP planes in the single-VM netns variant
of Phase 6 (tranches 1-15, 2026-12-13 to 2026-12-20: forwarding,
NAT, firewall, IPv6 and tunnels through the management workflow,
kernel LAN-NAT 1:1 with the unified saved shape, the
AF-XDP/kernel plane switch, AF-XDP LAN-NAT 1:1, kernel tc HTB
QoS incl. the reverse policer, the strongSwan IKEv2 PSK leg,
AF-XDP QoS marking/policing (tranche 14, P6-07b PASS) and the
VPP ikev2 leg (tranche 15, P6-13e PASS, F45 confirmed fixed
live: tunnel ping/iperf both directions, ESP encrypt
7,181 / decrypt 81,585, crypto error 0, no ip4-local
unknown-protocol increase, clean retract with DIA
recovery, second apply idempotent -- ED-02a.2 now has no
remaining legs in this scope; tranche 19 then ran P6-13b
as PARTIAL on both planes -- generation, storage, secrecy,
VPP local-key load and clean retract proven live,
negotiation failed on the F50 identity form, fixed in code
in patch 164 -- and the F23 stale-AF_XDP-attachment
detection PASSed live: the apply over a netdev recreated
under a running VPP failed by name with nothing applied,
and recovery after the VPP restart restored traffic, the
first apply hitting F51, fixed in code in patch 165.
Tranche 20 (2026-12-22) then PASSed P6-13b kernel (F50
confirmed live; ED-02a.1's single-VM remainder closed, the
sub-entry staying partial on the multi-VM VPP-to-VPP
certificate negotiation and full redistribution proof, with
the kernel-to-VPP certificate limitation standing), FAILed
the AF-XDP multilink core legs as F52 (counters and label
hits moving in priority/swap order, steered traffic
blackholed out of neither WAN, carrier-down failover
absent, plain DIA healthy; ED-02b.2/ML-01a not passed), and
ran the VPP-restart leg as PARTIAL (F51's broken pipe gone
-- the first apply reconnected and reached CLI execution --
the patch-159 dump-reconcile re-inject working and the
watchdog restore converging in about 52 s, but the first
apply still 502ing on the F53 interface-creation race).
F52, F53 and F54 (referenced-resource deletion) are fixed
in code in patches 167-169, live re-verify pending tranche
21; no parent closed, 21 parents unchanged). Tranche 21
(2026-12-22) then PASSed the AF-XDP multilink core
re-verify (F52 confirmed fixed live: neighbor-unresolved
ml-on, bidirectional traffic, priority/swap hits and
peer-captured egress, clean retract) and the F54
deletion refusal, observed carrier-down failover still
absent (pre-patches-172/173; the host-carrier feed is
implemented in those patches, timed leg pending tranche
22), and ran the VPP-restart leg as PARTIAL on new
finding F55 (F51/F53 gone, watchdog converged in about
38 s, first apply 502ed at the backend's fixed 10 s job
timeout, fixed in code in patch 171, re-verify pending
tranche 22); ED-02b.2/ML-01a closure is not claimed
(carrier timed leg, quality/IPv6/override/load-balancing
and kernel legs remain), no parent closed;
see the verification boundary below for the exact scope).
Tranche 22 (2026-12-23) then PASSed the carrier timed
leg P6-09b (1.03 s interruption, 4 ping lost, hits
moved to the surviving WAN, failback about 3 s after
carrier up; host-carrier feed confirmed live) and ran
the VPP-restart leg as PARTIAL on new finding F56
(F51/F53/F55 confirmed gone -- the first apply ran
36.0 s to a named answer -- but 502ed on the F44
linux-cp readback; watchdog restore and the second
apply converged at once; F56 fixed in code in patch
175, re-verify pending tranche 23); ED-02b.2/ML-01a
closure is still not claimed (quality re-selection,
IPv6, override, load-balancing and kernel legs remain
for tranche 23), no parent closed, 21 parents
unchanged. Tranche 23 (2026-12-23) then ran the
restart first-apply leg as PARTIAL, F56 continued
(patch 175's two re-asserts fired, the routes never
landed, 502 after 35.8 s with configVersion
unchanged; a later apply answered 200 and traffic
recovered; the root cause -- `lcp-sync` re-asserted
before the linux-cp pairs exist, tap address sync
missing -- is now proven and fixed in code in patch
177, live re-verify pending tranche 24), PASSed
quality re-selection (about 15 s to WAN-B under
netem delay400, about 30 s back), load-balancing
(both labels took hits) and the per-policy override
on AF-XDP, FAILed IPv6 multilink as new finding F57
(policy6 matched 113,920 / applied 0 / fallback
113,920, plain routing only; no `gateway6` in the
original, so the v6 next-hop source is a maintainer
design decision and patch 178 only names unsteerable
rules), and FAILed the kernel multilink leg as new
findings F58/F59 (first apply absent steering table,
ECMP `table` argv position; priority/swap/quality
worked with the table pre-created; fixed in code in
patch 179, live re-verify pending; kernel carrier
timed unmeasured). ED-02b.2/ML-01a and ED-02b.1 are
not closed, no parent closed, 21 parents unchanged.
F57's `gateway6` extension is implemented in code
(stage 1 patches 181-182 backend/frontend, stage 2
patches 183-185 agent planes with per-family quality;
pinned-VPP probe only), live re-verify pending the
tranche-24 IPv6 steering leg; no pass is recorded and
21 parents stay unchanged.
Tranche 24 (2026-12-24) then PASSed the VPP-restart
first-apply leg (F56 confirmed fixed live, patch 177:
HTTP 200 in 5.1 s, configVersion 773 to 774, the
patch-175 re-assert insurance did not fire; the
gateway6-less shape, because the gateway6 shape could
not apply at all -- see F60), PASSed kernel multilink
with carrier timed failover (priority/swap and
load-balancing ECMP effective, carrier-down re-steer
with 1 lost ping and a 0.42 s maximum reply gap,
failback on carrier up; caveat: the IPv4 steering
table 200 already existed empty, so F58's absent-table
condition was not reproduced for IPv4, while the IPv6
table was absent and its first apply returned 200),
and split IPv6 steering: kernel PASS (gateway6 on both
WANs, priority/swap effective, ping6 and iperf6 both
ways, retract clean), AF-XDP FAIL as new finding F60
(every apply with gateway6 saved answered HTTP 502;
the derived `::/0` FRR static lost to the host RA
kernel default and never reached the VPP FIB, and the
FIB readback treated it as mandatory). ED-02b.2/ML-01a
and ED-02b.1 are not closed; no parent closes, count
stays 21 parents.
F60 is fixed in code (2026-12-25, maintainer policy:
IPv4 original parity, IPv6 the same policy) by the WAN
default-route candidate model: gateway/gateway6,
DHCP/RA/NetworkManager-learned and operator default
routes compete by metric in the forwarding FIB only
(VPP direct FIB paths by preference rank, kernel
forwarding table 199, zebra-rs winning-group metric on
cradle), with carrier exclusion and the original
2,000,000,000 link-monitor watermark folded in through
a runtime overlay and sync-engine re-convergence; the
host management default is never taken. Tranche 25 (2026-12-25, single-VM netns) then ran
the candidate legs exactly as judged, with no
upgrades: the AF-XDP static-candidate core PASSed
(metric order and swap, equal-metric ECMP,
link-local gateway6, host main default unchanged,
the F60 502 gone); carrier/monitor/restart/retract
PARTIAL (F61: overlay changes absorbed by the sync
Noop so re-convergence never ran, and VPP-family
carrier read from the tap -- fixed in code in patch
191 with a runtime re-convergence path and carrier
from the physical netdev); kernel PARTIAL (F62:
absent forwarding table 199 read failed the first
apply; traffic established in the supplement --
fixed in code in patch 192, absent reads as empty);
cradle FAIL (F63: not a version difference but the
readback command form, vtysh brace syntax vs native
YAML, probed on both zebra-rs versions -- fixed in
code in patch 193 with native-YAML readback, error
reply rejection, BGP redistribute connected in
place of kernel, pin 26.12.4 with direct-.deb
fallback and hold); operator/Tunnel/learned PARTIAL
(F64 candidate: lab injection failure, RA collision
and DHCP onlink missing, plus an unverified area
behind F61; no product fix; tunnel non-recursion
not run); plane switch PARTIAL. Tranche 28
re-ran F68 and FAILed again; live re-validation
(tranche 33: leg 1 F74 PARTIAL, transit core established live -- SVI echo and client1/client2 transit IPv4/IPv6 both directions all 5/5, also after retract/re-apply, iperf about 338 Mbit/s IPv4 / 296 Mbit/s IPv6 sender SUM, TTL/hop-limit decrement across the WAN-A L3 hop, patch 214 datapath effect proven for the transit core -- but one LAN ARP request and one NS flooded to the other bridge member (wan-b), so the 'no LAN ARP/NS leak' criterion is unmet; leg 2 MLD PARTIAL/unproven, no kernel-generated report captured in the widened join/query/delayed window, crafted report LAN-only as supplement only; leg 3 RA PARTIAL/unproven, no RA daemon present in the shape, RS captured on the LAN with no RA response and no WAN escape; leg 4 direct-.deb fallback not run, apt candidate matched the pin so the fallback path was not exercised; leg 5 F75 VLAN recorded limitation only, no re-validation leg; VM cleanup done, configVersion 1129; the flood copy is assessed, near-conclusively, as post-punt kernel-bridge flooding -- cradle XDP does not flood plain-bridge BUM (pinned disassembly) and TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain -- and BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the no-leak criterion cannot be met under switch semantics and member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and the tranche-33 host-originated non-leak not reproduced (host-originated BUM reached both members in tranche 34); F75 remains a recorded limitation only, fix not started, decision at VLAN implementation time); ED-02b.1/b.2 and
ML-01a are not closed, no parent closes, count
stays 21 parents.
The DPDK traffic legs and cradle IPv6 remain
unverified (cradle IPv4 PASSed tranche 27), and
multilink under traffic PASSed its AF-XDP core
re-verify in tranche 21 (F52 fixed live), its
carrier timed leg in tranche 22 and quality
re-selection, load-balancing and override in
tranche 23, kernel multilink with carrier timed
failover and kernel IPv6 steering in tranche 24, with
AF-XDP static-candidate core PASSing in tranche 25
with cradle cold-state IPv6 (F68) probed
in tranche 30 (tranche 33: leg 1 F74 PARTIAL, transit core established live -- SVI echo and client1/client2 transit IPv4/IPv6 both directions all 5/5, also after retract/re-apply, iperf about 338 Mbit/s IPv4 / 296 Mbit/s IPv6 sender SUM, TTL/hop-limit decrement across the WAN-A L3 hop, patch 214 datapath effect proven for the transit core -- but one LAN ARP request and one NS flooded to the other bridge member (wan-b), so the 'no LAN ARP/NS leak' criterion is unmet; leg 2 MLD PARTIAL/unproven, no kernel-generated report captured in the widened join/query/delayed window, crafted report LAN-only as supplement only; leg 3 RA PARTIAL/unproven, no RA daemon present in the shape, RS captured on the LAN with no RA response and no WAN escape; leg 4 direct-.deb fallback not run, apt candidate matched the pin so the fallback path was not exercised; leg 5 F75 VLAN recorded limitation only, no re-validation leg; VM cleanup done, configVersion 1129; the flood copy is assessed, near-conclusively, as post-punt kernel-bridge flooding -- cradle XDP does not flood plain-bridge BUM (pinned disassembly) and TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain -- and BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the no-leak criterion cannot be met under switch semantics and member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and the tranche-33 host-originated non-leak not reproduced (host-originated BUM reached both members in tranche 34); F75 remains a recorded limitation only, fix not started, decision at VLAN implementation time) (open item
ED-02), so no
data plane is production-verified. The full list of what is open
is [open-items.md](open-items.md); this document is the
user-facing summary of it.

## Versioning

reflexion's own version is a single number for the whole stack.
Backend, frontend, api-client, agent and the VPP plugins are
released together under one version — they are compatibility-coupled
(the agent and backend share the device protocol, the frontend and
api-client share the Northbound contract), and independent component
versions would imply a support matrix nobody has verified. Every
crate in the tree carries that version in its `Cargo.toml`.

- The scheme is [Semantic Versioning](https://semver.org/) with the
  pre-1.0 reading: while the version is `0.MINOR.PATCH`, `MINOR`
  carries features and may carry breaking changes, `PATCH` carries
  fixes only. Pre-releases, if cut, use `-alpha.N` / `-beta.N` /
  `-rc.N` suffixes. The git tag for a release is `vX.Y.Z`.
- The current version is `0.1.0`, unreleased. It becomes the first
  release version when tagged; until then the changelog's
  `[Unreleased]` section is the release note in progress
  ([../CHANGELOG.md](../CHANGELOG.md) states the process).
- `1.0.0` is reserved for the point where the edge data plane is
  production-verified — Phase 6 real-traffic validation (ED-02)
  closed — and an upgrade path exists for deployed devices (OP-09).
  Before that, `0.x` is the honest signal.

Two other numbers travel with the stack and are **not** the reflexion
version:

| Number | Current | Meaning |
|---|---|---|
| Compatibility version | `6.5.1` | The flexiWAN protocol/API version reflexion presents to its peers: the agent registers and speaks as a 6.5.1 device, and the backend accepts the version window the fork accepts. It changes only when the compatibility baseline changes. |
| Golden-master revision | `6.5.1-reflexion.1` | The revision of `reference/golden-master.yaml`, the pinned Northbound contract (155 operations, 100 paths, 171 schemas). The suffix after `-reflexion.` increments when the golden master's shapes are corrected without the baseline changing (as in the patch-52 cleanup); a baseline change moves the `6.5.1` part. |

A release entry in the changelog states all three numbers, plus the
pinned component versions below.

### Agent/backend upgrade compatibility

The lockstep version is the upgrade unit: an agent upgrades to a
reflexion version, not to a protocol version, and the presented
protocol version (`6.5.1`) does not move with it. The supported
window is therefore stated in lockstep terms:

- **Same `0.MINOR` line, any PATCH apart**: supported. PATCH
  releases carry fixes only (above), so an agent and a backend on
  the same minor line interoperate, and patch upgrades may be
  applied to devices before or after the backend.
- **One `0.MINOR` apart**: supported for the duration of an
  upgrade, in either direction — upgrade the backend first, then
  roll the agents (the agent self-upgrade, user guide section
  5.4), or roll agents first when a device fix cannot wait. A
  MINOR may carry breaking changes, so this window is a migration
  path, not a steady state: do not leave a fleet split across
  minor lines.
- **More than one `0.MINOR` apart**: not supported. Step through
  the intermediate minor line.
- After `1.0.0` the same shape reads in MAJOR terms (the
  original's one-major-back rule): same major any minor, one
  major apart during migration, never more.

The agent enforces the mechanical half of this on the device: an
upgrade instruction whose target is not newer than the running
version is refused unless the operator explicitly forces it, and
a swapped-in agent that cannot reconnect to the backend within
the health window is rolled back automatically (user guide
section 5.4). The window above is policy the operator schedules
by; nothing in the protocol negotiates it.

## flexiWAN compatibility

The compatibility baseline is the **aikonlee fork of flexiWAN
v6.5.1** (commit `0fc7616`), verified to be a strict superset of
upstream flexiWAN v6.3.37 (OpenAPI 91 → 96 paths, no deletions; see
[aikonlee-vs-upstream-diff.md](aikonlee-vs-upstream-diff.md)). The
golden master was derived from that fork's specification and
corrected against its measured behaviour
([golden-master-decisions.md](golden-master-decisions.md),
[golden-master-diffs.md](golden-master-diffs.md)).

| Surface | Compatibility | Verification |
|---|---|---|
| Northbound REST API | All 155 golden-master operations implemented, including undocumented behaviour (login route, `Refresh-JWT` header, `APIKEY` alone = 401). The backend's generated OpenAPI has 157 operations; the two extra are the reflexion device-channel operations, and every shape deviation from the golden master is recorded with a reason in `backend/openapi-deviations.yaml` and diffed in CI. | Contract tests against the golden master; frontend↔backend acceptance run; live captcha with real Turnstile keys not yet performed (BE-01). |
| Device protocol (agent ↔ backend) | Registration, WebSocket channel, job vocabulary, `sync-device` request sets, zlib+base64 response format with chunking — the fork's shapes, protocol version presented as `6.5.1`. | Live interop both ways that have been run: the reflexion agent against the aikonlee Node backend, and the reflexion agent against the reflexion backend on the maintainer's VM (registration, connection, apply). The **original flexiEdge agent against the reflexion backend has not been run** and is not claimed. |
| Edge configuration semantics | Request sets translate to the same constructs the original agent produces, with the plane-specific renderings below. Conscious deviations are recorded in the design documents and summarised under [Known limitations](#known-limitations). | Translator fixtures and plan-shape tests; generated FRR text syntax-accepted by `vtysh -C`; management-workflow applies installed managed routes in the running FRR (kernel FIB, and into the VPP FIB via linux-cp on AF-XDP) in Phase 6 tranches 2-7; the FRR topical set ran in tranches 16-18 (single-VM netns scope): kernel P6-11a PASS in tranche 17 (interface-OSPF only, G1 confirmed; OSPF Full/BGP Established, exchange, `sendCommunity` both forms, G2 confirmed; redistribution peer visibility via the complementary leg with the gateway-is-the-peer caveat; live `get-bgp-status`, convergence), AF-XDP P6-11b PASS on tranche 18 evidence (F47/F48 fixes confirmed live: VPP interface/tap MTU 1500 matching the saved value with no manual correction, OSPF Full/DR, BGP Established, ttl-1 diverted counter rising with ip4-icmp-error unchanged, routes in kernel + VPP FIB, forward client ping/iperf 529 Mbit/s, idempotent/retract/DIA recovery; reverse-initiated ping dropped at NAT44 out2in `no translation` under explicit `wanNatEnabled=True` is accepted original NAT semantics per maintainer decision 2026-12-21 -- N/A for the leg, criteria narrowed to forward traffic + advertisement/convergence, identity auto-add for advertised prefixes rejected as a security regression), P6-11d PASS in tranche 18 (ACL `deny any` bodies retained, no new NO_MATCH journal), trace P6-16a PASS on tranche 18 evidence under ping-rate acceptance (maintainer decision 2026-12-21 after the F49 probe: no-traffic `traces:[]` confirmed, ping traffic real trace rows and disarm; iperf high-rate capture absent in verb and manual vppctl alike is VPP AF-XDP-input capture behaviour, probe-proven not a verb defect -- thread buffers all read, rate/size/count/ordering/session excluded on the pinned VPP -- and high-rate capture is not guaranteed, as in the original trace contract). ED-02d.1/ED-14a, ED-02d.2/ED-14b, ED-02e and AG-09a.1 pass in this scope (ED-14). |
| Management UX | Resource surface, per-field editors and the three dashboards cover the original's management screens; the agent's local Web UI reproduces the original's screens. The world map is a coordinate plot without a coastline dataset (stated in the UI). | Frontend host tests and wasm build; desktop compile-verified in CI only; no screenshot set yet (PP-09), no mobile target (FE-01). |

## Supported platform

| Component | Platform | Notes |
|---|---|---|
| Edge host | **Ubuntu 26.04** | A requirement, not a preference (PP-02): the Edge Ansible asserts it, and the VPP/FRR packaging below is the 26.04 packaging. The validated shape is the VirtualBox VM (first live run 2026-12-05; Phase 6 tranches 1-9 on the same VM, single-VM netns variant with veth lab interfaces — not physical NICs); baremetal is an explicit opt-in (`edge_target: baremetal`) with management-interface protection checks and an install guide, supported by design with validation pending the first real host (OP-08, narrowed). |
| Management backend | Linux; PostgreSQL or embedded SQLite | Runs from the management Ansible or as a single binary with the SQLite store. No PostgreSQL major-version floor is declared yet — the playbook installs the distribution's `postgresql` package, or takes an external database URL. SQLite standalone operation is load-measured with a stated ceiling (250 devices comfortable, 500 ingest-only on the measured host; see [sqlite-standalone.md](sqlite-standalone.md) for conditions and the PostgreSQL migration threshold). |
| Management frontend | Browser (wasm); desktop build compile-verified in CI | The desktop binary has not been packaged or run. Mobile is deferred (FE-01). |
| Reference environment | Ubuntu 24.04 / 26.04 (aikonlee Node stack) | The Ansible under `ansible/` for the aikonlee stack rebuilds the *reference* system for interop testing; it is not a reflexion support claim. Its 26.04 full run and teardown have not been recorded (OP-03). |

## Pinned component versions

Pins are exact where drift would change behaviour; apt is configured
not to drift them. A release entry restates this table.

| Component | Pin | Source | Notes |
|---|---|---|---|
| VPP | `27.02-rc0~975-g84d995637` | FD.io `master` packagecloud repository, apt pin + hold | A daily build, because the stable FD.io repositories publish no Ubuntu 26.04 build. When VPP 27.02 is released, the pin switches to the `fdio/2702` repository and is re-pinned (OP-05). DPDK comes from the VPP-bundled `vpp-plugin-dpdk`, not a separate pin. The multilink and LAN-NAT plugins are additionally build- and load-verified against the VPP 26.06 tree; 26.06 is a verification tree, not a deployment pin. |
| FRR | 10.5.x (`10.5.1-1ubuntu4.1` observed on the VM) | Ubuntu 26.04 archive | Not pinned beyond the distribution's version; the agent drives it through vtysh text. |
| zebra-rs | `26.12.4` | The zebra-rs project's own apt repository, pinned | The end-to-end `apt` install on a real VM is not yet confirmed (ED-05); sandbox verification used directly downloaded `.deb`s. |
| cradle-rs | `1.1.10` | Same repository, pinned | Spawned and supervised by zebra-rs. |
| PostgreSQL | distribution package, no declared floor | Ubuntu archive (management Ansible) or external | JSONB document store. See the platform table. |
| SQLite | bundled libsqlite3 (`libsqlite3-sys` `bundled`) | Compiled into the backend binary | The single-binary form has no host libsqlite3 dependency. |
| strongSwan | distribution packages (`strongswan-swanctl`, `charon-systemd`) | Ubuntu archive, opt-in (`edge_strongswan`, default off) | Kernel-family IKEv2. `strongswan-charon` Conflicts with `charon-systemd` on Ubuntu 26.04 and is not in the set (F38, patch 137); the two-package set installed with no override and ran live in tranche 12 (F38 confirmed live), and the strongSwan IKEv2 PSK negotiation/traffic leg passed there (P6-13a, F40 confirmed live; single-VM netns scope). |
| Docker / ntopng | host-provided, opt-in (`edge_docker` / `edge_ntop`, default off) | Host | Applications subsystem: the agent manages container lifecycle and tap wiring; it does not install PF_RING/ntopng itself. Real Docker/ntopng startup is a real-host confirmation item. |

## Control plane × data plane

Control plane = who owns routing configuration; data plane = who
forwards. `cradle` requires zebra-rs (zebra-rs spawns the engine and
tees its routes into it); every other combination is selectable, and
changing the selection forces a full sync. The design record is
[architecture.md](architecture.md) §6 and
[edge/phase5/phase5-design.md](edge/phase5/phase5-design.md) §12.

**Each cell is its own claim (patch 83).** A verification result
moves only the cell (and feature row) whose register sub-entry
passed: kernel-plane traffic passing does not verify the
VPP+DPDK cell, VPP+AF-XDP passing (including over veth in the
single-VM variant) does not verify VPP+DPDK, and FRR passing
does not verify zebra-rs, or vice versa. No combination is
"verified" by another combination's evidence, and the
data-plane claim as a whole is production-verified only when
every required sub-entry in
[open-items.md](open-items.md) ED-02/ML-01 has passed. The one
N/A cell (FRR × cradle) is not a gap to be closed by evidence:
cradle requires zebra-rs by construction.

|  | VPP+DPDK (default) | VPP+AF_XDP | VPP+DPDK/af-packet WAN (hybrid, ED-18a) | kernel | cradle |
|---|---|---|---|---|---|
| **FRR** (default) | The original-compatible base. Edge Ansible convergence verified live on the VM (P6-01a, second run idempotent) and DPDK vfio binding + reboot persistence proven on virtio NICs except the lab link criterion (P6-02a partial). **Forwarding under traffic not verified — the DPDK traffic legs need a multi-VM or hardware topology (ED-02a.3).** | Same plan as DPDK; only NIC attachment differs. Convergence verified live (P6-01c), and forwarding/NAT/firewall (P6-03b), IPv6 (P6-04b) and the ported VXLAN tunnel (P6-05b) verified under traffic in the single-VM netns variant (veth medium, tranches 5-7). LAN-NAT 1:1 verified under traffic in tranche 10 (P6-06b: F33 redesign confirmed live incl. FRR dummy-route/linux-cp parts, identity mapping, F26 arc single-entry on re-attach), the QoS subset leg is verified under traffic in tranche 14 (P6-07b PASS after F36 mechanism 2, F41 and F43: DSCP EF/AF11 on the wire, ECN preserved, bad checksum 0, skip-17 classify hits, policing distinction, arc order sv-reassembly -> policer-classify -> dscp-mark -> nat-pre read back, retract/re-apply clean; reverse NAT44 inbound-initiated ICMP loss recorded outside the pass criteria; VLAN-tagged interfaces a known limitation), and the VPP ikev2 leg is verified under traffic in tranche 15 (P6-13e PASS after F39, F42, F44 and F45: SA up, tunnel ping/iperf both directions, ESP encrypt 7,181 / decrypt 81,585, crypto error 0, no ip4-local unknown-protocol increase, gre0 rx rising, 10.100.0.5 resolved, second apply idempotent, retract clean with DIA recovery; single-VM netns scope) (ED-02a.2 complete in this scope, no remaining legs). FRR topical leg tranche 18 (single-VM netns scope): P6-11b PASS on that evidence under the 2026-12-21 maintainer decision (F47/F48 fixes confirmed live -- VPP interface/tap MTU 1500 matching the saved value with no manual correction, OSPF Full/DR, BGP Established, ttl-1 diverted counter rising, ip4-icmp-error unchanged, routes in kernel + VPP FIB, forward client ping/iperf 529 Mbit/s, idempotent second apply, clean retract, DIA recovery; reverse-initiated ping dropped at NAT44 out2in `no translation` under explicit `wanNatEnabled=True` accepted as original NAT semantics, N/A for the leg -- routed-WAN bidirectional initiation is `wanNatEnabled=false` or explicit inbound rules, optional confirmation leg may ride a later tranche), P6-11d PASS (ACL `deny any` bodies retained, no new NO_MATCH journal), trace P6-16a PASS on that evidence under ping-rate acceptance (2026-12-21 decision after F49 probe: no-traffic `traces:[]` confirmed, ping-traffic real rows and disarm; iperf high-rate capture absent in verb and manual vppctl alike is VPP AF-XDP-input capture behaviour, not a verb defect, high-rate capture not guaranteed); ED-02d.2/ED-14b, ED-02e and AG-09a.1 pass in this scope. Multilink core legs tranche 20 (single-VM netns scope): FAIL as F52 -- policy installed, matched/applied counters and label hits moving in priority/swap order, but steered traffic blackholed out of neither WAN, carrier-down failover absent, plain DIA healthy, retract restoring traffic; F52 fixed in code in patch 167. Tranche 21 re-verify: PASS -- neighbor-unresolved ml-on without re-apply, bidirectional ping, priority/swap hits with peer-captured egress, iperf about 315/364 Mbit/s, no ip4-arp resolved signature, F54 deletion refusal PASS, clean retract/DIA recovery; carrier-down observed only, failover absent pre-patches-172/173 (host-carrier feed implemented there, timed leg pending tranche 22); ED-02b.2/ML-01a closure not claimed (carrier timed, quality/IPv6/override/load-balancing, kernel legs remain). Tranche 22: carrier timed leg P6-09b PASS (1.03 s interruption, 4 lost, failback about 3 s, host-carrier feed confirmed live); ED-02b.2/ML-01a closure still not claimed (quality re-selection, IPv6, override, load-balancing, kernel legs remain for tranche 23). Tranche 23: quality re-selection PASS (about 15 s to WAN-B under netem delay400, about 30 s back), load-balancing PASS (both labels took hits under iperf3 -P 8), per-policy override PASS (only the tightened policy moved), IPv6 multilink FAIL as F57 (policy6 matched 113,920 / applied 0 / fallback 113,920, plain routing only; no gateway6 in the original, v6 next-hop source a maintainer design decision, patch 178 names unsteerable rules without adding steering), kernel multilink FAIL as F58/F59 (below); ED-02b.2/ML-01a and ED-02b.1 not closed. VPP-restart leg tranche 20: PARTIAL (F51 gone, first apply 502ed on F53). Tranche 21: PARTIAL as F55 -- F51/F53 gone, watchdog converged in about 38 s with traffic restored, first apply 502ed at the backend's fixed 10 s job timeout (2/2, configVersion not advanced); F55 fixed in code in patch 171, re-verify pending tranche 22. Tranche 22: PARTIAL as F56 -- F51/F53/F55 confirmed gone (first apply 36.0 s to a named answer), 502 on the F44 linux-cp readback, watchdog restore and second apply converged at once; F56 fixed in code in patch 175, re-verify pending tranche 23. Tranche 23: PARTIAL, F56 continued -- both patch-175 re-asserts fired and the routes never landed (502 after 35.8 s, configVersion unchanged), a later apply answered 200 and traffic recovered; root cause proven (lcp-sync re-assert before the linux-cp pairs exist, tap address sync missing), fixed in code in patch 177, live re-verify pending tranche 24. | Implemented (patches 101-105): LAN DPDK, WAN kernel-owned af-packet, HTB tree on the physical WAN netdev. Plane identity, Ansible rendering/refusals, name resolution, pre-flight, HTB rendering, retraction and watchdog are fixture-verified; **no live run recorded — shaping under traffic, retraction/persistence and performance are not verified (ED-18a.3-a.5, runbook P6-22).** Not an ED-02 variant leg (decision D7); its legs live under ED-18. | Convergence verified live (P6-01b, incl. plane exclusivity), and forwarding/NAT/firewall (P6-03c), IPv6 (P6-04c) and VXLAN + GRE+xfrm tunnels (P6-05c/d) verified under traffic through the management workflow in the single-VM netns variant (tranche 3). LAN-NAT 1:1 verified under traffic in tranche 9 with the same saved rule as the AF-XDP leg (P6-06c, patch-126 unified shape, F30 fix confirmed), the tc HTB QoS leg verified under traffic in tranche 10 (P6-07c: EF/AF11 marking, ECN preserved, checksums clean) with the reverse-policer distinction verified in tranche 11 (F37: low ~21.8 vs high ~54.3 Mbit/s, EF 0xb8, AF11 0x28, bad cksum 0, no P6-07c regression), and the strongSwan IKEv2 PSK leg verified under traffic in tranche 12 (P6-13a PASS: SA/CHILD established, bidirectional tunnel ping, ESP counters rising, clean retract; F38/F40 confirmed live; the certificate form P6-13b ran PARTIAL in tranche 19 (generation/storage/secrecy proven live, negotiation failed on the F50 identity form) and PASSed in tranche 20 (F50 fix in patch 164 confirmed live: mirrored CN= identities, bidirectional tunnel ping/iperf, ESP counters rising, clean retract) — ED-02a.1's single-VM remainder closed) (ED-02a.1 partial on the multi-VM VPP-to-VPP certificate negotiation and full redistribution proof; kernel-to-VPP certificate tunnels remain a recorded limitation). FRR topical leg tranche 17 (single-VM netns scope): P6-11a PASS (interface-OSPF only, G1 confirmed; OSPF Full/DR, BGP Established, prefix exchange, `sendCommunity` both forms G2 confirmed, redistribution peer visibility via the complementary leg with the gateway-is-the-peer caveat, live `get-bgp-status`, convergence without FRR restart), P6-11d skeleton/generated-name retention confirmed (ACL bodies absent); ED-02d.1/ED-14a pass in this scope. | Not supported — cradle requires zebra-rs. |
| **zebra-rs** | Rendering verified; linux-cp carries zebra-rs's kernel routes into VPP as it does FRR's. Whether nexthop-object / seg6 routes survive linux-cp conversion is unverified (ED-09). | Rendering verified; same linux-cp caveat. | Selectable with zebra-rs by the same plane classification; the hybrid fixture evidence above is the claim, with the same linux-cp caveat and no live run recorded (ED-18a.3-a.5). | Rendering verified. Live zebra-rs verification to date covers a static route applied and read back; OSPF/BGP/policy YAML readback is outstanding (ED-04). | Verb wiring implemented (native bridge via the zebra-rs document; tunnels/firewall/NAT as the disclosed kernel hybrid). Multilink steering is implemented in the zebra-rs static-route injection form (ED-08, patch 98); its live leg ED-02b.4 is required and planned for tranche 35. Live cradle runs are recorded through tranche 34 (bridge/SVI/transit/ND/DIA proven; the ED-02a.4 topical set as a whole remains). |

Feature form by data plane, where it differs. The "VPP planes"
column describes the shared VPP form; verification of that form
is still per attachment (AF-XDP, DPDK and the hybrid are
separate claims), so a feature verified on one VPP attachment
is recorded as such and does not upgrade the others:

| Feature | VPP planes | VPP+DPDK/af-packet WAN (hybrid) | kernel | cradle |
|---|---|---|---|---|
| Multilink | Full form: `reflexion-fwabf` plugin, per-packet selection, IPv4 + IPv6 (extension), per-policy quality overrides (extension). Control plane verified live; traffic FAILed tranche 20 as F52 and PASSed the AF-XDP core re-verify in tranche 21 (F52 fixed live, priority/swap egress captured at the peer); carrier-down failover was absent then, is implemented in patches 172-173, and PASSed its timed leg in tranche 22 (P6-09b: 1.03 s interruption, 4 lost, failback about 3 s), Tranche 23 PASSed quality re-selection (about 15 s to WAN-B, about 30 s back), load-balancing (both labels) and the per-policy override, and FAILed IPv6 multilink as F57 (policy6 all fallback, plain routing only; no gateway6 in the original, v6 next-hop source a maintainer design decision; patch 178 names unsteerable rules, no steering added), so ML-01a is still not passed (IPv6 steering remains). CLI transport cannot create ACLs or reset stats on the pinned VPP build — the binary API is the full path (ML-06, kept open by maintainer decision). | As the VPP planes (steering stays in the plugin; HTB queueing delay on a shaped WAN is what the quality monitor observes). Implemented; traffic not verified (ED-18a.3). | Route-level steering through agent-owned `ip rule`s/tables, same eligibility engine; load balancing is ECMP flow hashing (disclosed semantic difference); wan-rx attach not expressible, counted in plan notes. Tranche 23 kernel leg FAILed as F58/F59 (first apply 502 on the absent steering table; ECMP table argv position; priority/swap/quality worked with the table pre-created; carrier timed unmeasured); fixed in code in patch 179; tranche 24 then PASSed kernel priority/swap, load-balancing ECMP, IPv6 steering and carrier timed failover, but kernel quality re-selection has no post-fix formal pass (it worked in the tranche-23 leg that FAILed overall) and the IPv4 absent-table condition was not reproduced, so ED-02b.1 is not closed (closure audit, patch 218). | Zebra-rs static-route injection form (ED-08, patch 98): cradle's eBPF pipeline does not consult kernel policy rules, so selections become zebra-rs static routes; load balancing is ECMP, wan-rx a counted degradation. Tranche 35: B1 core, B2 quality, B3 carrier and B5 ECMP PASS; B4 IPv6 PARTIAL (priority leg unproven, lab peer address loss); B6 tunnel egress blocked. ED-02b.4 not closed. |
| QoS | Classification, DSCP marking, inbound policing applied; outbound hierarchical scheduling counted and disclosed, not applied (no upstream HQoS; re-port examined and declined). Egress scheduling via a kernel tc hop is the hybrid plane in the next column (ED-18a), not this form. | Classification/DSCP marking/inbound policing in VPP as the VPP planes, plus the tc HTB egress tree rendered on the physical WAN netdev keyed on VPP's DSCP marks — scheduling rows applied, not counted as dropped. Implemented and fixture-verified; live shaping (class counters, realtime limit, borrowing, tunnel outer-header marking) not verified (ED-18a.3). Offloads stay on by decision D4, so HTB accounting is distorted under GSO (user guide section 2.1.1). | tc HTB egress tree with DSCP classification — the designated HQoS equivalent. | tc HTB rendered as kernel; tranche 35 A5 FAIL (F79): caps effective, DSCP marking and reverse-policer distinction absent -- disclosed-acceptance frame, not parity. |
| IKEv2 | VPP ikev2 plugin; proposals render in the pinned CLI syntax with explicit key size (F39 syntax/key size and IKE/CHILD negotiation verified live in tranche 12, P6-13e; ESP tunnel traffic verified under traffic in tranche 15, P6-13e PASS in the single-VM netns scope: tunnel ping/iperf both directions, ESP encrypt 7,181 / decrypt 81,585, crypto error 0, no ip4-local unknown-protocol increase, clean retract, second apply idempotent -- the F45 protected-GRE fix confirmed live; the DPDK attachment form P6-13d is not run); replay window set to 512 (the original's 448 is not a power of two; upstream replay check is always on). IKE SA lifetime has no upstream concept (peer-driven) and PFS cannot be initiator-enforced — recorded residual limitations. Certificate files are provisioned by the applier. Certificate provisioning is implemented original-faithfully (patches 161-163; P6-13b PARTIAL in tranche 19 -- generation/storage/secrecy/local-key/retract proven live, negotiation F50 -- and kernel PASS in tranche 20, F50 confirmed live): on-device RSA-4096 self-signed generation (openssl CLI, CN=machineId, 360 days, key never off-device), backend store/redistribute/30-day rotation; full redistribution proof awaits both-ends management and VPP-to-VPP certificate negotiation is multi-VM. F50 (patch 164, tranche-19 finding, kernel form confirmed live in tranche 20): strongSwan certificate remote.id renders CN=<machineId> (the CN-only certificate carries no SAN; the original openssl form is kept), VPP renders both ids tunnel-qualified fqdn as the original did; kernel-to-VPP certificate tunnels remain a recorded limitation (qualified FQDN without CERT payload versus CN= expectation). | As the VPP planes (VPP ikev2 plugin); tunnel outer-header DSCP marking for scheduling is ED-18a.3, unverified per tunnel form. | strongSwan via swanctl rendering, including local.certs for the on-device-generated certificate (P6-13b PARTIAL in tranche 19, kernel PASS in tranche 20 with the F50 fix in patch 164 confirmed live; ED-02a.1 partial on the multi-VM remainder). No DPD parameter exists in the model, so strongSwan's default governs; removed connection definitions stay in charon until it restarts (swanctl has no unload). | strongSwan form rendered as kernel, but tranche 35 A7 FAIL (F78): IKE never egressed the WAN (charon/fwd-VRF separation), plaintext egressed; not established on cradle. |
| LAN NAT 1:1 | reflexion's own `vpp-plugin-lannat`, semantics reproduced; translation proven under traffic on AF-XDP in tranche 8, but the leg failed in tranche 9 because the advertisement's Null0 static synced via linux-cp as a FIB drop and inbound initiation died at NAT44 out2in (F33, code-fixed in patches 130/133; live re-validation pending). | As the VPP planes; traffic unverified. | nftables; verified under traffic in the single-VM netns variant in tranche 9 with the unified saved shape shared with the AF-XDP leg (P6-06c). | nftables rendered (kernel hybrid) but tranche 35 A4 FAIL (F76): cradle eBPF forwarding bypasses netfilter, so 1:1 translation is not enforced; not parity. |
| Firewall / tunnel / masquerade | VPP ACL / NAT44 and VPP tunnel forms. | As the VPP planes. | nftables and kernel tunnel devices, verified under traffic (kernel legs). | Tranche 35: A1 firewall deny and masquerade FAIL (F76, nftables bypassed by eBPF forwarding), A3 tunnel FAIL (F77, plaintext egress). Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push. Masquerade alone stays disclosed-and-watched, not enforced. |
| SRv6 | No verb renders SRv6 on any plane (the verb set carries no locator/SID fields); linux-cp conversion range unverified (ED-09). | As the VPP planes. | — | zebra-rs is SRv6-native, but no flexiWAN verb maps to it. |

Tranche 36 cradle judgement: Tranche 36 (2026-12-27, F76-F78 bridge-punt probe; a probe tranche -- manual establishment is method proof only, not a product pass) ran: leg 0 guard/F81 established (masquerade alone applies with its disclosure note matching reality; firewall deny / LAN-NAT / tunnel / IKEv2 refused by name with HTTP 502, configVersion unchanged, no partial apply, DIA kept); F76 PARTIAL -- bridge core established (manual tcx punt of routed-port-destination IPv4 ahead of cradle_tc made masquerade and LAN-NAT work in both directions, fragment/ICMP-error, priority/swap steering and bridge regression established, no plaintext or untranslated egress in the relevant captures), but firewall deny in the product rendering did not work: under the fwd VRF the nftables forward hook sees IN=fwd rather than the physical ingress name, so the iifname rendering must be corrected (F76 sub-mechanism, no new finding number); load-balancing did not distribute (single-nexthop kernel table, egress WAN-B only; disclosed, not established); with punt combined DSCP marking reached the wire (EF) while reverse-policer distinction remained absent (F79 remainder), HTB caps stayed effective; transition leak-window quantification was not run (disclosed). F77 not established: tunnel decapsulation is consumed at the XDP stage (cradle_xdp) and never reaches the TC punt, and enslavement / static-neighbour / port / GRE forms all failed to carry traffic. F78 PARTIAL: charon started in the fwd VRF established the SA and re-established after restart, but inner traffic failed (F77-dependent) and peer-origin initiate did not establish; fail-closed held (no plaintext egress). No new findings. VM cleanup done, configVersion 1388, all interfaces unassigned, AF-XDP restored, no residue. No closure is claimed; 21 parents unchanged, and the guard is not lifted. Concurrent product work (separate owner) implements the F76 punt extension A -- routed-port-destination IPv4 punted to the kernel via reflexion_punt, with the nftables forward/input/classify iifname rendering corrected to work under the fwd VRF -- but guard lifting waits for that implementation plus a passing re-verification; the tunnel/IKEv2 guards stay. F77/F78 remain a next-stage decision (D probe, disabling eBPF on routed ports, or formalising the restriction), undecided here. The cradle column above stays as judged in tranche 35 until the F76 implementation and re-verification pass; masquerade alone remains disclosed-and-watched, not enforced.

Tranche 37 cradle judgement: Tranche 37 (2026-12-27, F76 punt re-verification; the guard was temporarily lifted only in a verification build, the product build guard intact) ran all legs: leg 0 guard PASS (deny outbound/inbound, port-forward, LAN-NAT, tunnel none and IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept); leg 1 masquerade PASS; leg 2 punt direct proof PASS (tcx order reflexion_punt before cradle_tc, routed_macs, run_cnt rising); leg 3 QoS PASS (HTB caps effective, DSCP EF on the wire; reverse-policer distinction appeared and is recorded only, with no upgrade of F79); leg 4 steering PASS after a lab-shape supplement (priority/swap), load-balancing single-egress only as a disclosed remainder; leg 5 bridge PASS; leg 6 transition/restart PASS; leg 7 transition leak window: leak present, no pass claimed (1,044 packets in 10 clusters of about 0.19-0.24 s each, all untranslated, steady-state deny effective, mechanism undetermined); leg 8a deny PASS, 8b LAN-NAT 1:1 PASS, 8c inbound deny-all PASS, 8d port-forward FAIL (new F82), 8e deny+LAN-NAT PASS. F82: backend syncgen flattened `classification.destination.ipProtoPort`'s contents into `destination` while the agent reads `destination.ipProtoPort.interface`, so port-forward (and nat1to1 in the same shape) in the saved shape always failed apply on every plane; fixed in patch 225, live re-verification pending, no pass claimed. VM cleanup done, configVersion 1482, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay); the transition leak-window mechanism and the guard-lifting decision are the next stage. The cradle column above stays as judged until the F82 live re-verification and the guard-lifting decision; masquerade alone remains disclosed-and-watched, not enforced.
Tranche 38 cradle judgement: Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.
Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); leg 1 leak-window re-quantification PASS (deny-target UDP 500 pps plus masquerade 500 pps across 12 rebuild applies: 0 untranslated leak packets, 39,924 masquerade captures all translated, no LAN source, nft sampler 4,512 samples with the table never absent -- patch 227 closed the window live); leg 2 AF-XDP ACL withdrawal: withdrawal PASS (port-forward / nat1to1 / edgeAccess withdrawal applies all 200, no ACL residue, traffic refused after withdrawal -- F83 resolved live; edgeAccess other-WAN reachability 607 Mbit/s recorded as the same semantics observation, not mixed into the judgement), outbound policy withdrawal 200 with no residue but deny enforcement itself failed, so the leg is PARTIAL (new F85); leg 3 regression PARTIAL (cradle verification-build deny / LAN-NAT / port-forward / nat1to1 and kernel port-forward / nat1to1 PASS with no untranslated egress; bridge member L2 v4 and transit v4 blackholed on the unassigned-to-bridge transition, new F84; multilink steering with wanNatEnabled egressed untranslated with the LAN source and replies undelivered, new F86, while wanNat off passed); leg 4 multilink rules-to-empty probe clean (apply 200, no ml ACL residue, ping recovered). F84: entering a cradle bridge from the WAN-B unassigned (link DOWN) state left cradle_tc/cradle_egress/XDP attached to the bridge member and blackholed member L2 v4 and transit v4 (ARP resolved, v6/SVI fine, apply 200); entering from an assigned state worked, and a zebra-rs restart plus apply recovered -- convergence depended on transition history; fixed in patch 231 (bridge members render ebpf disabled), live re-verification pending. F85: the VPP outbound deny ACL was created but not applied to the LAN (deny-target iperf passed at 489 Mbit/s): applying fw-default-allow after the rule ACL replaced the interface input ACL list; fixed in patch 230 (one chain ACL per interface, inbound likewise), live re-verification pending. F86: AF-XDP multilink steering combined with wanNatEnabled egressed steered packets untranslated (LAN source on the wire, replies undelivered, apply 200, no disclosure note) because the steered packet leaves the feature arc by DPO imposition ahead of NAT44 in2out; fixed in patch 232 (NAT44 output-feature translation plus fwabf arc-order pin), live re-verification pending. Guard-lifting material is in place (leak window zero, F83 resolved, cradle steady-state deny/LAN-NAT/port-forward/nat1to1 enforced and withdrawn cleanly in the verification build), but the guard is not lifted: guard lifting and the edgeAccess other-WAN semantics remain maintainer decisions, undecided here, and whether F84 joins that bundle is part of the same decision; the tunnel/IKEv2 guards stay. VM cleanup done, configVersion 1775, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.
Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
Tranche 46 on the KVM lab (2027-01-01, patches 248-249 arrival and touched-file blob match confirmed at origin/main afa84f4; a KVM lab, not a substitute for tranche 45 proper on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM) ran legs 0-5 exactly as judged, no upgrades: leg 0 LAN-NAT alone with the peer return route asserted PASS, F91 resolved live (apply/re-apply/withdrawal/re-apply all 200, identity mapping with the loopback-rx FIB forwarding, ping 5/5 both ways including inbound to the mapped address, iperf about 1.67 Gbit/s outbound and 2.22 Gbit/s inbound, translated egress captured, no LAN-source leak; wanNat=false and a non-overlapping mapped prefix also passed, no residue after withdrawal); leg 1 LAN-NAT with multilink FAIL (priority and swap applies 200, translated egress and the reply captured at the peer, but ping 0/5 and iperf unreachable both ways, the reply re-egressing the WAN with the LAN destination unchanged; the isolation probe reproduced it with the multilink policy alone, wanNat=false and no LAN-NAT, so it is neither F91 nor F88, the latter remaining a separate observation in the multilink + wanNat shape); leg 2 nat1to1 regression and overlap shape PARTIAL (nat1to1 with wanNat inbound/outbound ping 5/5 and iperf established, withdrawal behaviour correct, so the F90 identity suppression is unbroken; the overlapping LAN-NAT + nat1to1 shape keeps nat1 inbound working but the nat1 inbound ACL deny-all tail drops the LAN-NAT reply, a combined-semantics remainder for the maintainer, not numbered); leg 3 QoS policing distinction and EF PASS (EF marking tos 0xb8 observed on the wire, reverse iperf 9.78 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward about 1.60 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer_input -2 recurrence, no residue after withdrawal); leg 4 cradle guard PASS (tunnel VXLAN and IKEv2 shapes refused by name with the F77/F78 fail-closed messages, configVersion unchanged, no plaintext or LAN-source egress; the other five guard shapes likewise named 502; separately observed, not numbered: cradle DIA apply answers 502 on the IPv6 static route whose destination renders empty, and unassigned-interface residual XDP continues outside the pass bar); leg 5 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL or mapped-FIB residue, AF-XDP restored, management intact, final configVersion 72, no secret material). The leg 1 mechanism is numbered F92 (product defect, proven from the code and a failing probe: nothing recorded the WAN category in the multilink interface inventory -- classify_interface had no caller and lcp-create/link-line defaults classified every WAN as LAN -- so a lan-rx policy attached on WAN ingress and re-steered replies matching the classification prefix back out the WAN; the kernel form's unrestricted to-prefix ip rule shared the mechanism, the cradle static-route form does not); patch 250 classifies physical interfaces from the plan's typed records and restricts kernel steering rules per ingress interface, live re-verification pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.

## Verification boundary

Three levels, kept separate everywhere in this project:

- **Development environment (sandbox)**: unit/contract/fixture
  tests for every crate, translator plan shapes, plugin builds and
  live control-plane exercise against extracted VPP 26.06 and the
  pinned 27.02 daily (binary-API round-trips, full-sync/no-op/revoke
  cycles, counters at zero), FRR syntax acceptance (`vtysh -C`),
  zebra-rs static-route apply + readback in a container, live
  agent↔Node-backend interop. The sandbox has no `cap_net_admin` /
  tap / DPDK access, so nothing that needs real forwarding can be
  verified there — that limit is the reason for the next two levels,
  not an oversight.
- **Maintainer's VM** (VirtualBox, Ubuntu 26.04, from 2026-12-05):
  Edge Ansible convergence for the DPDK, kernel and AF-XDP
  selections (each idempotent on re-run), pinned VPP + FRR
  running, backend + PostgreSQL + agent registration and apply,
  live device-token rotation, and — in the single-VM netns
  variant (runbook section 12: clients/peer as namespaces, veth
  lab interfaces, FRR control plane, management workflow) —
  forwarding/NAT/firewall, IPv6 and tunnel traffic on the kernel
  plane (tranche 3) and the VPP+AF-XDP plane (tranches 5-7),
  kernel LAN-NAT 1:1 traffic (tranche 9, unified saved
  shape), the AF-XDP/kernel plane switch both ways
  without state surgery (tranche 9), AF-XDP LAN-NAT 1:1
  and kernel tc HTB QoS traffic (tranche 10) and its reverse
  policer (tranche 11, F37), and the strongSwan IKEv2 PSK leg
  (tranche 12, P6-13a PASS, F38/F40 confirmed live), AF-XDP
  QoS marking/policing under traffic (tranche 14, P6-07b
  PASS, F43 confirmed fixed: DSCP EF/AF11 on the wire, ECN
  preserved, policing distinction, arc order read back,
  retract/re-apply clean), and the VPP ikev2 tunnel leg
  (tranche 15, P6-13e PASS, F45 confirmed fixed live:
  tunnel ping/iperf both directions, ESP encrypt
  7,181 / decrypt 81,585, crypto error 0, no ip4-local
  unknown-protocol increase, gre0 rx rising, peer
  resolved, second apply idempotent, retract clean with
  DIA recovery), and the FRR topical set (tranche 17
  P6-11a kernel PASS; tranche 18: P6-11b AF-XDP PASS on
  that evidence (F47/F48 confirmed fixed live;
  reverse-initiated ping under explicit `wanNatEnabled=True`
  accepted as original NAT semantics, N/A, maintainer
  decision 2026-12-21), P6-11d PASS, trace P6-16a PASS
  under ping-rate acceptance after the F49 probe
  (2026-12-21; high-rate AF-XDP capture not guaranteed)),
  the strongSwan IKEv2 certificate leg (tranche 20,
  P6-13b kernel PASS, F50 confirmed live; ED-02a.1's
  single-VM remainder closed), the AF-XDP multilink core
  legs as a FAIL in tranche 20 (F52) and a PASS on
  re-verify in tranche 21 (F52/F54 confirmed fixed live;
  carrier-down observed absent pre-patches-172/173;
  ED-02b.2/ML-01a closure not claimed) and the
  carrier timed leg PASS in tranche 22 (P6-09b: 1.03 s
  interruption, 4 lost, failback about 3 s;
  ED-02b.2/ML-01a closure still not claimed), the
  quality re-selection, load-balancing and override
  legs PASS in tranche 23 with IPv6 multilink FAIL
  as F57 (policy6 all fallback, plain routing only)
  and the kernel multilink leg FAIL as F58/F59
  (first apply absent table, ECMP argv; fixed in
  code in patch 179, live pending; carrier timed
  unmeasured; ED-02b.2/ML-01a and ED-02b.1 not
  closed) and the
  VPP-restart leg as PARTIAL in tranches 20 (F53), 21
  (F55: converged in about 38 s, first apply 502ed at the
  backend 10 s job timeout; fixed in code in patch 171)
  and 22 (F56: F51/F53/F55 gone, first apply 36.0 s to a
  named 502 on the F44 linux-cp readback, watchdog
  restore and second apply converged at once; fixed in
  code in patch 175, re-verify pending tranche 23)
  and 23 (F56 continued: both patch-175 re-asserts
  fired, routes never landed, 502 after 35.8 s,
  configVersion unchanged, later apply 200 and
  traffic recovered; root cause proven -- lcp-sync
  before the pairs exist, tap address sync missing
  -- fixed in code in patch 177, live re-verify
  pending tranche 24; tranche 24 then PASSed it:
  200 in 5.1 s, configVersion 773 to 774, insurance
  not fired, gateway6-less shape), and tranche 24
  PASSed kernel multilink with carrier timed
  failover (1 lost, 0.42 s, failback; F58 absent-v4-
  table condition not reproduced, v6 absent-table
  first apply 200) and kernel IPv6 steering, while
  AF-XDP IPv6 FAILed as F60 (every gateway6 apply
  502; derived `::/0` loses to the host RA default);
  F60 is fixed in code by the WAN default-route
  candidate model; tranche 25 PASSed the AF-XDP
  static-candidate core (metric order/swap, ECMP,
  link-local gateway6, host main default unchanged)
  and left carrier/monitor/restart/retract PARTIAL
  (F61), kernel PARTIAL (F62), cradle FAIL (F63),
  operator/Tunnel/learned PARTIAL (F64 candidate,
  tunnel non-recursion not run) and plane switch
  PARTIAL; tranche 26 confirmed F61-F63, tranche 27
  PASSed F65/F67 and left F66 PARTIAL (F68), and
  tranche 28 FAILed cold-state ND again (F68
  continued) and exposed F69, live re-validation
  (tranche 33: leg 1 F74 PARTIAL, transit core established live -- SVI echo and client1/client2 transit IPv4/IPv6 both directions all 5/5, also after retract/re-apply, iperf about 338 Mbit/s IPv4 / 296 Mbit/s IPv6 sender SUM, TTL/hop-limit decrement across the WAN-A L3 hop, patch 214 datapath effect proven for the transit core -- but one LAN ARP request and one NS flooded to the other bridge member (wan-b), so the 'no LAN ARP/NS leak' criterion is unmet; leg 2 MLD PARTIAL/unproven, no kernel-generated report captured in the widened join/query/delayed window, crafted report LAN-only as supplement only; leg 3 RA PARTIAL/unproven, no RA daemon present in the shape, RS captured on the LAN with no RA response and no WAN escape; leg 4 direct-.deb fallback not run, apt candidate matched the pin so the fallback path was not exercised; leg 5 F75 VLAN recorded limitation only, no re-validation leg; VM cleanup done, configVersion 1129; the flood copy is assessed, near-conclusively, as post-punt kernel-bridge flooding -- cradle XDP does not flood plain-bridge BUM (pinned disassembly) and TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain -- and BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the no-leak criterion cannot be met under switch semantics and member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and the tranche-33 host-originated non-leak not reproduced (host-originated BUM reached both members in tranche 34); F75 remains a recorded limitation only, fix not started, decision at VLAN implementation time); ED-02b.2/ML-01a
  and ED-02b.1 not closed, 21 parents unchanged,
  plus DPDK vfio binding and reboot persistence on virtio NICs
  (link criterion unmet in the lab). This is a VM/veth medium:
  it proves the management workflow and the forwarding paths,
  not physical-NIC behaviour, DPDK forwarding, or performance.
- **Awaiting a multi-VM topology / real hardware (Phase 6
  remainder)**: DPDK forwarding/NAT/tunnels under traffic;
  cradle forwarding and steering; multilink forwarding,
  enforcement direction, quality-driven re-selection and
  carrier-down failover on every plane (AF-XDP core
  PASSed tranche 21, its carrier timed leg PASSed
  tranche 22 and quality re-selection, load-balancing
  and override PASSed tranche 23; kernel multilink
  and kernel IPv6 steering PASSed tranche 24; AF-XDP
  IPv6 steering static-candidate core PASSed
  tranche 25 (F60), with cradle cold-state IPv6 (F68)
  FAILing again in tranche 28, re-validation
  (tranche 33: leg 1 F74 PARTIAL, transit core established live -- SVI echo and client1/client2 transit IPv4/IPv6 both directions all 5/5, also after retract/re-apply, iperf about 338 Mbit/s IPv4 / 296 Mbit/s IPv6 sender SUM, TTL/hop-limit decrement across the WAN-A L3 hop, patch 214 datapath effect proven for the transit core -- but one LAN ARP request and one NS flooded to the other bridge member (wan-b), so the 'no LAN ARP/NS leak' criterion is unmet; leg 2 MLD PARTIAL/unproven, no kernel-generated report captured in the widened join/query/delayed window, crafted report LAN-only as supplement only; leg 3 RA PARTIAL/unproven, no RA daemon present in the shape, RS captured on the LAN with no RA response and no WAN escape; leg 4 direct-.deb fallback not run, apt candidate matched the pin so the fallback path was not exercised; leg 5 F75 VLAN recorded limitation only, no re-validation leg; VM cleanup done, configVersion 1129; the flood copy is assessed, near-conclusively, as post-punt kernel-bridge flooding -- cradle XDP does not flood plain-bridge BUM (pinned disassembly) and TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain -- and BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the no-leak criterion cannot be met under switch semantics and member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and the tranche-33 host-originated non-leak not reproduced (host-originated BUM reached both members in tranche 34); F75 remains a recorded limitation only, fix not started, decision at VLAN implementation time));
  VPP-to-VPP
  certificate negotiation and full certificate
  redistribution proof (the ED-02a.1 multi-VM remainder;
  the kernel P6-13b leg passed in tranche 20) and the DPDK-form
  VPP ikev2 leg P6-13d; DPDK
  PMD binding on physical NICs; zebra-rs
  OSPF/BGP/policy readback and the apt-repository install;
  plugin throughput (the single global mutex, ML-04, is
  unmeasured until multilink traffic exists); real
  Docker/ntopng;
  managed-both-ends
  operation; and, for the hybrid plane, live HTB shaping,
  retraction/reboot persistence and target-hardware performance
  (ED-18a.3-a.5, runbook P6-22 — a VM performance number does
  not pass the performance leg). This is ED-02 and its
  sub-entries (kernel / VPP+AF-XDP / VPP+DPDK / cradle, per
  topical set), and it gates any production claim for the data
  plane: the claim moves one sub-entry at a time, never by
  extrapolation from a neighbouring plane.

## Known limitations

The user-facing subset of [open-items.md](open-items.md) (21 open
parent entries; required-variant sub-entries are tracked beneath
each parent there and are not added to the count). Anything not
listed here but open there is process or proposal bookkeeping.

- **No production-verified data plane** (ED-02/ML-01): kernel and
  AF-XDP forwarding/NAT/IPv6/tunnels, LAN-NAT 1:1 on both
  variants, kernel tc HTB QoS (incl. reverse policer), the
  strongSwan IKEv2 PSK and certificate legs, AF-XDP QoS
  marking/policing
  and the VPP ikev2 ESP leg are verified only in the
  single-VM netns variant (tranches 9-27);
  DPDK traffic and cradle IPv6 are unverified
  (cradle IPv4 PASSed tranche 27). See the
  verification boundary above. This is the limitation that
  matters most.
- **WAN default-route candidates: static core
  live-verified, actuation remainder pending**
  (F60/F61-F75, tranches 25-33): gateway/
  gateway6, DHCP/RA/NetworkManager-learned and operator
  defaults compete by metric in the forwarding FIB only;
  the host management default is never taken. Cradle
  renders the winning group only and collapses identical
  link-local nexthops (zebra-rs keys nexthops by address,
  no interface leaf); candidate defaults are not
  redistributed into OSPF/BGP; DHCP/RA acquisition stays
  host-owned (the agent learns the gateway from the host
  main table and re-renders it); a link-monitor verdict
  actuates only where the probe can bind to the WAN host
  netdev; PPPoE derives no candidate (no subsystem).
  Tranches 25-27 PASSed the AF-XDP static-candidate
  core, carrier/monitor actuation, kernel absent-table
  first apply, RA/DHCP learned uptake, Tunnel default
  and plane-switch residue; cradle IPv4 traffic PASSed
  in the `fwd` VRF (tranche 27, about 489 Mbit/s) but
  cold-state IPv6 FAILed as F68 in tranche 27 and
  again in tranche 28 (IPv4 PASS, management default
  unchanged): the patch-199 tc flower punt filters
  are rendered but sit behind cradle's tcx ingress
  attach and never see the NS (pref-1 counter flat
  over 12 NS, no WAN escape, no NA; ordering, not
  match condition; bpftool confirmation pending).
  Tranche 28 legs 3-4 were not run (stop condition)
  and it exposed F69 (every apply after the first
  502 on the ingress/clsact teardown name mismatch,
  retract included; fixed in code patch 201).
  Tranche 30 (all legs, after one deployment-scp
  approval-timeout stop and resume): leg 1 F70
  PARTIAL (Invalid handle resolved, recovery
  applies 200 in both cycles, retract cand-off
  502 four times on new F71), kernel QoS
  same-shape PASS (every apply 200), leg 2 A
  tcx-prepend PARTIAL with the core proven
  (order, cold-state ND, no WAN escape, unicast
  unregressed; pin adopt and SVI unproven, strict
  criteria unmet, no B switch), leg 3 cold-state
  ND / same-shape PARTIAL (all shapes 5/5,
  same-shape surfaces proven, retract 502 F71,
  MLD unproven); direct-.deb fallback not run;
  VM cleanup done, configVersion 1031, br1
  residue resolved. F71 (declaration vs nested
  reference confusion) is fixed in code patch
  206, F72 (zebra-rs restart evaporates the
  document/VRF/tcx with no re-convergence path)
  in patch 207 by a zebra watchdog restoring via
  the engine full sync, and F73 (bridge addr6
  never crossed add-switch) in patch 208; the
  kernel bridge rendering gap stays a named
  parity residue. Live re-validation was pending
  tranche 31.
  Tranche 31 (all legs, exactly as judged): leg 1
  F71 PASS (cand-off 200 three times, empty shape
  no fwd VRF residue, routing-only OSPF
  declaration plus nested reference rendered and
  applied 200), leg 2 F72 PASS (zebra-rs restart
  recovered with no manual apply, post-restart
  running-config measured empty {}, agent-restart
  tick path recovered, empty shape no loop), leg 3
  F73 PARTIAL (br1 addr6 rendered and cold-state
  ND NA proven, but SVI echo and bridge traffic
  all 0/5 on new F74), leg 4 A prerequisites
  PARTIAL (predicate contrast re-confirmed, bpffs
  prog pin succeeded so the tranche-30 uniform
  EPERM was not reproduced, cause undetermined
  and the fd-hold premise unchanged, MLD
  unproven, VLAN-local-destination unicast
  unmeasured); direct-.deb fallback not run; VM
  cleanup done, configVersion 1070. F74's
  mechanism is established by the evidence --
  member ingress L2 consumes SVI-destination
  unicast/ARP before local delivery -- and
  patches 210-212 implement the SVI-address
  document rendering and the A tcx punt in code,
  live-unproven, pending tranche 32. ED-02b.1/b.2,
  ML-01a and ED-02a.4/b.4 closure is not claimed;
  21 parents unchanged.
  Tranche 32 (all legs, exactly as judged): leg 1
  F74 PARTIAL (SVI echo IPv4/IPv6 5/5 in both
  rounds, SVI half resolved; bridge transit
  client1 to client2 and reverse and iperf all
  0/5, LAN frames L2-flooded to another bridge
  member instead of L3-forwarded via the WAN, LAN
  ARP/NS also leaking to that member), leg 2 A
  cold-state ND PASS (gateway/client2/reverse
  ping6, IPv4 both directions and the WAN gateway
  all 5/5, no WAN-B escape, iperf about 373 Mbit/s
  IPv4 / 395 Mbit/s IPv6 sender SUM on single-VM
  veth; F68 cold-state ND resolved -- this is the
  F68 leg only, not a cradle-plane or multilink
  pass), leg 3 same-shape PARTIAL (ARP and
  ff02::1/ff02::2 answered, no broadcast/DHCP/
  multicast WAN escape, plain DIA all 5/5, kernel
  QoS HTB with retract/re-apply all 5/5, RS
  captured on the LAN but RA response unproven;
  broadcast ping and 224.0.0.1 drew no answer with
  no responder present, outside the judgement),
  leg 4 MLD unproven (no report captured in the
  join/query windows; one delayed MLDv2 report
  observed during the leg 5 capture, not judged a
  product defect and not an MLD pass), leg 5 VLAN
  FAIL as recorded limitation F75 (tagged ARP/NS
  punted and answered, tagged local-destination
  unicast echo not punted and forwarded out WAN-A,
  0/5), leg 6 restart order PASS (zebra-rs/agent
  restarts in both orders recovered with no manual
  apply, iperf about 456/426 Mbit/s), leg 7
  retract residue PASS (no VRF/br1/punt-or-cradle
  tc/bpffs residue); direct-.deb fallback not run;
  VM cleanup done, configVersion 1106. Patch 214
  then implemented the F74 transit fix in code:
  SVI-MAC destination punt via a local_macs map,
  SVI MACs only collected at runtime, routed-port
  MACs excluded so WAN transit keeps cradle's L3
  stage; VRRP virtual-MAC transit is not covered.
  Tranche 33 then proved the transit core live
  (next paragraph). F75 is a
  recorded limitation only: the manually addressed
  subinterface is absent from the plan local_addrs
  map so the predicate does not pick up its
  unicast, the saved VLAN deviceType stays
  deferred, the fix is not started and the decision
  belongs to VLAN implementation time. ED-02b.1/
  b.2, ML-01a and ED-02a.4/b.4 closure is not
  claimed; no parent closes, 21 parents unchanged.
  Tranche 33 (all legs, exactly as judged): leg 1
  F74 PARTIAL (transit core established live --
  SVI echo and client1/client2 transit IPv4/IPv6
  both directions all 5/5, also after
  retract/re-apply, iperf about 338 Mbit/s IPv4 /
  296 Mbit/s IPv6 sender SUM, TTL/hop-limit
  decrement across the WAN-A L3 hop, patch 214
  datapath effect proven for the transit core --
  but one LAN ARP request and one NS flooded to
  the other bridge member, so the 'no LAN ARP/NS
  leak' criterion is unmet), leg 2 MLD
  PARTIAL/unproven (no kernel-generated report in
  the widened join/query/delayed window; crafted
  report LAN-only, supplement only), leg 3 RA
  PARTIAL/unproven (no RA daemon present; RS
  LAN-captured, no RA response, no WAN escape),
  leg 4 direct-.deb fallback not run (apt
  candidate matched the pin; fallback path not
  exercised), leg 5 F75 VLAN recorded limitation
  only; VM cleanup done, configVersion 1129. The
  flood copy is assessed, near-conclusively, as
  post-punt kernel-bridge flooding (cradle XDP
  does not flood plain-bridge BUM, pinned
  disassembly; TC l2_switch not reached because
  the punt TCX_PASS ends the tcx chain; one
  host-originated BUM non-leak unexplained), and
  BUM flooding to all members is the switch
  semantics shared by the VPP bridge domain,
  cradle L2_MEMBERS and the kernel bridge, so the
  no-leak criterion cannot be met under switch
  semantics; member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made, F74 closed. ED-02b.1/b.2,
  ML-01a and ED-02a.4/b.4 closure is not claimed;
  no parent closes, 21 parents unchanged.
  The direct-.deb fallback was not run. On zebra-rs,
  BGP redistribution renders `connected`, so kernel
  routes are not
  redistributed as in the FRR form (F63).
- **Distribution is tarballs only**: tagged releases publish
  management (backend + frontend bundle) and edge (agent)
  tarballs for `x86_64-unknown-linux-gnu` (glibc 2.39 floor)
  with `SHA256SUMS` and build-provenance attestations, feeding
  the manual and Ansible install routes. No installation media
  or virtual-appliance images yet (OP-07, narrowed), a
  bare-metal path that is provided but not yet validated on
  real hardware (OP-08, narrowed), no device software upgrade mechanism
  (OP-09), and reflexion's own deployment target is undecided
  (OP-01). The release workflow has not yet run on GitHub.
- **VPP is a pinned daily build** until 27.02 is released and the
  pin moves to `fdio/2702` (OP-05).
- **Plane asymmetries** are in the tables above: cradle multilink steering is the zebra-rs
  static-route injection form (ED-08, implemented, live leg ED-02b.4 pending); outbound QoS scheduling on
  `vpp-dpdk`/`vpp-af-xdp` is disclosed, not applied, and on the
  hybrid `vpp-dpdk-afpacket-wan` plane it is implemented but not
  live-verified, with a kernel-path WAN ceiling that is
  unmeasured (ED-18a.3-a.5); the multilink CLI transport cannot
  create ACLs or reset stats on the pinned build (ML-06).
- **LTE/WiFi are kernel-delegated by decision**: the agent carries
  no modem tooling (no ModemManager/QMI/AT, no SIM/APN control);
  `add-lte` is answered with that policy. A NetworkManager channel
  for kernel-owned interfaces is permitted and registered for when a
  concrete need appears (AG-11).
- **Original-behaviour deviations, conscious and recorded**: the
  connection-recovery watchdog is a rollback to the previous applied
  configuration only (no netplan/autosense/reboot rungs); healing is
  an opt-in agent-side engine, not the backend threshold automation
  the original calls AI, and healing state does not appear in the
  connectivity dashboard because the backend's statistics transform
  does not retain it; organisation creation does not reproduce the
  fork's notifications seed; IPv6 multilink and per-policy quality
  overrides are extensions the original does not have.
- **SQLite standalone ceiling**: measured to 500 devices for
  statistics ingest on the development VM, with mixed
  operator-read load saturating between 250 and 500; beyond
  500 is unmeasured and PostgreSQL is the stated route
  ([sqlite-standalone.md](sqlite-standalone.md)).
- **Unverified operational corners**: live captcha with real keys
  (BE-01), Edge Ansible teardown live run (OP-04), aikonlee
  reference Ansible 26.04 full run (OP-03), live device-read
  verbs for VPP packet traces and zebra-rs BGP (AG-09).
