#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Test the Edge Ansible bpftool provisioning (patch
# 244, Phase 6 tranche-43 finding F90) without a
# live host. F90: VPP's AF-XDP program is held by a
# bpf_link, so the agent's residual-XDP detach on
# kernel/cradle applies force-detaches the link
# with `bpftool link detach id <n>`; bpftool is
# therefore a runtime dependency on every plane,
# and the playbook must install it unconditionally
# (the agent never installs packages at runtime and
# fails the apply by name when it is absent).
# Static shape only: the package is in
# bpftool_packages, the install task names it with
# no plane condition, and both playbooks parse.
# Live behaviour (a real plane switch detaching a
# real link) is the tranche-43 resume, not claimed
# here.
set -u
cd "$(dirname "$0")/.."
ANSIBLE_PLAYBOOK="${ANSIBLE_PLAYBOOK:-ansible-playbook}"
if ! command -v "$ANSIBLE_PLAYBOOK" >/dev/null 2>&1; then
  echo "FAIL - $ANSIBLE_PLAYBOOK not found (set ANSIBLE_PLAYBOOK)" >&2
  exit 1
fi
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

# ------------------------------------------- F90 static shape
check "bpftool in bpftool_packages (F90)" \
  bash -c "grep -A2 '^bpftool_packages:' ansible/edge/group_vars/all.yml | grep -qF -- '- bpftool'"
check "install task names bpftool_packages (F90)" \
  contains ansible/edge/setup.yml 'name: "{{ bpftool_packages }}"'
# The install must not be plane-gated: a switch to
# kernel/cradle is exactly when the residue exists,
# and the playbook run that selects that plane is
# the one that must leave bpftool behind.
check "install task is not plane-gated (F90)" \
  python3 -c '
import yaml
play = yaml.safe_load(open("ansible/edge/setup.yml"))[0]
task = next(t for t in play["tasks"]
            if t.get("name") == "Install bpftool (residual XDP link detach, F90)")
assert "when" not in task, task
assert task["ansible.builtin.apt"]["state"] == "present", task
'

if [ "$fail" -ne 0 ]; then
  echo "FAIL - bpftool ansible surface" >&2
  exit 1
fi
echo "ok - bpftool ansible surface"
