#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Test the Edge Ansible VPP crypto-engine provisioning
# (patch 142, Phase 6 tranche-12 finding F42) without a
# live host. F42: the pinned package set omitted
# vpp-crypto-engines, so only the async sw_scheduler
# engine registered, IPSec async mode was off, and
# P6-13e's IKEv2 CHILD SA installed while every ESP
# packet dropped with "crypto engine error". The fix
# installs the package (pinned, held, VPP restarted on
# change) and verifies a synchronous engine loaded.
# The verify tasks are extracted from
# ansible/edge/setup.yml by name and run for real
# against a stub vppctl serving the pinned VPP's
# `show crypto engines` shapes (probe-measured:
# header, then one line per engine, name first), so
# the fixture cannot drift from the playbook:
#   - openssl/native/ipsecmb present verifies;
#   - sw_scheduler alone (the F42 shape) fails naming
#     the package;
#   - empty output fails cleanly.
# Live behaviour (real VPP) is tranche 13, not claimed
# here; the pinned-tree probe behind the shapes is
# recorded in docs/open-items.md (ED-02, patch 142).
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

# ---------------------------------------------------- syntax
check "setup.yml syntax" \
  "$ANSIBLE_PLAYBOOK" -i localhost, -c local ansible/edge/setup.yml --syntax-check
check "teardown.yml syntax" \
  "$ANSIBLE_PLAYBOOK" -i localhost, -c local ansible/edge/teardown.yml --syntax-check

# ------------------------------------------- F42 static shape
# The mechanism, not just the behaviour: the package is
# in the pinned set, the apt pin names it (an unpinned
# package could drift off the snapshot the engines were
# probed against), and a changed install restarts VPP
# (engines register at VPP start only).
check "vpp-crypto-engines in vpp_packages (F42)" \
  contains ansible/edge/group_vars/all.yml "- vpp-crypto-engines"
check "apt pin names vpp-crypto-engines (F42)" \
  contains ansible/edge/setup.yml \
  "Package: vpp vpp-plugin-core vpp-plugin-dpdk vpp-crypto-engines vpp-dev libvppinfra*"
check "startup.conf renders no crypto stanza (engines default-register)" \
  bash -c "! grep -q '^crypto' ansible/edge/templates/startup.conf.j2"

# ------------------------------------------------- extraction
# Pull the two crypto verify tasks out of setup.yml
# verbatim; shorten the retries (a failing check must
# not take 30s to fail here).
python3 - "$WORK/fixture.yml" <<'PYEOF'
import sys, yaml
play = yaml.safe_load(open("ansible/edge/setup.yml"))[0]
names = [
    "Verify a synchronous VPP crypto engine loaded (F42)",
    "Fail when no synchronous VPP crypto engine loaded (F42)",
]
tasks = []
for name in names:
    task = dict(next(t for t in play["tasks"] if t.get("name") == name))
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
}]
yaml.safe_dump(fixture, open(sys.argv[1], "w"))
PYEOF
check "crypto verify tasks extract from setup.yml" test -s "$WORK/fixture.yml"

# ---------------------------------------------- stub fixtures
mkdir -p "$WORK/bin"
cat > "$WORK/bin/vppctl" <<EOF
#!/bin/sh
cat "$WORK/show-crypto-engines.out"
EOF
chmod +x "$WORK/bin/vppctl"

run_fixture() { # output in $WORK/run.out
  cat > "$WORK/vars.json" <<EOF
{"edge_dataplane": "vpp-af-xdp",
 "vpp_version": "27.02-rc0~975-g84d995637",
 "stub_bin": "$WORK/bin"}
EOF
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/fixture.yml" \
    -e "@$WORK/vars.json" > "$WORK/run.out" 2>&1
}

# The deployed shape after the fix (pinned probe): the
# synchronous engines register alongside sw_scheduler.
cat > "$WORK/show-crypto-engines.out" <<'EOF'
Name                Prio    Description
sw_scheduler        100     SW Scheduler Async Engine
openssl             50      OpenSSL
native              100     Native ISA Optimized Crypto
ipsecmb             80      Intel(R) Multi-Buffer Crypto for IPsec Library3.0.1
EOF
run_fixture
check "synchronous engines verify (F42)" test "$?" -eq 0

# One synchronous engine is enough (a build without
# ipsecmb, say).
cat > "$WORK/show-crypto-engines.out" <<'EOF'
Name                Prio    Description
sw_scheduler        100     SW Scheduler Async Engine
openssl             50      OpenSSL
EOF
run_fixture
check "openssl alone verifies" test "$?" -eq 0

# The F42 shape itself: sw_scheduler only. This must
# fail, naming the package to install.
cat > "$WORK/show-crypto-engines.out" <<'EOF'
Name                Prio    Description
sw_scheduler        100     SW Scheduler Async Engine
EOF
run_fixture
check "sw_scheduler alone fails (F42)" test "$?" -ne 0
check "failure names vpp-crypto-engines" \
  contains "$WORK/run.out" "vpp-crypto-engines package"
check "failure shows what registered" \
  contains "$WORK/run.out" "only sw_scheduler"

# Empty output (VPP not up yet) fails cleanly too.
: > "$WORK/show-crypto-engines.out"
run_fixture
check "empty show-crypto-engines output fails" test "$?" -ne 0
check "empty output names the package" \
  contains "$WORK/run.out" "vpp-crypto-engines package"

# ------------------------------------------------ template
# startup.conf renders for every VPP plane (the F42
# comment must not break the template) and keeps the
# main-core-only default: worker threads are sizing,
# not an ESP requirement.
python3 - <<'PYEOF'
import jinja2, sys
env = jinja2.Environment(loader=jinja2.FileSystemLoader("ansible/edge/templates"))
template = env.get_template("startup.conf.j2")
base = dict(vpp_main_core=0, vpp_workers="", dpdk_mode="no-pci",
            vpp_uio_driver="vfio-pci", vpp_pci_devices=[],
            reflexion_vpp_plugins_required=True)
for plane in ("vpp-dpdk", "vpp-af-xdp", "vpp-dpdk-afpacket-wan"):
    out = template.render(edge_dataplane=plane, **base)
    assert "main-core 0" in out, plane
    assert "corelist-workers" not in out, plane
    assert "lcp-sync" in out, plane
out = template.render(edge_dataplane="vpp-dpdk",
                      **{**base, "vpp_workers": "1-2"})
assert "corelist-workers 1-2" in out
print("startup.conf renders for all VPP planes")
PYEOF
check "startup.conf template renders (all VPP planes)" test "$?" -eq 0

if [ "$fail" -eq 0 ]; then echo "all VPP crypto Ansible checks passed"; else echo "VPP crypto Ansible checks FAILED"; fi
exit "$fail"
