#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Builds the cradle punt eBPF object
# (edge/agent/ebpf/reflexion_punt.bpf.c, findings
# F68/F74) into the committed object the agent embeds
# (edge/agent/ebpf/reflexion_punt.bpf.o).
#
# Prerequisite: clang with the bpf target (the build
# host's clang; no bpftool, libbpf headers or nightly
# Rust — the source is self-contained). The object is
# committed so agent builds need no clang; run this
# after editing the C source and commit both files.
#
#   scripts/build-cradle-punt.sh           regenerate
#   scripts/build-cradle-punt.sh --check   regenerate to
#     a scratch file and compare sha256 with the
#     committed object; exit 1 naming the drift
#     (a clang version change can legitimately move
#     the bytes: regenerate and commit, do not edit
#     the object by hand).
set -eu
cd "$(dirname "$0")/.."
src=edge/agent/ebpf/reflexion_punt.bpf.c
obj=edge/agent/ebpf/reflexion_punt.bpf.o
if ! command -v clang >/dev/null 2>&1; then
    echo "build-cradle-punt: clang not found (prerequisite: clang with the bpf target)" >&2
    exit 1
fi
# -g keeps BTF (the .maps definition is BTF-described;
# aya-obj parses it and the loader needs it for the
# map). No -O0: the verifier-friendly shape is -O2.
# The prefix maps keep the checkout path out of the
# DWARF/BTF bytes: without them --check passes only in
# the checkout that generated the committed object
# (measured on a fresh clone at a different path).
build() {
    clang -target bpf -O2 -g -Wall -Wextra -Werror \
        -ffile-prefix-map="$PWD=." \
        -fdebug-prefix-map="$PWD=." \
        -no-canonical-prefixes \
        -c "$src" -o "$1"
}
if [ "${1:-}" = "--check" ]; then
    scratch=$(mktemp "${TMPDIR:-/tmp}/reflexion_punt.XXXXXX.o")
    trap 'rm -f "$scratch"' EXIT
    build "$scratch"
    want=$(sha256sum "$obj" | cut -d' ' -f1)
    got=$(sha256sum "$scratch" | cut -d' ' -f1)
    if [ "$want" != "$got" ]; then
        echo "build-cradle-punt: $obj is stale (committed $want, regenerated $got); run scripts/build-cradle-punt.sh and commit both files" >&2
        exit 1
    fi
    echo "build-cradle-punt: $obj matches $src ($want)"
else
    build "$obj"
    echo "build-cradle-punt: wrote $obj ($(sha256sum "$obj" | cut -d' ' -f1))"
fi
