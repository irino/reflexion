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

**Closure rule (patch 83, maintainer instruction 2026-12-13): no
item closes on a subset of its required variants.** Where an item
must pass on more than one data-plane variant (kernel,
VPP+AF-XDP, VPP+DPDK, cradle), control-plane form (FRR,
zebra-rs), or other form (e.g. iOS vs Android, PSK vs
certificate), the item carries lettered sub-entries — one per
required variant, each with its own pass state — and the parent
item closes only when every required sub-entry has passed. A
variant that is genuinely not applicable is listed as **N/A with
its reason**, never silently dropped; an N/A can be created or
removed only by a recorded maintainer decision that also narrows
the corresponding claim (e.g. in `compatibility.md`). Partial
progress is recorded against the sub-entry that passed
("ML-01a passed; ML-01 remains open"), never as parent closure
or as an unqualified narrowing of the parent. Where two forms
are *alternatives* rather than both required (ED-18, OP-01),
the entry says so explicitly: the parent then closes when one
alternative is done **and** the other is recorded as superseded
or N/A by decision — implementing one alternative while leaving
the other's disposition unrecorded does not close it either.

Counting: the headline count counts **parent items once** (21),
because parents are the decision/closure units this register has
always counted and changing the unit would break the count's
history. Sub-entries are pass gates beneath a parent, tracked in
the entry itself; they are not added to the headline, and a
parent with some sub-entries passed is still one open item
until the last required sub-entry passes. Mirrored sub-entries
(ED-04 mirrors ED-02f, ED-14 mirrors ED-02d, ED-05 mirrors
ED-02g, ML-01 overlaps ED-02b) share one evidence run; the
mirror exists so neither parent can be closed from the other's
wording alone.

Counts (2026-12-05; updated 2026-12-12): Backend 1, Frontend 1,
Agent 2, Edge and dataplane 7, Multilink 3, Deployment and
operations 7, Project/process and licensing 0 — 21 open entries,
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
Patch 63 (2026-12-09) closed ED-10 (kernel-family
IKEv2 through strongSwan, plus the VPP-plane IKEv2
certificate provisioning — see the appendix), so Edge
and dataplane drops to 11 and the total to 33.
Patch 64 (2026-12-10) closed ED-11 (application
identification: the classification + marking loop
built inside reflexion's own machinery — upstream
classify policers on the VPP planes, an nftables
classification chain and colour ladder on the
kernel-family planes — see the appendix), so Edge
and dataplane drops to 10 and the total to 32.
Patch 65 (2026-12-10) closed ED-15 (link monitors:
the fork's half-built feature completed on the
reflexion side — translator verbs, a plan-carried
definition/attachment model, a probing runtime
thread and the fork's own reporting shapes — see
the appendix), so Edge and dataplane drops to 9
and the total to 31. Patch 66 (2026-12-10) closed ED-16
(Edge Loopback as an operator-facing feature: the
translator's `loopback:<n>` rendering on every plane
with the original's OSPF advertisement, the api-client
field, and the frontend's add/remove section — see
the appendix), so Edge and dataplane drops to 8
and the total to 30. Patch 67 (2026-12-10) closed ED-17
(AI-based network healing: the original's mechanism
turned out to be backend threshold automation under
a marketing name; reflexion's scoped counterpart is
an opt-in, policy-driven agent-side engine over the
ML-07 / ED-15 signals — see the appendix), so Edge
and dataplane drops to 7 and the total to 29.
Patch 68 (2026-12-10) closed ML-02 (IPv6 multilink,
implemented as a deliberate reflexion extension beyond
the IPv4-only original — the plugin's ip6 path, the
agent's v6 surface and ICMPv6 probing, and kernel
`ip -6` steering — see the appendix), so Multilink
drops to 4 and the total to 28.
Patch 69 (2026-12-10) closed ML-03 (per-policy
quality-requirement overrides, implemented as a reflexion
extension after confirming neither the fork's policy model
nor the original agent carries per-policy numeric
thresholds — partial-profile merge over the class profile
in ml-core, additive plugin API/CLI, agent programming and
kernel steering — see the appendix), so Multilink drops
to 3 and the total to 27.
Patch 70 (2026-12-11) recorded the maintainer's decision to
keep ML-06 open as a visible limitation (docs only; the
count is unchanged). Patch 71 (2026-12-11) closed FE-02
(rich per-field editors for the loosely-typed collections:
golden-master-derived field specs, draft editing that
preserves unmodelled fields verbatim, free-form subtrees as
JSON inside the form, read-only detail where the API has no
write endpoint — see the appendix), so Frontend drops to 2
and the total to 26. Patch 72 (2026-12-11) closed FE-05
(the three management dashboards — network connectivity,
world map, traffic PPS/BPS — over the existing reads only:
device documents and the tunnel list, device `coords` on a
self-contained equirectangular coordinate plot with no tile
service or bundled coastline, and per-device stored
statistics aggregated client-side into inline-SVG charts;
see the appendix), so Frontend drops to 1 and the total
to 25. Patch 73 (2026-12-11) closed PP-07 (release notes and
compatibility matrix: `CHANGELOG.md` with the entry discipline
and the pre-release state recorded factually per component,
`docs/compatibility.md` with the versioning scheme, the
flexiWAN baseline, pinned component versions, the
control-plane × data-plane matrix with per-combination
verification status, and the known-limitations summary —
EN+JA throughout; see the appendix), so Project/process
drops to 1 and the total to 24. Patch 74 (2026-12-11) closed
PP-09 (documentation screenshots: a twelve-screen capture set
of the management frontend and the agent local UI against a
local demo stack with fictional data, at a consistent
1440×900 viewport, in `docs/images/` and referenced from the
user guide EN+JA — see the appendix), so Project/process
drops to 0 and the total to 23. Patch 75 (2026-12-11) fixed
the backend e2e build CI caught (the `machine_id_override`
field from patch 57 had broken the backend test target; the
pre-commit hook now gates dependents of a changed path
dependency) — never an open item, count unchanged. Patch 76
(2026-12-11) closed OP-06 (production token-secret
provisioning: startup refusal of an explicitly configured
placeholder, first-boot generation persisted mode-0600 next
to the database, previous-key rotation slots wired through
the management Ansible — see the appendix), so Deployment
and operations drops to 7 and the total to 22. Patch 77
(2026-12-12) implemented OP-07's download-distribution half
(tag-triggered release tarballs + SHA256SUMS + provenance
attestations, with a dispatch dry run — see the appendix)
and narrowed OP-07 to installation media / virtual-appliance
images, so the count is unchanged at 22. Patch 78 (2026-12-12)
provided OP-08's baremetal desk half (opt-in target checks +
install guide) and narrowed it to the live baremetal run,
count unchanged. Patch 79 (2026-12-12) implemented OP-09's
agent self-upgrade (backend-pinned checksum over the device
channel, launcher health gate with automatic rollback,
compatibility window documented) and narrowed OP-09 to
host-OS upgrade plus the first live upgrade, count unchanged
at 22. Patch 80 (2026-12-12) resolved BE-05: the SQLite
standalone form was load-measured to a stated ceiling
(250 devices comfortable, 500 ingest-only, mixed-load
saturation onset between them — docs/sqlite-standalone.md),
the defects the measurement found were bounded, and the
online-backup/restore procedure was drilled, so Backend
drops to 1 and the total to 21. The management Ansible's
first live run remains OP-03's remainder, not BE-05's.
The item that gates almost everything else on the
edge side was **ED-01** (no generic real PlanTarget), resolved by
patch 39 — what remains on the edge side is its live execution on
the VM, **ED-02**. Patch 83 (2026-12-13) changed no claim and
closed nothing: it audited this register and the Phase 6 runbook
for places where one variant's pass could close or narrow an
item that requires several, and added the closure rule and
per-variant sub-entries below. The count stays 21 parents.
Patch 84 (2026-12-13) fixed Phase 6 tranche-1 finding F1 in
code: management apply now generates the full sync-device
request set from the stored configuration, registration
stores the normalised real inventory, the backend merges the
live `get-device-info` inventory on connect and before apply
(placeholders replaced by the real NICs, operator
configuration preserved), and the kernel-family name book
seeds from the live inventory. Recorded under ED-02 below;
no sub-entry passes and the count stays 21 parents — the
management-workflow legs of P6-01a/b/c, P6-03b/c, P6-04b/c
and P6-05b/c/d are re-runnable in the next tranche, subject
to the remaining findings (F2–F7). Patch 85 (2026-12-13)
then fixed finding F5 in code: full sync is a replacement
that retracts displaced state routing-first, retraction is
idempotent with aggregated failures and recorded retryable
partial state, static-route gateways bind to connected
interfaces, and routes resolving via the management
interface are refused. No sub-entry passes; count stays 21.
Patch 86 (2026-12-13) then fixed findings F3+F4 in code:
the kernel plane now programs `addr6`, carries forwarding
sysctl intent the real target applies with prior-value
record/restore (Edge Ansible owns the persistent
baseline), and generates LAN-subnet masquerade bound to
each NAT-enabled WAN (management-interface NAT refused;
cradle rendering parity with the disclosed nftables
fallback; VPP planes gain the general NAT44 feature and
interface pool address). No sub-entry passes; count stays
21 parents. Patch 87 (2026-12-13) then fixed finding F6 in
code: the reflexion VPP plugins are built into the edge
tarball against the pinned VPP tree with a manifest
recording the build and checksums (an explicit, declared
skip when the packaging environment has no tree — the
GitHub workflow's case, recorded as OP-07f), the Edge
Ansible validates the manifest against its pin before any
install or restart, installs and enables the plugins,
verifies they loaded, and removes them on teardown, and
the agent touches each plugin only when the configuration
uses it, preflighting presence before programming
anything. No sub-entry passes; count stays 21 parents.
Patch 88 (2026-12-13) then fixed finding F2 in code:
DPDK vfio-pci binding is persistent across reboot
(modules-load.d, a convergent reflexion-vfio-bind
oneshot ordered before VPP and Required by it via
drop-in, management-interface and absent-device
refusals naming the device, teardown removing the
persistence before unbinding). That completes the
F1–F6 fix queue; F7 (tunnel statistics) remains.
Patch 90 (2026-12-13) then fixed finding F7 in code,
completing the fix queue: the agent reports real
per-interface (devId-keyed) and per-tunnel
(number-keyed) counter deltas — VPP from
`vppctl show interface`, kernel-family and
kernel-owned devices from sysfs statistics, the plan
naming each counter's device, deltas against a
persisted previous sample, tunnel status/rtt/drop
from fresh quality measurements — the backend
conversion divides deltas by the sample period (the
wire shape; it previously diffed successive raw
entries as if cumulative), retains
healing/wan_monitoring/health in the stored entry,
mirrors healing and router state onto the device
document and tunnel status onto the tunnel document,
and the organization summary counts running devices,
classifies active tunnels the fork's way, and
integrates monthly traffic from stored rates (all
previously fixed at zero/empty); the frontend shows
the classification, a healing column, and tunnel
traffic charts. Verified by agent stats/conversion
tests, backend conversion and contract tests, and the
frontend gate. No sub-entry passes; count stays 21
parents — live re-validation of F1–F7, including the
P6-02a reboot leg and live counter movement, is the
next tranche.
Patch 91 (2026-12-13) fixed tranche-2 pre-run finding F8
in code: tunnel creation now exists through the fork's
apply shape (`POST /api/devices/apply`, `method:
"tunnels"` — site-to-site full-mesh/hub-and-spoke with
path-label pairing and the organization encryption
method, peer tunnels IKEv2 by default), creating the
tunnel documents syncgen consumes and applying every
involved device; `meta.encryptionMethod` and
`routing: "static"` are documented extensions for
plain-peer legs, and the frontend gains a minimal
creation form. Verified by a contract test (peer +
site-to-site creation, dedupe, generated `add-tunnel`).
No sub-entry passes; count stays 21 parents — the
P6-05c/d tunnel legs are now expressible through the
management workflow and await the VM tranche.
Patch 92 (2026-12-13) fixed finding F9 in code: peer +
PSK tunnels generate instead of failing unconditionally
(the fork creates peer tunnels only as IKEv2; the peer
form now uses the device form's stored `tunnelKeys`
shape, generated and persisted at apply when absent,
with the same derived /31, SPIs and
aes-cbc-128/sha-256-128 algorithms, so GRE+xfrm to a
plain peer no longer needs a masquerading deviceB
document — though that form also works via patch 91).
Verified by a syncgen fixture asserting the derived
values for pre-seeded and generated keys. No sub-entry
passes; count stays 21 parents.
Patch 93 (2026-12-13) fixed finding F11 in code:
inventory auto-seeding fills only absent name-book
records and never overwrites a manual one, and lab
veth names bind through the documented
`REFLEXION_INTERFACE_MAP` environment (seeded as manual
records at startup, management-interface targets
refused, malformed values fail startup); the user
guide state table lists `name-book.json` and the
runbook preflight names the map as the seeding path.
Verified by agent tests (manual preservation, veth
seeding + persistence, management refusal). No
sub-entry passes; count stays 21 parents.
Patch 94 (2026-12-13) fixed finding F10 in code, on the
maintainer's instruction: device-token rotation
(`POST /api/devices/{id}/rotate-token`, a deliberate
extra route — the fork has no rotation shape) with
overlap-until-confirmation semantics. The backend
generates a pending token (jti-bearing, so rotations
actually differ), delivers it only over the authenticated
device channel (immediately when connected, on the next
connection when offline), and promotes it when the agent
reconnects with it — that is when the old token stops
working; old-token connections are refused once delivery
is acknowledged, a repeat request reuses the pending
rotation, a delivered-but-unconfirmed rotation re-arms
while offline, and delivery failure leaves the old token
working. The agent persists the new identity atomically
(0600, staged + fsync + rename) before acknowledging and
reconnects with it; the daemon reloads the identity
before every attempt. Device documents no longer carry
`deviceToken`, the generic device update cannot set
credential fields, and the rotation response carries
metadata only. Frontend gains a confirm-first rotate
action; user guide section 5.6 and the runbook evidence
section document the procedure and the explicit overlap
price (a leaked old token stays usable until completion;
unapprove/delete to cut it off at once). Verified by
backend contract tests (offline pending, idempotence,
auth, no token leakage, PUT cannot set credentials),
agent handler/config tests, and an agent e2e covering
connected and offline rotation with old-token refusal.
No sub-entry passes; count stays 21 parents. F8–F11 are
fixed in code; actually rotating the tranche-1-exposed
VM token and the tranche-2 legs await the VM.
Patch 96 (2026-12-13) implemented OP-07f's CI half in
code, on the maintainer's instruction: the release
workflow fetches the pinned VPP .deb set
(`scripts/fetch-pinned-vpp.sh` — pin read from the Edge
Ansible, per-package sha256 verified against the
repository index, extracted without installing, .debs
cached keyed by the pin files) and builds both
reflexion plugins against it, so the edge tarball no
longer carries the declared skip and a pinned daily
that has aged out fails the release loudly. Verified
locally end to end against the real repository (fetch,
plugin build, packaging, manifest `skipped: false` at
the pinned build, SHA256SUMS) plus fixture tests for
the fetch failure modes. OP-07f narrows to the live
half: the first GitHub run (tag or dispatch dry run,
shared with OP-07a) proving the workflow on the runner.
No sub-entry passes; count stays 21 parents.
Patch 97 (2026-12-13) recorded the ED-18a design
(`docs/edge/phase5/ed18-wan-af-packet-tc-design.md`,
EN+JA) on the maintainer's instruction: WAN af-packet +
tc HTB with LAN on DPDK, decision points D1-D9 separated
for the maintainer, sub-entries ED-18a.1-a.5 proposed.
Design only; implementation pending go-ahead. No
sub-entry passes (a.1 is a design record, not a traffic
pass); count stays 21 parents.
Patch 101 (2026-12-13) landed ED-18a implementation
step 1 (design §7.1) on the maintainer's go-ahead:
D1-D3 and D5-D8 decided as recommended, D4 decided
against the recommendation (performance priority —
tso/gso/gro stay enabled, GSO accounting distortion
accepted, choice explicit in the deployment), D9
deferred to the measurement leg; the decision record is
at the end of design §9 (EN+JA). Step 1 is plane
identity (`DataPlane::VppDpdkAfPacketWan`,
`vpp-dpdk-afpacket-wan`) plus the Edge Ansible surface
(interface list, startup rendering, host preparation,
refusals §4.3 items 1-3 and 6, post-start bypass
verification, teardown). QoS HTB rendering is step 3,
so scheduling rows are still counted as dropped and
disclosed in every plan; no sub-entry passes (a.2 needs
steps 1-4) and no live claim is made. Count stays 21
parents.
Patch 102 (2026-12-13) landed ED-18a implementation
step 2 (design §7.2): WAN name resolution through
`af_packet_dump` (dev_id -> physical netdev -> sw_if_index
-> VPP name, never assumed spelling), the interface list
wired into the agent unit
(`REFLEXION_AF_PACKET_WAN_INTERFACES`), and the real-target
pre-flight before partial application — list/configuration
cross-check (§4.3 item 4), listed netdevs present,
admin-up and carrying no global address (item 5),
management exclusion, af-packet interface present in VPP,
qdisc bypass proven disabled, and `tc` answering for each
listed netdev; every failure refuses by name. Step 2 also
corrected step 1's bypass proof: the pinned VPP has no
`show host-interface` command and `af_packet_details`
carries no flags, so the proof reads
`show hardware-interfaces` detail (identity line plus the
enabled-features list, upstream spelling
`qdisc-bpass-enabled`) in both the agent and the Ansible
verify. QoS HTB rendering is still step 3; no sub-entry
passes and no live claim is made. Count stays 21 parents.
Patch 103 (2026-12-13) landed ED-18a implementation
step 3 (design §7.3): QoS HTB rendering. A policy bound
to an af-packet WAN interface renders patch 60's tree
(root 1:1 at TX rate, leaves 1:10-1:14, realtime
rate=ceil=TX x limit%, data rate=TX x weight/sum with
ceil=TX, DSCP-keyed filters, bestEffort default) as
host commands on the physical netdev, with no tc pedit
assertion and no tc ingress qdisc; those scheduling
rows are applied and no longer counted as dropped,
while rows bound to non-af-packet interfaces keep the
counted disclosure. The pre-flight additionally judges
the plan's tc lines before partial application (listed
physical netdev only, no ingress, no pedit). The probe
DSCP check (§3.8) found the quality monitor's probes
unmarked (DSCP 0, best-effort class); the probe socket
now marks CS6 at origin, with the policy-configured
rewrite bound and VPP egress-mark survival recorded as
ED-18a.3 live items, as is tunnel outer-header marking
per form (no form is known not to propagate, so no
note is counted yet). No sub-entry passes (a.2 needs
steps 1-4; steps 1-3 of 4 landed) and no live claim is
made. Count stays 21 parents.
Patch 104 (2026-12-13) landed ED-18a implementation
step 4 (design §7.4): retraction + watchdog. The HTB
tree is formally rebuild-managed convergence — old-or-new
plan interfaces have root+ingress qdiscs removed then
rebuilt, policy removal removes the tree, a full apply
entering or leaving the variant converges every listed
WAN netdev even when neither plan carries tc lines (no
orphan tree survives), the management interface is never
a teardown target, and a partial rebuild failure restores
the previous tree before the apply fails hard. Ansible
plane-switch re-runs remove the HTB qdiscs from the listed
netdevs and the vfio WAN exclusion renders only on the
hybrid plane, so re-listing a former WAN device in
`vpp_pci_devices` restores its binding. The VPP watchdog
expects the saved hybrid plan's af-packet interfaces by
name; VPP returning without them, or with bypass enabled
or unproven, is the named `af-packet-unverified` error
state with no partial restore attempted, and their return
releases a restore whose pre-flight re-verifies bypass.
Steps 1-4 of 4 are landed, so the a.2 implementation
evidence is complete; no sub-entry pass is recorded by
this patch and no live claim is made (a.3-a.5 are Phase 6,
step 5 docs/runbook remains). Count stays 21 parents.
Patch 105 (2026-12-13) landed ED-18a implementation
step 5 (design §7.5): docs and runbook, EN+JA. The user
guide gains the hybrid-plane section (when to choose it
against `vpp-dpdk`/`vpp-af-xdp`/`kernel`, operator
configuration, refusal rules, hard-failure behaviour, the
D4 offload consequence stated plainly), the compatibility
matrix gains the hybrid plane as its own column with
implemented-vs-live-verified stated per cell, and the
Phase 6 runbook gains P6-22a-e (bring-up, the a.2
evidence audit, a.3 live shaping proven by HTB class
counters, a.4 retraction/persistence/reboot, a.5
target-hardware performance with the D9 acceptance slot
left for the maintainer; VM numbers do not pass a.5).
Implementation steps 1-5 are now complete. Docs only:
no code, no behaviour change, no sub-entry pass recorded
(a.2's evidence is complete but its pass is recorded by
the P6-22b audit, a.3-a.5 are Phase 6, and the ED-18b
disposition waits for validation under D8). Count stays
21 parents.
Patch 121 (2026-12-16) reflects the Phase 6 tranche 1-7
results (2026-12-13 to 2026-12-16, single-VM netns
variant) into ED-02 and the compatibility matrix: the
convergence legs P6-01a/b/c and the kernel/AF-XDP
forwarding, IPv6 and tunnel legs P6-03b/c, P6-04b/c,
P6-05b/c/d passed cleanly in their final tranches, and
P6-02a is partial (binding and reboot persistence
proven, link criterion unmet in the lab). No parent
closes: ED-02a.1/a.2 still lack their LAN-NAT, QoS and
IKEv2 legs, the DPDK traffic legs need a multi-VM or
hardware topology, and the cradle, multilink,
zebra-rs, applications and managed-both-ends legs were
not run. Count stays 21 parents.
Patch 122 (2026-12-17) fixes F31 from tranche 8
(2026-12-16, P6-07c FAIL): the first kernel QoS apply
on an interface with only the default noqueue qdisc
failed 502 because tc teardown's root delete answered
`Cannot delete qdisc with handle of zero`, a shape the
F14 intent-gated classifier did not know; it is now
delete-intent success. The tc teardown audit found no
other unguarded surface (ingress absence already
classified; no tc class/filter deletes exist; shell
teardowns already `|| true`). No pass is recorded:
P6-07c re-validates in tranche 9, ED-02a.1 still lacks
its QoS leg, count stays 21 parents.
Patch 123 (2026-12-17) fixes F28 from tranche 8
(2026-12-16, P6-07b FAIL): the AF-XDP QoS apply
failed 502 deterministically on
`policer_add_del` -7 creating the appid marker
policer. A binary-API probe of the pinned VPP 27.02
showed the suspected rate/burst limits do not exist
in the tested range (cir 100,000,000 kbps and cb
125,000,000 accepted); VPP validates the shape per
policer type — 1R2C requires eir = eb = 0, 2R3C
requires all rates nonzero with eir >= cir, and a
zero cir/cb is -7. The marker and threshold
policers (1R2C, previously eb = cb) now leave
eir/eb zero with rates and actions unchanged; the
interface policer clamps cir >= 1 and the
classification policer clamps zero/inverted percents
to eir >= cir >= 1. No pass is recorded: P6-07b
re-validates in tranche 9, ED-02a.2 still lacks its
QoS leg, count stays 21 parents.
Patch 124 (2026-12-17) fixes F27 from tranche 8
(2026-12-16, P6-06b FAIL): the LAN-NAT mapped prefix
had no route in the VPP FIB or FRR, despite the plan
note claiming the applier advertised it as a static
route, so return/inbound traffic died (a manual route
plus static loopback neighbor made ping/iperf3 pass
both ways, 456/499 Mbit/s — a workaround, not a pass).
The original agent's advertisement is now rendered:
a VPP receive route per mapped prefix
(`ip route add <prefix> via rx-ip4 <loopback>`, the
CLI form of the original's INTERFACE_RX path —
probe-verified on the pinned VPP 27.02, including
inbound translation with no neighbor state and
idempotent add/del repeats), the FRR Null0 static
with the redistribution ACL/route-map and OSPF
redistribution through it, clean retraction
(FRR negation, route deleted before its loopback),
and a zebra-rs note where the peer advertisement has
no form. The lannat plugin tracks its feature enable
per interface, so re-attach no longer duplicates the
arc entry and an empty match list detaches. No pass
is recorded: P6-06b re-validates in tranche 9,
ED-02a.2 still lacks its LAN-NAT leg, count stays 21
parents.
Patch 125 (2026-12-17) closes out F26 (the lannat
re-attach arc duplication found by the P6-06 probe):
the per-interface feature tracking itself landed in
patch 124; this patch probe-verifies it on both
pinned trees (26.06 `26.06.0-36~ga342aed52` and
27.02 `27.02-rc0~975-g84d995637` — clean build,
load, three re-attaches keeping one arc entry per
interface, empty attach disabling, single detach
clearing, re-detach a no-op success), audits the
agent side (no cached LAN-NAT state; convergence
diffs the plugin dumps, so a VPP restart is a fresh
set + attach and cannot duplicate — pinned by a
unit test), and fixes the same defect class in the
multilink plugin, which tracked transitions but
recorded state before toggling the feature, making
a failed toggle unrecoverable by retry; toggles now
precede the state recording. No pass is recorded:
the LAN-NAT leg re-validates live in tranche 9
with P6-06b, count stays 21 parents.
Patch 126 (2026-12-17) fixes F30 from tranche 8
(2026-12-16, P6-06c PASS in kernel form only): the
same stored LAN-NAT rule could not serve both
planes — the kernel renderer bound the SNAT to
`source.interface` as postrouting `oifname`, so the
canonical (original) rule never matched egress and
inbound initiation died, while the kernel form's
inverse destination pair pins the VPP return match.
The saved shape is unified on the original's
(source pair with the LAN ingress interface,
optional destination pair as forward DNAT only, the
return translation derived on every plane); the
kernel/cradle nftables rendering derives SNAT plus
inbound DNAT from it, the VPP rendering and the
patch-124 advertisement are unchanged, stored
kernel-workaround rules are migrated on read in the
agent (ingress inferred from a single LAN
interface, migration noted), and syncgen no longer
requires the destination half. No pass is recorded:
P6-06b/c re-validate in tranche 9 with one stored
rule on both planes, ED-02a.1/a.2 still lack their
LAN-NAT legs, count stays 21 parents.
Patch 127 (2026-12-17) fixes F29 from tranche 8
(2026-12-16): the AF-XDP to kernel switch wedged the
first kernel apply (HTTP 502) because retraction of
the displaced AF-XDP plan called the VPP API/CLI
after the Ansible had already stopped VPP (ED-09b
stop-first ordering), a manually restarted VPP had
none of the old interfaces (`lcp delete` unknown
input — linux-cp not loaded in that start; the
`lcp delete <if-name>` form itself is correct per
the pinned plugin), and name-book VPP names resolved
as kernel netdevs; recovery was manual applied-state
and name-book surgery. Retraction now tolerates the
absent old plane in every direction: non-VPP
resulting plans never retract through VPP (named
skip), control-plane switches skip the stopped
daemon's retraction both ways (persisted files
re-converge on re-selection), absent-VPP retraction
on a VPP plan is a named skip while apply stays
loud, gone-interface objects classify absent
(including the rx-ip4 receive-route delete, which
parse-errors against a gone loopback on the pinned
VPP — probe-verified; the linux-cp-loaded absent
form could not be probed locally, libnl missing),
leaving kernel retracts the multilink steering band,
and name-book records validate against the new
plane's evidence. No pass is recorded: tranche 9
re-validates the AF-XDP to kernel switch and back
without prior cleanup, count stays 21 parents.
Patch 128 (2026-12-17) reflects the Phase 6 tranche 8
results (2026-12-16, single-VM netns variant: LAN-NAT
1:1 P6-06 and QoS P6-07 on the kernel and VPP+AF-XDP
variants) into ED-02 and the compatibility matrix,
exactly as judged: P6-06c kernel LAN-NAT 1:1 PASS in
kernel form (F30 recorded; patch 126 unified the
saved shape afterward, so the pass is not carried
forward silently and P6-06c re-validates in tranche
9), P6-06b FAIL F27, P6-07b FAIL F28, P6-07c FAIL
F31, the F29 plane-switch wedge, and F26 not observed
in tranche 8 (not refuted — its re-attach path was
not exercised). Fixes F26-F31 landed as patches
122-127, code-fixed with live re-validation pending
tranche 9; no pass is recorded by this reflection.
ED-02a.1/a.2 remain partial, no parent closes, count
stays 21 parents.
Patch 129 (2026-12-18) fixed finding F32 (Phase 6
tranche 9, 2026-12-18: interface-map keys without the
`pci:` prefix were silently inert — stored verbatim,
never matching a `pci:...` lookup, exposed when the
F29 residue drop removed the pre-existing `pci:`
records that had masked them) in code: keys normalize
to lookup form at parse time (bare PCI gains `pci:`,
hex lowercased, one-digit function zero-padded, VLAN
PCI tail and bare USB path likewise) with a warning
log, keys with no lookup form / whitespace-bearing
names / post-normalization duplicates fail startup
loudly, seeding refuses the same way, and the
management-interface refusal is unchanged. Verified
by agent unit tests; live re-validation is tranche
10. No sub-entry pass is recorded; count stays 21
parents.
Patch 130 (2026-12-18) fixed the retract-wedge half
of finding F33 (Phase 6 tranche 9, 2026-12-18:
retracting the patch-124 LAN NAT advertisement
failed staged-config validation on the context-less
`no match ip address flexiwan-redist-lan-nat-acl`
and `no redistribute static route-map
flexiwan-redist-lan-nat-rm`, and every subsequent
apply wedged at 502 until manual vtysh removal plus
an agent restart) in code: the `frr_config` diff keys
entries by their enclosing headers so a changed
block child carries its context on both sides
(address-family grandchildren included), retraction
negates whole blocks as single validated vtysh
invocations in reverse render order (references
before referents across the sibling forms:
redistribution / route-map match / access-list,
prefix-list, address-family / neighbor, router /
interface), a dropped route-map block is deleted
whole instead of leaving an empty permit entry, and
an absent-state answer on retraction is a named skip
(the F29 discipline), never a wedge. Verified by
agent unit tests against a context-faithful vtysh
fake with the exact tranche-9 lines; live
re-validation is tranche 10. F33 (a) (the Null0
static syncing through linux-cp as a FIB drop over
the rx route) and (b) (NAT44 out2in dropping inbound
initiation without an identity mapping) are NOT
fixed here: the advertisement design remains open
for its own design step, and P6-06b stays FAIL. No
sub-entry pass is recorded; count stays 21 parents.
Patch 131 (2026-12-18) fixed finding F35 (Phase 6
tranche 9, 2026-12-18: P6-07c kernel QoS tc HTB
came up and EF marking reached the wire, but the
IP header checksum was broken and classified TCP
blackholed; qos-off recovered) in code. Isolation
from the tranche-9 evidence: the installed pedit
keys for both queues read `val 00020000 mask
fffcffff` and the capture shows tos 0xb8 -> 0xba
with bad cksum 0x4e83 -> 0x4e81, an error of
exactly the +2 TOS delta and no pseudo-header
component, so this is a product defect, not a
veth-offload or capture artifact. The rendered
`pedit ex munge ip dsfield set <codepoint> retain
0x3` misread tc-pedit(8): `retain` names the
dsfield bits the set value writes, so only the
ECN bits were rewritten (EF 46 and AF11 10 both
give `codepoint & 0x3` = 2) with no checksum
recalculation. The filter now renders `set
<codepoint << 2> retain 0xfc pipe action csum
ip4h` (the tc-pedit(8) DSCP form; ECN preserved,
header checksum recalculated). Verified by agent
rendering tests (golden tc lines and a simulation
of the rendered pedit over every matched dsfield
value); the local kernel lacks sch_htb/cls_u32/
sch_ingress, so no netns reproduction was possible
here and live re-validation is tranche 10. P6-07c
stays FAIL until then. No sub-entry pass is
recorded; count stays 21 parents.
Patch 132 (2026-12-18) fixed finding F34 (Phase 6
tranche 9: P6-07b AF-XDP QoS apply returned 200
with policer/classify created and the feature on
both arcs, but classify hits stayed 0, with no
DSCP marking and no inbound policing) in code.
Probe-measured on the extracted pinned VPP 27.02
with packet-generator injection: the agent's exact
tables (skip 0, mask layout anchored at the IPv4
header start) forwarded both directions with hits
0 and DSCP 0, and corrected IPv4-header offsets
also missed, because the classify window is
anchored at the packet start and
`current_data_flag`/`current_data_offset` do not
move it for the policer-classify node. The
canonical `l3 ip4` form — skip one vector,
protocol at window offset 7, source address at
10, destination address at 14, ports at 18/20,
session match 48 bytes spanning the skipped
vector (32 bytes is rejected -7) — hit 10/10 in
both directions and marked EF, and the egress
`ip4-qos-mark` did not clobber the policer DSCP
(no `qos_record` in this configuration). A
VLAN-tagged attach interface shifts the window
four bytes and still misses; tables are shared
per scope, so tagged interfaces remain a known
limitation. Verified by the pinned probe and
agent encoding/layout tests; live re-validation
is tranche 10. P6-07b stays FAIL until then. No
sub-entry pass is recorded; count stays 21
parents. Patch 133 (2026-12-18) fixed F33 (a) and
(b) in code, closing the F32–F35 queue: the LAN
NAT mapped-prefix advertisement no longer points
its FRR static at `Null0` — the original could,
having no linux-cp, but here linux-cp synced the
blackhole into the VPP FIB as a drop path
overriding the loopback receive route (tranche 9
P6-06b, both directions 100% loss) — it points at
a dedicated host dummy device (`fw-lannat0`, no
linux-cp pair, created by host commands before
the FRR section, retracted after its negation),
so the prefix stays in the FRR RIB for the
existing ACL/route-map redistribution while the
receive route stays the only FIB path; and each
mapped address carries an address-only NAT44
identity mapping (flags 8, all protocols/ports)
whenever a WAN has the out feature, so inbound
initiation passes out2in instead of dropping as
`no translation` (the original's 1:1 actions were
NAT44's own; reflexion's plugin is separate, so
the identity mapping is the bridge, and a mapped
prefix wider than /24 is refused by name).
Verified by a combined probe on the extracted
pinned VPP 27.02 (plugin, rx route, NAT44 in/out
and pool, identity, packet injection both
directions including inbound initiation, repeated
apply, retract and repeated retract; the
by-interface identity shape with the address
filled in measured inert) and agent tests. The
FRR/linux-cp half is not locally probeable (the
extracted linux_cp plugin does not load here,
libnl missing): FRR installing the dummy-device
static and linux-cp leaving it out of the FIB,
plus the F26 arc re-attach check P6-06b never
reached, are tranche-10 live re-validation.
P6-06b stays FAIL until then; ED-02a.2's LAN-NAT
leg is not passed. No sub-entry pass is recorded;
count stays 21 parents.
Patch 134 (2026-12-18) reflects the Phase 6 tranche 9
results (2026-12-18, single-VM netns variant: LAN-NAT
1:1 P6-06, QoS P6-07 and the plane switch on the
kernel and VPP+AF-XDP variants) into ED-02 and the
compatibility matrix, exactly as judged: P6-06c
kernel LAN-NAT 1:1 PASS with the same saved rule as
the AF-XDP leg (F30 fix confirmed live), plane switch
AF-XDP to kernel and back PASS without state surgery
(F29 fix confirmed live), P6-06b FAIL F33, P6-07b
FAIL F34, P6-07c FAIL F35, F32 bare interface-map
keys silently inert, and the F26 arc re-attach check
not reached in tranche 9 (06b aborted first — not
refuted). Fixes F32-F35 landed as patches 129-133,
code-fixed with live re-validation pending tranche
10; the F34 VLAN-tagged-interface limitation and the
F33 dummy-route/linux-cp parts remain unprobed. This
reflection records no new pass beyond the tranche-9
verdicts themselves. ED-02a.1/a.2 remain partial (the
IKEv2 legs are still missing even if P6-06/07 pass in
tranche 10), no parent closes, count stays 21
parents.
Patch 135 (2026-12-19) fixes finding F37 from
tranche 10: the backend's `convert_qos` emits QoS
percents and weights as JSON floats, which the agent
read with `Value::as_u64`, so configured values
silently fell back to defaults (kernel colour ladder
at 65/80 instead of the policy's 20/50, HTB classes
at full rate, VPP threshold policers at default
percents). QoS numeric reads now accept integral
floats on both renderings; live re-validation is
tranche 11, no sub-entry pass is recorded, count
stays 21 parents.
The same patch fixes F36 (tranche 10 P6-07b FAIL,
classify hits 0 on all tables): the recorded
diagnosis (only source-form sessions) was wrong —
truncated evidence hid the destination-form
tables, and the exact desired state hits both
directions on the pinned VPP with NAT44.
Probe-measured: policer-classify attach over an
existing binding is silently ignored (retval 0,
old binding kept) and detach requires the old head
(-65 otherwise), so an agent restart with VPP
persisted left classification on a stale table
while apply succeeded. Attach is now
readback-verified via `cli_inband`
(`classify_table_by_interface` is the wrong
namespace and `policer_classify_dump` is broken on
the pinned build, both probe-measured), stale heads
are detached first, and an unchanged desired state
verifies its bindings. The AF-XDP packet-offset
possibility (classify anchors at the buffer start,
ignoring `current_data`) is not excluded; tranche
11 captures the binding and a trace. P6-07b stays
FAIL, count stays 21 parents.
Patch 136 (2026-12-19) reflects the Phase 6 tranche
10 results (2026-12-18, single-VM netns variant:
F32-F35 live re-validation) into ED-02 and the
compatibility matrix, exactly as judged: F32 PASS
(bare interface-map keys normalised with warnings,
invalid and duplicate keys fail by name at startup),
P6-06b AF-XDP LAN-NAT 1:1 PASS (F33 redesign
confirmed live incl. the previously unprobed FRR
dummy-route and linux-cp parts, identity mapping,
bidirectional traffic, and the F26 arc single-entry
check on re-attach), P6-07c kernel QoS tc HTB PASS
(F35 fix confirmed live; the reverse-policer
observation became F37, fixed in patch 135,
re-validation pending), P6-07b FAIL F36 (fix landed
in patch 135, re-validation pending tranche 11).
ED-02a.1 remains partial (IKEv2 legs missing),
ED-02a.2 remains partial (P6-07b and IKEv2
missing), no parent closes, count stays 21 parents.
Patch 137 (2026-12-19) fixes two tranche-11
findings in code, live re-validation pending
tranche 12, no pass recorded. F38: the Edge
Ansible `edge_strongswan` default package set
(`strongswan-swanctl` + `strongswan-charon` +
`charon-systemd`) is unresolvable on Ubuntu 26.04
— `strongswan-charon` Conflicts with
`charon-systemd` — so the opt-in's first live run
failed before installing anything; the default is
now the two-package set the tranche-11 lab
override proved live (`strongswan-swanctl` +
`charon-systemd`). F40: backend syncgen emits the
original's `integ-alg` in the IKEv2 ike/esp specs
while the agent read `integr-alg` (the static-SA
spelling), so P6-13a (strongSwan PSK, kernel)
failed apply by name; the agent now reads the
canonical spelling in both the swanctl and VPP
proposal renderings and accepts the legacy one
for saved documents. The syncgen-to-agent
field-name audit (ikev2/tunnel/qos surface) found
one more of the class: traffic-selector ports are
strings in the stored peer model and pass through
syncgen verbatim, but the agent read JSON numbers
only, silently widening selectors to the full
range; both TS renderings now accept strings. QoS
keys and the remaining tunnel keys align;
emitted-but-unread keys (`mode`,
`local/remote-device-id-type`, peer `urls`/`ips`,
`remoteBandwidthMbps`) are not spelling
mismatches and are left as recorded here. P6-13b
(certificate form) was not run: credential
provisioning for it is unimplemented, and whether
to implement it is a maintainer decision, recorded
here rather than assumed. ED-02a.1 stays partial
(13a re-validation and 13b outstanding), count
stays 21 parents.
Patch 138 (2026-12-19) fixes tranche-11 finding
F39 in code, live re-validation pending tranche 12,
no pass recorded. P6-13e (VPP ikev2, AF-XDP) failed
apply on the proposal line after the profile
`tunnel_1` had been created, and the profile
survived the tunnel's retraction; the retract
capture also carried the PSK in plaintext (evidence
redacted, PSK rotated). The whole VPP IKEv2 surface
was probed against the pinned VPP 27.02 (CLI help;
binary-API create/set/repeat/delete/re-delete per
setting, absent-profile and invalid-value retvals):
proposals now render in the pinned CLI syntax with
explicit key size derived from the spec field or
cipher name (the old rendering dropped it, proposing
AES-128 for a modelled AES-256), modelled
identification types are carried instead of
inferred, and the IKE PRF is the CLI's constant
`hmac-sha2-256` by dump readback (it previously
copied the integrity ID, not a PRF transform for
`hmac-sha2-256-128`). Validation mirrors the CLI's
cipher/integrity discipline at render and preflight
(the binary API stores any transform IDs, retval
0); a section failure deletes profiles that run
created, and retraction deletes a profile named by
any retracted IKEv2 line even without its add line
(delete-absent is the probed -1, classified
success). Secret values are masked in errors, op
debug output and diagnostic captures — the pinned
`show ikev2 profile` prints the PSK. ED-02a.2 stays
partial (P6-07b and 13e outstanding), count stays
21 parents.
Patch 139 (2026-12-19) fixes F36 mechanism 2 in
code, live re-validation pending tranche 12, no
pass recorded. Tranche 11 refuted mechanism 1
(binding readback correct, `ip4-policer-classify`
processed 43,752 packets, hits still 0): the node
hashes from `b->data` ignoring the packet's
current-data offset (pinned-27.02 disassembly),
and AF-XDP leaves the Ethernet header 256 bytes
past `b->data` — the plugin's UMEM
`frame_headroom` is 256 (`sizeof(vlib_buffer_t)`,
disassembly-measured) and the kernel adds
`XDP_PACKET_HEADROOM` (256), landing the packet
at buffer+512 against `b->data` at buffer+256
(`current_data` 256, honoured by every other
consumer). Every classify table now exists in
both windows (`skip_n_vectors` 1 and 17), chained
with identical sessions to the same policers, so
no plane/interface keying is needed and DPDK /
ED-18a hybrid keep their existing first window
(af-packet input places packets at `b->data`,
disassembly-measured; the DPDK plugin is not in
the pinned tree, but its window is unchanged and
first either way). The VLAN-tagged form (+4
bytes, F34) misses both windows, the recorded
limitation. Probe on the pinned VPP with
simulated offset packets: skip-1-only misses both
directions, skip-17 hits with EF marking, the
dual chain hits both placements both directions.
The 256-byte offset is derived from the pinned
constants, not yet measured on the live AF-XDP
path; tranche 12 must confirm it (hits on the
skip-17 tables). ED-02a.2 stays partial (P6-07b
and 13e outstanding), count stays 21 parents.
Patch 140 (2026-12-19) reflects the Phase 6
tranche 11 results (2026-12-19, single-VM netns
variant: F36/F37 re-validation plus the IKEv2
P6-13 legs) into ED-02 and the compatibility
matrix, exactly as judged. The kernel reverse
policer (F37) PASSed with P6-07c showing no
regression (low ~21.8 vs high ~54.3 Mbit/s, EF
tos 0xb8 and AF11 tos 0x28 with ECN preserved,
bad cksum 0, TCP completes) — the only pass
recorded from this tranche. P6-07b AF-XDP QoS
FAILed again as F36 mechanism 2 (binding
readback correct, `ip4-policer-classify`
processed 43,752 packets, classify hits 0 on
every table, DSCP 0; mechanism 1 refuted).
P6-13e (VPP ikev2, AF-XDP) FAILed as F39 and
P6-13a (strongSwan PSK, kernel) FAILed as F40,
both failing apply by name; the Ansible
strongSwan opt-in's first live run exposed F38
(the default package set was unresolvable).
P6-13b (certificate form) was not run:
credential provisioning is unimplemented and
whether to implement it is a maintainer
decision. The F38-F40 and F36-mechanism-2 fixes
landed in patches 137-139 (recorded above);
live re-validation is pending tranche 12 and
no pass beyond F37/P6-07c is recorded.
ED-02a.1 remains partial (P6-13a re-validation
and the P6-13b decision outstanding), ED-02a.2
remains partial (P6-07b and P6-13e
outstanding), no parent closes, count stays 21
parents.
Patch 143 (2026-12-19) reflects the Phase 6
tranche 12 results (2026-12-19, single-VM netns
variant: F38/F40/F39 and F36-mechanism-2 live
re-validation) into ED-02 and the compatibility
matrix, exactly as judged. F38 PASSed: the Edge
Ansible `edge_strongswan` default package set
(`strongswan-swanctl` + `charon-systemd`
6.0.4-1ubuntu3.2) installed and came up active
with no override. P6-13a (strongSwan IKEv2 PSK,
kernel) PASSed, confirming the F40 fix live:
IKE SA ESTABLISHED and CHILD INSTALLED
(AES_CBC-256/HMAC_SHA2_256_128), bidirectional
ping through the tunnel, ESP counters rising
both ways, clean retract. P6-07b (AF-XDP QoS)
FAILed as new F41: hits appeared only on the
skip-17 classify tables (42,174 / 80,968 /
198,078 / 230,159; skip-1 tables all 0),
confirming the 256-byte AF-XDP offset derived
in patch 139 live, and the inbound policing
distinction worked (low ~10.5 vs high ~65.6
Mbit/s), but DSCP marking never reached the
wire (tos 0x0 on both flows) although the
mark-and-transmit policers' conform counters
rose — the policer DSCP mark write is
suspected to be `b->data`-anchored and miss
the +256 packet placement. P6-13e (VPP ikev2,
AF-XDP) FAILed as new F42: the profile rendered
in the pinned syntax with explicit key size
(`aes-cbc 256`, F39 syntax/key-size fix
confirmed live), IKE_SA ESTABLISHED and CHILD
INSTALLED, but every ESP packet dropped with a
crypto engine error in both `esp4-encrypt` and
`esp4-decrypt` (the pinned package ships only
the async `crypto_sw_scheduler` and the current
Ansible VPP configuration does not enable a
working IPSec crypto engine), so no traffic
passed either way; the profile `tunnel_1` also
survived retraction again, so the F39 retract
residue continues. Fixes for F41 and F42 landed
in code in patches 141-142; live re-validation
is pending tranche 13 and no pass is recorded
for either leg. ED-02a.1 remains partial with
only P6-13b (certificate form, not run —
credential provisioning unimplemented, a
maintainer decision) outstanding; ED-02a.2
remains partial (P6-07b DSCP marking and
P6-13e outstanding); no parent closes, count
stays 21 parents.
Patch 141 (2026-12-19) fixes F41 in code, live
re-validation pending tranche 13, no pass
recorded. Tranche 12 confirmed the 256-byte
offset derivation live (P6-07b hits only on the
skip-17 tables, inbound policing distinction
working, mark policer conform counters
increasing) but DSCP never reached the wire
(tos 0x0 both flows): the policer-classify
mark-and-transmit write is anchored at
`b->data + 15`, ignoring `current_data`
(pinned-27.02 disassembly and offset-packet
probe: the headroom TOS byte is marked, the
classified packet's is not), so on AF-XDP the
mark lands in the UMEM headroom. Classification
and policing stay with policer-classify, its
actions reduced to transmit/drop (the
application-identification marker/threshold
policers were the only mark-action users); a
new `reflexion-dscp-mark` node in the existing
reflexion-lannat plugin, ordered after
`ip4-policer-classify` and before
`reflexion-lannat`, re-matches the same
application rules at the packet's current data
and writes the DSCP there (ECN preserved,
checksum recomputed). The agent converges the
node's per-interface rules from the plugin dump
with readback verification and stale-interface
clearing, and the preflight requires the mark
node for application-identification plans.
Probe on the pinned 27.02 with a
current-data-advancing probe node simulating
the AF-XDP placement: offset and normal packets
both directions marked EF with ECN preserved
and valid checksum, threshold policing still
drops over-rate traffic, retract restores the
original TOS; plugin builds against both
pinned trees (26.06, 27.02). Overlapping
application rules of different mask shapes can
resolve differently in the mark node (plan
order within a form) than in the classify chain
(mask order); disjoint rules are unaffected.
The VLAN-tagged form still misses both classify
windows (F34). ED-02a.2 stays partial (P6-07b
re-validation and P6-13e outstanding), count
stays 21 parents.
Patch 142 (2026-12-19) fixes tranche-12 finding
F42 in code, live re-validation pending tranche 13,
no pass recorded. P6-13e (VPP ikev2, AF-XDP)
negotiated and installed its CHILD SA (the F39
proposal rendering confirmed live), then dropped
every ESP packet with "crypto engine error": the
pinned package set omitted `vpp-crypto-engines`, so
the only registered engine was the async
`sw_scheduler` (from vpp-plugin-core) and IPSec
async mode was off; manual async-on without worker
threads dropped the same way. The pinned tree was
probed locally with the exact pinned
`vpp-crypto-engines` .deb (md5 matched the
repository index): it ships openssl/native/ipsecmb
engines, they register by default when the package
is present (no startup.conf stanza needed), and
packet-generator ESP through GRE tunnel-protect
encrypts cleanly main-core-only with async mode off
(4/4 crypto-engine-error drops without the package),
so no worker-thread requirement exists and
`vpp_workers` stays a performance sizing choice.
The Edge Ansible now installs the package pinned
and held on every VPP plane, restarts VPP on a
changed install, and verifies a synchronous engine
registered (`show crypto engines`) before declaring
convergence; the agent refuses an ESP-carrying plan
(IKEv2 or static SA) by name when none is
registered. The same leg's profile residue
(`tunnel_1` plus its IKE/CHILD SAs survived the
tunnel deletion applies, manual `ikev2 profile del`
removed it) is converged on every apply: the pinned
VPP deletes a profile with SAs up (two-instance
memif probe: binary-API delete retval 0, profile
and SAs gone, re-delete the classified -1; half-open
and both-sides-initiating shapes likewise), so the
agent now deletes agent-owned `tunnel_<id>` profiles
the resulting plan no longer names from the
`ikev2_profile_dump` readback (names only; the auth
data in the rows is never read, F39) and verifies
the delete by re-reading the list, failing the
apply by name if it does not take. Operator
profiles are never touched. ED-02a.2 stays partial
(P6-07b marking and 13e outstanding), count stays
21 parents.
Patch 144 (2026-12-19) fixes tranche-13 finding
F43 in code, live re-validation pending tranche
14, no pass recorded. Tranche 13 (patch 143 +
122a tree) ran P6-07b with the F41 mark node:
qos-on applied, the mark rules installed on both
interfaces and the marked counter rose, yet QoS
enablement stopped all traffic (iperf SYN
retransmits only, ping 100% loss, zero packets on
the WAN capture, NAT44 `non-SYN packet try to
create session` and `unsupported ICMP type`
rising; qos-off recovered, qos-on reproduced).
Mechanism, probe-proven on the pinned 27.02 with
the combined classify chain + policer + mark +
NAT44 path at AF-XDP placement:
`ip4-sv-reassembly-feature` caches the L4 ports,
protocol, TCP flags / ICMP type and sequence
number in the buffer opaque (`ip.reass`) for
NAT44 and is constrained to run before
`ip4-policer-classify`; the policer-classify node
then writes the classify entry's `opaque_index`
(~0 as programmed) and hash over the tail of
that cache (`l2_classify.opaque_index` / hash
overlap `save_rewrite_length` / `ip_proto` /
`icmp_type_or_tcp_flags` / the fragment bits /
`tcp_seq_number` — dump-node probe: protocol and
flags/type read back 0xff, ports intact,
`current_data` correct), so the NAT44 slowpath
rejects every new session while established
sessions and the marking counters look healthy.
Before the mark node existed the arc happened to
order policer-classify after `nat-pre-in2out`, so
NAT44 read the cache first and tranche 12 passed;
registering the node flipped that unconstrained
order (A/B probe: without the reflexion plugin
the arc is sv-reassembly, nat-pre, policer and
traffic passes; with it, sv-reassembly, policer,
mark, nat-pre and new sessions fail). Ordering
the mark node before the reassembly feature is
cyclic against the upstream constraint and VPP
refuses the arc at startup (probe-verified), so
the mark node is pinned after policer-classify
and before `nat-pre-in2out` / `nat-pre-out2in`
and recomputes the clobbered cache fields from
the packet at its current data, in the form the
reassembly feature wrote them (first-fragment
form included; the cached ports and TCP ack are
not overlapped and are left alone). The cache
bit layout differs between the pinned trees
(27.02 carries an `is_fragment` bit 26.06 does
not); the plugin Makefile probes the tree header.
Probe results: offset and normal placement, SYN
and ICMP echo pass NAT44, EF/AF11 on the wire
both directions with ECN preserved and valid
checksum, retract/re-apply clean, no-NAT form
unaffected; plugin builds, loads and
smoke-passes on both pinned trees. Classify
attached without the mark node still exposes the
upstream opaque conflict (the agent always pairs
attach with mark rules, since sessions exist only
where rules do). ED-02a.2 stays partial (P6-07b
re-validation and P6-13e outstanding), count
stays 21 parents.

Patch 145 (2026-12-19) fixes tranche-13 finding
F44 in code, live re-validation pending tranche
14, no pass recorded, and records the 13e
tunnel-traffic failure as separate finding F45.
F44: attempts 1-2 of the tunnel apply 502'd with
`vtysh apply failed: failed to connect to any
daemons` (attempt 2 on the DIA-route retraction)
while systemd restarted a watchdog-killed FRR
(1-minute watchdog; the Edge Ansible sets no
watchdog value — the distro unit's — and no
drop-in is added, since raising it would only mask
a genuine hang; the agent resilience below is the
fix). The VPP tunnel was already installed, so the
state was half-applied; the forward ping/iperf
that appeared to pass in attempts 1-2 in fact rode
the un-retracted DIA route, not the tunnel. After
the restart the linux-cp DIA route stayed out of
the VPP FIB through one 200 apply and returned by
the second. Fix: an FRR pre-flight (zebra read
through the vtysh connect path) before any
mutation, bounded retry of exactly the observed
unavailable outcome on pre-flight/retract/apply/
write (90s budget, covering watchdog plus
restart; other vtysh failures stay immediate),
named failure with nothing applied on exhaustion,
and a post-apply FIB readback — every plan static
route must appear in the VPP FIB as a resolved
entry within 30s or the apply fails by name and
the next sync re-asserts the full FRR
configuration (LAN NAT dummy-device advertisement
routes excluded; their VPP form is the CLI route).
FIB shapes probed on the pinned 27.02 (absent
renders the covering drop default, including for
0.0.0.0/0). F45: attempt 3 (FRR stable, apply
200x2, profile correct, SA up, ESP encrypt/decrypt
rising, crypto error 0, retract clean) still had
tunnel traffic unreachable both directions, with
decrypted packets dropping at gre0 (drops and ip4
counts equal to the decrypt count) — not explained
by F44, since the DIA route was retracted and the
tunnel route installed by then. Local pinned-VPP
mirror probes pass: the agent tunnel shape
(loop0 BVI + GRE TEB in the routing bridge,
transport loop1 BVI + VXLAN, IKEv2 profile with
transport-address traffic selectors) VPP-to-VPP,
with NAT44 in/out plus the VXLAN identity mapping,
and with AF-XDP offset placement simulated on LAN
and WAN ingress; client traffic both directions,
source untranslated, no NAT session. A wrong
inner destination MAC reproduces a gre0 drop
(`l2-flood` BVI L3 mac mismatch), which makes the
linux-cp tap MAC versus loop0 BVI MAC ARP form a
named suspect, unproven. No speculative fix;
tranche 14 captures, before any traffic: tap and
loop0/loop1 MACs, peer ARP entry for 10.100.0.4,
`show l2fib verbose`, `show ip fib` for the tunnel
prefix and 10.100.0.5/32, full `show errors`
(BVI mismatch / gre / esp lines), `show interface`
gre0/loop0/loop1, peer fwg1 capture with MACs, and
a memif/WAN-ingress trace of one reverse packet.
ED-02a.2 stays partial (P6-07b re-validation and
13e/F45 outstanding), count stays 21 parents.
Patch 146 (2026-12-19) reflects the Phase 6
tranche 13 results (2026-12-19, single-VM netns
variant: P6-07b and P6-13e live re-validation of
the patch-141/142 fixes) into ED-02 and the
compatibility matrix, exactly as judged; no leg
passed. P6-07b (AF-XDP QoS) FAILed as new F43:
the qos-on apply returned 200, the dscp-mark
rules (EF/AF11, dst/src forms, both interfaces)
installed and the marked counters rose, but QoS
enablement stopped traffic -- iperf stuck on SYN
retransmits, ping 100% loss, zero packets on the
WAN capture, NAT44 non-SYN / unsupported-ICMP
counters rising -- so DSCP never reached the wire
and policing distinction, ECN and checksum were
unmeasured; qos-off recovered, qos-on reproduced,
and the qos-off retract was clean. The F43
mechanism (policer-classify's opaque write
clobbering the sv-reassembly cache NAT44 reads,
after the mark node's registration reordered the
feature arc) and its fix landed in code in patch
144; live re-validation is pending tranche 14
and no pass is recorded. P6-13e (VPP ikev2,
AF-XDP) FAILed: `vpp-crypto-engines` installed,
the openssl/native/ipsecmb engines registered,
the SA came up, ESP encrypt/decrypt counters
rose with crypto engine error 0, and retract was
clean with no profile/SA residue -- the F42
crypto and F39 residue sub-results are confirmed
live, which is not a leg pass -- but tunnel
traffic was unreachable in both directions, the
separate finding F45 (mechanism unproven; the
tranche-14 diagnostic capture list is recorded
with patch 145 above). Attempts 1-2 also exposed
F44 (FRR watchdog restart racing the apply, and
the linux-cp route not returning to the VPP FIB);
its fix landed in code in patch 145, live
re-validation pending tranche 14. ED-02a.1
remains partial with only P6-13b (certificate
form, not run -- credential provisioning
unimplemented, a maintainer decision)
outstanding; ED-02a.2 remains partial (P6-07b
and P6-13e outstanding); no parent closes, count
stays 21 parents.

Patch 147 (2026-12-19) fixes F45 in code. The
tranche-14 captures (reflected in patch 148)
proved the drop point: the decrypted inner GRE
(protocol 47, destination the transport address)
dropped at `ip4-local` unknown protocol, decrypt
count exactly equal to drop count, the ARP reply
on the same path, so the tunnel peer address
never resolved. A local pinned-VPP probe
reproduced the exact counter signature with a
static tunnel-mode SA: ESP decrypt delivers the
inner packet as received on the protected
`gre<N>`, which is a bridge member with IP4
disabled, so it drops at `ip4-not-enabled`
(counted as `ip4-local` unknown protocol) before
the GRE handler -- plain GRE and VXLAN-wrapped
GRE deliver, and a VPP peer negotiates
transport-mode delivery, which is why the
VPP-to-VPP mirror probes passed while the
strongSwan peer (and, by the same shape, the
kernel plane's xfrm tunnel-mode peer) failed.
The fix renders `set interface unnumbered
gre<N> use loop<M>` (borrowing the transport
loopback's address) in both the PSK static-SA
and IKEv2 tunnel constructions -- the audit of
the same surface found exactly those two
protected-GRE forms; the kernel plane is
unaffected. Probe-proved on the pinned 27.02:
VXLAN-wrapped tunnel-mode ESP inner GRE
delivered to the LAN, outbound encryption
captured, transport-loopback ARP reply and IKE
UDP delivery unaffected, VPP-to-VPP mirror still
passing with the line present; the CLI form,
idempotent re-apply and GRE-delete subsumption
(no retraction line of its own; the retraction
matcher gained the arm) were probed on both
pins, 26.06 and 27.02. Assigning the transport
address itself to the GRE was probed and does
not work. Live re-validation is tranche 15
(P6-13e from clean state, tunnel traffic both
directions); no leg pass is recorded here,
ED-02a.2 remains partial with only P6-13e
outstanding after the tranche-14 reflection,
count stays 21 parents.

Patch 148 (2026-12-19) reflects the Phase 6
tranche 14 results (2026-12-19, single-VM netns
variant: P6-07b and P6-13e live re-validation of
the patch-144/145 fixes) into ED-02 and the
compatibility matrix, exactly as judged. P6-07b
(AF-XDP QoS) PASSed: with QoS enabled, new ping
crossed NAT44 3/3 and iperf flowed, DSCP reached
the wire (EF tos 0xb8, AF11 0x28, unclassified
0x0), ECN was preserved (0x02 -> 0xba), no bad
checksums, skip-17 classify hits and marked
counters rose, the policing distinction held
(reverse low 10.4 vs high 70.1 Mbit/s, recovering
to 479 Mbit/s after retract), the arc order
sv-reassembly -> policer-classify -> dscp-mark ->
nat-pre was read back, and repeated qos-on was
idempotent with qos-off retract and re-apply
clean -- the F43 fix is confirmed live. Reverse
NAT44 inbound-initiated ICMP loss is recorded
outside the pass criteria. P6-13e (VPP ikev2,
AF-XDP) FAILed as F45: the F44 leg confirmed the
fix live (tunnel apply immediately after an FRR
restart converged 200x2 with no 502, DIA and
tunnel routes in the FIB -- a sub-result, not a
leg pass), the SA came up, ESP encrypt/decrypt
rose (35/33) with crypto engine error 0, and
retract was clean with DIA recovery, but tunnel
traffic stayed unreachable in both directions.
The F45 drop point is proven: the decrypted inner
GRE (protocol 47, destination 10.101.0.4) all
dropped at `ip4-local` unknown protocol, decrypt
count exactly equal to drop count, trace
af_xdp-input -> vxlan4-input -> esp4-decrypt-tun
ending before gre0, the ARP reply on the same
path so 10.100.0.5 never resolved. The mechanism
(tunnel-mode decrypt delivers the inner packet on
the IP4-disabled protected GRE) and its fix
landed in code in patch 147; live re-validation
is tranche 15 and no 13e pass is recorded.
ED-02a.1 remains partial with only P6-13b
(certificate form, not run -- credential
provisioning unimplemented, a maintainer
decision) outstanding; ED-02a.2 remains partial
with only P6-13e outstanding; no parent closes,
count stays 21 parents.

Patch 149 (2026-12-20) reflects the Phase 6
tranche 15 results (2026-12-20, single-VM netns
variant: P6-13e live re-validation of the patch-147
F45 fix, run alone from clean state) into ED-02 and
the compatibility matrix, exactly as judged.
P6-13e (VPP ikev2, AF-XDP) PASSed: tunnel apply
200x2 from clean state, profile `tunnel_1` rendered
correctly (aes-cbc 256, protected tunnel gre0,
responder loop1), the SA came up (peer strongSwan
ESTABLISHED / CHILD INSTALLED,
ESP:AES_CBC-256/HMAC_SHA2_256_128), and tunnel
traffic flowed in both directions -- the F45 fix is
confirmed live. Ping crossed the tunnel both ways
(the main leg lost only the first ARP-resolution
packet, 2/3 forward and 1/2 reverse with an initial
unreachable; the supplementary rebuilt leg was 3/3
both ways at 0% loss after warmup), iperf3 completed
in both directions (main leg reverse 168 Mbit/s,
forward unmeasured on a control reset; supplementary
leg forward 102/97.2 and reverse 163/161 Mbit/s),
ESP rose both ways (encrypt 7,181 / decrypt 81,585,
matching the peer's in 7,176 / out 81,582) with
crypto engine error 0, `ip4-local` unknown ip
protocol did not increase (the line is absent from
the full errors output; in tranche 14 it rose in
exact step with decrypt), gre0 rx rose (81,582 main
leg, 94,042 supplementary), and 10.100.0.5 resolved
in the neighbor table and the FIB (`ipv4 via
10.100.0.5 loop0`). A full-size ping (-s 1400 -M do)
drew the correct PTB response (Frag needed,
mtu=1400, the tunnel MTU). The second apply was
idempotent (200, SA re-negotiated, ping 3/3, profile
same shape), and retract was clean: no profile/SA
residue, no GRE tunnel, DIA recovery ping 3/3 on
both legs. No new defect was found. ED-02a.2 now
has no remaining legs (P6-03b/04b/05b/06b/07b/13e
all PASS in the single-VM netns scope); ED-02a.1
remains partial with only P6-13b (certificate form,
not run -- credential provisioning unimplemented, a
maintainer decision) outstanding. ED-02 itself
stays open (the DPDK traffic legs, cradle,
multilink and the other variants remain); no parent
closes, count stays 21 parents.

---

## Backend

### BE-01 — Live captcha verification against a key-configured backend never performed
- Missing: End-to-end Turnstile check with real `CAPTCHA_KEY` + site key set. Code exists
  (frontend widget + backend `captcha.rs` verification, fail-closed).
- Evidence: PLAN §5.16 — "live captcha verification (against a Backend configured with CAPTCHA_KEY and a site key) has not been performed; to be done when the environment is rebuilt"; verify-full `backend/src/captcha.rs`, `docs/golden-master-decisions.md` item 20.
- Why deferred: Needed a rebuilt environment with real keys; local work used `CAPTCHA_ENFORCED=false`.
- Unblocks: A backend instance configured with a Turnstile key pair + one login run and one registration run (BE-01a and BE-01b).
- Sub-entries (patch 83): **BE-01a** login with live Turnstile
  keys; **BE-01b** registration with live Turnstile keys. The
  previous wording ("one login/register run") would have let
  either flow's pass close the item; both flows verify captcha
  on separate code paths, so both are required.
- Confidence: high.

---

## Frontend

### FE-01 — Mobile target deferred (platform shell separation only)
- Missing: Dioxus mobile (iOS/Android) build/target. Initial targets are Web + desktop (WebView shell) only.
- Evidence: PLAN §0 item 9 "mobile comes later", §3.1 "mobile is out of the initial scope… only the shell separation is preserved", §4 Phase 2.
- Why deferred: Explicit user decision 2026-11-27; web+desktop first.
- Unblocks: User re-prioritising mobile; shell separation is already kept.
- Sub-entries (patch 83): **FE-01a** iOS target; **FE-01b**
  Android target. Shipping one mobile platform narrows FE-01 to
  the other; it does not close it. A platform can leave the list
  only as N/A by maintainer decision with the mobile claim
  narrowed to match.
- Confidence: high.

## Agent

### AG-09 — Live device-read verbs: implemented (patches 38, 95); live re-test remains (modem reads decided by design)
- Implemented (patch 38): `get-device-os-routes` returns the host's `ip -json route show` tables (v4 + v6, entries passed through; any failure degrades to `[]`). `get-device-logs` reads the journal for the whitelisted filters (`fwagent` → reflexion-agent, `agentui` → reflexion-agent-ui, `vpp` → vpp, `ospf` → frr, `syslog`/`all` → unfiltered journal; `lines` parsed from its string form, default 100, clamped to 500) and answers an error for filters with no collector (`dhcp`, `hostapd`, `application_ids`, `application`, …) so the backend emits its filter-specific failure instead of a fake empty success. `get-bgp-status` passes `vtysh -c "show bgp summary json"` through on the FRR plane (vtysh absent/failing/malformed → `{}`). `reset-lte` / `modify-lte-pin` fail instead of returning fake success shapes (since patch 58 the failure names the kernel-delegation policy). Collectors live in `edge/agent/src/sysinfo.rs` (pure parsers + thin `Command` runners, all fast and bounded — the channel handler is synchronous).
- Implemented (patch 95): (1) `get-device-packet-traces` on a VPP dataplane runs the original agent's sequence (`clear trace` → `trace add <input-node> N` → bounded wait → `show trace max N` → `clear trace`, header line dropped) through vppctl. Input nodes are per attachment — `af_xdp-input`/`af-packet-input` (both present in the pinned VPP build's plugins) for VPP+AF-XDP, the original's `dpdk-input`/`virtio-input`/`vmxnet3-input` set for VPP+DPDK — tried in order, a node the running VPP rejects is skipped, and no node accepting is a named error, never a fake empty list. Two deliberate differences from the original: `packets` (default 100, max 1000) and `timeout` (default 5 s, max 7 s) are clamped so the verb fits the backend's 10 s channel wait, and the trace is cleared after capture so tracing is off unless a request is collecting (the original left it armed). Non-VPP planes keep the documented `[]`. (2) `get-bgp-status` on the zebra-rs plane reads `vtyctl vtysh -c "show bgp summary json"` (the read surface the apply path already uses for `show running-config`), falling back to parsing the text table into the same summary shape when no JSON object is answered; any failure is `{}`. Whether zebra-rs 26.12.1 answers the JSON form, and the exact text-table layout, are live-verification points (P6-15e), not assumptions baked into the shape. (3) The LTE/WiFi verbs: **decided by design** (AG-08 kernel delegation, patch 58) — not a remainder. `get-lte-info` / `get-wifi-info` keep the backend's no-modem shapes permanently (generic kernel interface state remains available through the ordinary interface reads), and `reset-lte` / `modify-lte-pin` fail naming the policy instead of implying missing hardware.
- Remaining: live re-test only. The trace sequence and node names, and the zebra-rs BGP read surface, are implemented against the original agent's shape and the pinned VPP build's plugin contents, with fake-runner unit tests. Tranche 16 (2026-12-20, single-VM netns scope) ran P6-16a as **PARTIAL** (real trace rows via `af_xdp-input`, disarm confirmed; no-traffic empty list and iperf-traffic trace unproven), and tranche 17 (2026-12-20, same scope) ran it again as **PARTIAL**: in a quiet window (peer FRR stopped, DIA static removed) `GET /traces` returned HTTP 200 with `traces:["No packets in trace buffer"]` -- the no-traffic response separated from background traffic for the first time, but not the empty list `[]` itself; during traffic it returned real trace rows (`af_xdp-input`, lab interfaces), though the P6-11b leg was down so iperf itself never established and capture centred on control/ping attempts; disarm was confirmed afterwards (`show trace`: no packets in buffer). AG-09a.1 does not pass. Patch 153 makes an empty trace answer the empty list in code. Tranche 18 (2026-12-20 night, same scope) ran P6-16a again as **PARTIAL**: the no-traffic empty list itself was confirmed for the first time (`{"traces":[]}` HTTP 200 twice in a quiet window, patch 153 confirmed live; the leg's first call captured one background IPv6 multicast packet and returned a real trace row, so it was not no-traffic), ping traffic returned real trace rows (Packets 1-10, `af_xdp-input`, lab interfaces) with disarm confirmed afterwards (`show trace`: no packets in buffer), but during iperf traffic (408-529 Mbit/s) the verb returned `traces:[]` three times and manual vppctl under the same conditions also captured no iperf data packets (only BGP keepalives on the punt path) -- so this is VPP-side capture behaviour, not verb formatting/parsing, recorded as new defect candidate F49 with the mechanism unproven. Forwarded-packet traces ending at the first two nodes (`af_xdp-input` -> `ip4-sv-reassembly-feature`) were also observed, and the tranche-18 judgment was PARTIAL. F49 probe (2026-12-21, pinned VPP 27.02 local, VM not contacted; maintainer decision probe-first): not a verb defect. The live VPP is main-thread only (`vpp_workers` default empty; every tranche-18 `show trace` has only the thread-0 header), and locally with workers `show trace` prints every thread buffer while the verb passes the whole output through, so there is no thread-0 read-miss. On the substitute input node pg-input (af_xdp-input unavailable locally: no CAP_NET_ADMIN/CAP_NET_RAW), NAT44 forwarding streams captured exactly the arm count at 128 B and 1514 B, rates to 200000 pps, arm counts 10/100/1000, armed mid-stream, dual-armed as the verb does, and with an established NAT44 session -- rate, size, count, ordering, dual-arm and session state do not suppress capture, and a filled buffer returns full, never empty. Arming ethernet-input/ip4-input captures nothing: tracing arms only at input nodes, so af_xdp-input is the only arm point and there is no downstream workaround. F49 is therefore VPP AF-XDP-input capture behaviour at high-rate/full-size forwarded traffic (the exact mechanism inside af_xdp-input, and rate-versus-size separation on that path, remain unproven locally; an optional next-tranche discriminator -- arm 1000 during iperf, small-packet high-rate, full-size low-rate -- may separate them and is not a pass condition). Maintainer decision (2026-12-21): AG-09a.1 acceptance is narrowed to ping-rate capture -- real trace rows under traffic, no-traffic empty list, disarm -- matching the original agent's trace contract, which carries no rate guarantee; high-rate capture is explicitly not guaranteed. All narrowed criteria were confirmed in tranche 18, so **AG-09a.1 passes in the single-VM netns scope** on that evidence. AG-09 stays open on a.2 (DPDK) and b (zebra-rs). The zebra-rs BGP read surface has still not run against a live zebra-rs.
- Evidence: `edge/agent/src/sysinfo.rs` live-read collectors and their parser tests; `edge/agent/src/client.rs` dispatch and the rewritten `runtime_reads_answer_the_empty_shapes` handler test; `backend/src/generic.rs` device sub-resource routes (`device_logs`, `device_traces`, …).
- Why deferred: Phase 3 closed the *backend* side of these operations against the fork's shapes; the agent-side collection was left as stubs. Patch 38 closed the half that is collectable from the host today; the remainder each waits on something outside the agent (a live VPP, a zebra-rs surface).
- Unblocks: a Phase 6 live session re-testing the implemented verbs — traces on each VPP attachment (P6-16a/b) and the zebra-rs BGP read with a session Established (P6-15e). For LTE/WiFi, nothing — decided by design in AG-08. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-15 step 3 and P6-16, rewritten by patch 95 from surface capture to verb re-test.
- Sub-entries (patch 83): **AG-09a.1** packet traces on
  VPP+AF-XDP (sequence verified, verb implemented; **PASS**
  in the single-VM netns scope on tranche-18 evidence under
  the 2026-12-21 narrowed acceptance -- no-traffic
  `traces:[]` confirmed twice in a quiet window (patch 153
  confirmed live), ping-rate traffic returned real trace rows
  with disarm confirmed; iperf high-rate capture absent in
  verb and manual vppctl alike is F49, probe-proven
  2026-12-21 to be VPP AF-XDP-input capture behaviour, not a
  verb defect, and high-rate capture is not guaranteed);
  **AG-09a.2** packet traces on VPP+DPDK (same three steps —
  the trace node names and input arc differ by attachment, so
  an AF-XDP sequence does not prove the DPDK form, or vice
  versa); **AG-09b** `get-bgp-status` on zebra-rs (surface
  verified, verb implemented, re-tested). Kernel/cradle traces
  are N/A: the verb's non-VPP form is the documented `[]`, not
  a missing implementation. The FRR form of `get-bgp-status`
  is already implemented (patch 38) and is not a sub-entry.
  AG-09 closes only when a.1, a.2 and b have all passed
  their live re-test; a.1 has passed as above, a.2 and b
  remain, and the patch-95 implementation alone passed
  none of them.
- Confidence: high.

### AG-11 — NetworkManager channel for kernel-owned interfaces: implemented (patch 99); live hardware bring-up remains
- Implemented (patch 99, maintainer instruction 2026-12-13): the permitted NetworkManager channel, scoped by the fork model as found — WiFi is an access point (`configuration.{"2.4GHz","5GHz"}`: `enable`, `ssid`, `password`, `operationMode`, `channel`, `securityMode` open/wpa-psk/wpa2-psk, `hideSsid`, `region`) and LTE is a modem bearer (`configuration`: `enable`, `apn`, `auth`, `user`, `password`, `pin`; the `add-lte`/`remove-lte` verbs carry the same fields plus `metric`). A kernel-owned interface carrying a non-empty configuration is designated for NM bring-up: the translator renders one typed NM connection into the plan (AP mode with band/channel/SSID/security, GSM with APN/credentials/PPP-auth refuse switches, addressing included — DHCP `auto`, static `manual`, unaddressed family `disabled`) and emits no host `ip` commands for it; an interface without a configuration keeps the AG-08 plain host form and `nmcli` is never invoked, so NM is a dependency only where designated. `add-lte` with an APN upserts the same GSM connection; without one it keeps the AG-08 policy answer. Dual-band enable, enabled-without-SSID/APN, short PSK and unknown security/auth values are translation errors. Counted degradations, noted in the plan: WiFi `region` (host-global regulatory domain, not per-connection) and `operationMode` (band only) are not applied.
- Convergence and safety: `nmcli` subprocesses through the existing command-runner seam (no new dependency; D-Bus was weighed and rejected for dependency cost). The real target converges the plan's connections against its own record (`nm-connections.json`, mode 0600 — it carries the secrets): only agent-created `reflexion-<dev_id>-wifi|gsm` connections are created, recreated on change, or deleted on retraction (down-then-delete, already-absent is success); a same-named operator connection refuses the apply rather than being adopted; a connection bound to the management interface (configured or detected, F5) is refused before anything is programmed; NM absence is a named error naming the Ansible opt-in, only when a connection is designated or recorded. Secret property values never render in plan text, `Debug`, notes or errors. Edge Ansible gains the opt-in `edge_networkmanager` (default off, like `edge_docker`/`edge_strongswan`): installs `network-manager`, renders a conf.d drop-in (`no-auto-default=*`, designated management interface unmanaged) before starting the unit, teardown removes drop-in and package only when provisioned.
- Remaining: live bring-up on real WiFi/LTE hardware only. Nothing here has run against a real radio or modem: whether NM accepts the rendered AP/GSM property sets on the target hardware, whether the modem presents a netdev NM can drive, and association/bearer behaviour are Phase 6 verification. The boundary stands: no modem-specific tooling of the agent's own (ModemManager/QMI/AT) — NM's modem handling is the permitted kernel delegation.
- Evidence: `edge/agent/src/nm.rs` (convergence + fake-runner tests), translator fixtures in `edge/agent/src/edge.rs`, redaction/diff tests in `sync.rs`, target tests in `realtarget.rs`, Ansible opt-in in `ansible/edge/` (YAML-validated; no live playbook run).
- Sub-entries (patch 83): **AG-11a** WiFi bring-up through NetworkManager (implemented; live AP association on real hardware remains); **AG-11b** LTE/modem-as-kernel-device bring-up through NetworkManager (implemented; live bearer on a real modem remains). Implementing one form did not close the other, and neither closes on code alone: the parent closes when both have passed live, or when the maintainer records a form as N/A (out of scope) — not by silence. The headline count is unchanged (21 parents).
- Confidence: high.

## Edge and dataplane

### ED-02 — Real-traffic / real-VM validation (Phase 6) — the umbrella open item ★ core item
- Partially validated (patch 121 reflection of tranches 1-7, patch 128 reflection of
  tranche 8, patch 134 reflection of tranche 9, patch 136 reflection of
  tranche 10, patch 140 reflection of tranche 11, patch 143 reflection of
  tranche 12, patch 146 reflection of tranche 13, patch 166 reflection of
  tranche 19 and patch 170 reflection of tranche 20, 2026-12-13 to 2026-12-22,
  single-VM netns variant: clients/peer as namespaces in the maintainer's VirtualBox VM,
  virtio/veth medium, management workflow throughout). The legs actually run and their final
  verdicts are recorded per sub-entry below and in the tranche summary at the end of this
  entry; everything not named there was not run and remains missing. Patch 83 sub-numbering:
  ED-02a–ED-02i are the topical sub-items that already existed (ED-02i is new — the applications
  legs were assigned to ED-02 by the runbook but appeared in no sub-item); beneath each, dotted
  sub-entries are the required variants, in the fixed plane order **.1 kernel, .2 VPP+AF-XDP,
  .3 VPP+DPDK, .4 cradle** where that order applies. ED-02 closes only when every required
  dotted sub-entry below has passed (N/A entries excepted, with their reasons). Passing the
  kernel path does not pass the DPDK/VPP path, or vice versa; the single-VM netns variant can
  pass .1/.2 sub-entries (medium recorded) but never .3, ED-02a.5, ED-02c.2 or ML-04a.
  - ED-02a End-to-end traffic through the edge — forwarding/NAT/firewall, IPv6 and tunnel
    traffic now observed on the kernel and VPP+AF-XDP variants (below); the LAN-NAT and QoS
    legs ran in tranches 8-13 (2026-12-16 to 2026-12-19) with P6-06b, P6-06c and
    P6-07c passing
    (below); the IKEv2 legs ran in tranches 11-13 (P6-13a FAIL F40 in tranche 11,
    PASS in tranche 12; P6-13e FAIL F39, then F42, then F44/F45 in tranche 13;
    P6-13b ran in tranche 19 as PARTIAL and its kernel form PASSed in
    tranche 20, below); P6-07b then PASSed in tranche 14 (F43 fix
    confirmed live, patch 148 reflection) and P6-13e PASSed in tranche 15
    (F45 fix confirmed live, patch 149 reflection), so ED-02a.2 has no
    remaining legs in the single-VM netns scope and ED-02a.1's
    single-VM remainder is closed, while ED-02a.1 remains partial on
    the multi-VM certificate legs below and ED-02a as a whole stays open on the
    .3/.4/.5 variants. Each variant requires the
    full topical set in that variant's form: forwarding, NAT (masquerade), firewall deny/restore,
    IPv6 forwarding, tunnels, LAN-NAT 1:1, QoS form, IKEv2 form (see runbook P6-03–P6-07,
    P6-12, P6-13). Previously the coverage map closed ED-02a on P6-03/04/05/12 alone, silently
    omitting the LAN-NAT, QoS and IKEv2 legs the runbook assigned to it, and no leg named the
    AF-XDP or cradle variant at all.
    - ED-02a.1 kernel (nftables NAT/firewall/LAN-NAT, VXLAN and GRE+xfrm tunnels, tc HTB QoS,
      strongSwan IKEv2 — PSK and certificate forms are separate runbook sub-entries P6-13a/b,
      both required). **Partial**: P6-03c (forwarding/NAT/firewall), P6-04c (IPv6) and
      P6-05c/d (VXLAN, GRE+xfrm tunnels) PASS, tranche 3 (2026-12-14), no workarounds.
      P6-06c (LAN-NAT 1:1) PASS in tranche 9 (2026-12-18) with the same saved rule as
      the AF-XDP leg — the patch-126 unified shape, F30 fix confirmed live (bidirectional
      ping/iperf3, repeated apply idempotent, clean retract); the tranche-8 kernel-form
      pass was not carried forward. P6-07c (tc HTB QoS) PASS in tranche 10
      (2026-12-18; F35 fix confirmed live: EF/AF11 marking with ECN preserved,
      checksums clean, TCP completes, clean retract), and the reverse-policer
      distinction (F37, fixed in patch 135) PASSed in tranche 11 (2026-12-19:
      low ~21.8 vs high ~54.3 Mbit/s, EF tos 0xb8, AF11 tos 0x28, ECN
      preserved, bad cksum 0, TCP completes; P6-07c no regression).
      P6-13a (strongSwan IKEv2 PSK) FAIL in tranche 11 (F40: syncgen
      `integ-alg` vs agent `integr-alg` spelling mismatch, apply failed by
      name) and PASS in tranche 12 (2026-12-19; F40 fix confirmed live:
      SA ESTABLISHED / CHILD INSTALLED AES_CBC-256/HMAC_SHA2_256_128,
      bidirectional tunnel ping, ESP counters rising both ways, clean
      retract; the Ansible strongSwan default set also PASSed there with
      no override, F38 confirmed live). Credential provisioning is now
      implemented (maintainer decision 2026-12-21, option A
      original-faithful; patches 161-163): the agent generates the
      RSA-4096 self-signed pair on-device via the openssl CLI
      (CN=machineId, 360 days, private key 0600 and never off-device,
      in a plan, or in a log), renders local.certs (strongSwan) and
      the VPP ikev2_set_local_key load, and the backend triggers
      generation at apply and on an hourly rotation sweep (30-day
      window), stores IKEv2.certificate/expireTime/jobQueued, and
      redistributes by two-stage modify-tunnel (responder peers,
      initiator peers, then the device itself). Tranche 19
      (2026-12-21) ran P6-13b as PARTIAL: generation, storage and
      secrecy passed live (RSA-4096, subject=issuer=CN=machineId,
      key 0600 on-device only, backend stored only the public
      certificate/expiry), but negotiation failed as new defect
      F50 -- identity form only. Kernel strongSwan presented
      CN=<machineId> (no local.id) against a bare-machine-id
      remote.id (FQDN identity absent from the CN-only
      certificate): no matching peer config, AUTH_FAILED even
      kernel-to-kernel; CN= on both sides established with ESP
      on the wire, proving certificate/key/TS/ESP sound. The
      VPP form presented fqdn <machineId> locally and the
      qualified remote id, with no CERT payload, so a strongSwan
      peer could not trust it; VPP-to-VPP was unproven. F50 is
      fixed in code (patch 164) and confirmed live in tranche 20
      (2026-12-22): P6-13b kernel PASS -- the rendered
      `remote.id` was `CN=p6-peer-machine`, both ends
      ESTABLISHED/INSTALLED with mirrored CN= identities,
      bidirectional tunnel ping 3/3, iperf ~211/217 Mbit/s, ESP
      counters rising from zero, idempotent re-apply holding the
      SA, secrecy re-confirmed (key 0600 on-device only, no
      private key in the plan, backend storing only
      certificate/expireTime/jobQueued), and a clean retract
      (SA, rendered config, remote certificate and tunnel device
      gone; charon's lingering connection definition is the
      known ED-10 swanctl no-unload limitation, not a new
      defect). The identity rendering is:
      strongSwan remote.id renders CN=<remote-device-id> in
      certificate mode (local.id stays absent, PSK unchanged),
      and VPP renders BOTH ids tunnel-qualified fqdn
      (<machineId>-<tunnel>), restoring the original's mirror
      form the pre-F50 bare local id broke. SAN decision: none
      added -- the original openssl form (-subj '/CN=<machineId>',
      no -addext, fwikev2.py) is kept, already-provisioned
      certificates keep working without waiting out the 30-day
      rotation window, and VPP matches ids exactly and verifies
      the signature against the pinned certificate file, never
      the subject, so its qualified FQDN needs no SAN. Recorded
      limitation: kernel-to-VPP certificate tunnels still cannot
      negotiate (qualified FQDN without CERT payload versus
      CN=<machineId> expectation, both directions); that
      combination has no original form and awaits a maintainer
      decision if required. ED-02a.1's single-VM remainder is
      therefore closed; it stays partial on the remaining
      multi-VM legs -- VPP-to-VPP certificate negotiation and
      full redistribution proof under both-ends management
      (ED-02a.5) -- with the kernel-to-VPP certificate
      limitation above standing, 21 parents unchanged. The AF-XDP form of the same leg was also
      PARTIAL in tranche 19: local-key first load and
      re-set, signed IKE_AUTH reaching the peer, and a
      clean retract (no profile/SA/GRE residue, remote
      certificate removed) are proven live; negotiation
      against the strongSwan peer failed on the same F50
      identity form, and VPP-to-VPP remains unproven
      (multi-VM). The optional `wanNatEnabled=false`
      confirmation leg was not run in tranche 19 (time
      allocation; not a pass condition) and was confirmed in
      tranche 20 in the plain-DIA control configuration
      (reverse-initiated ping reachable with NAT off). Observation, no
      defect number: the first DIA apply after the plane
      switch timed out twice (HTTP 502, device did not
      respond in time) while the interface/profile had in
      fact applied; a re-apply returned 200 -- the same
      first-apply timeout shape seen in tranche 18.
    - ED-02a.2 VPP+AF-XDP (VPP NAT/firewall, LAN-NAT plugin, QoS applied subset, VPP ikev2).
      **Complete in the single-VM netns scope** (all legs PASS; see the
      tranche-14/15 reflections above): P6-03b (forwarding/NAT/firewall) and P6-04b (IPv6) PASS, tranche 5
      (2026-12-15); P6-05b (ported VXLAN tunnel, create/traffic/delete/re-apply, default-MSS
      both directions) PASS, tranche 7 (2026-12-16). P6-06b (LAN-NAT plugin) PASS in
      tranche 10 (2026-12-18; F33 redesign confirmed live incl. the previously
      unprobed FRR dummy-route and linux-cp parts, identity mapping, bidirectional
      traffic, clean retract, and the F26 arc single-entry check on re-attach) and
      P6-07b (QoS applied subset) FAIL in tranche 10 (F36: apply 200, both classify
      forms present, hits 0 on every table) and again in tranche 11
      (2026-12-19) as F36 mechanism 2: binding readback correct and
      `ip4-policer-classify` processed 43,752 packets, yet hits 0 on every
      table and DSCP 0 — the AF-XDP packet placement misses the
      `b->data`-anchored classify window; the dual-window fix landed in
      patch 139, and VLAN-tagged interfaces remain a known limitation
      from F34. In tranche 12 (2026-12-19) P6-07b FAILed again as F41:
      hits only on the skip-17 tables (skip-1 all 0), confirming the
      256-byte offset live, and the inbound policing distinction worked
      (low ~10.5 vs high ~65.6 Mbit/s), but DSCP marking never reached
      the wire (tos 0x0 both flows) despite rising conform counters —
      the policer mark write is suspected `b->data`-anchored. In tranche 13
      (2026-12-19) P6-07b FAILed again as F43: qos-on apply 200, dscp-mark
      rules installed and marked counters rising, but QoS enablement
      stopped traffic (SYN retransmits only, ping 100% loss, WAN capture
      empty, NAT44 non-SYN/unsupported-ICMP counters rising), DSCP not on
      the wire, policing/ECN/checksum unmeasured, qos-off retract clean;
      the mechanism (policer-classify opaque write clobbering the
      sv-reassembly cache after the mark node reordered the arc) is fixed
      in code in patch 144, live re-validation pending tranche 14.
      P6-13e (VPP ikev2) FAIL in tranche 11 (F39: proposal rendering
      unparseable by the pinned VPP, profile survived retraction), again
      in tranche 12 as F42 (profile syntax/key size confirmed live, IKE_SA
      ESTABLISHED and CHILD INSTALLED, but every ESP packet dropped with a
      crypto engine error and the profile retract residue persisted), and
      again in tranche 13: `vpp-crypto-engines` installed and engines
      registered, SA up, ESP counters rising, crypto error 0 and retract
      clean with no profile/SA residue (the F42 crypto and F39 residue
      sub-results confirmed live, not a leg pass), but tunnel traffic
      unreachable in both directions (separate finding F45, mechanism
      unproven, tranche-14 capture list recorded), and attempts 1-2 hit
      F44 (FRR watchdog restart racing the apply; linux-cp route not
      returning to the VPP FIB), fixed in code in patch 145 pending
      tranche 14. P6-07b then PASSed in tranche 14 (2026-12-19; F43
      fix confirmed live: DSCP EF/AF11 on the wire, ECN preserved, bad
      checksum 0, skip-17 classify hits, policing distinction, arc
      order read back, retract/re-apply clean) and P6-13e PASSed in
      tranche 15 (2026-12-20; F45 fix confirmed live: SA up, tunnel
      ping/iperf both directions, ESP encrypt 7,181 / decrypt 81,585,
      crypto error 0, no `ip4-local` unknown-protocol increase, gre0
      rx rising, 10.100.0.5 resolved, second apply idempotent,
      retract clean with DIA recovery). Remaining: none.
    - ED-02a.3 VPP+DPDK (same VPP forms on the DPDK attachment). **Not run**: convergence
      (P6-01a) and binding (P6-02a, partial) only; the traffic legs P6-03a/04a/05a and the
      LAN-NAT/QoS/IKEv2 legs P6-06a/07a/13d need a multi-VM or hardware topology — the
      single-VM netns variant cannot pass them.
    - ED-02a.4 cradle (native bridge forwarding; tunnels/firewall/LAN-NAT in the disclosed
      kernel-hybrid form; tc HTB QoS; strongSwan IKEv2). The runbook previously made the
      cradle run an optional smoke that closed nothing; it is now a required variant.
      Tranche 35 ran the topical set: A2 IPv6 PASS; A1 NAT/firewall FAIL (F76),
      A3 tunnel FAIL (F77), A4 LAN-NAT FAIL (F76), A5 QoS FAIL (F79), A6 PARTIAL,
      A7 IKEv2 FAIL (F78). ED-02a.4 does not pass and is not closed.
      Tranche 36 probe: guard/F81 established, F76 bridge core established
      (deny iifname rendering correction required, LB not distributing),
      F77 not established, F78 SA only; ED-02a.4 still does not pass.
      Tranche 37: guard/masquerade/punt/QoS/steering/bridge/transition
      PASS, deny/LAN-NAT/inbound PASS under a verification build,
      port-forward FAIL (F82, fixed in patch 225, re-verification
      pending), transition leak window disclosed; ED-02a.4 still does
      not pass and the guard is not lifted.
      Tranche 38: F82 resolved live on cradle/kernel/AF-XDP
      (port-forward/nat1to1 PASS, edgeAccess PARTIAL with other-WAN
      pass-through on every plane, semantics decision pending),
      leak-window mechanism proven on the nft rebuild (fixed in
      patch 227, re-quantification pending), AF-XDP withdrawal
      FAIL (F83, fixed in patch 228, re-verification pending);
      ED-02a.4 still does not pass and the guard is not lifted.
    - ED-02a.5 managed-both-ends shape: two registered reflexion edges applying mirrored
      configuration from one backend (tunnel both ends, per-edge policy direction). The
      single-VM variant's plain-Linux peer cannot pass this sub-entry. **Not run**.
  - ED-02b Multilink under traffic: per-packet counters moving, enforcement direction, fallback
    under traffic, quality-driven re-selection, carrier-down failover. Sandbox traffic injection
    was blocked (tap `TUNSETIFF` not permitted; packet-generator stream syntax rejected on both
    26.06 and 27.02), so only ml-core unit tests + live control plane were verified.
    - ED-02b.1 kernel route-level steering (incl. quality re-selection and IPv6 steering;
      load balancing in its disclosed ECMP form).
    - ED-02b.2 VPP+AF-XDP plugin form (mirrors ML-01a).
    - ED-02b.3 VPP+DPDK plugin form (mirrors ML-01b).
    - ED-02b.4 cradle steering (ED-08, patch 98): zebra-rs static-route injection form —
      quality re-selection, carrier-down failover, IPv6 steering, ECMP form, and the
      tunnel-link egress question (kernel tunnel device is not an eBPF port). Required
      since ED-08a/b are implemented; previously N/A while no steering form existed.
      Tranche 35: B1 multilink core PASS, B2 quality PASS, B3 carrier PASS,
      B5 ECMP PASS, B4 IPv6 multilink PARTIAL (priority leg unproven, lab peer
      address loss), B6 tunnel egress blocked on the A3 FAIL. ED-02b.4 does not
      pass as a whole and is not closed.
    - Tranche 20 (2026-12-22, single-VM netns scope) ran the AF-XDP
      multilink core legs as FAIL (finding F52 below): the policy
      installed (apply 200, fwabf policy/label present) and the
      matched/applied counters and label hits moved in priority
      and swap order, but steered traffic blackholed -- ping 100%
      loss both directions in priority, swap, carrier-down/up and
      after idempotent re-apply, iperf unable to connect, nothing
      captured on either WAN or the LAN at the peer, no error-drop
      increase, only `ip4-arp` "ARP requests resolved" +1 per
      ping. Carrier-down failover was absent: hits kept rising on
      the down WAN (+17) and never moved to the other. The plain
      DIA control (both WANs, NAT off, no policy) was healthy
      (ping both directions, iperf3 -P8 333 Mbit/s, and the
      `wanNatEnabled=false` reverse-initiated reachability
      confirmed there), and retracting the policy restored
      traffic. ED-02b.2 / ML-01a do not pass; F52 is fixed in
      code in patch 167, live re-verify pending tranche 21, and
      carrier-down failover remains a separate unimplemented
      design decision recorded under F52. Tranche 21
      (2026-12-22) PASSed the core re-verify (F52 confirmed
      fixed live: neighbor-unresolved ml-on, bidirectional
      traffic, priority/swap peer-captured egress, clean
      retract; F54 deletion refusal PASS alongside) with
      carrier-down observation only (failover absent
      pre-patches-172/173, host-carrier feed implemented
      there, timed leg pending tranche 22); ED-02b.2 /
      ML-01a closure is not claimed (carrier timed,
      quality/IPv6/override/load-balancing, kernel legs
      remain). Tranche 22 (2026-12-23) PASSed the
      carrier timed leg P6-09b (priority established,
      WAN-A carrier down under `ping -D -i 0.2` plus a
      long iperf3: 1.03 s reply interruption, 4 lost,
      label hits moved to WAN-B and froze on WAN-A,
      reverse ping 5/5, failback about 3 s after
      carrier up; the patches-172/173 host-carrier
      feed confirmed live); ED-02b.2 / ML-01a closure
      is still not claimed (quality re-selection,
      IPv6, override, load-balancing and the kernel
      leg remain for tranche 23). Tranche 23
      (2026-12-23) PASSed quality re-selection on
      AF-XDP (netem delay400 on WAN-A: re-selected to
      WAN-B in about 15 s, back to WAN-A about 30 s
      after removal), load-balancing (iperf3 -P 8,
      both labels took hits) and the per-policy
      override (only the tightened policy moved to
      WAN-B under mild impairment, the default policy
      stayed on WAN-A), and FAILed IPv6 multilink as
      new finding F57 (policy6 matched 113,920 /
      applied 0 / fallback 113,920, label6 hits 0 --
      plain routing only, no steering; no gateway6 in
      the original, the v6 next-hop source is a
      maintainer design decision, patch 178 names
      unsteerable rules without adding steering) and
      the kernel multilink leg as new findings
      F58/F59 (first apply 502 on the absent steering
      table; ECMP table argv position;
      priority/swap/quality worked with the table
      pre-created; fixed in code in patch 179, live
      re-verify pending; kernel carrier timed
      unmeasured). ED-02b.2 / ML-01a and ED-02b.1
      are not closed. The VPP-restart leg in
      tranche 22 was PARTIAL (finding F56 below), and
      tranche 23 ran it again as PARTIAL, F56
      continued (below).
    - Dump-reconcile note (patch 159): multilink convergence after a VPP restart
      under a running agent is implemented (dump-verified invalidation and full
      re-inject; design `docs/edge/phase5/phase5-multilink-dump-reconcile.md`).
      It worked live in tranche 20: after the restart the agent
      journal recorded the recorded state not matching the fwabf
      dump, invalidated it and re-injected the policy in full
      (counters moving again), and the watchdog restore converged
      to "saved plan restored (full sync)" about 52 s after the
      restart, through the F53 lcp race and an F44 retry. The leg
      is PARTIAL, not a pass: the first apply after the restart
      still returned 502 on the F53 interface-creation race, and
      traffic stayed blackholed by F52. F53 is fixed in code in
      patch 168; live re-verify of the restart leg (first apply
      succeeding, traffic restored) is pending tranche 21. No
      ED-02b sub-entry passes on this; ED-02b stays open.
      Tranche 21 ran it as PARTIAL on new finding F55:
      F51/F53 gone, watchdog converged in about 38 s with
      traffic restored, first apply 502ed at the backend
      10 s job timeout (fixed in code in patch 171,
      re-verify pending tranche 22). Tranche 22 ran it
      as PARTIAL on new finding F56 (below): F51/F53/F55
      confirmed gone -- the first apply ran 36.0 s to a
      named answer -- but 502ed on the F44 linux-cp
      readback with configVersion unchanged; watchdog
      restore and the second apply converged at once
      with traffic restored. F56 is fixed in code in
      patch 175, re-verify pending tranche 23.
      Tranche 23 ran it as PARTIAL, F56 continued:
      both patch-175 re-asserts fired and the routes
      never landed (502 after 35.8 s, configVersion
      unchanged); a later apply answered 200 and
      traffic recovered. The root cause is now proven
      (lcp-sync re-asserted before the linux-cp pairs
      exist, tap address sync missing; see F56 below)
      and fixed in code in patch 177, live re-verify
      pending tranche 24.
  - ED-02c DPDK PMD binding: `dpdk_mode=vm-nic` (vfio-pci whitelist). The previous wording
    ("on a real/VM NIC") let either medium close it.
    - ED-02c.1 binding on VM (virtio) NICs, surviving reboot. **Partial** (P6-02a, tranche 2,
      2026-12-14): both data NICs vfio-pci before and after reboot, hugepages present,
      management NIC on its kernel driver, agent reconnected unaided — but the
      "interfaces up with link" criterion was not met (lab NICs report link down,
      VirtualBox carrier), so the sub-entry does not pass.
    - ED-02c.2 binding on physical NICs (mirrors OP-08b; PMD, IOMMU grouping, hugepages).
      **Not run** (no physical NIC/baremetal host).
  - ED-02d FRR live application: generated FRR text applied via vtysh to a *running* FRR and read
    back (in-sandbox only `vtysh -C` syntax acceptance was reached; daemons couldn't run under
    the sandbox's capability limits). Mirrors ED-14a/b/c.
    - ED-02d.1 FRR with kernel FIB (adjacency/session, routes installed, change convergence,
      `get-bgp-status` FRR form returning live data). **PASS (P6-11a, tranche 17,
      2026-12-20, single-VM netns scope)**: with interface-OSPF only (no `ospf.custom`),
      `network 10.10.1.0/30 area 0.0.0.0` and `interface p6-wan-a ip ospf cost 10`
      rendered (G1 fix confirmed live), OSPF reached Full/DR and BGP Established, LAN
      prefixes exchanged both ways (peer RIB and local OSPF network table confirmed),
      client ping 3/3 both ways. `sendCommunity` read back in both forms (G2 fix
      confirmed live): saved `true` gave no negation line and "Community attribute sent
      to this neighbor(all)", saved `"both"` gave `no neighbor 10.10.1.2 send-community
      large` and "(extended)"; the adjacency held in both forms. Redistribution peer
      visibility was proven by the complementary leg: a redistributed static
      198.51.100.0/24 (gateway on the LAN side) appeared in the peer external table as
      `N E2 198.51.100.0/24 [10/20] via 10.10.1.1` and installed in the peer RIB as an
      OSPF route, so the redistribution mechanism works; the original 203.0.113.0/24
      shape (gateway = the peer itself) generated an AS-external LSA that reached the
      peer database but did not install in the peer external table/RIB -- split off as
      a shape-side (nexthop-is-the-peer) problem, with the mechanism inferred, not
      directly captured (no forwarding-address capture taken). `get-bgp-status` returned
      live data (Established, pfxRcd 1, pfxSnt 1), static add/remove converged without
      an FRR restart (MainPID/start time unchanged), second apply idempotent, retract
      clean apart from empty router shells, DIA recovered. This passes ED-02d.1/ED-14a
      in the single-VM netns scope only; ED-02d as a whole stays open on d.2/d.3
      (tranche 16 had judged this leg PARTIAL on G1/G2 and unproven redistribution).
    - ED-02d.2 FRR + VPP+AF-XDP (routes visible in VPP via linux-cp). **PASS
      (P6-11b, tranche 18 evidence, single-VM netns scope; maintainer
      decision 2026-12-21, patch 157)**:
      nearly every pass criterion was confirmed with no manual correction, and
      the F47/F48 fixes are confirmed live. MTU readback matched the saved
      1500 on the VPP interfaces and the linux-cp taps (vpp0 `mtu 1500`), no
      manual fix (F47). OSPF reached Full/DR and BGP Established (msgRcvd 9,
      pfxRcd 1, pfxSnt 1, live `get-bgp-status`); the ttl-1 diverted counter
      rose (baseline 3 -> 15 -> 40) while ip4-icmp-error stayed unchanged
      (row absent), with the identity mapping `10.10.1.1 vrf 0` and the
      local-control arc retained (F48). The peer prefix 192.168.60.0/24
      installed in both the kernel (proto bgp via vpp0) and the VPP FIB (via
      10.10.1.2, mtu:1500), and the peer received 192.168.50.0/24.
      Client1->client2 ping 3/3 and iperf3 completed (529 Mbit/s sender);
      change convergence, idempotent second apply (Full/Established held),
      clean retract (no flexiwan names, ACLs or dynamic routes left) and DIA
      recovery ping 3/3. Unmet: the reverse-initiated client2->client1 ping
      was 100% loss; the complementary leg determined the mechanism --
      nat44-ed-out2in-slowpath `no translation` rose 9 -> 12, exactly the
      three pings, i.e. WAN NAT44 drops unsolicited inbound initiation
      toward the LAN client. That is normal NAT semantics, but its
      consistency with a configuration that advertises the LAN over BGP is a
      maintainer judgment item; no defect number is assigned and it is
      recorded as a judgment item, not a defect. As long as the pass
      criterion "client ping both ways" is read as initiation in both
      directions it is unproven, hence the tranche-18 judgment was PARTIAL.
      Maintainer decision (2026-12-21): the reverse-initiated ping is
      accepted as NAT semantics and is **N/A** for this leg, with reason --
      in the original flexiWAN agent WAN NAT (`wanNatEnabled`, default on)
      and OSPF/BGP advertisement are independent, unsolicited inbound is
      dropped by default (`nat44_forwarding` disabled at router start),
      and inbound reachability opens only through explicit rules
      (edgeAccess / portForward / nat1to1); there is no original rule that
      an advertised prefix becomes reachable. The tranche-18 lab had
      `wanNatEnabled=True` set explicitly alongside the BGP LAN
      advertisement, so the observation is original-compatible semantics,
      not a product defect. Auto-adding identity mappings for advertised
      prefixes was considered and rejected: it would make the whole
      advertised LAN unsolicited-reachable from the WAN side, a security
      regression and an original deviation. The P6-11b pass criteria are
      therefore narrowed to forward traffic plus advertisement/convergence
      (adjacency/session, prefix exchange, kernel + VPP FIB installation,
      forward ping/iperf, change convergence, idempotence, clean retract,
      DIA recovery), all confirmed in tranche 18, so ED-02d.2/ED-14b
      **pass in the single-VM netns scope** on that evidence. A routed-WAN
      configuration that needs bidirectional initiation is expressed with
      `wanNatEnabled=false` (or explicit inbound rules); an optional
      confirmation leg with `wanNatEnabled=false` showing reverse-initiated
      ping passing may ride the next tranche -- it confirms the semantics
      reading and is not a pass condition for this sub-entry. ED-02d as a
      whole stays open on d.3 (DPDK, not run), and ED-02/ED-14 stay open on
      their other legs. (Tranche 17 had judged this leg FAIL as F47/F48 -- tap MTU 9000
      against the saved 1500, peer OPEN never reaching the tap -- with the
      F46 parts confirmed live; tranche 16 FAIL as F46.) Earlier tranches
      5-7 linux-cp evidence stands as partial evidence only.
    - ED-02d.3 FRR + VPP+DPDK (linux-cp leg on the DPDK attachment). **Not run**.
    - ED-02d.4 FRR + cradle — **N/A, with reason**: cradle requires zebra-rs.
    - G1/G2/G3 note (patch 150): tranche 16 found the physical-interface
      OSPF designation unrendered (G1), BGP `sendCommunity` silently
      dropped (G2), and the LAN NAT redistribution route-map reference
      dangling without LAN NAT (G3, accepted by the live FRR). All three
      are code-fixed in patch 150 (syncgen routing normalisation, agent
      rendering on kernel and VPP/AF-XDP FRR planes and the zebra-rs
      area entry, kind-string send-community with the bool form accepted,
      route-map skeleton whenever BGP is configured), with a
      syncgen/agent boundary audit for sibling silent drops. Live
      Tranche 17 confirmed G1 and G2 live on P6-11a (interface-OSPF-only
      adjacency, send-community both forms; ED-02d.1 PASS) and the G3
      route-map skeleton on both planes (P6-11d PARTIAL, ACL bodies
      absent -- see ED-02e); no sub-entry passed on the code fix alone.
    - F46 note (patch 151): tranche 16 P6-11b failed because NAT44
      out2in, running before `ip4-lookup`, dropped WAN-address-destined
      control unicast (BGP SYN-ACK/IKE/BFD UDP as `no translation`;
      OSPF DBD proto 89 TTL 1 forwarded as transit and answered with
      ICMP time-exceeded), so BGP stuck in Connect and OSPF in ExStart
      on AF-XDP. Code-fixed in patch 151: an address-only NAT44
      identity mapping for the WAN address (session/static precedence
      probe-verified, LAN-inbound still dropped) plus the plugin's
      `reflexion-local-control` node diverting local-destined
      non-NAT-translatable protocols to `ip4-lookup` before
      `nat-pre-out2in`. Pinned-VPP composite probe and both-pin plugin
      smoke pass; the linux-cp tap hop to FRR is unprobed locally.
      Tranche 17 confirmed the F46 parts live (identity mapping, arc,
      diverted counter, generic TCP, progress to OpenSent/Exchange) but
      P6-11b still FAILed on the new F47/F48. Tranche 18 (F47/F48
      confirmed fixed live) judged P6-11b PARTIAL on the
      reverse-initiated ping only (see ED-02d.2); ED-02d.2 does not
      pass.
    - F47 note (patch 153): tranche 17 found the linux-cp tap MTU at
      VPP's 9000 default against a saved interface MTU of 1500 — the
      `mtu` field crossed into the add-interface request but was
      consumed by nobody, a manual tap correction was reset to 9000
      by the next apply, and OSPF DBD packets advertising MTU 9000
      were rejected by the 1500 peer (Exchange/ExStart; manual tap
      MTU 1500 brought OSPF Full, routes in kernel + VPP FIB and
      ping through, mechanism proven live). Code-fixed in patch 153:
      the converter renders the MTU (default 1500, invalid values
      fail by name) onto the VPP interface before `lcp create` and
      onto the kernel device on kernel-family planes, the agent sets
      the tap side explicitly after the CLI section and reads both
      sides back (mismatch fails the apply by name before routing
      starts), and leaving the plan restores the 1500 default. The
      same-class audit also rendered the MTU for edge loopbacks,
      kernel-owned plain-form devices and explicit-MTU local taps;
      recorded gaps not fixed here: the bridge BVI MTU is fixed at
      1500 regardless of member MTU, NetworkManager-managed devices
      get a counted note instead of an MTU property, the AF-XDP /
      af-packet host netdev MTU is deployment-owned (Ansible) and
      can diverge from the saved MTU, and the stored `mtu` is
      refreshed as an inventory fact, so an operator jumbo setting
      does not survive inventory refresh until that is decided.
      MAC needs no propagation: linux-cp derives the tap MAC from
      the VPP interface (tranche-17 evidence) and no saved MAC
      configuration exists. The same patch gives the redistribution
      access-lists explicit `deny any` bodies when empty (P6-11d
      NO_MATCH journal) and makes an empty packet trace answer the
      empty list (P6-16a). Tranche 18 confirmed all three live:
      P6-11b VPP interface/tap MTU read back at the saved 1500 with
      no manual correction and OSPF Full/DR, P6-11d ACL `deny any`
      bodies retained with no new NO_MATCH journal (PASS), and
      P6-16a no-traffic `traces:[]`; P6-11b/16a still judged
      PARTIAL on other criteria (see ED-02d.2 / AG-09). F48 (BGP
      OPEN not reaching bgpd) is code-fixed separately in
      patch 154 and likewise confirmed live in tranche 18.
    - F48 note (patch 154): tranche 17 P6-11b reached BGP OpenSent
      and OSPF Exchange (the F46 identity mapping and local-control
      arc read back, generic TTL-64 TCP both ways), then the peer's
      BGP OPEN never arrived (msgRcvd 0, no ACK, retransmits; the
      record's vpp0 capture attribution is not supported by the
      interleaved captures, and the ip4-icmp-error / null-node
      counters rose by exactly the two OPEN retransmits in the
      capture window). Mechanism proven on the pinned VPP: bgpd
      sets IP_TTL 1 on the connected socket while the handshake
      rode the default TTL, and NAT44 out2in applies its transit
      TTL check before any session, static-mapping or
      identity-mapping arbitration, so every TTL-1 packet
      addressed to the WAN address (TCP/UDP/ICMP, SYN included)
      dies with ICMP time-exceeded; LAN session replies and static
      forwards at TTL 1 die the same way, at TTL 64 both
      translate. Code-fixed in patch 154: the
      reflexion-local-control node also diverts a local-destined
      (local /32 in the packet's FIB) packet at TTL 1 to
      ip4-lookup, counted separately (ttl-1 local-destined
      packets diverted to lookup); TTL above 1 keeps NAT44
      arbitration, and a TTL-1 session/static packet now punts
      to the local stack instead of drawing the time-exceeded
      (never delivered before, recorded). The fix also replaces
      the F46 node's read of the buffer ip.fib_index
      save_protocol union with vlib_buffer_get_ip4_fib_index
      (crash once TTL-1 TCP reached the node, probe-caught).
      Both-pin plugin build warning-free, composite probe pass;
      the linux-cp tap hop to bgpd was unprobed locally. Tranche 18
      confirmed the fix live: P6-11b BGP Established (msgRcvd 9,
      pfxRcd 1, pfxSnt 1, live `get-bgp-status`), the ttl-1
      diverted counter rising (3 -> 15 -> 40), ip4-icmp-error
      unchanged (row absent), OSPF Full/DR, routes in kernel + VPP
      FIB, forward client ping/iperf, idempotent second apply,
      clean retract with DIA recovery; the leg still judged
      PARTIAL on the reverse-initiated ping (see ED-02d.2), so
      ED-02d.2 does not pass.
  - ED-02e `FRR_NAME_PREFIX` on hardware: the constant `"flexiwan"` (from the original's
    `frr.config_prefix`) is assumed, not confirmed on a real device. No variant split: the
    prefix is an FRR construct; zebra-rs is N/A for this sub-item. **PASS (P6-11d,
    tranche 18, 2026-12-20 night, single-VM netns scope)**: the redistribution ACL
    bodies `access-list flexiwan-redist-bgp-acl seq 5 deny any` and
    `access-list flexiwan-redist-lan-nat-acl seq 5 deny any` were retained in the
    running-config (patch 153 confirmed live; this FRR version answers
    `show access-list` with Unknown command, so the readback is the
    running-config), no new NO_MATCH journal lines appeared in the tranche
    window (all NO_MATCH lines in the journal predate it), and the route-map
    skeleton and generated names confirmed in tranche 17 were retained. This
    passes ED-02e in the single-VM netns scope only; confirmation of the
    constant on a real device remains outside this scope. (Tranche 17 judged
    P6-11d PARTIAL -- skeleton and names retained, ACL bodies absent with
    NO_MATCH, standalone confirmation held while P6-11b failed; tranche 16
    PARTIAL on name retention and G3 acceptance.)
  - ED-02f zebra-rs YAML live readback beyond a static route (OSPF/BGP/prefix/policy YAML —
    see ED-04). Mirrors ED-04a–d; the runbook previously named no data plane for this leg.
    - ED-02f.1 zebra-rs + kernel. ED-02f.2 zebra-rs + VPP+AF-XDP. ED-02f.3 zebra-rs + VPP+DPDK.
      ED-02f.4 zebra-rs + cradle.
  - ED-02g zebra-rs apt repository end-to-end via `apt` on a real VM (see ED-05).
    - ED-02g.1 zebra-rs package. ED-02g.2 cradle-rs package (previously conditional in the
      runbook, so it could be skipped while ED-02g closed). Apt candidates matching
      both pins, installed at the pin and held, are on record (tranche 34), but no
      fresh/pre-zebra apt install or upgrade dry-run is captured, so the closure
      audit (patch 218) does not formally pass ED-02g.1/g.2 -- the formal P6-14 leg
      is a tranche-35 precondition; the direct-.deb fallback is a separate not-run leg.
  - ED-02h Edge Ansible full run + generated-plan VPP CLI syntax check on a real 26.04 VM —
    partially overtaken by the 2026-12-05 first VM run (playbook ran, bugs 15/16 found/fixed,
    backend+agent+apply path verified), but the verify-full docs still carry the pre-run status
    (see Appendix note) and the dataplane-traffic parts above remain undone. Convergence on one
    plane selection does not prove another selection's playbook path:
    - ED-02h.1 FRR + VPP+DPDK selection (the 2026-12-05 form; re-run on the current tree).
      **Passed** (P6-01a, tranche 3, 2026-12-14: normal run, plugin install + load
      verification ok, second run changed=0).
    - ED-02h.2 kernel selection. **Passed** (P6-01b, tranche 3: normal run, plane
      exclusivity stopped/disabled VPP and the vfio-bind unit, second run changed=0).
    - ED-02h.3 VPP+AF-XDP selection. **Passed** (P6-01c, tranche 3: normal run, second run
      changed=0; re-confirmed by the normal runs of tranches 4-7).
    - ED-02h.4 zebra-rs + cradle selection (zebra-rs/cradle-rs install and convergence).
      **Not run** in tranches 1-7; repeated Ansible cradle convergence runs are on
      record through tranche 34, but no changed=0 second run is captured, so the
      closure audit (patch 218) does not formally pass it -- the P6-01d idempotence
      capture is a tranche-35 precondition.
    Teardown convergence is OP-04a/b, not ED-02h.
  - ED-02i Applications live start (new in patch 83; runbook P6-17/P6-18 assigned these legs to
    ED-02 with no sub-item to close against).
    - ED-02i.1 Docker container-form addon lifecycle through the job path (remotevpn form).
    - ED-02i.2 ntopng host-resident addon, agent half (cli-injected lifecycle + tap wiring).
    - ED-02i.3 ntopng management-triggered half (backend sends the job) — currently blocked:
      the fork backend has no monitorntop logic. ED-02i.2 passing does not pass ED-02i.3.
- Evidence: `README.md` Project status — "What remains is Phase 6: verification on real hardware / a real VM — actual traffic through the multilink node, DPDK on physical NICs, the Edge Ansible run end to end"; `docs/user-guide.md` §5.3; phase5-design §9/§10; PLAN §5.38 "verification on real hardware is Phase 6", §5.52 (FRR vtysh cross-check not performed), multilink D3/D4 notes (traffic injection blocked; "leftovers handed to real hardware: forwarding and counter verification under real traffic, real-NIC/DPDK forwarding, real traffic over tunnel loopbacks, failover on carrier down").
- Why deferred: Sandbox cannot do tap/DPDK/real-NIC traffic; the user's VM work only started 2026-12-05 and its LAN segment has no peer yet.
- Unblocks: A LAN peer (second VM/host on the internal network), `vm-nic` PCI passthrough config, and Phase 6 run time. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-01–P6-21 with per-variant sub-entries (topology in section 1, coverage map in section 11). The single-VM netns variant (runbook section 12, patch 82) removes the second-VM requirement for the kernel and VPP+AF-XDP sub-entries only: clients/peer become namespaces inside the existing VM, impairment is `tc netem`; the DPDK sub-entries (.3), ED-02a.5, ED-02c.2 and performance numbers still need the multi-VM topology or hardware, and ED-02 stays open until they pass.
- Phase 6 tranche 1 (2026-12-13, single-VM netns variant) ran
  P6-01a/b/c, P6-02a, P6-03b/c, P6-04c and P6-05c/d: no
  sub-entry passed. Finding F1 (management apply generated no
  data-plane requests; registered interfaces were placeholders;
  manual name-book seeding was required) is fixed in code by
  patch 84 — backend request generation in the fork handler
  order with loud failure / counted notes, fork-normalised
  registration, live-inventory merge on connect and before
  apply, agent full-inventory reporting with gateways, and
  kernel-family name-book auto-seeding — verified by backend
  generation tests, registration/merge tests and an
  agent-acceptance test of the generated set. That unblocks
  re-running the management-workflow legs above. Finding F5
  (sync retraction was not idempotent: tunnel removal failed
  and left an FRR route resolving via the management default
  route) is fixed in code by patch 85 — full-sync replacement
  retracting displaced state routing-first (FRR, VPP API,
  VPP CLI reverse-order, host last), absent-delete /
  present-create idempotence with aggregated failures,
  partial failure recorded failed and retryable,
  translator binding of connected-subnet gateways, a
  management-interface resolution preflight, and empty
  zebra-rs document retraction — verified by sync-engine,
  translator and real-target tests including the tranche-1
  tunnel-removal scenario. Findings F3/F4 (kernel plane did
  not enable IPv4/IPv6 forwarding, dropped `addr6`, and
  generated no general LAN NAT masquerade) are fixed in
  code by patch 86 — plan-carried forwarding sysctl intent
  with prior-value record/restore in the real target (Edge
  Ansible owns the persistent baseline), `addr6` host
  programming, LAN-subnet masquerade bound to each
  NAT-enabled WAN (original default on, `wanNatEnabled`
  opt-out and pool addresses passed through by the
  backend), a management-interface NAT refusal, cradle
  rendering parity with the disclosed nftables fallback,
  and the VPP planes' general NAT44 feature + interface
  pool address — verified by translator, real-target and
  backend generation tests. Finding F6 (the reflexion VPP
  plugins were in neither the release tarball nor the Edge
  Ansible deployment, and the agent dumped LAN-NAT plugin
  state on every VPP apply, failing a DIA set mid-apply
  after partial programming) is fixed in code by patch 87
  — plugins built into the edge tarball against the pinned
  VPP tree with a manifest recording the build and
  per-plugin sha256 (explicit declared skip without a
  tree; CI building them is OP-07f), Edge Ansible manifest
  validation against its pin before any install/restart,
  checksum-verified install into VPP's plugin directory,
  startup enablement, post-restart `show plugins`
  verification and teardown removal, and agent-side
  conditional plugin use with a message-table preflight
  that fails cleanly naming the missing `.so` — verified
  by agent tests (rule-free apply on a plugin-less VPP,
  preflight refusal with nothing programmed, marker
  convergence), packaging fixture tests including a real
  build against the pinned tree, and Ansible
  syntax/render/manifest-refusal checks. Finding F2 (DPDK
  vfio-pci binding did not survive reboot: module load and
  driver_override binding were playbook-runtime only, and
  VPP started interface-less) is fixed in code by patch 88
  — modules-load.d for vfio-pci, a reflexion-vfio-bind
  oneshot binding the configured devices convergently and
  idempotently before VPP (management interface refused by
  designation or default-route carriage, absent device
  named), a vpp.service drop-in requiring that unit so a
  bind failure fails VPP loudly, vm-nic-with-no-devices
  refused up front, and teardown removing the persistence
  before unbinding to kernel drivers; hugepages were
  already persistent via sysctl.d. Verified by Ansible
  syntax/render checks and a fake-sysfs script test
  (bind, idempotent re-run, absent/management/default-route
  refusals, convergence removal). Finding F7 (tunnel
  statistics) still gates its sub-entries, so ED-02
  remains open with every dotted sub-entry unpassed; live
  re-validation of F1–F6 (P6-02a reboot leg included) is
  the next tranche.
- Phase 6 tranche 2 (2026-12-14, single-VM netns variant) ran
  the DPDK, kernel and AF-XDP legs with manual workarounds
  where the playbook could not complete: P6-01a (DPDK
  convergence) and P6-01c (AF-XDP convergence) failed on two
  new Edge Ansible defects — F12 (plugin install passed the
  manifest's `sha256:<64 hex>` to `ansible.builtin.copy`'s
  SHA1-only `checksum`, so it always failed despite an
  intact transfer) and F13 (the `show plugins` verification
  `until` expression crashed on the output's blank line and
  mis-parsed the numbered entries, so it could never pass)
  — while P6-01b (kernel convergence), P6-03c/04c (kernel
  forwarding/NAT/firewall and IPv6, with a recorded F14
  workaround) and the P6-02a binding+persistence criteria
  (except link, a lab-carrier limit) were met in the
  tranche record. Findings F12/F13 are fixed in code by
  patch 108 — sha256 verified after the copy via `stat`'s
  `checksum_algorithm`, plugin names extracted from
  numbered/unnumbered `show plugins` output in the shell —
  verified by `scripts/test-vpp-plugin-ansible.sh`, which
  extracts the real tasks from `setup.yml` and runs them
  against stub plugins and a stub `vppctl` in the
  tranche-2 output shape. No sub-entry pass is recorded
  here and ED-02 remains open: P6-01a/01c convergence
  (including second-run idempotence) is re-validated live
  in tranche 3, alongside the remaining tranche-2 findings
  F14–F16. Finding F14 is fixed in code by patch 109 —
  host-command idempotence classification is intent-gated
  and case-insensitive (the tranche-2 lowercase
  `ipv6: address already assigned.` / `address not
  found.` shapes and their v4/link/route/rule/xfrm/nft/tc
  siblings), a failed retraction rebuilds neither nft
  nor tc, tc rebuilds before nft, and a failed nft
  rebuild restores the previous table — verified by
  classification, apply→apply, retract→retract and
  failed-apply state-consistency fixtures in the agent
  tests. No sub-entry pass is recorded here either: the
  kernel DIA/firewall re-apply legs (P6-03c/04c without
  the manual `addr6`-deletion workaround), the
  plane-switch retraction into the AF-XDP leg, and final
  cleanup retraction are re-validated live in tranche 3,
  alongside F15/F16. Finding F15 is fixed in code by
  patch 110 — a tunnel-device route reference
  (`fwvx<N>` / `fwg<N>`, the `ifname` form the management
  workflow names) resolves in `finish` to the tunnel's
  routing host instead of being refused as an unknown
  dev_id, and a tunnel-peer gateway explicitly bound to
  the physical WAN is rebound, with a note, to the
  tunnel whose connected subnet contains it (the
  tranche-2 `ip route 192.168.60.0/24 10.100.0.5
  p6-wan-a` that never installed); unknown references
  stay refused and bindings never name anything outside
  the resulting set, so the F5 management-route safety
  holds — verified by VXLAN/GRE translation fixtures
  (explicit reference and WAN-bound forms, FRR and
  zebra-rs), unknown-interface refusals, and
  management-exclusion regressions in the agent tests.
  No sub-entry pass is recorded here either: the kernel
  VXLAN (P6-05c) and GRE+xfrm (P6-05d) legs, with the
  managed tunnel route instead of the manual injection,
  are re-validated live in tranche 3, alongside F16.
  Finding F16 is fixed in code by patch 111 — the
  AF-XDP DIA apply's unnamed `retval -126` was
  `nat44_interface_add_del_feature` (first NAT44 call
  of the sequence) answering
  `VNET_API_ERROR_UNSUPPORTED` because the pinned VPP
  loads the NAT44-ED plugin disabled and the agent
  never sent `nat44_ed_plugin_enable_disable`; the
  first NAT44 operation of a process now enables it
  (once, already-enabled -170 tolerated, deletes gated
  the same way), every binary-API error names its
  message, and the static-mapping tag is the fixed
  `string[64]` of the pinned definition — verified by
  error-context/NAT44-ordering tests against a fake
  socksvr, vppgen fixtures, and a binary-API probe of
  the extracted pinned 27.02 tree (feature/address
  -126 before enable, 0 after; re-enable -170;
  corrected static mapping 0; the VM was asleep, so
  this is not a live-VM confirmation). No sub-entry
  pass is recorded here either: the AF-XDP DIA apply
  and the P6-01c/03b/04b/05b legs are re-validated
  live in tranche 3.
- Finding F17 (Phase 6 tranche 3, 2026-12-14: every
  full sync after the first failed
  `nat44_add_del_interface_addr` with retval -81
  `VALUE_EXIST`, HTTP 502, routes never installed,
  P6-03b/04b/05b blocked) is fixed in code by
  patch 112 — a central idempotence classification
  (call + intent + retval) covering every binary-API
  call the agent makes, measured add/re-add/delete/
  re-delete against the extracted pinned VPP tree,
  plus the probe-found IKEv2/policer `string[64]`
  name and ACL-list `n_input` encoding fixes —
  verified by the table-driven audit test, NAT44
  re-apply tests against a fake socksvr, and the
  pinned-tree probe. No sub-entry pass is recorded
  here and the open count stays 21: the AF-XDP DIA
  re-apply and the P6-03b/04b/05b legs are
  re-validated live in tranche 4.
- Finding F18 (Phase 6 tranche 3, 2026-12-14: the
  AF_XDP host interfaces were left link-DOWN after
  the plane switch — XDP attached, client route
  linkdown, VPP TX syscall failures; manual
  `ip link set up` restored reachability; nothing in
  Ansible/agent brought the host netdevs up) is fixed
  in code by patch 113 — both layers, mirroring the
  ED-18a af-packet WAN preparation: the
  `reflexion-af-xdp` oneshot brings exactly the
  `edge_af_xdp_interfaces` netdevs up before VPP
  starts (boot and playbook runs, converged away on
  a plane switch and removed by teardown), and the
  agent re-asserts link-up on every apply/full sync
  from the same explicit list
  (`REFLEXION_AF_XDP_INTERFACES`), with the ED-18a
  af-packet WAN netdevs covered by the same
  apply-time re-assert; the management interface,
  `lo` and `tailscale0` are refused by name at every
  layer and an empty AF_XDP list refuses — verified
  by agent selection/re-assert/management-exclusion
  tests and `scripts/test-af-xdp-ansible.sh`
  (rendering, stub-`ip` behaviour, refusal fixtures).
  No sub-entry pass is recorded here and the open
  count stays 21: the AF-XDP legs (P6-01c/03b/04b/
  05b, link state without manual intervention) are
  re-validated live in tranche 4.
- Finding F20 (Phase 6 tranche 4, 2026-12-15: the
  tunnel leg's apply failed 502 with a VPP CLI parse
  error on `create vxlan tunnel src 10.10.1.1 dst
  10.10.1.2 src-port 4789 dst-port 4789 vni 1`; the
  pinned VPP syntax is `src_port` / `dst_port` with
  underscores, so a ported VXLAN tunnel on a VPP
  data plane could never be created, P6-05b) is
  fixed in code by patch 114 — the rendering in
  `add_vxlan` and the unit fixtures that encoded
  the hyphenated form now use the underscore form.
  Every other VPP CLI rendering in the agent was
  audited for hyphen-vs-underscore mismatches
  against the pinned tree (plugin/binary help
  strings and a local pinned-VPP probe of the
  verbatim CLI families: plan `vpp_cli` lines,
  retraction synthesis, direct `vppctl` calls, dump
  probes, trace nodes, and the custom fwabf CLI
  against its in-tree plugin): the hyphenated
  tokens that remain (`host-if`, `host-if-name`,
  `sa-in`/`sa-out`, `anti-replay-window`,
  `crypto-alg`/`crypto-key`, the `show …` probe
  names, `quality-requirements`) match the pinned
  syntax and the underscore tokens
  (`override_default_route`, `select_group`,
  `af_xdp-input`) match theirs; no other
  hyphen/underscore mismatch was found — verified
  by the corrected fixtures and the pinned-tree
  probe (hyphenated form parse-errors, underscore
  form creates the tunnel). No sub-entry pass is
  recorded here and the open count stays 21: the
  AF-XDP tunnel leg P6-05b (ported VXLAN creation
  and tunnel traffic, with re-apply) is
  re-validated live in tranche 5.
- Finding F21 (Phase 6 tranche 4, 2026-12-15: the
  linux-cp taps vpp0/vpp1 carried no addresses
  because `lcp-sync` was enabled nowhere — not in
  Ansible, not in the agent — so FRR showed
  `192.168.60.0/24 via 10.10.1.2, vpp0 inactive`,
  static routes never reached the kernel/VPP FIB,
  and the AF-XDP legs P6-03b/04b could not forward;
  the diagnostic manual `vppctl lcp lcp-sync on`
  put addresses on the taps and routes, ping
  v4/v6, NAT44 ICMP rewrite and firewall deny all
  worked — a workaround, not a pass; masked until
  tranche 4 by F16/F17) is fixed in code by
  patch 115 — both layers, mirroring F18: Ansible
  renders `linux-cp { lcp-sync }` into
  startup.conf for all three VPP planes (DPDK,
  AF-XDP, the ED-18a hybrid; `lcp create` pairs
  and FRR/zebra-rs nexthop resolution through the
  taps exist on all three, so the fix is not
  AF-XDP-scoped), holding at every VPP start, and
  the agent re-asserts `lcp lcp-sync on` at the
  head of every apply/full sync on a VPP plane,
  before anything is programmed, so a VPP started
  without that configuration (older startup.conf,
  manual start, operator `lcp-sync off`) heals on
  the next sync — the hole an Ansible-only fix
  would leave, of the same shape as F19. Mechanism
  choice: the pinned VPP 27.02 binary API has no
  message for the main sync switch (only
  `lcp_sync_unnumbered_set` in lcp.api.json), so
  the CLI is the re-assert path, run through the
  agent's existing `exec_vpp_cli` error-marker
  handling; enabling an already-enabled sync is a
  plain setter in the pinned plugin, so the
  re-assert is idempotent and unconditional, names
  no interface, and touches no host netdev (the
  management interface and `tailscale0` are never
  involved); a rejected re-assert fails the apply
  naming F21 and the line, with no plan state
  applied. Kernel/cradle plans issue no such
  command. Verified by agent tests (re-assert on
  all three VPP planes incl. re-apply and ordering
  before the plan's `lcp create`, kernel/cradle
  scoping, failure applies nothing) and the
  Ansible rendering checks
  (`scripts/test-af-xdp-ansible.sh` and
  `scripts/test-af-packet-wan-ansible.sh` render
  startup.conf for the AF-XDP, DPDK and hybrid
  planes and require `lcp-sync`). The pinned-tree
  probe limit is recorded honestly: the extracted
  tree's linux_cp plugin cannot load in this VM
  (libnl absent), so the startup.conf section and
  repeat-`on` idempotence could not be probed
  locally; the section/keyword are present in the
  pinned liblcp config function and the CLI form
  is the one proven live in tranche 4. No
  sub-entry pass is recorded here and the open
  count stays 21: the AF-XDP legs P6-03b/04b
  (forwarding/NAT/firewall and IPv6 without the
  manual lcp-sync workaround, with re-apply) are
  re-validated live in tranche 5.
- Finding F19 (Phase 6 tranche 4, 2026-12-15: after
  a diagnostic VPP restart every apply failed 502
  with `nat44_interface_add_del_feature` retval
  -126; the NAT44 plugin enable was once per agent
  process (patch 111), so a VPP restart under a
  running agent — the ED-13 watchdog scenario —
  left NAT44 disabled until the agent also
  restarted; an agent restart plus re-apply
  recovered) is fixed in code by patch 116 — the
  enable is re-asserted before every NAT44 feature /
  interface-address / static-mapping operation,
  deletes included, the F18/F21 re-assertion
  pattern; enabling an already-enabled plugin
  answers -170 `VNET_API_ERROR_FEATURE_ALREADY_ENABLED`
  (probe-measured again on the extracted pinned
  27.02 tree), already classified as success by the
  F17 central classification, so the re-assert is
  unconditional and a restarted VPP heals on the
  next NAT44 operation. F19 is the third instance
  of the once-only class (F16 enable never sent,
  F18 link-up, F21 lcp-sync), so the whole agent
  surface was audited for once-only flags and
  recorded state a VPP restart or host reset would
  silently drop. Fixed in the same patch, as small
  and clearly correct: (1) the ACL tag-to-index
  record — replacing a recorded index a restart
  invalidated answers -6 `NO_SUCH_ENTRY`
  (probe-measured), which would have failed every
  apply until an agent restart; the ACL is now
  recreated fresh and the new index recorded, other
  replace errors still propagate; (2) the
  application-identification early return — an
  unchanged desired state returned success without
  touching VPP, so a restart silently left
  classification (tables, policers, attaches)
  unprogrammed until the configuration moved; the
  recorded table indexes are now verified against
  `classify_table_ids` (probe-measured reply shape)
  and a missing table falls through to the existing
  wholesale rebuild, whose deletes tolerate
  absence. Audited and already re-asserting on a
  full sync (the watchdog restore form): QoS
  (egress-map update and marking on an absent map
  answer 0, probe-measured; policers and
  `policer_input` re-added), LAN NAT (converged
  from the plugin's own dumps), IKEv2/VRRP plan
  lines, `vpp_cli` lines, host commands including
  the nft/tc rebuilds and forwarding sysctls, FRR
  config, the zebra-rs document with readback, host
  files (content/mode compared against disk), and
  the Ansible-owned startup state (plugin enables
  and `linux-cp { lcp-sync }` in startup.conf,
  sysctl.d baselines, vfio bind oneshot) which
  holds at every VPP/host start. Same class, NOT
  fixed here, listed with severity for a dedicated
  patch: (a) high — **code-fixed in patch 159**
  (maintainer decision 2026-12-21, option (i)
  dump-reconcile; design
  `docs/edge/phase5/phase5-multilink-dump-reconcile.md`):
  convergence now reconciles the recorded state
  against the plugin policy/label dumps before
  diffing and, on mismatch, invalidates the record
  (label IDs kept, policy-ID counter never rewound,
  recorded ACLs deliberately not deleted) and
  re-injects in full under a named log line; the
  same-shape audit also fixed the quality monitor's
  hysteresis-only feed (unconditional re-feed every
  60 ticks) and recorded cradle-steering-loop /
  application install-skip instances with severity.
  Live re-validation ran in tranche 20 as PARTIAL:
  the dump-reconcile re-injected in full after a VPP
  restart under a running agent and the watchdog
  restore converged in about 52 s, but the first
  apply 502ed on F53 and traffic stayed blackholed
  by F52 (both fixed in code in patches 167/168,
  re-verify pending tranche 21); no pass claimed,
  count stays 21 parents. Tranche 21 confirmed the
  re-inject/restore live (converged in about 38 s,
  multilink traffic restored) with the first apply
  still 502ing as F55 (patch 171, re-verify tranche
  22).
  Original finding: multilink convergence diffs
  against persisted recorded state (links,
  policies, attachments, label registry, policy
  ids, ACL indexes), so a VPP restart leaves the
  fwabf plugin empty while convergence reports
  success; the dumps cover policies/labels only,
  and resetting the record interacts with label
  and policy-id allocation, so this needs its own
  design (dump-verified reprogramming or a
  connection-generation invalidation across the
  transports); (b) medium-low — a delta apply
  re-runs only the delta's host lines (nft/tc
  rebuild and sysctl re-assert only when touched),
  so an external host-state reset is healed by the
  next full sync, not the next delta; (c) low —
  NetworkManager convergence skips a connection
  whose record matches the desired state (NM
  persists connections itself, so this bites only
  on external deletion or an NM state wipe), and
  the swanctl configuration is loaded into charon
  only when the file content moves (a charon
  restart alone is not healed until the next
  configuration change). Verified by fake-socksvr
  tests simulating the restart for the NAT44
  re-assert, the stale ACL index and the appid
  rebuild, plus the pinned-tree probe (enable /
  re-enable 0/-170, stale ACL replace -6, absent
  QoS map update and mark 0, `classify_table_ids`
  empty/populated). No sub-entry pass is recorded
  here and the open count stays 21: live
  confirmation (VPP restart under a running agent,
  then apply without an agent restart, with
  re-apply) is re-validated in tranche 5.
- Finding F22 (Phase 6 tranche 4, 2026-12-15: TCP
  through NAT44 on the AF-XDP plane never connected —
  iperf3 v4/v6 timeouts, the SYN captured at client2
  with `cksum 0xd73b (incorrect -> 0xfde6)`, no
  SYN-ACK, VPP counting `ip4-local bad udp checksum`,
  while ICMP/NAT-ICMP/firewall-deny passed under the
  F21 workaround) is isolated as a **lab artifact,
  not a product defect**, and fixed in the lab by
  patch 117. Evidence chain: the captured checksum
  field was frozen at 0xd73b across retransmits whose
  TCP timestamps (and therefore correct checksums)
  changed, and 0xd73b is exactly the NAT44 incremental
  checksum update (source 192.168.50.10 -> 10.10.1.1,
  port unchanged) applied to 0xef93 — the
  pseudo-header sum alone, i.e. a `CHECKSUM_PARTIAL`
  field. The namespace kernel emitted the SYN over
  veth with tx checksum offload advertised, leaving
  completion to the receiving side; the AF-XDP
  program took the frame before the host stack could
  complete it, and VPP NAT44 updated the partial
  field as if it were a full checksum. ICMP has no
  pseudo-header and is checksummed in software, UDP
  and IPv6 TCP carry the same partial field (hence
  the bad-UDP counter and the iperf3 -6 failure with
  no NAT involved), and the kernel leg P6-03c passed
  the same NAT44 TCP because the host stack
  understands partial-checksum metadata. On a real
  NIC the sender completes the checksum on the wire
  before AF-XDP receives the frame, so no agent/VPP
  change is warranted. Patch 117 makes
  `scripts/phase6-netns.sh setup` disable tx
  checksum / TSO / GSO / GRO on every lab veth end
  (host and namespace sides, re-asserted per run,
  loud failure if it cannot), documents the mechanism
  and the pre-leg verification in runbook section
  12.3 (EN+JA), and adds a stub test
  (`scripts/test-phase6-netns.sh`); the ethtool form
  was verified against a real veth locally. No
  sub-entry pass is recorded here and the open count
  stays 21: P6-03b/04b (iperf3 v4/v6 completing, SYN
  checksum verifying at client2, with re-apply) are
  re-validated in tranche 5.
- Finding F23 candidate (Phase 6 tranche 4,
  2026-12-15, recorded without a number in the
  tranche-4 results; assessed in patch 117): with
  VPP's AF_XDP sockets bound to lab veth instances
  deleted at tranche-3 teardown, applies kept
  returning success while the data plane was dead
  (no XDP program on the current veths, ARP FAILED,
  static rx counters); an Ansible re-run at
  `changed=0` does not restart VPP and does not heal
  it. Assessment: this warrants an F23 — silent
  apply success over a dead data plane is the F18
  shape, and the production analogue (netdev
  recreated under a running VPP) is real — but the
  fix is a decision, not yet implemented: (a) agent
  apply-time check that each listed AF_XDP netdev
  carries an XDP program, failing the apply by name
  (needs the `ip -details link` / netlink form
  probe-measured on the VM first; detects, does not
  heal); (b) agent/Ansible healing by recreating the
  AF_XDP interfaces or restarting VPP on detected
  staleness (heals, but a VPP restart inside an apply
  is a large semantic step); (c) lab sequencing only
  (restart VPP after lab recreate — now the runbook
  12.3 ordering rule in patch 117, with a
  `bpftool net list` pre-leg check). Maintainer
  decision 2026-12-21: (a) detection only, no
  self-recovery. Patch 160 implements it: at the head
  of every AF_XDP-plane apply (after the F18 link-up
  re-assert, before anything is programmed) each
  listed netdev must carry an XDP program on its
  current instance, read from `ip -details link show
  dev <name>` (header mode token / `prog/xdp id ...`
  detail line; the no-program shape was measured
  locally on a veth in a network namespace with
  iproute2 6.1.0, the attached shape is the documented
  iproute2 rendering tranche 4 observed through
  `bpftool net list` -- `bpftool` itself is not
  installed by the Edge Ansible, `ip` is the tool the
  agent already runs). A missing program, a failed
  query, or output not describing the netdev fails
  the apply by name, aggregated, nothing applied; the
  agent does not recreate interfaces or restart VPP.
  The expected program name/tag is not pinned (never
  captured live), so presence is what is proven.
  Same-shape audit: DPDK owns its NICs outright (no
  kernel netdev to interrogate; a vanished PCI device
  under a running VPP is a different shape, recorded
  here, not fixed) and the af-packet hybrid already
  proves its netdevs in the ED-18a pre-flight, but
  its stale PACKET-socket analogue has no XDP program
  to read (recorded, not fixed). Live confirmation
  PASSed in tranche 19 (2026-12-21, single-VM netns
  scope): healthy `p6-lan1`/`p6-wan-a` carried
  `prog/xdp xdp_dispatcher` tag `ba2e1a15f08cd656`
  with ping 3/3; recreating `p6-wan-a` under the
  running VPP left it with no XDP program and the
  apply failed HTTP 502 naming the netdev
  (`AF_XDP attachment check failed (nothing applied):
  ... carries no XDP program; ... (finding F23) --
  restart VPP ...; the agent detects this and does
  not heal it`), nothing applied, traffic 100% loss
  -- no false success. Restarting VPP reattached
  `xdp_dispatcher` (same tag); the first apply then
  failed on the stale API socket (finding F51,
  below, fixed in code in patch 165) and the second
  returned 200 with ping 3/3 restored. The
  detection-only decision is therefore verified
  live and closed as a decision; self-recovery
  remains not implemented by that decision. No
  parent closes and the open count stays 21.
- Finding F51 (Phase 6 tranche 19, 2026-12-21): the
  F23 recovery sequence worked -- the apply over the
  recreated netdev failed by name with nothing
  applied, and the VPP restart reattached the XDP
  program -- but the first apply after the restart
  failed `nat44_ed_plugin_enable_disable: Broken
  pipe` (HTTP 502) on the agent's cached binary-API
  socket, which still pointed at the dead previous
  VPP instance; the second apply, on a fresh
  connection, succeeded and traffic recovered. Every
  VPP restart under a running agent therefore cost
  one failed apply. Fixed in code (patch 165), live
  re-verify pending: a call, dump or plugin-presence
  probe failing with a connection-class error (broken
  pipe, connection reset/aborted/refused, not
  connected, EOF) drops the connection, reconnects
  once with a fresh `sockclnt_create` handshake and
  message table, and re-sends once; the presence
  probe validates its cached table with a
  `control_ping` round trip first, so a plugin
  deployed with the restart no longer reads absent
  from the dead instance's table. Retval, protocol
  and timeout errors are never retried, and a failed
  retry surfaces named with both causes. Re-send
  safety rests on the convergence design (whole-plan
  re-apply, the F17 already-in-desired-state retval
  classification, replace-style setters, read-only
  dumps/probes); in the restart case the new instance
  never saw the first attempt, and had it applied
  before dying the new instance's state is fresh, so
  the re-send is required, not a duplicate. Residual,
  recorded in the transport documentation: a
  connection drop without a restart after a
  create-style call landed (`acl_add_replace` create,
  `classify_add_del_table`) can orphan one unattached
  object in VPP, the caller recording the retry's
  returned index. Same-shape audit: the binary-API
  client is the agent's only cached daemon socket
  (real target, fwabf transport, quality monitor and
  watchdog instances all recover through it); FRR
  `vtysh`, zebra-rs/cradle (YAML document plus
  `vtyctl` readback, no direct cradle socket),
  strongSwan `swanctl`, NetworkManager `nmcli`, the
  `vppctl` CLI transport and host programming are
  per-call subprocesses that cannot go stale across a
  daemon restart, and the backend channel already
  reconnects with backoff. Verified by fake-socksvr
  tests (stale-socket call/dump/probe recovery on the
  first attempt, exactly one retry, named second
  failure with both causes, retval/protocol errors
  not retried, classification exactness). Remaining
  live leg: restart VPP under a running agent (the
  F23 recovery sequence) and see the first apply
  succeed with traffic restored. Tranche 20
  (2026-12-22) ran that leg as PARTIAL: the broken
  pipe did not recur -- the first apply reconnected
  and reached CLI execution, so the F51 mechanism is
  confirmed gone live -- but the apply itself still
  returned 502 on the separate F53 interface-creation
  race (`lcp create` unknown input), so the
  first-apply-succeeds criterion is not yet met.
  F53 is fixed in code in patch 168; the confirming
  re-verify is pending tranche 21. No pass is
  recorded here and the open count stays 21. Tranche
  21 confirmed F51/F53 gone live; the leg stayed
  PARTIAL on F55 (below).
- Finding F55 (Phase 6 tranche 21, 2026-12-22): the
  first apply after a VPP restart answered HTTP 502
  `device did not respond in time` at 10.7 s, twice
  (2/2), although the agent converged: F51 reconnect,
  the F53 interface-readiness preflight (about 5 s of
  its 30 s budget) and the patch-159 dump-reconcile
  re-inject all worked, watchdog restore converged
  in about 38 s and traffic returned, but the
  backend's fixed invented 10 s device-job timeout
  expired first, so configVersion never advanced and
  a converged apply was recorded as failed. Fixed in
  code (patch 171), live re-verify pending tranche
  22, by maintainer decision 2026-12-23 option (i):
  device-channel waits are classified explicitly and
  return to the original `configs.js` values --
  job-class messages (sync-device apply, token
  rotation, mutations, unrecognised raw messages)
  `jobTimeout` 180 s, direct reads
  `directMessageTimeout` 15 s (packet traces allow
  their capture window plus a margin, capped at the
  job budget), certificate generation keeping its
  120 s precedent and queued-work delivery attempts
  their bounded 30 s before queue fallback. Both
  keys are configurable through the existing
  configs.js-compatible configuration (JSON overlay
  or `JOB_TIMEOUT` / `DIRECT_MESSAGE_TIMEOUT`,
  sub-second clamped to 1 s). The frontend/api-client
  set no fetch timeout; a fronting reverse proxy can
  still cut a long apply first, as in the original
  shape. Verified by classification and
  configuration unit tests. No pass is recorded here
  and the open count stays 21. Tranche 22 confirmed
  F55 gone live: the restart-proximate first apply
  ran 36.0 s to a named answer (no 10 s timeout);
  the leg stayed PARTIAL on F56 (below).
- Finding F56 (Phase 6 tranche 22, 2026-12-23): the
  first apply after a VPP restart answered HTTP 502
  after 36.0 s with configVersion unchanged, on the
  F44 linux-cp readback (`static route(s)
  192.168.60.0/24, fd00:60::/64 absent from the VPP
  FIB after the FRR apply`). The leg timeline
  excludes the candidate races: the F53 preflight
  waited and the interfaces appeared about 5 s after
  the restart, the route pre-flight passed through
  the tap (so the tap address/connected route was
  already in the kernel before the FRR apply), the
  readback then polled its full 30 s budget, and
  the watchdog restore started only after the failed
  apply released the transport and succeeded in the
  same second; the second apply answered 200. So
  there was no apply/watchdog race and no
  tap-address-sync gap: the linux-cp copy of the
  kernel routes into the VPP FIB simply did not
  happen within 30 s of the FRR apply in the
  restart-proximate apply -- the route event missed
  by linux_nl during restart churn, or a copy slower
  than the budget; the two are indistinguishable
  locally (no cap_net_admin/netns here, so linux-cp
  cannot be probed), and neither is claimed. The
  proven convergence trigger is re-asserting the FRR
  configuration (watchdog restore full sync / second
  apply, both immediate). Fixed in code (patch 175),
  live re-verify pending the tranche 23 restart leg:
  the FIB readback re-asserts still-missing routes
  within the same apply -- negate and re-add the
  plan's FRR lines (IPv6 statics render in the same
  `ip route <prefix> ...` form) through the
  validated vtysh apply path at one-third and
  two-thirds of the converge budget, at most twice,
  each logged by name, then keeps polling to the
  budget end; the first point is late enough that a
  normally syncing route never triggers it (fast
  path unchanged: present on the first poll means no
  vtysh re-assert and no added latency) and the
  second still leaves a third of the budget to
  observe the copy. A failed re-assert is logged and
  polling continues. Still missing at budget end
  fails by the same name, now stating the re-assert
  attempts (findings F44/F56), the file record does
  not advance, and the next sync re-asserts the full
  configuration as before. Same-shape audit: the F53
  interface-readiness wait fails before anything is
  applied and the agent owns no trigger that creates
  VPP interfaces, so named failure there stays
  correct; the F44 vtysh-unavailable path already
  retries inside its budget; the F47 MTU readback is
  synchronous set-then-read with no async sync hop.
  Verified by unit tests (route appears only after
  re-assert and the apply succeeds with exactly the
  missing route re-asserted; never syncs fails by
  name after exactly two re-asserts; present
  immediately means no re-assert call). No pass is
  recorded here and the open count stays 21.
  Tranche 23 (2026-12-23) ran the restart leg again
  as PARTIAL, F56 continued, and disproved the
  mechanism reading above: both in-apply FRR
  re-asserts fired (attempts 1/2 and 2/2 in the
  journal) and the static routes still never reached
  the VPP FIB -- HTTP 502 after 35.8 s,
  configVersion unchanged; a later apply answered
  200 and traffic recovered (iperf about 286
  Mbit/s). Re-asserting the FRR configuration was
  never the convergence trigger, and the route
  pre-flight does not prove the tap
  address/connected route for interface-bound routes
  (it skips their resolution check). The root cause
  is now proven from the tranche-21/22 VPP journals:
  the head-of-apply `lcp lcp-sync on` re-assert runs
  before any linux-cp pair exists on the first apply
  after a VPP restart, and pair creation alone does
  not sync the VPP interfaces' addresses onto the
  taps, so the taps carry no connected route, the
  interface-bound statics stay inactive in zebra and
  out of the kernel, and linux-cp has nothing to copy
  into the VPP FIB; the sync burst appears only at
  the next apply's head re-assert, immediately before
  that apply converges. Fixed in code (patch 177):
  the apply re-asserts `lcp lcp-sync on` a second
  time after the plan's CLI section has created the
  pairs and before the MTU converge and the routing
  apply; patch 175's bounded re-assert stays as the
  belt for a genuinely missed kernel route event.
  Live re-verify pending the tranche-24 restart leg
  (first apply 200, configVersion advancing, no
  watchdog restore needed). No pass is recorded here
  and the open count stays 21.
- Finding F57 (Phase 6 tranche 23, 2026-12-23):
  IPv6 multilink steering does not exist on any
  plane. The saved interface shape carries addr6 but
  a single gateway (IPv4 for a static WAN, as in the
  original; there is no gateway6 in the original
  agent, management, or golden master), so a DIA
  interface renders only its IPv4 multilink link and
  an IPv6 rule's labels resolve to no IPv6 link.
  Tranche 23: fd00:60::/64 priority and swap applied
  200 with ping6/iperf6 passing, but policy6 matched
  113,920 / applied 0 / fallback 113,920 and label6
  hits were 0 on both labels -- plain routing only;
  the kernel form likewise installed no ip -6 rule,
  silently, under a successful apply. Patch 178
  names each unsteerable rule (rule, labels,
  destination, actual fallback) in the plan notes; it
  does not add IPv6 DIA steering. The maintainer took
  the design decision on 2026-12-24 (option A): a new
  optional `gateway6` saved field, an extension beyond
  the golden master. Stage 1 (patches 181-182) lands
  backend storage/validation, the api-client model,
  syncgen emission on the add-interface boundary and
  the frontend input. Stage 2 (patches 183-185)
  implements the agent planes: a labelled WAN with
  `gateway6` renders its IPv6 link under
  `{dev_id}#v6` with the same labels (VPP plugin
  link6/policy6 on AF-XDP/DPDK and the ED-18a
  af-packet hybrid, whose carrier feed remains
  unwired pending its measurement; kernel `ip -6`
  rule/table steering; cradle zebra-rs nexthop keyed
  by address + interface), plus a derived `::/0`
  default per gateway6 interface that an operator
  `::/0` route replaces; quality is probed and fed
  per family (link-local gateway6 through its
  interface scope), usability is per link, carrier
  stays one feed per interface, and the patch-178
  note now fires only where no v6 link stands behind
  the labels. Probed locally on the pinned VPP 27.02
  (quality6/link6 CLI and binary API); live
  re-verification is the tranche-24 IPv6 steering
  leg (policy6 applied, not fallback; label6 hits;
  kernel `ip -6` band; gateway6 retract). No pass is
  recorded; ED-02b.2 / ML-01a and ED-02b.1 stay open
  and the open count stays 21. Tranche 24
  (2026-12-24) then PASSed kernel IPv6 steering
  (gateway6 both WANs, priority/swap effective,
  ping6/iperf6 both ways, retract clean) and FAILed
  AF-XDP IPv6 as new finding F60 below; the derived
  `::/0` form above is superseded by F60's candidate
  model. ED-02b.2 / ML-01a and ED-02b.1 stay open,
  21 parents unchanged.
- Findings F58/F59 (Phase 6 tranche 23, 2026-12-23):
  the kernel multilink leg FAILed. F58: the first
  kernel multilink apply answered HTTP 502
  (`ip route show table 200` on the absent band
  table: `Error: ipv4: FIB table does not exist.`),
  configVersion unchanged -- the read-before-replace
  never reached the replace that creates the table,
  so the first apply always failed. With table 200
  pre-created by hand, priority, swap and quality
  re-selection (about 15 s to WAN-B under delay400,
  back on removal) all worked. F59: kernel
  load-balancing answered 502 because the ECMP route
  argv trailed `table 200` after the nexthop
  sections, which iproute2 rejects. IPv6 steering
  was absent per F57 (no ip -6 rule, plain routing);
  the leg's ping6 outage was lab-side (peer address
  lost on carrier down/up), not a product finding.
  The kernel carrier timed leg is unmeasured (F58
  kept steering out). Both fixed in code (patch
  179): the absent-table read is the empty state for
  the agent's own band table only, and `table`
  follows the prefix in every route argv shape. Live
  re-verify pending; ED-02b.1 is not closed and the
  open count stays 21. Tranche 24 (2026-12-24) then
  PASSed kernel multilink with carrier timed
  failover (priority/swap, load-balancing ECMP,
  carrier-down re-steer 1 lost / 0.42 s maximum gap,
  failback), with the caveat that the IPv4 table 200
  already existed empty so F58's absent-table
  condition was not reproduced for IPv4 (the IPv6
  table was absent and its first apply returned
  200). ED-02b.1 is not closed; 21 parents
  unchanged.
- Finding F60 (Phase 6 tranche 24, 2026-12-24):
  AF-XDP IPv6 steering FAILed because every apply
  with `gateway6` saved answered HTTP 502. The
  derived `ipv6 route ::/0 <gateway6> vppN` FRR
  static (distance 1) lost to the host RA kernel
  default (management NIC, distance 0), never
  reached the VPP FIB through linux-cp, and the
  F44/F56 FIB readback treated the derived `::/0`
  as mandatory, so apply never converged. The IPv4
  gateway derived no `0.0.0.0/0` at all, which the
  maintainer ruled (2026-12-25) an original-parity
  gap, not a design: IPv4 must behave as the
  original, IPv6 under the same policy, by whatever
  mechanism. Fixed in code by the WAN default-route
  candidate model: one candidate per static
  gateway/gateway6, DHCP-learned IPv4, RA/DHCPv6-
  learned IPv6 (only where no gateway6 suppresses
  it), NetworkManager-learned gateway and operator
  default route (tunnel defaults included, with a
  recursion preflight naming an uncovered outer
  endpoint); all compete by the shared interface
  metric (operator absent metric 0, agent-boundary
  absent WAN metric 100 noted, validated
  `0 <= metric < 2,000,000,000` at save and apply),
  equal metrics ECMP, carrier-down excluded,
  link-monitor down adds the original
  2,000,000,000 watermark, all-down still forwards,
  multilink policy still overrides plain DIA. Only
  the forwarding FIB reproduces the original
  semantics -- the host management default is never
  taken, mirrored or competed with. Rendering: VPP
  direct FIB paths under the agent's own FIB source
  (preference = dense metric rank, link-local
  gateway6 with egress interface, readback requires
  the candidate set, not a particular winner);
  kernel forwarding table 199 with ingress rules
  and a mirror of main-table non-default routes
  excluding management routes; cradle zebra-rs
  winning-group per-nexthop metric (identical
  link-local nexthops collapse, noted). Observers
  (monitor/carrier/learned gateway) write only the
  runtime overlay and ask the sync engine to
  re-converge; a monitor verdict actuates only
  where the probe binds to the WAN host netdev, and
  a family with no probe target is never demoted.
  Limitations: candidate defaults are not
  redistributed into OSPF/BGP (no mirror entry);
  DHCP/RA acquisition stays host-owned (the agent
  learns from host main-table `dhcp`/`ra` defaults
  on assigned WANs only and re-renders); FRR
  non-default statics carry metric as distance rank
  within the prefix (FRR has no metric field);
  switch-member WAN gateways render no candidate
  (noted); PPPoE derives no candidate (no
  subsystem; a future peer gateway would enter as a
  learned candidate). Existing gateway+metric
  configs gain a forwarding default at the next
  apply (original parity, intentional); an operator
  default no longer suppresses derived candidates.
  Live re-validation pending tranche 25; no pass is
  recorded, ED-02b.2/ML-01a and ED-02b.1 stay open,
  and the open count stays 21. Tranche 25
  (2026-12-25, single-VM netns) then ran the
  candidate legs exactly as judged, with no
  upgrades: the AF-XDP static-candidate core PASSed
  (metric order and swap, equal-metric ECMP,
  link-local gateway6, host main default unchanged,
  the F60 502 gone); carrier/monitor/restart/retract
  PARTIAL (F61); kernel PARTIAL (F62; traffic
  established in the supplement once table 199 was
  pre-created); cradle FAIL (F63); operator/Tunnel/
  learned PARTIAL (F64 candidate; tunnel
  non-recursion not run); plane switch PARTIAL.
  ED-02b.1/b.2 and ML-01a are not closed, no parent
  closes, and the count stays 21 parents.
- Finding F61 (Phase 6 tranche 25, 2026-12-25):
  candidate carrier exclusion and the link-monitor
  watermark never actuated live (AF-XDP carrier-down
  blackholed about 19-21 s, the kernel form kept
  selecting the linkdown candidate, monitor demotion
  absent). Mechanism: overlay changes were absorbed
  by the sync engine's empty-diff Noop, so
  re-convergence never ran, and the VPP-family
  carrier was read from the linux-cp tap, whose
  carrier does not follow the link. Fixed in code
  in patch 191: a runtime re-convergence path hands
  the applied plan to the target under its lock
  (single writer; failure or cross-plane state
  escalates to the ordinary full sync), and carrier
  is resolved from the physical netdev. Live
  re-validation pending tranche 26; no item closes,
  21 parents unchanged.
- Finding F62 (Phase 6 tranche 25, 2026-12-25): the
  first kernel apply answered 502 because forwarding
  table 199 did not exist yet and its read failed
  (`FIB table does not exist`, the F58 shape) before
  the replace that creates it. Fixed in code in
  patch 192: the absent-table read is the empty
  state, with the classifier unified between the
  multilink band table and table 199; other read
  failures still fail by name. Tranche 26 must
  confirm the first apply from the absent state --
  a flush does not remove the table, so a reboot or
  explicit deletion is needed to recreate the
  condition. No item closes, 21 parents unchanged.
- Finding F63 (Phase 6 tranche 25, 2026-12-25): the
  cradle leg FAILed before candidate rendering: the
  pinned zebra-rs 26.12.1 had left the apt index
  (26.12.4 only) and every zebrars apply on 26.12.4
  answered 502 on readback. Mechanism corrected in
  patch 193: this is not a version difference -- the
  readback command form was wrong (`vtyctl vtysh -c
  show running-config` answers CLI brace syntax in
  both 26.12.1 and 26.12.4, probed on both real
  versions; the native `show running-config yaml`
  form answers the expected YAML in both). The fix
  reads back the native YAML form, rejects an
  `error reply:` apply result by name (vtyctl exits
  0 on a rejected document), renders BGP
  `redistribute connected` instead of the rejected
  `kernel` source (limitation: kernel routes are
  not redistributed as in the FRR form), and pins
  zebra-rs 26.12.4 with a direct-.deb fallback and
  an apt hold. Live re-validation pending tranche
  26; no item closes, 21 parents unchanged.
- Finding F64 candidate (Phase 6 tranche 25,
  2026-12-25): DHCP/RA learned-gateway uptake did
  not actuate in the lab shape (learned overlay
  empty). This is a lab injection failure -- an RA
  collision and a DHCP route without onlink -- plus
  an unverified area hidden behind F61, not a proven
  product defect; no product fix. The tranche-26
  reproduction shape and capture list are fixed in
  the runbook (RA metric change or fe80::3,
  injection assertions, DHCP onlink, defaults with
  return codes before/after injection, `ip -json`
  main table both families, overlay, plan
  candidates, FIB/table 199, journal, and the state
  file plus sysfs carrier of both netdevs inside
  the monitor window). No item closes, 21 parents
  unchanged.
- Tranche 26 (2026-12-25) ran the F61-F64 legs
  exactly as judged, no upgrades: F62 PASS, F61
  kernel carrier/monitor PASS, F61 AF-XDP monitor
  PASS, cradle rendering/readback PASS (F63), RA
  learned PASS, Tunnel default PASS; AF-XDP carrier
  FAIL (F65), cradle traffic FAIL (F66), DHCP
  learned FAIL (F67), plane switch PARTIAL.
  ED-02b.1/b.2 and ML-01a are not closed; 21
  parents unchanged.
- Finding F65 (tranche 26): AF-XDP carrier exclusion
  never actuated for an interface-map bridged
  candidate (about 33 s blackhole); the observer
  resolved carrier only via sysfs and fell back to
  the tap. Fixed in code in patch 195 (shared
  carrier-feed resolution records). Live
  re-validation pending tranche 27.
- Finding F66 (tranche 26): cradle candidates were
  unselected in the zebra RIB, losing to the
  management DHCP/RA default on admin distance, so
  no traffic. Direct cradle FIB injection was
  probed (zebra-rs 26.12.4 / cradle-rs 1.1.10) and
  rejected: no owner, preference/metric or replay
  contract. Fixed in code in patch 197 by the `fwd`
  forwarding VRF (interfaces, bridge SVIs,
  static/OSPF/BGP, candidate/steering merges;
  show-vrf verification; observer reads the VRF
  table; AF-XDP-to-cradle XDP detach). Per-VRF OSPF
  redistribute/cost and BGP RD/RT limits are noted.
  Kernel VRF FIB and cradle eBPF traffic are
  unproven locally; live re-validation pending
  tranche 27.
- Finding F67 (tranche 26): the DHCP learned
  candidate was taken up and won the FIB but its
  adjacency stayed unresolved; DHCP also suppressed
  the static addr6. Fixed in code in patch 196
  (DHCP suppresses only IPv4; learned gateway
  withheld until connected coverage). Real-lease
  adjacency resolution is unproven; live
  re-validation pending tranche 27.
- Tranche 27 (2026-12-25) ran the F65-F67 legs
  exactly as judged, no upgrades: F65 AF-XDP
  carrier PASS (1 lost, about 0.41 s, failback),
  F67 DHCP learned PASS (real lease, uncovered
  shape withheld by name, dhcp+gateway6),
  plane-switch residue PASS; F66 cradle `fwd` VRF
  PARTIAL (IPv4 all shapes PASS, iperf about
  489 Mbit/s, management default unchanged; IPv6
  all shapes 0/5). Direct-.deb fallback not run.
  ED-02b.1/b.2 and ML-01a are not closed; 21
  parents unchanged.
- Finding F68 (tranche 27): cradle cold-state IPv6
  never starts. The cradle eBPF datapath has no
  ND/multicast punt, so with `::/0` in the
  forwarding FIB a solicited-node multicast NS is
  forwarded toward the WAN nexthop instead of
  reaching the kernel stack; host-initiated ping6
  works and IPv4 ARP is unaffected. Not
  VRF-specific -- cradle-general, exposed when the
  `fwd` VRF put `::/0` in the FIB. Pinned zebra-rs
  26.12.4 / cradle-rs 1.1.10 has no config knob
  (pinned probe). Patch 199 renders tc flower punt
  filters (ff00::/8, 224.0.0.0/4, broadcast) ahead
  of the cradle program, but tranche 28 proved the
  workaround ineffective in this shape (see the
  tranche 28 entry below): the ordering analysis
  is that cradle TC is a tcx link attach, not a
  clsact filter (aya 0.14 auto-selects tcx on
  kernel >= 6.6), tcx ingress runs before clsact
  filters, XDP passes the NS and the tcx
  `l3_forward_v6` program consumes it, so the
  flower pref 1 sits behind it in order and is
  never reached -- this is an ordering problem,
  not a match-condition problem. Confidence is
  high but not confirmed: no `bpftool` measurement
  was taken in tranche 28, so tranche 29 starts by
  confirming tcx placement and order with
  `bpftool net show`. Alternatives evaluated: an
  own tcx prepend is the leading workaround but
  needs embedded eBPF and link lifecycle handling,
  is locally unproven and is not implemented this
  time; a FIB `ff02::/16` LOCAL entry rests on an
  unproven contract; an AF_PACKET ND responder is
  the next-best option; nft, bridge, proxy ND and
  flower match-condition changes do not work. The
  upstream datapath punt remains the proper fix.
  Tranche 29 confirmed the tcx placement by
  bpftool measurement (cradle_tc/cradle_egress
  link attach, kernel 7.0.0-48-generic). The A
  tcx-prepend probe in tranche 30 proved the
  core (order, cold-state ND, no WAN escape,
  unicast unregressed) but pin adopt and the
  bridge SVI shape were unproven, so the strict
  criteria are unmet and A is PARTIAL; no switch
  to B (AF_PACKET ND) is needed. Production
  prerequisites are recorded with tranche 30
  below.
- Tranche 28 (2026-12-25) ran the F68 legs exactly
  as judged, no upgrades. Leg 1 cold-state ND core
  FAIL (F68 continued; IPv4 PASS, management
  default unchanged). Leg 2 filter order / WAN
  escape FAIL: the flower filters were rendered,
  but over 12 cold-state NS the pref-1 counter did
  not rise, no NS escaped toward the WAN and no NA
  came back. Leg 3 non-VRF control / same-shape
  surfaces not run and leg 4 bridge SVI /
  restart and plane-switch cold start / retract
  residue not run, both by the stop condition; the
  direct-.deb fallback was not run either.
  ED-02b.1/b.2 and ML-01a are not closed; no parent
  closes, 21 parents unchanged.
- Finding F69 (tranche 28): every apply after the
  first cradle apply failed 502. The patch-199 punt
  filters install a clsact qdisc, but tc teardown
  deleted only root and ingress; ingress and clsact
  occupy the same `ffff:` hook mutually
  exclusively and a delete names the kind it
  expects, so with clsact installed the ingress
  delete was refused by name (`Invalid qdisc name:
  must match existing qdisc`). Retract and restore
  applies failed the same way, so the retract apply
  never took effect and cleanup carries that caveat
  (saved configuration unassigned, applied cradle
  state not retracted by apply). Fixed in code in
  patch 201: teardown now attempts root, ingress
  and clsact, classifying the kind mismatch as
  idempotent only for the exact ingress/clsact
  delete shape, so the occupying kind's delete in
  the same teardown still has to succeed.
  Tranche 29 re-apply/retract passed; recovery
  failed on F70 below.
- Tranche 29 (2026-12-26) ran all legs: leg 1
  ordering PASS (bpftool measurement), leg 2
  PARTIAL (F69 re-apply/retract PASS, recovery
  502 on new F70), leg 3 cold-state ND FAIL
  (F68 continued), leg 4 FAIL/unproven (F70
  blocked the shapes), direct-.deb fallback not
  run, br1 (DOWN) residue, VM cleanup done
  configVersion 985. ED-02b.1/b.2 and ML-01a
  not closed; 21 parents unchanged.
- Finding F70 (tranche 29): re-apply after a
  retract failed 502 on tc teardown
  `Error: Invalid handle.` -- the empty ingress
  hook's absent shape once clsact/tcx have cycled
  on the device, instead of the never-touched
  device's Cannot-find shape. Fixed in code in
  patch 203: both hook deletes are attempted and
  the exact Invalid handle shape is accepted only
  when a tc qdisc show readback proves the hook
  empty; root Invalid handle stays a failure.
  Patch 204 omits the fwd VRF from empty cradle
  shapes (tranche-29 retract residue). Tranche
  30: Invalid handle resolved and recovery
  applies returned 200 in both cycles; the
  retract then failed on F71 below.
- Tranche 30 (2026-12-26) ran all legs, after
  one deployment-scp approval-timeout stop and
  resume, exactly as judged, no upgrades: leg 1
  F70 PARTIAL (Invalid handle resolved, recovery
  applies 200 in both cycles, retract cand-off
  502 four times on new F71); kernel QoS
  same-shape surface PASS (every apply 200);
  leg 2 A tcx-prepend PARTIAL with the core
  proven (attach order, cold-state ND, no WAN
  escape, unicast unregressed, all measured;
  pin adopt unproven and bridge SVI unproven,
  so the strict criteria are unmet; no B switch
  needed); leg 3 cold-state ND / same-shape
  surfaces PARTIAL (all shapes 5/5, same-shape
  surfaces proven, retract 502 on F71, MLD
  unproven); direct-.deb fallback not run. VM
  cleanup done, configVersion 1031, br1 residue
  resolved. ED-02b.1/b.2 and ML-01a not closed;
  no parent closes, 21 parents unchanged.
- Finding F71 (tranche 30): declaration and
  nested reference were confused. Patch 204
  gated the top-level `vrf:` declaration on
  ports/switches alone while `routing_yaml`
  rendered the nested router/static|ospf|bgp
  `vrf:` references unconditionally, and the
  trimmed `vrf:` match let a nested reference
  satisfy the declaration check, so the retract
  that correctly withdrew `fwd` asserted against
  itself and cand-off failed 502 four times.
  Fixed in code in patch 206: one shared
  predicate (ports, switches, zebra statics,
  OSPF, BGP, default-route candidates) drives
  both halves -- empty shapes render neither,
  routing-only shapes render both; the show-vrf
  assertion is gated on the declaration pair,
  and the merge/readback same-shape surfaces use
  the same distinction. Tranche 31 PASSed it:
  cand-off returned 200 three times, the empty
  shape left no fwd VRF residue, and a
  routing-only OSPF shape rendered declaration
  plus nested reference and applied 200.
- Finding F72 (tranche 30): a zebra-rs restart
  under a running agent evaporated the applied
  document, the forwarding VRF and the tcx
  attachments, and the agent had no detection
  and no re-convergence path (the runtime
  re-convergence early-returns on the unchanged
  saved document), so forwarding stayed down
  until an unrelated sync landed. Fixed in code
  in patch 207: a zebra watchdog (the zebra-rs
  counterpart of the VPP watchdog) probes
  `show running-config yaml` and restores the
  saved plan through the engine full sync,
  keeping the single applier. Tranche 31
  PASSed it and measured the reservation:
  immediately after restart the running-config
  was empty {} (show vrf header-only, no VRF,
  bpftool net show empty), the watchdog
  recovered with no manual apply, the
  agent-restart tick path also recovered, and
  the empty shape fired once with no loop.
- Finding F73 (tranche 30): the bridge addr6
  never crossed the add-switch boundary --
  syncgen grouped LAN members by their shared
  IPv4 CIDR and emitted `add-switch {addr}`, so
  the members' shared addr6 was dropped at the
  member ports and the SVI had no inet6. Fixed
  in code in patch 208: syncgen collects each
  bridge group's member addr6 (all members
  agreeing emits `add-switch {addr, addr6}`,
  disagreement or a partial addr6 fails by name)
  and the agent programs it on the cradle bridge
  device and the VPP BVI loopback. Named parity
  residue, not fixed: the kernel data plane
  renders no switch bridge at all, so bridge
  addresses (IPv4 and addr6) have nowhere to
  land there. Tranche 31 proved the rendering
  half: br1 carried both inet and inet6, cold-
  state NS drew an NA and the neighbor reached
  REACHABLE, and retract/re-apply returned 200
  with the addr6 restored; SVI echo and bridge
  traffic were all 0/5 and are split off as
  finding F74 below, so F73 stays PARTIAL.
- A tcx-prepend production prerequisites
  (tranche 30 probe, tranche 31 material): the
  predicate must extend beyond multicast --
  multicast-only punt lets the unicast NA be
  consumed by cradle; link-local-destination
  plus NS/NA made cold state pass end to end,
  and tranche 31 re-confirmed the contrast
  (punt4: gateway ping6 5/5 but client2/reverse
  0/5; punt5: all 5/5; ff02::1/ff02::2 answered
  with no WAN escape). bpffs pins uniformly
  answered EPERM in tranche 30, but tranche 31
  `bpftool prog pin` succeeded, so the uniform
  EPERM was not reproduced and its cause stays
  undetermined (possibly specific to the harness
  link-pin/adopt path); the fd-hold plus ordered
  re-attach premise is unchanged. MLD remains
  unproven (join ran, zero captures) and
  VLAN-local-destination unicast was then
  unmeasured (no VLAN link in the shape). A was
  implemented in code in patches 210-212 (SVI-
  address document rendering; the eBPF punt
  component with aya loader and licensing
  recorded; wiring with flower rendering
  removed), and tranche 32 leg 2 PASSed its
  cold-state ND core live: gateway/client2/reverse
  ping6, IPv4 both directions and the WAN gateway
  all 5/5, no WAN-B escape, iperf about 373 Mbit/s
  IPv4 / 395 Mbit/s IPv6 (sender SUM, single-VM
  veth), so F68 cold-state ND is resolved. That
  pass is the F68 leg only, not a cradle-plane or
  multilink (ED-02b.4) pass. MLD capture and RA
  response stay unproven (tranche 33 legs 2-3;
  no RA daemon present in the shape),
  and VLAN-local-destination unicast is split off
  as finding F75 below.
- Tranche 31 (2026-12-26) ran all legs exactly
  as judged, no upgrades: leg 1 F71 PASS
  (cand-off 200 three times, empty shape no fwd
  VRF residue, routing-only OSPF declaration
  plus nested reference rendered and applied
  200, re-apply 200); leg 2 F72 PASS (zebra-rs
  restart recovered with no manual apply,
  post-restart running-config measured empty {},
  agent-restart tick path recovered, empty shape
  no loop); leg 3 F73 PARTIAL (br1 addr6
  rendered, cold-state ND NA proven, retract/
  re-apply 200, but SVI echo and bridge traffic
  all 0/5 on new F74); leg 4 A prerequisites
  PARTIAL (predicate contrast re-confirmed,
  bpffs prog pin succeeded with the EPERM cause
  undetermined and the fd-hold premise
  unchanged, MLD unproven, VLAN-local-destination
  unicast unmeasured); direct-.deb fallback not
  run; VM cleanup done, configVersion 1070.
  ED-02b.1/b.2, ML-01a and ED-02a.4/b.4 closure
  is not claimed; no parent closes, 21 parents
  unchanged.
- Tranche 32 (2026-12-26) ran all legs exactly
  as judged, no upgrades: leg 1 F74 PARTIAL (SVI
  echo IPv4/IPv6 5/5 in both rounds, the SVI half
  resolved; bridge transit client1 to client2 and
  reverse and iperf all 0/5, LAN frames L2-flooded
  to another bridge member instead of L3-forwarded
  via the WAN, LAN ARP/NS also leaking to that
  member); leg 2 A cold-state ND PASS (gateway/
  client2/reverse ping6, IPv4 both directions and
  the WAN gateway all 5/5, no WAN-B escape, iperf
  about 373 Mbit/s IPv4 / 395 Mbit/s IPv6 sender
  SUM on single-VM veth; F68 cold-state ND
  resolved, the F68 leg only); leg 3 same-shape
  PARTIAL (ARP and ff02::1/ff02::2 answered, no
  broadcast/DHCP/multicast WAN escape, plain DIA
  all 5/5, kernel QoS HTB with retract/re-apply
  all 5/5 and no tc teardown recurrence, RS
  captured on the LAN but RA response unproven --
  no RA daemon appears present; broadcast ping
  and 224.0.0.1 drew no answer with no responder
  present, outside the judgement); leg 4 MLD
  unproven (join and query injection captured no
  report, the client itself emitted no unsolicited
  report in the window; one delayed MLDv2 report
  was observed during the leg 5 capture -- a
  capture-window mismatch, not judged a product
  defect and not an MLD pass); leg 5 VLAN FAIL as
  recorded limitation F75 (tagged ARP/NS punted
  and answered, tagged local-destination unicast
  echo not punted and forwarded out WAN-A, 0/5);
  leg 6 restart order PASS (zebra-rs/agent
  restarts in both orders recovered with no manual
  apply, watchdog full sync, all ping 5/5, iperf
  about 456 Mbit/s IPv4 / 426 Mbit/s IPv6); leg 7
  retract residue PASS (bridge/DIA retract left no
  VRF, br1, punt-or-cradle tc or bpffs residue,
  re-apply traffic passed); direct-.deb fallback
  not run (apt pin route only, not counted in any
  pass); VM cleanup done, configVersion 1106.
  ED-02b.1/b.2, ML-01a and ED-02a.4/b.4 closure
  is not claimed; no parent closes, 21 parents
  unchanged.
- Tranche 33 (2026-12-26) ran all legs exactly
  as judged, no upgrades: leg 1 F74 PARTIAL
  (transit core established live: cold-state SVI
  echo IPv4/IPv6 5/5, transit client1 to client2
  and reverse IPv4/IPv6 all 5/5 and again after
  retract/re-apply, iperf sender SUM about
  338 Mbit/s IPv4 / 296 Mbit/s IPv6, about
  318/276 after re-apply, transit echo
  L3-forwarded via WAN-A with TTL 64 to 63 and
  hop-limit 64 to 63, WAN-A ARP/NS only the WAN
  segment's own, no transit-unicast leak to
  wan-b; but the wan-b capture held one LAN ARP
  request and one NS, so the 'no LAN ARP/NS leak
  to the other member' criterion is unmet and
  the leg stays PARTIAL, no new finding number);
  leg 2 MLD PARTIAL/unproven (widened window:
  90 s join hold, two general-query injections
  captured on the LAN, 15 s delayed wait, still
  no kernel-generated MLD report captured and no
  WAN escape; a crafted MLDv2 report was
  LAN-captured with no WAN escape as supplement
  only, not a pass); leg 3 RA PARTIAL/unproven
  (precondition recorded: no radvd binary, no
  advert lines, no RA daemon process; crafted
  and kernel RS captured on the LAN, no RA
  response in the whole window, no WAN escape);
  leg 4 direct-.deb fallback not run (apt
  candidate matched the pin, installed at the
  pinned version and held, the fallback
  download/install steps skipped; the fallback
  path was not exercised and is not counted);
  leg 5 F75 VLAN recorded limitation only, no
  re-validation leg; VM cleanup done,
  configVersion 1129. Patch 214's datapath
  effect is proven for the transit core. The
  remaining flood mechanism is recorded under
  finding F74 below; no datapath change was
  made. ED-02b.1/b.2, ML-01a and ED-02a.4/b.4
  closure is not claimed; no parent closes, 21
  parents unchanged.
- Tranche 34 (2026-12-26) ran all legs exactly
  as judged, no upgrades: leg 1 member-to-member
  L2 PASS (cold-state ARP/NS in both directions
  with unicast replies only to the requester,
  IPv4/IPv6 unicast echo both directions 5/5 at
  L2 with ttl/hop-limit 64, broadcast and
  multicast delivered across members with no
  routed-WAN escape, FDB and cradle L2 learning
  on the correct member ports, no needless
  flooding of known unicast, SVI echo and bridge
  transit unregressed at 5/5 with iperf sender SUM
  about 349 Mbit/s IPv4 / 389 Mbit/s IPv6,
  retract residue-free and re-apply restoring
  traffic; unknown unicast flooded to members
  only, recorded as switch semantics; the initial
  IPv6 member detour via WAN-A was a lab-route
  artifact, corrected in the supplement leg, not
  a product finding); leg 2 direct mechanism
  proof PASS (both members learning/flood/
  bcast_flood/mcast_flood on, isolated off;
  cradle ebpf stats unchanged across BUM
  injection -- l2_forward 49, l2_flood 3 from the
  unknown-unicast probes, l3 counters flat -- so
  the flooding subject is the post-punt kernel
  bridge by numbers; punt and cradle_tc run_cnt
  unchanged across the BUM window, chain end
  proven; host-originated broadcast/ff02::1 and
  crafted ARP reached both members, the
  tranche-33 non-leak not reproduced; crafted
  DHCP discover, MLDv2 report, RA, IPv4
  multicast and tagged ARP/NS all reached the
  other member with tags kept and no routed-WAN
  escape); leg 3 MLD/RA PARTIAL/unproven (75 s
  join hold, two general-query injections and a
  delayed window captured no kernel-generated
  MLD report; no radvd binary, advert lines or
  RA daemon present and no RA response to RS;
  query/RS/crafted report reached the other
  member as switch behaviour with no routed-WAN
  escape; crafted reports are supplement only and
  RS capture alone never passes RA); leg 4
  direct-.deb fallback not run (apt candidate
  matched the zebra-rs 26.12.4 / cradle-rs 1.1.10
  pins, installed at the pin and held, fallback
  download/install skipped; the fallback path was
  not exercised and is not counted in any pass);
  leg 5 F75 VLAN recorded limitation only, no
  re-validation leg, and tagged ARP/NS arrival
  does not claim VLAN support; no new finding;
  VM cleanup done, configVersion 1171, AF-XDP
  plane restored, management route intact.
- Closure audit (patch 218, on the evidence
  through tranche 34; no upgrades, one variant's
  pass never closes a parent): **F74 is closed.**
  The SVI half (tranche 32), the transit core
  (tranche 33) and the member-to-member L2 plus
  direct mechanism proof (tranche 34, the
  accepted-switch-semantics criterion replacing
  the tranche-33 no-leak criterion) together
  prove the finding's whole scope. MLD/RA
  unproven and the F75 VLAN limitation are
  separated remainders, not part of the F74
  closure and not closed by it. **ED-02b.1
  (kernel multilink) is not closed:** priority/
  swap, load-balancing ECMP, IPv6 steering and
  carrier timed failover PASSed in tranche 24,
  but kernel quality re-selection worked only
  inside the tranche-23 leg that FAILed overall
  as F58/F59 and has no post-fix formal pass, and
  the IPv4 absent-steering-table condition was
  not reproduced in tranche 24 (table 200 already
  existed empty; the IPv6 absent table did pass).
  Remainder: a post-fix kernel quality
  re-selection leg (with the absent-table first
  apply where recreatable). **ED-02b.2 / ML-01a
  (AF-XDP multilink) are not closed:** core
  (tranche 21), carrier timed (22) and quality
  re-selection / load-balancing / per-policy
  override (23) PASSed, but the topical set is
  not complete in the single-VM scope -- IPv6
  multilink steering has no post-gateway6 pass
  (tranche 24 FAILed as F60; the tranche-25
  static-candidate core proves the DIA default
  candidate, not policy6 applied / label6 hits),
  and tunnel-loopback traffic and enforcement
  direction have no formal leg on record.
  Remainder: an AF-XDP IPv6 multilink leg
  (policy6 applied, label6 hits, failover) plus
  tunnel-loopback/enforcement material; ML-01
  in any case stays open on ML-01b (DPDK) and
  ML-01c (both ends). **ED-02g / ED-05 (apt)
  and ED-02h.4 (Ansible cradle selection) are
  not formally passed on existing evidence:**
  repeated Ansible cradle runs converged and
  tranche 34 recorded apt candidates matching
  both pins, installed at the pin and held, with
  the direct-.deb steps skipping -- but P6-14
  requires a fresh/pre-zebra VM where apt
  installs the pinned zebra-rs and cradle-rs
  unaided plus the pin surviving an upgrade
  dry-run, and P6-01d requires convergence plus
  a second run with no changes plus agent apply;
  no fresh-install capture, upgrade dry-run or
  changed=0 second cradle run is on record, so
  the accumulated evidence is supporting
  material only. Remainder: the formal P6-14
  leg and the P6-01d idempotence capture, fixed
  as tranche-35 preconditions in the runbook;
  the direct-.deb fallback remains a separate
  not-run leg. **ED-02a.4 / ED-02b.4** likewise
  stay open: bridge/SVI/transit/ND/DIA are
  proven, but the cradle topical set as a whole
  (hybrid NAT/firewall/tunnel/LAN-NAT/QoS/IKEv2,
  P6-03d-07d/12g/13c) and cradle multilink
  (quality/failover/IPv6/ECMP/tunnel egress,
  P6-08d/09d) are not run; tranche 35 is fixed
  for them in the runbook. No parent closes;
  21 parents unchanged.
- Finding F74 (tranche 31, narrowed tranches 32-33):
  the bridge SVI answered ND but SVI-destination
  echo and bridge-crossing traffic were all 0/5;
  member ingress L2 consumed SVI-destination
  unicast/ARP before local delivery. Patch 210
  (SVI addresses into the zebra-rs document) and
  the A local-address punt in patches 211-212
  resolved the SVI half live in tranche 32 (echo
  IPv4/IPv6 5/5), but bridge transit stayed 0/5 in
  both directions with iperf 0: LAN frames were
  L2-flooded to another bridge member instead of
  L3-forwarded via the WAN. The transit mechanism
  is narrowed to bridge-port ingress L3 transit
  being absorbed by cradle L2 forwarding and never
  rising to the SVI/FIB path; F74 stays PARTIAL
  and is not closed (the F73 rendering half stays
  PARTIAL as recorded, the transit half is counted
  here only, no double count). Patch 214 then
  implemented the transit fix in code: a local_macs
  map in reflexion_punt punts destination-MAC
  frames for bridge SVI MACs only, collected at
  converge time from the plan's svi_interfaces;
  routed-port MACs stay out so WAN transit keeps
  cradle's L3 stage, and kernel bridge local
  delivery plus fwd-VRF forwarding then carry
  transit. VRRP virtual-MAC transit is not
  covered. Tranche 33 proved the datapath effect
  for the transit core live (both directions
  5/5, iperf about 338/296 Mbit/s, TTL/hop-limit
  decrement, retract/re-apply clean), so the
  transit half is established; F74 still stays
  PARTIAL and is not closed, because one LAN ARP
  request and one NS flooded to the other bridge
  member and the 'no LAN ARP/NS leak' criterion
  is unmet. Mechanism investigation (read-only,
  pinned cradle 1.1.10 disassembly): the leaked
  copy is assessed, near-conclusively, as
  post-punt kernel-bridge flooding -- cradle XDP
  does not flood plain-bridge BUM (disassembly-
  confirmed), TC l2_switch/flood() is not reached
  because the punt TCX_PASS ends the tcx chain,
  and the kernel bridge then does local delivery
  and flooding to the other member together (one
  copy each, FDB learning observed). One
  host-originated broadcast ARP that did not leak
  remains unexplained as a possible
  counter-example, so direct mechanism proof
  captures are fixed for tranche 34. Semantically
  the flooding is correct switch behaviour:
  bridge members share one LAN subnet as a switch
  group, and BUM flooding to all members is the
  design shared by the VPP bridge domain, cradle
  L2_MEMBERS and the kernel bridge, and is
  required for member-to-member L2 reachability;
  the no-leak criterion therefore cannot be met
  under switch semantics. Member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted, member isolation is not implemented, and the F74 remainder was proved by the tranche-34 member-to-member L2 leg and direct mechanism proof (above), so **F74 is closed** on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof. No datapath change has been made and no speculative fix is recorded as implemented. MLD/RA unproven and the F75 limitation remain separated remainders and are not closed by this closure. The isolation alternative considered -- target-aware punt (ARP/NS punted only when the target is a local address, otherwise left to cradle flood) plus kernel bridge port flood suppression, both halves together -- is recorded as not adopted, with its same-shape surfaces (RS/RA, MLD, DHCP, IPv4 multicast, unknown unicast via cradle flood, VRRP virtual MAC, tagged BUM) and risks (payload parsing, flood-flag ownership versus zebra-rs enslavement, DHCP server behind a member) retained only as the reason it was not chosen.
- Finding F75 (tranche 32, recorded limitation):
  VLAN-tagged local-destination unicast is not
  punted. On a manual VLAN 100 shape, tagged
  ARP/NS were punted and answered (the broadcast/
  multicast predicate holds tagged), but tagged
  unicast echo to the subinterface addresses was
  0/5: the echo request was forwarded out WAN-A
  still tagged. The mechanism is that the manually
  addressed subinterface is absent from the plan
  local_addrs map, so the predicate does not pick
  up its unicast. The saved VLAN deviceType stays
  deferred, so this is a limitation of the current
  shape recorded as-is: the fix is not started, no
  VLAN support is claimed, and the decision belongs
  to VLAN implementation time. This is distinct
  from the older VLAN-tagged-interface QoS
  classify-window limitation (F34 family).
- Findings F76-F81 (tranche 35, 2026-12-27): Tranche 35 (2026-12-27, cradle completion legs) ran: A2 IPv6 PASS, B1 multilink core PASS, B2 quality PASS, B3 carrier PASS, B5 ECMP PASS; A1 NAT/firewall FAIL (F76), A4 LAN-NAT FAIL (F76), A3 tunnel FAIL (F77), A7 IKEv2 FAIL (F78), A5 QoS FAIL (F79: HTB caps effective, DSCP marking and reverse-policer distinction absent), A6 PARTIAL, B4 IPv6 multilink PARTIAL (priority leg unproven; lab peer address loss), B6 tunnel egress blocked (A3 premise), B7 PARTIAL with BGP FAIL (F80: zebra-rs document rejection), B8 blocked. Disclosure notes appeared in no apply (F81). VM cleanup done, configVersion 1270. No closure is claimed (ED-02a.4/b.4, ED-08, ED-02f.4, ED-04d and AG-09b are not all-legs-pass); 21 parents unchanged. Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push.
  Mechanisms, proven only: F76 -- masquerade, firewall deny and LAN-NAT
  dnat/snat render into host nftables but cradle eBPF TC forwarding does
  not traverse the netfilter hooks, so none is enforced for
  cradle-forwarded traffic (deny traffic passed at 544 Mbit/s, LAN source
  address untranslated, inbound mapped address looped); the earlier
  "enforced by the host nftables table" note wording was factually wrong.
  F77 -- the kernel tunnel device sits outside the cradle forwarding
  domain: tunnel traffic egressed in plaintext and decapsulated inner
  ARP was not delivered to the tunnel device. F78 -- charon (main table)
  is separated from the WAN address in the cradle `fwd` VRF, so IKE never
  egressed the WAN and plaintext egressed instead. F79 -- HTB caps are
  effective but DSCP marking does not reach the wire and the reverse
  policer does not distinguish; disclosed-acceptance frame by decision.
  F80 -- syncgen's BGP afi-safi `network`/`redistribute` keys are rejected
  as unknown by pinned zebra-rs 26.12.4 (apply 502); a rendering/document
  mismatch, separate from F76-F78. F81 -- plan disclosure notes never
  reached the apply response (no notes field on the sync report path), so
  no hybrid/ECMP/QoS disclosure appeared in any tranche-35 apply; note
  absence is recorded, not counted as disclosure. A6 member/transit IPv4
  0/5 and the B4/B7 lab-side losses carry no finding number (mechanism
  unproven / lab artifact).
  Guard status: the named fail-closed refusal and the F81 notes wiring
  are implemented in code (patches 220-221); live re-verification and
  the bridge-punt probe are tranche 36, after push. F76-F78 stay open
  until a bridge fix passes live or the restriction is formalised.
- Tranche 36 probe (2026-12-27, F76-F78): Tranche 36 (2026-12-27, F76-F78 bridge-punt probe; a probe tranche -- manual establishment is method proof only, not a product pass) ran: leg 0 guard/F81 established (masquerade alone applies with its disclosure note matching reality; firewall deny / LAN-NAT / tunnel / IKEv2 refused by name with HTTP 502, configVersion unchanged, no partial apply, DIA kept); F76 PARTIAL -- bridge core established (manual tcx punt of routed-port-destination IPv4 ahead of cradle_tc made masquerade and LAN-NAT work in both directions, fragment/ICMP-error, priority/swap steering and bridge regression established, no plaintext or untranslated egress in the relevant captures), but firewall deny in the product rendering did not work: under the fwd VRF the nftables forward hook sees IN=fwd rather than the physical ingress name, so the iifname rendering must be corrected (F76 sub-mechanism, no new finding number); load-balancing did not distribute (single-nexthop kernel table, egress WAN-B only; disclosed, not established); with punt combined DSCP marking reached the wire (EF) while reverse-policer distinction remained absent (F79 remainder), HTB caps stayed effective; transition leak-window quantification was not run (disclosed). F77 not established: tunnel decapsulation is consumed at the XDP stage (cradle_xdp) and never reaches the TC punt, and enslavement / static-neighbour / port / GRE forms all failed to carry traffic. F78 PARTIAL: charon started in the fwd VRF established the SA and re-established after restart, but inner traffic failed (F77-dependent) and peer-origin initiate did not establish; fail-closed held (no plaintext egress). No new findings. VM cleanup done, configVersion 1388, all interfaces unassigned, AF-XDP restored, no residue. No closure is claimed; 21 parents unchanged, and the guard is not lifted. Concurrent product work (separate owner) implements the F76 punt extension A -- routed-port-destination IPv4 punted to the kernel via reflexion_punt, with the nftables forward/input/classify iifname rendering corrected to work under the fwd VRF -- but guard lifting waits for that implementation plus a passing re-verification; the tunnel/IKEv2 guards stay. F77/F78 remain a next-stage decision (D probe, disabling eBPF on routed ports, or formalising the restriction), undecided here.
- Tranche 37 (2026-12-27, F76 punt re-verification, F82): Tranche 37 (2026-12-27, F76 punt re-verification; the guard was temporarily lifted only in a verification build, the product build guard intact) ran all legs: leg 0 guard PASS (deny outbound/inbound, port-forward, LAN-NAT, tunnel none and IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept); leg 1 masquerade PASS; leg 2 punt direct proof PASS (tcx order reflexion_punt before cradle_tc, routed_macs, run_cnt rising); leg 3 QoS PASS (HTB caps effective, DSCP EF on the wire; reverse-policer distinction appeared and is recorded only, with no upgrade of F79); leg 4 steering PASS after a lab-shape supplement (priority/swap), load-balancing single-egress only as a disclosed remainder; leg 5 bridge PASS; leg 6 transition/restart PASS; leg 7 transition leak window: leak present, no pass claimed (1,044 packets in 10 clusters of about 0.19-0.24 s each, all untranslated, steady-state deny effective, mechanism undetermined); leg 8a deny PASS, 8b LAN-NAT 1:1 PASS, 8c inbound deny-all PASS, 8d port-forward FAIL (new F82), 8e deny+LAN-NAT PASS. F82: backend syncgen flattened `classification.destination.ipProtoPort`'s contents into `destination` while the agent reads `destination.ipProtoPort.interface`, so port-forward (and nat1to1 in the same shape) in the saved shape always failed apply on every plane; fixed in patch 225, live re-verification pending, no pass claimed. VM cleanup done, configVersion 1482, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay); the transition leak-window mechanism and the guard-lifting decision are the next stage.
- Tranche 38 (2026-12-28, F82 live re-verification, leak-window mechanism, F83): Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.
- Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression): Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); leg 1 leak-window re-quantification PASS (deny-target UDP 500 pps plus masquerade 500 pps across 12 rebuild applies: 0 untranslated leak packets, 39,924 masquerade captures all translated, no LAN source, nft sampler 4,512 samples with the table never absent -- patch 227 closed the window live); leg 2 AF-XDP ACL withdrawal: withdrawal PASS (port-forward / nat1to1 / edgeAccess withdrawal applies all 200, no ACL residue, traffic refused after withdrawal -- F83 resolved live; edgeAccess other-WAN reachability 607 Mbit/s recorded as the same semantics observation, not mixed into the judgement), outbound policy withdrawal 200 with no residue but deny enforcement itself failed, so the leg is PARTIAL (new F85); leg 3 regression PARTIAL (cradle verification-build deny / LAN-NAT / port-forward / nat1to1 and kernel port-forward / nat1to1 PASS with no untranslated egress; bridge member L2 v4 and transit v4 blackholed on the unassigned-to-bridge transition, new F84; multilink steering with wanNatEnabled egressed untranslated with the LAN source and replies undelivered, new F86, while wanNat off passed); leg 4 multilink rules-to-empty probe clean (apply 200, no ml ACL residue, ping recovered). F84: entering a cradle bridge from the WAN-B unassigned (link DOWN) state left cradle_tc/cradle_egress/XDP attached to the bridge member and blackholed member L2 v4 and transit v4 (ARP resolved, v6/SVI fine, apply 200); entering from an assigned state worked, and a zebra-rs restart plus apply recovered -- convergence depended on transition history; fixed in patch 231 (bridge members render ebpf disabled), live re-verification pending. F85: the VPP outbound deny ACL was created but not applied to the LAN (deny-target iperf passed at 489 Mbit/s): applying fw-default-allow after the rule ACL replaced the interface input ACL list; fixed in patch 230 (one chain ACL per interface, inbound likewise), live re-verification pending. F86: AF-XDP multilink steering combined with wanNatEnabled egressed steered packets untranslated (LAN source on the wire, replies undelivered, apply 200, no disclosure note) because the steered packet leaves the feature arc by DPO imposition ahead of NAT44 in2out; fixed in patch 232 (NAT44 output-feature translation plus fwabf arc-order pin), live re-verification pending. Guard-lifting material is in place (leak window zero, F83 resolved, cradle steady-state deny/LAN-NAT/port-forward/nat1to1 enforced and withdrawn cleanly in the verification build), but the guard is not lifted: guard lifting and the edgeAccess other-WAN semantics remain maintainer decisions, undecided here, and whether F84 joins that bundle is part of the same decision; the tunnel/IKEv2 guards stay. VM cleanup done, configVersion 1775, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
- Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression): Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
- Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression): Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.
- Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression): Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
- Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression): Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
- Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression): Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
- Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247, F91): Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
- Tranche 46 on the KVM lab (2027-01-01, patches 248-249, F92): Tranche 46 on the KVM lab (2027-01-01, patches 248-249 arrival and touched-file blob match confirmed at origin/main afa84f4; a KVM lab, not a substitute for tranche 45 proper on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM) ran legs 0-5 exactly as judged, no upgrades: leg 0 LAN-NAT alone with the peer return route asserted PASS, F91 resolved live (apply/re-apply/withdrawal/re-apply all 200, identity mapping with the loopback-rx FIB forwarding, ping 5/5 both ways including inbound to the mapped address, iperf about 1.67 Gbit/s outbound and 2.22 Gbit/s inbound, translated egress captured, no LAN-source leak; wanNat=false and a non-overlapping mapped prefix also passed, no residue after withdrawal); leg 1 LAN-NAT with multilink FAIL (priority and swap applies 200, translated egress and the reply captured at the peer, but ping 0/5 and iperf unreachable both ways, the reply re-egressing the WAN with the LAN destination unchanged; the isolation probe reproduced it with the multilink policy alone, wanNat=false and no LAN-NAT, so it is neither F91 nor F88, the latter remaining a separate observation in the multilink + wanNat shape); leg 2 nat1to1 regression and overlap shape PARTIAL (nat1to1 with wanNat inbound/outbound ping 5/5 and iperf established, withdrawal behaviour correct, so the F90 identity suppression is unbroken; the overlapping LAN-NAT + nat1to1 shape keeps nat1 inbound working but the nat1 inbound ACL deny-all tail drops the LAN-NAT reply, a combined-semantics remainder for the maintainer, not numbered); leg 3 QoS policing distinction and EF PASS (EF marking tos 0xb8 observed on the wire, reverse iperf 9.78 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward about 1.60 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer_input -2 recurrence, no residue after withdrawal); leg 4 cradle guard PASS (tunnel VXLAN and IKEv2 shapes refused by name with the F77/F78 fail-closed messages, configVersion unchanged, no plaintext or LAN-source egress; the other five guard shapes likewise named 502; separately observed, not numbered: cradle DIA apply answers 502 on the IPv6 static route whose destination renders empty, and unassigned-interface residual XDP continues outside the pass bar); leg 5 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL or mapped-FIB residue, AF-XDP restored, management intact, final configVersion 72, no secret material). The leg 1 mechanism is numbered F92 (product defect, proven from the code and a failing probe: nothing recorded the WAN category in the multilink interface inventory -- classify_interface had no caller and lcp-create/link-line defaults classified every WAN as LAN -- so a lan-rx policy attached on WAN ingress and re-steered replies matching the classification prefix back out the WAN; the kernel form's unrestricted to-prefix ip rule shared the mechanism, the cradle static-route form does not); patch 250 classifies physical interfaces from the plan's typed records and restricts kernel steering rules per ingress interface, live re-verification pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
- Carrier-down failover implemented in code
  (patches 172-173, maintainer decision 2026-12-23
  option (a), the host-carrier feed): the agent
  polls AF-XDP multilink links' host netdev carrier
  every second while multilink is applied (any
  selection order, independent of the quality gate)
  and feeds the plugin's new link-state verb; the
  datapath ANDs a fresh feed into the hardware link
  flag, with a 5 s staleness fallback to the flag
  alone. DPDK is not fed (flag is the carrier),
  kernel/cradle already read operstate, the
  af-packet hybrid awaits carrier measurement
  (ED-18a). Verified by unit tests and a pinned
  VPP 27.02 injection probe (feed down moves hits,
  stale falls back, clear restores, binary-API
  round-trip). The live timed leg P6-09b PASSed in
  tranche 22 (1.03 s interruption, 4 ping lost,
  hits moved to the surviving WAN, failback about
  3 s after carrier up); ED-02b.2 / ML-01a are not
  closed by this. Tranche 23 then PASSed quality
  re-selection, load-balancing and override and
  FAILed IPv6 (F57) and the kernel leg (F58/F59),
  so ED-02b.2 / ML-01a and ED-02b.1 remain open and
  the open count stays 21.
- Finding F54 (2026-12-22): the backend generic
  delete had no reference check, so deleting a path
  label that device interfaces, active tunnels or ML
  policy rule links still named succeeded and left a
  dangling reference: every later apply failed 400
  `pathlabel <id> not found` until the stored
  configuration was repaired by hand. The original
  flexiWAN refuses the deletion (and a path label
  type change in PUT) while in use, answering 400
  `Path label is used by N devices, N tunnels, N
  policies` with zero terms omitted. Fixed in code
  (patch 169), live re-verify pending tranche 21
  (PASSed there: DELETE 400 by name, document intact,
  apply/traffic maintained, ordered teardown clean):
  `guard_delete` runs before the generic delete,
  organization-scoped, matching path labels by id and
  name (interfaces carry ids, ML links carry names;
  legacy `labels` key, flat form, `{label}` and
  populated-object forms included) with the original
  wording, and the same guard refuses a `type` change
  in `update_pathlabel`. Same-shape audit in the same
  patch: peers named by active tunnels, link monitors
  named by `interfaces[].monitorInternet`, ML and
  firewall policies installed in a device policy slot
  (`install*` status), QoS policies via the slot or
  interface `qosPolicy`, application identifications
  named by policy `trafficId`/`appId` (document id and
  stored `id`), and devices named by active tunnels
  as `deviceA`/`deviceB` (document or machine id) --
  single delete and bulk delete, bulk validating
  every named device before deleting any, so a
  refused bulk delete removes nothing. Where the
  original answers 500 for a refused deletion,
  reflexion deliberately answers 400 uniformly (the
  request conflicts with stored state; 500 reads as a
  server fault); a successful delete still answers
  200 with an empty body, keeping the contract.
  Operational consequence, recorded for cleanup
  procedures: removal order now matters -- references
  come off first (unassign the label, delete or
  deactivate the tunnels, uninstall the policy, drop
  the ML rule), and a teardown script that deletes
  labels or policies before the devices and tunnels
  naming them will be refused part-way instead of
  silently dangling. Verified by unit tests of the
  pure usage counters over every reference shape and
  a contract test (create, reference, DELETE 400 by
  name, document still exists, type change 400, bulk
  validate-first, references removed, DELETE 200 for
  every guarded kind). No pass is recorded here and
  the open count stays 21.
- Finding F53 (2026-12-22): the VPP binary-API
  socket answers before the startup-config exec
  creates the AF-XDP interfaces (a ~7s window
  measured against the pinned VPP), so a first
  apply/restore racing a VPP restart programmed
  against interfaces that did not exist yet: the
  `set interface ...` lines silently no-opped as
  unknown-interface and `lcp create` hard-failed as
  unknown input behind a 502, over a half-programmed
  plan. Fixed in code (patch 168), live re-verify
  pending tranche 21 (confirmed there: preflight waited,
  no lcp unknown-input; the leg stayed PARTIAL on F55),
  following the F44 bounded-preflight
  precedent: an interface-readiness pre-flight at
  the head of every VPP-plane apply, after the F18
  link-up re-assert and before the F23 attachment
  check, polls `sw_interface_dump` (each poll rides
  the F51 transparent reconnect; a dump error is
  not-ready with the last error remembered) until
  every non-kernel-owned physical interface the
  resulting plan names by a resolved VPP name
  (placeholder names excluded) is present, within
  a 30s budget at 500ms intervals, logging the wait
  once.
  Exhausting the budget fails by name with nothing
  applied, listing the missing interfaces, the
  budget, the last dump error and the remedy.
  Kernel/cradle plans, tunnel-only plans and
  kernel-owned devices never wait and never dump.
  Verified by scripted-dump agent tests (race
  converges, dump error then ready, never-appears
  named failure with nothing applied, no-wait
  shapes, F23 order). No pass is recorded here and
  the open count stays 21.
- Finding F52 (Phase 6 tranche 20, 2026-12-22): the
  multilink legs matched and counted but no steered
  packet egressed either WAN. Mechanism, proven by a
  pinned-VPP 27.02 injection probe with the tranche-20
  plugin: the fwabf link DPO was a one-time
  `fib_path_list_contribute_forwarding` snapshot at
  link-add with no FIB child/back-walk refresh, so the
  load-balance bucket next-node froze at the resolution
  state of that moment - `ip4-arp` when the gateway
  neighbour was unresolved (after resolution the packet
  still went `ip4-load-balance -> ip4-arp -> ip4-drop`,
  "ARP requests resolved" +1 per packet, exactly the
  live signature), drop/null when the link was added
  before the interface had an address/up. Neighbour
  resolution completes the adjacency in place and never
  re-contributes; the agent never re-adds an unchanged
  link; a link del + re-add after resolution healed it,
  and links added with the neighbour pre-resolved
  egressed correctly in priority and swap order (also
  with the classification ACL), which is why the defect
  is ordering-dependent. Fixed in code (patch 167), live
  re-verify pending tranche 21 (PASSed there, core leg
  conditions in full; ED-02b.2 closure not claimed):
  the shim registers a
  `reflexion-fwabf-link` FIB node type
  (`fib_node_register_new_type`, exported by both pinned
  VPPs 26.06 and 27.02 - headers and libvnet symbol
  tables checked, and `shim.c` compiles against both
  header sets with all FIB/DPO symbols resolving),
  registers each link as a child of its path list on add
  and removes it on delete, and the back-walk callback
  re-contributes (`dpo_copy` + `dpo_stack_from_node`),
  swaps the shim table's (fwd, dpo_index, next_node) and
  unlocks the superseded DPO. The Rust side drops the
  (dpo_index, next_node) cache entirely (shim, datapath,
  control): the data path reads the current pair through
  a shim getter per packet under the plugin state lock.
  Verified by injection against pinned 27.02-rc0~975:
  (a) link added neighbour-unresolved, then resolved,
  egresses with the peer MAC and no re-add; (b) link
  added before address/up egresses after; (c) resolved
  priority/swap egress on the selected WAN; link
  del/re-add cycle clean (7/7). The in-tree plugin build
  is 27.02-only for the pre-existing vendored-crate
  reason recorded in the plugin README, so no 26.06
  plugin load/traffic result is claimed. Remaining,
  separate design decision, not implemented here:
  carrier-down failover - AF-XDP carrier is not
  propagated to VPP hardware link state and priority
  order ignores link quality, so this fix heals
  resolution changes, not carrier loss. No pass is
  recorded here and the open count stays 21.
- Finding F20 follow-up (argument-shape audit,
  2026-12-15, patch 118): the F20 audit (patch 114)
  covered hyphen-vs-underscore token spellings only;
  a probe of the pinned VPP 27.02 — one local
  instance, every command a separate `vppctl`
  invocation as the agent runs them, `vppctl`
  exiting 0 even on errors so the stdout text
  decides — found the argument shapes behind those
  tokens were wrong in a whole family, and the F20
  "no other mismatch" sentence is superseded for
  argument shapes, verb order and name charsets.
  Observed: there is no name-only tunnel delete
  (`delete vxlan tunnel <name>` / `delete gre tunnel
  <name>` are unknown input); deletion is the create
  form plus `del` repeating the identity parameters
  — VXLAN src/dst/vni plus `src_port` when rendered
  (`src_port` is identity, `dst_port` and instance
  are not; re-delete answers `tunnel does not
  exist...`), GRE src/dst/`teb` (`teb` is identity;
  re-delete answers `GRE tunnel doesn't exist`).
  Loopback deletion needs the `intfc` keyword
  (`delete loopback interface intfc loop<N>`;
  absent answers `unknown interface 'loop<N>'`).
  IPsec protection takes the verb before the
  interface (`ipsec tunnel protect add <gre> sa-in
  .. sa-out ..`, re-add idempotent; bare `protect
  del <gre>`, SA arguments a parse error, absent
  protection `failed: -6`), and the SA integrity
  tokens are `integ-alg` / `integ-key`, not
  `integr-*` (re-add `failed: -116`, re-delete
  `failed: -6`; the backend field names stay
  `integr-*`). The anti-replay line's verb order is
  `ikev2 profile set <name> anti-replay-window 512`,
  and CLI profile names allow only letters, digits
  and `_` — the binary API accepts `tunnel-<id>` but
  no CLI line can then name it — so the VPP profile
  is renamed `tunnel_<id>` across API add/set/del
  and the CLI line, while the kernel strongSwan
  connection name keeps the hyphen (the constraint
  is VPP-CLI-only; renaming it would orphan charon's
  loaded connection on upgrade for no gain). The
  dump probe `show fib entries` is unknown input;
  `show fib entry` is the accepted form (the
  neighbouring `show fib paths` / `path-lists` forms
  were not probed and stay as rendered, unverified).
  Patch 118 fixes the rendering (same-set removal
  retains the identity parameters in the tunnel
  record — no new persisted store — renders the
  parameter deletes, omits `dst_port` from the
  VXLAN delete, and unprotects before the SA/GRE
  deletes) and the retraction synthesis (parses the
  displaced create lines in both port spellings, so
  pre-F20 plans retract; an identical-normalised-
  params guard keeps the spelling-upgrade tunnel
  alive, while a `dst_port`-only change still
  deletes and re-creates; `protect del` is
  synthesised when a surviving GRE loses its
  protection, accepting both protect spellings in
  displaced plans; both anti-replay spellings
  retract as no-ops), and adds the probe-observed
  idempotence markers (`doesn't exist`; SA/protect
  `failed: -6` on retract, SA re-add `failed: -116`
  on apply), intent-gated. Not probed: deleting a
  tunnel/loopback while up or bridged (the agent
  sets state down first), SA delete while still
  protected (the same-set path now unprotects
  first; the retraction path still lets the GRE
  delete carry the protection away), IPv6 tunnel
  endpoints. Verified by the pinned-VPP probe and
  agent unit tests (rendering fixtures, retract
  synthesis incl. old spellings, identical-params
  guard, protect synthesis, marker classification);
  no sub-entry pass is recorded here and the open
  count stays 21: live confirmation (tunnel
  create/remove/re-apply and IKEv2 profile +
  anti-replay on the AF-XDP legs) is re-validated in
  tranche 5.
- Finding F24 (Phase 6 tranche 5, 2026-12-15:
  P6-03b/04b passed — F19/F20/F21/F22 and patch 118
  all confirmed live — but P6-05b failed: the ported
  VXLAN tunnel created, ARP encapsulated and the
  peer reply returned, yet `vxlan_tunnel0` rx stayed
  0 and the neighbor never resolved, with
  `nat44-ed-out2in-slowpath no translation`
  incrementing on inbound tunnel packets) is
  code-fixed in patch 119. Isolation on the
  extracted pinned VPP 27.02 (packet-generator
  injection into a NAT44-out WAN with a VXLAN
  tunnel terminating on its address) proved the
  mechanism: the out2in feature drops inbound
  tunnel-endpoint UDP before VXLAN decap, and a
  NAT44 identity mapping for the local VXLAN port
  lets it decapsulate (ICMP reply through the
  tunnel; re-add -81 `VALUE_EXIST`, re-delete -6
  `NO_SUCH_ENTRY`, both classified). The same probe
  showed IKE UDP 500 without an identity mapping
  drops the same way and GRE/ESP identity mappings
  (protocol 47/50, port 0) are accepted and pass
  traffic to `gre4-input` — but no VPP tunnel mode
  exposes GRE/ESP/IKE on the WAN (all ride the
  VXLAN underlay; PSK/IKEv2 GRE+IPsec is inside
  it), so the fix maps only the VXLAN endpoint:
  the org VXLAN port and every tunnel's effective
  local port (`dstPort`, else org port, else 4789)
  on every WAN carrying the NAT44 out feature
  (general WAN NAT or the firewall
  port-forward/1:1 path), mirroring the original
  agent's `add-vxlan-config` identity mapping on
  all WAN interfaces and extending it to
  per-tunnel ports. `nat44 forwarding enable` was
  rejected: the original explicitly disables
  forwarding, and it would pass all untranslated
  inbound traffic, not just the tunnel endpoint.
  Kernel planes need nothing (masquerade is
  postrouting-only; local delivery is never
  intercepted — why P6-05c/d passed). Verified by
  the pinned-VPP probe and agent unit tests
  (translator identity lines incl. org/per-tunnel
  ports and the no-NAT exclusion, body fixture,
  classification audit); no sub-entry pass is
  recorded here and the open count stays 21:
  P6-05b (tunnel traffic + delete/re-apply) is
  re-validated in tranche 6.
- Finding F25 (Phase 6 tranche 6, 2026-12-16:
  P6-05b PARTIAL — F24 confirmed fixed live
  (identity mapping present, neighbor resolved,
  tunnel ping/iperf3-MSS-1200/delete/re-create/
  repeated apply all pass) but forward
  default-MSS TCP blackholed, DF ping -s 1472
  100% loss vs -s 1400 passing) is code-fixed in
  patch 120. Root causes, both probe-verified on
  the extracted pinned VPP 27.02: (1) the agent
  never rendered the backend-computed
  `tcp-mss-clamp` (a note claimed it was applied
  outside the plan; the original agent renders
  `set interface tcp-mss-clamp loop<N> ip4 tx
  ip4-mss <m> ip6 tx ip6-mss <m>` on the routing
  loopback — set/repeat/disable and `show
  interface tcp-mss-clamp` all accepted); (2) the
  loopback MTU line used the physical form `set
  interface mtu <n> loop<N>`, rejected as
  Unsupported (exit 0, no error marker, silently
  ignored), leaving loop0/vxlan_tunnel0 at MTU
  9000 with no clamp and no PTB — the protocol
  form `set interface mtu packet <n> loop<N>`
  sets the L3 MTU. The backend also now charges
  the real 50-byte VXLAN overhead (outer Ethernet
  14 + IP 20 + UDP 8 + VXLAN 8) for unencrypted
  tunnels in the clamp derivation, a deliberate
  deviation from the fork's 0: 1500-MTU WAN clamp
  1410 (was 1460, which plus overhead exceeds the
  WAN MTU); encrypted keeps 150 (VXLAN+GRE+ESP);
  jumbo WANs unchanged. Kernel-family planes
  render no clamp rule (tunnel device MTU +
  kernel PMTU, why P6-05c/d passed) and the note
  now says so. Retraction of a clamp line is a
  no-op (dies with the loopback). Verified by the
  pinned-VPP probe and agent/backend unit tests
  (clamp + packet-MTU rendering fixture,
  tunnel_mtu overhead cases); no sub-entry pass
  is recorded and the open count stays 21:
  P6-05b (forward default-MSS iperf3 completion,
  DF large-ping PTB-or-pass, delete/re-apply) is
  re-validated in tranche 7.
- Tranche 1-7 reflection (patch 121, 2026-12-16). Medium for every verdict below: the
  single-VM netns variant (runbook section 12) on the maintainer's VirtualBox VM, Ubuntu
  26.04, virtio management NIC plus veth lab interfaces, FRR control plane, management
  workflow (backend apply) throughout; evidence in the maintainer-side tranche records
  (`phase6-results-2026-12-13.md`, `phase6-results-tranche2..7-*.md` with evidence
  directories). Final verdicts, clean pass cited where an early tranche passed only with a
  workaround: P6-01a/b/c convergence PASS (tranche 3); P6-02a PARTIAL — binding and reboot
  persistence proven, link criterion unmet in the lab (tranche 2); P6-03c/04c/05c/05d kernel
  PASS (tranche 3); P6-03b/04b AF-XDP PASS (tranche 5); P6-05b AF-XDP tunnel PASS
  (tranche 7). Not run: every DPDK traffic leg (P6-03a/04a/05a, multi-VM/hardware), cradle
  legs, multilink legs (P6-08/09), LAN-NAT (P6-06), QoS (P6-07), FRR topical set (P6-11,
  incl. ED-02e), kernel QoS/multilink/quality legs (P6-12c/d/f), IKEv2 (P6-13), zebra-rs
  apt/readback (P6-14/15), traces (P6-16), applications (P6-17/18), managed-both-ends
  (P6-05f). The single-VM legs that were in scope are complete; ED-02 stays open on the
  legs above, and no parent closes.
- Defect history F1-F25, final state at patch 121: F1-F21 and F24/F25 are fixed in code
  (patches 84-120 as recorded above) and confirmed live in the tranche that re-ran their
  leg — F1/F3/F4/F5/F7/F8/F11 by the kernel management-workflow legs (tranche 3), F2 by
  P6-02a binding/persistence (link criterion excepted), F6/F12/F13 by normal Ansible runs
  (tranche 3), F9 by the GRE+xfrm workflow leg, F10 by the live token rotation executed in
  tranche 2 (the tranche-1 exposed token superseded), F14/F15/F16 in tranche 3, F17/F18 in
  tranche 4, F19/F20/F21 and the patch-118 argument shapes in tranche 5, F24 in tranche 6,
  F25 in tranche 7. F22 is a lab artifact (veth checksum offload), not a product defect;
  the lab fix (patch 117) was confirmed live in tranche 5. Still open, deliberately not
  closed by this reflection: F23 (apply success over a dead data plane — decision options
  (a) detect, (b) heal, (c) lab sequencing, recorded above; (c) is the current guard) and
  the multilink convergence-after-VPP-restart item from the F19 audit (high severity,
  needs its own design; see the F19 finding above).
- Tranche 8 reflection (patch 128, 2026-12-17). Medium: the same single-VM netns variant
  (maintainer's VirtualBox VM, Ubuntu 26.04, virtio/veth, FRR control plane, management
  workflow; evidence in `phase6-results-tranche8-2026-12-16.md` with its evidence
  directory). Verdicts exactly as judged: P6-06c kernel LAN-NAT 1:1 PASS in kernel form
  (bidirectional ping/iperf3, repeated apply idempotent, clean retract) with F30
  recorded — the same stored rule could not serve both planes, and patch 126 unified
  the saved shape afterward, so the pass is not carried forward silently and P6-06c
  re-validates in tranche 9 with the unified shape. P6-06b AF-XDP LAN-NAT 1:1 FAIL F27
  (plugin translation proven on the wire and under a manual route+neighbor workaround,
  456/499 Mbit/s, but no mapped-prefix route/neighbor was installed by the product, so
  return/inbound traffic died; the workaround is not a pass). P6-07b AF-XDP QoS FAIL F28
  (marker policer creation rejected, apply 502 deterministically). P6-07c kernel QoS
  tc HTB FAIL F31 (first apply on a default-noqueue interface, tc teardown not
  absence-tolerant, apply 502). F29: the AF-XDP-to-kernel plane switch without prior
  cleanup wedged apply until manual state surgery. F26 (lannat re-attach arc
  duplication, found by the pre-tranche probe) was not observed in tranche 8 — repeated
  applies kept a single feature entry — which does not refute it, as its re-attach path
  was not exercised. Fixes F26-F31 landed as patches 122-127 after the tranche,
  code-fixed (probe/unit verified as recorded in their entries above) with live
  re-validation pending tranche 9; this reflection records no new pass. ED-02a.1/a.2
  remain partial, no parent closes, count stays 21 parents.
- Tranche 9 reflection (patch 134, 2026-12-18). Medium: the same single-VM netns
  variant (maintainer's VirtualBox VM, Ubuntu 26.04, virtio/veth, FRR control plane,
  management workflow; evidence in `phase6-results-tranche9-2026-12-17.md` with its
  evidence directory; executed 2026-12-18). Verdicts exactly as judged: P6-06c kernel
  LAN-NAT 1:1 PASS with the same saved rule as the AF-XDP leg (patch-126 unified
  shape; bidirectional ping, iperf3 463/502 Mbit/s, repeated apply idempotent, clean
  retract — F30 fix confirmed live). Plane switch AF-XDP to kernel and back PASS
  without cleanup or state surgery (both applies 200, management route intact — F29
  fix confirmed live both directions). P6-06b AF-XDP LAN-NAT 1:1 FAIL F33 (patch-124
  advertisement broken in the real stack: FRR Null0 synced via linux-cp as a FIB drop
  overriding the rx route, NAT44 out2in dropped inbound initiation, context-less
  retract lines wedged subsequent applies; manual vtysh recovery is not a pass).
  P6-07b AF-XDP QoS FAIL F34 (apply 200, F28 fix confirmed, but classify hits 0 — no
  DSCP marking, no inbound policing). P6-07c kernel QoS tc HTB FAIL F35 (first apply
  200, F31 fix confirmed, HTB up and EF marking on the wire, but IP header checksum
  broken and classified TCP blackholed). F32: bare interface-map keys without the
  `pci:` prefix were silently inert (exposed by the F29 residue drop; documented form
  restored the leg). F26 arc re-attach check not reached (06b aborted first) — not
  refuted. F27/F28/F31 fixes confirmed at apply level; the F27 advertisement design
  itself is F33. Fixes F32-F35 landed as patches 129-133 after the tranche,
  code-fixed (probe/unit verified as recorded in their entries above) with live
  re-validation pending tranche 10; the F34 VLAN-tagged-interface limitation and the
  F33 dummy-route/linux-cp parts remain unprobed. This reflection records no new
  pass beyond the tranche-9 verdicts. ED-02a.1/a.2 remain partial — the IKEv2 legs
  are still missing even if P6-06/07 pass in tranche 10 — no parent closes, count
  stays 21 parents.
- Confidence: high for a–g; ED-02h.1-h.3 passed as recorded above, ED-02h.4 not run.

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
- Unblocks: ED-02f — a `--plane zebrars` run on the VM exercising OSPF/BGP/prefix/policy YAML. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-15.
- Sub-entries (patch 83; mirror ED-02f, one evidence run):
  **ED-04a** zebra-rs + kernel; **ED-04b** zebra-rs + VPP+AF-XDP
  (linux-cp into VPP); **ED-04c** zebra-rs + VPP+DPDK (linux-cp
  into VPP); **ED-04d** zebra-rs + cradle (tee into the eBPF
  engine). Each sub-entry requires the full topical set (OSPF,
  BGP, prefix-set/policy, dropped-knob notes) read back live on
  that combination. P6-15 previously named no data plane, so a
  kernel-only run could have closed ED-04 with the VPP and
  cradle combinations unproven.
- Confidence: high.

### ED-05 — zebra-rs apt-repo: end-to-end `apt` install on a real VM not yet confirmed
- Missing: In the sandbox, `apt` could not fetch the zebra-rs repo through the proxy redirect, so
  verification used directly-downloaded `.deb`s. The playbook's keyring+deb822+pin flow has not
  been run end-to-end by apt on a real VM.
- Evidence: PLAN §5.52 "an end-to-end apt run on a real VM is a Phase 6 leftover"; phase5-design §12.2 same.
- Why deferred: Sandbox proxy limitation.
- Unblocks: One Edge Ansible run with `edge_control_plane=zebrars` on the VM. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-14.
- Sub-entries (patch 83; mirror ED-02g): **ED-05a** zebra-rs
  package installed end to end by apt; **ED-05b** cradle-rs
  package likewise. The runbook previously made the cradle-rs
  package conditional ("if the cradle plane is selected"), so
  ED-05 could close with the cradle pin never fetched by apt.
- Closure audit (patch 218): supporting evidence exists (Ansible
  cradle runs through tranche 34; apt candidate = pin for both
  packages, installed and held, direct-.deb steps skipping), but
  the formal P6-14 leg -- fresh/pre-zebra VM, apt installs both
  pins unaided, pin survives `apt-get upgrade --dry-run` -- is
  not on record, so ED-05a/b do not formally pass yet. The leg
  is fixed as a tranche-35 precondition in the runbook; the
  direct-.deb fallback remains separate and not run.
- Confidence: high.

### ED-08 — Cradle dataplane: verb wiring done (patch 62); multilink steering implemented (patch 98), live leg remains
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
- Steering implemented (patch 98, 2026-12-13, design §12.10): the sync-engine-owned
  injection channel this entry waited for. Cradle forwarding does not consult kernel policy
  rules, but it consults zebra-rs's RIB (routes are teed into the eBPF pipeline), so a
  selection becomes a zebra-rs static route for the rule's prefix, merged into the plan's
  `routing_yaml` by the component composed into the real target — the document stays
  single-writer. Desired set, ml-core eligibility, quality monitor, staleness and
  fail-safe discipline are the kernel form's, reused. The resident loop re-applies the
  derived document only when a selection changes, skipping a cycle if a sync landed
  meanwhile; after 3 failed cycles it retracts the steering routes. Fallback
  by-destination omits the route; fallback drop renders the nexthop-key `blackhole`
  discard form (upstream `config-static.yang` verified at implementation time).
- Stated differences, not hidden parity: load-balancing is ECMP (flow hash, not
  per-packet); wan-rx is a counted degradation; a link without a known gateway cannot
  steer (zebra-rs nexthops are keyed by address, no interface-only form) and the plan
  notes it; one FIB means longest-prefix wins and same-prefix rules resolve to the first
  in evaluation order; a steering prefix colliding with an operator static route is
  refused by name; management-interface egress is excluded and refused (F5), and the
  merged document passes the nexthop preflight.
- Still missing: the live leg only. Whether the pinned zebra-rs 26.12.4 accepts the
  merged document (including the `interface:` nexthop leaf the translator already emits
  for operator routes and the `blackhole` key), whether cradle forwards a steering route
  whose egress is a kernel tunnel device (not an eBPF port — punt or drop), and quality
  re-selection / carrier-down failover under traffic were unverified until
  tranche 35, which PASSed B1/B2/B3/B5, left B4 PARTIAL and B6 blocked,
  and FAILed the hybrid topical set as F76-F78 (see the findings above);
  ED-08a/b do not close.
- Evidence: phase5-design §12.4 + §12.10; upstream zebra-rs `config.yang` /
  `config-static.yang` (static ipv4/ipv6 route lists, nexthop keyed by address,
  `blackhole`/`unreachable` enumeration, ECMP weight); `edge/agent/src/cradleml.rs`
  merge/selection/refusal tests and the engine integration test (document carries the
  steering route; policy removal retracts by absence).
- Why deferred: implementation is done; the remainder needs a live cradle VM.
- Unblocks: ED-02b.4 live run (which is also ED-08a/b's closing evidence).
- Sub-entries (patch 83): **ED-08a** IPv4 multilink steering on cradle — implemented,
  live leg ED-02b.4; **ED-08b** IPv6 multilink steering on cradle — implemented in the
  same injection form, live leg ED-02b.4. Both require the quality/failover behaviour,
  not only static nexthop selection, so neither closes on code alone.
- Confidence: high.

### ED-09 — SRv6: deferral lifted for the cradle plane (patch 62); linux-cp seg6 boundary guarded and plane exclusivity enforced (patch 100); live legs and any verb-level requirement remain
- Narrowed by patch 62 (2026-12-09): the cradle plane's control plane (zebra-rs) is
  SRv6-native (locators, EVPN-over-SRv6 encapsulation), and the cradle verb wiring of
  design §12.4 sits on that same model, so the project-wide "SRv6 is not used" deferral no
  longer applies to the cradle plane. No flexiWAN verb renders SRv6 constructs on any
  plane: the verb set carries no locator/SID/VNI fields, so there is nothing to map from.
- Patch 100 (2026-12-13) closed the code half: (1) the pinned VPP's linux-nl plugin was
  verified from the pinned build to import no seg6 handling (its only encap getter is
  MPLS), so zebra-rs seg6-encap routes cannot survive linux-cp conversion into VPP — an
  upstream boundary, not a translation gap. The agent now guards it: on a VPP data plane
  with zebra-rs, every apply dumps the kernel FIB and warns loudly, naming each
  `encap seg6` prefix linux-cp cannot convert (management-egress routes excepted); the
  apply still succeeds because the routes are not this configuration's doing. Plain
  nexthop-object routes without encap remain a live-verification question. (2) Plane
  exclusivity is enforced: the agent's single dataplane selection already made
  cradle-tee and linux-cp mutually exclusive by construction, and the Edge Ansible now
  converges a plane switch — a non-VPP selection stops/disables a previously installed
  VPP and its vfio bind unit, and each control-plane selection stops/disables the other
  daemon.
- Still missing: live verification of (1) and (2) on the VM/hardware (ED-09a/b), and a
  design for any future verb-level SRv6 requirement (ED-09c). Tranche note (patch 121):
  plane-switch exclusivity was observed live for the kernel selection (tranches 2-3:
  VPP and the vfio-bind unit stopped/disabled), which is partial evidence toward ED-09b's
  mechanism only — the cradle-tee half was not run, so ED-09b does not pass.
- Evidence: PLAN §5.33 user decision "deferred on the premise that SRv6 is not used";
  phase5-design §1, §10, §12.4; `phase5-frr-vpp-sync-findings.md` item 1.
- Why deferred: (1) is a VPP-plane verification question; (2) has no requirement behind it.
- Unblocks: A requirement that uses SRv6 on a VPP plane, or a verb-level SRv6 requirement.
- Sub-entries (patch 83): **ED-09a** zebra-rs nexthop-object
  / seg6-encap routes surviving linux-cp conversion into VPP,
  verified live (attachment form — AF-XDP vs DPDK — is N/A as a
  separate sub-entry: conversion is the control path into VPP,
  identical for both attachments; the run records which
  attachment carried the traffic check); **ED-09b**
  cradle-tee + linux-cp mutual exclusivity enforced and
  verified (selecting cradle cannot leave linux-cp programming
  VPP, and vice versa); **ED-09c** verb-level SRv6 design, if
  a requirement appears. ED-09a/b are verification gates,
  ED-09c is requirement-triggered; none closes another.
- Confidence: high.

### ED-14 — FRR live-daemon verification gap carries into the VM era
- Missing: Beyond ED-02d: in-sandbox, FRR daemons could not be started at all (cap_net_admin /
  cap_net_raw / cap_sys_admin absent), so no live load or readback of *any* generated FRR config
  exists from the sandbox phase; the VM (Dec 5) runs FRR 10.5.1 but a generated-config live
  apply+readback cycle is not recorded in the sources inspected.
- Evidence: PLAN §5.52 "the FRR-side vtysh cross-check has not been performed (…Podman cannot be used in this VM)"; alignment record of `vtysh -C` exit-0-only verification.
- Why deferred: Capability limits in sandbox; VM Phase 6 just started.
- Unblocks: One apply of a translator-generated OSPF+static config on the VM's FRR with readback. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-11.
- Sub-entries (patch 83; mirror ED-02d, one evidence run):
  **ED-14a** FRR live apply + readback with kernel FIB;
  **ED-14b** FRR + VPP+AF-XDP (routes visible in VPP via
  linux-cp); **ED-14c** FRR + VPP+DPDK (same linux-cp leg on
  the DPDK attachment). FRR + cradle is N/A: cradle requires
  zebra-rs. A kernel-FIB-only pass (the single-VM variant's
  standalone leg) passes ED-14a only.
- Tranche 1-7 note (patch 121): the running FRR on the VM accepted and installed managed
  static routes through the management workflow on the kernel plane (tranches 2-3, incl.
  tunnel routes) and, via linux-cp, into the VPP FIB on AF-XDP (tranches 5-7). Partial
  evidence for ED-14a/b only; the P6-11 topical set (OSPF+static apply with readback,
  prefix/policy, `get-bgp-status` live data) was not run, so no ED-14 sub-entry passes.
- Tranche 16 note (patch 152 reflection, 2026-12-20, single-VM netns scope): the P6-11
  topical set ran. ED-14a (P6-11a, kernel) is PARTIAL — via `ospf.custom`, OSPF Full/DR,
  BGP Established, prefix exchange both ways, `get-bgp-status` live data, change
  convergence without an FRR restart, idempotent second apply and clean retract; but
  the physical-interface OSPF designation rendered nothing (G1), redistribution peer
  visibility was unproven, and BGP `sendCommunity` was silently dropped (G2, both
  planes). ED-14b (P6-11b, AF-XDP) FAILed as F46 — WAN-address-destined BGP/OSPF
  unicast dropped at NAT44 out2in / ip4-local, OSPF stuck in ExStart, BGP in Connect,
  no peer prefix in either FIB. P6-11d (ED-02e) is PARTIAL — generated `flexiwan-`
  names retained on both planes, G3 undefined route-map reference accepted by the live
  FRR. G1/G2/G3 are code-fixed in patch 150 and F46 in patch 151; live re-validation
  is pending tranche 17 (P6-11a interface-OSPF-only + send-community readback +
  redistribution visibility; P6-11b Full/Established/FIB/ping/arc readback/retract;
  P6-11d skeleton). No ED-14 sub-entry passes, and the code fixes do not upgrade the
  judged tranche 16 results.
- Tranche 17 note (patch 155 reflection, 2026-12-20, single-VM netns scope): ED-14a
  (P6-11a, kernel) **PASS**ed -- interface-OSPF only (G1 confirmed), OSPF Full/DR, BGP
  Established, prefix exchange, `sendCommunity` both forms read back (G2 confirmed),
  redistribution peer visibility proven by the complementary leg (the
  gateway-is-the-peer shape did not install; mechanism inferred, forwarding-address
  capture not taken), `get-bgp-status` live data, convergence without an FRR restart,
  idempotent second apply, clean retract. ED-14b (P6-11b, AF-XDP) **FAIL**ed as
  F47/F48 -- the F46 parts confirmed live and the leg progressed to BGP OpenSent /
  OSPF Exchange, but the linux-cp tap MTU 9000 against the saved 1500 made the peer
  reject OSPF DBD (F47), and the peer's BGP OPEN never reached bgpd (F48; correction:
  it never reached the tap -- the record's interleaved-tcpdump attribution was wrong,
  and NAT44's pre-arbitration TTL-1 time-exceeded is probe-proven in patch 154).
  P6-11d (ED-02e) is PARTIAL -- route-map skeleton and generated names retained on
  both planes (G3 confirmed), ACL bodies absent with NO_MATCH journal. P6-16a
  (AG-09a.1) is PARTIAL -- quiet-window no-traffic response separated but not `[]`,
  real trace rows and disarm confirmed. F47 plus the 11d ACL bodies and 16a
  empty-list shape are code-fixed in patch 153, F48 in patch 154; live re-validation
  is pending tranche 18 and does not upgrade these judged results. ED-14 stays open
  (ED-14b FAIL, ED-14c not run); no parent closes, count stays 21 parents.
- Tranche 18 note (patch 156 reflection, 2026-12-20 night, single-VM netns
  scope): ED-14b (P6-11b, AF-XDP) is **PARTIAL** -- the F47/F48 fixes are
  confirmed live (VPP interface/tap MTU 1500 matching the saved value with
  no manual correction, OSPF Full/DR, BGP Established, ttl-1 diverted
  counter rising with ip4-icmp-error unchanged, routes in kernel + VPP FIB,
  forward client ping and iperf 529 Mbit/s, idempotent second apply, clean
  retract, DIA recovery), but the reverse-initiated ping was 100% loss at
  NAT44 out2in `no translation` (mechanism determined; normal NAT semantics
  versus inconsistency with the BGP-advertised LAN is a maintainer judgment
  item, no defect number assigned). Maintainer decision 2026-12-21
  (patch 157, see ED-02d.2): reverse-initiated ping under explicit
  `wanNatEnabled=True` is accepted original NAT semantics, N/A for this
  leg; criteria narrowed to forward traffic + advertisement/convergence,
  so ED-14b **passes in the single-VM netns scope** on the tranche-18
  evidence. P6-11d
  (ED-02e) **PASS**ed -- ACL `deny any` bodies retained in the
  running-config, no new NO_MATCH journal. P6-16a (AG-09a.1) is PARTIAL --
  no-traffic `traces:[]` confirmed and ping traffic returned real trace
  rows with disarm, but iperf high-rate traffic returned `[]` from the verb
  and manual vppctl also captured no data packets (F49; probe 2026-12-21
  proved VPP AF-XDP-input capture behaviour, not a verb defect, and
  AG-09a.1 passes under ping-rate acceptance -- see AG-09). ED-14 stays open
  (ED-14c not run; ED-14b passes per the 2026-12-21 decision above);
  no parent closes, count stays 21 parents.
- G1/G2/G3 note (patch 150): see ED-02d. The interface-OSPF rendering,
  BGP send-community and LAN NAT route-map skeleton fixes are
  code-complete and test-verified; tranche 17 confirmed G1/G2 live
  (ED-14a PASS) and the G3 skeleton (P6-11d PARTIAL).
- F46 note (patch 151): see ED-02d. The WAN-address local-control
  delivery fix (identity mapping plus the reflexion-local-control
  plugin node) is code-complete and probe-verified on the pinned
  VPP; tranche 17 confirmed its parts live but ED-14b still FAILed
  on F47/F48.
- F47 note (patch 153): see ED-02d. The saved-MTU propagation fix
  (VPP interface rendering, explicit tap set, both-sides readback,
  retract restore), the redistribution ACL deny-any bodies
  (P6-11d) and the empty-trace empty list (P6-16a) are
  code-complete and test-verified; tranche 18 confirmed them live
  (P6-11b MTU readback/OSPF Full, P6-11d PASS, P6-16a no-traffic
  `[]`), with P6-11b/16a still PARTIAL on other criteria. F48 is
  code-fixed separately in patch 154.
- F48 note (patch 154): see ED-02d. The TTL-1 local-control
  diversion (NAT44 out2in TTL check before arbitration killed
  the peer's BGP OPEN) is code-complete and probe-verified on
  the pinned VPP; tranche 18
  confirmed it live (P6-11b BGP Established, ttl-1 diverted
  counter rising, ip4-icmp-error unchanged), with the leg still
  PARTIAL on the reverse-initiated ping judgment item.
- Confidence: needs coordinator check.

---


### ED-18 — VPP+DPDK egress scheduling via a kernel tc hop (variant a designed patch 97, implementation steps 1-5 landed patches 101-105; live validation pending)
- Missing: Real egress scheduling on a VPP plane without forking VPP. Patch 47 degrades QoS to classification + DSCP marking + policing; the scheduling rows are counted and dropped. The maintainer directed the ED-18 design on 2026-12-13, ahead of a concrete deployment, so the design now exists: `docs/edge/phase5/ed18-wan-af-packet-tc-design.md` (+ `.ja.md`), and gave the implementation go-ahead the same day: step 1 (plane identity + Ansible) landed as patch 101, step 2 (name resolution + pre-flight) as patch 102 and step 3 (QoS HTB rendering) as patch 103 and step 4 (retraction + watchdog) as patch 104 and step 5 (docs/runbook) as patch 105; all live legs remain.
- Variants (maintainer question, 2026-12-08; verified against how each interface type transmits): AF-XDP transmit bypasses the kernel qdisc, so "LAN=DPDK, WAN=AF-XDP" alone does NOT let tc shape VPP egress. (a) WAN as a VPP af-packet interface — transmit goes through `dev_queue_xmit`, tc HTB on the host netdev applies natively, at af-packet speeds (sufficient when the WAN line rate is the ceiling); designated the leading candidate 2026-12-08 and now designed. (b) AF-XDP receive-only + tap egress + tc HTB — fallback, not designed.
- Design summary (ED-18a): LAN stays DPDK, listed WAN interfaces are kernel-owned af-packet host interfaces created by Ansible with `qdisc-bypass-disable` mandatory (bypass on = silent no-op, verified in the pinned VPP), linux-cp unchanged, HTB tree reuses patch 60's mapping on the physical netdev keyed by patch 47's DSCP marks, ingress policing stays in VPP, tc/apply failure is a hard fail (no note-counted unscheduled outcome on this variant), management interface absolutely excluded. Selection surface is a fifth `DataPlane` value `vpp-dpdk-afpacket-wan` plus `edge_af_packet_wan_interfaces` (landed, patch 101). Decision points D1-D9 were settled by the maintainer on 2026-12-13 (record at the end of design §9): D1-D3 and D5-D8 as recommended; **D4 against the recommendation — performance priority, tso/gso/gro stay enabled and GSO accounting distortion is accepted** (explicit `edge_af_packet_wan_offloads`, never a driver default); D9 deferred to the a.5 measurement leg. Step 1 also landed the Ansible refusals (§4.3 items 1-3, 6), host preparation (shared MTU variable, no IP on the physical netdev, explicit offloads), post-start verification that each af-packet interface exists with qdisc bypass disabled, vfio exclusion of the listed WAN devices, and teardown (HTB qdisc removal placeholder, creation exec and host-prep removal, nothing implicitly restored). Step 2 (patch 102) landed the `af_packet_dump` name-resolution chain, the agent-unit list plumbing, and the apply-time pre-flight (cross-check, §4.3 items 4-5, management exclusion, af-packet presence, qdisc-bypass proof from `show hardware-interfaces` detail — correcting step 1's `show host-interface` assumption, which the pinned binary does not implement — and `tc` availability), all refusing by name before partial application. Step 3 (patch 103) landed the rendering: a policy bound to an af-packet WAN interface renders patch 60's HTB tree on the physical netdev (no pedit assertion, no tc ingress), its scheduling rows are applied and not counted as dropped, rows bound elsewhere keep the counted disclosure, the pre-flight judges the plan's tc lines before partial application, and the quality-monitor probe — found unmarked (DSCP 0) by the §3.8 check — now marks CS6 at origin (policy-rewrite bound and VPP egress-mark survival are ED-18a.3 live items, as is tunnel outer-header marking per form; no form is known not to propagate, so no note is counted yet). Step 4 (patch 104) formalised retraction and the watchdog: rebuild-managed HTB convergence (old-or-new plan teardown and rebuild, listed-netdev convergence on a full apply entering or leaving the variant, management never a teardown target, partial-rebuild failure restoring the previous tree), Ansible plane-switch HTB removal with the vfio WAN exclusion rendered only on the hybrid plane (re-listing a former WAN device restores its binding), and the watchdog's named `af-packet-unverified` error state — VPP returning without the saved plan's af-packet interfaces, or with bypass enabled or unproven, attempts no partial restore and restores when they return, the restore's pre-flight re-verifying bypass first.
- Evidence: phase5-design §11.8 QoS alternatives; pinned VPP af_packet API/CLI verified against the extracted tree 2026-12-13. No performance numbers are claimed; design §8 (ED-18a.5) defines the measurement.
- Why deferred: The live legs await Phase 6 hardware/VM time (runbook P6-22a-e, written in patch 105); D9 awaits the a.5 measurement. Recorded costs: WAN port leaves the DPDK fast path (kernel-path ceiling, extra CPU), an extra managed hop for Ansible and the watchdog, per-tunnel granularity bounded by DSCP keying.
- Unblocks: A deployment that hard-requires egress scheduling on the VPP plane (the §11.8 re-examination condition), once implemented and validated.
- Sub-entries (patch 83) — **alternatives, not both required**: **ED-18a** WAN af-packet + tc HTB, subdivided by the design: **a.1** design recorded (done, patch 97; no traffic claim); **a.2** implementation unit/render evidence (steps 1-4 of 4 landed, patches 101-104, docs/runbook step 5 patch 105 — enum/parse, Ansible syntax/render/refusal fixtures, dump parsing, pre-flight refusal fixtures, HTB translator golden fixtures and note-count assertions, retraction/watchdog convergence and named-error fixtures; the implementation evidence is complete, but no a.2 pass is recorded yet — runbook P6-22b is the audit that records it); **a.3** live shaping under traffic (P6-22c: HTB class counters prove scheduling and bypass-off, realtime limit%, borrowing, default class, tunnel outer-header marking per form); **a.4** retraction/persistence (P6-22d: policy removal, plane switch, reboot, watchdog; management untouched); **a.5** performance measurement on target-class hardware (P6-22e; a VM number does not pass, and the D9 acceptance criterion/verdict slot is left for the maintainer at measurement time). **ED-18b** AF-XDP receive-only + tap egress + tc HTB (fallback). ED-18 closes when one alternative is designed, implemented and validated under traffic **and** the other is recorded here as superseded/N/A by maintainer decision; a.1 alone closes nothing.
- Confidence: high (design grounded in the pinned VPP surface and existing QoS renderings; live behaviour unmeasured).

## Multilink

### ML-01 — Real-traffic verification of the plugin (D4 proper) is the only thing left — and it is entirely open
- Missing: Packet-level verification on a real VM: forwarding through `reflexion-fwabf`,
  counter increments (policy matched/applied/dropped/fallback; label hits/misses/enforced_*),
  enforcement direction, tunnel-loopback traffic, quality-driven re-selection, carrier-down failover.
  Control plane, CLI, binary-API round-trip, full-sync/no-op/revoke cycles were all verified live
  against extracted VPP 26.06 and pinned 27.02 in the sandbox — with all counters at 0.
  Tranche 20 (2026-12-22, single-VM netns scope) ran the AF-XDP
  core legs as FAIL (F52): counters and label hits moved in
  priority/swap order, but steered traffic blackholed out of
  neither WAN and carrier-down failover was absent, while plain
  DIA without the policy was healthy and retract restored
  traffic. ML-01a does not pass; F52 is fixed in code in patch
  167, live re-verify pending tranche 21. Tranche 21
  PASSed the core re-verify (F52 confirmed fixed live);
  ML-01a still does not pass (carrier timed leg pending
  tranche 22 after patches 172-173, quality/IPv6/
  override/load-balancing and kernel legs remain).
  Tranche 22 PASSed the carrier timed leg P6-09b
  (1.03 s interruption, 4 lost, failback about 3 s);
  ML-01a still does not pass (quality re-selection,
  IPv6, override, load-balancing and kernel legs
  remain for tranche 23). Tranche 23 PASSed quality
  re-selection (about 15 s to WAN-B under netem
  delay400, about 30 s back), load-balancing (both
  labels took hits) and the per-policy override
  (only the tightened policy moved), and FAILed
  IPv6 multilink as F57 (policy6 matched 113,920 /
  applied 0 / fallback 113,920, plain routing only;
  no gateway6 in the original, v6 next-hop source a
  maintainer design decision; patch 178 names
  unsteerable rules, no steering added); the kernel
  leg (ED-02b.1, not ML-01) FAILed as F58/F59.
  ML-01a still does not pass (IPv6 steering
  remains). Closure audit (patch 218): still not
  passed -- AF-XDP IPv6 multilink steering has no
  post-gateway6 pass (tranche 24 F60; tranche-25
  candidate core is DIA-default evidence, not
  policy6/label6), and tunnel-loopback traffic
  and enforcement direction have no formal leg;
  ML-01 stays open on ML-01b/c in any case.
- Evidence: PLAN D3 note ("traffic injection is blocked in this sandbox… leftovers handed to real hardware"), D4/D5 notes ("all that remains is the real-traffic verification on the user's VM, shared with the main body of D4 (including counter movement and quality-driven re-selection)"); `edge/vpp-plugin-multilink/README.md` (~108–114); multilink design status header (said "D5 open" until patch 22 corrected it).
- Why deferred: Traffic injection is impossible in the sandbox (see ED-02b).
- Unblocks: ED-02 VM setup with two interfaces/links and a traffic generator or peer. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-08/P6-09. The single-VM netns variant (runbook section 12) supplies both links and the peer inside the existing VM and unblocks the quality re-selection leg via `tc netem` (no impairment VM); forwarding/counters/failover/quality can pass ML-01a there on the vpp-af-xdp plane; ML-01 itself stays open until ML-01b (DPDK) and ML-01c (managed both ends) pass, and performance remains ML-04/hardware.
- Sub-entries (patch 83): **ML-01a** plugin real traffic on
  VPP+AF-XDP; **ML-01b** plugin real traffic on VPP+DPDK;
  **ML-01c** managed-both-ends direction independence (two
  registered edges, each following its own policy — needs the
  multi-VM topology; the attachment used is recorded, and one
  attachment suffices for this leg because the policy machinery
  is the plugin's, not the attachment's). Each of a/b requires
  the full topical set: forwarding, counters, enforcement,
  tunnel-loopback traffic, carrier-down failover, quality
  re-selection, IPv6 form, per-policy overrides,
  load-balancing group. Kernel multilink is not ML-01 (it is
  ED-02b.1); cradle steering is ED-02b.4 (ED-08). The
  previous wording let the single-VM variant close ML-01 on
  vpp-af-xdp over veth alone; under the closure rule that
  passes ML-01a (minus ML-01c) and ML-01 stays open until
  ML-01b and ML-01c pass.
- Dump-reconcile note (patch 159, maintainer decision
  2026-12-21): the F19-audit high-severity item —
  convergence reporting success against an empty fwabf
  plugin after a VPP restart — is implemented as
  dump-reconcile re-inject (option (i); design
  `docs/edge/phase5/phase5-multilink-dump-reconcile.md`),
  including the quality-monitor periodic re-feed from
  the same-shape audit. It worked live in tranche 20
  (dump mismatch journalled, state invalidated, policy
  re-injected in full, watchdog restore converged in
  about 52 s), but that restart leg was PARTIAL: the
  first apply still 502ed on the F53 race and traffic
  stayed blackholed by F52. F52/F53 are fixed in code
  in patches 167/168, live re-verify pending tranche
  21; ML-01/ML-01a do not pass on this and the count
  stays 21 parents.
- Confidence: high.

### ML-04 — Plugin data path uses a single global mutex (recorded simplification)
- Missing: The design's per-worker sharding was not implemented; plugin state sits behind one
  mutex taken once per frame. Throughput impact on multicore is unmeasured (and unmeasurable
  until ML-01 traffic exists).
- Evidence: `docs/internal-design.md` §7 — "a recorded simplification of the design's per-worker sharding (design section 4, D3 notes)"; PLAN D3 note (same, with revisit condition "revisit if multicore throughput becomes a problem").
- Why deferred: Simplicity/safety for D3; revisit only if multicore throughput becomes a problem.
- Unblocks: ML-01 performance results showing contention. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-10 (observation during ML-01). Single-VM netns variant numbers (section 12) do not close this item: veth/CPU bounds arrive before the mutex.
- Sub-entries (patch 83): **ML-04a** throughput/mutex
  measurement on VPP+DPDK (the higher-rate attachment; the
  measurement that can close or sustain this item).
  VPP+AF-XDP is **N/A, with reason**: the mutex is in the
  plugin frame path common to both attachments, and a bound
  established at DPDK rates bounds the lower-ceiling AF-XDP
  form; if ML-04a shows contention and the plugin is sharded,
  re-measurement is again ML-04a. Kernel/cradle are N/A (no
  plugin). Single-VM netns numbers pass nothing here.
- Confidence: high.

### ML-06 — CLI transport cannot create ACLs / reset stats on this VPP build (binary API is the only full path)
- Missing: The `vppctl` (CLI) fallback transport returns precise errors for ACL creation and
  stats reset (those CLIs don't exist on the pinned build); only ACL-less policies work fully
  over CLI. This is a limitation to keep visible, not a bug.
- Evidence: PLAN D5 note; `docs/internal-design.md` §4 `multilink.rs` — "CLI transport for bring-up, which cannot create ACLs on this VPP build and says so".
- Why deferred: VPP build limitation; binary API is the primary transport by design (§5.3).
- Unblocks: Nothing on reflexion's side unless the VPP build gains those CLIs.
- Sub-entries (patch 83): **ML-06a** ACL-creation CLI appears
  on the pinned VPP build (and the CLI transport uses it);
  **ML-06b** stats-reset CLI likewise. One CLI appearing
  narrows ML-06 to the other sub-entry; the parent closes
  only when both exist or the maintainer revisits the
  keep-open decision for the remainder.
- Confidence: high.
- Decision (2026-12-11): offered closure as a recorded limitation, the maintainer chose
  to keep ML-06 open as a visible limitation. It remains open by choice until the VPP
  build gains ACL-creation / stats-reset CLIs or the maintainer revisits the decision.

## Deployment and operations

### OP-01 — reflexion's own deployment is undecided / deferred
- Missing: No decision on how/where reflexion itself is deployed in production: free domain /
  free VPS options were explicitly left undecided, and "deployment is considered last".
- Evidence: Project decision recorded 2026-12-01 (deployment last; free domain/VPS undecided) — carried in project memory; no deployment section exists in verify-full docs beyond local run instructions.
- Why deferred: Explicit user decision to defer deployment until the implementation/verification phases finish.
- Unblocks: User decision on domain/hosting, after Phase 6.
- Sub-entries (patch 83): none — the hosting options are
  alternatives, not required variants. OP-01 closes on the
  maintainer's deployment decision plus the chosen form being
  live; unchosen options need no disposition beyond the
  decision record.
- Confidence: needs coordinator check (evidence is in project memory/PLAN context, not in verify-full docs).

### OP-03 — aikonlee (Node) Ansible: live-host full run of setup-26.04.yml and teardown.yml never done
- Missing: For the *reference* aikonlee environment (`~/workspace/reflexion/ansible/aikonlee/`, not in
  verify-full): setup-24.04.yml had a full live run; setup-26.04.yml was verified only to the
  container package layer (distro Node/npm/Redis install, noble-suite MongoDB 8.0.38 install +
  mongod start); teardown.yml was syntax-checked only.
- Evidence: PLAN §5.14 verification results; §5.22 residual list — "an end-to-end run of setup-26.04.yml on a real host, a live run of teardown.yml" (still listed as residual there; no later PLAN section closes it).
- Why deferred: 24.04 run sufficed to rebuild the live-interop environment (§5.22).
- Unblocks: One real-host (or fresh VM) run of each. Note: this is the *Node reference* env, not reflexion itself — low product value unless the interop rig is rebuilt on 26.04. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-20 step 2.
- Sub-entries (patch 83): **OP-03a** aikonlee
  `setup-26.04.yml` full live run; **OP-03b** aikonlee
  `teardown.yml` live run. (setup-24.04.yml already ran live
  and is not a sub-entry.) One playbook's pass does not close
  the other. The management-Ansible first live run is a
  separate remainder (BE-05 appendix; runbook P6-20a) and
  passes neither sub-entry.
- Confidence: high.

### OP-04 — Edge Ansible teardown.yml live run not recorded
- Missing: The reflexion Edge playbook's teardown has no recorded live execution (setup got its
  first live run on 2026-12-05, producing patches 15/16; teardown is not mentioned).
- Evidence: PLAN 2026-12-05 patch-15/16 section (setup only); `ansible/edge/README.md` verification-status section (rewritten in patch 22 after the first live run; teardown itself still has no live run).
- Why deferred: Setup verification took priority in the first VM run.
- Unblocks: Running teardown on the VM after Phase 6 testing. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-21.
- Sub-entries (patch 83): **OP-04a** teardown after a
  DPDK-bound install (NICs unbound back to kernel drivers —
  the form P6-21 was written for); **OP-04b** teardown after
  a non-DPDK install (kernel / VPP+AF-XDP / cradle: units,
  state and host networking restored, no unbind leg). A
  teardown recorded on one form does not prove the other.
- Confidence: needs coordinator check.

### OP-05 — VPP pin is a master daily; switch to fdio/2702 on the 27.02 release is future work
- Missing: The playbook pins `27.02-rc0~975-g84d995637` from `fdio/master` (apt pin + hold).
  When VPP 27.02 ships, `fdio_repo` must be switched to `2702` and the pin dropped/re-pinned —
  and the multilink plugin's in-tree build is currently 27.02-only (the 26.06 build requires
  the D3-state tree).
- Evidence: `ansible/edge/README.md` VPP section; phase5-design §8; PLAN §5.43, D4-prep note ("the in-tree build is 27.02-only; the 26.06 build uses the tree as of D3").
- Why deferred: 27.02 had not shipped at decision time.
- Unblocks: The 27.02 release appearing in fdio/2702.
- Sub-entries (patch 83): **OP-05a** `fdio_repo` switched to
  `2702` and the pin re-pinned on the 27.02 release, Edge
  Ansible converging on it; **OP-05b** multilink plugin
  build + load verified against the released 27.02;
  **OP-05c** LAN-NAT plugin build + load likewise. The repo
  switch alone (or one plugin) does not close OP-05.
- Confidence: high.

### OP-07 — No installation media or virtual-appliance images (download distribution implemented, patch 77)
- Missing: reflexion ships no ISO installer and no pre-built virtual appliances (VMware/KVM/VirtualBox), which the original's installation section is built around. The download-distribution half is done (patch 77, see the appendix): a `vX.Y.Z` tag publishes management (backend + frontend bundle) and edge (agent) tarballs with `SHA256SUMS` and build-provenance attestations as a GitHub Release, and the tarballs feed the existing manual and Ansible install routes. What remains is media/images, which need image-building tooling this repository does not have and hypervisor validation it cannot do here. The release workflow itself has not yet run on GitHub — the first tag (or a `workflow_dispatch` dry run) is the maintainer's act that proves it.
- Evidence: flexiWAN docs walk, Installation (System Requirements; Supported platforms; Getting & Installing; Installing) and Guides > Baremetal / VM installation; `scripts/package-release.sh` + `.github/workflows/release.yml` (patch 77).
- Why deferred: OP-01 (deployment considered last); source + Ansible sufficed for development and Phase 6. The maintainer entered the deployment cluster on 2026-12-11 and chose the distribution half first.
- Unblocks: An image-building slice (ISO/appliance tooling) plus a hypervisor to validate the images on; separately, the maintainer's first tag or dispatch run to prove the release workflow live.
- Sub-entries (patch 83): **OP-07a** release workflow proven
  live on GitHub (first tag or dispatch dry run — until then
  the distribution half is local-verified only); **OP-07b**
  ISO installer image, validated by installing from it;
  **OP-07c** VirtualBox appliance image, validated by booting
  it; **OP-07d** KVM appliance image likewise; **OP-07e**
  VMware appliance image likewise; **OP-07f** (patch 87,
  CI half implemented in patch 96) the reflexion VPP
  plugins built by the release workflow itself — the
  workflow now fetches the pinned .deb set
  (`scripts/fetch-pinned-vpp.sh`, pin read from the Edge
  Ansible, sha256-verified, extracted without
  installing) and builds both plugins on the runner, so
  the tarball no longer carries the declared skip;
  what remains is the live half, the first GitHub run
  (shared with OP-07a) proving it on the runner. A
  hypervisor form can leave the list only as N/A by
  maintainer decision with the compatibility doc's
  appliance claim narrowed to the forms that exist.
  Shipping the ISO alone, or one appliance form, narrows
  OP-07; it does not close it.
- Confidence: high.

### OP-08 — Baremetal path provided, validation pending (narrowed by patch 78)
- Missing: The desk half is done: `edge_target: baremetal` opt-in in the Edge Ansible with management-interface protection checks (`ansible/edge/tasks/target-checks.yml`: management interface designated, addressed, and absent from every WAN/LAN/AF_XDP/DPDK list, PCI addresses resolved through /sys; noiommu refused without explicit override; CPU/memory floor asserted, sizing/hugepage/IOMMU warnings), teardown unbinds DPDK NICs back to kernel drivers, and a baremetal install guide (user guide section 2.3, EN+JA). What remains is the live run: the same stack on baremetal (real NICs and DPDK PMDs, IOMMU grouping, hugepage allocation, installer flow, serial console) has never been done.
- Evidence: patch 78 fixtures (VM mode passes; management == WAN, missing PCI device, and default noiommu on baremetal all refused; assertion logic for PCI-address seizure exercised); no baremetal host run recorded.
- Why deferred: Phase 6 uses the user's VirtualBox VM by design; the first baremetal host is a validation exercise.
- Unblocks: One baremetal host run with console access (shares most of ED-02's validation).
- Sub-entries (patch 83): **OP-08a** baremetal installer flow
  + serial console + management-interface protection live on a
  real host; **OP-08b** DPDK PMD binding / IOMMU grouping /
  hugepage allocation on physical NICs (mirrors ED-02c.2);
  **OP-08c** baremetal run on a non-DPDK plane (kernel or
  VPP+AF-XDP — management protection and convergence without
  the DPDK legs). The VM shape passing, or a DPDK baremetal
  run alone, does not close OP-08.
- Confidence: high.

### OP-09 — Host-OS upgrade absent; agent self-upgrade implemented, first live run pending (narrowed by patch 79)
- Missing: The agent half is done: an `upgdSched` schedule carrying `version` + `sha256` queues the original's `upgrade-device-sw` job with the checksum pinned over the authenticated device channel (the trust anchor; a reflexion protocol extension — the fork's params carry only `version`), the agent downloads the edge tarball at the scheduled time with jitter, refuses checksum mismatches and unforced downgrades, swaps the versioned install layout, and the launcher systemd starts it through health-gates the new binary on its backend reconnect, rolling back to `previous` on crash-on-start or reconnect timeout. Attempts/outcomes are audited (`upgrade.json`, local UI, stats reply, device document). The agent/backend compatibility window is documented (compatibility doc: same `0.MINOR` freely, one minor apart during migration, never more; MAJOR terms after 1.0.0). What remains: (1) host-OS upgrade (`upgrade-linux-sw` is a named refusal on the agent; the original documents scheduled/host-OS upgrades), and (2) the first live device upgrade and a forced-rollback drill — verification so far is a local fake release server plus launcher fixtures, no real device has upgraded.
- Evidence: patch 79 tests (happy-path swap, checksum-mismatch and downgrade refusals, crash-on-start and reconnect-timeout rollbacks, scheduled-time jitter; backend job-queue contract test); fork `applyUpgrade.js` for the original trigger shape; user guide section 5.4.
- Why deferred: Host-OS upgrade is a separate, heavier mechanism (distro upgrade on a forwarding appliance) and was split off by the maintainer's decision; the live run shares Phase 6.
- Unblocks: Phase 6 for OP-09a.1–a.4 (live upgrade + rollback drill); a host-OS upgrade design (package source, reboot orchestration, dataplane restore) for the rest. Runbook: [phase6-validation-runbook.md](phase6-validation-runbook.md) P6-19.
- Sub-entries (patch 83): **OP-09a.1** first live agent
  upgrade (happy path); **OP-09a.2** checksum-mismatch refusal
  live; **OP-09a.3** forced-rollback drill live; **OP-09a.4**
  unforced-downgrade refusal live; **OP-09b** host-OS upgrade
  (`upgrade-linux-sw`) designed and implemented. P6-19 covers
  a.1–a.4 only; passing it narrows OP-09 to OP-09b, never
  closes the parent.
- Confidence: high.

## Appendix — Resolved / not open (mentioned as pending in older text, later completed)

Do not re-add these. Each was closed by a later PLAN section / verify-full evidence:

| Item (as it appeared when open) | Closed by |
|---|---|
| Login route / JWT mechanics unknown; APIKEY-OR question | PLAN §6 (2026-11-28 measured: `POST /api/users/login`, JWT in `Refresh-JWT` header, APIKEY alone = 401) |
| aikonlee fork as base — undecided | PLAN §5.5 update (2026-11-29 user decision; superset verified 91→96 paths) |
| Registration validation strictness (item 21) + captcha timing (item 20) | PLAN §5.16 (strict validation adopted; captcha brought forward and implemented in frontend+backend — only the *live key test* remains, BE-01) |
| `numSites` vs `numberSites` wire name | PLAN §5.53 (golden master corrected to `numberSites`; backend accepts legacy alias) |
| DB query strategy + SQLite embedding choice (Phase 1c) | PLAN §5.1 items 5/7 decisions (sqlx runtime queries + typed pools, no AnyPool; bundled libsqlite3) — implemented; standalone operation validated by patch 80 — see the BE-05 appendix row |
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
| ML-02: IPv6 multilink is out of scope | Patch 68 (2026-12-10): resolved as a **reflexion extension beyond the original**, on the maintainer's decision — fwabf is IPv4-only (`attach ip4` is its only attach form) and this is not parity; the design is the multilink design doc §10. ML-CORE: `Link.next_hop` is `IpAddr`, a `Family` enum was added, the attach table and statistics are keyed per family, and `decide()` only selects links whose next-hop family matches the packet's; the pre-existing accessors keep their IPv4 meaning, with parallel `*6` and family-explicit forms added (22 tests). PLUGIN: a second feature registration on the `ip6-unicast` arc before `ip6-lookup`; the node dispatches on the version nibble (destination field, an `ip6_fib` lookup shim, the ACL match's `is_ip6` flag — one ACL lookup context serves both families); links are family-polymorphic (the new `fwabf_link6_add_del` carries a 16-byte next hop; a link's DPO is built in its family's unicast chain). The `.api` surface is **purely additive** — no existing message changed, so the v4 binary surface (IDs, layouts, CRCs) is byte-identical for existing consumers; the additions are `fwabf_link6_add_del`, `fwabf_attach6_add_del` and parallel policy/label dump+reset pairs. Policy definitions are shared between families (one ACL may hold both families' prefixes); the attach and the counters are per family, and the agent's stats merge sums the two families because the management stats shape has no family dimension. CLI mirrors the API (`fwabf attach ip6 …`, `show fwabf policy6` / `label6`; ML-06's CLI limits apply identically). AGENT: `AclRule` prefixes are `(IpAddr, len)` with the wire form unchanged (48-byte records, the af flag already encoded the family) — a plan ACL line with an IPv6 prefix previously failed to parse and was silently dropped by the VPP target; it now programs. The multilink target attaches a policy on the arc(s) its rule set's families need (an empty rule set keeps the historical IPv4-only attach), reconciles both arcs independently, and moves the attach when a rule-set edit changes family; the applied state records the v6 attach set beside the v4 one (serde-defaulted). The ML-07 monitor probes IPv6 peers with ICMPv6 echo (types 128/129) over a raw ICMPv6 socket; the translator's tunnel-peer pairing rule is generalised to IPv6 (the low bit of the 128-bit address flips — the peer of a /127 pair), so every tunnel type that renders for IPv4 renders a v6 peer the same way and no tunnel type needed a counted degradation. KERNEL: a rule whose prefix is IPv6 steers in the `ip -6` rule/table space with the same discipline — same band, slots and capacity allocated **per family** (the kernel's two rule spaces are independent), selections naming only same-family links, the override gate reading the rule's family's main-table default route, the fail-safe unchanged; the persisted rule record gains a defaulted `v6` flag so pre-extension state loads as the IPv4 set it was. The standing kernel disclosures apply per family (load-balancing = ECMP flow hash; wan-rx counted, ED-07); cradle steering remains unimplemented for both families (ED-08). NOT extended, named: application-identification rules (ED-11) remain IPv4-only — the translator rejects a non-IPv4 prefix with an explicit conversion error, as before; link monitors (ED-15) keep their IPv4 target lists. Verification: plugin builds + CLI load smokes + a binary-API probe (all six new messages, family-split dumps, v4 regression in the probe5 shape) on BOTH pinned trees (26.06 and the 27.02 daily); agent gate green at 436 lib + 4 bin tests, ml-core at 22. NOT live-verified: no IPv6 traffic was forwarded — live IPv6 forwarding and counter movement remain ML-01 / Phase 6 (ED-02) |
| ML-03: Per-policy quality-requirement overrides are not in the plugin API surface | Patch 69 (2026-12-10): resolved as a **reflexion extension beyond the original**. Ground truth checked first: neither the fork's multilink policy model (backend `mlpolicies`: name/priority/enabled/classification appId/category/serviceClass/importance/action), nor the `add-multilink-policy` job it sends, nor the original agent's translation carries per-policy numeric thresholds — there was nothing to wire up, so the configuration field, plan token, plugin messages and CLI form are reflexion's own surface and the management side stays threshold-free. Design: multilink design doc §11. SEMANTICS: a **partial profile merged field by field** over the policy's class profile (not a replacement profile); each ceiling is tri-state (absent = inherit, number = replace, explicit non-binding = metric removed from that policy's eligibility test), the ranking metric likewise; ceilings finite/non-negative, loss ≤ 100 (larger is an error, not a silent unbind); an empty override normalises to none; set/clear drops the policy's eligibility hysteresis; clearing restores the class profile exactly; no-override behaviour is unchanged; the override belongs to the shared policy definition, so it applies in both families. ML-CORE: `RequirementOverride`, `Engine::effective_requirement`, `set_policy_requirement_override` (27 tests). PLUGIN: purely additive `.api` (`fwabf_policy_quality_requirements_set` with per-ceiling override/has flag pairs, plus a dump/details pair reporting override beside effective profile; no existing message changed); CLI `fwabf quality-requirements policy <id> [...]|clear` beside the `class` form (the forms differ — class edits the stored profile, policy stores the partial override — and the help says so); `show fwabf quality-requirements` lists overrides with effective profiles. AGENT: translator accepts an optional `qualityRequirements` object on a multilink rule (number replaces, JSON null unbinds, absent inherits; unknown keys/wrong types/out-of-range are conversion errors even on note-degraded rules), renders a trailing `requirements <token>` plan pair (pre-extension 20-token lines still parse as none); the multilink target programs the override after creation, records it in applied state (serde-defaulted), and applies override-only changes and clearing in place (same policy ID/ACL/attachments) over both transports. KERNEL: the override rides the rule record (defaulted) into the shared ml-core eligibility, so kernel steering selects under the effective profile; an override change rebuilds the steering engine via the desired-set fingerprint (hysteresis reset, matching the plugin). Cradle steering remains ED-08. INCIDENTAL FIX: the new dump exposed that VPP's binary API does not byte-swap `f64` fields (generated endian conversion is a no-op); the agent encoded them big-endian, so every quality value and class ceiling it fed the plugin arrived byte-swapped — the agent's `f64` writer now emits host (little-endian) order, fixing `fwabf_quality_set` and `fwabf_quality_requirements_set` alongside the new message. Verification: plugin builds + CLI smokes (set / effective profile / non-binding / clear / unknown-policy and out-of-range errors) + binary-API set/dump/clear round-trip with the effective profile asserted at each step, on BOTH pinned trees (26.06 and the 27.02 daily); agent gate green at 440 lib + 4 bin tests, ml-core at 27; the eligibility flip itself is asserted in ml-core (both families, clear restores) and kernelml steering tests. NOT live-verified: no live traffic — quality-driven re-selection under traffic remains ML-01 / Phase 6 (ED-02) |
| FE-02: Rich per-field editors for loosely-typed collections not implemented | Patch 71 (2026-12-11): per-field editors for all ten loosely-typed collections (`frontend/src/editor.rs` + the `DocListScreen` rework). Field specs — names, scalar types, enum values, required markers — are derived from the golden master schemas; nested rule lists (ML/firewall rules and link groups, app-identification rules, VRRP devices, catalog versions) are row editors with add/remove. FORM-OVER-JSON SAFETY: an edit operates on a draft clone of the fetched document and controls mutate only the paths they model, so unmodelled fields (top-level and nested) survive an edit round-trip verbatim — pinned by a per-collection preservation test; writes go through new api-client `create_value`/`update_value` helpers sending the whole draft (the backend merges it over the stored document). Structured subset + fallback where the spec itself is free-form: QoS `outbound`/`inbound`/`rules`, ML and firewall `classification`, a purchased application's `configuration` and job payloads are JSON text inside the form, and the raw-JSON document view remains as an advanced fallback (applying it replaces the draft). Per-collection outcome: peers, ML/firewall/QoS policies, app identifications and VRRP groups get full create/edit/delete editors (imported app identifications edit only the `AppIdentImpCustReq` customization triple and save only that subset to the imported endpoint; custom ones save the whole document); purchased applications edit only `configuration` (saved as the configuration object) with delete; jobs, the app-store catalog and invoices have no write endpoint in the golden master, so they get the same form read-only (jobs keep delete; the catalog gains purchase). Validation is not stricter than the backend's acceptance — required markers are shown, saving is always attempted, backend errors surface as-is; only unparseable control input (non-number, invalid JSON) is a local error and leaves the draft untouched. Incidental fix: job `_id`s are integers in the golden master, so `doc_id` now renders numeric ids too (job deletion from the list works). Verification: frontend gate green (fmt, clippy --all-targets -D warnings on host and wasm32, host tests 7→17 incl. the per-collection preservation round-trips, rustdoc -D warnings, wasm build); api-client gate green (fmt/clippy/test/doc). NOT live-verified: no browser session against a running backend was available in this environment — rendering and save flows are verified by the editor-logic tests and the wasm build, not by clicking through the UI |
| FE-05: Management dashboards parity: only summary counters exist | Patch 72 (2026-12-11): the original's three dashboards as frontend screens over existing reads only (`frontend/src/dashboard.rs` pure logic + screens in `app.rs`, Dashboards nav group). Network connectivity: device documents (approval/connection state, per-interface link-monitor `internetAccess` when reported — unknown is shown as unknown) plus the tunnel list. World map: device `coords` (`[latitude, longitude]`, verified against the fork's registration default) on a self-contained equirectangular coordinate plot with a 30-degree graticule — NO third-party tile service and no bundled coastline dataset (none could be sourced at reasonable size with a clean licence inside this slice), so it is an honest coordinate plot, reported as such in the UI; devices without valid coordinates are listed below the plot, never omitted. Traffic PPS/BPS: per-device stored-statistics series (`GET /api/devices/{id}/statistics`) aggregated client-side (shared timestamps summed, bucket-averaged downsampling to 120 points) into inline-SVG receive/transmit charts with nice-number axis scaling; byte rates are labelled B/s because the backend's `rx_bps`/`tx_bps` are bytes per second (the fork aggregates them as `totalBytesPerSecond`). Healing state is not presented: it rides in the agents' statistics entries, which the backend's stored-statistics conversion does not retain, so no API read carries it — recorded here rather than inventing backend state for the dashboard. api-client gained only the two shapes the dashboards genuinely need: `Device.coords` and the rate fields on `DeviceStatistics` rows (the golden master schema declares only `status`; the served rows carry time/interface/rx_bps/tx_bps/rx_pps/tx_pps, the shape its `TunnelStatistics` example documents). Verification: frontend gate green (fmt, clippy --all-targets -D warnings on host and wasm32, host tests 17→27 incl. projection/coords validation, aggregation, downsampling, axis scaling, polyline geometry, rate/time formatting, internet-access parsing), api-client gate green (fmt/clippy/test/doc). NOT live-verified: no browser session against a running backend was available in this environment — rendering is verified by the pure-logic tests and the wasm build, not by clicking through the UI |
| PP-07: no release-notes / compatibility-matrix publication for reflexion itself | Patch 73 (2026-12-11): `CHANGELOG.md` (+ `.ja.md`) adopts Keep a Changelog with the entry discipline (observable changes get a bullet in the same patch; a release entry states the reflexion version, the 6.5.1 compatibility version, the golden-master revision, pinned component versions, upgrade steps and changed limitations; tag `vX.Y.Z`) and records the pre-release state per component under `[Unreleased]`. `docs/compatibility.md` (+ `.ja.md`) is the matrix: the versioning scheme (one lockstep version for the whole stack, SemVer pre-1.0 reading, current `0.1.0` unreleased, `1.0.0` reserved for Phase 6 closure plus an upgrade path — adopted for maintainer review), the aikonlee v6.5.1 baseline, supported platform (Ubuntu 26.04 edge), pinned versions (VPP daily pin with the OP-05 switch note, FRR 10.5.x, zebra-rs 26.12.1, cradle-rs 1.1.10, PostgreSQL/SQLite forms), the control-plane × data-plane matrix with per-combination verification status, the three-level verification boundary, and the user-facing known-limitations subset pointing back at this register. Claims were kept at their evidenced level (original agent ↔ reflexion backend not run; no PostgreSQL version floor declared; desktop compile-verified only). README (+ `.ja.md`) documentation table links both. No release has been cut — cutting and tagging the first one remains a maintainer act, now with a process to follow |
| PP-09: documentation screenshots not yet produced | Patch 74 (2026-12-11): a deliberate capture set now exists — twelve screens at a consistent 1440×900 viewport in `docs/images/`, referenced with alt text and captions from `docs/user-guide.md` / `.ja.md` (§1.2, §3.1, §4). Management frontend (7): login, organization summary, device list, the three dashboards (network connectivity, world map, traffic PPS/BPS) and a path-selection policy in the per-field editor. Agent local UI (5): login, Home, System Checker, Troubleshoot, Advanced. Captured against a local demo stack (SQLite backend, the frontend wasm build, the agent binary's `ui` mode) seeded with fictional data only — an invented organization with seven branch edges (TEST-NET-3 / RFC1918 addresses, city coordinates, stored-statistics series, hub-and-spoke tunnels, ML/QoS/firewall policies); the guide states the captures are demo data. The osaka-hq agent genuinely registered, connected and applied configuration version 3 against the demo backend before its UI was captured; the other devices were registered through the API and their presentation state (connection, link-monitor internet access, tunnels, statistics) seeded as documents, which is why the summary's tunnel counter still reads 0 (the backend summary hard-codes it — the capture shows the real behaviour, not a seeding gap). Honest limits of the capture environment, visible in the images: the agent UI host is this development VM (Ubuntu 24.04, no systemd units installed, so service pills read "not installed" and the System Checker shows its Failed/Warning lines for disk, hugepages and NIC count; the Troubleshoot journal is empty). Tooling: Chrome for Testing headless shell driven by puppeteer-core; the frontend bundle was produced with cargo + wasm-bindgen directly because `dx build` could not fetch esbuild through this environment's egress proxy. The separate documentation-site repository can reuse the same files; it was not modified by this patch. Keeping the set in step with UI changes is the standing convention from here: re-capture the affected screen in the patch that changes it |
| OP-06: no production secrets story beyond "set real values" | Patch 76 (2026-12-11), on the maintainer's decision for the fail-closed + first-boot generation + rotation shape: `backend/src/secrets.rs` resolves both token secrets at startup, before anything binds. The loader stays a `configs.js` twin (placeholder defaults kept) but now tracks which keys were set explicitly (overlay or environment) and redacts secret values in its `Debug` rendering. An explicitly configured placeholder — current slot or previous slot — refuses startup naming the variable and the remedy, never the value; the only bypass is the dedicated `ALLOW_DEVELOPMENT_SECRETS=true` flag (`NODE_ENV` defaults to `development`, so the profile cannot carry that meaning). An unset (or empty) secret is generated from the OS RNG (32 bytes, hex) on first boot and persisted mode-0600 in `reflexion-secrets.json` next to the SQLite database file (working directory for the PostgreSQL form; `REFLEXION_SECRETS_FILE` / `secretsFile` overrides); later boots load it back. Precedence: environment, JSON overlay, generated file, placeholder (development flag only) — environment always wins over the file, and the file is neither read nor created when both secrets are provided, so the management-Ansible route is unchanged; its placeholder assert stays, because on that route secrets are vault-managed configuration, not daemon-generated state (comments/README updated to say so). A group/other-readable secrets file refuses startup instead of being silently tightened (the secret may already have been exposed; chmod vs rotation is the operator's call), as do a corrupt file and an empty/placeholder/non-string entry — never overwritten. Creation is exclusive (`create_new`, 0600) so racing first boots cannot overwrite each other; adding a missing entry to an existing file rewrites via a same-directory temporary + rename, preserving unknown entries. Rotation: previous-key slots `USER_SECRET_KEY_PREVIOUS` / `DEVICE_SECRET_KEY_PREVIOUS` (config keys `userTokenSecretKeyPrevious` / `deviceTokenSecretKeyPrevious`) — verification accepts current or previous (`auth::verify_token_with_previous`, `auth::verify_device_claims_with_previous`, wired into `authenticate` and the registration-token check), signing always uses current; the management Ansible gains `reflexion_user_secret_key_previous` / `reflexion_device_secret_key_previous` (rendered only when set, placeholder-asserted) and a README rotation section. Procedure documented in the user guide §1.1 EN+JA for both routes, including the token-lifetime facts that bound the window (user refresh tokens 7 days by default; device registration tokens do not expire, so reissue/delete to shorten; registered devices are unaffected because the channel compares the stored device token) and the compromise shortcut (drop the slot, accept re-login/reissue). Secrets are never logged — startup notes name files/variables only. Verification: backend unit tests for both-placeholder refusal (env and overlay), previous-slot placeholder refusal, development-flag bypass, generation + persistence across restarts + 0600 mode, environment-over-file precedence with the both-provided file untouched, loose-permission and corrupt/placeholder-entry refusal without overwrite, default-path derivation, and rotation (old-signed verifies with the slot, fails without; new issuance signs current only, both families); Ansible syntax-check plus template renders with and without the previous slots. NOT live-verified: no production host has booted this yet — the first real restart on the maintainer's VM (where the secrets are environment-provided) should observe the no-file-touched path |
| ED-13: VPP-restart re-application / agent watchdog not present | Patch 44 (2026-12-07): the watchdog is implemented in `edge/agent/src/watchdog.rs`. Detection watches the VPP API socket (a `sw_interface_dump` probe over a dedicated connection every 2 s) with two triggers: the socket stops answering and later answers again, or the applied plan's agent-created interfaces (GRE/VXLAN tunnels, loopbacks beyond `loop0` — objects VPP never creates at startup) are all absent from the dump, which covers a restart too fast for the poll and a VPP that booted empty before the agent started (the device-reboot case). A restore is a full sync of the current saved request set through the shared sync engine (the engine's target mutex serialises it against channel-driven syncs), so it converges to the current plan, never a superseded one. Loop protection: at most 5 attempts per episode with exponential backoff (~6/10/20/40 s), then the watchdog stalls until the next down→up transition re-arms it. Conscious divergence from the original, recorded in phase5-design §2: the original watched the VPP *process* (pidof) and restarted VPP itself after cleaning its derived-state DBs; here process supervision is systemd's (the design's boot order), so the watchdog never starts or stops VPP. The state machine is pure and unit-tested with fake probe/restorer seams (8 tests: steady state, down→up, empty boot, missed restart, backoff schedule and stall/re-arm, marker derivation, driver glue); it spawns only on the `--target real` VPP daemon path, under the quality monitor's gate. The Edge Ansible README's promise ("VPP API socket watchdog") needed no wording change — it is now simply true. NOT live-verified: a restore against a real restarted VPP remains ED-02 / Phase 6 |
| ED-03 (LAN-NAT half): LAN NAT 1:1 has no upstream VPP mapping (fork-only `nat44_1to1_*`) | Patch 45 (2026-12-07): resolved by reflexion's own VPP plugin `edge/vpp-plugin-lannat/` (AGPL-3.0-or-later), per the maintainer's decision to implement it the plugin way (the multilink model) — not an approximation on upstream nat44 and not a VPP patch. The plugin's `reflexion-lannat` node sits on the ip4-unicast arc after `acl-plugin-in-ip4-fa`, before `ip4-lookup` (the original's ordering: after firewall, before route lookup); the shared-loopback de-NAT falls out of the same node seeing the return matches as output matches on the loopback. The fork's encoding is NOT reproduced: upstream's `acl_rule` has no `user_value` field, so the plugin keeps the (src, dst) prefix-pair -> action table internally and matches in-plugin; the fork's semantics are reproduced exactly (actions array replaced as a whole, clear-all delete; two actions per rule — forward (source.action, destination.action), return (destination.match, source.match) with the return lengths taken from the ACTION prefixes, the fork's quirk; forward matches are input matches on the LAN interface, return matches output matches on the loopback). API: `reflexion_lannat_action_add_del` / `reflexion_lannat_attach_detach_match_acls` + `reflexion_lannat_action_dump` / `reflexion_lannat_attach_dump` (CRCs in the plugin's `.api.json`, mirrored in the `vppgen` module doc). Agent side: `vppgen` typed encoders (byte fixtures) and `realtarget`'s `lan_nat_converge` seam (plan src/dst lines paired into rules, loopback name resolved from the plan's `169.254.0.1/32` vpp_cli line, convergence planned as a pure function from the plugin's dumps; a plan with no lan-nat lines converges the plugin to empty, which is the delete path). Evidence: warning-free plugin builds against BOTH pinned trees (26.06 and 27.02) and a live smoke against the extracted VPP of each tree (13 checks: load, API registration, configure the translator's example policy, dump readback byte-equal, show CLI, detach + clear-all converging to empty; on 27.02 the arc order acl-plugin-in-ip4-fa -> reflexion-lannat -> ip4-lookup was measured via `show features`). Agent gate: fmt / clippy -D warnings / 216 lib + 4 bin tests / cargo doc gate all green. NOT traffic-verified: packet translation under real traffic remains ED-02 / Phase 6. (ED-03's remainder was closed by patches 46–48 — see the next row.) |
| ED-03 (remainder): IKEv2 fork-only settings (replay-check window, IKE lifetime, PFS) and the QoS upstream mapping | Patches 46–48 (2026-12-08). Patch 46 investigated the gaps against the pinned upstream source (FDio/vpp `84d995637`) and recorded the coping strategies in phase5-design §11.8; the maintainer confirmed both recommendations on 2026-12-08. Patch 47: QoS plans degrade gracefully instead of failing — the converter derives the inbound bandwidth (`rx-kbps`) from the add-interface `bandwidthMbps` params (fork default 100 Mbps, disclosed when used), and the real target converges classification (egress map), DSCP marking and inbound policing for real at the `VppApiOps::qos_converge` seam (typed `vppgen` encoders, byte fixtures; record-based convergence, delete = converge to empty). The unapplied lines — outbound scheduling parameters and the classification-policer attaches (the fork's `classifier_acls_set_interface_policer` has no upstream counterpart; `policer_classify_set_interface` sets a table index instead) — are counted in a conversion note naming why. Patch 48: the converter emits `set ikev2 profile <name> anti-replay-window 512` as a `vpp_cli` line (512 = the power of two nearest the original's 448; disclosed in the plan notes), and the real target defers that line family until after the profile's binary-API creation, suppressing it for a profile the same plan deletes — so the delete path never runs it against a gone profile. RESIDUAL LIMITATIONS (accepted, recorded here so they are not rediscovered): (1) no outbound hierarchical scheduling on the VPP planes — upstream VPP has no egress scheduler (the HQoS code was removed upstream after 20.01); policers cap, they do not schedule. The designated equivalent for the non-VPP+DPDK planes is tc HTB under ED-07 (maintainer decision 2026-12-08). (2) No IKE SA lifetime concept upstream — IKE rekey timing is the peer's; warn-and-accept kept. (3) PFS cannot be initiator-enforced from the profile's ESP transforms (no DH field); peer-initiated PFS is honoured; warn-and-accept kept. Live execution on a real VPP remains ED-02, as for the rest of ED-03's surface |
| BE-03: no generated-OpenAPI / CI diff of the Rust backend against the golden master | Patch 49 (2026-12-08): implemented. The backend generates its own OpenAPI with utoipa (`backend/src/openapi.rs`; committed artifact `backend/openapi.json`, regenerated by `cargo run --bin gen-openapi -- openapi.json`) and `backend/tests/openapi_diff.rs` diffs it in CI (`.github/workflows/backend.yml`): operation sets must equal the golden master's (155 ops; the two deliberate device extras allowlisted) and the literal `app.rs` router (157 ops / 102 paths), and the annotated surface's schema shapes and success statuses must match. Annotation is precise where Rust types exist — the auth handlers (register/verify/login request bodies, the fixed response shapes as DTOs), the typed create/select bodies in `resources.rs`, device registration — and honestly free-form everywhere else: the document collections exchange schemaless JSON, so their generated schemas are empty and only paths/methods are compared (no precision is faked for the generic CRUD machinery). The initial diff's triage: no clear backend bug surfaced (nothing was bent to match the spec); ten divergences are recorded as deliberate in `backend/openapi-deviations.yaml` (required-ness enforced in validation code rather than types — register, the two select bodies, login and public-config responses; the response bodies the golden master leaves undeclared — register, verify-account; and the previously recorded api-client-coverage disagreements — organizations create, tokens create, organizations summary), and one is recorded as UNDECIDED for a maintainer decision: POST /api/members' request shape (the fork's invite fields `userRole`/`userPermissionTo` are silently dropped by the backend's reduced `CreateMemberBody`; also listed in `docs/golden-master-decisions.md`). Unrecorded divergences and stale deviation records both fail the diff. Patch 50 (2026-12-08) then resolved that UNDECIDED item by implementation, on the maintainer's decision: `POST /api/members` adopts the fork's invitation payload, with the userRole mapping and per-field handling recorded in `docs/golden-master-decisions.md`; the only members divergence left is the deliberate record for the legacy free-form `role`/`group` fields the generated schema additionally declares |
| ED-07: Kernel/cradle dataplane QoS and multilink are notes-only | QoS half: patch 60 (2026-12-09) — the tc HTB mapping recorded in phase5-design §12.3 (egress HTB tree per WAN interface, DSCP classification with pedit marking, ingress policer at the RX rate; the traffic map and the classification policer's per-importance thresholds counted as notes — traffic-identification metadata, ED-11; tc lines converge by teardown-and-rebuild in the real target). Multilink half: patch 61 (2026-12-09), on the maintainer's decision that the kernel plane should have multilink too, resolving the §12.3 proposal's three open points in the proposal's direction. (1) Routing authority: agent-owned `ip rule`s and dedicated tables are accepted, in an allocated band documented in design §12.3 — rule priorities 20000–20052 and tables 200–252 (53 steered rules; the kernel's own rules sit at 0/32766/32767 and tables 253/254/255 are reserved; FRR and zebra-rs install routes into main only and allocate no fib rules in anything this repository generates); a larger rule set is a conversion error, never a silent drop. (2) Load balancing: ECMP (kernel flow-hash multipath) is the route-level equivalent of the VPP form's per-packet selection; the semantic difference is disclosed wherever the policy is described — design §12.3 and a conversion note on every load-balancing policy — not hidden. (3) wan-rx attach: not expressible at route level; such rules degrade with a counted note, as with other unmappable elements. Implementation (`edge/agent/src/kernelml.rs`): the translator keeps the policy and tunnel-link lines on kernel plans as the steering input; per prefix rule, one agent-owned rule + table whose route is the selected link (tunnel peer or WAN gateway as `via`), ECMP nexthop lists for load-balancing, a blackhole route for the drop fallback, and rule removal for by-destination. Selection reuses ml-core (the agent now depends on it): priority = first usable label, link-quality = the shared Engine (same SLA eligibility, hysteresis and best-effort fallback as the VPP form), load-balancing = the usable set; usability is the device operstate, quality feeds link-quality only. The override-default-route gate is ml-core's. Two application paths: at sync time through the real target (quality from persisted samples no older than 10 s), and a resident steering loop re-reading the applied state each ML-07 monitor tick and reconciling idempotently — the loop only ever touches its own band. Steering state persists in `kernel-multilink.json`. Fail-safe: quality older than 10 s is never used; an unreadable applied state or three consecutive failed reconciles retract the whole band back to plain routing rather than leaving stale steering. Policy-level load-balancing group rotation is not reproduced (a packet-level mechanism; groups are tried in declaration order) — recorded in design §12.3. CRADLE: the steering is NOT applied — cradle's forwarding is its own eBPF pipeline (XDP→TC→egress) fed routes by zebra-rs over the gRPC tee and never consults kernel policy rules (`phase5-dataplane-comparison.md`), so cradle keeps a precise note and its multilink remainder is folded into ED-08. Verification: steering decisions and reconcile are tested against a stateful fake kernel and fake quality feeds (priority install + idempotent reconcile, link-quality hysteresis switch and best-effort fallback, by-destination/drop, ECMP set tracking, band-external rules never touched, fresh-vs-stale quality at the target, steering-cycle install/retract) plus a sync-engine integration test; agent gate green at 348 lib + 4 bin tests. NOT live-verified: real route manipulation is impossible in this environment (no cap_net_admin); live behaviour joins ED-02 / Phase 6 |
| ED-10: IKEv2 on the kernel dataplane is notes-only (no IKE daemon integration); VPP-plane IKEv2 certificate files are not provisioned by the applier | Patch 63 (2026-12-09): resolved, both parts; the design is phase5-design §12.5. PART 1 (kernel/cradle): strongSwan is the selected daemon (the §11.8-recorded candidate). The translator renders the existing ikev2 model into swanctl configuration carried as a plan host file (`/etc/swanctl/conf.d/reflexion.conf`, 0600 — it carries the PSKs): connections `tunnel-<id>` with `local_addrs`/`remote_addrs`/`version = 2`; IKE proposal `<enc>[-<integ>]-<dh>`, ESP proposal `<enc>[-<integ>]` with the DH group attached only when the model's separate `pfs` flag is true (esp dh-group, else the ike one); `ike_lifetime` → connection `rekey_time`, `lifetime` → child `rekey_time` (the backend's 0 is its unset sentinel and renders as absent — strongSwan's 0s would be pathological); `replay_window = 512` per child (the original's always-on replay check, the §11.8 power-of-two choice); initiator → child `start_action = start`; traffic selectors from the model, defaulting to the GRE endpoints (`{src}/32[gre]` / `{dst}/32[gre]`, what the static form's xfrm policies select); PSK auth via a `secrets.ike-tunnel-<id>` entry, certificate auth via `pubkey` with the remote id qualified `<remote-id>-<tunnel-id>` as the original does and the remote certificate provisioned under `/etc/swanctl/x509/` (0644, the original's file-name rule). Algorithm spellings map from the VPP table's vocabulary (aes-cbc→`aes<bits>`, aes-ctr→`aes<bits>ctr`, aes-gcm-16→`aes<bits>gcm16` with no integrity component, sha1-96→sha1, hmac-sha2-*→sha256/384/512, modp/ecp groups incl. `modp1024s160` forms); unnameable algorithms (rc5/idea/cast/blowfish, sha1-160/md5-128/des-mac, the GMAC family) are conversion errors, never guesses. Counted degradations: TS port ranges (the kernel backend accepts single ports only; a port without a protocol likewise), PFS requested with no DH group (or no esp proposal) in the model, and the responder shape's reliance on strongSwan default proposals (stated in a note). DPD has no model parameter at all (neither the original translator nor the backend config carries one), so there is nothing to map — strongSwan's default (disabled) governs; recorded in §12.5 rather than invented. The local certificate is not carried by the tunnel config (the original generates it on-device), so `local` names no certificate and charon selects from its credential store; the device-certificate generation verb stays unimplemented, outside this item's scope. The GRE device is the psk form's, minus the static xfrm state; the static xfrm rendering for psk/none is unchanged. PART 2 (VPP plane): the plan gains a `host_files` section (`{path, mode, content}`, serde-defaulted for old applied states; the sync diff/render include it) and the generic real target gains the host-file executor both parts share: convergence to the resulting plan (changed files staged-written with their permission bits, dropped files removed, record in `host-files.json`), ordered after `host_commands` and before the vpp_cli/vpp_api sections — so the certificate is on disk before the IKEv2 profile's auth call names its path. The translator carries the remote certificate as a host file at `/var/lib/reflexion-agent/ikev2/remote_certificate_<remote-id>.pem` (0644) and `ProdVppApiOps`' default cert dir now uses the translator's `IKEV2_CERT_DIR` constant; certificate mode without a remote-device-id is a conversion error (the file cannot be named). swanctl discipline: only a changed configuration fires — removed connections are terminated (`swanctl --terminate --ike`, best-effort with loud journal notes), the new set is loaded with `swanctl --load-all` (failure is fatal). swanctl has no unload command, so a removed connection's *definition* stays in charon until it restarts; its file and SAs do not — recorded in §12.5, not hidden. Snapshots cover the host files' previous bytes+modes and the record; charon's loaded state re-converges through the engine's previous-plan re-apply (the host_config discipline). Edge Ansible gains `edge_strongswan` (default false, the docker/ntop opt-in pattern): installs `strongswan-swanctl`/`strongswan-charon`/`charon-systemd`, prepares `/etc/swanctl/conf.d` and `/etc/swanctl/x509`, starts the `strongswan` unit; teardown mirrors it. The package set and unit name follow Ubuntu's charon-systemd packaging and have no live 26.04 run yet. Verification: translator fixtures (full PSK parameter set with the exact swanctl text, certificate/responder shape on cradle, counted degradations, unmappable-parameter errors, the VPP host-file shape) and executor tests (write/rotate/remove with permission bits, load-all/terminate discipline incl. no-op re-apply, the certificate present at the moment the profile's auth call runs, connection-name parsing) plus a sync diff/render test; agent gate green at 365 lib + 4 bin tests. NOT live-verified: no strongSwan negotiation or live charon load is possible in this environment (rendering + executor tests are the boundary); live IKE behaviour joins ED-02 / Phase 6 |
| ED-11: Application identification / classification is not designed into any plane | Patch 64 (2026-12-10): resolved; the design is phase5-design §12.6. The loop is closed inside reflexion's own machinery rather than replicating the fork VPP's attribute plumbing (ACL user attributes → classifier → QoS buffer metadata, set through the fork-only `classifier_acls_set_acls` / `classifier_acls_set_interface_policer` APIs): classify traffic by the application's IP rules (destination and source forms, the original's two ACLs), derive the mark from serviceClass/importance through the existing QoS tables (traffic map → queue → its DSCP rewrite, the egress-map derivation; unmapped pairs fall back to the best-effort queue, a queue without a rewrite to CS0), mark the DSCP, and let the existing QoS consume the mark (VPP egress map / qos_mark; the kernel HTB's DSCP-keyed classification). The update path is the wire's own: the backend sends the organisation's full list, `add-application` replaces the registry wholesale (the original router API's simulated remove-then-add; the sync engine's incremental path upserts the singleton the same way), `remove-application` clears it, and rendering is deferred to `finish()` so the derivation sees the whole set regardless of verb order. VPP planes (upstream classify plugin only; the three classify messages and `policer_add_del` are CRC-identical across the pinned 26.06/27.02 trees — classify_add_del_table 0x6849e39e, classify_add_del_session 0xf20879f0, policer_classify_set_interface 0xde7ad708, policer_add_del 0x2b31dd38; a session's hit-next index carries the policer index, traced to `vnet_classify.h`'s `unformat_policer_next_index` registration): classify tables are built per mask shape (a table carries one mask) and chained destination-form → source-form; port ranges are decomposed exactly into dyadic (value, mask) blocks on the 16-bit port field — classify has no range encoding, and no approximation is made. Two policer families: marker policers, one per (service class, importance) pair, every action mark-and-transmit at the derived DSCP (rate-independent, fixed at 10 Gbps); threshold policers, one per QoS-policy interface × pair, 1R2C at RX × that importance's threshold percent, conform marking, low/medium dropping on exceed/violate and high never dropping (the original's rule). CONSUMER WIRING: on a policy interface the classification is attached (`classification_attached`), the threshold policers supersede the shared classification policer patch 47 created attach-less, and patch 47's counted attach now closes in per-(class, importance) form for sets that render classification — with the accounting difference disclosed in the plan note and here: the original colour-meters classified traffic through one shared 2R3C policer, reflexion meters per pair with 1R2C, so aggregate colouring is not reproduced. Where a set renders no classification (no applications, or all rules counted out), the attach stays counted with its reason updated to say so. The applier converges the classification as a section (`VppApiOps::appid_converge`): the desired state is computed purely (`appid_desired`), any difference rebuilds the whole section (table chains are wired at creation and cannot be incrementally re-chained; identification changes are configuration events and the state is small), and after an agent restart same-name policers are re-created so their indices are learned (there is no name lookup in the client subset); tables orphaned by a failed rebuild are unattached and session-less. Kernel/cradle planes: a dedicated `classify` chain in the managed `ip reflexion` table (forward hook, priority -10, ahead of the filter chain) marks each rule's derived DSCP and a traversal-local meta mark (classified bit | importance id); the classification policer becomes a colour ladder — two shared `limit rate over` counters per policy interface (low/medium rates at RX × threshold percent, bursts by the original's policer rule) set colour bits on the mark and importance-keyed drop rules apply them (low drops past its colour, medium past its, high never) — the shared counters reproduce the original's aggregate colouring, unlike the VPP form. Patch 60's two counted pieces close when the set carries identification (the traffic map is consumed by the derivation; the thresholds act through the ladder) and stay counted with updated reasons when it does not. REMAINING COUNTED, with reasons updated to the new facts: firewall/multilink `trafficId`/`trafficTags` rule references are NOT expanded into ACL/ABF rules — the machinery classifies and marks for QoS; expansion is a separate, unimplemented feature and the four conversion notes now say exactly that; FQDN rules are counted (reflexion has no resolver subsystem; `fqdn_resolver.*` stays a daemonconf start-failure); applications whose serviceClass/importance is outside the known vocabulary are counted per application (the backend schema leaves serviceClass a free string, so this is not an error); VPP classification is not attached on tunnel interfaces (counted with the tunnel count — outbound inner traffic is classified on the LAN/WAN interfaces before encapsulation); kernel port-bearing rules on non-TCP/UDP protocols are counted (nftables cannot port-match them; they are not widened to port-less). Malformed ip/ports/protocol values are conversion errors (the backend validates the same fields). Verification: translator fixtures per plane (classification rules and derived marking — DSCP 34 for a signalling/high DNS application — replace/remove update semantics, FQDN and unknown-vocabulary counting, the kernel ladder rates, the cradle nftables form, malformed-shape errors), vppgen byte fixtures (the three classify messages, marker/threshold policer configs, the port-range decomposition, session match construction), applier planner/parse/dispatch tests, and a sync-engine merge test for the singleton replacement; agent gate green at 382 lib + 4 bin tests. NOT live-verified: live traffic classification is impossible in this environment (even an `nft -c` syntax check is blocked — netlink is denied by the sandbox), so rendering + fixtures are the boundary; live behaviour joins ED-02 / Phase 6 |
| ED-15: Link monitors: backend records exist, no edge monitor implementation | Patch 65 (2026-12-10): resolved as a reflexion-side completion of a half-built fork feature; the design is phase5-design §12.7. GROUND TRUTH (fork sources, read for this patch): the management side is complete — an org-level reusable `linkMonitors` collection (`{name, type: icmp\|http, servers[]/urls[], timeout ms (default 2000), threshold as a success-rate percent (default 60), attempts (default 3)}`, CRUD at `/api/linkmonitors`, carried by the golden master and already served by reflexion's backend generic CRUD and api-client), attached per WAN interface through the interface's `monitorInternet` setting. The device side is half-built: the original agent's wire exists (`add-link-monitor` jobs `{id, icmp\|http: {servers/urls, timeout, attempts, threshold}}` stored in the agent's system config — its translator is a deliberate no-op, the definitions being inputs to the WAN monitor thread), and the original's `FwWanMonitor` consumes them (per default route: resolve monitorInternet → definition, else built-in defaults — servers 1.1.1.1/8.8.8.8, timeout 1000 ms, window 20, threshold 12 of 20; one target probed per 1 s tick round-robin, per-target sliding windows pre-filled with successes, down/up hysteresis at the threshold count, a route is connected while any target is up; effects: default-route metric watermarking for failover, the QBR quality feed, and reporting). THE GAPS, named: the aikonlee backend contains NO code that turns a LinkMonitor document + interface reference into the device job (the deviceLogic bridge was never built — management CRUD is where the fork stops, as its own frontend source admits: "management-side complete but has no effect on a real device"), and the management percent threshold is never converted to the agent-side count (12 of 20 = 60%) — the conversion belongs to the missing bridge. REPORTING in the fork: `wan_monitoring` (`{<dev_id>: {ifname, rtt, drop_rate, connected}}`) inside the `get-device-stats` reply — the fork backend's Joi validator defines the shape; nothing else there consumes it — and the per-interface boolean `internetAccess` in the agent's interface report, which the backend normalises to yes/no on the device record and feeds to connectivity-change events and org health. REFLEXION'S COMPLETION (no backend change — the stats transform ignores unknown fields and the CRUD already exists): the translator accepts `add-link-monitor` / `modify-link-monitor` (upsert) / `remove-link-monitor` into two new plan sections (`link_monitors`, `monitored_links` — definitions render no dataplane rows, exactly as the original's no-op translator); attachments are captured from WAN `add-interface` (both forms) and from device-keyed static default routes, with the original's resolution semantics (absent/null disables; a string names a definition; any other value — the management boolean included — enables the built-in defaults; an unresolved id falls back to the defaults, disclosed in the plan notes). The sync engine keys the verbs by id (`link-monitor:<id>`, the original's store key), diffs both sections record-wise and renders them in the plan text; monitors are configuration, converged like everything else — never a second writer. The runtime (`edge/agent/src/linkmonitor.rs`) is a 1 s-tick thread in the ML-07 monitor's pattern reusing its ICMP transport: per link, targets probed round-robin with pre-filled sliding windows and threshold-count hysteresis, RTT as the divisor-16 EWMA (seeded, failures never folded in), state published to `link-monitor-state.json` and reported through the fork's own two channels — `wan_monitoring` in the stats entry (present only while state exists; the field is optional in the fork schema) and `internetAccess` merged into the device-info interfaces. CONSCIOUS DEVIATIONS, recorded in §12.7: (1) the runtime observes and reports only — it never rewrites route metrics (the original's failover actuation would make it a second routing writer; reflexion's failover is multilink's / the routing protocols'); (2) HTTP definitions are carried but not probed (the original's WAN monitor reads only the icmp branch); (3) probes bind no source device (the ML-07 limitation); (4) drop_rate is the last-probed target's window failure rate directly (the original's halving average is display smoothing); (5) the missing bridge's percent→count conversion is defined here: definitions arriving in the agent-side count form are used verbatim, and the management percent form is the backend CRUD's storage shape, converted by whoever emits the job — reflexion's translator accepts the agent-side form the original defined. Verification: translator fixtures (definition parsing/defaults/shape errors, replace/remove, attachment by string/boolean/absent/LAN exclusion, route attachment and the device-less note, unresolved-id disclosure), sync tests (entity keys, incremental remove, record-wise plan diff and rendering), runtime state-machine tests over a scripted fake prober (optimistic start, threshold down/recovery, any-target-up, defaults and unknown-id fallback, http non-probing, retraction, config-change reset, state-file round-trip) and client tests for both reporting channels; agent gate green at 400 lib + 4 bin tests. NOT live-verified: probing a real WAN from a device is Phase 6 territory (ED-02); the fork backend's stats validation of a live `wan_monitoring` entry was verified against its Joi schema in source, not against a running Node backend |
| ED-16: "Edge Loopback" as a management feature is not separately implemented | Patch 66 (2026-12-10): resolved; the design is phase5-design §12.8. GROUND TRUTH (official docs, original agent sources, fork backend): the feature is a per-device stable local address — independent of the LAN subnets, always up, reachable from the other edges; the use case is reaching the device itself when its LAN interface is down (docs, Management > Edge Loopback). The original agent's wire is an ordinary `add-interface` whose dev_id is `loopback:<n>` (`fwutils.is_loopback_interface` classifies by the prefix); `get_loopback_interface_id` maps the index to VPP loopback instance 16290+n (the reserved range `LOOPBACK_ID_LOGICAL_INTERFACE` = 16290..=16299, name `loop<instance>`; out of range returns None and the translation fails), created with `create_loopback_instance`, addressed from `params['addr']`, reflected into netplan, and reverted by `delete_loopback`. OSPF advertisement is the generic add-interface rule: a `routing` naming OSPF calls `ospf_network_add`, adding `network <interface address> area <ospf.area, default 0.0.0.0>` to the `router ospf` block. The fork backend carries the management shape — the device document's `edgeLoopbacks[]` (`{name: required, at most 50 characters; ip: required, valid IPv4}`) — but the referenced `deviceLogic/edgeLoopback.js` bridge does not exist in its tree (the ED-15 half-built pattern again), and the golden master declares no loopback field at all (a fork extension outside its OpenAPI); the fork's React DeviceInfo page lists/adds/removes entries and PUTs `{edgeLoopbacks: next}` to the device update. REFLEXION'S IMPLEMENTATION: backend unchanged — verified that `update_device` merges arbitrary body keys into the device document, so the generic CRUD carries the field verbatim. The one genuine wire gap was typed: api-client gained `EdgeLoopback` (name/ip) and `DeviceRequest.edge_loopbacks` (wire name `edgeLoopbacks`). Translator (`add_edge_loopback`, dispatched on the dev_id prefix ahead of the deviceType handling, as the original classifies): the index must be 0..=9 or the conversion fails naming the reserved range; on the VPP planes it renders `create loopback interface instance <16290+n>`, the address, state up, and an `lcp create` host pair (no MAC — the original sets none; the tunnel machinery's MAC/MTU/learn lines are internal-machinery dressing, not this feature's shape); on the kernel-family planes a dummy device of the same name created and addressed with host `ip` commands, registered `addr_programmed = false` (the kernel-owned discipline — the add side emits, `finish` must not re-emit). A bare IP (the docs' and the fork field's form) becomes a host prefix (/32, /128 for IPv6); malformed addresses and prefix lengths are conversion errors. OSPF advertisement follows the original's rule, accepting both `routing` forms (the document's string \"OSPF\" and the agent job's list form): FRR gains `network <addr> area <area>` in the `router ospf` block; zebra-rs gains the per-interface area entry for the loopback's host name (that model's equivalent — the form the AG-05 local announcements take). The loopback registers in the interface table, so routes and `add-ospf-interface` resolve it like any other interface, and the sync engine's `interface:<dev_id>` keying converges it independently. Removal is symmetric through the new `Iface.edge_loopback` branch: VPP `lcp delete` + `delete loopback interface`, kernel-family `ip link set down` + `ip link del` (deleting the dummy takes its addresses with it). Frontend: the Dioxus device detail had no Interfaces tab/actions at all, so parity is a new \"Edge loopbacks\" section in DeviceSections — the list is read from the full device document (`GET /api/devices/{id}`, parsed into the typed model), with an add form (name, IP) and per-row delete, writing `{edgeLoopbacks: next}` through `update_device` exactly as the fork's page does. Verification: translator fixtures per plane (VPP instance rendering, index/CIDR/IPv6 forms, out-of-range and malformed rejection, kernel/cradle dummy rendering, FRR network statement in both routing forms and its absence without `routing`, zebra area entry, in-set remove symmetry on both plane families), the api-client round-trip test extended to the new field, and the frontend wasm check; agent gate green (see the patch record for counts). NOT live-verified: a live OSPF advertisement and inter-edge reachability are Phase 6 territory (ED-02), as with the rest of the routing surface |
| ED-17: AI-based network healing is absent | Patch 67 (2026-12-10): resolved as a scoped reflexion-side counterpart; the design is phase5-design §12.9. GROUND TRUTH (official docs, fork backend, original agent sources): the original's "AI Based Network Healing" is management-backend automation with no learning or baselining anywhere in the shipped code — the "AI" is a marketing name over event detection, rate limiters and notifications. Its concrete mechanisms: STUN-reported public IP/port churn feeds `publicAddressLimiter` (5 changes in an hour blocks the interface for an hour, `publicAddrBlockTime`); a blocked interface's tunnels are set *pending* (removed from the device configuration, reconstruction stops) with a notification carrying a human recommendation, and a 2-minute periodic task (`releasePendingTunnels`) releases the pending state once the block lapses (3 minutes for waitForStun); and the "self-healing" reconfig loop reconciles device-reported drift from the get-device-info poll under `reconfigErrorsLimiter` (5 errors in a minute blocks for an hour and raises the `Failed self-healing` notification). It is always-on (no healing policy resource exists; only the notifications configuration is per-org), scoped per interface (limiter), per tunnel (pending) and per device (reconfig). THE DELTA, named: that mechanism cannot be replicated as-is — it lives in the management backend, its primary signal (STUN-observed public-address churn) has no agent counterpart (reflexion has no STUN subsystem; daemonconf refuses `stun` at startup), and reflexion's backend has no pending-tunnel state machine; the drift-reconciliation half is inherent in the sync engine's continuous convergence. REFLEXION'S COUNTERPART (agent-side, opt-in): policies carried by a reflexion-designed verb family (`add-healing-policy` / `modify-healing-policy` / `remove-healing-policy`) into a new plan section `healing_policies`, keyed `healing-policy:<id>` by the sync engine and rendered in the plan text — configuration, converged like everything else; the healing engine (`edge/agent/src/healing.rs`) is a consumer/trigger, never a second writer. SIGNALS: the ML-07 monitor's newly published quality snapshot (`quality-state.json`, written by both production loops — the VPP feeder and the kernel steering loop) and the link monitor's published state (ED-15); quality older than 30 s is refused, and a tunnel whose quality is not being measured (today: while no `link-quality` multilink policy keeps the ML-07 gate open) reports `no-signal`, never healthy. ACTIONS: `restart-tunnel` re-establishes the tunnel by re-converging the applied set without and then with the tunnel's requests through `SyncEngine::resync` — the history-free entry the healing path adds, so the AG-10 rollback snapshot is never the tunnel-less intermediate set and no configuration-applied hook fires; a failed teardown restores the full set before returning the error. `report` records only, and is the only action a link policy may take (a monitored link has no safe executor; the translator refuses `restart-tunnel` for link targets). GUARDRAILS: a trigger must hold for `sustain-cycles` consecutive evaluations (default 3), actions cool down for `cooldown-secs` (default 900), and after `max-attempts` (default 3) the policy is exhausted until the target is seen healthy again (the recovery stand-down also refills the budget); a policy leaving the set is forgotten. Every trigger, action and outcome is recorded in `healing-state.json` (audit log bounded at 100 events) and surfaced as the `healing` field of the stats entry (a reflexion-side field, riding only once state exists, like `wan_monitoring`) and via `show --healing status`. DESIGNED OUT, with reasons: the STUN-churn suppression and pending-tunnel state (no STUN subsystem, no backend pending state to set); recommendation text generation (the fork's recommendations are human-facing notification text — the audit record carries the trigger facts instead); route-metric / steering actuation from healing (multilink's own machinery owns steering; a second writer is forbidden). Verification: translator fixtures (policy parsing/defaults/shape errors incl. the link-restart refusal, replace/remove), sync tests (entity keys, incremental remove, record-wise plan diff and rendering), the monitor's snapshot publication test, the decision-loop tests over scripted signal feeds (sustain-gated trigger, RTT-only breach, cooldown suppression, attempt-cap exhaustion and recovery stand-down, breach-count reset, stale/absent quality as no-signal, link-down trigger, policy removal), the executor test over the file target (tunnel re-convergence with the AG-10 snapshot provably untouched, unknown-tunnel error), and the stats/CLI reporting tests; agent gate green at 427 lib + 4 bin tests. NOT live-verified: remediation on real tunnels is Phase 6 territory (ED-02) — the decision loop and the re-convergence mechanics are verified, no live tunnel was healed |
| Organisation-create 500 (`reading 'rules'` / notifications seed) | PLAN §5.13 (root-caused; Rust backend does not reproduce it — golden-master-decisions item 14) |
| defaultOrg-absent 500s as "measured behaviour" | PLAN §5.24 (found to be a wrong contract-test assumption; fixed to fork's real empty/aggregate behaviour) |
| Official-compose Node version question; mongo-init TODO (§5.8) | PLAN §5.10 (Node 16 works) + §5.13 (seed ported into Ansible) |
| Agent local web UI "queued, not started" (2026-12-05 queue note) | PLAN patches 17+18 (implemented: checker/interfaces/settings, then full flexiEdge-style UI with form login, Home/Troubleshoot/Advanced — residuals are AG-03/AG-04/AG-01 only) |
| fwagent CLI parity | PLAN patch 19 (implemented incl. fwkill); the `configure` tree followed in patch 55 (AG-05, see above), the applications subsystem in patch 56 (AG-06, see above), live injection / daemon config files / dump breadth in patch 57 (AG-07, see above) and the connection-recovery watchdog in patch 59 (AG-10, see above) — no documented deviation remains on this surface |
| Edge Ansible playbook bugs found on first VM run | PLAN patches 15 (fdio keyring) + 16 (agent-unit Jinja newline) — fixed and formalised |
| SQLite standalone "option to keep" (§0 item 5) as a *design-only* item | Implemented and operationally validated (patch 80) — see the BE-05 appendix row |

| OP-07 download-distribution half: no download page/checksum distribution | Patch 77 (2026-12-12), on the maintainer's decision to implement the distribution half and leave media/images open: `scripts/package-release.sh` builds the deployables in release mode (`--locked`, `x86_64-unknown-linux-gnu`) and assembles two versioned tarballs grouped by deployment shape — management (`bin/reflexion-backend` + the frontend static bundle, the two pieces the management host runs) and edge (`bin/reflexion-agent`; the rest of the edge stack is Ansible-installed distribution/project packaging) — each with licence files, `LICENSING.md`, `CHANGELOG.md` and a README/install note stating the glibc floor the build produced, plus a `SHA256SUMS`. The frontend bundle is cargo + wasm-bindgen directly (CLI version checked against `frontend/Cargo.lock`), not the Dioxus CLI, whose build-time esbuild download a release pipeline should not depend on. The script refuses a version the lockstep crates do not carry. `.github/workflows/release.yml` runs it on `v*.*.*` tags (runner pinned to ubuntu-24.04, so the glibc floor is 2.39), verifies checksums, attests build provenance (`actions/attest-build-provenance`), and publishes a GitHub Release with notes extracted from the CHANGELOG section for the version (failing the run if that section does not exist); `workflow_dispatch` is a dry run that uploads workflow artifacts and publishes nothing. `reflexion-backend --version`/`--help` were added (the agent already answered `--version`); both report the lockstep crate version. Verified locally end to end: script run, tarball listings, `sha256sum -c` OK, extracted binaries' `--version`, backend starting against a temp SQLite store and answering (401 without auth, as expected), version-mismatch refusal. NOT yet proven: the workflow on GitHub — the first tag or dispatch run is the maintainer's act. OP-07 itself stays open, narrowed to ISO/virtual-appliance images |
| OP-09 agent self-upgrade half: no component downloads, applies, or verifies an agent upgrade, and no version-compatibility policy | Patch 79 (2026-12-12), on the maintainer's decision to design and implement the agent half and split host-OS upgrade off: the trigger is the original's own job verb (`agent/upgrade-device-sw`, `params.version`, as the fork backend queues it), extended with `sha256`/`force`/`scheduleTime`/`releaseBase` as a recorded reflexion protocol extension. The backend queues that job from an `upgdSched` schedule carrying `version` + `sha256` (bare-date schedules keep the stored-document behaviour); the checksum over the authenticated device channel is the trust anchor, never the download source. The agent executes at the scheduled time with per-device jitter (immediate otherwise; offline devices upgrade on reconnect), refuses checksum mismatches and unforced downgrades, sanity-runs the staged binary, and atomically swaps the versioned install layout (`versions/<v>`, `current`/`previous` symlinks, Edge Ansible). The rollback watcher is a launcher copy upgrades never replace: systemd starts the agent through it, it health-gates the swapped-in binary on answering the backend's post-connect poll within the window (default 300s), and crash-on-start or reconnect timeout restores `previous` automatically. Audit: `upgrade.json` history, local-UI Home row, stats-reply `upgrade` field mirrored onto the device document. Compatibility window documented in the compatibility doc (same `0.MINOR` freely, one minor apart during migration, never more). Verified with a local fake release server and launcher fixtures (happy swap, both refusals, both rollbacks, scheduling) plus a backend contract test for the queued job. NOT yet proven: a live device upgrade and a forced-rollback drill (Phase 6). OP-09 itself stays open, narrowed to host-OS upgrade plus that live run |
| BE-05 SQLite standalone form: implemented but no operational/scale validation under the single-writer constraint | Patch 80 (2026-12-12), on the maintainer's decision to run the validation: a rerunnable load harness (`backend/examples/load_harness.rs`, compiled under `--all-targets`, never run by the test gate) seeds each device's statistics document to the 1000-entry retention cap and sweeps synchronized 30 s-cadence poll rounds with stored-entry verification, health/configuration rounds and an operator-reader mixed phase. Measured on the 4-vCPU development VM with the generator co-located (docs/sqlite-standalone.md, EN+JA): 250 devices comfortable (median round 9.7 s, 15.8 s mixed, no errors/lost entries), 500 ingest-only within the period (16.0 s) but 31.1 s mixed — the saturation onset — and beyond 500 unmeasured, with PostgreSQL migration guidance stated at that threshold. The measurement found and the patch bounded three defects: unbounded statistics-document rewrites (lost entries at a synchronized 100-device round and memory exhaustion at 500 before the fix; now four concurrent, 30 s busy timeout, missed poll ticks skipped), a fresh SQLite file not being created on first boot, and the fork's `statsPollPeriod` key not being honoured. The store now creates a missing file and runs WAL; the user guide (section 5.5, EN+JA) documents online backup (`VACUUM INTO`, never a raw copy of the live WAL database), integrity checks, the restore drill and the secrets file as backup scope, and the drill was executed end to end against a seeded store (online backup while running, checksum + integrity check, post-backup mutation, restore, login and organization list verified with the marker absent). The management Ansible installs the `sqlite3` CLI on the SQLite branch and the unit sets `UMask=0077`. NOT claimed: a PostgreSQL comparison (no PostgreSQL server or container runtime in the measuring VM; the harness supports it and the page says so) and the management Ansible's first live run, which remains OP-03's remainder |
*End of inventory.*

