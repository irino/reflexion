#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Fixture tests for scripts/build-vpp-plugins.sh (F6):
# the skip declaration, the refusal to silently omit,
# the conflicting-variables refusal, and — when
# REFLEXION_VPP_PREFIX names an extracted pinned VPP
# tree — a real build whose manifest checksums verify.
#
# Usage: scripts/test-build-vpp-plugins.sh
#        REFLEXION_VPP_PREFIX=$HOME/vpp2702/root \
#            scripts/test-build-vpp-plugins.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

check() {
    # $1 = description, rest = command
    local description="$1"
    shift
    if "$@"; then
        echo "ok: $description"
    else
        echo "FAIL: $description" >&2
        failures=$((failures + 1))
    fi
}

# --- explicit skip: manifest declares the omission -------
mkdir -p "$work/skip"
env -u REFLEXION_VPP_PREFIX REFLEXION_SKIP_VPP_PLUGINS=1 \
    scripts/build-vpp-plugins.sh "$work/skip" 0.1.0 >"$work/skip.log" 2>&1
check "skip writes a manifest" test -f "$work/skip/manifest.json"
check "skip manifest declares skipped" \
    grep -q '"skipped": true' "$work/skip/manifest.json"
check "skip manifest carries a reason" \
    grep -q '"skip_reason": "REFLEXION_SKIP_VPP_PLUGINS=1' "$work/skip/manifest.json"
check "skip manifest lists no plugins" \
    grep -q '"plugins": \[\]' "$work/skip/manifest.json"
check "skip produces no .so files" \
    test -z "$(ls "$work/skip"/*.so 2>/dev/null || true)"
check "skip manifest records the reflexion version" \
    grep -q '"reflexion_version": "0.1.0"' "$work/skip/manifest.json"

# --- neither variable: refuse, naming both options -------
mkdir -p "$work/refuse"
if env -u REFLEXION_VPP_PREFIX -u REFLEXION_SKIP_VPP_PLUGINS \
        scripts/build-vpp-plugins.sh "$work/refuse" 0.1.0 \
        >"$work/refuse.log" 2>&1; then
    echo "FAIL: no-prefix build unexpectedly succeeded" >&2
    failures=$((failures + 1))
else
    echo "ok: no-prefix build refuses"
fi
check "refusal names REFLEXION_VPP_PREFIX" \
    grep -q "REFLEXION_VPP_PREFIX" "$work/refuse.log"
check "refusal names the skip opt-out" \
    grep -q "REFLEXION_SKIP_VPP_PLUGINS=1" "$work/refuse.log"
check "refusal writes no manifest" \
    test ! -e "$work/refuse/manifest.json"

# --- both variables: refuse the conflict -----------------
mkdir -p "$work/conflict"
if REFLEXION_VPP_PREFIX=/nonexistent REFLEXION_SKIP_VPP_PLUGINS=1 \
        scripts/build-vpp-plugins.sh "$work/conflict" 0.1.0 \
        >"$work/conflict.log" 2>&1; then
    echo "FAIL: conflicting variables unexpectedly succeeded" >&2
    failures=$((failures + 1))
else
    echo "ok: conflicting variables refuse"
fi

# --- a prefix that is not a VPP tree: refuse -------------
mkdir -p "$work/badprefix"
if REFLEXION_VPP_PREFIX="$work" \
        scripts/build-vpp-plugins.sh "$work/badprefix" 0.1.0 \
        >"$work/badprefix.log" 2>&1; then
    echo "FAIL: non-VPP prefix unexpectedly succeeded" >&2
    failures=$((failures + 1))
else
    echo "ok: non-VPP prefix refuses"
fi

# --- real build, when a pinned tree is available ---------
if [ -n "${REFLEXION_VPP_PREFIX:-}" ]; then
    mkdir -p "$work/build"
    scripts/build-vpp-plugins.sh "$work/build" 0.1.0 >"$work/build.log" 2>&1 || {
        cat "$work/build.log" >&2
        echo "FAIL: real plugin build" >&2
        failures=$((failures + 1))
    }
    if [ -f "$work/build/manifest.json" ]; then
        check "build manifest is not skipped" \
            grep -q '"skipped": false' "$work/build/manifest.json"
        check "lannat plugin present" \
            test -f "$work/build/reflexion_lannat_plugin.so"
        check "fwabf plugin present" \
            test -f "$work/build/reflexion_fwabf_plugin.so"
        # Manifest checksums verify against the files,
        # and the recorded VPP version is the prefix's.
        check "manifest checksums and VPP version verify" \
            python3 - "$work/build" "$REFLEXION_VPP_PREFIX" <<'PY'
import hashlib
import json
import os
import re
import sys

out_dir, prefix = sys.argv[1:3]
manifest = json.load(open(os.path.join(out_dir, "manifest.json")))
header = open(os.path.join(prefix, "usr/include/vpp/app/version.h")).read()
expected = re.search(r'VPP_BUILD_VER "([^"]*)"', header).group(1)
assert manifest["vpp_version"] == expected, manifest
assert {p["file"] for p in manifest["plugins"]} == {
    "reflexion_lannat_plugin.so",
    "reflexion_fwabf_plugin.so",
}, manifest
for plugin in manifest["plugins"]:
    data = open(os.path.join(out_dir, plugin["file"]), "rb").read()
    assert hashlib.sha256(data).hexdigest() == plugin["sha256"], plugin
    assert expected.encode() in data, plugin
PY
    fi
else
    echo "note: REFLEXION_VPP_PREFIX unset; real-build fixture not run"
fi

if [ "$failures" -ne 0 ]; then
    echo "$failures check(s) failed" >&2
    exit 1
fi
echo "all build-vpp-plugins checks passed"
