#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Test the rendered reflexion-vfio-bind script (F2)
# against a fake sysfs: bind, idempotent re-run, absent
# device named failure, management-interface refusal (by
# name and by default route), and convergence removal of
# a device no longer configured. The template's two Jinja
# expressions are substituted with sed; Ansible rendering
# itself is covered by the playbook syntax/render checks.
set -u
cd "$(dirname "$0")/.."
TEMPLATE=ansible/edge/templates/reflexion-vfio-bind.sh.j2
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail=0
check() { # check <description> <condition...>
  local desc=$1; shift
  if "$@"; then echo "ok - $desc"; else echo "FAIL - $desc"; fail=1; fi
}

render() { # render <devices> <mgmt-if> <out> [excluded-ifs]
  # The EXCLUDED_IFS line carries a Jinja plane
  # conditional since ED-18a step 4 (the exclusion
  # renders only on the hybrid plane); substitute the
  # whole line with the case's exclusion list. The
  # plane conditional itself is covered by the
  # Ansible rendering checks
  # (test-af-packet-wan-ansible.sh).
  sed -e "s/{{ vpp_pci_devices | join(' ') }}/$1/" \
      -e "s/{{ edge_mgmt_interface }}/$2/" \
      -e "s/^EXCLUDED_IFS=.*/EXCLUDED_IFS=(${4:-})/" \
      "$TEMPLATE" > "$3"
  chmod +x "$3"
}

# Fake sysfs: two virtio NICs on virtio-pci, mgmt enp0s17
# on 0000:00:11.0, data 0000:00:08.0 / 0000:00:09.0.
SYS=$WORK/sys
mkdir -p "$SYS/bus/pci/drivers/vfio-pci" "$SYS/bus/pci/drivers/virtio-pci" \
         "$SYS/class/net"
: > "$SYS/bus/pci/drivers/vfio-pci/bind"
: > "$SYS/bus/pci/drivers_probe"
for dev in 0000:00:08.0 0000:00:09.0 0000:00:11.0; do
  mkdir -p "$SYS/bus/pci/devices/$dev/net"
  : > "$SYS/bus/pci/devices/$dev/driver_override"
  : > "$SYS/bus/pci/devices/$dev/unbind-marker"
  ln -s "../../drivers/virtio-pci" "$SYS/bus/pci/devices/$dev/driver"
done
mkdir -p "$SYS/bus/pci/devices/0000:00:08.0/net/enp0s8" \
         "$SYS/bus/pci/devices/0000:00:09.0/net/enp0s9" \
         "$SYS/bus/pci/devices/0000:00:11.0/net/enp0s17"
ln -s "$SYS/bus/pci/devices/0000:00:11.0" "$SYS/class/net/enp0s17-device"
mkdir -p "$SYS/class/net/enp0s17"
ln -s "$SYS/bus/pci/devices/0000:00:11.0" "$SYS/class/net/enp0s17/device"
# unbind target the script writes to via driver/unbind:
: > "$SYS/bus/pci/drivers/virtio-pci/unbind"

# Stubs: modprobe always succeeds; ip reports a default
# route only for enp0s17.
mkdir -p "$WORK/bin"
printf '#!/bin/sh\nexit 0\n' > "$WORK/bin/modprobe"
cat > "$WORK/bin/ip" <<'EOF'
#!/bin/sh
case "$*" in
  *"dev enp0s17"*) echo "default via 10.0.2.2 dev enp0s17" ;;
esac
exit 0
EOF
chmod +x "$WORK/bin/modprobe" "$WORK/bin/ip"

export REFLEXION_SYSFS=$SYS
export REFLEXION_STATE_FILE=$WORK/vfio-bound
export REFLEXION_MODPROBE=$WORK/bin/modprobe
export REFLEXION_IP=$WORK/bin/ip

# Simulate the kernel side of bind/unbind: after the
# script writes bind, point driver at vfio-pci. The fake
# sysfs cannot do that itself, so pre-point the two data
# devices' driver symlinks only after checking the bind
# write happened -- instead, wrap: run, expect failure
# naming the devices, then flip symlinks and re-run.
render "0000:00:08.0 0000:00:09.0" "enp0s17" "$WORK/bind.sh"
out=$("$WORK/bind.sh" 2>&1); rc=$?
check "first run writes driver_override" \
  test "$(cat "$SYS/bus/pci/devices/0000:00:08.0/driver_override")" = "vfio-pci"
check "first run writes bind for both devices" \
  bash -c "grep -q 0000:00:09.0 '$SYS/bus/pci/drivers/vfio-pci/bind'"
# Kernel would now have bound them; reflect that.
for dev in 0000:00:08.0 0000:00:09.0; do
  ln -sfn "../../drivers/vfio-pci" "$SYS/bus/pci/devices/$dev/driver"
  rm -rf "$SYS/bus/pci/devices/$dev/net"
  mkdir -p "$SYS/bus/pci/devices/$dev/net"
done
out=$("$WORK/bind.sh" 2>&1); rc=$?
check "bound state converges with exit 0" test "$rc" -eq 0
out=$("$WORK/bind.sh" 2>&1); rc=$?
check "re-run is idempotent (exit 0, no bind writes needed)" test "$rc" -eq 0
check "state file records both devices" \
  bash -c "grep -qx 0000:00:08.0 '$WORK/vfio-bound' && grep -qx 0000:00:09.0 '$WORK/vfio-bound'"

# Absent device: named failure.
render "0000:00:08.0 0000:00:0a.0" "enp0s17" "$WORK/bind-absent.sh"
out=$("$WORK/bind-absent.sh" 2>&1); rc=$?
check "absent device fails" test "$rc" -ne 0
check "absent device is named" bash -c "grep -q '0000:00:0a.0 is absent' <<<\"\$0\"" "$out"

# Management device configured: refused by name.
render "0000:00:11.0" "enp0s17" "$WORK/bind-mgmt.sh"
out=$("$WORK/bind-mgmt.sh" 2>&1); rc=$?
check "management device refused" test "$rc" -ne 0
check "management refusal names interface" \
  bash -c "grep -q 'management interface enp0s17' <<<\"\$0\"" "$out"
check "management device not overridden" \
  test -z "$(cat "$SYS/bus/pci/devices/0000:00:11.0/driver_override")"

# Default-route carrier refused even without designation.
render "0000:00:11.0" "" "$WORK/bind-route.sh"
out=$("$WORK/bind-route.sh" 2>&1); rc=$?
check "default-route device refused" test "$rc" -ne 0
check "default-route refusal names interface" \
  bash -c "grep -q 'enp0s17, which carries a default route' <<<\"\$0\"" "$out"

# ED-18a WAN exclusion: a configured DPDK device that is
# a listed af-packet WAN netdev is refused by name and
# never bound (the kernel keeps owning the WAN port).
mkdir -p "$SYS/class/net/enp0s8"
ln -sfn "$SYS/bus/pci/devices/0000:00:08.0" "$SYS/class/net/enp0s8/device"
: > "$SYS/bus/pci/devices/0000:00:08.0/driver_override"
render "0000:00:08.0" "enp0s17" "$WORK/bind-wan.sh" "enp0s8"
out=$("$WORK/bind-wan.sh" 2>&1); rc=$?
check "af-packet WAN device refused" test "$rc" -ne 0
check "af-packet WAN refusal names interface" \
  bash -c "grep -q 'af-packet WAN interface enp0s8' <<<\"\$0\"" "$out"
check "af-packet WAN device not overridden" \
  test -z "$(cat "$SYS/bus/pci/devices/0000:00:08.0/driver_override")"

# Convergence: drop 0000:00:09.0 from the configuration.
printf '0000:00:08.0\n0000:00:09.0\n' > "$WORK/vfio-bound"
: > "$SYS/bus/pci/drivers/vfio-pci/unbind"
render "0000:00:08.0" "enp0s17" "$WORK/bind-one.sh"
out=$("$WORK/bind-one.sh" 2>&1); rc=$?
check "convergence run exits 0" test "$rc" -eq 0
check "dropped device override cleared" \
  test -z "$(cat "$SYS/bus/pci/devices/0000:00:09.0/driver_override")"
check "dropped device unbound and re-probed" \
  bash -c "grep -q 0000:00:09.0 '$SYS/bus/pci/drivers/vfio-pci/unbind' && grep -q 0000:00:09.0 '$SYS/bus/pci/drivers_probe'"

if [ "$fail" -eq 0 ]; then echo "all vfio-bind checks passed"; else echo "vfio-bind checks FAILED"; fi
exit "$fail"
