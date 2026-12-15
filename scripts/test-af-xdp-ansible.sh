#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Test the AF_XDP host-prep Ansible surface (patch
# 113, Phase 6 tranche-3 finding F18) without a live
# host:
#   - setup.yml / teardown.yml syntax;
#   - rendering fixtures: the host-prep script/unit
#     and the agent unit (the AF_XDP list passed as
#     REFLEXION_AF_XDP_INTERFACES); a vpp-dpdk render
#     carries none of the AF_XDP surface;
#   - host-prep behaviour against a stub ip (exactly
#     the listed netdevs brought up, no IP configured;
#     management/lo/tailscale0 refused by name; an ip
#     failure fails loudly naming the netdev);
#   - refusal fixtures through tasks/target-checks.yml
#     (empty list, management interface, tailscale0,
#     duplicates refused; the passing configuration).
# Live behaviour (real VPP, real netdevs) is Phase 6
# tranche 4, not claimed here.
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

# ------------------------------------------------- rendering
cat > "$WORK/render.yml" <<EOF
- hosts: localhost
  connection: local
  gather_facts: false
  vars:
    edge_dataplane: vpp-af-xdp
    dpdk_mode: no-pci
    vpp_pci_devices: []
    vpp_uio_driver: vfio-pci
    vpp_main_core: 0
    vpp_workers: ""
    reflexion_vpp_plugins_required: true
    edge_mgmt_interface: enp0s17
    edge_af_xdp_interfaces: [p6-lan1, p6-wan-a]
    edge_af_packet_wan_interfaces: []
    edge_control_plane: frr
    reflexion_agent_launcher: /usr/local/bin/reflexion-agent-launcher
    reflexion_agent_install_dir: /usr/local/lib/reflexion-agent
    edge_upgrade_health_secs: 300
    edge_release_base: ""
    edge_remotevpn_image: ""
  tasks:
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-af-xdp.sh.j2"
        dest: "$WORK/reflexion-af-xdp"
        mode: "0755"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-af-xdp.service.j2"
        dest: "$WORK/reflexion-af-xdp.service"
        mode: "0644"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-agent.service.j2"
        dest: "$WORK/reflexion-agent.service"
        mode: "0644"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/startup.conf.j2"
        dest: "$WORK/startup.conf"
        mode: "0644"
EOF
check "variant rendering playbook runs" \
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/render.yml"
# F21: linux-cp address sync is enabled at provisioning
# on every VPP plane (the agent re-asserts it per apply).
check "startup.conf enables linux-cp lcp-sync (F21)" \
  contains "$WORK/startup.conf" "lcp-sync"
check "host prep script carries exactly the listed netdevs" \
  contains "$WORK/reflexion-af-xdp" "IFACES=(p6-lan1 p6-wan-a)"
check "host prep script carries the management exclusion" \
  contains "$WORK/reflexion-af-xdp" 'MGMT="enp0s17"'
check "host prep unit runs before VPP" \
  contains "$WORK/reflexion-af-xdp.service" "Before=vpp.service"
check "agent unit passes the dataplane spelling" \
  contains "$WORK/reflexion-agent.service" "--dataplane vpp-af-xdp"
check "agent unit passes the AF_XDP list to the agent" \
  contains "$WORK/reflexion-agent.service" \
  "Environment=REFLEXION_AF_XDP_INTERFACES=p6-lan1,p6-wan-a"
check "setup converges the host prep away on a plane switch" \
  contains ansible/edge/setup.yml \
  "Stop and disable the AF_XDP host prep when another plane is selected"
check "setup removes the creation exec on a plane switch" \
  contains ansible/edge/setup.yml \
  "Remove the AF_XDP creation exec when another plane is selected"
check "teardown removes the host prep files" \
  contains ansible/edge/teardown.yml \
  "Remove the AF_XDP host preparation files"

# A vpp-dpdk render carries none of the AF_XDP surface.
sed -e 's/edge_dataplane: vpp-af-xdp/edge_dataplane: vpp-dpdk/' \
    "$WORK/render.yml" > "$WORK/render-dpdk.yml"
check "vpp-dpdk rendering playbook runs" \
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/render-dpdk.yml"
check "vpp-dpdk agent unit carries no AF_XDP list" \
  not_contains "$WORK/reflexion-agent.service" \
  "REFLEXION_AF_XDP_INTERFACES"

# ------------------------------------------- host-prep script
mkdir -p "$WORK/bin"
cat > "$WORK/bin/ip" <<EOF
#!/bin/sh
echo "ip \$*" >> "$WORK/calls.log"
EOF
chmod +x "$WORK/bin/ip"
: > "$WORK/calls.log"
REFLEXION_IP="$WORK/bin/ip" "$WORK/reflexion-af-xdp" \
  > "$WORK/prepare.out" 2>&1
check "host prep exits 0" test "$?" -eq 0
check "host prep brings the LAN netdev up" \
  contains "$WORK/calls.log" "ip link set dev p6-lan1 up"
check "host prep brings the WAN netdev up" \
  contains "$WORK/calls.log" "ip link set dev p6-wan-a up"
check "host prep touches no management interface" \
  not_contains "$WORK/calls.log" "enp0s17"
check "host prep touches no tailscale0" \
  not_contains "$WORK/calls.log" "tailscale0"
check "host prep configures no IP address" \
  not_contains "$WORK/calls.log" "addr add"

# A list naming the management interface / tailscale0
# is refused by name and those netdevs are not touched.
sed -e 's/IFACES=(p6-lan1 p6-wan-a)/IFACES=(p6-lan1 enp0s17 tailscale0 lo)/' \
    "$WORK/reflexion-af-xdp" > "$WORK/reflexion-af-xdp-bad"
chmod +x "$WORK/reflexion-af-xdp-bad"
: > "$WORK/calls.log"
REFLEXION_IP="$WORK/bin/ip" "$WORK/reflexion-af-xdp-bad" \
  > "$WORK/prepare-bad.out" 2>&1
check "host prep refuses an untouchable list" test "$?" -ne 0
check "host prep names the management refusal" \
  contains "$WORK/prepare-bad.out" "enp0s17 is the management interface"
check "host prep names the tailscale0 refusal" \
  contains "$WORK/prepare-bad.out" "tailscale0 can never be a dataplane netdev"
check "host prep still ups the legitimate netdev" \
  contains "$WORK/calls.log" "ip link set dev p6-lan1 up"
check "host prep never ups the management interface" \
  not_contains "$WORK/calls.log" "dev enp0s17 up"
check "host prep never ups tailscale0" \
  not_contains "$WORK/calls.log" "dev tailscale0 up"

# An ip failure fails loudly naming the netdev.
cat > "$WORK/bin/ip-fail" <<EOF
#!/bin/sh
echo "ip \$*" >> "$WORK/calls.log"
exit 1
EOF
chmod +x "$WORK/bin/ip-fail"
REFLEXION_IP="$WORK/bin/ip-fail" "$WORK/reflexion-af-xdp" \
  > "$WORK/prepare-fail.out" 2>&1
check "host prep fails when ip fails" test "$?" -ne 0
check "host prep names the failed netdev" \
  contains "$WORK/prepare-fail.out" "cannot bring AF_XDP host netdev p6-lan1 up"

# --------------------------------------------- refusal fixtures
cat > "$WORK/checks.yml" <<EOF
- hosts: localhost
  connection: local
  gather_facts: false
  tasks:
    - ansible.builtin.include_tasks: "$PWD/ansible/edge/tasks/target-checks.yml"
EOF
run_checks() { # run_checks <extra-vars-json>
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/checks.yml" -e "$1" \
    > "$WORK/checks.out" 2>&1
}
BASE='"edge_target":"vm","edge_dataplane":"vpp-af-xdp","dpdk_mode":"no-pci","edge_mgmt_interface":"enp0s17","vpp_pci_devices":[],"reflexion_sysfs_root":"/sys"'

run_checks "{$BASE,\"edge_af_xdp_interfaces\":[\"p6-lan1\",\"p6-wan-a\"]}"
check "valid AF_XDP configuration passes target checks" test "$?" -eq 0

run_checks "{$BASE,\"edge_af_xdp_interfaces\":[]}"
check "empty AF_XDP list refused" test "$?" -ne 0
check "empty-list refusal explains the requirement" \
  contains "$WORK/checks.out" "non-empty"

run_checks "{$BASE,\"edge_af_xdp_interfaces\":[\"p6-lan1\",\"enp0s17\"]}"
check "management interface in AF_XDP list refused" test "$?" -ne 0
check "management refusal names the interface" \
  contains "$WORK/checks.out" "enp0s17"

run_checks "{$BASE,\"edge_af_xdp_interfaces\":[\"tailscale0\"]}"
check "tailscale0 in AF_XDP list refused" test "$?" -ne 0

run_checks "{$BASE,\"edge_af_xdp_interfaces\":[\"p6-lan1\",\"p6-lan1\"]}"
check "duplicate AF_XDP list refused" test "$?" -ne 0

if [ "$fail" -eq 0 ]; then echo "all AF_XDP Ansible checks passed"; else echo "AF_XDP Ansible checks FAILED"; fi
exit "$fail"
