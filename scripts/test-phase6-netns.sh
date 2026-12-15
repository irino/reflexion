#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
#
# test-phase6-netns.sh -- stub test for phase6-netns.sh setup,
# finding F22: setup must disable tx checksum / TSO / GSO /
# GRO on every lab veth end (host and namespace sides), or
# namespace kernels emit CHECKSUM_PARTIAL frames that the
# AF-XDP plane forwards with a corrupt TCP/UDP checksum.
# Also: a failing ethtool must fail setup loudly, never
# leave the artifact in place silently.
#
# Runs unprivileged: ip/ethtool/id/sysctl are stubs on PATH
# that log their arguments. The ip stub reports no existing
# namespaces/interfaces, so setup takes the create path.
set -u

here=$(dirname "$0")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM
mkdir -p "$work/bin"
log="$work/calls.log"
: >"$log"
export P6_TEST_LOG="$log"

cat >"$work/bin/ip" <<'EOF'
#!/bin/sh
echo "ip $*" >>"$P6_TEST_LOG"
case "$*" in
    "netns list") exit 0 ;;
    *"link show"*) exit 1 ;;  # nothing exists yet
    "netns exec "*" ethtool "*)
        # Simulate the namespace-side ethtool; honour the
        # failure injection flag like the host-side stub.
        [ -f "$P6_TEST_LOG.fail-ethtool" ] && exit 1
        exit 0 ;;
    *) exit 0 ;;
esac
EOF
cat >"$work/bin/ethtool" <<'EOF'
#!/bin/sh
echo "ethtool $*" >>"$P6_TEST_LOG"
[ -f "$P6_TEST_LOG.fail-ethtool" ] && exit 1
exit 0
EOF
cat >"$work/bin/id" <<'EOF'
#!/bin/sh
[ "$1" = "-u" ] && echo 0
EOF
cat >"$work/bin/sysctl" <<'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$work/bin/ip" "$work/bin/ethtool" "$work/bin/id" \
    "$work/bin/sysctl"

fail() {
    echo "FAIL: $*" >&2
    echo "--- stub call log ---" >&2
    cat "$log" >&2
    exit 1
}

run_setup() {
    PATH="$work/bin:$PATH" \
        P6_NETNS_STATE="$work/state" \
        sh "$here/phase6-netns.sh" setup
}

# 1. Setup succeeds and disables offloads on all 8 veth ends:
#    3 host ends directly, 5 namespace ends via netns exec.
run_setup >"$work/out1" 2>&1 || fail "setup failed: $(cat "$work/out1")"
for ifname in p6-lan1 p6-wan-a p6-wan-b; do
    grep -qx "ethtool -K $ifname tx off tso off gso off gro off" \
        "$log" || fail "host end $ifname offloads not disabled"
done
for spec in "p6-client1 eth0" "p6-edge2 wan-a" "p6-edge2 wan-b" \
    "p6-edge2 lan2" "p6-client2 eth0"; do
    set -- $spec
    grep -qx "ip netns exec $1 ethtool -K $2 tx off tso off gso off gro off" \
        "$log" || fail "namespace end $1/$2 offloads not disabled"
done

# 2. Re-running setup (idempotent convergence) re-asserts
#    the offload state instead of skipping it.
: >"$log"
run_setup >"$work/out2" 2>&1 || fail "setup re-run failed: $(cat "$work/out2")"
count=$(grep -c "ethtool -K" "$log")
[ "$count" -eq 8 ] ||
    fail "setup re-run issued $count ethtool -K calls, want 8"

# 3. A failing ethtool fails setup loudly, naming F22.
: >"$log"
touch "$log.fail-ethtool"
if run_setup >"$work/out3" 2>&1; then
    fail "setup succeeded despite ethtool failure"
fi
grep -q "F22" "$work/out3" ||
    fail "ethtool failure message does not name F22: $(cat "$work/out3")"

echo "test-phase6-netns: ok (F22 offloads disabled on all lab veth ends, re-asserted, loud failure)"
