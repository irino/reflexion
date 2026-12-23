# vpp-plugin-multilink

The `reflexion-fwabf` VPP plugin: reflexion's fwabf-equivalent
multilink feature node, written in Rust with the `vpp-plugin`
crate (0.3.0) on top of the VPP-independent `ml-core` crate.
Design: `docs/edge/phase5/phase5-multilink-node-design.md`
sections 2–4 and 9 (in the repository root).

State: D4-prep. The build now targets the pinned VPP 27.02
daily (see Building below); the node is registered on the `ip4-unicast`
feature arc in the ABF position (runs before `ip4-lookup`)
and implements the design section 3 forwarding path: the
attached policies are evaluated in attach-priority order
with ACL matching through the VPP acl plugin, the node's
own FIB lookup drives the default-route gate, `ml-core`
decides, and the chosen link's load-balance DPO (built once
at link add by a small C shim, `src/shim.c`, which also
bridges the ACL plugin's method table and the FIB calls
the `vpp-plugin` crate's bindgen surface does not cover) is
imposed ABF-style. The section 2.5 counters
(policy matched/applied/dropped/fallback, label
hits/misses/enforced) are counted in `ml-core` and shown by
the CLI and the binary API. The full control surface is
implemented — the `fwabf` CLI (`link`, `policy`, `attach
ip4`, `quality`, `quality-requirements`, plus `show fwabf
…`) and the binary API in `reflexion_fwabf.api` (control
messages and the stats dump/reset). Attaching a policy
enables the feature on the interface; detaching the last
one disables it. The plugin state sits behind one mutex
taken once per frame on the data path (design section 4,
D3 notes).

D6 (ML-02, patch 68, 2026-12-10): IPv6, a reflexion
extension beyond the IPv4-only original. The node is also
registered on the `ip6-unicast` arc (before `ip6-lookup`)
and dispatches on the packet's version nibble; links may
carry IPv6 next hops (`fwabf link … via <v6-address>`,
programmed over the new `fwabf_link6_add_del` binary
message), policies attach per family (`fwabf attach ip6
…`), and the v6 counters have parallel dump/reset
messages and `show fwabf policy6` / `label6` CLI forms.
The `.api` additions are purely additive — every existing
message is unchanged. Verified 2026-12-10 on both pinned
trees (26.06 and the 27.02 daily): build, CLI load smoke
(both arcs, family-split label dumps, detach), and a
binary-API round-trip of all six new messages plus a v4
regression pass. Design section 10 has the full record.
Live IPv6 traffic remains D4 / Phase 6, like the rest.

F57 (patches 183-185, maintainer decision 2026-12-24
option A): quality is per family. A dual-stack
interface's IPv4 and IPv6 gateways are distinct probe
targets, so the plug-in gains the additive
`fwabf_quality6_set` binary message and
`fwabf quality ip6` CLI form beside the existing
IPv4 forms (every existing message unchanged), and
`ml-core` judges a link by its own family's sample.
Probed on the pinned VPP 27.02 (CLI and binary-API
quality6 set/re-set, link6 add/re-add via a link-local
next hop, label6 dump, link6 delete); the live IPv6
steering leg is tranche 24.

ML-03 (patch 69, 2026-12-10): per-policy
quality-requirement overrides, also a reflexion
extension — neither the fork's multilink policy model
nor the original agent carries per-policy numeric
thresholds. A policy may carry a partial profile merged
field by field over its class profile (each ceiling
inherits, is replaced, or is made non-binding; the
ranking metric likewise), applied to that policy's
eligibility in both families. Surfaces:
`fwabf quality-requirements policy <id> [rtt|loss|jitter
<value>|none] [metric ...]` / `... clear` beside the
existing `class` form, `show fwabf quality-requirements`
listing each override with its effective merged profile,
and two purely additive binary messages
(`fwabf_policy_quality_requirements_set` plus a
dump/details pair). Verified 2026-12-10 on both pinned
trees: build, CLI smoke (set / effective profile /
non-binding / clear / error cases) and a binary-API
set/dump/clear round-trip. The dump also exposed that
VPP does not byte-swap `f64` API fields; the agent's
writer was fixed to host order in the same patch (it had
been feeding byte-swapped quality values and ceilings).
Design section 11 has the full record. Live traffic
remains ML-01 / Phase 6.

Carrier-down failover (patch 172, maintainer decision
2026-12-23, option (a)): on the AF-XDP plane the VPP
hardware link flag does not follow the host netdev's
carrier (Phase 6 tranches 20/21: carrier down, label
hits kept rising on the down WAN), so the agent feeds
the host carrier per interface through the new
`fwabf_link_state_set` binary message / `fwabf
link-state <interface> up|down|clear` CLI (additive
`.api` messages, with a `fwabf_link_state_dump` /
`show fwabf link-state` readback carrying age and
freshness). The datapath supplies the selection engine
`hw_link_up AND host_carrier_up` while the feed is
fresh; a feed stale by 5 s (`ml_core::CarrierFeed`)
falls back to the hardware flag alone, so a dead
feeder cannot pin a stale state, and a fed up never
resurrects a hardware down. Unfed interfaces (DPDK,
where the hardware flag already is the carrier) behave
exactly as before. The agent-side feeder is patch 173;
the live timed failover leg is Phase 6 tranche 22
(P6-09b), not yet run.

## Building

The `vpp-plugin` crate binds against the VPP headers on the
C compiler's include path and links the VPP libraries. The
in-tree build targets **VPP 27.02** — the fdio/master daily
the Edge Ansible pins, `27.02-rc0~975-g84d995637` (Ubuntu
resolute packages). (For 26.06 use the pre-D4 tree, D3 state:
the vendored crates described below are 27.02-only.)

Three 27.02 incompatibilities had to be bridged (D4-prep,
2026-12-04):

1. **Upstream removed `vlibmemory`** — the library and its
   headers are gone; the declarations the `vpp-plugin`
   crate's `vlib_wrapper.h` expects from
   `<vlibmemory/api.h>` now live in `<vlib/api/api.h>`
   (functions in `libvlib`, `my_api_main` in `libvlibapi`).
   Bridged by a compat prefix, outside the crates: a
   `vlibmemory/api.h` that includes `<vlib/api/api.h>`, and a
   `libvlibmemory.so` symlink to `libvlibapi.so.27.02` so
   the crate's `-lvlibmemory` link succeeds (the recorded
   DT_NEEDED is `libvlibapi.so.27.02`; the two `vl_api_*`
   symbols resolve from `libvlib` at load). Beware the
   failure mode without the compat include: the crate's
   build script silently falls back to pregenerated 26.06
   bindings and an empty `VPP_BUILD_VER`, producing a `.so`
   that is *not* a 27.02 build — check for
   `cargo:rustc-env=VPP_PLUGIN_VPP_BUILD_VER=27.02-...` in
   the build output.
2. **`vlib_buffer_length_in_chain_slow_path` gained two
   optional out-parameters** — fixed in the vendored
   `vpp-plugin` copy (`../../vendor/vpp-plugin-0.3.0`, wired in
   via `[patch.crates-io]`; see its REFLEXION-PATCH.md).
3. **`vl_msg_api_msg_config_t` lost four fields**
   (`format_fn`, `tojson`, `fromjson`, `calc_size`) — fixed
   in the vendored `vpp-plugin-api-gen` copy
   (`../../vendor/vpp-plugin-api-gen-0.2.1`, see its
   REFLEXION-PATCH.md). Wire-level binary-API behaviour
   under 27.02 was re-verified at D5: every message
   round-trips live through the agent's client (see the
   multilink design, section 5.3).
4. **`dpo_lock()` is no longer exported by `libvnet`** —
   fixed in this crate's `src/shim.c`, which now pins the
   contributed forwarding DPO with `dpo_copy()` (exported in
   both versions, same lock semantics).

Build with an extracted prefix:

```
# .debs from packagecloud fdio/master (Ubuntu resolute),
# 27.02-rc0~975-g84d995637, downloaded with curl -L and
# extracted with dpkg -x into $PREFIX
# compat prefix ($COMPAT): include/vlibmemory/api.h as in
# item 1 above, lib/libvlibmemory.so ->
# $PREFIX/usr/lib/x86_64-linux-gnu/libvlibapi.so.27.02
export LIBCLANG_PATH=/usr/lib/llvm-18/lib   # bindgen
export CFLAGS="-I$COMPAT/include -I$PREFIX/usr/include"
export BINDGEN_EXTRA_CLANG_ARGS="-I$COMPAT/include -I$PREFIX/usr/include"
export RUSTFLAGS="-L native=$COMPAT/lib -L native=$PREFIX/usr/lib/x86_64-linux-gnu"
cargo build --release
# -> target/release/libvpp_plugin_multilink.so
```

clang/libclang (for bindgen) come from the distribution
(`apt-get install clang libclang-dev`).

Verified 2026-12-04 in the Muse sandbox with the extracted
prefix above: the build pins `VPP_BUILD_VER` to
`27.02-rc0~975-g84d995637`, every undefined symbol resolves
against the 27.02 libraries, the plugin loads into that VPP
binary, `reflexion-fwabf` appears on `ip4-unicast`, and the
CLI programming/show cycle works end to end (link, policy,
attach with feature enablement, quality,
quality-requirements with the G.1010 table, delete cycle).
The 26.06 verification (D2/D3) reached the same points on
`26.06.0-36~ga342aed52`. Traffic injection is blocked in
that sandbox (tap creation: `ioctl(TUNSETIFF): Operation
not permitted`; the packet-generator's stream-data grammar
rejects the documented spec forms on both builds), so
per-packet counter movement and enforcement under traffic
remain D4 / Phase 6 on the user's VM, together with
real-NIC/DPDK forwarding, tunnel-loopback traffic and
carrier-down failover.
