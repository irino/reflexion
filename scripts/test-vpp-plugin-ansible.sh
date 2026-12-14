#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Test the Edge Ansible VPP plugin install/verify tasks
# (patch 108, Phase 6 tranche-2 findings F12/F13) without
# a live host. The tasks under test are extracted from
# ansible/edge/setup.yml by name and run for real against
# a stub plugin source directory and a stub vppctl, so
# the fixture cannot drift from the playbook:
#   - F12: install succeeds with a manifest sha256
#     (ansible.builtin.copy's own checksum is SHA1-only;
#     passing "sha256:<64 hex>" failed every install in
#     tranche 2 despite an intact transfer), is
#     idempotent on re-run, restores a tampered dest,
#     and fails naming the file when the manifest
#     sha256 does not match the installed file;
#   - F13: the loaded-plugin check passes on the real
#     `show plugins` shape (leading blank line, numbered
#     entries -- the old until-expression crashed on the
#     blank line and collected list numbers, not names),
#     also passes on an unnumbered shape, and fails
#     naming the missing plugin (not crashing) when a
#     plugin is absent or the output is empty.
# Live behaviour (real VPP) is Phase 6 tranche 3, not
# claimed here.
set -u
cd "$(dirname "$0")/.."
ANSIBLE_PLAYBOOK="${ANSIBLE_PLAYBOOK:-ansible-playbook}"
if ! command -v "$ANSIBLE_PLAYBOOK" >/dev/null 2>&1; then
  echo "FAIL - $ANSIBLE_PLAYBOOK not found (set ANSIBLE_PLAYBOOK)" >&2
  exit 1
fi
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0
check() { # check <description> <condition...>
  local desc=$1; shift
  if "$@" >/dev/null 2>&1; then echo "ok - $desc"; else echo "FAIL - $desc"; fail=1; fi
}
contains() { grep -qF -e "$2" "$1"; }
not_contains() { ! grep -qF -e "$2" "$1"; }

# ---------------------------------------------------- syntax
check "setup.yml syntax" \
  "$ANSIBLE_PLAYBOOK" -i localhost, -c local ansible/edge/setup.yml --syntax-check
check "teardown.yml syntax" \
  "$ANSIBLE_PLAYBOOK" -i localhost, -c local ansible/edge/teardown.yml --syntax-check

# ------------------------------------------- F12 static shape
# The mechanism, not just the behaviour: copy must not be
# handed a sha256 checksum it cannot honour, and the
# sha256 verification must go through stat.
check "copy is not handed a sha256 checksum (F12)" \
  not_contains ansible/edge/setup.yml 'checksum: "sha256:'
check "sha256 verified via stat checksum_algorithm (F12)" \
  contains ansible/edge/setup.yml "checksum_algorithm: sha256"

# ------------------------------------------------- extraction
# Pull the five plugin tasks out of setup.yml verbatim.
# Only fixture-host adaptations: drop owner/group (the
# test host is not root; ownership is not under test)
# and shorten the verify retries (a failing check must
# not take 30s to fail here).
python3 - "$WORK/fixture.yml" <<'PYEOF'
import sys, yaml
play = yaml.safe_load(open("ansible/edge/setup.yml"))[0]
names = [
    "Install the reflexion VPP plugins",
    "Stat the installed reflexion VPP plugins (sha256)",
    "Fail when an installed reflexion VPP plugin fails its sha256",
    "Verify the reflexion VPP plugins loaded",
    "Fail when a reflexion VPP plugin did not load",
]
tasks = []
for name in names:
    task = next(t for t in play["tasks"] if t.get("name") == name)
    task = dict(task)
    if "ansible.builtin.copy" in task:
        task["ansible.builtin.copy"] = {
            k: v for k, v in task["ansible.builtin.copy"].items()
            if k not in ("owner", "group")
        }
    if "retries" in task:
        task["retries"] = 1
        task["delay"] = 0
    tasks.append(task)
fixture = [{
    "hosts": "localhost",
    "connection": "local",
    "gather_facts": False,
    "environment": {"PATH": "{{ stub_bin }}:{{ lookup('env', 'PATH') }}"},
    "tasks": tasks,
    "handlers": [{"name": "Restart vpp",
                  "ansible.builtin.debug": {"msg": "restart vpp (stub)"}}],
}]
yaml.safe_dump(fixture, open(sys.argv[1], "w"))
PYEOF
check "plugin tasks extract from setup.yml" test -s "$WORK/fixture.yml"

# ---------------------------------------------- stub fixtures
mkdir -p "$WORK/src" "$WORK/dest" "$WORK/bin"
printf 'fwabf plugin bytes\n' > "$WORK/src/reflexion_fwabf_plugin.so"
printf 'lannat plugin bytes\n' > "$WORK/src/reflexion_lannat_plugin.so"
SHA_FWABF=$(sha256sum "$WORK/src/reflexion_fwabf_plugin.so" | cut -d' ' -f1)
SHA_LANNAT=$(sha256sum "$WORK/src/reflexion_lannat_plugin.so" | cut -d' ' -f1)
cat > "$WORK/bin/vppctl" <<EOF
#!/bin/sh
cat "$WORK/show-plugins.out"
EOF
chmod +x "$WORK/bin/vppctl"

# The real `show plugins` shape (tranche-2 evidence,
# afxdp-state1.log): blank line, numbered entries,
# version and description columns.
cat > "$WORK/show-plugins.out" <<'EOF'

  1. dpdk_plugin.so                          27.02-rc0~975-g84d995637         Data Plane Development Kit (DPDK)
  2. linux_cp_plugin.so                      27.02-rc0~975-g84d995637         Linux Control Plane
 64. reflexion_fwabf_plugin.so                0.1.0                            reflexion multilink (fwabf-equivalent) feature plugin
 65. reflexion_lannat_plugin.so               27.02-rc0~975-g84d995637         reflexion LAN NAT 1:1 (prefix translation, own plugin)
EOF

run_fixture() { # run_fixture <fwabf-sha256> ; output in $WORK/run.out
  cat > "$WORK/vars.json" <<EOF
{"edge_dataplane": "vpp-dpdk",
 "reflexion_vpp_plugins_required": true,
 "reflexion_vpp_plugins_src": "$WORK/src",
 "reflexion_vpp_plugin_dir": "$WORK/dest",
 "reflexion_vpp_plugins": ["reflexion_lannat_plugin.so",
                           "reflexion_fwabf_plugin.so"],
 "reflexion_vpp_manifest": {"plugins": [
   {"file": "reflexion_fwabf_plugin.so", "sha256": "$1"},
   {"file": "reflexion_lannat_plugin.so", "sha256": "$SHA_LANNAT"}]},
 "vpp_version": "27.02-rc0~975-g84d995637",
 "stub_bin": "$WORK/bin"}
EOF
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/fixture.yml" \
    -e "@$WORK/vars.json" > "$WORK/run.out" 2>&1
}

# F12 + F13 happy path: sha256 manifest installs, numbered
# show-plugins output with a leading blank line verifies.
run_fixture "$SHA_FWABF"
check "install + verify pass (F12/F13)" test "$?" -eq 0
check "both plugins installed" \
  test -f "$WORK/dest/reflexion_fwabf_plugin.so" -a \
       -f "$WORK/dest/reflexion_lannat_plugin.so"

# Idempotent re-run: nothing changes.
run_fixture "$SHA_FWABF"
check "re-run passes" test "$?" -eq 0
check "re-run is idempotent (changed=0)" \
  contains "$WORK/run.out" "changed=0"

# A tampered installed file is restored by the copy and
# then passes the sha256 verification.
printf 'tampered\n' > "$WORK/dest/reflexion_fwabf_plugin.so"
run_fixture "$SHA_FWABF"
check "tampered dest restored and verified" test "$?" -eq 0
check "dest bytes match the source again" \
  cmp -s "$WORK/src/reflexion_fwabf_plugin.so" \
         "$WORK/dest/reflexion_fwabf_plugin.so"

# A manifest sha256 that does not match the installed
# file fails, naming the file (the F12 mechanism must
# actually verify, not just stop failing).
run_fixture "0000000000000000000000000000000000000000000000000000000000000000"
check "manifest sha256 mismatch fails" test "$?" -ne 0
check "mismatch names the plugin file" \
  contains "$WORK/run.out" "reflexion_fwabf_plugin.so sha256 is"
check "mismatch is not the old copy-checksum error" \
  not_contains "$WORK/run.out" "Copied file does not match"

# F13: a missing plugin fails naming it, without the old
# until-expression crash.
cat > "$WORK/show-plugins.out" <<'EOF'

  1. dpdk_plugin.so                          27.02-rc0~975-g84d995637         Data Plane Development Kit (DPDK)
 64. reflexion_fwabf_plugin.so                0.1.0                            reflexion multilink (fwabf-equivalent) feature plugin
EOF
run_fixture "$SHA_FWABF"
check "missing plugin fails" test "$?" -ne 0
check "missing plugin is named" \
  contains "$WORK/run.out" "does not list reflexion_lannat_plugin.so"
check "no until-expression crash on blank lines (F13)" \
  not_contains "$WORK/run.out" "No first item"

# F13: empty output (VPP not up yet) fails cleanly too.
: > "$WORK/show-plugins.out"
run_fixture "$SHA_FWABF"
check "empty show-plugins output fails" test "$?" -ne 0
check "empty output names both plugins" \
  bash -c "grep 'FAILED' '$WORK/run.out' | grep -qF 'does not list' && \
           grep 'FAILED' '$WORK/run.out' | grep -qF 'reflexion_lannat_plugin.so' && \
           grep 'FAILED' '$WORK/run.out' | grep -qF 'reflexion_fwabf_plugin.so'"
check "empty output does not crash the until expression" \
  not_contains "$WORK/run.out" "No first item"

# F13: an unnumbered shape (name first) also verifies, so
# a VPP that drops the numbering does not break the check.
cat > "$WORK/show-plugins.out" <<'EOF'
reflexion_fwabf_plugin.so                0.1.0                            reflexion multilink (fwabf-equivalent) feature plugin
reflexion_lannat_plugin.so               27.02-rc0~975-g84d995637         reflexion LAN NAT 1:1 (prefix translation, own plugin)
EOF
run_fixture "$SHA_FWABF"
check "unnumbered show-plugins output verifies" test "$?" -eq 0

if [ "$fail" -eq 0 ]; then echo "all VPP plugin Ansible checks passed"; else echo "VPP plugin Ansible checks FAILED"; fi
exit "$fail"
