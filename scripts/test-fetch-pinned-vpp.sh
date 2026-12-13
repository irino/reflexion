#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Fixture tests for scripts/fetch-pinned-vpp.sh
# (OP-07f): a fake file:// repository carrying the four
# wanted packages at a fixture pin, plus the failure
# modes that must stay hard errors (pinned version
# absent from the index, checksum mismatch). The real
# repository fetch is exercised by the release workflow
# and by hand; this test needs no network.
#
# Usage: scripts/test-fetch-pinned-vpp.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

check() {
    local description="$1"
    shift
    if "$@"; then
        echo "ok: $description"
    else
        echo "FAIL: $description" >&2
        failures=$((failures + 1))
    fi
}

pin="27.02-rc0~999-gfixture"
suite="resolute"

# Fixture checkout: the script reads the pin from the
# Ansible files next to it, so give it a tree whose pin
# is the fixture version.
fixture="$work/checkout"
mkdir -p "$fixture/scripts" "$fixture/ansible/edge/group_vars"
cp scripts/fetch-pinned-vpp.sh "$fixture/scripts/"
cat > "$fixture/ansible/edge/group_vars/all.yml" <<EOF
fdio_repo: master
vpp_version: "$pin"
EOF
cat > "$fixture/ansible/edge/setup.yml" <<EOF
        repo: "deb [signed-by=/etc/apt/keyrings/fdio.asc] https://packagecloud.io/fdio/{{ fdio_repo }}/ubuntu $suite main"
EOF

# Fixture repository: pool layout + Packages index, the
# same shapes packagecloud serves.
repo="$work/repo"
mkdir -p "$repo/dists/$suite/main/binary-amd64" "$repo/pool/$suite/main/v/vpp" \
    "$repo/pool/$suite/main/libv/vpp"

make_deb() {
    # $1 = package, $2 = pool subdir, $3 = payload setup
    local name="$1" pool="$2"
    local root="$work/deb-$name"
    mkdir -p "$root/DEBIAN"
    cat > "$root/DEBIAN/control" <<EOF
Package: $name
Version: $pin
Architecture: amd64
Maintainer: fixture
Description: fixture $name
EOF
    eval "$3"
    chmod 755 "$root" "$root/DEBIAN"
    dpkg-deb --build --root-owner-group "$root" \
        "$repo/pool/$suite/main/$pool/${name}_${pin}_amd64.deb" >/dev/null
}

make_deb vpp v/vpp 'mkdir -p "$root/usr/lib/x86_64-linux-gnu"; touch "$root/usr/lib/x86_64-linux-gnu/libvlibapi.so.27.02"'
make_deb vpp-dev v/vpp 'mkdir -p "$root/usr/include/vpp/app" "$root/usr/bin"; printf "#define VPP_BUILD_VER \"%s\"\n" "$pin" > "$root/usr/include/vpp/app/version.h"; printf "#!/usr/bin/env python3\n" > "$root/usr/bin/vppapigen"; chmod +x "$root/usr/bin/vppapigen"'
make_deb libvppinfra libv/vpp 'mkdir -p "$root/usr/lib/x86_64-linux-gnu"; touch "$root/usr/lib/x86_64-linux-gnu/libvppinfra.so.27.02"'
make_deb libvppinfra-dev libv/vpp 'mkdir -p "$root/usr/include/vppinfra"; touch "$root/usr/include/vppinfra/vec.h"'

write_index() {
    # $1 = version to list (the pin, or a wrong one)
    local version="$1"
    local index="$repo/dists/$suite/main/binary-amd64/Packages"
    : > "$index"
    local deb
    for deb in "$repo"/pool/"$suite"/main/*/*/*.deb; do
        local rel="${deb#"$repo"/}"
        local name
        name="$(basename "$deb" | cut -d_ -f1)"
        {
            echo "Package: $name"
            echo "Version: $version"
            echo "Architecture: amd64"
            echo "Filename: $rel"
            echo "Size: $(stat -c %s "$deb")"
            echo "SHA256: $(sha256sum "$deb" | cut -d' ' -f1)"
            echo
        } >> "$index"
    done
    gzip -kf "$index"
}

fetch() {
    # $1 = prefix dir, $2 = deb dir
    REFLEXION_FDIO_BASE_URL="file://$repo" \
        "$fixture/scripts/fetch-pinned-vpp.sh" "$1" "$2"
}

# --- happy path: fetch, verify, extract ------------------
write_index "$pin"
fetch "$work/prefix" "$work/debs" >"$work/fetch.log" 2>&1
check "extracted version.h carries the pin" \
    grep -q "VPP_BUILD_VER \"$pin\"" "$work/prefix/usr/include/vpp/app/version.h"
check "vppapigen extracted executable" test -x "$work/prefix/usr/bin/vppapigen"
check "libvlibapi extracted" \
    test -f "$work/prefix/usr/lib/x86_64-linux-gnu/libvlibapi.so.27.02"
check "four debs downloaded" \
    test "$(ls "$work/debs"/*.deb | wc -l)" -eq 4

# --- cache reuse: second run downloads nothing -----------
fetch "$work/prefix2" "$work/debs" >"$work/fetch2.log" 2>&1
check "second run reuses the cache" \
    grep -q "cached" "$work/fetch2.log"
check "second run downloads nothing" \
    bash -c "! grep -q downloading '$work/fetch2.log'"

# --- pinned version absent: hard error naming it ---------
write_index "27.02-rc0~1000-gother"
if fetch "$work/prefix3" "$work/debs3" >"$work/absent.log" 2>&1; then
    echo "FAIL: absent pin unexpectedly succeeded" >&2
    failures=$((failures + 1))
else
    echo "ok: absent pin refuses"
fi
check "absent-pin error names the pin" grep -q "$pin" "$work/absent.log"
check "absent-pin error points at OP-05" grep -q "OP-05" "$work/absent.log"

# --- checksum mismatch: hard error, deb removed ----------
write_index "$pin"
printf 'tampered' >> "$repo/pool/$suite/main/v/vpp/vpp_${pin}_amd64.deb"
if fetch "$work/prefix4" "$work/debs4" >"$work/tamper.log" 2>&1; then
    echo "FAIL: tampered deb unexpectedly succeeded" >&2
    failures=$((failures + 1))
else
    echo "ok: tampered deb refuses"
fi
check "tamper error names the checksum" \
    grep -q "sha256 mismatch" "$work/tamper.log"
check "tampered deb is removed from the cache" \
    test ! -f "$work/debs4/vpp_${pin}_amd64.deb"

if [ "$failures" -ne 0 ]; then
    echo "$failures check(s) failed" >&2
    exit 1
fi
echo "all fetch-pinned-vpp fixture checks passed"
