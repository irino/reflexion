#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Package a reflexion release: versioned tarballs + SHA256SUMS.
#
# Usage: scripts/package-release.sh [VERSION] [OUTPUT_DIR]
#
#   VERSION     Release version, with or without the leading "v"
#               (default: the lockstep crate version). It must match
#               the crate version in every packaged crate — the
#               stack is versioned in lockstep (see
#               docs/compatibility.md, "Versioning"), and a tarball
#               must never be labelled with a version its binaries
#               do not report.
#   OUTPUT_DIR  Where the tarballs and SHA256SUMS land
#               (default: dist/release).
#
# Two tarballs, grouped the way the deployment shape dictates:
#
#   reflexion-management-<version>-x86_64-unknown-linux-gnu.tar.gz
#       bin/reflexion-backend + frontend/ (the static web bundle).
#       These are the two pieces the management host runs: the
#       management Ansible installs the backend binary as a
#       systemd service and places a frontend dist for the
#       operator's static server, so they ship together.
#   reflexion-edge-<version>-x86_64-unknown-linux-gnu.tar.gz
#       bin/reflexion-agent + vpp-plugins/ (the reflexion
#       VPP plugins and their manifest.json). The rest of
#       the edge stack (VPP, FRR, zebra-rs, ...) is
#       distribution/project packaging the Edge Ansible
#       installs, not reflexion release artifacts — but
#       the plugins are reflexion's own and only load
#       into the exact VPP build they were compiled
#       against, so they ship here with the build
#       recorded in the manifest (F6).
#
# The plugins are built by scripts/build-vpp-plugins.sh
# against an extracted pinned VPP tree named by
# REFLEXION_VPP_PREFIX (the GitHub release workflow
# fetches that tree with scripts/fetch-pinned-vpp.sh,
# OP-07f). A packaging environment without one must opt
# out explicitly with REFLEXION_SKIP_VPP_PLUGINS=1; the
# manifest then declares the omission instead of the
# tarball silently lacking the plugins. With neither
# variable set, packaging fails.
#
# The frontend bundle is built with cargo + wasm-bindgen directly,
# not the Dioxus CLI: the CLI downloads esbuild at build time,
# which a release pipeline should not depend on, and the bundle
# needs no asset pipeline beyond the wasm module and its JS glue
# (the stylesheet is compiled into the wasm). The wasm-bindgen CLI
# version must match the wasm-bindgen crate in frontend/Cargo.lock.
#
# Binaries target x86_64-unknown-linux-gnu and link the build
# host's glibc dynamically, so the build host sets the glibc
# floor. The release workflow builds on ubuntu-24.04, which makes
# the floor glibc 2.39; the script prints the floor it actually
# produced. Building on a newer distribution raises the floor.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

target="x86_64-unknown-linux-gnu"

crate_version() {
    # First `version = "..."` in the [package] table.
    awk '
        /^\[package\]/ { in_package = 1; next }
        /^\[/          { in_package = 0 }
        in_package && /^version[[:space:]]*=/ {
            gsub(/[" ]/, "", $3); print $3; exit
        }' "$1"
}

lockstep_version="$(crate_version backend/Cargo.toml)"
version="${1:-$lockstep_version}"
version="${version#v}"
out_dir="${2:-dist/release}"
mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"

for manifest in backend/Cargo.toml frontend/Cargo.toml edge/agent/Cargo.toml; do
    found="$(crate_version "$manifest")"
    if [ "$found" != "$version" ]; then
        echo "error: $manifest carries version $found, not $version" >&2
        echo "the stack is versioned in lockstep; bump the crates or" >&2
        echo "package the version the tree carries ($lockstep_version)" >&2
        exit 1
    fi
done

# The wasm-bindgen CLI must match the crate the frontend links.
wasm_bindgen_crate="$(awk '
    /^\[\[package\]\]/ { name = "" }
    /^name = "wasm-bindgen"$/ { name = "wasm-bindgen" }
    name == "wasm-bindgen" && /^version = / {
        gsub(/"/, "", $3); print $3; exit
    }' frontend/Cargo.lock)"
if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "error: wasm-bindgen CLI not found; install the version" >&2
    echo "matching frontend/Cargo.lock:" >&2
    echo "  cargo install wasm-bindgen-cli --version $wasm_bindgen_crate" >&2
    exit 1
fi
wasm_bindgen_cli="$(wasm-bindgen --version | awk '{print $2}')"
if [ "$wasm_bindgen_cli" != "$wasm_bindgen_crate" ]; then
    echo "error: wasm-bindgen CLI is $wasm_bindgen_cli but" >&2
    echo "frontend/Cargo.lock pins the crate at $wasm_bindgen_crate;" >&2
    echo "install the matching CLI:" >&2
    echo "  cargo install wasm-bindgen-cli --version $wasm_bindgen_crate" >&2
    exit 1
fi

echo "packaging reflexion $version for $target"
echo "build host glibc: $(ldd --version | head -n 1)"

cargo build --release --locked --target "$target" \
    --manifest-path backend/Cargo.toml
cargo build --release --locked --target "$target" \
    --manifest-path edge/agent/Cargo.toml
cargo build --release --locked --target wasm32-unknown-unknown \
    --manifest-path frontend/Cargo.toml

# Respect a shared CARGO_TARGET_DIR the way cargo does.
target_dir="${CARGO_TARGET_DIR:-}"
backend_bin="${target_dir:-backend/target}/$target/release/reflexion-backend"
agent_bin="${target_dir:-edge/agent/target}/$target/release/reflexion-agent"
frontend_wasm="${target_dir:-frontend/target}/wasm32-unknown-unknown/release/reflexion-frontend.wasm"
for artifact in "$backend_bin" "$agent_bin" "$frontend_wasm"; do
    if [ ! -f "$artifact" ]; then
        echo "error: expected build artifact missing: $artifact" >&2
        exit 1
    fi
done

# The glibc floor is the newest GLIBC symbol version either
# binary requires.
glibc_floor=""
if command -v objdump >/dev/null 2>&1; then
    glibc_floor="$(objdump -T "$backend_bin" "$agent_bin" \
        | grep -o 'GLIBC_[0-9][0-9.]*' | sort -V | tail -n 1 || true)"
fi
echo "glibc floor of the packaged binaries: ${glibc_floor:-unknown}"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

# --- management tarball -------------------------------------------
mgmt="reflexion-management-$version"
mkdir -p "$stage/$mgmt/bin" "$stage/$mgmt/frontend"
install -m 0755 "$backend_bin" "$stage/$mgmt/bin/reflexion-backend"
wasm-bindgen --target web --no-typescript \
    --out-dir "$stage/$mgmt/frontend" \
    --out-name reflexion-frontend "$frontend_wasm"
cat > "$stage/$mgmt/frontend/index.html" <<'HTML'
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>reflexion</title>
</head>
<body>
<div id="main"></div>
<script type="module">
import init from "./reflexion-frontend.js";
init();
</script>
</body>
</html>
HTML
cp LICENSE LICENSING.md CHANGELOG.md "$stage/$mgmt/"
cat > "$stage/$mgmt/README.md" <<EOF
# reflexion management $version

Contents:

- \`bin/reflexion-backend\` — the management backend (Northbound
  REST API + device channel), $target, dynamically linked
  against glibc (${glibc_floor:-see the release notes} or newer).
- \`frontend/\` — the management web frontend as a static bundle
  (\`index.html\`, JS glue, wasm module). The backend does not
  serve it; host it with any static file server and add that
  origin to the backend's \`CORS_WHITELIST\`.
- \`LICENSE\` (Apache-2.0), \`LICENSING.md\`, \`CHANGELOG.md\`.

Install routes (see docs/user-guide.md section 1 in the source
repository):

- Manual: run \`bin/reflexion-backend\` with \`DATABASE_URL\` set
  (PostgreSQL URL, or the default embedded SQLite file) and
  either real \`USER_SECRET_KEY\` / \`DEVICE_SECRET_KEY\` values or
  neither (generated on first boot, persisted mode 0600).
  \`reflexion-backend --version\` identifies the binary.
- Ansible: point \`reflexion_backend_src\` in
  \`ansible/management/\` at \`bin/reflexion-backend\` and
  \`reflexion_frontend_dist_src\` at \`frontend/\`; the playbook
  installs the systemd service, configuration and TLS pair.

Verify the download against the release's \`SHA256SUMS\`:
\`sha256sum -c SHA256SUMS\`.
EOF

# --- edge tarball ---------------------------------------------------
edge="reflexion-edge-$version"
mkdir -p "$stage/$edge/bin"
install -m 0755 "$agent_bin" "$stage/$edge/bin/reflexion-agent"
# The reflexion VPP plugins (F6): built against the
# pinned VPP tree REFLEXION_VPP_PREFIX names, or
# explicitly skipped — the manifest in vpp-plugins/
# records which, with the VPP build and per-plugin
# sha256 when built.
scripts/build-vpp-plugins.sh "$stage/$edge/vpp-plugins" "$version"
plugin_manifest="$stage/$edge/vpp-plugins/manifest.json"
if grep -q '"skipped": true' "$plugin_manifest"; then
    plugins_readme="- \`vpp-plugins/manifest.json\` — declares that this
  tarball was packaged WITHOUT the reflexion VPP plugins
  (\`reflexion_lannat_plugin.so\`, \`reflexion_fwabf_plugin.so\`):
  the packaging environment had no pinned VPP tree to build
  them against. A VPP data plane deployed from this tarball
  therefore has no LAN NAT 1:1 / multilink plugin; the agent
  applies configurations that do not use them and refuses
  ones that do, naming the missing plugin. Build the plugins
  with \`scripts/build-vpp-plugins.sh\` against the pinned VPP
  tree and deploy them with the Edge Ansible
  (\`reflexion_vpp_plugins_src\`) to enable those features."
else
    plugins_vpp_version="$(sed -n 's/.*"vpp_version": "\([^"]*\)".*/\1/p' "$plugin_manifest")"
    plugins_readme="- \`vpp-plugins/\` — the reflexion VPP plugins
  (\`reflexion_lannat_plugin.so\` for LAN NAT 1:1,
  \`reflexion_fwabf_plugin.so\` for multilink), built against
  VPP $plugins_vpp_version, with \`manifest.json\` recording
  that build and each plugin's sha256. A plugin only loads
  into the exact VPP build it was compiled against; the
  Edge Ansible refuses a manifest whose VPP version differs
  from its pin."
fi
cp edge/agent/LICENSE LICENSING.md CHANGELOG.md "$stage/$edge/"
cat > "$stage/$edge/README.md" <<EOF
# reflexion edge agent $version

Contents:

- \`bin/reflexion-agent\` — the edge agent (device channel,
  configuration sync, local web UI), $target, dynamically
  linked against glibc (${glibc_floor:-see the release notes} or
  newer).
$plugins_readme
- \`LICENSE\` (AGPL-3.0-or-later), \`LICENSING.md\`,
  \`CHANGELOG.md\`.

The agent alone is not an edge: the data/control planes (VPP,
FRR or zebra-rs, and the rest of the host stack) are installed
by the Edge Ansible in \`ansible/edge/\` on an Ubuntu 26.04 host,
which also installs this binary as a systemd service — point
\`reflexion_agent_src\` at \`bin/reflexion-agent\` and
\`reflexion_vpp_plugins_src\` at \`vpp-plugins/\`. See
docs/user-guide.md sections 2-3 in the source repository.
\`reflexion-agent --version\` identifies the binary.

Verify the download against the release's \`SHA256SUMS\`:
\`sha256sum -c SHA256SUMS\`.
EOF

# --- tarballs + checksums -------------------------------------------
# Reproducible-ish archives: sorted names, zeroed ownership, and
# gzip without a stored name/timestamp. SOURCE_DATE_EPOCH, when
# set, also pins member mtimes.
tar_opts=(--sort=name --owner=0 --group=0 --numeric-owner)
if [ -n "${SOURCE_DATE_EPOCH:-}" ]; then
    tar_opts+=(--mtime="@$SOURCE_DATE_EPOCH")
fi
for name in "$mgmt" "$edge"; do
    tar "${tar_opts[@]}" -cf - -C "$stage" "$name" \
        | gzip -n > "$out_dir/$name-$target.tar.gz"
done
(cd "$out_dir" && sha256sum *-"$target".tar.gz > SHA256SUMS)

echo "release artifacts in $out_dir:"
ls -l "$out_dir"
cat "$out_dir/SHA256SUMS"
