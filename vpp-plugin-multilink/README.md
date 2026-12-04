# vpp-plugin-multilink

The `reflexion-fwabf` VPP plugin: reflexion's fwabf-equivalent
multilink feature node, written in Rust with the `vpp-plugin`
crate (0.3.0) on top of the VPP-independent `ml-core` crate.
Design: `phase5-multilink-node-design.md` sections 2–4 and 9.

State: D3. The node is registered on the `ip4-unicast`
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

## Building

The `vpp-plugin` crate binds against the VPP headers on the
C compiler's include path and links the VPP libraries, so
the build needs VPP 26.06 development files — either a
system install of the fdio packages (`vpp`, `vpp-dev`,
`libvppinfra`, `libvppinfra-dev`, `vpp-plugin-core`), where
no environment is needed at all, or an extracted prefix:

```
# .debs from packagecloud fdio/2606 (Ubuntu noble), e.g.
# 26.06.0-36~ga342aed52, downloaded with curl -L and
# extracted with dpkg -x into ~/workspace/vpp2606/root
export LIBCLANG_PATH=/usr/lib/llvm-18/lib   # bindgen
export CFLAGS="-I$PREFIX/usr/include"
export BINDGEN_EXTRA_CLANG_ARGS="-I$PREFIX/usr/include"
export RUSTFLAGS="-L native=$PREFIX/usr/lib/x86_64-linux-gnu"
cargo build --release
# -> target/release/libvpp_plugin_multilink.so
```

clang/libclang (for bindgen) come from the distribution
(`apt-get install clang libclang-dev`).

Verified 2026-12-04 in the Muse sandbox with the extracted
prefix above: the build pins `VPP_BUILD_VER` to
`26.06.0-36~ga342aed52`, the plugin loads into that VPP
binary, `reflexion-fwabf` appears on `ip4-unicast` before
`ip4-lookup`, and the CLI programming/show cycle works end
to end (link add/delete now also builds/releases the link
DPO, ACL-backed policy add exercises the real acl plugin's
context calls, quality and quality-requirements program and
display). Traffic injection is blocked in that sandbox
(tap creation: `ioctl(TUNSETIFF): Operation not
permitted`; the packet-generator's stream-data grammar
rejects the documented spec forms), so per-packet counter
movement and enforcement under traffic are D4 / Phase 6 on
the user's VM, together with real-NIC/DPDK forwarding,
tunnel-loopback traffic and carrier-down failover.
