# vpp-plugin-multilink

The `reflexion-fwabf` VPP plugin: reflexion's fwabf-equivalent
multilink feature node, written in Rust with the `vpp-plugin`
crate (0.3.0) on top of the VPP-independent `ml-core` crate.
Design: `phase5-multilink-node-design.md` sections 2–4 and 9.

D2 state: the node is registered on the `ip4-unicast` feature
arc in the ABF position (runs before `ip4-lookup`) and passes
packets through; the full control surface is implemented —
the `fwabf` CLI (`link`, `policy`, `attach ip4`, `quality`,
`quality-requirements`, plus `show fwabf …`) and the binary
API in `reflexion_fwabf.api` (control messages and the
section 2.5 stats dump/reset). Attaching a policy enables
the feature on the interface; detaching the last one
disables it. The forwarding decision itself is D3.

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
to end (link/policy/attach/quality-requirements, feature
enable on attach and disable on detach). Runtime traffic
verification is D4 / Phase 6 on the user's VM.
