#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Test the ED-18a af-packet WAN Ansible surface (patch
# 101 step 1, patch 102 step 2, patch 104 step 4
# plane-switch convergence) without a live host:
#   - setup.yml / teardown.yml syntax;
#   - rendering fixtures: startup.conf (af_packet plugin,
#     startup exec reference, LAN-only DPDK device list),
#     the creation exec (qdisc-bypass-disable, physical
#     MAC, single queue, shared MTU), the host-prep
#     script/unit, the agent unit (--dataplane spelling,
#     vpp.service ordering, the WAN list passed as
#     REFLEXION_AF_PACKET_WAN_INTERFACES) and the vfio
#     bind script's
#     WAN exclusion list; a vpp-dpdk render carries none
#     of the af-packet surface;
#   - host-prep behaviour against stub ip/ethtool
#     (explicit offloads, shared MTU, no IP) and verify
#     mode against stub vppctl (present + bypass
#     disabled passes; missing interface, bypass enabled
#     and bypass state absent all fail loudly);
#   - refusal fixtures for design section 4.3 items 1-3
#     and 6 through tasks/target-checks.yml against a
#     fake sysfs, plus the passing configuration.
# Live behaviour (real VPP, real netdevs) is Phase 6 /
# ED-18a.3, not claimed here.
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
    edge_dataplane: vpp-dpdk-afpacket-wan
    dpdk_mode: vm-nic
    vpp_pci_devices: ["0000:03:00.0"]
    vpp_uio_driver: vfio-pci
    vpp_main_core: 0
    vpp_workers: "1-2"
    reflexion_vpp_plugins_required: true
    edge_mgmt_interface: eno1
    edge_af_packet_wan_interfaces: [eth1, eth2]
    edge_af_packet_wan_mtu: 9000
    edge_af_packet_wan_offloads: "on"
    reflexion_af_packet_wan_macs:
      eth1: "52:54:00:aa:bb:01"
      eth2: "52:54:00:aa:bb:02"
    edge_control_plane: frr
    reflexion_agent_launcher: /usr/local/bin/reflexion-agent-launcher
    reflexion_agent_install_dir: /usr/local/lib/reflexion-agent
    edge_upgrade_health_secs: 300
    edge_release_base: ""
    edge_remotevpn_image: ""
  tasks:
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/startup.conf.j2"
        dest: "$WORK/startup.conf"
        mode: "0644"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/af-packet-wan.conf.j2"
        dest: "$WORK/af-packet-wan.conf"
        mode: "0644"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-af-packet-wan.sh.j2"
        dest: "$WORK/reflexion-af-packet-wan"
        mode: "0755"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-af-packet-wan.service.j2"
        dest: "$WORK/reflexion-af-packet-wan.service"
        mode: "0644"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-agent.service.j2"
        dest: "$WORK/reflexion-agent.service"
        mode: "0644"
    - ansible.builtin.template:
        src: "$PWD/ansible/edge/templates/reflexion-vfio-bind.sh.j2"
        dest: "$WORK/reflexion-vfio-bind"
        mode: "0755"
EOF
check "variant rendering playbook runs" \
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/render.yml"

check "startup.conf enables af_packet plugin" \
  contains "$WORK/startup.conf" "plugin af_packet_plugin.so { enable }"
check "startup.conf references the creation exec" \
  contains "$WORK/startup.conf" "startup-config /etc/vpp/af-packet-wan.conf"
check "startup.conf DPDK list is LAN only" \
  contains "$WORK/startup.conf" "dev 0000:03:00.0"
check "startup.conf has no no-pci on the hybrid plane" \
  not_contains "$WORK/startup.conf" "no-pci"
# F21: linux-cp address sync is enabled at provisioning
# on every VPP plane (the agent re-asserts it per apply).
check "startup.conf enables linux-cp lcp-sync (F21)" \
  contains "$WORK/startup.conf" "lcp-sync"
check "creation exec disables qdisc bypass with physical MAC" \
  contains "$WORK/af-packet-wan.conf" \
  "create host-interface name eth1 num-rx-queues 1 num-tx-queues 1 hw-addr 52:54:00:aa:bb:01 qdisc-bypass-disable"
check "creation exec covers the second WAN" \
  contains "$WORK/af-packet-wan.conf" "create host-interface name eth2"
check "creation exec sizes VPP side from the shared MTU" \
  contains "$WORK/af-packet-wan.conf" "set interface mtu 9000 host-eth1"
check "host prep unit runs before VPP" \
  contains "$WORK/reflexion-af-packet-wan.service" "Before=vpp.service"
check "agent unit passes the dataplane spelling" \
  contains "$WORK/reflexion-agent.service" "--dataplane vpp-dpdk-afpacket-wan"
check "agent unit orders after VPP" \
  contains "$WORK/reflexion-agent.service" "vpp.service"
check "agent unit passes the WAN list to the agent" \
  contains "$WORK/reflexion-agent.service" \
  "Environment=REFLEXION_AF_PACKET_WAN_INTERFACES=eth1,eth2"
check "vfio bind script excludes the WAN netdevs" \
  contains "$WORK/reflexion-vfio-bind" "EXCLUDED_IFS=(eth1 eth2)"

# A vpp-dpdk render carries none of the af-packet surface.
sed -e 's/edge_dataplane: vpp-dpdk-afpacket-wan/edge_dataplane: vpp-dpdk/' \
    -e "s|$WORK/startup.conf|$WORK/startup-dpdk.conf|" \
    "$WORK/render.yml" > "$WORK/render-dpdk.yml"
check "vpp-dpdk rendering playbook runs" \
  "$ANSIBLE_PLAYBOOK" -i localhost, "$WORK/render-dpdk.yml"
check "vpp-dpdk startup.conf has no af_packet plugin" \
  not_contains "$WORK/startup-dpdk.conf" "af_packet_plugin"
check "vpp-dpdk startup.conf has no af-packet exec" \
  not_contains "$WORK/startup-dpdk.conf" "af-packet-wan.conf"
check "vpp-dpdk startup.conf enables linux-cp lcp-sync (F21)" \
  contains "$WORK/startup-dpdk.conf" "lcp-sync"
check "vpp-dpdk agent unit carries no WAN list" \
  not_contains "$WORK/reflexion-agent.service" \
  "REFLEXION_AF_PACKET_WAN_INTERFACES"
# Step 4: the vfio WAN exclusion renders only on the
# hybrid plane, so re-listing a former WAN device in
# vpp_pci_devices after a plane switch restores its
# binding even while the WAN list is still populated.
check "vpp-dpdk vfio bind script excludes no WAN netdevs" \
  contains "$WORK/reflexion-vfio-bind" "EXCLUDED_IFS=()"
check "vpp-dpdk vfio bind script carries no stale WAN exclusion" \
  not_contains "$WORK/reflexion-vfio-bind" "EXCLUDED_IFS=(eth1"
# Step 4: a setup re-run selecting another plane
# removes the HTB trees from the listed WAN netdevs
# (the agent's displaced-plan retraction is the second
# layer), never targeting the management interface.
check "setup removes HTB qdiscs on a plane switch away" \
  contains ansible/edge/setup.yml \
  "Remove HTB qdiscs from the af-packet WAN netdevs when another plane is selected"
check "setup plane-switch HTB removal guards the management interface" \
  contains ansible/edge/setup.yml "item != edge_mgmt_interface"

# ------------------------------------------- host-prep script
mkdir -p "$WORK/bin"
cat > "$WORK/bin/ip" <<EOF
#!/bin/sh
echo "ip \$*" >> "$WORK/calls.log"
EOF
cat > "$WORK/bin/ethtool" <<EOF
#!/bin/sh
echo "ethtool \$*" >> "$WORK/calls.log"
EOF
chmod +x "$WORK/bin/ip" "$WORK/bin/ethtool"
: > "$WORK/calls.log"
REFLEXION_IP="$WORK/bin/ip" REFLEXION_ETHTOOL="$WORK/bin/ethtool" \
  "$WORK/reflexion-af-packet-wan" prepare > "$WORK/prepare.out" 2>&1
check "host prep exits 0" test "$?" -eq 0
check "host prep sets shared MTU and link up" \
  contains "$WORK/calls.log" "ip link set dev eth1 mtu 9000 up"
check "host prep explicitly enables offloads (D4)" \
  contains "$WORK/calls.log" "ethtool -K eth2 tso on gso on gro on"
check "host prep configures no IP address" \
  not_contains "$WORK/calls.log" "addr add"

# Verify mode against stub vppctl outputs, in the
# pinned VPP's real shape (patch 102): there is no
# `show host-interface`; the bypass state is the
# `show hardware-interfaces host-<netdev>` detail --
# identity line plus a FEATURES list of enabled
# features only (upstream spelling qdisc-bpass-enabled).
cat > "$WORK/bin/vppctl" <<EOF
#!/bin/sh
case "\$*" in
  *"show hardware-interfaces host-eth1") cat "$WORK/detail-eth1.out" ;;
  *"show hardware-interfaces host-eth2") cat "$WORK/detail-eth2.out" ;;
  *"show interface") cat "$WORK/interface.out" ;;
esac
EOF
chmod +x "$WORK/bin/vppctl"
verify() {
  REFLEXION_VPPCTL="$WORK/bin/vppctl" \
    "$WORK/reflexion-af-packet-wan" verify > "$WORK/verify.out" 2>&1
}
detail() { # detail <netdev> <extra-feature-lines>
  printf 'host-%s 3 up host-%s\n  Linux PACKET socket interface %s\n  FEATURES:\n%s' \
    "$1" "$1" "$1" "$2"
}
printf 'host-eth1 1 up\nethernet0/3/0 2 up\nhost-eth2 3 up\n' > "$WORK/interface.out"
detail eth1 '    cksum-gso-enabled
' > "$WORK/detail-eth1.out"
detail eth2 '    cksum-gso-enabled
' > "$WORK/detail-eth2.out"
verify; check "verify passes with bypass disabled" test "$?" -eq 0

printf 'host-eth1 1 up\nethernet0/3/0 2 up\n' > "$WORK/interface.out"
verify; check "verify fails on missing interface" test "$?" -ne 0
check "verify names the missing interface" \
  contains "$WORK/verify.out" "host-eth2"

printf 'host-eth1 1 up\nhost-eth2 3 up\n' > "$WORK/interface.out"
detail eth1 '    qdisc-bpass-enabled
    cksum-gso-enabled
' > "$WORK/detail-eth1.out"
verify; check "verify fails with bypass enabled" test "$?" -ne 0
check "verify explains the bypass trap" \
  contains "$WORK/verify.out" "skip the kernel qdisc"
check "verify names the bypass-enabled interface" \
  contains "$WORK/verify.out" "host-eth1"

detail eth1 '    cksum-gso-enabled
' > "$WORK/detail-eth1.out"
printf 'host-eth2 3 up host-eth2\n' > "$WORK/detail-eth2.out"
verify; check "verify fails when bypass state is unproven" test "$?" -ne 0
check "verify refuses unproven bypass-off" \
  contains "$WORK/verify.out" "cannot prove qdisc bypass is disabled"
check "verify names the unproven interface" \
  contains "$WORK/verify.out" "host-eth2"

# --------------------------------------------- refusal fixtures
SYS=$WORK/sys
mkdir -p "$SYS/bus/pci/devices/0000:03:00.0/net/lan0" \
         "$SYS/bus/pci/devices/0000:04:00.0/net/wan0"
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
BASE='"edge_target":"vm","edge_dataplane":"vpp-dpdk-afpacket-wan","dpdk_mode":"vm-nic","edge_mgmt_interface":"mgmt0","edge_af_packet_wan_mtu":1500,"edge_af_packet_wan_offloads":"on","reflexion_sysfs_root":"'"$SYS"'"'

run_checks "{$BASE,\"vpp_pci_devices\":[\"0000:03:00.0\"],\"edge_af_packet_wan_interfaces\":[\"wan0\"]}"
check "valid hybrid configuration passes target checks" test "$?" -eq 0

run_checks "{$BASE,\"vpp_pci_devices\":[\"0000:03:00.0\"],\"edge_af_packet_wan_interfaces\":[\"mgmt0\"]}"
check "rule 1: management interface in WAN list refused" test "$?" -ne 0
check "rule 1 refusal names the management interface" \
  contains "$WORK/checks.out" "never the management interface"

run_checks "{$BASE,\"vpp_pci_devices\":[\"0000:03:00.0\"],\"edge_af_packet_wan_interfaces\":[]}"
check "rule 3: empty WAN list refused" test "$?" -ne 0

run_checks "{${BASE/vm-nic/no-pci},\"vpp_pci_devices\":[],\"edge_af_packet_wan_interfaces\":[\"wan0\"]}"
check "rule 6: dpdk_mode no-pci refused" test "$?" -ne 0
check "rule 6 refusal explains the LAN side" \
  contains "$WORK/checks.out" "LAN side needs its"

run_checks "{$BASE,\"vpp_pci_devices\":[\"0000:04:00.0\"],\"edge_af_packet_wan_interfaces\":[\"wan0\"]}"
check "rule 2: device both DPDK and af-packet WAN refused" test "$?" -ne 0
check "rule 2 refusal explains the overlap" \
  contains "$WORK/checks.out" "cannot"

if [ "$fail" -eq 0 ]; then echo "all af-packet WAN Ansible checks passed"; else echo "af-packet WAN Ansible checks FAILED"; fi
exit "$fail"
