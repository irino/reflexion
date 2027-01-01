<!-- SPDX-License-Identifier: Apache-2.0 -->

# Changelog

All notable changes to reflexion are recorded in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and reflexion versions follow [Semantic Versioning](https://semver.org/)
with the pre-1.0 rules stated in
[docs/compatibility.md](docs/compatibility.md#versioning). In short: the
whole stack (backend, frontend, api-client, agent, VPP plugins) carries
one version and is released together; while the version is `0.x`,
`MINOR` carries features and may carry breaking changes, and `PATCH`
carries fixes only. The flexiWAN compatibility version the stack
presents to its peers (`6.5.1`) and the golden-master revision
(`6.5.1-reflexion.N`) are separate numbers, defined in the same
document; a changelog entry states all three when they change.

## How entries are added

- Every change that a user or operator could observe — a feature, a
  behaviour change, a fixed bug, a removed or deprecated surface, a
  changed component pin, a changed compatibility claim — gets a bullet
  under `## [Unreleased]` in the same patch that makes the change,
  grouped under `Added` / `Changed` / `Deprecated` / `Removed` /
  `Fixed` / `Security`. Internal refactors with no observable effect
  need no entry.
- Entries state facts, not intentions: what changed, for which
  component, and the verification level when it is less than the
  reader would assume (for example "rendering verified; live traffic
  not yet"). The open-items register (`docs/open-items.md`) remains the
  record of what is *not* done; the changelog does not duplicate it,
  but a release entry links the register state it shipped with.
- At release time, `[Unreleased]` becomes
  `## [X.Y.Z] - YYYY-MM-DD`, a fresh empty `[Unreleased]` is opened
  above it, and the release entry additionally states: the flexiWAN
  compatibility version and golden-master revision, the pinned
  component versions (VPP, FRR, zebra-rs, cradle-rs, database forms —
  the table in `docs/compatibility.md` is updated to match), any
  upgrade or migration steps, and any known limitation that changed
  since the previous release. The git tag is `vX.Y.Z`.

## [Unreleased]

No release of reflexion has been cut yet; the tree carries version
`0.1.0` in every crate, and that number becomes the first release
version when it is tagged. What follows is the state of the
implementation as of 2026-12-11, recorded so the first release entry
has a factual base. The verification boundary matters throughout:
the management plane and the agent's control paths are exercised
live, while edge forwarding under real traffic is Phase 6 work that
has not happened yet (open item ED-02). See
[docs/compatibility.md](docs/compatibility.md) for the matrix form of
this state and `docs/open-items.md` for everything still open.

### Added

- **Cradle tcx punt component, unwired** (findings
  F68/F74, open item ED-02): `reflexion_punt`, a
  small SCHED_CLS eBPF program (precompiled object
  committed and embedded, `scripts/build-cradle-punt.sh`
  regenerates/`--check`s it; MIT OR GPL-2.0-or-later)
  plus its aya 0.16 loader/lifecycle module
  (`cradlepunt`: `PuntOps` seam, fd-held links, no
  bpffs pin, kernel >= 6.6 gate, `query_tcx` order
  verification with re-attach repair, foreign-punt
  refusal). The predicate is tranche 30's live-proved
  punt5 (IPv6 multicast/link-local/NS-NA, IPv4
  multicast/limited broadcast) plus L2 broadcast, ARP,
  single/QinQ VLAN parsing and a local-address map
  for SVI/port/VLAN unicast. Nothing attaches yet —
  plan wiring is the next patch — and the map/QinQ/
  lifecycle parts are unit/object-parse verified
  only, live-unproven; no item closes (open parents
  stay 21).

- **WAN default-route candidate model** (finding
  F60, open item ED-02; maintainer policy
  2026-12-25: IPv4 original parity, IPv6 the same
  policy): gateway/gateway6, DHCP/RA/
  NetworkManager-learned and operator default
  routes (tunnel defaults included) compete by the
  shared interface metric in the forwarding FIB
  only -- VPP direct FIB paths by preference rank,
  kernel forwarding table 199, zebra-rs
  winning-group metric on cradle -- with carrier
  exclusion and the original 2,000,000,000
  link-monitor watermark via a runtime overlay and
  sync-engine re-convergence. The host management
  default is never taken. Metric is validated
  `0 <= metric < 2,000,000,000` at save and apply
  and editable in the frontend. Tranche 25
  (2026-12-25) PASSed the AF-XDP static-candidate
  core; carrier/monitor, kernel, cradle and learned
  remainders are findings F61-F64 below, live
  re-validation pending tranche 26; no item closes
  (open parents stay 21).
- **`gateway6` interface field, stage 1** (finding F57,
  open item ED-02; maintainer decision 2026-12-24,
  option A): a WAN interface may now carry an optional
  `gateway6` -- a bare IPv6 literal (link-local allowed,
  no prefix or zone) beside the original's single
  `gateway`. The original agent, management and golden
  master have no such field, so this is a deliberate
  extension beyond the golden master, recorded in
  `docs/api-client-coverage.md`; it is optional and
  absent from existing documents, so existing data and
  clients are unaffected. Pairing is enforced at device
  save: `gateway6` requires a valid `addr6` and a WAN
  type (empty type is inferred WAN); `addr6` without
  `gateway6` stays valid. This stage is backend storage,
  validation and the api-client model only -- syncgen
  emission, the frontend input and the agent planes
  follow, IPv6 steering does not work yet, and no item
  closes (open parents stay 21).

- **`gateway6` syncgen emission and frontend input**
  (finding F57, open item ED-02): apply generation now
  carries `gateway6` (canonical bare IPv6 literal) in
  the `add-interface` params of a WAN interface that
  sets one, always beside its `addr6` CIDR and the same
  DIA labels; the key is absent otherwise, so existing
  configuration sets are unchanged, and an unpaired
  stored value fails generation by name. The device
  detail screen gains a per-interface gateway6 input
  (empty clears; the backend pairing rules decide).
  The agent does not consume the key yet (stage 2), so
  IPv6 steering still falls back with the patch-178
  note; no item closes (open parents stay 21).

- **`gateway6` agent rendering, stage 2 (translator)**
  (finding F57, open item ED-02): the agent now
  consumes the stage-1 `gateway6` boundary field. A
  labelled WAN interface renders one IPv6 multilink
  link beside its IPv4 link -- same labels, same
  interface, via `gateway6`, under the family-ized
  link key `{dev_id}#v6` -- on every data plane
  (VPP AF-XDP/DPDK and the ED-18a af-packet hybrid,
  kernel, cradle), plus one derived `::/0` default
  static per gateway6 interface bound to its host
  interface (FRR `ipv6 route`, zebra-rs ipv6 static
  list grouped by prefix; an operator `::/0` in the
  set owns the default instead). A v6-only WAN (no
  IPv4 gateway/address/DHCP) renders only the `#v6`
  link. The patch-178 audit reads the new link lines,
  so an IPv6 rule with a v6 link behind its labels is
  no longer noted; `addr6` without `gateway6` keeps
  the note. Malformed/unpaired `gateway6` fails by
  interface name; switch-member, kernel-owned and
  Edge Loopback forms note and skip it. FRR IPv6
  statics now render as `ipv6 route` (negation,
  preflight and FIB readback parse both forms), and
  zebra-rs statics render per family. Per-family
  quality feeding follows in the next patches; live
  verification is pending tranche 24 and no item
  closes (open parents stay 21).

- **Per-family multilink quality in ml-core and the
  fwabf plug-in** (finding F57, open item ED-02):
  quality is now fed and judged per family -- a
  dual-stack interface's IPv4 and IPv6 gateways are
  distinct probe targets, so one family's loss no
  longer marks the other family's link ineligible
  (previously both families' monitors fed one
  per-interface slot and overwrote each other). The
  plug-in gains the additive `fwabf_quality6_set`
  binary message and `fwabf quality ip6` CLI form;
  every existing message keeps its layout. Probed on
  the pinned VPP 27.02: CLI and binary-API quality6
  set/re-set, link6 add/re-add via a link-local next
  hop, label6 dump, link6 delete (re-delete answers
  retval -73, as fwabf deletes already did). The
  agent monitor/kernel/cradle feeding follows in the
  next patch; live leg pending tranche 24, no item
  closes (open parents stay 21).

- **Per-family quality feeding, probing and
  usability in the agent** (finding F57, open item
  ED-02): the quality monitor probes a dual-stack
  WAN's `gateway6` as its own target (`{dev_id}#v6`)
  and feeds the per-family slot; a link-local
  `gateway6` is probed through its interface scope
  (the kernel name on kernel-family planes, the
  linux-cp host name resolved from the applied plan
  on VPP planes), and an unresolvable scope reads as
  loss rather than guessing another interface's
  gateway. Kernel/cradle quality is keyed per
  (interface, family) -- persisted IPv4 samples keep
  their plain interface-name keys -- and usability
  per link key, so an unknown IPv4 next hop no
  longer marks the same interface's IPv6 link
  unusable on cradle (or vice versa). The AF-XDP
  carrier feed stays one per interface, shared by
  both family links. On cradle, a `::/0` steering
  selection whose nexthops are a subset of the
  gateway6-derived default entry replaces it
  (retracting the rule restores the derived entry);
  an operator `::/0` through another gateway is
  still refused by name. Live leg pending tranche
  24; no item closes (open parents stay 21).

- **F57 `gateway6` IPv6 DIA steering implemented,
  live leg pending** (open item ED-02): stage 2
  (patches 183-185) completes the agent planes on
  top of stage 1's backend/frontend field; the
  register and compatibility matrix record the
  design, the pinned-VPP probe evidence and the
  tranche-24 live leg. No item closes (open parents
  stay 21).

### Changed

- **QoS policer-input never-attached detach**
  (finding F90, open item ED-02, patch 245):
  tranche 43 leg 1 showed every QoS apply,
  re-apply and withdrawal (with and without WAN
  NAT) failing 502 with `policer_input` retval
  -2, the policer left behind unattached and no
  DSCP marking; no crash. The pinned-VPP probe
  proves the mechanism: detach answers -2 when
  the interface has no policer-input feature
  config at all (never attached), -73 only once
  a config exists, so patch 239's
  detach-before-attach wedged the first apply
  and, the attach never landing, every later one.
  Delete-intent -2 is now classified success
  (every detach site's index is dump-proven and
  the following attach still fails -2 on a wrong
  index), and the same-shape `qos_mark` disable
  -54 (never marked, partial-apply teardown) is
  classified with it; classify detach already
  answered its classified -65. Live
  re-verification pending tranche 44; no pass
  claimed, 21 parents unchanged.
- **Edge Ansible installs bpftool on every plane**
  (finding F90, open item ED-02, patch 244): the
  residual-XDP link force-detach (patch 243) makes
  bpftool a runtime dependency, so the playbook
  installs the Ubuntu 26.04 `bpftool` package
  unconditionally (`bpftool_packages`); teardown
  leaves it, as a generic diagnostic an operator
  may own independently. Verified by
  `scripts/test-bpftool-ansible.sh` (syntax and
  static shape); live plane-switch detach is the
  tranche-43 resume, no pass claimed.
- **Residual XDP detach through the bpf_link**
  (finding F90, open item ED-02, patch 243):
  tranche 43 leg 0 proved patch 240's detach
  cannot remove VPP's AF-XDP program: it is held
  by a `bpf_link`, so `ip link set dev <name> xdp
  off` is refused with `Can't replace active BPF
  XDP link` and every kernel/cradle apply wedged
  at 502 (ten in a row; the guard itself passed,
  legs 1 onward did not run). That exact refusal
  now routes to the link force-detach: the agent
  lists `bpftool -j link show`, selects only
  `type:"xdp"` links on the plan port itself
  (management/`lo`/`tailscale0` never touched, a
  tcx link on the same netdev never a candidate),
  runs `bpftool link detach id <n>` per link, and
  still verifies by `ip -details` readback.
  bpftool absent, an unparseable listing, no
  matching link or a refused detach stays a named
  apply failure. Live re-verification pending;
  no pass claimed, 21 parents unchanged.
- **nat1to1 identity suppression and edgeAccess
  identity rendering** (finding F90, open item
  ED-02, patch 241): tranche 42's nat1to1 with
  WAN NAT on refused inbound while WAN NAT off
  worked; the pinned-VPP probe shows VPP keeps
  exactly one address-only mapping per external
  address, so the F46 WAN identity mapping
  silently shadowed the nat1to1 static mapping.
  The identity (WAN and LAN-NAT forms) is now
  suppressed beside a nat1to1 external, with a
  note; port-forward proto/port mappings still
  coexist. An edgeAccess permit now also renders
  the original agent's per-interface/protocol/
  port NAT44 identity mapping (protocols absent
  default tcp+udp, port ranges expanded, output
  registration ensured; deny renders none) --
  the ACL itself was probe-proven to match, so
  this is an original-parity gap, not a proven
  live mechanism. Live re-verification pending
  tranche 43; no pass claimed, 21 parents
  unchanged, other-WAN edgeAccess semantics
  undecided.
- **Name-book plane-switch conversion and residual
  XDP detach** (finding F90, open item ED-02,
  patch 240): tranche 42's plane switches wedged
  two ways. A cradle/kernel name-book record
  (`p6-wan-a`) dropped at AF-XDP startup left
  placeholder resolution and every apply failed
  `lcp create` unknown input until manual
  surgery; a record now converts to the exactly
  one proven counterpart in the other plane's
  form (`p6-wan-a/1` in the VPP dump, `p6-wan-a`
  in the host inventory), ambiguous or absent
  counterparts keep the F29 drop. And VPP's XDP
  driver program stayed attached across
  AF-XDP -> kernel/cradle switches, blackholing
  traffic behind 200 applies; every
  kernel/cradle apply now detaches the mode
  `ip -details` reports on the plan ports
  (management/`lo`/`tailscale0` never touched)
  and verifies by readback, failing by name if
  a program remains. Live re-verification
  pending tranche 43; no pass claimed, 21
  parents unchanged.
- **QoS policer-input detach before attach** (finding
  F90, open item ED-02, patch 239): tranche 42
  reproduced the QoS-withdrawal VPP SIGSEGV in
  `policer_plugin.so` three times on clean applies.
  The mechanism is now probe-proven on the pinned
  VPP 27.02: `policer_input` apply is not
  idempotent, so the convergent re-apply's second
  attach duplicated the feature configuration; one
  detach then deleted the policer under a stale
  entry and the next packet crashed in
  `policer_input_node`. A second detach answers
  -73 and does not heal the duplicated state, so
  every QoS apply now detaches before it attaches,
  normalising the binding to one whatever a
  previous apply or agent process left. The
  sibling re-asserts were probed the same way
  (qos mark enable twice, policer-classify attach
  twice: no crash), and the classify attach no
  longer re-adds a binding readback already
  proves. Live re-verification pending tranche 43;
  no pass claimed, 21 parents unchanged.
- **QoS/appid partial-apply records and name-book
  data-plane stamps** (finding F90, open item ED-02,
  patch 237): tranche 41's QoS withdrawal was
  followed by a VPP SIGSEGV in `policer_plugin.so`
  on ping (reproduced twice; the crash mechanism
  itself is unproven and no speculative fix is
  claimed), and watchdog recovery then dropped the
  name-book `pci:` records against a restarted
  VPP's empty dump, wedging every recovery apply.
  The code-provable parts are fixed: QoS records
  are written before programming, so a partial
  apply's attached policer is reachable by the
  withdrawal converge; the appid record is cloned,
  not taken, so a failed rebuild keeps the record
  naming its tables/policers for the retry and the
  withdrawal; dscp-mark rules clear before
  classify detach/delete, and stale classify
  bindings detach before same-named policers are
  recreated; teardown distinguishes a failed
  interface dump (fail by name, record kept) from
  a proven-absent interface instead of deleting
  possibly-referenced policers/tables; name-book
  records carry the data plane they were proven
  on, same-plane records survive an empty or
  incomplete dump, other-plane records still drop
  as F29 residue, and legacy records drop only on
  populated evidence. Live re-verification pending
  (tranche 42, QoS withdrawal and VPP-restart
  recovery with policer/classify/mark captures);
  the SIGSEGV mechanism stays unproven, no pass
  claimed, guard unchanged, 21 parents unchanged.

- **NAT44 output readback sends its cursor**
  (finding F89, open item ED-02, patch 236): the
  `nat44_ed_output_interface_get` readback that
  decides an output add's -81 (patch 234) sent an
  empty body, but the pinned API definition carries
  `{u32 cursor}` -- the pinned VPP logged a truncated
  message and answered nothing, so registration was
  never proven and every convergent re-apply of a
  WAN NAT shape wedged at 502 (tranche 41). The
  readback now sends cursor 0, follows a reply
  cursor that is neither 0 (empty table) nor
  `u32::MAX` (exhausted, both probe-measured on the
  pinned VPP) until the stream ends, and names a
  non-advancing reply cursor instead of looping or
  truncating. Same-shape audit: every other dump/get
  call was checked against its pinned (or reflexion
  plugin) definition -- `sw_interface_dump` carries
  its defined fields, the ikev2/fib-source/af-packet
  and fwabf/lannat/dscp-mark/local-control dumps
  define none -- this get was the only missing
  field. Live re-verification pending (tranche 42);
  no pass claimed, F87/F86 not closed, guard
  unchanged, 21 parents unchanged.

- **Phase 6 tranche 46 (KVM lab) reflected; F92 fixed in code**
  (finding F92, open item ED-02, patches 250-251): Tranche 46 on the KVM lab (2027-01-01, patches 248-249 arrival and touched-file blob match confirmed at origin/main afa84f4; a KVM lab, not a substitute for tranche 45 proper on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM) ran legs 0-5 exactly as judged, no upgrades: leg 0 LAN-NAT alone with the peer return route asserted PASS, F91 resolved live (apply/re-apply/withdrawal/re-apply all 200, identity mapping with the loopback-rx FIB forwarding, ping 5/5 both ways including inbound to the mapped address, iperf about 1.67 Gbit/s outbound and 2.22 Gbit/s inbound, translated egress captured, no LAN-source leak; wanNat=false and a non-overlapping mapped prefix also passed, no residue after withdrawal); leg 1 LAN-NAT with multilink FAIL (priority and swap applies 200, translated egress and the reply captured at the peer, but ping 0/5 and iperf unreachable both ways, the reply re-egressing the WAN with the LAN destination unchanged; the isolation probe reproduced it with the multilink policy alone, wanNat=false and no LAN-NAT, so it is neither F91 nor F88, the latter remaining a separate observation in the multilink + wanNat shape); leg 2 nat1to1 regression and overlap shape PARTIAL (nat1to1 with wanNat inbound/outbound ping 5/5 and iperf established, withdrawal behaviour correct, so the F90 identity suppression is unbroken; the overlapping LAN-NAT + nat1to1 shape keeps nat1 inbound working but the nat1 inbound ACL deny-all tail drops the LAN-NAT reply, a combined-semantics remainder for the maintainer, not numbered); leg 3 QoS policing distinction and EF PASS (EF marking tos 0xb8 observed on the wire, reverse iperf 9.78 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward about 1.60 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer_input -2 recurrence, no residue after withdrawal); leg 4 cradle guard PASS (tunnel VXLAN and IKEv2 shapes refused by name with the F77/F78 fail-closed messages, configVersion unchanged, no plaintext or LAN-source egress; the other five guard shapes likewise named 502; separately observed, not numbered: cradle DIA apply answers 502 on the IPv6 static route whose destination renders empty, and unassigned-interface residual XDP continues outside the pass bar); leg 5 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL or mapped-FIB residue, AF-XDP restored, management intact, final configVersion 72, no secret material). The leg 1 mechanism is numbered F92 (product defect, proven from the code and a failing probe: nothing recorded the WAN category in the multilink interface inventory -- classify_interface had no caller and lcp-create/link-line defaults classified every WAN as LAN -- so a lan-rx policy attached on WAN ingress and re-steered replies matching the classification prefix back out the WAN; the kernel form's unrestricted to-prefix ip rule shared the mechanism, the cradle static-route form does not); patch 250 classifies physical interfaces from the plan's typed records and restricts kernel steering rules per ingress interface, live re-verification pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.

- **Phase 6 tranche 45 equivalent (new KVM lab) reflected; F91 fixed in code**
  (finding F91, open item ED-02, patches 248-249): Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.

- **Phase 6 tranche 44 reflected**
  (open item ED-02, patch 247): Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.

- **Phase 6 tranche 43 reflected; F90 QoS face fixed in code**
  (finding F90, open item ED-02, patches 245-246): Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.

- **Phase 6 tranche 42 reflected; F90 fixed**
  (open item ED-02, patches 239-242):
  Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.

- **Phase 6 tranche 41 reflected; F89/F90 fixed**
  (open item ED-02, patches 236-238):
  Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.

- **Phase 6 tranche 40 reflected; F87 fixed, F88 candidate**
  (open item ED-02, patches 234-235):
  Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.

- **NAT44 output registration only; feature-out line removed**
  (finding F87, open item ED-02, patch 234): VPP-plane WAN NAT
  (wanNat DIA, multilink + wanNat, port-forward / nat1to1) now
  renders only the `nat44 output-interface` registration, which
  the pinned-VPP probe showed enables both the postrouting
  in2out and out2in arcs alone; the feature-out registration
  patch 232 rendered beside it does not enable postrouting and
  the two are mutually exclusive, so every WAN NAT apply failed
  with -81 `VALUE_EXIST` and left the feature-only state
  (tranche 40). An output add answering -81 is now decided by
  the `nat44_ed_output_interface_get` readback -- registered is
  the convergent re-apply, absent recovers the feature-only
  residue by feature delete then output re-add, once, with a
  named error on failure -- never blindly classified; delete
  clears either registration. Live re-verification pending
  (tranche 41); no pass claimed, guard unchanged, 21 parents
  unchanged.

- **Phase 6 tranche 39 reflected; F84-F86 fixed**
  (open item ED-02, patches 230-233):
  Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); leg 1 leak-window re-quantification PASS (deny-target UDP 500 pps plus masquerade 500 pps across 12 rebuild applies: 0 untranslated leak packets, 39,924 masquerade captures all translated, no LAN source, nft sampler 4,512 samples with the table never absent -- patch 227 closed the window live); leg 2 AF-XDP ACL withdrawal: withdrawal PASS (port-forward / nat1to1 / edgeAccess withdrawal applies all 200, no ACL residue, traffic refused after withdrawal -- F83 resolved live; edgeAccess other-WAN reachability 607 Mbit/s recorded as the same semantics observation, not mixed into the judgement), outbound policy withdrawal 200 with no residue but deny enforcement itself failed, so the leg is PARTIAL (new F85); leg 3 regression PARTIAL (cradle verification-build deny / LAN-NAT / port-forward / nat1to1 and kernel port-forward / nat1to1 PASS with no untranslated egress; bridge member L2 v4 and transit v4 blackholed on the unassigned-to-bridge transition, new F84; multilink steering with wanNatEnabled egressed untranslated with the LAN source and replies undelivered, new F86, while wanNat off passed); leg 4 multilink rules-to-empty probe clean (apply 200, no ml ACL residue, ping recovered). F84: entering a cradle bridge from the WAN-B unassigned (link DOWN) state left cradle_tc/cradle_egress/XDP attached to the bridge member and blackholed member L2 v4 and transit v4 (ARP resolved, v6/SVI fine, apply 200); entering from an assigned state worked, and a zebra-rs restart plus apply recovered -- convergence depended on transition history; fixed in patch 231 (bridge members render ebpf disabled), live re-verification pending. F85: the VPP outbound deny ACL was created but not applied to the LAN (deny-target iperf passed at 489 Mbit/s): applying fw-default-allow after the rule ACL replaced the interface input ACL list; fixed in patch 230 (one chain ACL per interface, inbound likewise), live re-verification pending. F86: AF-XDP multilink steering combined with wanNatEnabled egressed steered packets untranslated (LAN source on the wire, replies undelivered, apply 200, no disclosure note) because the steered packet leaves the feature arc by DPO imposition ahead of NAT44 in2out; fixed in patch 232 (NAT44 output-feature translation plus fwabf arc-order pin), live re-verification pending. Guard-lifting material is in place (leak window zero, F83 resolved, cradle steady-state deny/LAN-NAT/port-forward/nat1to1 enforced and withdrawn cleanly in the verification build), but the guard is not lifted: guard lifting and the edgeAccess other-WAN semantics remain maintainer decisions, undecided here, and whether F84 joins that bundle is part of the same decision; the tunnel/IKEv2 guards stay. VM cleanup done, configVersion 1775, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.

- **Phase 6 tranche 38 reflected; nft atomic replacement and ACL
  detach-before-delete fixed** (open item ED-02, patches 227-229):
  Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.

- **Phase 6 tranche 37 reflected** (open item ED-02):
  documentation only, judged exactly as run, no upgrades. Tranche 37 (2026-12-27, F76 punt re-verification; the guard was temporarily lifted only in a verification build, the product build guard intact) ran all legs: leg 0 guard PASS (deny outbound/inbound, port-forward, LAN-NAT, tunnel none and IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept); leg 1 masquerade PASS; leg 2 punt direct proof PASS (tcx order reflexion_punt before cradle_tc, routed_macs, run_cnt rising); leg 3 QoS PASS (HTB caps effective, DSCP EF on the wire; reverse-policer distinction appeared and is recorded only, with no upgrade of F79); leg 4 steering PASS after a lab-shape supplement (priority/swap), load-balancing single-egress only as a disclosed remainder; leg 5 bridge PASS; leg 6 transition/restart PASS; leg 7 transition leak window: leak present, no pass claimed (1,044 packets in 10 clusters of about 0.19-0.24 s each, all untranslated, steady-state deny effective, mechanism undetermined); leg 8a deny PASS, 8b LAN-NAT 1:1 PASS, 8c inbound deny-all PASS, 8d port-forward FAIL (new F82), 8e deny+LAN-NAT PASS. F82: backend syncgen flattened `classification.destination.ipProtoPort`'s contents into `destination` while the agent reads `destination.ipProtoPort.interface`, so port-forward (and nat1to1 in the same shape) in the saved shape always failed apply on every plane; fixed in patch 225, live re-verification pending, no pass claimed. VM cleanup done, configVersion 1482, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay); the transition leak-window mechanism and the guard-lifting decision are the next stage.

- **Phase 6 tranche 36 reflected** (open item ED-02):
  documentation only, judged exactly as run, no upgrades. Tranche 36 (2026-12-27, F76-F78 bridge-punt probe; a probe tranche -- manual establishment is method proof only, not a product pass) ran: leg 0 guard/F81 established (masquerade alone applies with its disclosure note matching reality; firewall deny / LAN-NAT / tunnel / IKEv2 refused by name with HTTP 502, configVersion unchanged, no partial apply, DIA kept); F76 PARTIAL -- bridge core established (manual tcx punt of routed-port-destination IPv4 ahead of cradle_tc made masquerade and LAN-NAT work in both directions, fragment/ICMP-error, priority/swap steering and bridge regression established, no plaintext or untranslated egress in the relevant captures), but firewall deny in the product rendering did not work: under the fwd VRF the nftables forward hook sees IN=fwd rather than the physical ingress name, so the iifname rendering must be corrected (F76 sub-mechanism, no new finding number); load-balancing did not distribute (single-nexthop kernel table, egress WAN-B only; disclosed, not established); with punt combined DSCP marking reached the wire (EF) while reverse-policer distinction remained absent (F79 remainder), HTB caps stayed effective; transition leak-window quantification was not run (disclosed). F77 not established: tunnel decapsulation is consumed at the XDP stage (cradle_xdp) and never reaches the TC punt, and enslavement / static-neighbour / port / GRE forms all failed to carry traffic. F78 PARTIAL: charon started in the fwd VRF established the SA and re-established after restart, but inner traffic failed (F77-dependent) and peer-origin initiate did not establish; fail-closed held (no plaintext egress). No new findings. VM cleanup done, configVersion 1388, all interfaces unassigned, AF-XDP restored, no residue. No closure is claimed; 21 parents unchanged, and the guard is not lifted. Concurrent product work (separate owner) implements the F76 punt extension A -- routed-port-destination IPv4 punted to the kernel via reflexion_punt, with the nftables forward/input/classify iifname rendering corrected to work under the fwd VRF -- but guard lifting waits for that implementation plus a passing re-verification; the tunnel/IKEv2 guards stay. F77/F78 remain a next-stage decision (D probe, disabling eBPF on routed ports, or formalising the restriction), undecided here.

- **Phase 6 tranche 35 reflected** (open item ED-02):
  documentation only, judged exactly as run, no upgrades. Tranche 35 (2026-12-27, cradle completion legs) ran: A2 IPv6 PASS, B1 multilink core PASS, B2 quality PASS, B3 carrier PASS, B5 ECMP PASS; A1 NAT/firewall FAIL (F76), A4 LAN-NAT FAIL (F76), A3 tunnel FAIL (F77), A7 IKEv2 FAIL (F78), A5 QoS FAIL (F79: HTB caps effective, DSCP marking and reverse-policer distinction absent), A6 PARTIAL, B4 IPv6 multilink PARTIAL (priority leg unproven; lab peer address loss), B6 tunnel egress blocked (A3 premise), B7 PARTIAL with BGP FAIL (F80: zebra-rs document rejection), B8 blocked. Disclosure notes appeared in no apply (F81). VM cleanup done, configVersion 1270. No closure is claimed (ED-02a.4/b.4, ED-08, ED-02f.4, ED-04d and AG-09b are not all-legs-pass); 21 parents unchanged.
  Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push.

- **Phase 6 tranche 34 reflected; F74 closed,
  closure audit recorded** (open item ED-02):
  documentation only, no datapath change, no
  upgrades. Leg 1 member-to-member L2 PASS and
  leg 2 direct mechanism proof PASS (post-punt
  kernel-bridge flooding proven by unchanged
  cradle ebpf stats / run_cnt across BUM
  injection), leg 3 MLD/RA PARTIAL/unproven, leg 4
  direct-.deb fallback not run, leg 5 F75 recorded
  limitation only, no new finding, configVersion
  1171. F74 is closed on the tranche-32 SVI half,
  tranche-33 transit core and tranche-34 member
  L2/mechanism proof; MLD/RA and F75 remain
  separated remainders. The audit does not close
  ED-02b.1 (no post-fix kernel quality pass),
  ED-02b.2/ML-01a (no post-gateway6 IPv6
  multilink pass; tunnel-loopback/enforcement
  legs missing) or ED-02g/ED-05 and ED-02h.4 (no
  formal apt/idempotence capture); tranche 35
  cradle completion legs (ED-02a.4 remainder,
  ED-02b.4/ED-08, ED-02f.4/AG-09b ride-along,
  MLD/RA and direct-.deb decision-pending) are
  fixed in the runbook, whose ED-02b.4 N/A wording
  is corrected to the register (required since
  ED-08 is implemented). No parent closes; 21
  parents unchanged.

- **F74 flood accepted as switch semantics;
  tranche-34 criterion replaced** (open item
  ED-02, maintainer decision 2026-12-26):
  documentation only, no datapath change. Bridge
  BUM flooding to other members is accepted as
  the switch semantics shared by the VPP bridge
  domain, cradle L2_MEMBERS and the kernel
  bridge; member isolation is not implemented.
  The tranche-33 "no LAN ARP/NS leak" criterion
  is replaced by a tranche-34 member-to-member
  L2 leg (ARP/NS resolution and unicast both
  directions, broadcast/multicast delivery, FDB
  learning, no needless known-unicast flooding,
  SVI/transit unregressed, clean withdrawal),
  plus direct mechanism-proof captures, MLD/RA
  retry, direct-.deb (not run unless actually
  run) and the F75 limitation. The tranche-33
  transit core stands; F74 is not closed and
  ED-02b.1/b.2, ML-01a and ED-02a.4/b.4 closure
  is not claimed; 21 parents unchanged.

- **Phase 6 tranche 33 results reflected; F74
  flood mechanism recorded, decision pending**
  (open item ED-02): recorded exactly as judged,
  no upgrades, no datapath change. Leg 1 F74
  PARTIAL (transit core established live, both
  directions 5/5 and after retract/re-apply,
  iperf about 338/296 Mbit/s, TTL/hop-limit
  decrement, patch 214 proven for the transit
  core; one LAN ARP request and one NS flooded
  to the other bridge member, no-leak criterion
  unmet); leg 2 MLD and leg 3 RA PARTIAL/unproven
  (no kernel report captured; no RA daemon
  present); leg 4 direct-.deb not run; leg 5 F75
  limitation only; configVersion 1129. The flood
  is post-punt kernel-bridge flooding under
  switch semantics shared by VPP BD, cradle
  L2_MEMBERS and kernel bridge; member isolation
  is a semantics change awaiting a maintainer
  decision. ED-02b.1/b.2 and ML-01a not closed;
  21 parents unchanged.
- **Cradle punt wired; clsact flower rendering
  removed** (findings F68/F74, open item ED-02):
  cradle plans now carry the typed `cradle_punt`
  section (ports + bridge SVIs, plan-static local
  addresses including subnet broadcasts) instead of
  `tc flower` host commands, which never ran (tcx
  precedes clsact, tranche 29). The real target
  preflights kernel >= 6.6 + object load before any
  mutation, attaches `reflexion_punt` at
  `LinkOrder::first()` with runtime-collected local
  addresses folded in after the host commands and
  before the zebra-rs document, then detaches stale
  links and verifies/repairs tcx order after it
  (foreign punt refused by name); runtime
  re-convergence and one startup re-convergence
  re-attach after agent/zebra-rs restarts. Ansible
  asserts kernel >= 6.6 for cradle and the agent
  unit records the CAP_BPF/CAP_NET_ADMIN root
  requirement. The tc teardown machinery stays as
  the migration contract for flower-era plans.
  Unit/fake-seam verified only; live order/traffic
  proof is the next tranche's and no item closes
  (open parents stay 21).

- **Phase 6 tranche 32 results reflected; F75
  recorded, F74 transit fix in code** (open item
  ED-02): recorded exactly as judged, no
  upgrades. All legs ran: leg 1 F74 PARTIAL (SVI
  echo IPv4/IPv6 5/5 in both rounds, SVI half
  resolved; bridge transit both directions and
  iperf all 0/5, LAN frames L2-flooded to another
  bridge member instead of L3-forwarded via the
  WAN); leg 2 A cold-state ND PASS (gateway/
  client2/reverse ping6, IPv4 both directions and
  the WAN gateway all 5/5, no WAN-B escape, iperf
  about 373/395 Mbit/s sender SUM on single-VM
  veth; F68 cold-state ND resolved, the F68 leg
  only, not a cradle-plane or multilink pass);
  leg 3 same-shape PARTIAL (ARP and ff02::1/ff02::2
  answered, no broadcast/DHCP/multicast WAN
  escape, plain DIA all 5/5, kernel QoS HTB with
  retract/re-apply all 5/5, RS captured on the LAN
  but RA response unproven); leg 4 MLD unproven
  (no report in the join/query capture windows;
  one delayed MLDv2 report observed during leg 5,
  not judged a product defect); leg 5 VLAN FAIL as
  recorded limitation F75 (tagged ARP/NS punted
  and answered, tagged local-destination unicast
  echo not punted and forwarded out WAN-A, 0/5);
  leg 6 restart order PASS (both orders, no manual
  apply, iperf about 456/426 Mbit/s); leg 7 retract
  residue PASS (no VRF/br1/punt-or-cradle tc/bpffs
  residue); direct-.deb fallback not run; VM
  cleanup done, configVersion 1106. Patch 214 then
  implemented the F74 transit fix in code: SVI-MAC
  destination punt via a local_macs map, SVI MACs
  only collected at runtime, routed-port MACs
  excluded, VRRP virtual-MAC transit not covered;
  live-unproven, pending tranche 33, so no transit
  pass is claimed. F75 is a recorded limitation
  only (manually addressed subinterface absent from
  the plan local_addrs map, saved VLAN deviceType
  deferred), fix not started, decision at VLAN
  implementation time. ED-02b.1/b.2, ML-01a and
  ED-02a.4/b.4 closure is not claimed; no parent
  closes, 21 parents unchanged.
- **Phase 6 tranche 31 results reflected; F74
  recorded, A implemented in code** (open item
  ED-02): recorded exactly as judged, no
  upgrades. All legs ran: leg 1 F71 PASS
  (cand-off 200 three times, empty shape no fwd
  VRF residue, routing-only OSPF declaration
  plus nested reference rendered and applied
  200); leg 2 F72 PASS (zebra-rs restart
  recovered with no manual apply, post-restart
  running-config measured empty {}, agent-restart
  tick path also recovered, no loop on the empty
  shape); leg 3 F73 PARTIAL (br1 addr6 rendered
  and cold-state ND NA proven, but SVI echo and
  bridge traffic all 0/5 on new F74); leg 4 A
  prerequisites PARTIAL (predicate contrast
  re-confirmed -- punt4 gateway ping6 5/5 but
  client2/reverse 0/5, punt5 all 5/5 -- bpffs
  prog pin succeeded so the tranche-30 uniform
  EPERM was not reproduced, cause undetermined
  and the fd-hold premise unchanged, MLD
  unproven, VLAN-local-destination unicast
  unmeasured); direct-.deb fallback not run;
  VM cleanup done, configVersion 1070. F74 is
  separate from the F73 rendering fix: member
  ingress L2 consumes SVI-destination unicast/ARP
  before local delivery, proven by the captured
  evidence; patch 210 renders the SVI addresses
  into the zebra-rs document and patches 211-212
  implement and wire the A tcx punt (eBPF punt,
  aya loader, flower rendering removed) with a
  local-address punt, but the datapath effect is
  live-unproven and pending tranche 32, so the
  210-212 bullets above claim no live proof.
  ED-02b.1/b.2, ML-01a and ED-02a.4/b.4 closure
  is not claimed; no parent closes, 21 parents
  unchanged.
- **Phase 6 tranche 30 results reflected; F71-F73
  fixed in code** (open item ED-02): recorded
  exactly as judged, no upgrades. All legs ran
  (after one deployment-scp approval-timeout stop
  and resume): leg 1 F70 PARTIAL (Invalid handle
  resolved, recovery applies 200 in both cycles,
  retract cand-off 502 four times on new F71),
  kernel QoS same-shape PASS (every apply 200),
  leg 2 A tcx-prepend PARTIAL with the core
  proven (order, cold-state ND, no WAN escape,
  unicast unregressed; pin adopt and SVI
  unproven, strict criteria unmet, no B switch),
  leg 3 cold-state ND / same-shape PARTIAL (all
  shapes 5/5, retract 502 F71, MLD unproven);
  direct-.deb fallback not run; VM cleanup done,
  configVersion 1031, br1 residue resolved.
  Observable fixes: patch 206 keeps the
  forwarding VRF declaration and its nested
  references together (empty shapes render
  neither, routing-only shapes both), so retract
  no longer asserts against itself; patch 207
  restores the saved plan automatically when
  zebra-rs restarts (watchdog, engine full sync,
  single applier; empty running-config after
  restart still unmeasured, tranche 31 capture
  confirms); patch 208 carries the bridge addr6
  across add-switch to the cradle/VPP SVI (kernel
  bridge non-rendering stays a named parity
  residue). A production prerequisites remain:
  predicate extension, bpffs pin EPERM cause,
  VLAN-local-destination unicast and eBPF
  license decisions. ED-02b.1/b.2 and ML-01a not
  closed; no parent closes, 21 parents unchanged.
- **Phase 6 tranche 29 results reflected** (open
  item ED-02): recorded exactly as judged, no
  upgrades. Leg 1 ordering PASS (bpftool measured
  tcx/ingress cradle_tc link attach before clsact
  flower), leg 2 PARTIAL (F69 re-apply/retract
  PASS, recovery 502 on new F70), leg 3 cold-state
  ND FAIL (F68 continued), leg 4 FAIL/unproven;
  direct-.deb fallback not run; br1 residue. F70
  (post-retract empty-hook Invalid handle absent
  shape) is fixed in code in patch 203 by a qdisc
  readback gate, patch 204 omits the fwd VRF from
  empty cradle shapes, and the A tcx-prepend probe
  is pending tranche 30 (B fallback if unproven).
  ED-02b.1/b.2 and ML-01a not closed; 21 parents
  unchanged.
- **Phase 6 tranche 28 results reflected** (open
  item ED-02): recorded exactly as judged, no
  upgrades. Leg 1 cold-state ND core FAIL (F68
  continued; IPv4 PASS, management default
  unchanged). Leg 2 filter order / WAN escape FAIL
  (flower rendered, but pref-1 counter flat over
  12 cold-state NS, no WAN escape, no NA). Legs 3
  (non-VRF control / same-shape surfaces) and 4
  (bridge SVI / restart and plane-switch cold
  start / retract residue) not run by the stop
  condition; direct-.deb fallback not run. New
  finding F69 (every apply after the first 502 on
  the tc teardown ingress/clsact name mismatch,
  retract included, cleanup caveat) is fixed in
  code in patch 201, live re-validation pending
  tranche 29. The F68 ordering analysis is that
  cradle TC is a tcx link attach (aya 0.14
  auto-selects tcx on kernel >= 6.6) running before
  clsact filters, so the flower pref 1 never sees
  the NS -- ordering, not match condition; high
  confidence, `bpftool` confirmation still pending.
  An own tcx prepend is the leading workaround but
  is not implemented; the upstream datapath punt
  remains the proper fix. ED-02b.1/b.2 and ML-01a
  not closed; no parent closes, 21 parents
  unchanged.
- **Phase 6 tranche 27 results reflected** (open
  item ED-02): recorded exactly as judged, no
  upgrades. PASS: F65 AF-XDP carrier exclusion
  (1 lost, about 0.41 s, failback), F67 DHCP
  learned candidate (real lease, uncovered shape
  withheld by name, dhcp+gateway6), plane-switch
  residue. PARTIAL: F66 cradle `fwd` VRF (IPv4 all
  shapes PASS, iperf about 489 Mbit/s, management
  default unchanged; IPv6 all shapes 0/5, new
  finding F68). Direct-.deb fallback not run.
  F68 punt filters are in code in patch 199, live
  re-validation pending tranche 28. ED-02b.1/b.2
  and ML-01a not closed; no parent closes, 21
  parents unchanged.
- **Phase 6 tranche 26 results reflected** (open
  item ED-02): recorded exactly as judged, no
  upgrades. PASS: F62, F61 kernel carrier/monitor,
  F61 AF-XDP monitor, cradle rendering/readback
  (F63), RA learned, Tunnel default. FAIL: AF-XDP
  carrier (F65), cradle traffic (F66), DHCP learned
  (F67); plane switch PARTIAL. F65-F67 fixed in
  code in patches 195-197, live re-validation
  pending tranche 27. ED-02b.1/b.2 and ML-01a not
  closed; no parent closes, 21 parents unchanged.
- **Phase 6 tranche 25 results reflected** (open
  item ED-02): the register, compatibility matrix
  and Phase 6 runbook (EN+JA) record tranche 25
  (2026-12-25, single-VM netns variant) exactly as
  judged, with no upgrades. The AF-XDP
  static-candidate core PASSed (metric order and
  swap, equal-metric ECMP, link-local gateway6,
  host main default unchanged, the F60 502 gone);
  carrier/monitor/restart/retract PARTIAL (F61),
  kernel PARTIAL (F62, traffic established in the
  supplement), cradle FAIL (F63),
  operator/Tunnel/learned PARTIAL (F64 candidate,
  tunnel non-recursion not run) and plane switch
  PARTIAL. ED-02b.1/b.2 and ML-01a are not closed;
  no parent closes, count stays 21 parents. The
  tranche-26 legs and the F64 reproduction shape
  and capture list are fixed in the runbook.
- **Phase 6 tranche 24 results reflected** (open
  item ED-02): the register, compatibility matrix
  and Phase 6 runbook (EN+JA) record tranche 24
  (2026-12-24, single-VM netns variant) exactly as
  judged, with no upgrades. The VPP-restart
  first-apply leg PASSed (F56 confirmed fixed
  live, patch 177: 200 in 5.1 s, configVersion
  773 to 774, insurance not fired, gateway6-less
  shape), kernel multilink with carrier timed
  failover PASSed (1 lost, 0.42 s, failback; F58
  absent-v4-table condition not reproduced), and
  IPv6 steering split kernel PASS / AF-XDP FAIL
  as F60. ED-02b.2/ML-01a and ED-02b.1 are not
  closed; no parent closes, count stays 21
  parents.
- **WAN gateway now derives a forwarding
  default** (F60): existing gateway+metric configs
  gain a default-route candidate at the next apply
  (original parity, intentional); an operator
  `::/0` no longer suppresses derived candidates
  (all compete by metric), and the derived FRR
  `ipv6 route ::/0` form is removed. Candidate
  defaults are not redistributed into OSPF/BGP.
- **Phase 6 tranche 23 results reflected** (open item
  ED-02): documentation only. The register, the
  compatibility matrix and the Phase 6 runbook (EN+JA)
  record tranche 23 (2026-12-23, single-VM netns
  variant) exactly as judged, with no upgrades. The
  VPP-restart first-apply leg was PARTIAL, finding F56
  continued: patch 175's two in-apply FRR re-asserts
  fired and the static routes still never landed in
  the VPP FIB (HTTP 502 after 35.8 s, configVersion
  unchanged); a later apply answered 200 and traffic
  recovered. F56's root cause is now proven -- the
  head-of-apply `lcp lcp-sync on` re-assert ran before
  any linux-cp pair existed and pair creation alone
  does not sync the VPP interfaces' addresses onto
  the taps, so the taps carried no connected route
  and the interface-bound statics stayed inactive --
  and is fixed in code in patch 177, live re-verify
  pending tranche 24. On AF-XDP, quality re-selection
  PASSed (re-selected to WAN-B in about 15 s under
  netem delay400, back to WAN-A about 30 s after
  removal), load-balancing PASSed (both labels took
  hits under `iperf3 -P 8`), and the per-policy
  override PASSed (only the tightened policy moved).
  IPv6 multilink FAILed as new finding F57: policy6
  matched 113,920 / applied 0 / fallback 113,920 --
  plain routing only, no steering; there is no
  `gateway6` in the original, so the v6 next-hop
  source is a maintainer design decision, and patch
  178 only names unsteerable rules, it does not add
  steering. The kernel multilink leg FAILed as new
  findings F58/F59 (first apply 502 on the absent
  steering table; ECMP `table` argv position), with
  priority/swap/quality working once the table was
  pre-created; both are fixed in code in patch 179,
  live re-verify pending, and the kernel carrier
  timed leg is unmeasured. ED-02b.2/ML-01a and
  ED-02b.1 are not closed; no parent closes, count
  stays 21 parents.
- **Unsteerable multilink rules are named, not silent**
  (finding F57, open item ED-02): the saved interface
  shape carries `addr6` but a single gateway (IPv4 for
  a static WAN, exactly as in the original — there is
  no `gateway6` in the original agent, management, or
  golden master), so a DIA interface renders only its
  IPv4 multilink link and an IPv6 rule's labels resolve
  to no IPv6 link on any plane. Tranche 23 showed the
  result: policy6 fell back for every packet and the
  kernel form installed no `ip -6` rule, both under a
  successful apply. The translator now audits its own
  plan lines and notes each rule whose classification
  family has no link of that family behind its labels,
  naming the rule, labels, destination, and the
  fallback the traffic actually takes. This does not
  add IPv6 DIA steering: the v6 next-hop source (a new
  saved field, runtime discovery, or another shape) is
  a compatibility design decision still to be taken.
  Translator tests cover the tranche-23 shape on the
  VPP, kernel, and cradle planes; live re-verification
  is pending.
- **Phase 6 tranche 22 results reflected** (patch 176,
  open item ED-02): documentation only. The register,
  the compatibility matrix and the Phase 6 runbook
  (EN+JA) record tranche 22 (2026-12-23, single-VM
  netns variant) exactly as judged, with no upgrades.
  The carrier timed leg P6-09b PASSed: with priority
  established (bidirectional ping, iperf about
  303/355 Mbit/s), WAN-A carrier down during
  `ping -D -i 0.2` plus a long iperf3 interrupted
  replies for 1.03 s (4 lost), label hits moved to
  WAN-B and froze on WAN-A, reverse ping stayed 5/5,
  and carrier up failed back within about 3 s -- the
  host-carrier feed (patches 172-173) confirmed live.
  The VPP-restart leg was PARTIAL as new finding F56:
  F51/F53/F55 mechanisms confirmed gone (the first
  apply ran 36.0 s to a named answer, no 10 s
  timeout), but it 502ed on the F44 linux-cp readback
  with configVersion unchanged; watchdog restore and
  the second apply converged at once (traffic
  restored, iperf 294 Mbit/s). F56 is fixed in code
  in patch 175, live re-verify pending tranche 23.
  ED-02b.2/ML-01a closure is not claimed: quality
  re-selection, IPv6, override and load-balancing
  topics and the kernel leg remain for tranche 23.
  No parent closes, count stays 21 parents.
- **Phase 6 tranche 21 results reflected** (patch 174,
  open item ED-02): documentation only. The register,
  the compatibility matrix and the Phase 6 runbook
  (EN+JA) record tranche 21 (2026-12-22, single-VM
  netns variant) exactly as judged, with no upgrades.
  The AF-XDP multilink core re-verify PASSed: the F52
  fix (patch 167) confirmed live -- neighbor-unresolved
  ml-on without re-apply, bidirectional ping, priority/
  swap label hits and peer-captured egress, iperf
  about 315/364 Mbit/s, no ip4-arp resolved-counter
  signature, clean retract with DIA recovery; the F54
  referenced-label deletion refusal (patch 169) also
  PASSed live. Carrier-down was observation only:
  failover absent pre-patches-172/173 (hits kept
  rising on the down WAN, immediate recovery on
  carrier up), the timed leg now pending tranche 22.
  The VPP-restart leg was PARTIAL as new finding F55:
  F51/F53 mechanisms gone and watchdog restore
  converged in about 38 s with traffic restored, but
  the first apply 502ed at the backend's fixed 10 s
  job timeout (2/2) and configVersion never advanced;
  F55 is fixed in code in patch 171, live re-verify
  pending tranche 22. ED-02b.2/ML-01a closure is not
  claimed: the carrier timed leg, quality/IPv6/
  override/load-balancing topics and the kernel leg
  remain. No parent closes, count stays 21 parents.
- **Phase 6 tranche 20 results reflected** (patch 170,
  open item ED-02): documentation only. The register, the
  compatibility matrix and the Phase 6 runbook (EN+JA)
  record tranche 20 (2026-12-22, single-VM netns variant)
  exactly as judged, with no upgrades. P6-13b kernel PASS:
  the F50 certificate identity fix (patch 164) confirmed
  live -- mirrored CN= identities, both ends
  ESTABLISHED/INSTALLED, bidirectional tunnel ping/iperf,
  ESP counters rising, secrecy re-confirmed, clean
  retract -- closing ED-02a.1's single-VM remainder;
  ED-02a.1 stays partial on VPP-to-VPP certificate
  negotiation and full redistribution proof (multi-VM),
  with the kernel-to-VPP certificate limitation standing.
  The AF-XDP multilink core legs FAILed as F52: counters
  and label hits moved in priority/swap order but steered
  traffic blackholed out of neither WAN and carrier-down
  failover was absent, while plain DIA was healthy
  (`wanNatEnabled=false` reverse reachability confirmed
  there) and retract restored traffic; ED-02b.2/ML-01a do
  not pass. The VPP-restart leg was PARTIAL: F51's broken
  pipe gone (first apply reconnected and reached CLI
  execution), the patch-159 dump-reconcile re-inject
  working and the watchdog restore converging in about
  52 s, but the first apply still 502ing on the F53
  interface-creation race. F52, F53 and F54 are fixed in
  code in patches 167-169, live re-verify pending tranche
  21 -- recorded there, not re-claimed here. The runbook
  also records the tranche-20 lab interface-map naming
  mistake (host netdev names in the AF-XDP drop-in instead
  of VPP interface names) as a caution. No parent closes,
  count stays 21 parents.
- **Phase 6 tranche 19 results reflected** (patch 166,
  open item ED-02): documentation only. The register, the
  compatibility matrix and the Phase 6 runbook (EN+JA)
  record the tranche 19 certificate and F23 legs
  (2026-12-21, single-VM netns variant) exactly as
  judged. P6-13b PARTIAL on both planes: generation,
  storage and secrecy passed live (RSA-4096,
  subject=issuer=CN=machineId, key 0600 on-device only,
  backend stored only the public certificate/expiry),
  VPP local-key first load/re-set and clean retract
  proven, but negotiation failed on the F50 identity
  form alone (kernel-to-kernel included; CN= on both
  sides established with ESP, proving
  certificate/key/TS/ESP sound; VPP-to-VPP unproven).
  F50 is fixed in code in patch 164 and F51 (first apply
  after a VPP restart failing on the stale API socket)
  in patch 165, both live re-verify pending -- recorded
  there, not re-claimed here. F23 detection PASSed live:
  recreating `p6-wan-a` under a running VPP made the
  apply fail HTTP 502 naming the netdev with nothing
  applied and traffic at 100% loss, and the VPP restart
  reattached `xdp_dispatcher` (same tag) with traffic
  restored on the second apply; the detection-only
  decision is verified and closed, self-recovery remains
  not implemented by decision. The optional
  `wanNatEnabled=false` leg was not run (not a pass
  condition); the plane-switch first DIA apply timeout
  (twice, then 200 on re-apply) is recorded as an
  observation with no defect number. ED-02a.1 stays
  partial (kernel negotiation re-verify, redistribution
  full proof and VPP-to-VPP certificate negotiation
  remaining); ED-02 stays open, no parent closes, count
  stays 21 parents.
- **F50 IKEv2 certificate identity form** (patch 164,
  open item ED-02a.1 / P6-13b): tranche 19 proved
  generation/storage/secrecy live but negotiation
  failed on identity form alone. Kernel strongSwan
  presented `CN=<machineId>` (no `local.id`, identity
  from the certificate subject) while `remote.id`
  rendered the bare machine id, an FQDN identity the
  CN-only certificate does not contain -- no peer
  config / no trusted key, AUTH_FAILED even
  kernel-to-kernel; `CN=` on both sides established
  with ESP on the wire. `remote.id` now renders
  `CN=<remote-device-id>` in certificate mode (PSK
  identities unchanged). On VPP both ids now render
  tunnel-qualified fqdn (`<machineId>-<tunnel>`), the
  original's form; the pre-F50 local id was bare, so
  a VPP peer's mirror expectation could never match.
  No SAN is added: the original's openssl command
  (`-subj '/CN=<machineId>'`, no `-addext`) is kept,
  existing provisioned certificates keep working,
  and VPP verifies the signature against the pinned
  certificate file without checking the subject.
  Known limitation, recorded not hidden: a
  kernel-to-VPP certificate tunnel still cannot
  negotiate (VPP presents the qualified FQDN with no
  CERT payload; strongSwan expects `CN=<machineId>`,
  and vice versa) -- that combination is not an
  original form and needs a maintainer decision if
  it is ever required. Fixed in code, live re-verify
  pending: P6-13b kernel negotiation, VPP-to-VPP
  certificate negotiation (multi-VM). ED-02a.1 stays
  partial, 21 parents unchanged.
- **IKEv2 certificate provisioning, backend**
  (patch 163, open item ED-02a.1 / P6-13b): the
  backend half of option A. Apply and an hourly
  rotation sweep trigger `get-device-certificate`
  (360 days) for devices with IKEv2 tunnels whose
  certificate is missing or inside the 30-day
  rotation window — requested from connected
  devices, queued (`IKEv2.jobQueued`) for offline
  ones and saved/redistributed when the queued job
  is delivered on reconnect. The public certificate
  and expiry store as `IKEv2.certificate` /
  `IKEv2.expireTime`; a reply carrying private-key
  material is refused and never echoed. Redistribution
  is two-stage `modify-tunnel` with regenerated
  parameters (`ikev2.certificate` +
  `ikev2.remote-cert-applied`): responder peers,
  initiator peers, then the device itself, whose
  agent full-reconverges on the marked job so the
  rotated local key/certificate reloads. syncgen
  now emits `local-device-id` (own machine id)
  beside the peer certificate. Implemented, live
  leg pending: P6-13b (own generation/storage/expiry
  + negotiation with a hand-placed peer certificate,
  single-VM netns scope); full redistribution proof
  awaits both-ends management (ED-02a.5). ED-02a.1
  stays partial, 21 parents unchanged.

- **IKEv2 certificate provisioning, local rendering**
  (patch 162, open item ED-02a.1 / P6-13b): certificate
  tunnels now render the device's own credential on
  both planes. Kernel-family: swanctl `local.certs =
  local_certificate_<machineId>.pem` (charon loads the
  matching key from its private directory; no
  `local.id`, charon takes the identity from the
  certificate subject, and the remote id is the bare
  machine id — the certificate CN — not the VPP form's
  tunnel-qualified spelling charon could never match).
  VPP: an `ikev2 set local-key <machineId>` plan line
  loads the on-device key file via
  `ikev2_set_local_key` (`string[256] key_file`; the
  key never rides the plan, and retraction is a named
  no-op — upstream has no unset). Certificate mode
  without a local/remote device id, or with an empty
  remote certificate (peer not provisioned yet), fails
  translation by name instead of rendering a profile
  that cannot authenticate. After a plane switch the
  strongSwan mirror heals from the state IKEv2
  directory before `swanctl --load-all`; a missing
  pair fails the apply naming the generation job.
  Backend trigger/save/redistribute/rotation follows
  in patch 163; live validation P6-13b pending.

- **IKEv2 certificate provisioning, agent generation**
  (patch 161, open item ED-02a.1 / P6-13b): maintainer
  decision 2026-12-21, option A (original-faithful).
  The agent now answers the original's
  `get-device-certificate` job (`{days, type: "ikev2",
  new}`): it generates an RSA-4096 self-signed
  certificate on the device (`CN=<machineId>`, 360
  days default) with the `openssl` CLI — the original's
  program and arguments, chosen over a Rust crate
  family (ring cannot generate RSA; the openssl crate
  would reintroduce the system-OpenSSL link the rustls
  posture avoids; rationale recorded in
  `edge/agent/src/ikev2cert.rs`, no new Cargo
  dependency). The private key is written 0600 under
  the state directory (`ikev2/local_key_<machineId>.pem`
  beside `local_certificate_<machineId>.pem`) and
  mirrored into strongSwan's private/x509 directories
  on kernel-family planes; it never leaves the device,
  never rides a plan and never appears in a log or
  error (redaction-tested). Only the public certificate
  and expiry return to the backend. The Edge Ansible
  installs the `openssl` package on every plane and
  creates `/etc/swanctl/private` (0700) with strongSwan.
  Local-certificate rendering, the VPP local-key load
  and the backend trigger/save/redistribute/rotation
  follow in patches 162-163; live validation (P6-13b)
  is pending, no leg pass claimed.

- **F49 trace capture: VPP behaviour, ping-rate acceptance**
  (patch 158, open item AG-09): documentation only,
  maintainer decision 2026-12-21 (probe-first). The
  pinned-VPP local probe (VM not contacted) excluded every
  verb-side candidate for the tranche-18 iperf trace miss:
  live VPP is main-thread only and `show trace` prints all
  thread buffers, which the verb passes through whole; on
  the substitute pg-input node, NAT44 streams captured
  exactly the arm count across packet size (128/1514 B),
  rate (to 200000 pps), arm count (10/100/1000), mid-stream
  arming, dual-arm and established-session state; arming
  ethernet-input/ip4-input captures nothing, so
  af_xdp-input is the only arm point. F49 is VPP
  AF-XDP-input capture behaviour at high-rate/full-size
  forwarded traffic, not a product defect (exact mechanism
  inside af_xdp-input unproven locally, af_xdp unavailable
  in the sandbox). AG-09a.1 acceptance is narrowed to
  ping-rate capture -- real rows under traffic, no-traffic
  empty list, disarm -- as in the original trace contract,
  which has no rate guarantee; high-rate capture is
  explicitly not guaranteed. AG-09a.1 passes in the
  single-VM netns scope on tranche-18 evidence; AG-09
  stays open on a.2/b, count stays 21 parents. No code
  change.
- **Reverse-initiated ping accepted as NAT semantics**
  (patch 157, open items ED-02/ED-14): documentation only,
  maintainer decision 2026-12-21. The tranche-18 P6-11b
  reverse-initiated ping drop (NAT44 out2in
  `no translation` under explicit `wanNatEnabled=True`
  alongside a BGP-advertised LAN) is original flexiWAN
  semantics -- WAN NAT and routing advertisement are
  independent, unsolicited inbound is dropped by default,
  inbound reachability opens only via explicit rules
  (edgeAccess / portForward / nat1to1) -- so it is N/A for
  the leg and the P6-11b criteria are narrowed to forward
  traffic plus advertisement/convergence. Auto-adding
  identity mappings for advertised prefixes was rejected
  as a security regression and original deviation.
  ED-02d.2/ED-14b pass in the single-VM netns scope on the
  tranche-18 evidence; ED-02 and ED-14 stay open on their
  remaining legs (DPDK d.3/14c not run), count stays 21
  parents. An optional `wanNatEnabled=false` routed-WAN
  confirmation leg may ride the next tranche; it is not a
  pass condition. No code change.
- **Phase 6 tranche 18 results reflected** (patch 156,
  open items ED-02/ED-14/AG-09): documentation only. The
  register and the compatibility matrix now record the
  tranche 18 FRR AF-XDP, name-prefix and trace legs
  (2026-12-20 night, single-VM netns variant) exactly as
  judged. P6-11b FRR AF-XDP PARTIAL: the F47/F48 fixes
  are confirmed live (VPP interface/tap MTU 1500 matching
  the saved value with no manual correction, OSPF
  Full/DR, BGP Established, ttl-1 diverted counter
  rising with ip4-icmp-error unchanged, routes in kernel
  + VPP FIB, forward client ping and iperf 529 Mbit/s,
  idempotent second apply, clean retract, DIA recovery);
  only the reverse-initiated ping is unmet (NAT44 out2in
  `no translation`, mechanism determined; normal NAT
  semantics versus inconsistency with the BGP-advertised
  LAN is a maintainer judgment item, no defect number
  assigned), so ED-02d.2/ED-14b do not pass. P6-11d
  name-prefix PASS (ACL `deny any` bodies retained in
  the running-config, no new NO_MATCH journal) --
  ED-02e passes in the single-VM netns scope. P6-16a
  trace PARTIAL (no-traffic `traces:[]` confirmed, ping
  traffic real trace rows and disarm; iperf high-rate
  traffic returns `[]` from the verb and manual vppctl
  also captures no data packets -- new defect candidate
  F49, VPP capture behaviour, mechanism unproven), so
  AG-09a.1 does not pass. ED-02, ED-14 and AG-09 stay
  open; no parent closes, count stays 21 parents.
- **Phase 6 tranche 17 results reflected** (patch 155,
  open items ED-02/ED-14/AG-09): documentation only. The
  register and the compatibility matrix now record the
  tranche 17 FRR topical set and trace leg (2026-12-20,
  single-VM netns variant) exactly as judged. P6-11a FRR
  kernel PASS (interface-OSPF only, G1 confirmed; OSPF
  Full/DR, BGP Established, prefix exchange,
  `sendCommunity` both forms read back, G2 confirmed;
  redistribution peer visibility proven by the
  complementary leg, with the gateway-is-the-peer shape
  not installing and its mechanism inferred; live
  `get-bgp-status`, convergence without an FRR restart,
  idempotent second apply, clean retract) -- ED-02d.1 /
  ED-14a pass in the single-VM netns scope. P6-11b FRR
  AF-XDP FAIL as F47/F48 (the F46 parts confirmed live,
  progress to BGP OpenSent / OSPF Exchange; tap MTU 9000
  against the saved 1500 rejected by the peer, and the
  peer OPEN never reaching bgpd -- correction: it never
  reached the tap, the record's interleaved-tcpdump
  attribution was wrong, NAT44 TTL-1 time-exceeded
  probe-proven). P6-11d name-prefix PARTIAL (route-map
  skeleton and generated names retained on both planes,
  G3 confirmed; ACL bodies absent, NO_MATCH journal).
  P6-16a trace PARTIAL (quiet-window no-traffic response
  separated but not `[]`; real trace rows, disarm
  confirmed). F47 with the 11d ACL bodies and 16a
  empty-list shape is code-fixed in patch 153 and F48 in
  patch 154; live re-validation is pending tranche 18
  and does not upgrade these judged results. ED-02,
  ED-14 and AG-09 stay open; no parent closes, count
  stays 21 parents.
- **Phase 6 tranche 16 results reflected** (patch 152,
  open items ED-02/ED-14/AG-09): documentation only. The
  register and the compatibility matrix now record the
  tranche 16 FRR topical set and trace leg (2026-12-20,
  single-VM netns variant) exactly as judged. P6-11a FRR
  kernel PARTIAL (via `ospf.custom`: OSPF Full/DR, BGP
  Established, prefix exchange both ways, live
  `get-bgp-status`, change convergence without an FRR
  restart, idempotent second apply, clean retract; but
  the physical-interface OSPF designation rendered no
  network line (G1) and redistribution peer visibility
  was unproven). P6-11b FRR AF-XDP FAIL as F46
  (WAN-address-destined BGP/OSPF unicast dropped at
  NAT44 out2in / ip4-local; OSPF ExStart, BGP Connect,
  peer prefix in neither FIB). P6-11d name-prefix
  PARTIAL (generated `flexiwan-` names retained on both
  planes; G3 undefined route-map reference accepted by
  the live FRR). P6-16a trace PARTIAL (real trace rows
  via `af_xdp-input`, disarm confirmed; no-traffic
  empty list unproven). G2 (`sendCommunity` silent drop)
  confirmed on both planes. G1/G2/G3 are code-fixed in
  patch 150 and F46 in patch 151; live re-validation is
  pending tranche 17 and does not upgrade these judged
  results. No parent closes, count stays 21 parents.
- **Phase 6 tranche 15 results reflected** (patch 149,
  open item ED-02): documentation only. The register and
  the compatibility matrix now record the tranche 15
  P6-13e live re-validation (2026-12-20, single-VM netns
  variant, run alone from clean state) exactly as judged.
  P6-13e VPP ikev2 (AF-XDP) PASSed (F45 confirmed fixed
  live: SA up, tunnel ping/iperf both directions, ESP
  encrypt 7,181 / decrypt 81,585, crypto error 0, no
  ip4-local unknown-protocol increase, gre0 rx rising,
  10.100.0.5 resolved, full-size ping drew the correct
  PTB mtu=1400, second apply idempotent, retract clean
  with DIA recovery; no new defect). ED-02a.2 now has no
  remaining legs in the single-VM netns scope; ED-02a.1
  stays partial with only P6-13b (certificate,
  maintainer decision) outstanding; ED-02 itself stays
  open (DPDK/cradle/multilink and other variants), no
  parent closes, count stays 21 parents.
- **Phase 6 tranche 14 results reflected** (patch 148,
  open item ED-02): documentation only. The register and
  the compatibility matrix now record the tranche 14
  P6-07b/P6-13e live re-validation (2026-12-19,
  single-VM netns variant) exactly as judged. P6-07b
  AF-XDP QoS PASSed (F43 confirmed fixed live: DSCP
  EF/AF11 on the wire, ECN preserved, bad checksum 0,
  skip-17 classify hits, policing distinction, arc order
  sv-reassembly -> policer-classify -> dscp-mark ->
  nat-pre read back, retract/re-apply clean; reverse
  NAT44 inbound-initiated ICMP loss recorded outside
  the pass criteria). P6-13e VPP ikev2 FAILed as F45
  (the F44 FRR-restart race confirmed fixed live as a
  sub-result, SA up, ESP counters rising, crypto error
  0, retract clean, but tunnel traffic unreachable both
  directions -- decrypted inner GRE dropped at ip4-local
  unknown protocol, decrypt count equal to drop count;
  mechanism proven and fixed in code in patch 147, live
  re-validation pending tranche 15, no 13e pass
  recorded). ED-02a.1 stays partial with only P6-13b
  (certificate, maintainer decision) outstanding,
  ED-02a.2 stays partial with only P6-13e outstanding,
  no parent closes, count stays 21 parents.
- **Phase 6 tranche 13 results reflected** (patch 146,
  open item ED-02): documentation only. The register and
  the compatibility matrix now record the tranche 13
  P6-07b/P6-13e live re-validation (2026-12-19,
  single-VM netns variant) exactly as judged; no leg
  passed. P6-07b AF-XDP QoS failed as F43 (qos-on apply
  200, dscp-mark rules installed, marked counters
  rising, but QoS enablement stops traffic -- SYN stuck,
  ping 100% loss, WAN capture empty, NAT44
  non-SYN/unsupported-ICMP rising -- DSCP not on the
  wire, policing/ECN/checksum unmeasured, qos-off
  retract clean; mechanism and fix in patch 144).
  P6-13e VPP ikev2 failed (crypto engines registered,
  SA up, ESP counters rising, crypto error 0, retract
  clean with no profile/SA residue -- F42 crypto and
  F39 residue sub-results confirmed, not a leg pass --
  but tunnel traffic unreachable both directions, F45;
  F44 FRR watchdog/apply race and linux-cp FIB
  non-return fixed in code in patch 145). Fixes in
  patches 144-145 await tranche 14 live re-validation,
  no pass recorded for either leg. ED-02a.1 stays
  partial with only P6-13b (certificate, maintainer
  decision) outstanding, ED-02a.2 stays partial
  (P6-07b, P6-13e), no parent closes, count stays 21
  parents.
- **Phase 6 tranche 12 results reflected** (patch 143,
  open item ED-02): documentation only. The register and
  the compatibility matrix now record the tranche 12
  F38/F40/F39 and F36-mechanism-2 live re-validation
  (2026-12-19, single-VM netns variant) exactly as
  judged: F38 passed (strongSwan default package set
  installed and active with no override) and P6-13a
  strongSwan IKEv2 PSK passed (F40 confirmed live:
  SA/CHILD established, bidirectional tunnel traffic,
  ESP counters rising, clean retract); P6-07b AF-XDP
  QoS failed as F41 (skip-17 classify hits confirm
  the 256-byte offset and the policing distinction
  works, but DSCP marking is not on the wire) and
  P6-13e VPP ikev2 failed as F42 (F39 syntax/key size
  and IKE/CHILD negotiation confirmed, ESP dropped
  by a crypto engine error, profile retract residue
  persists). Fixes for F41/F42 landed in code in
  patches 141-142, live re-validation pending
  tranche 13, no pass recorded for either leg.
  ED-02a.1 stays partial with only P6-13b
  (certificate, maintainer decision) outstanding,
  ED-02a.2 stays partial (P6-07b marking, P6-13e),
  no parent closes, count stays 21 parents.
- **Phase 6 tranche 11 results reflected** (patch 140,
  open item ED-02): documentation only. The register and
  the compatibility matrix now record the tranche 11
  F36/F37 re-validation and IKEv2 P6-13 legs
  (2026-12-19, single-VM netns variant) exactly as
  judged: the kernel reverse policer (F37) passed with
  no P6-07c regression (low ~21.8 vs high ~54.3
  Mbit/s, EF 0xb8, AF11 0x28, bad cksum 0) — the only
  pass from this tranche; P6-07b AF-XDP QoS failed as
  F36 mechanism 2 (binding readback correct,
  policer-classify processed 43,752 packets, classify
  hits 0), P6-13e failed as F39, P6-13a as F40, and
  the Ansible strongSwan opt-in exposed F38. Fixes
  landed in patches 137-139, live re-validation
  pending tranche 12; P6-13b certificate provisioning
  is a maintainer decision. ED-02a.1/a.2 stay partial,
  no parent closes, count stays 21 parents.
- **Phase 6 tranche 10 results reflected** (patch 136,
  open item ED-02): documentation only. The register and
  the compatibility matrix now record the tranche 10
  F32-F35 live re-validation (2026-12-18, single-VM
  netns variant) exactly as judged: F32 passed (bare
  interface-map keys normalised with warnings, invalid
  and duplicate keys fail by name), P6-06b AF-XDP
  LAN-NAT 1:1 passed (F33 redesign confirmed live
  incl. the FRR dummy-route/linux-cp parts and the F26
  arc single-entry check), P6-07c kernel QoS tc HTB
  passed (F35 fix confirmed; the reverse-policer
  observation is F37, fixed in patch 135), and P6-07b
  failed on F36 (fix landed in patch 135,
  re-validation pending tranche 11). ED-02a.1 stays
  partial (IKEv2 missing), ED-02a.2 stays partial
  (P6-07b and IKEv2 missing), no parent closes, count
  stays 21 parents.
- **Phase 6 tranche 9 results reflected** (patch 134, open
  item ED-02): documentation only. The register and the
  compatibility matrix now record the tranche 9 LAN-NAT/QoS
  and plane-switch results (2026-12-18, single-VM netns
  variant) exactly as judged: P6-06c kernel LAN-NAT 1:1
  passed with the same saved rule as the AF-XDP leg (F30
  fix confirmed) and the AF-XDP/kernel plane switch passed
  both ways without state surgery (F29 fix confirmed);
  P6-06b failed on F33, P6-07b on F34, P6-07c on F35, with
  F32 (bare interface-map keys silently inert) and the F26
  arc re-attach check not reached (not refuted). Fixes
  F32-F35 landed as patches 129-133, code-fixed with live
  re-validation pending tranche 10; the F34 VLAN-tagged
  limitation and the F33 dummy-route/linux-cp parts remain
  unprobed. No parent item closes (21 remain); ED-02a.1/a.2
  stay partial, the IKEv2 legs still missing.
- **Phase 6 tranche 8 results reflected** (patch 128, open
  item ED-02): documentation only. The register and the
  compatibility matrix now record the tranche 8 LAN-NAT/QoS
  results (2026-12-16, single-VM netns variant) exactly as
  judged: P6-06c kernel LAN-NAT 1:1 passed in kernel form
  (F30 recorded; the saved shape was unified across planes
  afterward in patch 126, so the pass is not carried
  forward and the leg re-validates in tranche 9), P6-06b
  failed on F27, P6-07b on F28, P6-07c on F31, with the F29
  plane-switch wedge and F26 not observed (not refuted).
  Fixes F26-F31 landed as patches 122-127, code-fixed with
  live re-validation pending tranche 9. No parent item
  closes (21 remain); ED-02a.1/a.2 stay partial.
- **Phase 6 tranche 1-7 results reflected** (patch 121, open
  item ED-02): documentation only. The register and the
  compatibility matrix now record the single-VM netns results
  (2026-12-13 to 2026-12-16): convergence P6-01a/b/c and the
  kernel/AF-XDP forwarding, IPv6 and tunnel legs P6-03b/c,
  P6-04b/c, P6-05b/c/d passed; P6-02a is partial (binding and
  reboot persistence, link criterion unmet in the lab). No
  parent item closes (21 remain): DPDK traffic needs a
  multi-VM or hardware topology, and the cradle, multilink,
  LAN-NAT, QoS, IKEv2, zebra-rs, applications and
  managed-both-ends legs were not run.

### Added

- **AF-XDP multilink carrier-down failover** (agent +
  fwabf plugin, patches 172-173, open item ED-02;
  maintainer decision 2026-12-23, option (a)): on the
  AF-XDP plane the VPP hardware link flag does not
  follow the host netdev's carrier, so a priority
  policy kept steering into a carrier-down WAN
  (tranches 20/21). The agent now polls each applied
  multilink link's host netdev carrier every second
  (on the quality monitor's resident thread, but
  independent of its link-quality gate -- priority
  and load-balancing orders fail over too) and feeds
  it to the plugin through the new additive
  `fwabf_link_state_set` binary message / `fwabf
  link-state <interface> up|down|clear` CLI, with a
  dump/readback carrying age and freshness. The
  plugin supplies the selection engine `hw_link_up
  AND host_carrier_up` while the feed is fresh; a
  feed stale by 5 s falls back to the hardware flag
  alone, so a dead feeder cannot pin a stale state,
  and a fed up never resurrects a hardware down.
  Mapping is interface-map first (PCI dev_id through
  sysfs), then registered names, then the AF-XDP
  netdev list / `<netdev>/<instance>` form; an
  unresolvable mapping or unreadable carrier warns
  by name once and feeds nothing. Removal of a link
  or of multilink clears its fed entries; apply,
  agent restart and VPP restart all converge within
  a tick. DPDK is not fed (its hardware flag already
  is the carrier), kernel/cradle already read
  operstate, and the af-packet hybrid is not fed
  until its carrier behaviour is measured (ED-18a).
  Verified by ml-core and agent unit tests (AND /
  staleness / mapping / transitions / clear) and a
  pinned-VPP 27.02 probe (injection: feed down moves
  hits to the other WAN, stale feed falls back,
  clear restores; binary-API set/dump/clear
  round-trip through the production transport). The
  live timed failover leg (P6-09b) is pending tranche
  22; ED-02b.2 is not closed.

- **ED-18a hybrid data plane, step 5: docs + runbook**
  (patch 105, open item ED-18): documentation only, no code
  or behaviour change. The user guide gains section 2.1.1 for
  `vpp-dpdk-afpacket-wan` (when to choose it against
  `vpp-dpdk`/`vpp-af-xdp`/`kernel`, operator configuration,
  refusal rules, hard-failure behaviour with no silent
  unscheduled outcome, and the D4 offload consequence —
  offloads on, GSO accounting distortion accepted — stated
  plainly), the compatibility matrix gains the hybrid plane
  as its own column with implemented-vs-live-verified stated
  per cell, and the Phase 6 runbook gains P6-22a-e (bring-up,
  implementation-evidence audit, live shaping proven by HTB
  class counters, retraction/persistence/reboot, and
  target-hardware performance with the D9 acceptance slot;
  VM numbers do not pass the performance leg). With step 5
  the ED-18a implementation is complete; live validation
  (ED-18a.3-a.5) is pending and no sub-entry pass is
  recorded.
- **ED-18a hybrid data plane, step 4: retraction +
  watchdog** (patch 104, open item ED-18): the HTB tree on
  the physical WAN netdev is now formally rebuild-managed
  convergence — every interface named by the old or new plan
  has its root and ingress qdiscs removed, then the
  resulting tree rebuilt, so removing the QoS policy removes
  the tree and switching dataplane away leaves no orphan
  tree. A full apply entering or leaving
  `vpp-dpdk-afpacket-wan` also converges every listed WAN
  netdev even when neither plan carries tc lines (an
  orphaned tree does not survive the next full sync), the
  management interface is never a qdisc teardown target,
  and a rebuild that fails part-way restores the previous
  tree before the apply fails hard. An Edge Ansible re-run
  selecting another plane removes the HTB qdiscs from the
  listed netdevs, and the vfio bind script's WAN exclusion
  renders only on the hybrid plane, so re-listing a former
  WAN device in `vpp_pci_devices` restores its vfio binding.
  The VPP watchdog now expects the saved hybrid plan's
  af-packet interfaces by name: VPP returning without them
  (or with qdisc bypass enabled or unproven) is the named
  `af-packet-unverified` error state — logged with the
  missing interfaces and the remedy, no partial restore
  attempted — and the restore runs when they return, its
  pre-flight re-verifying bypass-off before anything is
  programmed. Apply/remove/re-apply idempotence, orphan and
  plane-switch convergence, partial-failure rollback and
  watchdog named-error fixtures are verified; live
  retraction/persistence is not (ED-18a.4). With steps 1–4
  landed the ED-18a.2 implementation evidence is complete;
  no sub-entry pass is recorded.
- **ED-18a hybrid data plane, step 3: QoS HTB
  rendering** (patch 103, open item ED-18): on
  `vpp-dpdk-afpacket-wan` a QoS policy bound to an
  af-packet WAN interface now renders patch 60's HTB
  tree (root class 1:1 at the TX rate, leaf classes
  1:10-1:14 in fixed queue order, realtime
  rate=ceil=TX x limit%, data queues rate=TX x
  weight/sum with ceil=TX, DSCP-keyed u32 filters,
  bestEffort default class) as host commands on the
  physical netdev, keyed on the DSCP VPP's qos egress
  map writes — with no tc `pedit` assertion (a second
  assertion would mask a broken VPP marking path) and
  no tc ingress qdisc (inbound policing stays in VPP).
  Those scheduling rows are applied and no longer
  counted as dropped; rows bound to non-af-packet
  interfaces keep the counted disclosure. The
  apply-time pre-flight additionally judges the plan's
  tc lines before partial application (listed physical
  netdev only — never management, a tap or a VPP name
  — no ingress, no pedit), so there is no note-counted
  unscheduled outcome on this variant. The
  quality-monitor probe check found probes unmarked
  (DSCP 0, queued behind bulk data); the probe socket
  now marks CS6 at origin on every plane. Translator
  golden fixtures, note-count assertions and the
  vpp-dpdk byte-identical regression are verified;
  live shaping, tunnel outer-header marking and probe
  mark survival through VPP egress marking are not
  (ED-18a.3).
- **ED-18a hybrid data plane, step 2: name resolution +
  pre-flight** (patch 102, open item ED-18): on
  `vpp-dpdk-afpacket-wan` the agent now resolves each WAN
  interface dev_id → physical netdev → `sw_if_index`
  (`af_packet_dump`) → VPP name, never assuming the
  `host-<name>` spelling, and the Edge Ansible passes
  `edge_af_packet_wan_interfaces` to the agent unit
  (`REFLEXION_AF_PACKET_WAN_INTERFACES`). Every apply
  pre-flights before anything is programmed and refuses by
  name when the list and the applied configuration disagree
  (a type-WAN interface unlisted, a listed netdev that is
  not a type-WAN interface, the management interface
  listed, an empty list), when a listed netdev is absent,
  admin-down or carries a global IP address, when its
  af-packet interface is missing from VPP, when qdisc
  bypass is enabled or cannot be proven disabled, or when
  `tc` cannot answer for the netdev. The bypass proof reads
  `show hardware-interfaces` detail — the pinned VPP has no
  `show host-interface` command, so step 1's Ansible
  post-start verification was corrected to the same proof.
  HTB tree rendering is still step 3, so QoS scheduling
  rows remain counted as dropped and disclosed in every
  plan; dump-parsing and refusal fixtures are verified,
  live traffic is not (ED-18a.3).
- **ED-18a hybrid data plane, step 1: plane identity +
  Ansible** (patch 101, open item ED-18): a fifth data
  plane, `vpp-dpdk-afpacket-wan`
  (`--dataplane` / `edge_dataplane`), keeps LAN ports on
  DPDK and the WAN netdevs listed in
  `edge_af_packet_wan_interfaces` kernel-owned, with VPP
  attached through af-packet host interfaces created from
  a startup exec file (`qdisc-bypass-disable`, physical
  MAC, single queue) so WAN egress crosses the kernel
  transmit path where tc HTB can schedule it. The Edge
  Ansible refuses the management interface in the list, a
  device listed both as DPDK and af-packet WAN, an empty
  list, and `dpdk_mode: no-pci`; prepares each WAN netdev
  (MTU from `edge_af_packet_wan_mtu`, the same variable
  that sizes the VPP side; tso/gso/gro explicitly from
  `edge_af_packet_wan_offloads` — maintainer decision D4
  keeps them enabled for performance, accepting GSO
  accounting distortion; link up; no IP configuration);
  excludes the listed WAN devices from vfio binding; and
  verifies after VPP starts that every af-packet
  interface exists with qdisc bypass disabled, failing
  the playbook loudly otherwise. Teardown removes the
  HTB qdiscs, creation exec and host preparation without
  implicitly restoring anything. This is step 1 of five:
  HTB tree rendering is step 3, so QoS scheduling rows on
  this variant are still counted as dropped and disclosed
  in every plan; rendering and refusal fixtures are
  verified, live traffic is not (ED-18a.3).
- **SRv6 conversion guard and plane exclusivity**
  (patch 100, open item ED-09): on a VPP data plane
  with the zebra-rs control plane, every apply now
  checks the kernel FIB for `encap seg6` routes and
  warns loudly, naming each prefix — the pinned VPP's
  linux-nl plugin has no seg6 handling (verified
  against the pinned build), so linux-cp cannot
  convert such routes into VPP and they were
  previously dropped silently. The apply itself still
  succeeds: the routes come from zebra-rs's own SRv6
  model or the operator, not from this configuration
  (no verb carries locator/SID fields); SRv6 belongs
  on the cradle data plane. The Edge Ansible now also
  converges plane exclusivity on re-runs: selecting a
  non-VPP data plane stops and disables a previously
  installed VPP (and its vfio bind unit), and
  selecting one control plane stops and disables the
  other, so cradle-tee and linux-cp (or FRR and
  zebra-rs) cannot program the edge simultaneously
  after a plane switch. Live verification of the
  seg6 boundary and of a plane switch remains
  Phase 6 (ED-09a/b).
- **NetworkManager channel for LTE/WiFi** (patch 99,
  open item AG-11): a kernel-owned LTE/WiFi interface
  whose management model carries a `configuration` is
  now brought up through NetworkManager (`nmcli`)
  instead of plain host `ip` commands — WiFi as an
  AP-mode connection (band, channel, SSID, WPA/WPA2-PSK,
  hidden SSID), LTE as a GSM bearer connection (APN,
  user/password/PIN, PPP auth choice, route metric),
  addressing included. Interfaces without a
  configuration keep the AG-08 host-`ip` treatment and
  never invoke `nmcli`, so NetworkManager is a
  dependency only where designated; provision it with
  the Edge Ansible opt-in `edge_networkmanager=true`
  (the playbook also renders a drop-in keeping NM from
  inventing connections and marks the management
  interface unmanaged). The agent only ever creates or
  deletes its own `reflexion-…` connections (recorded
  0600 in the state directory), refuses a same-named
  operator connection and any connection bound to the
  management interface, and never renders or logs the
  PSK/password/PIN. Counted degradations: the WiFi
  region (host-global regulatory domain) and operation
  mode (band only) are noted, not applied. Verified by
  translator fixtures and fake-runner convergence
  tests; live WiFi/LTE hardware bring-up remains Phase 6
  verification (AG-11a/b).
- **Cradle multilink steering** (patch 98, open item
  ED-08): multilink policies on the cradle data plane
  now steer instead of being noted away. Cradle
  forwarding does not consult kernel policy routes, but
  it consults zebra-rs's RIB, so the agent merges the
  selected nexthops into the zebra-rs configuration
  document as static routes (IPv4 and IPv6, ECMP for
  load-balancing, `blackhole` discard for fallback
  drop), reusing the kernel form's ml-core eligibility,
  quality monitor and fail-safe discipline; a resident
  loop re-applies the derived document when a selection
  changes. Stated limits: wan-rx is a counted
  degradation, a link without a known gateway cannot
  steer, and live cradle forwarding (including tunnel
  links) is Phase 6 verification, not yet observed
  (ED-02b.4).
- **Release workflow builds the VPP plugins** (patch 96,
  open item OP-07f): the GitHub release workflow no
  longer packages the edge tarball with the declared
  plugin skip. It fetches the pinned VPP .deb set with
  the new `scripts/fetch-pinned-vpp.sh` — the pin read
  from the Edge Ansible (`fdio_repo` / `vpp_version` /
  suite), each package's sha256 verified against the
  repository index, extracted without installing — and
  builds both reflexion plugins against it, so a
  release tarball's VPP planes carry LAN NAT / multilink
  out of the box. A pinned daily that has aged out of
  the repository fails the release loudly instead of
  silently shipping without the plugins. Verified
  locally end to end (real fetch, plugin build,
  packaging, manifest and checksum checks) plus fixture
  tests for the fetch failure modes; the workflow itself
  has not yet run on GitHub (OP-07a).
- **Packet traces and zebra-rs BGP status** (patch 95,
  open item AG-09): the agent's `get-device-packet-traces`
  now runs the original agent's vppctl trace sequence on
  VPP dataplanes (per-attachment input nodes, `packets` /
  `timeout` clamped inside the backend's channel wait,
  tracing cleared after capture; a VPP that cannot trace
  answers a named error, non-VPP planes keep the empty
  list), and `get-bgp-status` on the zebra-rs plane reads
  through `vtyctl vtysh` (JSON form, text-table fallback)
  instead of always returning `{}`. Verified by
  fake-runner unit tests; live re-test on each VPP
  attachment and against a live zebra-rs session remains
  Phase 6 work (AG-09a.1/a.2/b).
- **Device-token rotation** (patch 94, Phase 6 finding
  F10): `POST /api/devices/{id}/rotate-token` (a
  reflexion-native operation; the fork has none) rotates
  a device's channel token without deleting the device.
  The backend generates a pending token and delivers it
  only over the authenticated device channel —
  immediately when connected, on the next connection
  when offline — the agent persists it atomically and
  reconnects with it, and that reconnect is when the old
  token stops working. Until completion the old token
  remains usable (the documented overlap; unapprove or
  delete to cut it off at once). Device documents no
  longer carry `deviceToken`, the generic device update
  cannot set credential fields, and the rotation
  response carries metadata only. The frontend device
  screen gains a confirm-first rotate action; see user
  guide section 5.6. Verified by contract, agent, and
  end-to-end tests (connected and offline rotation,
  old-token refusal); rotating the live VM device is
  tranche-2 work.
- **Name-book safety + explicit interface map** (patch
  93, Phase 6 finding F11): kernel-family inventory
  auto-seeding now only fills absent name-book records
  and never overwrites a manual one (the lab
  `pci:… -> p6-…` seed survived only while the real
  NICs stayed kernel-invisible). Lab veth pairs, whose
  dev_id cannot be derived from sysfs, bind through the
  documented `REFLEXION_INTERFACE_MAP=dev_id=name,…`
  environment, seeded as manual records at agent startup;
  a mapping naming the management interface is refused,
  and a malformed value fails startup loudly. The user
  guide state table now lists `name-book.json`.
- **Peer + PSK tunnels** (patch 92, Phase 6 finding F9):
  apply generation no longer rejects `encryptionMethod:
  "psk"` peer tunnels. The fork creates peer tunnels only
  as IKEv2, so GRE+xfrm to a plain peer previously had to
  masquerade as a second device document; now the peer
  form generates with the device form's stored-key shape
  (`tunnelKeys` on the tunnel document, generated and
  persisted at apply when absent) and the same derived
  /31, SPIs and algorithms (aes-cbc-128 / sha-256-128) —
  the plain peer is configured from the derived values
  read back after apply. Live leg remains Phase 6
  (P6-05d).
- **Tunnel creation** (patch 91, Phase 6 finding F8):
  `POST /api/devices/apply` now implements the fork's
  `tunnels` method — site-to-site (full-mesh / hub-and-spoke,
  path-label pairing, organization encryption method) and
  peer tunnels (IKEv2 by default, as in the fork) — creating
  the tunnel documents apply generation consumes and applying
  every involved device. Documented extensions:
  `meta.encryptionMethod` overrides the per-tunnel method
  (plain-peer VXLAN/PSK legs the fork cannot express) and
  `advancedOptions.routing: "static"`. The frontend tunnel
  screen gains a minimal creation form. No golden-master
  deviation: `DeviceCommand.method`/`meta` are free-form in
  the schema. Live tunnel legs remain Phase 6 (ED-02).
- **Validation closure criteria: per-variant sub-numbering**
  (patch 83): the Phase 6 runbook and the open-items register
  (EN+JA) now state the closure rule — no item closes on a
  subset of its required variants — and carry lettered
  sub-entries per required data-plane/control-plane/other form
  (kernel, VPP+AF-XDP, VPP+DPDK, cradle; FRR vs zebra-rs),
  each with its own pass state, N/A only with a recorded
  reason, and a results template with one row per sub-entry.
  The audit closed single-variant loopholes such as ML-01
  closing on vpp-af-xdp over veth alone, ED-02a closing
  without its LAN-NAT/QoS/IKEv2 legs or any AF-XDP/cradle leg,
  and P6-15 naming no data plane. Documentation only: no
  verification claim changes, open count stays 21 parents.
- **Phase 6 validation runbook** (`docs/phase6-validation-runbook.md`,
  EN+JA, patch 81): the ordered real-traffic test procedures
  (P6-01–P6-21) for the maintainer's VirtualBox lab — topology and
  addressing plan, pass/fail criteria, evidence discipline with a
  capture helper (`scripts/phase6-evidence.sh`), safety/snapshot
  points, and a results-recording template — covering every
  real-machine-pending register item. Preparation only: no Phase 6
  run has happened yet, and no verification claim changes.
- **Phase 6 single-VM variant** (runbook section 12 +
  `scripts/phase6-netns.sh`, EN+JA, patch 82): the same P6-01–P6-21
  procedures adapted to one VM — clients/peer as network
  namespaces over veth pairs, `tc netem` impairment unblocking
  the multilink quality re-selection leg, per-test
  as-is/adapted/hardware-only mapping, CPU guidance for 4 vCPU.
  DPDK traffic legs and performance numbers still need hardware
  or a second VM. Preparation only; no verification claim
  changes.
- **Management backend** (`backend/`, Apache-2.0): a Rust
  reimplementation of the flexiManage Northbound REST API against the
  golden master (`reference/golden-master.yaml`, revision
  `6.5.1-reflexion.1`: 155 operations, 100 paths, 171 schemas, derived
  from the aikonlee fork of flexiWAN v6.5.1). All 155 operations are
  implemented, including the behaviours the upstream OpenAPI does not
  describe (login at `POST /api/users/login`, the JWT in the
  `Refresh-JWT` response header, an `APIKEY` header alone not
  authenticating). The generated OpenAPI document (157 operations,
  including the two reflexion-only device-channel operations) is
  diffed against the golden master in CI, with every deviation
  recorded with a reason in `backend/openapi-deviations.yaml`.
- **Device channel**: registration at `POST /api/connect/register`,
  the WebSocket channel (WSS when TLS is configured), the
  `{entity, message, params}` job vocabulary, the `sync-device`
  request-set model, and the original agent's zlib+base64 response
  format (`compressed: 1`, 8192-character chunking) reproduced
  byte-for-byte in shape. The agent presents protocol version
  `6.5.1`.
- **Store**: PostgreSQL with JSONB payloads, or a single-binary form
  with embedded SQLite (bundled libsqlite3, no host dependency); one
  `Store` type serves both, and the contract and end-to-end suites
  pass on both. The SQLite form creates its file on first boot,
  runs in WAL mode, and is load-measured with a stated ceiling
  (next bullet).
- **SQLite standalone validation** (backend + management Ansible,
  BE-05): a rerunnable load harness
  (`backend/examples/load_harness.rs`) measured the embedded form
  at the original 30-second statistics cadence with steady-state
  history documents — 250 devices comfortable, 500 ingest-only,
  mixed operator-read load saturating between them, beyond 500
  unmeasured with PostgreSQL as the stated route
  (`docs/sqlite-standalone.md`). The measurement's findings are
  fixed in the same change: statistics-document rewrites are
  bounded to four concurrent with a 30-second busy timeout (the
  unbounded form lost entries at a synchronized 100-device round
  and exhausted memory at 500), a missing database file is
  created on first boot, and the fork's `statsPollPeriod` key is
  honoured. Online backup/restore for the SQLite form is
  documented and drilled (user guide section 5.5); the
  management Ansible installs the `sqlite3` CLI on the SQLite
  branch and the unit sets `UMask=0077`. No PostgreSQL comparison
  was run (none available in the measuring VM; the harness
  supports it).
- **Backend TLS**: native HTTPS (axum-server + rustls) with the
  original's certificate configuration keys; HTTP redirects to HTTPS
  when certificates are configured, and unreadable certificates fail
  startup instead of degrading silently.
- **Management frontend** (`frontend/`, Apache-2.0): one Dioxus
  codebase for web (wasm) and desktop, consuming the shared
  api-client crate. Resource screens for the full API surface,
  per-field editors for the loosely-typed collections (policies,
  IPsec peers, app identifications, VRRP groups, jobs, app store,
  invoices) that preserve unmodelled document fields verbatim across
  an edit, and the three management dashboards (network
  connectivity, world map, traffic PPS/BPS). The world map is a
  self-contained coordinate plot with no tile service and no bundled
  coastline dataset, and says so in the UI. The desktop build is
  compile-verified in CI; it has not been packaged or run as a
  desktop application. Mobile is deferred (FE-01).
- **API client** (`api-client/`, Apache-2.0): a hand-written Rust
  client with typed methods for all 155 golden-master operations
  (free-form bodies stay `serde_json::Value`, marked untyped-by-spec
  in `docs/api-client-coverage.md`).
- **Edge agent** (`edge/agent/`, AGPL-3.0-or-later): registration and
  the device channel, the translator from backend request sets to an
  edge plan, and the sync engine that is the single writer of edge
  configuration (diff apply with full-sync fallback, rollback to the
  previous applied configuration, VPP binary-API application, FRR
  vtysh application, zebra-rs YAML application with readback). The
  original agent's local Web UI (login/session, Home / Troubleshoot /
  Advanced, System Checker with safe-scope auto-fix, optional HTTPS
  in the backend's certificate scheme) and `fwagent` CLI parity are
  reproduced, as are the `configure` tree's router branches, live
  `cli` injection, daemon `-c`/`-d` configuration files with
  per-setting dispositions, and the diagnostics dump. The
  connection-recovery watchdog rolls back to the previous applied
  configuration through the sync engine; the original's
  netplan/autosense/reboot rungs have no equivalent and that
  deviation is recorded. Applications run in a hybrid form:
  host-resident for the monitorntop pattern (the agent manages
  lifecycle and tap wiring; PF_RING/ntopng are the host's), Docker
  containers for remotevpn-style add-ons. LTE/WiFi interfaces are
  delegated to the kernel by maintainer decision — the agent carries
  no modem tooling.
- **Selectable planes**: control plane FRR (vtysh) or zebra-rs
  (YANG-shaped YAML); data plane VPP+DPDK (default), VPP+AF_XDP,
  kernel FIB, or cradle-rs eBPF (which requires zebra-rs). The
  combination matrix and per-combination status are in
  `docs/compatibility.md`. Kernel-family rendering covers VXLAN and
  GRE+xfrm tunnels, IKEv2 through strongSwan, nftables NAT/firewall,
  and tc HTB QoS. On the VPP planes, QoS classification, DSCP
  marking and inbound policing are applied, while outbound
  hierarchical scheduling is counted and disclosed in plan notes
  rather than applied — upstream VPP has no HQoS equivalent, and
  re-porting it was examined and declined.
- **Multilink** (`edge/ml-core/` + `edge/vpp-plugin-multilink/`,
  AGPL-3.0-or-later): an open reimplementation of flexiWAN's closed
  fwabf plugin — SLA-threshold eligibility over per-service-class
  requirement profiles (defaults derived from ITU-T G.1010,
  replaceable at runtime), hysteresis, best-effort fallback, ICMP
  quality probing, an fwabf-compatible CLI and binary API. Two
  deliberate extensions beyond the original: IPv6 multilink (the
  original is IPv4-only) and per-policy quality-requirement
  overrides (the original's policy model carries no numeric
  thresholds). On the kernel plane the same policies steer at route
  level through agent-owned `ip rule`s and tables (load balancing is
  ECMP flow hashing, a disclosed semantic difference); on cradle
  there is no steering surface yet (ED-08). The plugin's control
  plane, CLI and binary-API round-trips are verified live against
  VPP 26.06 and the pinned 27.02 daily; packet-level behaviour under
  traffic is not (ML-01).
- **LAN-NAT 1:1 plugin** (`edge/vpp-plugin-lannat/`,
  AGPL-3.0-or-later): the fork-only `nat44_1to1_*` semantics
  reimplemented as reflexion's own VPP plugin, build- and
  load-verified against both pinned VPP trees; translation under
  real traffic is Phase 6.
- **Application identification**: the original's rule model
  (destination rules, categories, service classes 0–15, importance)
  implemented as a classification → DSCP-marking → QoS loop inside
  reflexion's own machinery, since the original's tagging depends on
  fork-VPP internals. FQDN rules and some `trafficId` references are
  counted and disclosed, not expanded.
- **Link monitors, Edge Loopback, network healing**: three
  half-built or marketing-named original features completed or
  scoped honestly — link-monitor definitions delivered to the device
  and reported in the fork's shapes; Edge Loopback rendered on every
  plane with the original's OSPF advertisement; healing as an
  opt-in, policy-driven agent-side engine over quality/link signals
  with cooldown, attempt limits and audit, repairs only through the
  sync engine.
- **Deployment scaffolding**: Edge Ansible for an Ubuntu 26.04 host
  (first live run on the maintainer's VirtualBox VM, 2026-12-05:
  pinned VPP and FRR installed and running, backend and agent
  registered and applying), management Ansible, and the aikonlee
  reference-environment Ansible. There is no installation media, no
  virtual-appliance image and no device upgrade mechanism yet
  (OP-07 – OP-09), and reflexion's own deployment target is
  undecided (OP-01).
- **Licensing layout**: component-wise licenses with one-line SPDX
  headers — Apache-2.0 for backend/frontend/api-client/ansible/docs,
  AGPL-3.0-or-later for agent/ml-core/VPP plugins — audited in
  `LICENSING.md`. Security reports are taken privately
  (`SECURITY.md`).
- **Documentation screenshots** (`docs/images/`): a twelve-screen
  capture set of the management frontend and the agent local UI at
  a consistent 1440×900 viewport, referenced from the user guide
  (EN+JA). Captured against a local demo stack with fictional data
  only; the guide states this where the images appear.
- **Release distribution** (`scripts/package-release.sh`,
  `.github/workflows/release.yml`): a `vX.Y.Z` tag builds and
  publishes two versioned tarballs — management (backend binary +
  frontend static bundle) and edge (agent binary), both
  `x86_64-unknown-linux-gnu` with a glibc 2.39 floor — plus
  `SHA256SUMS` and GitHub build-provenance attestations, as a
  GitHub Release whose notes are this file's section for the
  version. A `workflow_dispatch` dry run builds the same
  artifacts without publishing. The pipeline is verified locally
  end to end; it has not yet run on GitHub, and no release has
  been tagged. Installation media and virtual-appliance images
  remain open (OP-07, narrowed).
- **Baremetal edge target** (`ansible/edge/`, user guide
  section 2.3): `edge_target: baremetal` opt-in with
  management-interface protection checks that run before any
  install (the management interface must be designated,
  addressed, and absent from every WAN/LAN/AF_XDP/DPDK list;
  vfio noiommu refused without an explicit override), teardown
  unbinding DPDK NICs back to kernel drivers, and an install
  guide covering hardware, NIC planning, installer flow,
  serial console, first-boot verification and recovery.
  Verified by fixtures (refusals included); no baremetal run
  has happened yet (OP-08, narrowed to that validation).
- **Agent self-upgrade** (agent + backend + `ansible/edge/`,
  user guide section 5.4): an upgrade schedule carrying
  `version` + `sha256` queues the original's
  `upgrade-device-sw` job with the checksum pinned over the
  authenticated device channel (the trust anchor; the release
  host only supplies bytes). The agent downloads the edge
  tarball at the scheduled time (with jitter), refuses checksum
  mismatches and unforced downgrades, swaps the versioned
  install layout's `current` symlink, and the launcher that
  systemd starts it through health-gates the new binary on its
  backend reconnect — crash on startup or reconnect timeout
  rolls back to `previous` automatically. Attempts and outcomes
  are audited in `upgrade.json`, the local UI, and the stats
  reply. The agent/backend compatibility window (same minor
  freely, one minor apart during migration) is documented in
  `docs/compatibility.md`. Verified against a local fake
  release server (happy path, checksum and downgrade refusals,
  crash and timeout rollbacks, scheduling); no live device
  upgrade has run yet, and host-OS upgrade remains open
  (OP-09, narrowed).

### Fixed

- **Apply disclosure notes reach the apply response**
  (finding F81): plan notes now ride the agent sync
  report (`message.sync.notes`) on every convergence
  mode including no-op re-apply, the backend merges
  them after syncgen's counted degradations into
  `lastAppliedConfig.notes` (absent defaults to none,
  present-but-unparseable fails by name), and the
  frontend and local `configure` surface show them
  verbatim. Cradle firewall/LAN-NAT/masquerade/tunnel/
  QoS note wording is corrected to the tranche-35
  measurement (rendered but not enforced / fail-open /
  F79 disclosed limitation; masquerade alone
  disclosed-and-watched). Live re-verification is
  tranche 36.

- **Cradle bridge SVI addresses render into the
  zebra-rs document** (finding F74, open item ED-02):
  tranche 31 showed ND answering from the bridge
  address while SVI echo/ARP was 0/5 in both
  families — the SVI address existed only as a host
  command, absent from zebra-rs's view, so cradle's
  L2 stage derived no local entry and consumed SVI
  unicast before kernel local delivery. The bridge
  interface entry now also carries `ipv4/address`
  and (when present) `ipv6/address`, the shape the
  pinned zebra-rs 26.12.4 accepts and reads back
  exactly in a local probe. The host address
  commands stay as a second owner until a live
  tranche proves SVI traffic with the document
  address alone; datapath delivery is live-unproven
  and no item closes (open parents stay 21).

- **tc teardown removes clsact alongside ingress**
  (agent, open item ED-02; finding F69): the cradle
  punt filters install a clsact qdisc, but teardown
  deleted only root and ingress, and with clsact
  occupying the `ffff:` hook the ingress delete was
  refused by name, so every apply after the first
  cradle apply failed 502, restore and retract
  included (tranche 28). Teardown now attempts
  root, ingress and clsact, classifying the kind
  mismatch as idempotent only for the exact
  ingress/clsact delete shape. Live re-validation
  pending tranche 29. No item closes (open parents
  stay 21).
- **Cradle multicast/broadcast punt filters**
  (agent, open item ED-02; finding F68): cradle's
  eBPF datapath has no ND/multicast punt, so with a
  `::/0` in the forwarding FIB a neighbor
  solicitation to a solicited-node multicast address
  was forwarded toward the WAN nexthop and cold IPv6
  never started (tranche 27). The plan renders tc
  flower filters punting IPv6 multicast, IPv4
  multicast and broadcast to the kernel stack, but
  tranche 28 proved them ineffective in this shape:
  cradle TC is a tcx link attach running before
  clsact filters, so the flower never sees the NS
  (ordering, not match condition; `bpftool`
  confirmation pending tranche 29). F68 therefore
  remains open and the upstream datapath punt
  remains the proper fix. No item closes (open
  parents stay 21).
- **Cradle forwarding moves into the `fwd` VRF**
  (agent, open item ED-02; finding F66): cradle
  candidates lost to the management DHCP/RA default
  on admin distance in the default VRF and never
  reached the FIB (tranche 26). Forwarding
  interfaces, bridge SVIs, static/OSPF/BGP and the
  candidate/steering merges now render in the
  forwarding VRF; management stays in the default
  VRF. Apply verifies the VRF actually came up
  (`show vrf`), the learned-gateway observer also
  reads the VRF table, and AF-XDP-to-cradle switches
  detach leftover XDP programs. Per-VRF OSPF
  redistribute/cost and BGP RD/RT limits are noted,
  not silent. Live re-validation pending; no item
  closes (open parents stay 21).
- **DHCP suppresses only the IPv4 address, and a
  learned gateway needs connected coverage** (agent,
  open item ED-02; finding F67): a DHCP WAN lost its
  static addr6 on the static-to-DHCP switch, and a
  learned DHCP default with no connected route behind
  it won and blackholed on an unresolved adjacency
  (tranche 26). The static IPv6 address now renders
  on DHCP interfaces, and a learned gateway is
  withheld, with a named note, until a connected
  route covers its nexthop. Live re-validation
  pending; no item closes (open parents stay 21).
- **AF-XDP carrier exclusion resolves through the
  interface map** (agent, open item ED-02; finding
  F65): the default-route observer resolved carrier
  only through sysfs, so a candidate bridged by the
  explicit interface map fell back to the linux-cp
  tap and was never excluded on carrier down
  (tranche 26, about 33 s blackhole). It now shares
  the multilink carrier feed's resolution records
  (interface map and AF-XDP list forms). Live
  re-validation pending; no item closes (open
  parents stay 21).
- **Carrier exclusion and link-monitor demotion now
  actuate** (agent, open item ED-02; finding F61):
  in tranche 25 overlay changes (carrier down,
  monitor verdict, learned gateway) were recorded
  but never re-converged -- the sync engine's
  empty-diff Noop absorbed the re-convergence
  request, and the VPP-family carrier was read from
  the linux-cp tap, whose carrier does not follow
  the link, so a carrier-down WAN blackholed
  traffic for about 19-21 s. A dedicated runtime
  re-convergence path now converges the candidates
  from the applied plan under the target lock
  (single writer; failure escalates to the ordinary
  full sync), and carrier is read from the physical
  netdev. Live re-validation pending tranche 26;
  no item closes (open parents stay 21).
- **First kernel apply no longer fails on the
  not-yet-created forwarding table 199** (agent,
  open item ED-02; finding F62): the absent-table
  read that failed tranche 25's first kernel apply
  with 502 is now the empty state, through the
  classifier shared with the multilink band table;
  other read failures still fail by name. Live
  re-validation pending tranche 26, from the absent
  state (a flush does not remove the table; reboot
  or explicit deletion recreates the condition).
- **zebra-rs readback uses the native YAML form,
  rejected documents fail by name, pin moves to
  26.12.4** (agent, ansible, open item ED-02;
  finding F63): the tranche-25 cradle failure was
  not a version difference -- `vtyctl vtysh -c show
  running-config` answers CLI brace syntax in both
  zebra-rs 26.12.1 and 26.12.4 (probed on both), so
  the YAML line verification could never pass; both
  zebra writers now read back `show running-config
  yaml`. An `error reply:` apply result now fails
  the apply by name instead of passing on vtyctl's
  exit code 0. BGP redistribution renders
  `connected` in place of the rejected `kernel`
  source, so kernel routes are not redistributed
  as in the FRR form (stated limitation). The
  Ansible pin moves to zebra-rs 26.12.4 (26.12.1
  left the apt index) with a direct-.deb fallback
  under the same URI, SHA256 verification and an
  apt hold. Live re-validation pending tranche 26;
  no item closes (open parents stay 21).
- **First kernel multilink apply no longer fails on
  the not-yet-created steering table, and kernel
  load-balancing renders a valid ECMP route** (agent,
  open item ED-02; findings F58/F59): in Phase 6
  tranche 23 the first kernel multilink apply
  answered 502 because the agent read its band table
  with `ip route show table 200` before the
  `replace` that creates it, and iproute2 fails that
  read on an absent table (`Error: ipv4: FIB table
  does not exist.`, exit 2, probed locally on
  iproute2 6.1.0 for both families) instead of
  dumping it empty; that one failure is now read as
  the empty state for the agent's own band table,
  while any other read failure still fails the
  apply. The load-balancing (ECMP) form also trailed
  `table 200` after the `nexthop` sections, which
  iproute2 rejects (`"nexthop" or end of line is
  expected instead of "table"`); `table` is part of
  the NODE_SPEC and now follows the prefix in every
  shape (single hop, ECMP, blackhole). Unit-verified
  with a fake kernel modelling both iproute2
  behaviours; live re-verification is pending.
- **First apply after a VPP restart syncs linux-cp tap
  addresses after creating the pairs** (agent, open
  item ED-02; finding F56, mechanism corrected):
  tranche 23 disproved patch 175's reading -- both
  in-apply FRR re-asserts fired and the static routes
  still never reached the VPP FIB (502, configVersion
  unchanged), so re-asserting FRR was never the
  convergence trigger, and its claim that the tap
  address/connected route was already in the kernel
  was wrong (interface-bound routes skip the route
  pre-flight's resolution check, so nothing had proved
  it). The tranche 21/22 VPP journals prove the real
  mechanism: the head-of-apply `lcp lcp-sync on`
  re-assert (F21) runs before any linux-cp pair exists
  on the first apply after a restart, and pair
  creation alone does not sync the VPP interfaces'
  addresses onto the taps -- `pair create` appears
  with no `set_interface_addr` for the whole first
  apply, and the `sync_state`/`set_interface_addr`
  burst appears only at the next apply's head
  re-assert (watchdog restore / second apply),
  immediately before that apply converges. Until then
  the taps carry no connected route, the
  interface-bound statics stay inactive in zebra and
  out of the kernel, and linux-cp has nothing to copy
  into the FIB; negating and re-adding the FRR line
  cannot cure an inactive nexthop. The apply now
  re-asserts `lcp lcp-sync on` a second time, after
  the plan's CLI section has created the pairs and
  before the MTU converge and the routing apply,
  performing in the first apply exactly the sync the
  restore used to perform in the second. Patch 175's
  bounded in-readback FRR re-assert stays as the belt
  for a genuinely missed kernel route event.
  Unit-verified (re-assert order around `lcp create`
  on every VPP plane, kernel/cradle untouched); live
  re-verify pending the tranche 24 restart leg.
- **First apply after a VPP restart re-asserts missing
  static routes in FRR instead of failing on linux-cp
  sync** (agent, patch 175, open item ED-02; finding
  F56): in tranche 22 the restart-proximate first
  apply waited out the F53 preflight, applied FRR
  successfully (the tap address/connected route was
  already in the kernel), yet the static routes
  never reached the VPP FIB inside the 30 s readback
  budget, so the apply answered 502 with
  configVersion unchanged; the watchdog restore
  (started only after that apply released the
  transport, so no apply/watchdog race) and the
  second apply converged at once, proving
  re-assertion of the FRR configuration is the
  convergence trigger. Whether linux-cp missed the
  kernel route event amid the restart churn or the
  copy is slower than the budget is indistinguishable
  locally (no cap_net_admin/netns to probe linux-cp).
  The FIB readback now re-asserts still-missing
  routes itself -- negate and re-add the plan's FRR
  lines through the validated vtysh path at
  one-third and two-thirds of the budget, at most
  twice, logged by name -- and keeps polling; the
  fast path (routes present on the first poll) is
  unchanged. Still missing at budget end fails by
  name as before, now naming the re-assert attempts
  (F44/F56). Unit-verified (converges after
  re-assert, bounded attempts then named failure,
  no re-assert when present); live re-verify pending
  the tranche 23 restart leg.
- **Device job timeouts return to the original values**
  (backend, patch 171, open item ED-02; finding F55):
  every device-channel wait was a fixed invented 10 s,
  so the first apply after a VPP restart -- interface
  readiness preflight plus full reprogramming,
  converging in about 38 s in tranche 21 -- answered
  HTTP 502 `device did not respond in time` (2/2)
  while the agent converged anyway, and the applied
  configVersion never advanced. Waits are now
  classified explicitly: job-class messages
  (sync-device apply, token rotation, mutations, and
  any unrecognised raw message) use the original
  `jobTimeout` (180 s, env `JOB_TIMEOUT`), direct
  reads (statistics, info, routes, logs, BGP/LTE/WiFi
  status) use the original `directMessageTimeout`
  (15 s, env `DIRECT_MESSAGE_TIMEOUT`; packet traces
  allow their capture window plus a margin, capped at
  the job budget), certificate generation keeps its
  120 s precedent, and queued-work delivery attempts
  that fall back to the persistent queue keep their
  bounded 30 s. Both keys follow the existing
  configs.js-compatible configuration (JSON overlay
  or environment, sub-second values clamped to 1 s).
  The frontend/api-client set no fetch timeout, so
  nothing aborts earlier there; a reverse proxy in
  front can still cut a long apply first, as in the
  original deployment shape. Verified by
  classification and configuration unit tests; live
  re-verify (restart first-apply) pending tranche 22.

- **Deleting a still-referenced path label (or peer,
  link monitor, installed policy, application
  identification, or tunnelled device) is refused**
  (backend, patch 169, open item ED-02; finding F54):
  the generic delete removed any document, so deleting
  a path label that interfaces, tunnels or ML policies
  still named left a dangling reference and every later
  apply failed `pathlabel <id> not found` until the
  stored configuration was repaired by hand. Deletion
  is now refused with 400 while in use, in the
  original's wording for path labels (`Path label is
  used by N devices, N tunnels, N policies`, zero
  terms omitted; interfaces match by id or name, ML
  rule links by name or id, including the legacy
  `labels` key, flat and `{label}` forms), and a path
  label `type` change is refused the same way. The
  same-shape audit guards peers named by active
  tunnels, link monitors named by interfaces, ML /
  firewall / QoS policies installed in a device policy
  slot (`install*`; QoS also via interface
  `qosPolicy`), application identifications named by
  policy `trafficId`/`appId`, and devices named by
  active tunnels (single and bulk delete; bulk
  validates first and removes nothing when refused).
  Counts are organization-scoped. Where the original
  answers 500 for a refused deletion, reflexion
  deliberately answers 400 uniformly; a successful
  delete still answers 200. Operational consequence:
  cleanup order now matters -- remove the references
  first (unassign, deactivate/delete tunnels,
  uninstall policies), then delete; a teardown that
  deletes labels or policies before the devices and
  tunnels naming them is refused part-way. Verified
  by unit tests of the usage counters (every reference
  shape) and a contract test (refused by name, still
  exists, type change refused, bulk validate-first,
  deletes succeed after references are removed); live
  re-verify pending.
- **First apply after a VPP restart waits for the
  interfaces to exist** (agent, patch 168, open item
  ED-02; finding F53): the VPP binary-API socket
  answers before the startup-config exec creates the
  AF-XDP interfaces (a ~7s window measured against
  the pinned VPP), so a first apply/restore racing a
  VPP restart programmed against interfaces that did
  not exist yet -- the `set interface ...` lines
  silently no-opped as unknown-interface and
  `lcp create` hard-failed as unknown input behind a
  502. The agent now runs an interface-readiness
  pre-flight at the head of every VPP-plane apply,
  after the F18 link-up re-assert and before the F23
  attachment check: every non-kernel-owned physical
  interface the resulting plan names by a resolved
  VPP name (placeholder names excluded) must appear
  in a live `sw_interface_dump`, polled within a 30s
  budget at 500ms intervals (the F44 bounded-wait
  shape; each poll rides the F51 transparent
  reconnect, and a dump error is not-ready, not
  fatal). Waiting is logged once; exhausting the
  budget fails by name with nothing applied, listing
  the missing interfaces, the budget and the last
  dump error. Kernel/cradle plans, tunnel-only plans
  and kernel-owned devices never wait. Verified by
  scripted-dump agent tests (race converges, dump
  error then ready, never-appears named failure with
  nothing applied, no-wait shapes, F23 order); live
  re-verify pending.
- **Multilink link DPO no longer blackholes when the
  next hop resolves after link add** (fwabf plugin,
  patch 167, open item ED-02; finding F52, observed in
  tranche 20): the per-link forwarding DPO was a one-time
  `fib_path_list_contribute_forwarding` snapshot taken at
  link-add, with no FIB child registration, so its
  load-balance bucket next-node froze at whatever the
  resolution was then - `ip4-arp` while the gateway
  neighbour was unresolved, drop when the link was
  programmed before the interface had an address/up.
  Neighbour resolution completes the adjacency in place
  without touching the bucket, the agent never re-adds an
  unchanged link, and steered packets blackholed forever
  (`ip4-arp` "ARP requests resolved" +1 per packet, label
  hits moving, every show command healthy); only a link
  del + re-add healed it. The plugin now registers a
  `reflexion-fwabf-link` FIB node type, registers each
  link as a child of its path list
  (`fib_path_list_child_add`/`child_remove`), and the
  back-walk callback re-contributes the forwarding
  (`dpo_copy` + `dpo_stack_from_node`), swaps the shim
  table's (fwd, dpo_index, next_node) and unlocks the
  superseded DPO. The Rust side no longer caches the
  (dpo_index, next_node) pair at all: the data path reads
  the current pair through a shim getter per packet,
  under the plugin state lock it already holds for the
  frame. Verified against the pinned VPP
  27.02-rc0~975 with packet injection (pg interfaces):
  link added neighbour-unresolved then resolved egresses
  with the peer MAC with no re-add, link added before
  address/up egresses after, resolved priority/swap
  egress on the selected WAN, and a link del/re-add cycle
  stays clean (7/7). `shim.c` also compiles against the
  pinned 26.06 headers with every FIB/DPO symbol
  resolving in that tree's libvnet
  (`fib_node_register_new_type` is exported by both
  pinned versions); the in-tree plugin build remains
  27.02-only for the pre-existing vendored-crate reason
  the plugin README records, so no 26.06 plugin load is
  claimed. Live re-verify pending tranche 21. Remaining,
  recorded not implemented: carrier-down failover is a
  separate design decision - AF-XDP carrier is not
  propagated to VPP hardware link state, and priority
  order ignores link quality - so a link whose carrier
  drops is not yet failed over by this fix. No pass
  claimed, 21 parents unchanged.
- **First apply after a VPP restart no longer fails on
  the stale API socket** (agent, patch 165, open item
  ED-02; finding F51, observed in tranche 19): the
  binary-API client cached its socket across the
  restart, so the F23 recovery sequence (restart VPP,
  then apply) failed its first apply with
  `nat44_ed_plugin_enable_disable: Broken pipe` (HTTP
  502) and only the second apply, on a fresh
  connection, succeeded. A call, dump or
  plugin-presence probe that fails with a
  connection-class error (broken pipe, connection
  reset/aborted/refused, not connected, EOF) now drops
  the connection, reconnects once with a fresh
  handshake/message table, and re-sends once; the
  presence probe validates its cached table with a
  `control_ping` round trip so a plugin deployed with
  the restart no longer reads absent. Retval, protocol
  and timeout errors are never retried, and a failed
  retry surfaces named with both causes. Re-sending is
  safe by the convergence design (whole-plan re-apply,
  F17 already-in-desired-state classification,
  replace-style setters); in the restart case the new
  instance never saw the first attempt. The one
  residual is a connection drop without a restart
  after a create-style call landed, which can orphan
  one unattached ACL/classify object in VPP, recorded
  in the transport documentation. Same-shape audit:
  this client is the agent's only cached daemon socket
  (real target, fwabf transport, quality monitor,
  watchdog); FRR `vtysh`, zebra-rs/cradle `vtyctl`,
  strongSwan `swanctl`, NetworkManager `nmcli`, the
  `vppctl` CLI transport and host programming are
  per-call subprocesses, and the backend channel
  already reconnects with backoff. Verified by
  fake-socksvr tests (stale-socket call/dump/probe
  recovery, exactly one retry, named second failure,
  non-connection errors not retried); live re-verify
  pending: restart VPP under a running agent and see
  the first apply succeed. No pass claimed, 21 parents
  unchanged.
- **AF_XDP apply no longer reports success over a dead
  data plane** (agent, patch 160, open item ED-02;
  finding F23, maintainer decision 2026-12-21:
  detection only, no self-recovery): at the head of
  every AF_XDP-plane apply, each listed host netdev
  must carry an XDP program on its current instance
  (`ip -details link show dev <name>`); a netdev
  recreated under a running VPP -- whose AF_XDP
  socket stayed bound to the deleted instance, the
  tranche-4 shape -- now fails the apply by name,
  aggregated over every stale netdev, with nothing
  applied. The agent does not recreate interfaces or
  restart VPP; recovery stays with the operator /
  Ansible. The no-program output shape was measured
  locally (veth in a network namespace, iproute2
  6.1.0); live confirmation and capture of the real
  attached shape / program name are tranche-19 work,
  so presence -- not a pinned program identity -- is
  what is proven. DPDK and af-packet same-shape
  instances are recorded in the register, not fixed.
- **Multilink convergence no longer reports success
  against an empty fwabf plugin after a VPP restart**
  (agent, patch 159, open items ML-01/ED-02b; F19
  audit item (a), high severity, maintainer decision
  2026-12-21 option (i)): before diffing, convergence
  reconciles the recorded links/policies against the
  plugin's policy/label dumps (both families); on
  missing or mismatched objects it logs by name,
  tears down what the dump shows present, invalidates
  the recorded state (label IDs kept stable, policy-ID
  counter never rewound, recorded ACLs deliberately
  not deleted) and re-injects the desired state in
  full. A matching dump keeps applies idempotent
  no-ops, and a device without multilink still never
  touches the plugin. The same-shape audit also fixed
  the quality monitor's hysteresis-only feed — values
  are re-fed unconditionally every 60 probe ticks, so
  a plugin-side quality reset cannot leave a link
  reading perfect quality indefinitely — and recorded
  the cradle steering loop and application
  install-skip instances with severity in the design
  note (`docs/edge/phase5/phase5-multilink-dump-reconcile.md`).
  Verified by fake-transport tests with plugin dump
  semantics (simulated empty plugin, partial loss,
  unrecorded objects, idempotent matching dump,
  retraction after restart); live re-validation is
  pending tranche 19 with the P6-08b/c multilink
  traffic legs, no pass claimed, count stays 21
  parents.

- **TTL-1 control traffic to the WAN address is
  delivered locally on VPP planes** (plugin + agent,
  patch 154, Phase 6 tranche 17 finding F48): tranche
  17 reached BGP OpenSent and OSPF Exchange on AF-XDP
  (the F46 halves working), then the peer's BGP OPEN
  never arrived — bgpd sets IP_TTL 1 on the connected
  socket while the handshake rode the default TTL,
  and NAT44 out2in applies its transit TTL check
  before any session, static-mapping or
  identity-mapping arbitration, so every TTL-1 packet
  addressed to the WAN address (TCP/UDP/ICMP, SYN
  included; pinned-VPP probe matrix) died with ICMP
  time-exceeded, matching the live counter arithmetic
  (+2 hop-limit/blackholed across two OPEN
  retransmits). The `reflexion-local-control` node now
  also diverts a local-destined packet at TTL 1 to
  `ip4-lookup`, counted separately; TTL above 1 keeps
  NAT44 arbitration, and the probe shows session
  replies and static forwards at TTL 1 were never
  delivered either, so no arbitration outcome is
  taken away (such a packet now punts to the local
  stack instead of drawing the time-exceeded). The
  same probe caught the F46 node reading the buffer's
  `ip.fib_index` save_protocol union as a FIB index —
  harmless only while the value was the default FIB,
  a crash once TTL-1 TCP reached the node — now
  `vlib_buffer_get_ip4_fib_index`. Live re-validation
  is pending tranche 18 (P6-11b BGP Established); no
  pass is claimed and the open count stays 21 parents.
- **The saved interface MTU reaches the VPP interface
  and its linux-cp tap** (agent, patch 153, Phase 6
  tranche 17 finding F47): the `mtu` field crossed
  from the backend into the add-interface request but
  was consumed by nobody, so VPP interfaces and their
  taps kept VPP's 9000 default against a saved 1500,
  the next apply's linux-cp sync reset a manual tap
  correction back to 9000, and OSPF database-description
  packets advertising MTU 9000 were rejected by the
  1500 peer (adjacency stuck in Exchange/ExStart;
  a manual tap MTU of 1500 brought OSPF Full, routes
  in both the kernel and VPP FIBs, and ping through —
  mechanism proven live). The converter now renders
  the MTU (default 1500, present-but-invalid values
  fail by name) onto the VPP interface before
  `lcp create`, onto the kernel device on
  kernel-family planes, and onto the edge-loopback,
  kernel-owned (LTE/WiFi plain form) and explicit-MTU
  local-tap forms the same audit found; after the CLI
  section the agent sets the tap side explicitly and
  reads both sides back, failing the apply by name on
  a mismatch before routing starts, and an interface
  leaving the plan restores the 1500 default. The
  same patch closes two tranche-17 observations: the
  redistribution route-maps' access-lists now carry
  explicit `deny any` bodies when empty (P6-11d; bgpd
  no longer logs NO_MATCH warnings for a nonexistent
  list, and LAN NAT permit entries are never shadowed),
  and an empty packet trace answers the empty list
  instead of `["No packets in trace buffer"]`
  (P6-16a). Live re-validation is pending tranche 18;
  no pass is claimed and the open count stays 21
  parents.
- **Control-plane unicast to the WAN address is
  delivered locally on VPP planes** (agent + plugin,
  patch 151, Phase 6 tranche 16 finding F46): NAT44's
  out2in feature runs before `ip4-lookup`, so packets
  addressed to the WAN interface's own address (the
  NAT pool address) were treated as translation
  candidates, not local delivery -- BGP SYN-ACK and
  IKE/BFD UDP dropped as `nat44-ed-out2in-slowpath
  no translation`, and OSPF database-description
  packets (proto 89, TTL 1) were forwarded as transit
  and answered with ICMP time-exceeded, so on the
  AF-XDP plane BGP stuck in Connect and OSPF in
  ExStart while multicast hello and NAT-session ICMP
  passed. Every NAT WAN now carries an address-only
  NAT44 identity mapping for its own address (NAT44
  arbitrates session first, static mapping next,
  identity last, so LAN session replies and
  port-forwards still translate and inbound-initiated
  LAN traffic still drops) plus the plugin's new
  `reflexion-local-control` node, ordered before
  `nat-pre-out2in`, which diverts local-destined
  packets in protocols NAT44 cannot translate (OSPF,
  GRE, ESP) straight to `ip4-lookup` by FIB receive
  entry -- DHCP-learned WAN addresses included; a
  DHCP WAN gets a named note for the identity half,
  which needs the static address at render time.
  IKE was unaffected before because tunnels ride the
  VXLAN underlay, whose port already carries an
  identity mapping (F24). A plan with a NAT WAN now
  requires the updated plugin and fails preflight by
  name without it. Pinned-VPP probe (27.02, composite
  with the rebuilt plugin; smoke on both pins):
  control set delivered to local demux/punt, session
  and static-mapping precedence intact, LAN-inbound
  still dropped, retract restores the baseline drops,
  re-apply clean. The linux-cp tap hop to FRR is not
  probed locally (the plugin does not load in the
  sandbox); live re-validation is tranche 17
  (P6-11b), and no ED-02d/ED-14 leg passes on this
  patch.

- **Physical-interface OSPF designation and BGP
  send-community now render** (backend + agent,
  patch 150, Phase 6 tranche 16 findings G1/G2/G3):
  an interface's OSPF designation was converted by
  syncgen into `routing` objects plus an `ospf`
  passthrough that the agent's physical-interface
  translation never consumed, so no `network` line
  reached FRR and no adjacency formed from the
  interface designation alone (the `ospf.custom`
  workaround worked live). Syncgen now normalises
  every stored routing form (document string, name
  list, object list, `ospf` object, `bgp` flag) and
  the agent renders the designation on physical,
  kernel-owned and loopback interfaces on the kernel
  and VPP/AF-XDP FRR planes (`network <addr> area`
  plus per-interface cost/priority/network-type/
  timers; DHCP interfaces get `ip ospf area`) and as
  the zebra-rs area interface entry. BGP neighbor
  `sendCommunity` — a kind string in the stored
  shape, emitted by syncgen as a JSON bool the agent
  read as a string — silently rendered
  `no neighbor ... send-community all`; syncgen now
  emits the kind (`true` means `all`) and the agent
  accepts both forms, failing by name on an unknown
  kind. The same audit fixed sibling silent drops
  across the syncgen/agent boundary: interface
  `bandwidthMbps` and `dnsServers` never crossed,
  BGP global `custom` and OSPF global timers were
  dropped, neighbor IPs kept their stored prefix,
  zero timers/multi-hop rendered literally, and
  bool/string/number producer forms (string booleans,
  numeric strings, integral floats) fell back to
  defaults on both sides; present-but-unparseable
  routing fields now fail naming the field. G3: the
  LAN NAT redistribution route-map skeleton renders
  whenever BGP is configured, so the
  `redistribute static route-map
  flexiwan-redist-lan-nat-rm` reference is never
  dangling. Rendering and cross-boundary generation
  are test-verified; live re-validation is pending
  tranche 17, and no ED-02d/ED-14 leg passes on this
  patch.

- **Tunnel-mode ESP inner GRE no longer drops at
  the protected GRE** (agent, patch 147, Phase 6
  finding F45): with a tunnel-mode peer (strongSwan,
  or the kernel plane's xfrm), the ESP inner packet
  is the GRE packet itself, and VPP decrypt delivers
  it as received on the protected `gre<N>`; that
  interface is a bridge member with IP4 disabled, so
  the packet dropped at `ip4-not-enabled` (counted
  as `ip4-local` unknown protocol, decrypt count
  equal to drop count in tranche 14) before the GRE
  handler. A VPP peer negotiates transport-mode
  delivery, which is why the VPP-to-VPP mirror probe
  passed. The agent now renders
  `set interface unnumbered gre<N> use loop<M>`
  (borrowing the transport loopback's address) in
  both the PSK static-SA and IKEv2 tunnel
  constructions, enabling IP4 on the protected GRE;
  retraction needs no line of its own (the GRE
  delete subsumes it, probe-verified). Local
  pinned-VPP probe (27.02): VXLAN-wrapped
  tunnel-mode ESP inner GRE delivered to the LAN,
  outbound encryption, transport-loopback ARP/IKE
  unaffected, VPP-to-VPP mirror still passing; the
  CLI form, idempotent re-apply and delete
  subsumption were probed on both pins
  (26.06/27.02). Live re-validation is tranche 15;
  P6-13e stays FAIL until then, no pass recorded.
- **Apply rides out an FRR watchdog restart instead
  of half-installing** (agent, patch 145, Phase 6
  tranche-13 finding F44): tranche 13's IKEv2 tunnel
  apply landed while systemd restarted a
  watchdog-killed FRR (the distro unit's 1-minute
  watchdog; this deployment sets no watchdog value),
  vtysh answered `failed to connect to any daemons`,
  and the apply 502'd with the VPP tunnel already
  installed and the DIA route still in place; after
  the restart the linux-cp routes also stayed out of
  the VPP FIB through one successful apply and
  returned only by the second. The agent now proves
  FRR answers before mutating anything (a zebra read
  through the same vtysh connect path), retries that
  exact unavailable outcome — and only that outcome —
  on the pre-flight, retract, apply and write
  invocations within a bounded budget covering the
  watchdog period plus a restart, and fails by name
  with nothing applied if the budget exhausts. After
  the FRR apply it reads the VPP FIB back: every
  static route in the plan must appear as a resolved
  entry within a bounded wait, or the apply fails by
  name and the next sync re-asserts the full FRR
  configuration. The 13e tunnel-traffic failure is
  recorded as a separate finding F45 (SA up, ESP
  counters rising, decrypted packets dropping at
  gre0); the agent's tunnel shape, NAT44/VXLAN form
  and AF-XDP offset placement all pass a local
  pinned-VPP mirror probe, so no speculative fix is
  included — tranche 14 carries the diagnostic
  capture list. Live re-validation is tranche 14;
  P6-13e stays FAIL, no pass recorded.
- **AF-XDP QoS no longer blackholes NAT44 session
  creation** (reflexion-lannat plugin, patch 144,
  Phase 6 tranche-13 finding F43): tranche 13
  confirmed the DSCP-mark rules install and the
  marked counter rises, yet enabling QoS stopped
  all traffic (SYN retransmits only, ping 100%
  loss, NAT44 `non-SYN packet try to create
  session` / `unsupported ICMP type` rising).
  Mechanism, probe-proven on the pinned 27.02:
  `ip4-sv-reassembly-feature` caches L4 ports,
  protocol and TCP flags / ICMP type in the buffer
  opaque (`ip.reass`) for NAT44 and is constrained
  to run before `ip4-policer-classify`, which then
  writes the classify entry's `opaque_index`
  (~0 as programmed) and hash over the tail of
  that cache, so the cached protocol and
  flags/type read back as 0xff and the NAT44
  slowpath rejects every new session. Before the
  mark node existed the arc happened to order
  policer-classify after `nat-pre-in2out`;
  registering the node flipped that unconstrained
  order. The mark node is now pinned before
  `nat-pre-in2out` / `nat-pre-out2in` and
  recomputes the clobbered cache fields from the
  packet at its current data before NAT44 reads
  them. Probe at AF-XDP placement (packet 256
  bytes past `b->data`, combined classify chain +
  policer + mark + NAT44): SYN and ICMP echo pass
  NAT44 both directions, EF/AF11 marking on the
  wire with ECN preserved and valid checksum,
  normal placement likewise, retract/re-apply
  clean; plugin builds, loads and smoke-passes
  against both pinned trees (26.06, 27.02; the
  cache bit layout differs between them and the
  Makefile probes the tree header). Classify
  attached without the mark node still exposes
  the upstream opaque conflict — the agent always
  pairs the two. Live re-validation is tranche
  14; P6-07b stays FAIL, no pass recorded.
- **AF-XDP QoS DSCP marking writes at the packet, not
  the buffer start** (agent + reflexion-lannat plugin,
  patch 141, Phase 6 tranche-12 finding F41): tranche
  12 confirmed patch 139's 256-byte offset derivation
  live (hits only on the skip-17 tables, inbound
  policing distinction working, mark policer conform
  counters increasing), yet DSCP never reached the
  wire (tos 0x0 both flows, mid-flow included). The
  policer-classify mark-and-transmit write is
  anchored at `b->data + 15`, ignoring
  `current_data` — pinned-27.02 disassembly (ethertype
  check at `b->data + 12`, TOS write at `b->data +
  15`, ECN preserved, checksum recomputed there) and
  probe (a packet simulated at `b->data + 256` had
  its headroom TOS byte marked EF while the
  classified packet's TOS stayed 0) — so on AF-XDP
  the mark lands in the UMEM headroom. Classification
  and policing stay with policer-classify, its
  actions reduced to transmit/drop (the only
  mark-action users were the application-
  identification marker/threshold policers; the QoS
  family's policers never marked), and a new
  `reflexion-dscp-mark` node in the existing
  reflexion-lannat plugin, ordered after
  `ip4-policer-classify` and before
  `reflexion-lannat` on the ip4-unicast arc,
  re-matches the same application rules at the
  packet's current data and writes the DSCP there
  (ECN preserved, checksum recomputed), so a packet
  the threshold policer dropped is never marked and
  survivors are, whatever placement the input driver
  used. The agent converges the node's per-interface
  rule lists from the plugin dump with readback
  verification, clears stale interfaces, and the
  plugin preflight now requires the mark node for
  application-identification plans (an older plugin
  build fails by name before anything is applied).
  Probe-verified on the pinned 27.02 with a
  current-data-advancing probe node simulating the
  AF-XDP placement: offset and normal packets both
  directions leave with EF (tos 0xb8, 0xbb with ECN
  set, checksum valid), threshold policing still
  drops over-rate traffic (16 of 100 conform at the
  probe rate), and retracting the rules restores
  tos 0x0/0x3; the plugin builds against both pinned
  trees (26.06 and 27.02). Live re-validation is
  tranche 13; P6-07b stays FAIL until then, no
  sub-entry pass is recorded. The VLAN-tagged form
  still misses both classify windows (F34
  limitation, unchanged — the mark node itself is
  placement- and tag-independent, but classification
  and policing are not).
- **VPP ESP has a synchronous crypto engine; IKEv2
  profile residue converges away** (Edge Ansible +
  agent, patch 142, Phase 6 tranche-12 finding F42):
  P6-13e negotiated and installed its CHILD SA, then
  dropped every ESP packet with "crypto engine
  error" — the pinned package set omitted
  `vpp-crypto-engines`, so only the async
  `sw_scheduler` engine registered and IPSec async
  mode was off. The package (openssl/native/ipsecmb
  engines, pinned and held like the rest of the set)
  is now installed on every VPP plane, a changed
  install restarts VPP, and the playbook verifies a
  synchronous engine registered before declaring
  convergence. Pinned-VPP probe: the engines
  register by default when the package is present —
  no startup.conf stanza, no worker threads and
  async mode off still encrypt (packet-generator ESP
  through GRE tunnel-protect: 4/4 crypto-engine-error
  drops without the package, clean encrypt with it,
  main core only), so worker sizing stays a
  performance choice. The agent additionally refuses
  an ESP-carrying plan (IKEv2 or static SA) by name
  when no synchronous engine is registered, before
  programming anything. The tranche-12 profile
  residue (`tunnel_1` and its SAs survived the
  tunnel deletion applies) is converged on every
  apply: agent-owned `tunnel_<id>` profiles the
  resulting plan no longer names are deleted from
  the `ikev2_profile_dump` readback (names only, the
  auth data in the rows is never read) and the
  delete is verified by re-reading the list; the
  pinned VPP deletes a profile with SAs up (retval
  0, probe-measured), so a delete that does not take
  now fails the apply by name. Code-fixed, live
  re-validation pending tranche 13; P6-13e stays
  FAIL until then, no sub-entry pass is recorded.
- **AF-XDP QoS classification windows cover the
  driver's packet offset** (agent, patch 139, Phase 6
  tranche-11 finding F36 mechanism 2): P6-07b failed
  again with the binding readback correct and
  `ip4-policer-classify` processing packets, yet
  hits 0 — refuting the stale-binding mechanism
  patch 135 fixed. The node hashes from `b->data`,
  ignoring the packet's current-data offset
  (disassembly of the pinned 27.02 policer-classify
  node and `vnet_classify_hash_packet`), and AF-XDP
  leaves the Ethernet header 256 bytes past
  `b->data`: the plugin registers its UMEM with
  `frame_headroom` 256 (`sizeof(vlib_buffer_t)`,
  disassembly-measured) and the kernel adds
  `XDP_PACKET_HEADROOM` (256) on top, so the packet
  lands at buffer+512 against `b->data` at
  buffer+256 (the input node records
  `current_data` 256, which only the
  `b->data`-anchored classify window misses). Every
  classify table now exists in both windows —
  `skip_n_vectors` 1 (packet at `b->data`:
  packet-generator, af-packet) and 17 (AF-XDP
  offset) — chained with identical sessions
  pointing at the same policers, so no plane or
  interface-type keying decides which window a
  packet needs and the DPDK and ED-18a hybrid
  planes keep their existing first window. The
  VLAN-tagged form (+4 bytes, F34) still misses
  both windows, the recorded limitation.
  Probe-verified on the pinned VPP with simulated
  offset packets (skip-1-only misses, skip-17 hits,
  the dual chain hits both placements, both
  directions, EF marking); the 256-byte value is
  derived from the pinned constants, so live
  re-validation is tranche 12, which must confirm
  the offset on the real AF-XDP path. P6-07b stays
  FAIL until then, no sub-entry pass is recorded.
- **VPP IKEv2 proposals render in the pinned syntax
  with explicit key size; partial profiles no longer
  outlive their tunnel; the PSK stays out of errors
  and captures** (agent, patch 138, Phase 6
  tranche-11 finding F39): P6-13e failed apply on
  `ike-proposal crypto aes-cbc dh modp-2048` after
  the profile had been created, and the profile
  survived the tunnel's retraction. The whole VPP
  IKEv2 surface was audited against the pinned VPP
  27.02 (CLI help plus binary-API probes:
  create/set/repeat/delete/re-delete per setting).
  Proposals now render as the pinned CLI form
  (`ike-crypto-alg aes-cbc 256 ike-integ-alg
  hmac-sha2-256-128 ike-dh modp-2048`, ESP likewise)
  with the key size derived from the spec field, the
  cipher name (`aes256`, `aes-cbc-256`), or the
  table default — the old rendering dropped it, so a
  modelled AES-256 proposed AES-128 — and the
  modelled identification types are carried instead
  of inferred from the value. The IKE transforms'
  PRF is now the pinned CLI's constant
  `hmac-sha2-256` (dump-readback measured); it
  previously copied the integrity ID, which for
  `hmac-sha2-256-128` is not a PRF transform.
  Proposal validation mirrors the CLI's
  cipher/integrity discipline at render and
  preflight time (the binary API accepts any
  transform IDs), a section failure deletes profiles
  that run created, and retraction deletes a profile
  named by any retracted IKEv2 line even when its
  add line is absent. Secret values are masked in
  plan-line/command errors, op debug output, and
  diagnostic probe captures (`show ikev2 profile`
  prints the PSK in plaintext on the pinned build).
  Live re-validation is tranche 12; ED-02a.2 stays
  partial, no sub-entry pass is recorded.
- **strongSwan opt-in installs on Ubuntu 26.04**
  (Edge Ansible, patch 137, Phase 6 tranche-11
  finding F38): the `edge_strongswan` default
  package set carried `strongswan-charon` alongside
  `charon-systemd`, which Conflicts with it on
  26.04, so the first live run could not resolve
  apt at all. The default is now
  `strongswan-swanctl` + `charon-systemd` — the set
  the tranche-11 run installed and ran with after a
  lab-side override. Live re-validation of the
  default itself is tranche 12; no negotiation pass
  is claimed.
- **Backend-generated IKEv2 tunnels apply on the
  kernel plane** (agent, patch 137, Phase 6
  tranche-11 finding F40): syncgen emits the
  original backend's `integ-alg` field in the
  ike/esp proposal specs (the static-IPsec SA
  objects are the `integr-alg` ones), but the
  agent's swanctl renderer — and the VPP proposal
  rendering — read only `integr-alg`, so P6-13a
  failed apply by name. Both renderings now read
  the canonical `integ-alg` and keep accepting the
  legacy spelling for saved documents. The same
  audit found the traffic-selector ports: the
  stored peer model carries them as strings and
  syncgen passes them through, while the agent read
  JSON numbers only and silently widened every
  selector to the full range; both TS renderings
  now accept the string form. A backend
  cross-boundary test feeds a generated peer IKEv2
  document through the agent translator. Live
  re-validation is tranche 12; ED-02a.1 stays
  partial, no sub-entry pass is recorded.
- **AF-XDP QoS classification attach is readback-
  verified and stale-proof** (agent, patch 135,
  Phase 6 tranche-10 finding F36): P6-07b failed
  again with classify hits 0 on every table. The
  tranche-10 diagnosis (only source-form sessions)
  was wrong — truncated evidence hid the
  destination-form tables; both forms exist and the
  exact desired state hits both directions on the
  pinned VPP with NAT44. Probe-measured mechanism:
  attaching a policer-classify table over an
  existing binding is silently ignored by VPP
  (retval 0, old binding kept, hits stay on the old
  table), and detach only works with the old head
  as its argument (-65 otherwise). An agent restart
  with VPP persisted therefore left classification
  pointing at a stale table while apply returned
  success. The agent now reads the binding back
  (`show classify policer type ip4` via
  `cli_inband` — `classify_table_by_interface`
  reports the wrong namespace and
  `policer_classify_dump` is broken on the pinned
  build, both probe-measured), detaches any stale
  head, attaches, and verifies by readback, failing
  the apply by name if the binding did not take;
  an unchanged desired state also verifies its
  bindings before early-returning. Whether the
  AF-XDP path additionally shifts the packet from
  the buffer start the classify node anchors on is
  not excluded; tranche 11 captures the binding and
  a packet trace. P6-07b stays FAIL until then, no
  sub-entry pass is recorded.
- **QoS numeric fields are no longer silently
  replaced by defaults** (agent, patch 135, Phase 6
  tranche-10 finding F37): the backend's
  `convert_qos` emits percents and weights as JSON
  floats (`20.0`), which the agent read with
  `Value::as_u64`, so every configured value fell
  back to the defaults — tranche 10's kernel colour
  ladder ran at the 65/80 defaults instead of the
  policy's 20/50 (the reverse low-importance policer
  showed no distinction), HTB classes rendered at
  full rate instead of the realtime limit, and the
  VPP threshold policers took the default percents.
  QoS numeric reads now accept integral floats (and
  round fractional ones) alongside integers, on both
  the VPP and kernel renderings. Verified by agent
  tests rendering the syncgen float shape; live
  re-validation is tranche 11, no sub-entry pass is
  recorded.

- **LAN NAT advertisement no longer blackholes its
  own mapped prefixes, and inbound initiation passes
  NAT44** (agent, patch 133, Phase 6 tranche-9
  finding F33 parts (a) and (b); the retract half
  was patch 130): the mapped-prefix FRR static
  pointed at `Null0`, which linux-cp synced into
  the VPP FIB as a drop path overriding the LAN NAT
  loopback receive route (P6-06b: both directions
  100% loss), and with the blackhole removed by
  hand inbound initiation still died in NAT44
  out2in (`no translation`) for want of an identity
  mapping. The original agent could use `Null0`
  because it had no linux-cp; its 1:1 actions were
  also NAT44's own, so out2in knew the mappings.
  The static now points at a dedicated host dummy
  device (`ip route <prefix> fw-lannat0`, created
  by host commands before the FRR section and
  retracted after its negation): the prefix stays
  in the FRR RIB for the existing ACL/route-map
  redistribution, while a device with no linux-cp
  pair gives linux-cp nothing to sync through, so
  the receive route stays the only FIB path. Each
  mapped address also gets an address-only NAT44
  identity mapping (flags 8, all protocols/ports)
  whenever a WAN carries the out feature; a mapped
  prefix wider than /24 is refused by name instead
  of silently leaving inbound initiation broken.
  Verified by a combined probe on the extracted
  pinned VPP 27.02 (lannat plugin, rx route, NAT44
  in/out and pool, identity mapping, packet
  injection): inbound UDP/ICMP initiation and
  outbound both pass with the mapped source intact,
  re-add answers -81 and re-delete -6, and retract
  restores the pre-rule behaviour; the by-interface
  identity shape with the address filled in was
  measured inert, which is why the encoding is the
  address-only form. The FRR/linux-cp half cannot
  be probed locally (the extracted linux_cp plugin
  does not load here, libnl missing), so whether
  FRR installs the dummy-device static and
  linux-cp leaves it out of the FIB is tranche-10
  live re-validation, together with the F26 arc
  re-attach check P6-06b never reached; P6-06b
  stays FAIL until then, no sub-entry pass is
  recorded.
- **AF-XDP QoS classification now matches packets**
  (agent, patch 132, Phase 6 tranche-9 finding
  F34): apply succeeded and the policer/classify
  state was created with the feature on both arcs,
  but classify hits stayed 0, so no DSCP marking
  and no inbound policing ever engaged (P6-07b).
  The classify tables were built with
  `skip_n_vectors = 0` and a mask layout anchored
  at the IPv4 header start, but the classify window
  is anchored at the packet start: probe-measured
  on the pinned VPP 27.02 with packet-generator
  injection, the agent's exact tables forwarded
  both directions with hits 0 and DSCP 0, corrected
  IPv4-header offsets also missed, and the
  canonical `l3 ip4` form — skip one vector (the
  Ethernet header plus the first two IPv4 bytes),
  protocol at window offset 7, source address at
  10, destination address at 14, ports at 18/20,
  session match spanning the skipped vector (48
  bytes; 32 is rejected -7) — hit 10/10 in both
  directions and marked EF. The egress
  `ip4-qos-mark` does not clobber the policer's
  DSCP in this configuration (no `qos_record`, so
  no recorded bits to rewrite from; probe-verified
  with an egress map that would have rewritten to
  CS1). A VLAN-tagged attach interface shifts the
  window four bytes and still does not match; the
  tables are shared per scope, so tagged
  interfaces remain a known limitation. Verified by
  the pinned-VPP probe and agent encoding/layout
  tests including the tranche-9 rule shape byte for
  byte; live re-validation is tranche 10 and
  P6-07b stays FAIL until then, no sub-entry pass
  is recorded.
- **Kernel QoS DSCP marking no longer corrupts the
  IP header checksum** (agent, patch 131, Phase 6
  tranche-9 finding F35): the tc classification
  filters rendered the DSCP assertion as
  `pedit ex munge ip dsfield set <codepoint> retain
  0x3`, but in tc-pedit(8) semantics `retain` names
  the dsfield bits the set value writes, so the
  action rewrote only the ECN bits (EF 46 and AF11
  10 both installed `val 00020000 mask fffcffff`)
  and left the IP header checksum stale by exactly
  the ECN delta (tranche 9 P6-07c: wire tos 0xb8 ->
  0xba, bad cksum 0x4e83 -> 0x4e81, classified TCP
  blackholed while unclassified ping passed and
  qos-off recovered). The assertion now renders
  the tc-pedit(8) DSCP form, `set <codepoint << 2>
  retain 0xfc`, chained with `pipe action csum
  ip4h` so the header checksum is recalculated
  after the edit; ECN bits are preserved. This is
  a product defect, not a capture/offload artifact:
  the checksum error equals the +2 TOS delta
  exactly, with no pseudo-header component.
  Verified by agent rendering tests (golden tc
  lines plus a simulation of the rendered pedit
  over every matched dsfield value, asserting the
  identity edit and the csum chain); the local
  kernel lacks the tc modules for a netns
  reproduction, so live re-validation is tranche
  10 and P6-07c stays FAIL until then, no
  sub-entry pass is recorded.
- **FRR retraction no longer wedges apply** (agent,
  patch 130, Phase 6 tranche-9 finding F33, retract
  half only): retracting the LAN NAT advertisement
  negated each FRR line in its own vtysh invocation,
  so block children (`no match ip address
  flexiwan-redist-lan-nat-acl` under the route-map,
  `no redistribute static route-map
  flexiwan-redist-lan-nat-rm` under `router ospf`)
  validated without their enclosing block, failed as
  unknown commands, and every subsequent apply
  returned 502 until a manual vtysh session and an
  agent restart; the access-list entry also ran while
  the route-map still matched it. The `frr_config`
  diff now keys entries by their enclosing headers,
  so a changed child carries its block context on
  both the apply and retract sides (including
  address-family grandchildren under `router bgp`),
  retraction runs each block as one validated vtysh
  invocation in reverse render order — references
  before referents for every sibling form
  (redistribution before route-map match before
  access-list, prefix-list after its route-map,
  address-family deactivation before neighbor
  definitions, router before interface) — a route-map
  block the resulting plan drops is deleted whole
  instead of leaving an empty permit entry, and an
  absent-state answer on retraction (the observed
  unknown-command validation shape, `% Network not
  in table`, and sibling spellings) is a named skip,
  never a wedge; the apply side stays loud. The
  advertisement design itself is unchanged: the
  Null0 route syncing through linux-cp as a FIB drop
  and NAT44 out2in dropping inbound initiation
  without an identity mapping (F33 (a)/(b)) remain
  open for the design step. Verified by agent unit
  tests against a context-faithful vtysh fake using
  the exact tranche-9 lines (apply, retract,
  apply-after-retract, second apply, delta
  child-only retract, retract-when-absent); live
  re-validation is tranche 10, no sub-entry pass is
  recorded.
- **Interface-map keys without the `pci:` prefix are
  no longer silently inert** (agent, patch 129, Phase 6
  tranche-9 finding F32): `REFLEXION_INTERFACE_MAP`
  keys were stored verbatim, so a bare PCI address
  (`0000:00:08.00=p6-wan-a`, the sysfs spelling) seeded
  a name-book record no `pci:0000:00:08.00` lookup
  could hit; the mapping did nothing until apply
  rendered a placeholder name and failed elsewhere
  (tranche 9: `lcp create pci-0000-00-08-00 ...`
  unknown input, HTTP 502). Earlier tranches were
  masked by pre-existing `pci:` records until the F29
  residue drop removed them. Keys are now normalized
  to lookup form at parse time — bare PCI gains the
  `pci:` prefix, PCI hex is lowercased, a one-digit
  function is zero-padded, a VLAN key's PCI tail
  (bare or prefixed) and a bare USB path normalize
  the same way — with a warning log naming the
  written and normalized forms, so existing
  hand-written maps keep working. A key with no
  lookup form (not PCI / VLAN-over-PCI / USB), a
  whitespace-bearing name, or a duplicate key after
  normalization fails startup loudly instead of
  seeding an inert record; seeding a
  programmatically built map normalizes and refuses
  the same way, and a mapping naming the management
  interface is still refused. Verified by agent unit
  tests (bare key resolves, documented form
  unchanged, sibling spellings, loud refusal,
  management refusal); live re-validation is
  tranche 10, no sub-entry pass is recorded.
- **Plane-switch retraction no longer wedges apply**
  (agent, patch 127, Phase 6 tranche-8 finding F29):
  switching AF-XDP to kernel wedged the first kernel
  apply — the Edge Ansible had already stopped VPP
  (ED-09b), but retraction of the displaced AF-XDP
  plan still called the VPP API and CLI (connection
  refused), a manually restarted VPP had none of the
  old interfaces (`lcp delete` unknown input), and
  name-book VPP names (`p6-wan-a/1`) resolved as
  kernel netdevs; recovery needed manual
  `applied.json` / name-book surgery. Retraction now
  tolerates the absent old plane in every switch
  direction: a resulting plan that runs no VPP never
  retracts through the VPP API/CLI (named skip in the
  journal; the state died with the stopped process),
  FRR lines are not negated into a stopped FRR on a
  zebra-rs plan and the zebra-rs document is not
  applied on an FRR plan (persisted files re-converge
  when the plane is selected again), and on a VPP
  plan a retraction that finds VPP unreachable is a
  named skip while the apply side still fails loudly.
  Objects whose interface is already gone (VPP variant
  switches rename every interface) classify as
  absent, including the LAN-NAT receive route whose
  `via rx-ip4` delete parse-errors against a gone
  loopback on the pinned VPP (probe-verified).
  Leaving the kernel plane retracts the multilink
  steering `ip rule` band and tables, and name-book
  records are validated against the new plane's
  evidence (host inventory / explicit map on
  kernel-family planes, the live dump on VPP planes)
  so residue names drop instead of resolving. Live
  re-validation is tranche 9 (AF-XDP to kernel and
  back without cleanup); no sub-entry pass is
  recorded.

- **LAN-NAT 1:1 saved rule unified across data
  planes** (agent + backend, patch 126, Phase 6
  tranche-8 finding F30): one stored rule could not
  serve both planes. The kernel renderer used
  `source.interface` as the postrouting `oifname`, so
  a canonical rule's SNAT was bound to the LAN egress
  and never matched (outbound fell through to the
  masquerade, inbound initiation to the mapped prefix
  was 100% loss), and inbound needed a stored inverse
  destination pair that pins the VPP plugin's return
  match and breaks inbound initiation there. The
  saved shape is now the original's on every plane:
  source `{interface, match, action}` (ingress LAN
  interface, inside prefix, mapped prefix) with an
  optional destination pair that is an additional
  forward DNAT, never the return pair — the return
  translation is derived. The kernel and cradle
  renderings derive it as nftables SNAT (no egress
  bind, ahead of the general masquerade) plus
  prerouting DNAT of the mapped prefix, with the
  destination pair rendered as the forward DNAT on
  the ingress interface and the return pair pinned to
  the destination action, mirroring the plugin. The
  VPP rendering and the patch-124 advertisement are
  unchanged. Stored pre-F30 kernel-workaround rules
  (WAN egress in `source.interface`, inverse
  destination pair, or the SNAT-only form) are
  migrated on read in the agent, with the ingress
  inferred as the set's single LAN interface when
  there is exactly one and the migration noted in the
  plan; a rule on a known LAN interface always keeps
  the original semantics. Backend sync generation no
  longer requires the destination half (the original
  omits it). Live re-validation of P6-06b/c is
  tranche 9, with the same stored rule on both
  planes; no sub-entry pass is recorded.

- **Feature-arc re-attach duplication closed out**
  (lannat + multilink plugins, patch 125, Phase 6
  finding F26): patch 124 already made the lannat
  plugin track its per-interface feature enable
  (transitions only, empty attach detaches); this
  patch verifies that build loads and keeps exactly
  one arc entry through repeated re-attach, empty
  attach, detach and re-detach on both pinned VPP
  trees (26.06 and 27.02 — 26.06 had not been
  probe-verified with the tracking change). The
  agent side needed no change: LAN-NAT convergence
  diffs against the plugin's own dumps and keeps no
  state of its own, so a VPP restart converges as a
  fresh set + attach against a plugin whose tracking
  starts disabled (now pinned by a unit test). The
  multilink (fwabf) plugin already tracked
  transitions per interface and family, but recorded
  attach/detach/policy-delete state before toggling
  the feature, so a failed toggle was unrecoverable
  by retry (a repeated attach answered success with
  the feature never enabled; a repeated detach or
  policy delete answered "not attached" / "no such
  policy" with the feature left enabled). The
  toggles now run before the state is recorded, so
  a failure leaves the prior state intact and the
  retry re-attempts the toggle. No sub-entry pass
  is recorded; live re-validation rides tranche 9
  with P6-06b.

- **LAN-NAT 1:1 mapped-prefix advertisement** (agent +
  lannat plugin, patch 124, Phase 6 tranche-8 finding
  F27): the mapped (source action) prefixes had no
  route in the VPP FIB or FRR — the plan note claimed
  the applier advertised them as static routes, but
  nothing did, so return/inbound traffic died
  (P6-06b). The translator now renders the original
  agent's advertisement: a VPP receive route per
  mapped prefix (`ip route add <prefix> via rx-ip4
  <lan-nat-loopback>`, the CLI form of the original's
  INTERFACE_RX path; probe-verified on the pinned VPP
  27.02 — the packet re-enters on the loopback, the
  return match fires, no static neighbor or glean
  adjacency is involved, and add/del repeats are
  silent successes), plus on the FRR plane the
  original's `ip route <prefix> Null0` with the
  prefix in the `flexiwan-redist-lan-nat-acl`
  access-list, the matching route-map, and OSPF
  redistribution through it (BGP already redistributed
  through that route-map). Retraction negates the
  FRR lines and deletes the receive route before its
  loopback; repeated applies are idempotent. On the
  zebra-rs plane the VPP route stands alone and the
  missing peer advertisement is noted in the plan.
  The lannat plugin now tracks its per-interface
  feature enable: a re-attach no longer duplicates
  the node on the arc, and an empty match list (or a
  detach) leaves the feature disabled instead of
  enabled with no matches. Live re-validation of
  P6-06b is tranche 9; no sub-entry pass is recorded.

- **AF-XDP QoS apply: appid marker policer shape**
  (agent, patch 123, Phase 6 tranche-8 finding F28):
  the AF-XDP QoS apply failed 502 deterministically —
  `policer_add_del: VPP error -7 creating policer
  reflexion-appid-mark-2-2`. The marker is a 1R2C
  policer but carried a nonzero excess burst
  (`eb = cb = 125,000,000`); a binary-API probe of
  the pinned VPP 27.02 showed the rate and burst
  themselves are accepted (cir 10,000,000 kbps,
  cb 125,000,000) and that VPP requires `eir = eb =
  0` on a 1R2C policer, rejecting any nonzero value
  with -7. The marker and the per-importance
  threshold policers (same defect) now leave
  `eir`/`eb` zero, keeping their rates, bursts and
  mark-and-transmit/drop actions unchanged. Audit of
  all four policer constructors: the interface
  policer was already in shape and now clamps a zero
  RX bandwidth to cir 1 (cir 0 is also -7); the 2R3C
  classification policer clamps zero or inverted
  stored percents into the accepted shape (all rates
  nonzero, `eir >= cir`). Live re-validation of
  P6-07b is tranche 9; no sub-entry pass is recorded.

- **Kernel QoS first apply: tc teardown tolerates the
  default noqueue root** (agent, patch 122, Phase 6
  tranche-8 finding F31): the first QoS apply on a
  kernel-plane interface carrying only the default
  noqueue qdisc failed 502 — teardown's
  `tc qdisc del dev <wan> root` answered `Cannot
  delete qdisc with handle of zero` and the F14
  intent-gated idempotence classifier did not know
  that absent-state shape. The classifier now treats
  it as delete-intent success (add intent still
  fails). Audit of the whole tc teardown surface:
  the agent deletes only the root and ingress qdiscs
  (ingress absence already classified via `Cannot
  find specified qdisc`); no tc class/filter deletes
  exist anywhere (the tree goes with the root), and
  the Ansible, lab-script and applications shell
  teardowns already carry `|| true`. Live
  re-validation of P6-07c is tranche 9; no sub-entry
  pass is recorded.

- **Tunnel TCP MSS clamp and loopback MTU form**
  (agent + backend, patch 120, Phase 6 tranche-6
  finding F25): forward default-MSS TCP through a
  VPP-plane VXLAN tunnel blackholed (P6-05b
  PARTIAL) — the agent never rendered the
  `tcp-mss-clamp` the backend computes (it noted it
  as "applied outside the plan"), and its loopback
  MTU line used the physical form
  `set interface mtu <n> loop<N>`, which the pinned
  VPP rejects as Unsupported (silently, exit 0), so
  the routing loopback stayed at MTU 9000 with no
  clamp and no PTB. The agent now renders the
  original agent's clamp form on the routing
  loopback (`set interface tcp-mss-clamp loop<N>
  ip4 tx ip4-mss <m> ip6 tx ip6-mss <m>`, all
  encryption modes) and the protocol MTU form
  (`set interface mtu packet <n> loop<N>`, probe-
  verified on pinned VPP 27.02; clamp set/repeat/
  disable and `show interface tcp-mss-clamp`
  likewise). The backend now charges the real
  50-byte VXLAN overhead for unencrypted tunnels
  when deriving the clamp (fork charged 0): on a
  1500-MTU WAN the clamp is 1410, not 1460;
  jumbo WANs are unchanged (1500 cap binds).
  Kernel-family planes render no clamp rule (the
  tunnel device MTU + kernel PMTU bound segments,
  P6-05c/d). Live re-validation of P6-05b is
  tranche 7; no sub-entry pass is recorded.

- **NAT44 identity mapping for the VXLAN tunnel
  endpoint** (agent, patch 119, Phase 6 tranche-5
  finding F24): inbound VXLAN to the WAN address was
  dropped by the NAT44 out2in feature as
  untranslated (`nat44-ed-out2in-slowpath no
  translation`) before VXLAN decap, so VPP-plane
  tunnels never resolved their neighbor (P6-05b).
  Reproduced and fixed on the extracted pinned VPP
  27.02 (packet-generator injection: drop without
  the mapping, decapsulation + ICMP reply with it;
  re-add -81, re-delete -6). The translator now
  emits `nat44 identity-mapping <wan> udp <port>`
  for the org VXLAN port and every tunnel's
  effective local port on every WAN carrying the
  NAT44 out feature — the original agent's
  `add-vxlan-config` mechanism, extended to
  per-tunnel `dstPort`. All VPP tunnel modes ride
  the VXLAN underlay (PSK/IKEv2 GRE+IPsec is inside
  it), so no other endpoint mapping is needed;
  kernel planes are unaffected (masquerade is
  postrouting-only). Live re-validation of P6-05b
  is tranche 6; no sub-entry pass is recorded.
- **VPP CLI argument shapes: parameter tunnel deletes,
  `protect add`, `integ-`, IKEv2 profile naming**
  (agent, patch 118, follow-up to Phase 6 tranche-4
  finding F20): a probe of the pinned VPP 27.02
  (every command a separate `vppctl` invocation, as
  the agent runs them; `vppctl` exits 0 even on
  errors, so the stdout text decides) found a family
  of argument-shape mismatches the F20 audit could
  not see — that audit covered hyphen-vs-underscore
  token spellings only, and its "no other mismatch"
  sentence is superseded for argument shapes, verb
  order and name charsets. The pinned VPP has no
  name-only tunnel delete: VXLAN/GRE deletion is the
  create form plus `del` repeating the identity
  parameters (VXLAN src/dst/`src_port`/vni —
  `dst_port` is not identity and is omitted from the
  delete; GRE src/dst/`teb`), loopback deletion is
  `delete loopback interface intfc loop<N>`, IPsec
  protection is `ipsec tunnel protect add <gre>
  sa-in .. sa-out ..` with a bare `protect del
  <gre>`, SA integrity tokens are `integ-alg` /
  `integ-key` (the backend field names stay
  `integr-*`), the anti-replay line is `ikev2
  profile set <name> anti-replay-window 512`, and
  CLI profile names allow only letters, digits and
  `_`, so the VPP IKEv2 profile is renamed
  `tunnel-<id>` → `tunnel_<id>` across the binary-API
  add/set/del lines and the CLI line (the kernel
  strongSwan connection name keeps the hyphen: the
  constraint is VPP-CLI-only). Same-set removal now
  renders the parameter deletes (the tunnel record
  retains the identity parameters; no new persisted
  store) and unprotects before the SA/GRE deletes;
  plan retraction parses the displaced create lines
  — both port spellings, so pre-F20 plans retract —
  and synthesises the same deletes, guarded so a
  tunnel whose normalised parameters are identical
  in the resulting plan (the spelling-upgrade case)
  is not deleted, and synthesises `protect del` when
  a surviving GRE loses its protection. The dump
  probe `show fib entries` becomes `show fib entry`
  (the neighbouring `paths`/`path-lists` forms were
  not probed and stay as rendered), and the
  retract/apply idempotence markers gain the
  probe-observed texts (`doesn't exist`, SA/protect
  `failed: -6` on retract, SA re-add `failed: -116`
  on apply), intent-gated as before. Verified by
  the pinned-VPP probe and agent unit tests
  (rendering, retract synthesis incl. old spellings,
  the identical-params guard, protect synthesis,
  marker classification); live confirmation remains
  Phase 6 tranche 5 and no register item closes.

- **Phase 6 netns lab: veth offloads disabled, so
  AF-XDP legs no longer see partial checksums**
  (lab script + runbook, patch 117, Phase 6
  tranche-4 finding F22): tranche 4's AF-XDP TCP
  through NAT44 never connected (SYN at client2 with
  an incorrect checksum, no SYN-ACK, iperf3 v4/v6
  timeouts, ICMP fine). Isolation showed a lab
  artifact, not a product defect: the captured
  checksum field was frozen across retransmits and
  equals exactly the NAT44 incremental update
  applied to a `CHECKSUM_PARTIAL` pseudo-header sum —
  the namespace kernel left TCP/UDP checksum
  completion to the receiving side over veth, the
  AF-XDP program took the frame before the host
  stack could complete it, and VPP updated the
  partial field as a full checksum (the kernel leg
  P6-03c passed because the host stack understands
  the metadata; a real NIC completes the checksum on
  the wire). `scripts/phase6-netns.sh setup` now
  disables tx checksum / TSO / GSO / GRO on every
  lab veth end (re-asserted per run, loud failure),
  runbook section 12.3 documents the mechanism, the
  pre-leg verification, and the F23-candidate
  ordering rule (restart VPP after lab recreate;
  agent-side detection left as a register decision),
  and `scripts/test-phase6-netns.sh` stub-tests the
  setup. No product code changed; live confirmation
  (P6-03b/04b iperf3 completing) remains Phase 6
  tranche 5 and no register item closes.

- **NAT44 enable is re-asserted on every NAT44
  operation** (agent, patch 116, Phase 6 tranche-4
  finding F19): patch 111 enabled the NAT44-ED
  plugin once per agent process, so a VPP restart
  under a running agent (the ED-13 watchdog
  scenario) left NAT44 disabled and every NAT44
  apply failed 502 with retval -126 until the agent
  also restarted. Enabling an already-enabled
  plugin answers -170 (probe-measured on the
  extracted pinned VPP 27.02, as in F16), already
  classified as success, so the enable is now
  re-asserted before every NAT44 feature /
  interface-address / static-mapping operation,
  deletes included — the F18/F21 re-assertion
  pattern. The same-class audit of once-only /
  recorded state a VPP restart silently drops
  fixed two more in this patch: a recorded ACL
  index gone stale across a restart (replace
  answers -6, probe-measured) is recreated fresh
  instead of failing every apply, and an unchanged
  application-identification desired state now
  verifies its recorded classify tables against
  `classify_table_ids` and rebuilds wholesale when
  they are gone instead of silently leaving
  classification unprogrammed. QoS, LAN NAT,
  IKEv2/VRRP, host commands (nft/tc/sysctl), FRR
  and zebra-rs state already re-assert on a full
  sync; multilink's recorded-state convergence,
  NetworkManager record matching, swanctl
  load-on-change and delta-mode host lines remain
  listed in the register (ED-02) as the same class
  not fixed here. Verified by fake-socksvr tests
  simulating the restart for all three fixes and
  the pinned-tree probe; live confirmation (VPP
  restart, then apply without an agent restart)
  remains Phase 6 tranche 5 and no register item
  closes.

- **linux-cp address sync (`lcp-sync`) is enabled on
  every VPP plane** (agent + `ansible/edge/`, patch
  115, Phase 6 tranche-4 finding F21): nothing
  anywhere enabled it, so the linux-cp taps
  (`vpp<N>`) carried no addresses, FRR static-route
  nexthops never resolved, and the routes stayed
  inactive and never entered the VPP FIB
  (P6-03b/04b; a manual `lcp lcp-sync on` in
  tranche 4 made routes/ping v4+v6/NAT44/firewall
  pass). Both layers now own their half, mirroring
  F18: the rendered `startup.conf` carries
  `linux-cp { lcp-sync }` for all three VPP planes
  (DPDK, AF_XDP, the ED-18a hybrid — linux-cp pairs
  are created on all three), holding at every VPP
  start, and the agent re-asserts `lcp lcp-sync on`
  at the head of every apply/full sync on a VPP
  plane, so a VPP started without that configuration
  heals on the next sync instead of silently
  persisting. There is no binary-API message for the
  main sync switch in the pinned VPP 27.02 (only
  `lcp_sync_unnumbered_set`), so the CLI is the
  re-assert mechanism; it names no interface and
  touches no host netdev (management/`tailscale0`
  are never involved), and a rejected re-assert
  fails the apply naming the line with no plan state
  applied. Verified by agent re-assert/scoping/
  failure tests and the Ansible rendering checks
  (`scripts/test-af-xdp-ansible.sh`,
  `scripts/test-af-packet-wan-ansible.sh`, all three
  VPP planes); live confirmation remains Phase 6
  tranche 5 and no register item closes.

- **VXLAN tunnel ports use the pinned VPP underscore
  syntax** (agent, patch 114, Phase 6 tranche-4
  finding F20): the converter rendered
  `create vxlan tunnel … src-port <port> dst-port
  <port>`, which the pinned VPP 27.02 rejects with a
  parse error — its syntax is `src_port` / `dst_port`
  — so a ported VXLAN tunnel on a VPP data plane
  could never be created (P6-05b). Rendering and the
  unit fixtures that encoded the wrong form are
  fixed, and every other VPP CLI rendering in the
  agent was audited for hyphen-vs-underscore
  mismatches against the pinned tree (help strings
  and a local pinned-VPP probe): no other
  hyphen/underscore mismatch was found. Verified by
  the corrected fixtures and the pinned-tree probe
  (hyphenated form parse-errors, underscore form
  creates the tunnel); live confirmation remains
  Phase 6 tranche 5 and no register item closes.

- **AF-XDP host netdevs are brought administratively up**
  (agent + `ansible/edge/`, patch 113, Phase 6 tranche-3
  finding F18): the AF_XDP host interfaces were left
  link-DOWN after the plane switch — XDP attached, every
  sync reporting success, VPP transmit failing — because
  nothing in Ansible or the agent brought the
  kernel-owned netdevs up. Both layers now own their
  half, mirroring the ED-18a af-packet WAN preparation:
  the `reflexion-af-xdp` oneshot brings exactly the
  `edge_af_xdp_interfaces` netdevs up before VPP starts
  (boot and playbook runs; plane switch away and
  teardown remove it), and the list is passed to the
  agent (`REFLEXION_AF_XDP_INTERFACES`) so the agent
  re-asserts link-up on every apply/full sync — a later
  link-down heals instead of silently persisting. The
  ED-18a af-packet WAN netdevs get the same apply-time
  re-assert. Only the explicit list is ever touched:
  the management interface, `lo` and `tailscale0` are
  refused by name in the playbook checks, the oneshot
  and the agent, and an empty AF_XDP list now refuses
  instead of applying interface-less. Verified by agent
  selection/re-assert/management-exclusion tests and
  `scripts/test-af-xdp-ansible.sh` (rendering, stub-`ip`
  behaviour, refusal fixtures); live confirmation
  remains Phase 6 tranche 4 and no register item closes.

- **VPP binary-API re-applies are idempotence-classified**
  (agent, patch 112, Phase 6 tranche-3 finding F17): every
  full sync after the first failed
  `nat44_add_del_interface_addr` with retval -81
  `VALUE_EXIST` (HTTP 502; routes never installed,
  P6-03b/04b/05b blocked). A central classification
  (call + intent + retval, measured add/re-add/delete/
  re-delete against the extracted pinned VPP for every
  binary-API call the agent makes) now treats
  already-in-desired-state answers as success — including
  the static-mapping and policer adds (-81, not -116),
  the classify-table delete and policer-classify detach
  (-65), and the IKEv2 profile add/delete (-1) — while
  retvals that signal real misconfiguration stay errors.
  The probe also found the IKEv2/policer `name` fields
  (`string[64]`) and the ACL list `n_input` byte were
  mis-encoded and went unanswered; both are fixed.
  Verified by the table-driven audit test, NAT44 re-apply
  tests against a fake socksvr, and the pinned-tree
  probe; live confirmation remains Phase 6 tranche 4 and
  no register item closes.

- **VPP NAT44 applies enable the NAT44-ED plugin first**
  (agent, patch 111, Phase 6 tranche-2 finding F16):
  the AF-XDP DIA apply failed deterministically with
  `vpp api call failed with retval -126` after the
  interfaces, addresses and linux-cp taps applied, so
  NAT44 and the routes never installed (P6-01c/03b/
  04b/05b). The pinned VPP loads the NAT44-ED plugin
  disabled, and every NAT44 call —
  `nat44_interface_add_del_feature` first in the DIA
  sequence — answers `VNET_API_ERROR_UNSUPPORTED`
  (-126) until `nat44_ed_plugin_enable_disable` runs;
  the agent never sent it, so this was
  plane-independent (any VPP plane's first NAT44
  apply), not AF-XDP-specific. The first NAT44
  operation of a process now enables the plugin
  (endpoint-dependent, default VRFs and session
  sizing; already-enabled -170 tolerated for an agent
  restart against a live VPP, deletes gated the same
  way). Every binary-API error now names its message
  (and the symbol for the codes the agent acts on),
  and the static-mapping tag is encoded as the fixed
  `string[64]` the pinned definition declares instead
  of a length-prefixed string, which undersized the
  message by 60 bytes and went unanswered. Verified
  by error-context and NAT44-ordering tests against a
  fake socksvr answering like the pinned build, the
  vppgen byte fixtures, and a binary-API probe of the
  extracted pinned 27.02 tree (feature/address -126
  before enable, 0 after; re-enable -170; corrected
  static mapping 0). Live confirmation on the VM —
  the AF-XDP DIA apply and the P6-01c/03b/04b/05b
  legs — remains Phase 6 tranche 3, and no register
  item closes.

- **Static routes via a tunnel bind to the tunnel device**
  (agent, patch 110, Phase 6 tranche-2 finding F15): a
  route whose gateway is the tunnel peer was bound to the
  physical WAN the management workflow names, rendering
  `ip route 192.168.60.0/24 10.100.0.5 p6-wan-a`, which
  never installs because the nexthop is not on the WAN
  subnet, and naming the tunnel device itself
  (`ifname: fwvx1`) was refused as an unknown dev_id —
  the route-binding table held only physical interfaces
  and the route verb precedes the tunnel verb in a sync
  set. Tunnel-device references (`fwvx<N>` / `fwg<N>`)
  now resolve in `finish` to the tunnel's routing host
  (the tunnel device on kernel-family planes, its
  loopback pair on VPP planes; zebra-rs carries the same
  binding), a reference naming no tunnel of the set is
  still refused as an unknown dev_id, and a gateway
  explicitly bound to an interface whose connected
  subnet does not contain it is rebound — with a note —
  to the connected interface or tunnel whose subnet
  does. Bindings only ever name the resulting set's
  interfaces and tunnels, so the F5 management-route
  safety is preserved. Verified by VXLAN and GRE
  translation fixtures (explicit tunnel reference and
  the tranche-2 WAN-bound form, FRR and zebra-rs),
  unknown-interface refusals, and
  management-exclusion/on-link/overlap regressions; live
  re-validation of the kernel tunnel legs (P6-05c/d,
  managed route instead of the manual injection) is
  Phase 6 tranche 3, and no register item closes.

- **Kernel address apply/retract is idempotent again, and
  a failed apply no longer drops the nft table** (agent,
  patch 109, Phase 6 tranche-2 finding F14): the F5
  idempotence classification matched error text
  case-sensitively and did not name the absent-address
  shapes, so a second apply failed 502 on
  `Error: ipv6: address already assigned.` (lowercase,
  where the marker was capitalised) and retraction
  failed on `ipv6: address not found.` /
  `ipv4: Address not found.`; kernel legs needed manual
  `addr6` deletion before each re-apply. Classification
  is now one intent-gated, case-insensitive classifier
  shared by the real target's host commands (address,
  link, tunnel, tuntap, route, rule, xfrm, nft, tc;
  `sysctl -w` and read-only commands tolerate nothing)
  and kernel multilink steering. The rebuild-managed
  families also converge safely on failure: a failed
  retraction rebuilds neither nft nor tc (the previous
  table/tree stays, matching the recorded previous
  plan), tc rebuilds before nft, and a failed nft
  rebuild restores the previous table. Verified by
  classification fixtures in the exact tranche-2
  strings, apply→apply and retract→retract DIA
  fixtures, and failed-retraction / failed-nft-rebuild /
  failed-tc-rebuild state-consistency fixtures; live
  re-validation is Phase 6 tranche 3, and no register
  item closes.

- **Edge Ansible VPP plugin install and load verification
  can now succeed** (Edge Ansible, patch 108, Phase 6
  tranche-2 findings F12/F13): the plugin install task
  passed the manifest's `sha256:<64 hex>` to
  `ansible.builtin.copy`'s `checksum`, which is a SHA1
  (40 hex) with no algorithm selector, so every VPP-plane
  run failed at plugin install despite an intact transfer;
  the sha256 is now verified after the copy with `stat`'s
  `checksum_algorithm: sha256`, failing with the file
  named on mismatch. The post-restart `show plugins`
  check crashed its `until` expression on the output's
  blank line and would have collected the numbered
  entries' list numbers instead of plugin names; the
  names are now extracted in the shell (numbered or
  unnumbered entries, blank/header lines ignored) and
  compared as a list. Verified by a new fixture script
  (`scripts/test-vpp-plugin-ansible.sh`) that extracts
  the real tasks from `setup.yml` and runs them against
  stub plugins and a stub `vppctl` in the tranche-2
  output shape (install, idempotent re-run, tampered-dest
  restore, manifest-mismatch failure, missing-plugin and
  empty-output failures naming the plugins); live
  re-validation is Phase 6 tranche 3 (P6-01a/01c
  convergence), and no register item closes.

- **Device-document writes no longer resurrect concurrent
  transitions** (backend, patch 106): every writer of a
  device document loaded the record, edited its payload,
  and wrote the whole payload back, so a writer that had
  loaded before a concurrent transition landed its stale
  snapshot over it. The visible case was token rotation
  (F10): a session-teardown `isConnected` write could land
  after the promotion and resurrect the superseded
  `deviceToken` / `tokenRotation: delivered` state,
  leaving the rotation stuck uncompleted (and the e2e
  test flaky). All device writers now go through an
  atomic store-level read-modify-write
  (`Store::mutate_device`).

- **Real interface and tunnel statistics end to end**
  (agent + backend + frontend, patch 90, Phase 6 finding
  F7): the agent's `get-device-stats` reply carried zero
  counters for every interface and an empty
  `tunnel_stats`, the backend conversion treated the
  reported values as cumulative counters (the wire shape
  is per-period deltas) and dropped the healing /
  link-monitor / health state riding the entry, and the
  organization summary hard-coded running devices,
  tunnel counters and traffic to zero/empty. Now the
  applied plan records each reported interface (keyed by
  `devId`) and tunnel (keyed by tunnel number) with the
  device carrying its counters; the agent reads VPP
  counters from `vppctl show interface` and kernel
  counters from `/sys/class/net` statistics, reports
  deltas against a persisted previous sample (counter
  resets after device recreation report the traffic
  since recreation), and attaches tunnel
  `status`/`rtt`/`drop_rate` when the quality monitor
  has a fresh measurement. The backend stores rates as
  delta / period (`rx_bps`/`tx_bps` remain byte rates,
  as in the fork), retains healing/wan_monitoring/health
  in the stored entry, mirrors healing and router state
  onto the device document and tunnel status onto the
  tunnel document, and the summary counts running
  devices, classifies active tunnels the fork's way
  (connected / notConnected / pending / unknown), and
  integrates monthly traffic from the stored rates. The
  frontend shows the tunnel classification, a healing
  column on the connectivity dashboard, and tunnel
  byte/packet charts beside the interface ones. Unit,
  conversion, and contract tests only: live counter
  movement on the VM is the next Phase 6 tranche, and no
  register item closes.
- **DPDK vfio-pci binding persists across reboot** (Edge
  Ansible, patch 88, Phase 6 finding F2): `dpdk_mode=vm-nic`
  binding existed only as playbook runtime actions (modprobe
  + driver_override), so after reboot the data NICs had no
  driver and VPP started with only `local0`. Now
  `modules-load.d` loads `vfio-pci` at boot, the
  `reflexion-vfio-bind` oneshot binds the configured
  `vpp_pci_devices` convergently and idempotently before VPP
  (devices an earlier run bound but the configuration no
  longer lists return to their kernel driver; the management
  interface — by `edge_mgmt_interface` designation or by
  carrying a default route — is refused by name), and a
  `vpp.service` drop-in makes VPP `Require` that unit, so a
  missing device fails VPP with the device named instead of
  VPP running interface-less. `vm-nic` with no devices is
  refused up front. Hugepages were already persistent
  (`sysctl.d`). Teardown removes the unit, drop-in, module
  load and script before unbinding to the kernel drivers.
  Same mechanism for VM (virtio) and baremetal NICs;
  baremetal keeps its noiommu refusal. Ansible
  syntax/render and fake-sysfs script checks only: live
  reboot re-validation (P6-02a) is the next Phase 6 tranche,
  and no register item closes.
- **The reflexion VPP plugins ship, deploy, and are
  only touched when used** (packaging + Edge Ansible +
  agent, patch 87, Phase 6 finding F6): the LAN NAT
  (`reflexion_lannat_plugin.so`) and multilink
  (`reflexion_fwabf_plugin.so`) plugins were in neither
  the release tarball nor the Edge Ansible deployment,
  the VPP startup template did not enable them, and the
  agent dumped LAN-NAT plugin state on every VPP apply
  — so a DIA set with no LAN-NAT policy failed mid-apply
  on a plugin-less VPP, after partially programming
  interfaces. Now `scripts/build-vpp-plugins.sh` builds
  both plugins against an extracted pinned VPP tree
  (`REFLEXION_VPP_PREFIX`) into the edge tarball's
  `vpp-plugins/` with a `manifest.json` recording the
  VPP build and each plugin's sha256 (each `.so` is
  verified to carry that build's version string); a
  packaging environment without the tree must opt out
  explicitly (`REFLEXION_SKIP_VPP_PLUGINS=1`, which the
  GitHub release workflow does) and the manifest then
  declares the omission instead of the tarball silently
  lacking the plugins — building them in CI is recorded
  as an open OP-07 sub-point. The Edge Ansible validates
  the manifest against its `vpp_version` pin before
  installing or restarting anything (missing, skipped,
  or version-mismatched manifests fail with the remedy
  named), installs the plugins checksum-verified into
  VPP's plugin directory, enables them in
  `startup.conf`, verifies `show plugins` lists them
  after the restart, and removes them on teardown;
  `reflexion_vpp_plugins_required=false` deploys a VPP
  plane knowingly without them. The agent touches each
  plugin only when the configuration uses it (LAN NAT
  rules in the resulting or retracted plan or the
  applied-state marker; multilink links/policies
  desired or recorded — stats collection included) and
  preflights plugin presence from the server's message
  table before programming anything, failing cleanly
  with the missing `.so` named instead of stopping
  mid-apply. Code, packaging and Ansible checks only:
  live deployment and re-validation are the next
  Phase 6 tranche, and no register item closes.
- **Kernel plane forwards, programs addr6, and NATs LAN
  traffic out of the WAN** (agent + backend + Edge
  Ansible, patch 86, Phase 6 findings F3+F4): the kernel
  translation programmed only IPv4 interface addresses —
  `addr6` was parsed and stored but never rendered —
  left `net.ipv4.ip_forward` /
  `net.ipv6.conf.all.forwarding` at 0, and generated no
  general outbound NAT, so LAN sources left untranslated
  and transit traffic black-holed while the edge itself
  answered. The plan now carries the forwarding sysctl
  intent for routed sets (LAN+WAN, tunnels or static
  routes; IPv6 when the set carries IPv6), programs
  `addr6` on the host interfaces (including addr6-only
  interfaces), and renders a LAN-subnet-scoped
  masquerade bound to each NAT-enabled WAN interface in
  the `reflexion` nftables table, after the specific
  1:1/port-forward rules. WAN NAT follows the original
  edge's default (on unless `wanNatEnabled` is false;
  the backend passes stored `wanNatEnabled` /
  `wanNatAddresses` through, a pool address becoming the
  SNAT source). Ownership: the agent owns the runtime
  sysctl value while the applied plan requires it,
  recording and restoring the prior value on retraction;
  Edge Ansible owns the persistent baseline
  (`82-reflexion-forwarding.conf` for kernel/cradle
  selections, removed by teardown). The real target
  refuses outbound NAT bound to the management
  interface. Cradle renders identically with the
  disclosed host-nftables fallback note (eBPF-forwarded
  traffic does not traverse netfilter). The VPP planes
  gain the same general-NAT programming the original
  applies at add-interface (NAT44 feature in/out plus
  the WAN interface address in the NAT pool,
  `nat44_add_del_interface_addr`), which previously only
  appeared with a port-forward/1:1 rule and never
  included the pool. Code and tests only: live
  re-validation is the next Phase 6 tranche, and no
  register item closes.
- **Sync retraction is idempotent and dataplane routes cannot
  leak onto the management path** (agent, patch 85, Phase 6
  finding F5): a full sync is now a replacement — state
  present only in the displaced plan is retracted (FRR
  negations first, then VPP API deletes, VPP CLI deletes in
  reverse construction order, host devices last), deleting
  already-absent state and re-creating present state are
  success, retraction failures aggregate, and a partial
  failure is recorded failed and retryable instead of
  leaving silent residue. Static-route gateways inside the
  resulting set's connected subnets are pinned to that host
  interface by the translator, and the real target refuses
  any dataplane route bound to, or resolving via, the
  management interface (configured via
  `REFLEXION_MANAGEMENT_INTERFACE` / `edge_mgmt_interface`,
  or detected from the default route and persisted). An
  empty zebra-rs document now retracts the previous one.
  Code and tests only: live re-validation is the next Phase
  6 tranche, and no register item closes.
- **Management apply generates the data-plane request set**
  (backend + agent, patch 84, Phase 6 finding F1): apply
  previously sent only `{version, device, interfaces}`, which
  the agent stored without configuring anything, so no
  management workflow could program an edge. The backend now
  builds the full `sync-device` request set from the stored
  configuration in the fork's handler order (interfaces and
  edge loopbacks, link monitors, tunnels with generated PSK
  keys persisted, multilink/firewall/LAN-NAT/QoS policies,
  traffic map, application identification, applications,
  VRRP, healing), failing loudly on untranslatable stored
  configuration and disclosing counted degradations (e.g.
  notification rules, which the agent has no verb for) in the
  sync notes instead of dropping them. Registration stores
  the fork-normalised real inventory (WAN/LAN classification,
  management defaults, auto metrics); the agent reports its
  full inventory (including default-route gateways) in
  `get-device-info`, and the backend merges it on connect and
  before apply, replacing placeholder interfaces with the
  real NICs while preserving operator configuration. The
  kernel-family name book seeds itself from the live
  inventory. Code and tests only: live re-validation is the
  next Phase 6 tranche, and no register item closes.
- **Backend e2e test build** (`backend/tests/agent_e2e.rs`): the two
  `AgentConfig` constructions now pass `machine_id_override: None`.
  The field was added in patch 57 (AG-07) and the backend gate did
  not run for that agent-only change, so the test target stopped
  compiling until CI caught it. The pre-commit hook now runs a
  crate's gate when a path dependency changes (backend on
  api-client/agent/ml-core, frontend on api-client, agent on
  ml-core), and the backend CI workflow also triggers on
  `edge/ml-core/**`.
- **Agent self-upgrade: spawn retries on `ETXTBSY`**
  (agent, interrupt patch 122a, reported at patch 122):
  executing a just-written binary intermittently failed
  with "Text file busy" — the launcher rolled a healthy
  upgrade back and the staged `--version` check could fail
  an upgrade outright. The writer had already closed its
  handle; the busy holder is a child forked by another
  thread during the write window, which inherits the write
  descriptor until its own `execve` closes it. Both spawn
  sites now retry that one errno for up to two seconds;
  any other error, and a busy error outlasting the budget,
  keeps the existing failure path. (Entry appended at the
  end of this section so the interrupt patch applies on
  patch 122 without disturbing patch 123's context.)

### Security

- **Cradle fail-closed guard** (findings F76-F78,
  maintainer decision 2026-12-27): a cradle apply whose
  desired set carries firewall deny (including the
  inbound deny-all tail), LAN-NAT 1:1 or port-forward,
  a tunnel (none/psk) or IKEv2 (PSK or certificate) is
  refused by name, each shape listed, instead of
  forwarding plaintext or untranslated traffic.
  Masquerade alone (including the `wanNatEnabled`
  default) still applies with its disclosed-and-watched
  note and refuses only alongside a guarded shape;
  outbound permit-only rules, empty shapes, `remove-*`
  retraction, DIA/IPv6/multilink/bridge shapes and
  every other data plane are unaffected. Live
  re-verification and the bridge-punt probe are
  tranche 36.

- **Production token-secret provisioning** (backend, OP-06): the
  backend refuses to start when `USER_SECRET_KEY` /
  `DEVICE_SECRET_KEY` (or a rotation slot) is explicitly
  configured to the public development placeholder — the only
  bypass is the dedicated `ALLOW_DEVELOPMENT_SECRETS=true` flag.
  A secret left unset is generated from the OS RNG on first boot
  and persisted mode-0600 in `reflexion-secrets.json` next to
  the SQLite database (path overridable via
  `REFLEXION_SECRETS_FILE`); environment and overlay values take
  precedence, and the file is untouched when both secrets are
  provided, so the management-Ansible route is unchanged. A
  group/other-readable secrets file refuses startup. Rotation
  gains previous-key slots (`USER_SECRET_KEY_PREVIOUS` /
  `DEVICE_SECRET_KEY_PREVIOUS`, wired through the management
  Ansible as `reflexion_*_secret_key_previous`): tokens signed
  with the previous secret keep verifying while new tokens are
  signed with the current one. Procedure in the user guide
  §1.1.

### Known limitations at this point

The user-facing subset is summarised in
[docs/compatibility.md](docs/compatibility.md#known-limitations);
the full register is `docs/open-items.md` (21 open entries after
this change). The load-bearing one: **edge forwarding has never
carried real traffic** — do not treat the data plane as
production-verified until Phase 6 (ED-02) closes.
