# Vendored copy of vpp-plugin 0.3.0 — reflexion D4-prep patch

This is a verbatim copy of the crates.io release `vpp-plugin 0.3.0`
(the only release line, and it supports only VPP 26.06), vendored
for the VPP 27.02 adaptation (Phase 5 D4-prep, 2026-12-04) and
wired in through `[patch.crates-io]` in
`vpp-plugin-multilink/Cargo.toml`. It is **not** a silent fork:
every change relative to the upstream release is listed here,
and the vendored copy is 27.02-only — for a 26.06 build, use the
pre-D4 tree (D3 state), which takes `vpp-plugin` from crates.io.

Changes vs upstream 0.3.0:

1. `src/vlib/buffer.rs` (`Buffer::length_in_chain`): pass
   `NULL, NULL` for the two optional out-parameters
   (`vlib_buffer_t **b_last`, `u16 *count`) that VPP 27.02 added
   to `vlib_buffer_length_in_chain_slow_path`. NULL/NULL is the
   documented "don't care" form (see
   `vlib_buffer_length_in_chain_lb` in `vlib/buffer_funcs.h`).

Nothing else is changed. The other two 27.02 incompatibilities
(the removal of `vlibmemory` and of `<vlibmemory/api.h>`) are
handled outside this crate, by the compat include/lib prefix
documented in `vpp-plugin-multilink/README.md`, so they do not
appear here.

If upstream publishes a 27.02-capable release, drop this
directory and the `[patch.crates-io]` table and go back to the
crates.io dependency.
