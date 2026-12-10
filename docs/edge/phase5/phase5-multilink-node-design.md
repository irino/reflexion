# Phase 5 design: the multilink node (Rust VPP plugin)

Status: design; D1 implemented 2026-12-04 (ml-core crate +
translator restructure), D2 implemented 2026-12-04
(vpp-plugin-multilink skeleton: node, CLI and binary API
against VPP 26.06, verified live in the sandbox), D3
implemented 2026-12-04 (forwarding path and counters wired
to ml-core; build and the live control plane verified in
the sandbox - traffic injection is blocked there, see the
D3 notes in section 4, so per-packet verification belongs
to D4 / Phase 6 on the user's VM), D4-prep
implemented 2026-12-04 (27.02 build adaptation, see the
D4-prep notes in section 4), D5 implemented 2026-12-04
(agent-side label registry, the real MultilinkTarget and
statistics mapping; D1–D5 were all implemented and pushed
on 2026-12-04). What remains is D4's real-traffic
verification on the user's VM (Phase 6). This document fixes the semantics, the
plugin architecture and the agent-side changes so that the
implementation can start without re-litigating the original's
behaviour. Sources: the original agent code in
`reference/flexiagent-src/` (`fwmultilink.py`,
`fwtranslate_add_multilink_policy.py`, `fwutils.py`
`vpp_multilink_update_policy_rule`, `fwpolicies.py`,
`fwwan_monitor.py`, `fwtunnel_stats.py`), the current translator
in `edge/agent/src/edge.rs`, and the 2026-12-02 survey of
vpp-plugin-rs (PLAN section 5.44).

## 1. What is being replaced

The original programs a proprietary VPP plugin, **fwabf**, that
ships only in flexiWAN's VPP fork (C, not published). Upstream
VPP's ABF plugin cannot substitute: it classifies and forwards,
but has no label indirection, no priority fallback between
labels, and no per-label statistics. The multilink feature is
therefore the one place where reflexion needs its own data-plane
code: a VPP node plugin written in Rust with the `vpp-plugin`
crate (0.3.0), loaded into upstream VPP.

Scope: IPv4 first, exactly like the original (`fwabf attach ip4`
is the only attach form). IPv6 was added later as a deliberate
reflexion extension beyond the original — see section 10 (D6,
ML-02, patch 68, maintainer decision 2026-12-10). It is not
parity: the original has no multilink IPv6 on any plane.

## 2. fwabf semantics (measured from the original code)

### 2.1 Labels and links (agent-side registry, plugin-side table)

- A **path label** is a string from flexiManage. The agent maps
  names to integer IDs; the plugin only ever sees IDs. IDs are
  **u8 (0-255)** with a vacant-ID pool and a **reference count**
  per name; an ID is recycled when its count reaches zero
  (`FwMultilink.get_label_ids_by_names`).
- A **link** is the triple *(label ID set, next hop, VPP
  interface)*, programmed with
  `fwabf link add|del label <id,id,...> via <next-hop> <if-name>`.
  The interface is a tunnel loopback for tunnel labels, or a WAN
  physical interface for direct-internet (DIA) labels. A link is
  keyed agent-side by device ID; re-adding replaces (del + add).
  Next hop resolution is agent-side: the gateway of the
  interface's tap pair, or `0.0.0.0` (blackhole/direct) when none
  is known.
- One label can resolve to several links (the label dump lists
  `sw_if_indexes`, plural); several labels can name one link.

### 2.2 Policies

A policy is created per multilink rule:

```
fwabf policy add|del id <u32> [acl <acl-index>]
    [override_default_route] [fallback drop] [select_group random]
    group <n> [random|quality] labels <id,id,...> [group ...]
```

(The agent's emitted form, re-measured from `fwutils.py`
during D2, inserts a literal `action` separator before the
fallback/order tokens: `... [override_default_route] action
[fallback drop] [select_group random] group ...`. The D2 CLI
accepts the separator but does not require it.)

- **policy id**: u32, allocated by the agent translator from a
  monotonically increasing counter (the original keeps it in a
  module-global counter in the translator process).
- **acl index**: the classification ACL built from the rule's
  `classification` (prefix directly; application rules through
  the traffic-identification machinery, which produces ACL rules
  the same way). The plugin consumes only the index. The agent
  records `acl_index -> rule id` for statistics mapping.
- **groups**: `action.links` is a list of groups; each group has
  `pathlabels` and its own `order`:
  - `priority` (no token): the first usable label wins;
  - `load-balancing` (`random`): a random usable label;
  - `link-quality` (`quality`): the label whose link has the
    best current quality (section 2.4).
- **policy-level order** (`action.order`): `priority` (groups are
  tried in order) or `load-balancing` (`select_group random`: a
  random group is tried first). Note the original tests the
  string with a loose regex match; the node treats the two
  documented values as exact.
- **fallback** (`action.fallback`): `by-destination` (default, no
  token): when no group yields a usable label, the packet goes
  to the normal destination FIB lookup. `drop`: the packet is
  dropped (and counted).
- **override_default_route**: when set, the policy choice is
  enforced even for packets whose FIB result is a default route
  not using any policy link (the Branch-to-HQ / internet-gateway
  case). Without it, such packets bypass the policy.

### 2.3 Attach

```
fwabf attach ip4 add|del policy <id> priority <prio> <if-name>
```

Policies attach per interface with a priority (the rule's
`priority`); several policies on one interface are evaluated in
priority order, first ACL match wins. The agent computes the
attach set: switch BVI + LAN interfaces + tunnel loopbacks +
application LANs, always; WAN interfaces are added when the rule
has `apply-on-wan-rx` (downstream steering at an HQ node).

*D5 implementation note*: the original derives the categories
from its request bookkeeping; this agent derives them from the
plan it applies (a bridge BVI is a tunnel loopback when another
member of the bridge is a `gre*` interface; a bridge whose only
tunnel member is a `vxlan_tunnel*` is a transport bridge, whose
BVI is a tunnel loopback when it is mirrored to Linux via
`lcp create` — the unencrypted mode's routing loopback — and a
peer tunnel otherwise; any other BVI is a switch BVI; physical
bridge members and `lcp create` names are LAN; a tunnel link
line's interface is a tunnel loopback) plus explicit
registrations/classifications the agent records. The internal
transport loopback (PSK/ikev2) renders as a bridge BVI in the
plan but is created without a Linux mirror, so it is classified
`peer-tunnel` and excluded from attach sets, as in the
original (ML-05, resolved in patch 35; the classification is
recomputed unconditionally, so a state file persisted by an
earlier version that recorded it as a switch BVI is repaired on
the next converge). Attach targets that are absent from the
dataplane are skipped, as the original ignores attach
failures.

### 2.4 Quality inputs

```
fwabf quality <if-name> loss <pct> delay <ms> jitter <ms>
```

Fed by the agent's monitors (WAN monitor: loss/RTT of the WAN
link; tunnel stats: loss of the tunnel peer). Quality is a
per-interface value consumed by `link-quality` group selection.

Producer side (patch 40, ML-07 resolved): the agent now has
that monitor — `edge/agent/src/monitor.rs`. It mirrors the
original's two monitors (`fwwan_monitor.py` /
`fwtunnel_stats.py`): one ICMP echo probe per link per
1-second tick, 1000 ms timeout, sliding loss window
(tunnel 30 / WAN 20 samples, loss = window failure rate),
RTT as an EWMA with divisor 16, feeding over the binary API
only on change (Δloss ≥ 1 pt or ΔRTT ≥ 30 ms) — plus always
on a link's first cycle, because an un-probed interface
reads as perfect quality (all zeros) to the selection logic.
Targets come from the persisted `MultilinkState.links`
(tunnel links probe their next hop, the peer loopback; WAN
links probe their gateway), and the monitor runs only while
some applied policy carries a `link-quality` group (the
original feeds only while its quality-rule count is
non-zero). The probe is hand-rolled ICMP over a raw socket
(`socket2`) instead of the original's external `fping`; the
feeder runs on its own thread with its own binary-API
connection, only on the real-target VPP daemon path.

Two conscious deviations from the original:

1. **Jitter is computed and fed, not the original's
   constant 0.** The monitor estimates jitter with the
   RFC 3550 estimator (fixed 1 s probe spacing, so it runs
   on successive RTT differences) and sends it with every
   feed. With the original's constant 0, the G.1010 jitter
   bound in the requirement table could never exclude a
   link — the bound was dead. The feed *trigger* remains
   the original's loss/RTT hysteresis; jitter rides along.
2. **A failed probe does not touch the RTT EWMA.** The
   original's WAN monitor folds a failed probe's 0 ms into
   its EWMA, dragging the reported delay toward zero while
   the link is failing. Unified with the tunnel side here:
   a failure adds one drop point to the loss window only.

Not yet verified live (remains with ML-01 / Phase 6):
probing a real tunnel peer, quality-driven re-selection
under real traffic, coexistence of the feeder's second
binary-API connection with the target's, and dual-WAN
source binding (the original binds `fping -I <dev>`; this
probe does not bind a source device).

### 2.5 Statistics (binary API)

- `fwabf_policy_dump`: per policy, counters **matched**
  (ACL matched), **applied** (a label was enforced),
  **dropped** (fallback drop), **fallback** (fell back to
  destination lookup).
- `fwabf_label_dump`: per label, the list of `sw_if_indexes`,
  and counters **hits**, **misses**, **enforced_hits**,
  **enforced_misses**.
- `fwabf_label_reset_stats`, `fwabf_policy_reset_stats`.
- The agent's `get_stats` maps dumps back to manage-side IDs
  (rules via `acl_index -> rule id`, labels via ID -> name) and
  returns `{rules: {id: {matched, applied, dropped, fallback}},
  labels: {name: {hits, misses, enforced_hits,
  enforced_misses}}}`.

## 3. Forwarding decision (node algorithm)

The node is a feature on the `ip4-unicast` arc, running before
`ip4-lookup` (the ABF position). For each packet on an interface
with attached policies:

1. For each attached policy, in attach-priority order: look the
   packet up in the policy's ACL (ACL-plugin lookup by index).
   First matching policy wins; no match at all -> pass to
   `ip4-lookup` untouched (not counted).
2. On a match (`matched++`): determine the FIB disposition of
   the destination (the node performs its own IPv4 FIB lookup):
   if the result is a default route via none of the policy's
   labels and the policy lacks `override_default_route`, pass to
   `ip4-lookup` (`fallback++`).
3. Select a label: groups in order (or a random starting group
   for `select_group random`, then the remaining groups in
   order). Within a group, per its order: first usable label
   (priority), random usable label (load-balancing), or the
   usable label with the best quality (link-quality).
   A label is **usable** when at least one of its links has its
   interface admin-up and link-up. When a label resolves to
   several links, the first usable link in programming order is
   used.
4. Label chosen: forward via the link (next hop + interface) by
   imposing the link's adjacency / load-balance dpo
   (`applied++`, label `hits++`; `enforced_hits++` when step 2's
   default-route check was overridden). Label resolution that
   finds no usable link counts label `misses++` (and
   `enforced_misses++` in the override case) and moves on to the
   next label/group.
5. No group yields a label: `fallback` decides — by-destination
   passes to `ip4-lookup` (`fallback++`); drop drops the packet
   (`dropped++`).

Quality policy (threshold eligibility only; user decisions
2026-12-03 and 2026-12-04). The original's exact selection rule
lives in its C plugin and is not published. An earlier draft of
this design also carried a weighted-sum `score` mode; it was
dropped on 2026-12-04: with the original formula unknown, a
score mode is a guess stacked on invented weights, while
threshold eligibility is what every major SD-WAN vendor
documents (Cisco AAR, Versa, Fortinet) and it now has a
defensible default source in ITU-T G.1010 (section 9). If the
original's behaviour ever becomes observable, a score mode can
be added to ml-core without touching the plugin surface.

A link is **quality-eligible** for a policy when every binding
metric of the policy's class profile (section 9.3) is at or
under its ceiling, evaluated on the smoothed monitor values.
Within a link-quality group: eligible labels are usable, and
among the links behind the chosen label the eligible one with
the best value of the profile's best-effort metric wins (ties:
programming order). When no link is eligible, the best link by
that single metric is used anyway (best-effort fallback, the
Cisco "Fallback Best Tunnel" shape) - quality selection never
makes a group unusable by itself; the policy fallback applies
only when no link is usable at all. Eligibility changes take
effect after 3 consecutive evaluations (hysteresis).

The requirement table is plugin configuration, replaceable at
runtime through the binary API and CLI
(`fwabf quality-requirements ...`, section 9.4); the shipped
defaults are the G.1010-derived values of section 9.3.
A policy may also carry a per-policy override of its class
profile (ML-03, patch 69, section 11): a partial profile
merged field by field over the class profile, applied to
that policy's eligibility decisions in both families. It is
a reflexion extension — neither the fork's multilink policy
model nor the original agent carries per-policy numeric
thresholds.

## 4. Plugin architecture

- **Two crates**, mirroring the translator/sync split:
  - `ml-core`: pure Rust tables and the selection algorithm of
    section 3 (labels, links, policies, attach sets, counters,
    quality), with no VPP dependency. Unit-testable in Muse,
    including fallback, quality and distribution properties.
  - `vpp-plugin-multilink`: the VPP plugin (cdylib) built with
    the `vpp-plugin` crate: node registration, feature-arc
    enablement per attach, packet handling that calls `ml-core`,
    CLI and binary-API handlers. Tables live in shared plugin
    state; control-plane updates run under the VPP barrier, the
    data plane reads without locking (per-worker counter shards,
    summed at dump time).
- **Control surface compatibility**: the CLI grammar of
  section 2 (`fwabf link/policy/attach/quality ...`) and the
  `.api` message shapes (`fwabf_label_dump` etc.) are kept
  compatible with the original. This is an internal interface,
  but keeping it lets the original repo's CLI fixtures
  (`tests/router/1001.../18_*, 19_*`) serve as golden tests, and
  keeps the agent-side stats mapping unchanged. The plugin file
  and node are named `reflexion-fwabf` / node
  `reflexion-fwabf` in `show` output; the user-facing CLI prefix
  stays `fwabf`.
- **Enforcement mechanics**: per link, a load-balance dpo over
  the (next-hop, sw_if_index) adjacency is built once at
  `link add` and referenced by policies; enforcing a label sets
  the packet's dpo to the link's dpo (the ABF approach), so
  rewrite/encap behaviour (including tunnel loopbacks) is VPP's
  own.
- **Versioning**: first build targets **VPP 26.06**, the only
  release the `vpp-plugin` crate supports. Adapting to the
  pinned fdio/master daily (27.02) is an explicit later step;
  the plugin reports both its own version and the VPP version
  it was built for, and the Edge Ansible pins the pair together
  (same treatment as the VPP daily pin). Done in D4-prep
  (2026-12-04, notes below): the procured packages are the
  pin itself (27.02-rc0~975-g84d995637, resolute), so the
  Ansible pin pair does not move, and the in-tree build now
  targets 27.02 only.
- **D2 implementation notes (2026-12-04)**: the skeleton is
  implemented and verified. Procurement: the fdio/2606 noble
  packages (26.06.0-36~ga342aed52) download fine from
  packagecloud with curl and extract with `dpkg -x` into a
  prefix; `CFLAGS` / `BINDGEN_EXTRA_CLANG_ARGS` /
  `RUSTFLAGS -L` point the `vpp-plugin` build at it (no VPP
  source build). The plugin state in D2 is the ml-core
  `Engine` behind a mutex (control-plane access only; D3
  revisits this for the data path), and the plugin tracks
  the programmed policy-ID set itself because ml-core has
  no policy enumeration accessor. In the binary API,
  policy groups travel as fixed arrays (8 groups x 32
  labels, caps enforced by the handlers) and label details
  cap `sw_if_indexes` at 16, keeping every message
  fixed-size. The plugin was loaded into the extracted VPP
  binary in the sandbox and the full CLI programming/show
  cycle exercised live, including feature enable/disable
  on attach/detach.
- **D3 implementation notes (2026-12-04)**: the forwarding
  path is implemented. Three engineering choices worth
  recording:
  - The `vpp-plugin` crate's bindgen surface covers vlib
    and the feature machinery but not the FIB, the DPO
    stack or the ACL plugin's exported methods, so a small
    C shim (`src/shim.c`, compiled by build.rs with the
    same header path as the crate's own wrapper) bridges
    exactly those: ACL method-table init plus per-policy
    lookup contexts, the node's own FIB lookup (default
    gate: best-match entry's prefix length and the egress
    interface its forwarding chain resolves to), interface
    admin/link state, and per-link DPO construction (a
    SHARED fib path list over the link's next-hop/interface
    path, `fib_path_list_contribute_forwarding`, and
    `dpo_stack_from_node` from the `reflexion-fwabf` node -
    the resulting `dpoi_next_node` is a slot in the node's
    own next table, which is why the packet walker is a
    hand-written variant of the crate's generic feature
    walker rather than the walker itself). The plugin
    computes `FibInfo::via_label` from the egress interface
    with ml-core's existing accessors; ml-core needed no
    API changes for D3.
  - Locking deviates from the sketch above: the data path
    takes the plugin-state mutex once per frame instead of
    lock-free reads with per-worker counter shards. A
    worker holds it only for one frame dispatch and the
    control plane runs barrier-held, so it cannot deadlock;
    parallel workers serialise on the decision. This is the
    simplest correct model in the crate's framework and is
    to be revisited only if multilink throughput on
    many-core workers becomes a concern.
  - ACL semantics, chosen where the original is
    unpublished: a packet matches a policy only when a rule
    matches with the permit action (the classification ACLs
    the agent builds are permit rules); a policy whose ACL
    does not exist never matches, mirroring the ACL
    plugin's own policy-use semantics. The lookup context's
    ACL vector is set at policy-add time, so the ACL must
    exist by then for the vector to take (the agent creates
    ACLs before policies, as the original does); a policy
    re-add re-points it. Interface state is refreshed into
    the engine per frame for the interfaces the attached
    policies' links sit on, rather than via admin/link
    callbacks.
  - Sandbox verification reached: build against the real
    26.06 headers, plugin load alongside acl_plugin, the
    full CLI programming cycle (link add now constructs
    the DPO, link delete releases it), the ACL context
    path exercised against the real ACL plugin (its
    "ACL 3 not defined" diagnostic proves the vtable call
    chain), and the section 2.5 counter fields visible in
    the shows. Traffic injection is blocked in the Muse
    sandbox - tap creation fails with `ioctl(TUNSETIFF):
    Operation not permitted` despite uid 0, and the
    packet-generator interfaces accept creation but this
    build's stream-data grammar rejected every documented
    spec form tried - so per-packet counter movement,
    enforcement direction and fallback-under-traffic were
    NOT observed live; they rest on ml-core's unit tests
    (the decision logic) plus the live control plane, and
    move to D4 / Phase 6 on the user's VM together with
    real-NIC/DPDK forwarding, tunnel-loopback traffic and
    carrier-down failover.
- **D4-prep implementation notes (2026-12-04)**: the 27.02
  adaptation cost four fixes, none in plugin logic. (1)
  Upstream removed `vlibmemory` (library and headers); the
  `vpp-plugin` crate's build probe includes
  `<vlibmemory/api.h>`, and on failure the crate *silently*
  falls back to pregenerated 26.06 bindings with an empty
  `VPP_BUILD_VER` - the first 27.02 "build" was therefore
  not a 27.02 build at all, caught by inspecting the build
  output and DT_NEEDED. The declarations moved to
  `<vlib/api/api.h>`; bridged by a compat prefix (compat
  header + a `libvlibmemory.so` symlink to
  `libvlibapi.so.27.02`), no crate change. (2)
  `vlib_buffer_length_in_chain_slow_path` gained two
  optional out-parameters; the crate's own call site is
  patched in a vendored copy of `vpp-plugin` 0.3.0
  (`vendor/`, `[patch.crates-io]`, delta documented in its
  REFLEXION-PATCH.md - a documented minimal patch, not a
  silent fork). (3) `vl_msg_api_msg_config_t` lost
  `format_fn`/`tojson`/`fromjson`/`calc_size`; all 72
  compile errors were the generated initializers for those
  fields, fixed the same way in a vendored
  `vpp-plugin-api-gen` 0.2.1. Upstream now derives
  formatting/conversion from the message description
  tables, so wire-level binary-API behaviour under 27.02
  (endian conversion in particular) must be re-verified
  when the API client is exercised at D5. (4) `dpo_lock()`
  lost its `__clib_export` and is no longer exported by
  libvnet (a link-clean, load-fatal defect, caught by
  resolving every undefined symbol against the 27.02
  libraries); the shim now pins the contributed DPO with
  `dpo_copy()`. All other header drift was annotation-only
  (`__clib_export` additions, whitespace). Verified: build
  against the real 27.02 headers with the version pin
  recorded, clippy/fmt clean, ml-core tests unchanged, and
  the D2/D3 control-plane smoke repeated live on the
  extracted 27.02 binary (version report, link/policy/
  attach with feature enablement, quality and
  quality-requirements, delete cycle). The 27.02
  packet-generator grammar rejects the D3 stream spec the
  same way, so traffic injection stays blocked in the
  sandbox.

## 5. Agent-side changes

1. **Label registry** (new agent component, port of
   `FwMultilink`): name -> u8 ID allocation with reference
   counts and a vacant pool, links by device ID,
   `acl_index -> rule id`. Persisted inside the sync engine's
   applied state, so a restart keeps ID assignments stable.
   *Done in D5 (2026-12-04)*: `edge/agent/src/multilink.rs`
   (`LabelRegistry`, `MultilinkState`). The port keeps the
   original's pool discipline exactly: fresh IDs are handed
   out smallest-first, and a freed ID goes back at the front
   of the pool, so the most recently freed ID is reused
   first. Links are recorded by plan key (device ID, or
   `tunnel-<id>`); policies by management rule ID, with both
   `acl_index -> rule id` and `policy_id -> rule id` joins
   kept (the stats join uses the policy ID — see item 3).
   Policy IDs come from a monotonic counter starting at 1,
   never reused, as in the original translator. The state
   rides in `AppliedState.multilink` (`#[serde(default)]`, so
   pre-D5 state files load); the sync engine persists the
   target's state after a successful apply and the pre-sync
   state on failure paths.
2. **Translator fix** (done in D1, 2026-12-04): the previous
   `add_multilink_policy` flattened `action.links` to a bare
   label list and **lost the group structure and per-group
   order**. The plan line now carries groups, with the syntax
   fixed as:
   `multilink policy rule <id> priority <p> acl <tag> fallback
   <f> order <o> attach <lan-rx|wan-rx>
   override-default-route <b> class <class> groups
   <gorder>:<label,label>;<gorder>:<label,...>`
   where `<gorder>` is `priority`, `load-balancing` or
   `link-quality` (the request's `load-balance` spelling is
   canonicalized to `load-balancing`), and `-` renders a rule
   with no groups. The legacy flat label list becomes a single
   group with the policy-level order. Prefix-classified rules
   take the class profile `default`, as the original assigns
   them traffic class `default`. Interface/tunnel translation
   gained link programming: when an interface or a tunnel
   loopback carries `multilink.labels`, the plan gains
   `multilink link add <dev-id> labels <names> via <next-hop|?>
   if <vpp-if>` lines (tunnels use the key `tunnel-<id>` and
   the loopback as the interface), and removals gain the
   matching `multilink link del <key>` lines. The interface
   next hop is the request's gateway when present, else `?`
   for the applier to resolve; the tunnel next hop is the
   loopback address XOR 0.0.0.1, computed as in the original.
   `remove-multilink-policy` is no longer note-only: the
   request carries the add's params (the original replays the
   stored policy params), and each prefix-classified rule
   emits `multilink policy del rule <id> acl <tag>`.
3. **Applier (real VPP target)**: plan lines become the plugin's
   binary-API calls (or CLI during bring-up); attach sets are
   computed from the interface inventory exactly as in
   section 2.3. Statistics collection maps dumps through the
   registry (section 2.5) for the agent's stats reporting.
   *Done in D5 (2026-12-04)*: `MultilinkTarget`
   (`edge/agent/src/multilink.rs`) behind the sync engine's
   `PlanTarget`, with the wire mechanism behind the
   `FwabfTransport` trait (`edge/agent/src/fwabf.rs`). Like the
   bundled `FileTarget`, it converges VPP to the resulting
   plan of each sync (the trait's contract allows whole-plan
   targets to adopt it) and keeps the rest of the plan in the
   file record for the other sections' targets. Convergence
   rules: a policy whose classification rules alone changed
   is updated in place (`acl_add_replace` on its recorded
   index; policy ID and label references untouched); any
   other policy change deletes and recreates it under a
   fresh policy ID; a link whose label set changed is
   re-programmed after releasing the old set. On a transport
   error the recorded state rolls back to the pre-apply
   snapshot, the engine marks the sync failed, and the next
   full sync re-converges (the operations are
   replace-shaped, so re-convergence is idempotent).

   **Transport decision: the binary API is the primary
   transport** (`ApiTransport`, hand-rolled client in
   `edge/agent/src/vppapi.rs`); the CLI transport (`CliTransport`,
   via `vppctl`) is the bring-up path. The D4-prep
   carry-over — that 27.02 compile/load success did not
   prove wire behaviour — was justified; the wire protocol
   had to be measured (partly by tracing a working client,
   `vat2`). What the measurement found:

   - Framing is a 16-byte header (8 opaque bytes, the
     payload length as a big-endian `u32` at offset 8, 4
     zero bytes) around the big-endian message.
     `sockclnt_create` (ID 15) takes the magic
     `0xCEFAEDFE` in its context field and a fixed 64-byte
     name; its reply carries the message table as fixed
     66-byte records, from which all other IDs are resolved
     by base name. Dumps follow the classic pattern: dump
     request, then a client-sent `control_ping` with the
     same context terminates the details stream — the
     server sends no terminator of its own.
   - Two fixed-string traps: the acl plug-in's
     `acl_add_replace` tag is a fixed `u8[64]`, not a
     `vl_api_string_t`; and the plug-in api-gen renders
     `string class[64]` as `ApiFixedString<64>` (fixed
     64-byte NUL-padded), not a length-prefixed string.
     Both are honoured by the client.
   - A robustness finding for the vendored api-gen: its
     dispatch casts the received buffer to the message
     struct before any length validation, so an
     undersized `fwabf_policy_add_del` (sent during this
     measurement, with the length-prefixed class string)
     crashed VPP via the in-place endian swap running
     past the buffer. The agent therefore always sends
     messages at exactly the generated size. In
     production the agent is the only API client, but a
     malformed client can kill the dataplane — worth an
     upstream report.
   - With the encodings corrected, every message
     round-trips live on the extracted 27.02: ACL
     create/delete, link/policy/attach add-del, quality
     set and quality-requirements set, both dumps, both
     stats resets, and the interface dump.

   The CLI transport covers links, policies, attach,
   quality, and both dumps; it cannot create/replace/
   delete ACLs (this VPP build's acl plug-in exposes no
   ACL-creation CLI at all) or reset stats (the fwabf CLI
   has no reset commands) — those operations return a
   precise error there, so policies *without* a
   classification ACL work fully over the CLI, and
   ACL-carrying policies require the API transport.

   Statistics: `get-router-stats` is answered for the
   `path selection` type in the original's shape
   (`{rules: {<rule id>: {matched, applied, dropped,
   fallback}}, labels: {<name>: {hits, misses,
   enforced_hits, enforced_misses}}}`). One join differs
   from the original: this plug-in's `fwabf_policy_details`
   carries no `acl_index`, so rules join through
   `policy_id -> rule id` (the registry keeps the
   `acl_index -> rule id` map as well). Labels with no
   interface in use are skipped, as in the original; with
   `reset`, all recorded policies' and labels' counters
   are reset *before* the dump, the original's order.
   The attach-set inventory is derived from the plan
   (bridge members/BVIs, `lcp create` names, link-line
   interfaces) plus explicit registrations; see the
   deviation note in section 2.3.

## 6. Testing

- `ml-core` unit tests: selection order, fallback paths,
  override gate, quality eligibility, random-selection bounds,
  counter bookkeeping. No VPP needed.
- Translator golden tests: group structure preserved; link
  lines on labelled interfaces/tunnels; removal symmetry.
- CLI grammar fixtures: the original repo's multilink CLI test
  files replayed against the plugin CLI on a test VPP.
- VM smoke (Phase 6, user's VM): VPP `no-pci` + tap interfaces,
  plugin load, link/policy/attach programming, traffic in both
  directions, link-down fallback, quality-driven reselection,
  stats dump/reset. DPDK/NIC performance comparison is a
  separate later measurement (the crate reports near-C
  performance on its author's microbenchmark; we re-measure
  only if multilink throughput becomes a concern).

## 7. Phasing

- **D0** this design.
- **D1** `ml-core` + translator restructure (section 5.2) —
  fully doable inside Muse.
- **D2** plugin skeleton: node registration, `.api`, CLI,
  link/policy/attach/quality handlers against VPP 26.06
  headers; build check.
- **D3** forwarding path + counters (section 3) wired to
  `ml-core` — done 2026-12-04, with the sandbox caveat in
  the D3 notes of section 4 (control plane verified live,
  traffic injection blocked there).
- **D4** adaptation to the pinned 27.02 daily + VM traffic
  verification (Phase 6, user's VM required). The
  adaptation half (D4-prep) is done 2026-12-04 - build,
  triage and the control-plane smoke on 27.02, see the
  D4-prep notes in section 4; what remains is the VM
  traffic verification only.
- **D5** applier wiring and stats reporting in the agent
  (with the real PlanTarget work) — done 2026-12-04, see
  the D5 notes in section 5 (items 1 and 3). Verified live
  in the sandbox against the extracted 27.02 through the
  agent code path (an example harness driving the sync
  engine and target): full sync of a labelled interface +
  tunnel + prefix-classified policy, restart-noop over
  the persisted state, stats readback (all counters zero —
  traffic injection is blocked in the sandbox), staged
  retraction; the CLI transport verified the same way
  with an ACL-less plan. What remains is only the
  traffic-driven half, shared with D4's remainder: counter
  movement and quality-driven reselection under real
  traffic, on the user's VM.
- **D6** IPv6 (ML-02, patch 68, 2026-12-10) — a reflexion
  extension beyond the original, taken on the maintainer's
  decision: the plugin gains an ip6 attach/forwarding path,
  the agent programs the v6 surface and probes v6 tunnel
  peers with ICMPv6, and kernel multilink steers IPv6 in
  the `ip -6` rule/table space. Verified to the same level
  as D5 on both pinned trees (build, load smoke, API
  round-trip); live IPv6 traffic remains with D4's
  remainder (ML-01 / Phase 6). See section 10.

## 8. Decisions fixed by this design / still open

Fixed (recommendations adopted unless the user objects):
fwabf-compatible CLI/API surface; label allocation stays
agent-side; IPv4 only (superseded for IPv6 by the D6
extension, section 10); first build against VPP 26.06. The
quality selection is threshold eligibility only, with the
requirement table replaceable at runtime (user decisions
2026-12-03 and 2026-12-04), as in section 3.
The eligibility thresholds come from the per-class requirement
table in section 9, whose defaults are derived from ITU-T
G.1010 (user request 2026-12-04). A weighted-sum score mode
was considered and dropped the same day: the original formula
is unknown, and threshold eligibility is the documented
mainstream shape.

Open, to settle before or during D2: none blocking D1. The
27.02 adaptation cost was measured at D4-prep (2026-12-04):
one compat prefix, two one-point vendored crate patches,
one shim call site - no plugin logic changes.


## 9. Default quality requirements (ITU-T G.1010)

flexiWAN publishes no QBR formula and no per-application
requirement values; its documentation states only that the
decision "is fully autonomous and does not require any threshold
configuration" and that requirements are estimated from the
application's service class. The agent code matches that: an
application identification carries `category`, `serviceClass`
and `importance` only, no numeric requirements. The numeric
table therefore has to be supplied by this design, and the
defensible public source for it is ITU-T G.1010 (End-user
multimedia QoS categories), whose application categories the
flexiWAN service classes visibly mirror (the class list is
nearly identical to the RFC 4594 service classes, which are in
turn built on G.1010): telephony, broadcast-video, real-time,
signaling, network-control, low-latency, oam, high-throughput,
multimedia-conferencing, multimedia-streaming, default.

### 9.1 Source values (G.1010 Appendix I)

Audio/video (Table I.1): conversational voice - one-way delay
<150 ms preferred / <400 ms limit, delay variation <1 ms, loss
<3% PLR. Videophone - <150 ms preferred / <400 ms limit, loss
<1%, lip sync <80 ms. One-way video and high-quality streaming
audio - delay <10 s (buffered, not delay-critical), loss <1%.

Data (Table I.2): command/control <250 ms, loss zero.
Interactive games <200 ms, loss zero. Telnet <200 ms, loss
zero. Transaction services and web-browsing - response time
<2 s preferred / <4 s acceptable, loss zero. Bulk data -
<15 s preferred / <60 s acceptable, loss zero.

### 9.2 Operational conversion

G.1010 values are one-way, end-to-end (end systems included);
the plugin consumes tunnel measurements (ICMP RTT and loss,
jitter where available). Three conversions are applied, and
each deviation from the literal text is deliberate:

1. Delay thresholds are RTT values: 2x the G.1010 one-way
   *preferred* value. The 400 ms conversational *limit* is not
   used for eligibility - a conversation at 800 ms RTT is
   already unusable, and the preferred value is the one every
   vendor SLA class is built around.
2. G.1010 "zero loss" for data classes is a correctness
   requirement (achieved by retransmission), not a measurable
   path property. Operationally it becomes a 1% eligibility
   ceiling, with lowest-loss as the best-effort criterion, so
   loss still dominates selection for those classes.
3. G.1010 delay variation (<1 ms) targets end-system playout,
   not path comparison; no WAN path would ever qualify. The
   operational jitter ceiling for conversational classes is
   10 ms, the value used in common SD-WAN SLA classes.
4. Classes whose G.1010 delay is a *response time* in seconds
   (web, transactions, bulk, streaming) get no delay threshold:
   path RTT differences of tens of ms are noise against a 2 s
   page budget. Delay is non-binding for them; loss decides.
   For high-throughput this is also the right proxy, since TCP
   throughput collapses with loss long before RTT matters.

### 9.3 Default requirement table

Thresholds are eligibility ceilings for `sla` mode, measured
on the smoothed monitor values; `metric` is the best-effort
criterion used when no link is eligible (and the tie-break
direction in general). A dash means non-binding.

| service class | G.1010 basis | RTT (ms) | loss (%) | jitter (ms) | metric |
|---|---|---|---|---|---|
| telephony | conversational voice | 300 | 3 | 10 | loss |
| multimedia-conferencing | videophone | 300 | 1 | 10 | loss |
| real-time | interactive games / conversational video | 400 | 1 | 20 | loss |
| signaling | command/control | 500 | 1 | - | loss |
| network-control | command/control | 500 | 1 | - | loss |
| oam | command/control | 500 | 1 | - | loss |
| low-latency | telnet / interactive games | 400 | 1 | - | delay |
| multimedia-streaming | one-way video | - | 1 | - | loss |
| broadcast-video | one-way video | - | 1 | - | loss |
| high-throughput | bulk data | - | 1 | - | loss |
| default | web-browsing | - | 1 | - | loss |

### 9.4 How the table is used

- A policy rule selects a class profile: new optional
  `class <service-class>` argument on `fwabf policy add`
  (default `default`). The agent sets it from the rule's
  traffic classification when the rule maps to a single
  service class, and leaves `default` otherwise. This is an
  extension beyond the original CLI; the original presumably
  keyed the same idea off the per-flow application metadata
  inside the closed plugin, which cannot be reproduced.
- A link is eligible for the profile when every binding
  metric is at or under its ceiling; selection among eligible
  links and the no-eligible-link case follow section 3.
- The whole table is runtime-replaceable through the
  quality-policy configuration (`fwabf quality-requirements
  class <name> [rtt <ms>] [loss <pct>] [jitter <ms>]
  [metric loss|delay]`), consistent with the user's decision
  that the quality policy be configurable. The manage-side UX
  stays threshold-free, as flexiWAN documents it; the table
  ships as built-in defaults, not as user-facing settings.
- Eligibility changes require 3 consecutive evaluations
  (hysteresis against flapping, one of the documented QBR
  goals); the monitor's window averaging already smooths the
  inputs.
- A policy may override its class profile field by field
  (ML-03, section 11): the effective profile the eligibility
  test uses is the class profile with the policy's override
  merged over it. The table itself, and every policy without
  an override, behave exactly as above.

## 10. D6 implementation notes: IPv6 (ML-02, patch 68)

This section records a **reflexion extension beyond the
original**. fwabf is IPv4-only — `fwabf attach ip4` is its
only attach form, its links carry IPv4 next hops, and the
original agent never renders an IPv6 multilink rule. The
maintainer decided on 2026-12-10 to extend reflexion's
multilink to IPv6 anyway (register item ML-02). Nothing in
this section is parity, and the v6 surface is reflexion's
own design; where a choice had no original to follow, the
rule chosen is stated.

### 10.1 ml-core

Eligibility was already family-agnostic; the family lived
only in the link's next hop. `Link.next_hop` is now
`IpAddr`, a `Family` enum names the two families, the
attach table and the statistics are keyed per family, and
`decide()` only ever selects a link whose next hop's
family matches the packet's (a v6 packet is never steered
over a v4 link or vice versa). The pre-existing accessors
keep their IPv4 meaning; parallel `*6` accessors and
family-explicit `*_in` forms were added.

### 10.2 Plugin

- A second feature registration on the `ip6-unicast` arc
  (`runs_before: ["ip6-lookup"]`), beside the unchanged
  `ip4-unicast` one. The node dispatches on the packet's
  version nibble: the destination field (offset/length),
  the FIB (an `ip6_fib` lookup shim beside the v4 one),
  and the ACL match's `is_ip6` flag follow the family.
  One ACL lookup context serves both families — the ACL
  plugin's own match takes the family as an argument.
- Links are family-polymorphic: `fwabf_link_add_del`
  still carries a 4-byte next hop; the new
  `fwabf_link6_add_del` carries 16 bytes. A link's DPO is
  built in its family's unicast rewrite chain.
- The `.api` surface is **purely additive**: no existing
  message changed, so the v4 binary surface (message IDs,
  field layouts, CRCs) is byte-identical for existing
  consumers. The additions are `fwabf_link6_add_del`,
  `fwabf_attach6_add_del`, and parallel dump/reset pairs
  (`fwabf_policy6_dump`/`details`,
  `fwabf_label6_dump`/`details`,
  `fwabf_policy6_reset_stats`,
  `fwabf_label6_reset_stats`). Policy definitions are
  shared between the families — a policy's rules may
  carry prefixes of either family, and one ACL holds
  both; what is per-family is the *attach* (which arc a
  policy is evaluated on) and the *counters* (kept apart
  so each family's dump reports its own traffic; the
  agent's stats merge sums the two, because the
  management stats shape has no family dimension).
- CLI mirrors the API: `fwabf attach ip6 add|del ...`,
  `show fwabf policy6`, `show fwabf label6`. The CLI
  transport's known limits (ML-06) apply to the v6 forms
  identically.
- Verification (2026-12-10, both pinned trees — 26.06
  and the 27.02 daily): build, CLI load smoke (attach on
  both arcs visible in `show feature`, family-split label
  dumps, detach returning both arcs to none), and a
  binary-API probe exercising all six new messages plus
  a v4 regression pass in the probe5 shape. No live IPv6
  traffic was forwarded; that remains ML-01 / Phase 6.

### 10.3 Agent

- `AclRule` prefixes are `(IpAddr, len)`; the wire form
  is unchanged (the af flag already encoded the family,
  the record stays 48 bytes). A plan ACL line with an
  IPv6 prefix now parses and programs instead of being
  silently dropped by the VPP target.
- The multilink target attaches a policy on the arc(s)
  its rules need: a rule set's families are computed from
  its prefixes (an empty rule set keeps the historical
  IPv4-only attach), both arcs are reconciled
  independently, and a rule-set edit that changes family
  moves the attach. The applied state records the v6
  attach set beside the v4 one (defaulted, so older state
  files load).
- The ML-07 quality monitor probes a link's peer with
  ICMPv6 echo (type 128/129) when the peer address is
  IPv6, over a raw ICMPv6 socket (the kernel computes
  the checksum, as the protocol requires); the IPv4 path
  is untouched. A tunnel's monitor peer is derived from
  its routing loopback by the translator's pairing rule,
  which the extension generalises to IPv6 (the low bit of
  the 128-bit address flips — the peer of a /127 pair),
  so every tunnel type that renders for IPv4 renders a
  v6 peer the same way; no tunnel type needed a counted
  degradation.
- The translator already carried IPv6 prefixes verbatim
  into the plan's ACL/policy lines; with the targets
  fixed, an IPv6 multilink rule now renders and programs
  end to end instead of being noted away downstream.

### 10.4 Kernel multilink

A rule whose classification prefix is IPv6 steers in the
`ip -6` rule/table space with the same discipline as
IPv4: the same priority/table band, but slots allocated
**per family** (the kernel's two rule spaces are
independent, so a v4 rule and a v6 rule each take their
family's slot 0; the band capacity is likewise per
family). Selections only name links of the rule's own
family, the override-default-route gate reads the main
table's default route of the rule's family, and the
fail-safe is unchanged (stale quality is never used;
sustained reconcile failure retracts both families'
bands). The persisted rule record gains a defaulted `v6`
flag, so state written before the extension loads as the
IPv4 set it was. The two standing kernel disclosures are
unchanged and apply per family: load-balancing is ECMP
(flow hash, not per-packet), and wan-rx rules have no
route-level expression (counted, ED-07). Cradle steering
remains unimplemented for both families (ED-08).

### 10.5 What did not extend

- Application identification (ED-11) rules remain
  IPv4-only: the translator rejects a non-IPv4 rule
  prefix with an explicit conversion error, as before.
  That is a different verb family from multilink
  policies and was not part of ML-02's scope.
- Link monitors (ED-15) keep their IPv4 target lists;
  their definitions come from the management side, whose
  own shape is IPv4.

## 11. Per-policy quality-requirement overrides (ML-03, patch 69)

This section records a **reflexion extension beyond the
original**, like section 10. Ground truth, checked before
implementing: neither the fork's multilink policy model
(backend `mlpolicies` — name, priority, enabled,
classification with appId/category/serviceClass/importance,
action) nor the `add-multilink-policy` job it sends the
device, nor the original agent's translation of that job,
carries per-policy numeric quality thresholds. There was
nothing to wire up; the configuration field, the plan
token, the plugin messages and the CLI form below are all
reflexion's own surface, and the management side remains
threshold-free exactly as flexiWAN documents it (the
extension field is accepted in the device job shape, but
no management UI produces it).

### 11.1 Semantics

An override is a **partial profile merged field by field**
over the policy's class profile (section 9.3), not a
replacement profile. Each ceiling is tri-state: absent
inherits the class ceiling, a number replaces it, and an
explicit non-binding marker removes that metric from the
policy's eligibility test. The best-effort ranking metric
likewise inherits unless overridden. The merged result is
the policy's *effective profile*; eligibility, ranking and
the no-eligible-link best-effort fallback all read it, in
both address families (the override belongs to the policy
definition, which the families share — section 10.2).
With no override the effective profile is the class
profile itself, so existing behaviour is unchanged.

Ceilings must be finite and non-negative, and a loss
ceiling at most 100 (a larger value is an error, not a
silent way to unbind — the non-binding form exists for
that). An empty override is normalised to no override.
Setting or clearing an override drops that policy's
eligibility hysteresis state, so the new ceilings take
effect from the next evaluation instead of after three
evaluations under the old ones. Clearing returns the
policy to the class profile exactly.

### 11.2 Surfaces

- **Configuration**: an optional `qualityRequirements`
  object on a multilink rule —
  `{"rttMs": 120, "lossPct": null, "jitterMs": 5,
  "metric": "delay"}` — where a number replaces the
  ceiling, JSON `null` makes the metric non-binding, an
  absent field inherits, and an absent/`null`/empty
  object is no override. Unknown keys, wrong types and
  out-of-range values are conversion errors, including on
  rules that later degrade with a note (a malformed
  override is never silently dropped).
- **Plan**: the policy line gains a trailing
  `requirements <token>` pair (`-` for none, otherwise
  `rtt=120,loss=none,metric=delay` in fixed field order).
  The pre-extension 20-token line still parses as no
  override, so persisted plans converge unchanged.
- **Plugin binary API**: purely additive, as in section
  10.2 — `fwabf_policy_quality_requirements_set`
  (`is_add` 0 clears; per-ceiling override/has flag pairs
  carry the tri-state) and a dump pair
  (`fwabf_policy_quality_requirements_dump`/`details`)
  reporting each policy's override beside its effective
  merged profile. No existing message changed.
- **Plugin CLI**: `fwabf quality-requirements policy <id>
  [rtt <ms>|none] [loss <pct>|none] [jitter <ms>|none]
  [metric loss|delay|jitter]` and `... policy <id> clear`,
  beside the existing `class` form. The forms differ in
  meaning and the help says so: the class form edits the
  stored class profile field by field, the policy form
  stores the partial override itself. `show fwabf
  quality-requirements` lists each override with its
  effective profile, and `show fwabf policy` names it.
- **Agent**: the multilink target programs the override
  after policy creation and records it in the applied
  state (serde-defaulted, so older state loads as no
  override); an override-only change is applied in place
  — same policy ID, ACL and attachments, like a
  rules-only change — and removing it clears in place.
  Both transports carry it (binary API primary, CLI
  fallback; ML-06's CLI limits do not cover this form).
- **Kernel multilink**: the same override rides the rule
  record (defaulted for older persisted state) into the
  shared ml-core eligibility logic, so kernel steering
  selects under the effective profile exactly as the VPP
  form does. An override change rebuilds the steering
  engine through the existing desired-set fingerprint,
  which resets hysteresis — the same effect as the
  plugin-side hysteresis drop on set/clear. Cradle
  steering remains unimplemented (ED-08), override
  included.

### 11.3 Incidental fix: `f64` wire order

Verifying the new dump exposed a pre-existing wire bug:
VPP's binary API does not byte-swap `f64` fields (the
generated endian conversion is a no-op for them), so they
travel in host byte order over the local socket. The
agent encoded them big-endian like the integer fields, so
every quality value and class ceiling it fed the plugin
arrived byte-swapped. The agent's `f64` writer now emits
host (little-endian) order, matching the generated
conversion on both pinned trees; this fixes
`fwabf_quality_set` and `fwabf_quality_requirements_set`
alongside the new message.

### 11.4 Verification

2026-12-10, both pinned trees (26.06 and the 27.02
daily): plugin build, CLI load smoke (set, effective
profile in `show fwabf quality-requirements`, non-binding
ceiling, clear, unknown-policy and out-of-range errors),
and a binary-API probe (set/dump/clear round-trip with
the effective profile asserted at each step, invalid
ceiling and unknown policy rejected). The eligibility
outcome change itself is asserted where the decision
logic lives: ml-core tests (an override flips the winner,
clearing restores it, both families) and a kernelml
steering test. No live traffic was forwarded; that
remains ML-01 / Phase 6.
