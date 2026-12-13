#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Build the reflexion VPP plugins for the edge tarball
# (F6, Phase 6 tranche 1: the plugins were in neither the
# release tarball nor the Edge Ansible deployment, so a
# deployed VPP never loaded them).
#
# Usage: scripts/build-vpp-plugins.sh OUTPUT_DIR [VERSION]
#
#   OUTPUT_DIR  Where the plugin .so files and
#               manifest.json land (the edge tarball's
#               vpp-plugins/ directory).
#   VERSION     The reflexion lockstep version recorded
#               in the manifest (default: the agent
#               crate's version).
#
# The plugins are built against an extracted pinned VPP
# tree — the .deb set the Edge Ansible pins, extracted
# with dpkg -x — named by REFLEXION_VPP_PREFIX:
#
#   REFLEXION_VPP_PREFIX=$HOME/vpp2702/root \
#       scripts/build-vpp-plugins.sh dist/vpp-plugins
#
# A VPP plugin only loads into the exact VPP build it was
# compiled against, so the manifest records that build
# (VPP_BUILD_VER from the prefix) and each plugin's
# sha256; the Edge Ansible refuses a manifest whose
# vpp_version differs from its vpp_version pin, before
# restarting anything. Both .so files are also checked
# to actually carry the version string — the multilink
# crate's build can silently fall back to pregenerated
# bindings for another VPP (see
# edge/vpp-plugin-multilink/README.md), and such a .so
# must never ship labelled as this build.
#
# Building needs, beyond the prefix: gcc, python3 with
# ply (vppapigen), clang/libclang (bindgen; LIBCLANG_PATH
# honoured, otherwise /usr/lib/llvm-*/lib is probed).
#
# When the packaging environment cannot build the
# plugins, REFLEXION_SKIP_VPP_PLUGINS=1 is the explicit
# opt-out: no .so files are produced and the manifest
# declares the omission (skipped: true, with the
# reason), so the tarball never silently lacks them.
# With neither variable set the script fails. The
# GitHub release workflow does not opt out: it fetches
# the pinned tree with scripts/fetch-pinned-vpp.sh and
# builds the plugins itself (OP-07f).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

out_dir="${1:?usage: build-vpp-plugins.sh OUTPUT_DIR [VERSION]}"
mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"

version="${2:-}"
if [ -z "$version" ]; then
    version="$(awk '
        /^\[package\]/ { in_package = 1; next }
        /^\[/          { in_package = 0 }
        in_package && /^version[[:space:]]*=/ {
            gsub(/[" ]/, "", $3); print $3; exit
        }' edge/agent/Cargo.toml)"
fi
version="${version#v}"

prefix="${REFLEXION_VPP_PREFIX:-}"
skip="${REFLEXION_SKIP_VPP_PLUGINS:-}"

if [ -n "$prefix" ] && [ "$skip" = "1" ]; then
    echo "error: REFLEXION_VPP_PREFIX and REFLEXION_SKIP_VPP_PLUGINS=1" >&2
    echo "are both set; choose building the plugins or skipping them" >&2
    exit 1
fi

# The manifest is the contract with the Edge Ansible:
# which plugin files ship, the VPP build they were
# compiled against, and their checksums — or an explicit
# declaration that they were skipped and why.
write_manifest() {
    # $1 = vpp_version or empty, $2 = skipped true/false,
    # $3 = skip reason or empty; plugin entries are read
    # from the files already in the output directory.
    python3 - "$out_dir" "$version" "$1" "$2" "$3" <<'PY'
import hashlib
import json
import os
import sys

out_dir, version, vpp_version, skipped, reason = sys.argv[1:6]
features = {
    "reflexion_lannat_plugin.so": "lan-nat",
    "reflexion_fwabf_plugin.so": "multilink",
}
plugins = []
if skipped != "true":
    for name in sorted(features):
        path = os.path.join(out_dir, name)
        digest = hashlib.sha256()
        with open(path, "rb") as handle:
            for chunk in iter(lambda: handle.read(1 << 20), b""):
                digest.update(chunk)
        plugins.append(
            {"file": name, "feature": features[name], "sha256": digest.hexdigest()}
        )
manifest = {
    "reflexion_version": version,
    "vpp_version": vpp_version or None,
    "plugins": plugins,
    "skipped": skipped == "true",
    "skip_reason": reason or None,
}
with open(os.path.join(out_dir, "manifest.json"), "w") as handle:
    json.dump(manifest, handle, indent=2)
    handle.write("\n")
PY
}

if [ "$skip" = "1" ]; then
    write_manifest "" "true" \
        "REFLEXION_SKIP_VPP_PLUGINS=1: the packaging environment did not build the VPP plugins (no pinned VPP tree); a VPP data plane deployed from this tarball has no LAN NAT / multilink plugin until they are built and deployed separately"
    echo "vpp plugins: SKIPPED (REFLEXION_SKIP_VPP_PLUGINS=1); manifest declares the omission"
    cat "$out_dir/manifest.json"
    exit 0
fi

if [ -z "$prefix" ]; then
    echo "error: cannot build the reflexion VPP plugins:" >&2
    echo "REFLEXION_VPP_PREFIX is not set. Point it at an extracted" >&2
    echo "pinned VPP tree (the .deb set the Edge Ansible pins," >&2
    echo "extracted with dpkg -x), e.g." >&2
    echo "  REFLEXION_VPP_PREFIX=\$HOME/vpp2702/root $0 $out_dir" >&2
    echo "or set REFLEXION_SKIP_VPP_PLUGINS=1 to package without" >&2
    echo "them explicitly (the manifest will declare the omission)." >&2
    exit 1
fi
prefix="$(cd "$prefix" && pwd)"

version_header="$prefix/usr/include/vpp/app/version.h"
if [ ! -f "$version_header" ]; then
    echo "error: $version_header not found;" >&2
    echo "REFLEXION_VPP_PREFIX must be an extracted VPP tree" >&2
    exit 1
fi
vpp_version="$(sed -n 's/.*VPP_BUILD_VER "\([^"]*\)".*/\1/p' "$version_header")"
if [ -z "$vpp_version" ]; then
    echo "error: cannot read VPP_BUILD_VER from $version_header" >&2
    exit 1
fi
if [ ! -x "$prefix/usr/bin/vppapigen" ]; then
    echo "error: $prefix/usr/bin/vppapigen not found (the vpp-dev" >&2
    echo "package of the pinned set provides it)" >&2
    exit 1
fi
if ! python3 -c 'import ply' 2>/dev/null; then
    echo "error: python3 cannot import ply (vppapigen needs it);" >&2
    echo "install python3-ply or put ply on PYTHONPATH" >&2
    exit 1
fi
if [ -z "${LIBCLANG_PATH:-}" ]; then
    for candidate in /usr/lib/llvm-*/lib; do
        if ls "$candidate"/libclang*.so* >/dev/null 2>&1; then
            LIBCLANG_PATH="$candidate"
        fi
    done
    if [ -z "${LIBCLANG_PATH:-}" ]; then
        echo "error: libclang not found for bindgen; install" >&2
        echo "clang/libclang-dev or set LIBCLANG_PATH" >&2
        exit 1
    fi
    export LIBCLANG_PATH
fi

echo "building reflexion VPP plugins against VPP $vpp_version ($prefix)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# --- LAN NAT plugin (C, its own Makefile) -------------------
make -C edge/vpp-plugin-lannat VPP_PREFIX="$prefix"
lannat_so="edge/vpp-plugin-lannat/build-$vpp_version/reflexion_lannat_plugin.so"
if [ ! -f "$lannat_so" ]; then
    echo "error: expected build artifact missing: $lannat_so" >&2
    exit 1
fi

# --- multilink plugin (Rust cdylib) -------------------------
# The compat prefix bridges the vpp-plugin crate's 27.02
# gaps (vlibmemory removed upstream; see
# edge/vpp-plugin-multilink/README.md). It is generated
# here so packaging needs nothing pre-staged.
compat="$work/compat"
mkdir -p "$compat/include/vlibmemory" "$compat/lib"
cat > "$compat/include/vlibmemory/api.h" <<'EOF'
/* Compat shim for building the vpp-plugin crate (0.3.0)
 * against VPP 27.02: upstream removed vlibmemory; the
 * declarations the crate's vlib_wrapper.h expects from
 * <vlibmemory/api.h> now live in <vlib/api/api.h>. */
#pragma once
#include <vlib/api/api.h>
EOF
libvlibapi="$(ls "$prefix"/usr/lib/x86_64-linux-gnu/libvlibapi.so.* 2>/dev/null | head -n 1 || true)"
if [ -z "$libvlibapi" ]; then
    echo "error: no libvlibapi.so.* under $prefix/usr/lib/x86_64-linux-gnu" >&2
    exit 1
fi
ln -s "$libvlibapi" "$compat/lib/libvlibmemory.so"

CFLAGS="-I$compat/include -I$prefix/usr/include" \
BINDGEN_EXTRA_CLANG_ARGS="-I$compat/include -I$prefix/usr/include" \
RUSTFLAGS="-L native=$compat/lib -L native=$prefix/usr/lib/x86_64-linux-gnu" \
CARGO_TARGET_DIR="$work/multilink-target" \
    cargo build --release --locked \
        --manifest-path edge/vpp-plugin-multilink/Cargo.toml
multilink_so="$work/multilink-target/release/libvpp_plugin_multilink.so"
if [ ! -f "$multilink_so" ]; then
    echo "error: expected build artifact missing: $multilink_so" >&2
    exit 1
fi

# Both plugins must actually be builds for this VPP: the
# version string is compiled into each (the plugin
# registration version / the build banner), and the
# multilink build's silent-fallback mode produces a .so
# without it.
for so in "$lannat_so" "$multilink_so"; do
    if ! grep -a -F -q "$vpp_version" "$so"; then
        echo "error: $so does not carry VPP version $vpp_version;" >&2
        echo "it was not built against $prefix (see" >&2
        echo "edge/vpp-plugin-multilink/README.md on the silent" >&2
        echo "pregenerated-bindings fallback)" >&2
        exit 1
    fi
done

install -m 0644 "$lannat_so" "$out_dir/reflexion_lannat_plugin.so"
install -m 0644 "$multilink_so" "$out_dir/reflexion_fwabf_plugin.so"
write_manifest "$vpp_version" "false" ""

echo "vpp plugins built for VPP $vpp_version:"
ls -l "$out_dir"
cat "$out_dir/manifest.json"
