#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Fetch the pinned VPP .deb set and extract it as a build
# prefix for scripts/build-vpp-plugins.sh (OP-07f: the
# release workflow builds the reflexion VPP plugins
# itself instead of packaging with the declared skip).
#
# Usage: scripts/fetch-pinned-vpp.sh PREFIX_DIR [DEB_DIR]
#
#   PREFIX_DIR  Where the extracted tree lands; pass it
#               to packaging as REFLEXION_VPP_PREFIX.
#   DEB_DIR     Optional download cache: .deb files
#               already present with the right sha256
#               are reused (the release workflow caches
#               this directory keyed by the pin).
#
# The pin has one source: fdio_repo and vpp_version in
# ansible/edge/group_vars/all.yml, and the suite in the
# repository line of ansible/edge/setup.yml — the same
# values the Edge Ansible installs from. This script
# reads them from there rather than restating them, so
# raising the pin (OP-05) moves CI and the edge
# together. It resolves each package's Filename and
# SHA256 from the repository's Packages index, verifies
# the checksum of every download, extracts with dpkg -x
# (nothing is installed), and finally checks that the
# extracted version.h carries the pinned build.
#
# Only the packages the plugin build needs are fetched:
# vpp (libvlibapi/libvlib), vpp-dev (headers, vppapigen,
# library symlinks), libvppinfra and libvppinfra-dev.
# The plugins are compiled and linked against the
# extracted tree; no VPP binary runs during the build
# (vppapigen is a Python script), so the runner's Ubuntu
# release need not match the suite the .debs target.
#
# Any failure — pin unparseable, pinned version no
# longer in the repository, checksum mismatch — is a
# hard error: a release must never silently fall back
# to packaging without the plugins.
#
# REFLEXION_FDIO_BASE_URL overrides the repository base
# (default https://packagecloud.io/fdio/<fdio_repo>/ubuntu);
# the fixture test uses it with a file:// repository.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

prefix_dir="${1:?usage: fetch-pinned-vpp.sh PREFIX_DIR [DEB_DIR]}"
deb_dir="${2:-}"
mkdir -p "$prefix_dir"
prefix_dir="$(cd "$prefix_dir" && pwd)"
if [ -n "$deb_dir" ]; then
    mkdir -p "$deb_dir"
    deb_dir="$(cd "$deb_dir" && pwd)"
fi

group_vars="ansible/edge/group_vars/all.yml"
setup_yml="ansible/edge/setup.yml"

fdio_repo="$(sed -n 's/^fdio_repo:[[:space:]]*//p' "$group_vars" | head -n 1)"
vpp_version="$(sed -n 's/^vpp_version:[[:space:]]*"\([^"]*\)".*/\1/p' "$group_vars" | head -n 1)"
# The suite is the word after the repository URL in the
# apt_repository line: ".../ubuntu resolute main".
suite="$(sed -n 's|.*packagecloud\.io/fdio/{{ fdio_repo }}/ubuntu \([a-z]*\) main.*|\1|p' "$setup_yml" | head -n 1)"

if [ -z "$fdio_repo" ] || [ -z "$vpp_version" ] || [ -z "$suite" ]; then
    echo "error: cannot read the VPP pin (fdio_repo='$fdio_repo'" >&2
    echo "vpp_version='$vpp_version' suite='$suite') from" >&2
    echo "$group_vars and $setup_yml" >&2
    exit 1
fi

base_url="${REFLEXION_FDIO_BASE_URL:-https://packagecloud.io/fdio/$fdio_repo/ubuntu}"
packages_url="$base_url/dists/$suite/main/binary-amd64/Packages.gz"

echo "pinned VPP: fdio/$fdio_repo $suite $vpp_version"
echo "repository index: $packages_url"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
if [ -z "$deb_dir" ]; then
    deb_dir="$work/debs"
    mkdir -p "$deb_dir"
fi

curl -fsSL --retry 3 -o "$work/Packages.gz" "$packages_url"
gzip -dc "$work/Packages.gz" > "$work/Packages"

# Resolve Filename + SHA256 for each wanted package at
# exactly the pinned version. A pinned daily that has
# aged out of the repository is a hard error naming the
# package: raise the pin deliberately (OP-05), do not
# drift to whatever daily is current.
wanted="vpp vpp-dev libvppinfra libvppinfra-dev"
python3 - "$work/Packages" "$vpp_version" $wanted > "$work/resolved.tsv" <<'PY'
import sys

packages_path, version, wanted = sys.argv[1], sys.argv[2], sys.argv[3:]
found = {}
entry = {}
with open(packages_path) as handle:
    for line in handle:
        line = line.rstrip("\n")
        if not line:
            if entry.get("Package") in wanted and entry.get("Version") == version:
                found[entry["Package"]] = entry
            entry = {}
        elif ": " in line and not line.startswith(" "):
            key, value = line.split(": ", 1)
            entry[key] = value
if entry.get("Package") in wanted and entry.get("Version") == version:
    found[entry["Package"]] = entry

missing = [name for name in wanted if name not in found]
if missing:
    print(
        "error: pinned VPP %s is not in the repository index for: %s"
        % (version, ", ".join(missing)),
        file=sys.stderr,
    )
    print(
        "the pinned daily may have aged out; raise vpp_version "
        "in ansible/edge/group_vars/all.yml deliberately (OP-05)",
        file=sys.stderr,
    )
    sys.exit(1)
for name in wanted:
    entry = found[name]
    print("%s\t%s\t%s" % (name, entry["Filename"], entry["SHA256"]))
PY

while IFS="$(printf '\t')" read -r name filename sha256; do
    deb_path="$deb_dir/$(basename "$filename")"
    if [ -f "$deb_path" ] && \
            echo "$sha256  $deb_path" | sha256sum -c --quiet - 2>/dev/null; then
        echo "$name: cached $(basename "$filename") (sha256 ok)"
    else
        echo "$name: downloading $filename"
        curl -fsSL --retry 3 -o "$deb_path.part" "$base_url/$filename"
        mv "$deb_path.part" "$deb_path"
        if ! echo "$sha256  $deb_path" | sha256sum -c --quiet -; then
            echo "error: sha256 mismatch for $filename" >&2
            echo "expected $sha256 (repository index)" >&2
            rm -f "$deb_path"
            exit 1
        fi
        echo "$name: sha256 ok"
    fi
    dpkg -x "$deb_path" "$prefix_dir"
done < "$work/resolved.tsv"

version_header="$prefix_dir/usr/include/vpp/app/version.h"
build_ver="$(sed -n 's/.*VPP_BUILD_VER "\([^"]*\)".*/\1/p' "$version_header" 2>/dev/null || true)"
if [ "$build_ver" != "$vpp_version" ]; then
    echo "error: extracted tree reports VPP_BUILD_VER '$build_ver'," >&2
    echo "but the pin is '$vpp_version'" >&2
    exit 1
fi
if [ ! -x "$prefix_dir/usr/bin/vppapigen" ]; then
    echo "error: $prefix_dir/usr/bin/vppapigen missing after extraction" >&2
    exit 1
fi

echo "pinned VPP $vpp_version extracted to $prefix_dir"
