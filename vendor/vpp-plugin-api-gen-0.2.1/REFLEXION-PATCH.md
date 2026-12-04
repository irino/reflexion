# Vendored copy of vpp-plugin-api-gen 0.2.1 — reflexion D4-prep patch

This is a verbatim copy of the crates.io release
`vpp-plugin-api-gen 0.2.1`, vendored for the VPP 27.02
adaptation (Phase 5 D4-prep, 2026-12-04) and wired in through
`[patch.crates-io]` in `vpp-plugin-multilink/Cargo.toml`,
alongside the vendored `vpp-plugin` (see its
REFLEXION-PATCH.md). It is **not** a silent fork: every change
relative to the upstream release is listed here, and the
vendored copy is 27.02-only.

Changes vs upstream 0.2.1:

1. `src/lib.rs`: the three `vl_msg_api_msg_config_t`
   initializers the generator emits (caller, reply and stream
   messages) no longer set `format_fn`, `tojson`, `fromjson`
   or `calc_size`. VPP 27.02 removed those four fields from
   `vl_msg_api_msg_config_t` (`vlibapi/api_common.h`); upstream
   now derives formatting/conversion from the message
   description tables instead of per-message function
   pointers. The per-message `_format` / `_calc_size` functions
   are still generated (harmless dead code in the generated
   bindings) — only the struct initializers changed.
   Wire-level binary-API behaviour under 27.02 (endian
   conversion in particular) must be re-verified when the API
   client is exercised at D5.

If upstream publishes a 27.02-capable release, drop this
directory and the `[patch.crates-io]` entry and go back to the
crates.io dependency.
