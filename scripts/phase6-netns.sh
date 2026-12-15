#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
#
# phase6-netns.sh -- single-VM (network namespace) variant of the
# Phase 6 lab topology. See docs/phase6-validation-runbook.md
# section 12.
#
# The host namespace stays edge1 (the existing VM: backend,
# registered agent, management NAT NIC). Three namespaces play
# the other machines of the multi-VM topology:
#
#   p6-client1  LAN peer behind edge1      (client1)
#   p6-edge2    plain-Linux peer edge      (edge2, NOT a second
#               registered reflexion device -- see runbook 12.2)
#   p6-client2  LAN peer behind p6-edge2   (client2)
#
# Host-side veth ends are p6-lan1 / p6-wan-a / p6-wan-b. They are
# brought up WITHOUT addresses: addressing the edge interfaces is
# the management workflow's job (the sync engine is under test),
# exactly as in the multi-VM topology. Peer-side addressing and
# routes follow the runbook's fixed plan (section 1.3) and are
# set here, because the peers are plain Linux, not managed
# devices.
#
# Offloads: setup disables tx checksum / TSO / GSO / GRO on
# every lab veth end (host and namespace sides). A veth peer
# advertises checksum offload, so a namespace kernel leaves
# TCP/UDP checksums partial (CHECKSUM_PARTIAL: the field
# holds only the pseudo-header sum) expecting the receiving
# side to complete them. On the kernel plane the host stack
# understands that metadata and the legs pass; on the
# AF-XDP plane the XDP program takes the frame before the
# host stack ever sees it, VPP NAT44 incrementally updates
# the partial field as if it were a full checksum, and the
# far client drops the SYN for a bad checksum (Phase 6
# tranche-4 finding F22 -- a lab artifact, not a product
# defect: a real NIC completes the checksum on the wire
# before AF-XDP receives the frame, and ICMP, which has no
# pseudo-header, was unaffected). Disabling the offloads
# makes every lab sender emit wire-complete frames, which
# is what the multi-VM topology's virtual NICs deliver.
#
# Safety: this script only ever creates, modifies or deletes
# objects with the fixed p6- names above. It never touches any
# other interface; in particular the management interface is
# out of reach by construction, and setting P6_MGMT_IF to one
# of the p6- names is refused outright. Everything created is
# recorded in a state file; teardown deletes exactly the
# recorded objects and nothing else. Setup is idempotent:
# re-running it converges instead of duplicating.
#
# Usage:
#   sudo sh phase6-netns.sh setup
#   sudo sh phase6-netns.sh teardown
#   sh phase6-netns.sh status
#   sudo sh phase6-netns.sh netem <wan-a|wan-b> <profile> [--both]
#        profiles: clear mild delay400 jitter loss
#        (applied on the p6-edge2 egress toward edge1; --both
#        also impairs edge1's egress on the host veth end --
#        note that replaces any tc qdisc there, so do not
#        combine --both with the tc HTB leg of P6-12)
#   sudo sh phase6-netns.sh carrier <wan-a|wan-b|lan1> <down|up>
#        (toggles the peer end, simulating a cable pull; the
#        host veth end loses carrier with it)
#   sudo sh phase6-netns.sh exec <client1|edge2|client2> <cmd...>
set -u

STATE=${P6_NETNS_STATE:-/run/phase6-netns.state}
NS_CLIENT1=p6-client1
NS_EDGE2=p6-edge2
NS_CLIENT2=p6-client2
HOST_IFS="p6-lan1 p6-wan-a p6-wan-b"
NAMESPACES="$NS_CLIENT1 $NS_EDGE2 $NS_CLIENT2"

die() {
    echo "phase6-netns: $*" >&2
    exit 1
}

usage() {
    sed -n '2,65p' "$0" | sed 's/^# \{0,1\}//'
}

# The management interface is never ours to touch. The script
# only operates on the fixed p6- names, so the only way the
# operator could point it at management is by declaring a p6-
# name to BE the management interface -- refuse that, and also
# refuse a management name that collides with a namespace.
check_mgmt() {
    mgmt=${P6_MGMT_IF:-}
    [ -n "$mgmt" ] || return 0
    for name in $HOST_IFS $NAMESPACES; do
        if [ "$mgmt" = "$name" ]; then
            die "P6_MGMT_IF=$mgmt collides with a lab object name; refusing"
        fi
    done
}

need_root() {
    [ "$(id -u)" = "0" ] || die "must run as root (sudo sh $0 $*)"
    command -v ip >/dev/null 2>&1 || die "iproute2 (ip) not found"
}

# offloads_off <namespace-or-empty> <interface> -- disable
# tx checksum / TSO / GSO / GRO (finding F22, header note).
# Fail loudly: a lab that cannot do this silently re-creates
# the partial-checksum artifact on the AF-XDP legs.
offloads_off() {
    if [ -n "$1" ]; then
        ip netns exec "$1" ethtool -K "$2" tx off tso off gso off gro off ||
            die "ethtool -K $2 tx/tso/gso/gro off failed in $1 (finding F22: lab veth offloads must be off)"
    else
        ethtool -K "$2" tx off tso off gso off gro off ||
            die "ethtool -K $2 tx/tso/gso/gro off failed (finding F22: lab veth offloads must be off)"
    fi
}

ns_exists() {
    ip netns list 2>/dev/null | awk '{print $1}' | grep -qx "$1"
}

if_exists() {
    ip link show dev "$1" >/dev/null 2>&1
}

# Record a created object once (idempotent setup re-runs must
# not duplicate state lines).
record() {
    touch "$STATE" 2>/dev/null || die "cannot write state file $STATE"
    grep -qx "$1" "$STATE" 2>/dev/null || echo "$1" >>"$STATE"
}

ensure_ns() {
    if ns_exists "$1"; then
        # Adopt only namespaces we recorded; a foreign namespace
        # with our name is the operator's, not ours to reuse.
        if [ -f "$STATE" ] && grep -qx "ns $1" "$STATE"; then
            return 0
        fi
        die "namespace $1 exists but is not in $STATE; refusing to adopt it (teardown by hand or remove it first)"
    fi
    ip netns add "$1" || die "ip netns add $1 failed"
    record "ns $1"
}

# ensure_veth <host-if> <namespace> <peer-if>
ensure_veth() {
    host_if=$1 ns=$2 peer_if=$3
    if if_exists "$host_if"; then
        if [ -f "$STATE" ] && grep -qx "if $host_if" "$STATE"; then
            ip link set dev "$host_if" up
            return 0
        fi
        die "interface $host_if exists but is not in $STATE; refusing to adopt it"
    fi
    ip link add "$host_if" type veth peer name "$peer_if" ||
        die "creating veth $host_if/$peer_if failed"
    record "if $host_if"
    ip link set dev "$peer_if" netns "$ns" ||
        die "moving $peer_if into $ns failed"
    ip link set dev "$host_if" up
    ip -n "$ns" link set dev lo up
    ip -n "$ns" link set dev "$peer_if" up
}

# addr <ns> <if> <cidr> -- idempotent address assignment.
addr() {
    ip -n "$1" address add "$3" dev "$2" 2>/dev/null || true
}

# route <ns> <args...> -- idempotent route (replace semantics).
route() {
    ns=$1; shift
    ip -n "$ns" route replace "$@" 2>/dev/null || true
}
route6() {
    ns=$1; shift
    ip -n "$ns" -6 route replace "$@" 2>/dev/null || true
}

cmd_setup() {
    check_mgmt
    need_root setup

    ensure_ns "$NS_CLIENT1"
    ensure_ns "$NS_EDGE2"
    ensure_ns "$NS_CLIENT2"

    ensure_veth p6-lan1 "$NS_CLIENT1" eth0
    ensure_veth p6-wan-a "$NS_EDGE2" wan-a
    ensure_veth p6-wan-b "$NS_EDGE2" wan-b
    # client2 hangs off p6-edge2's lan2: both ends live in
    # namespaces, so create in edge2 and move the peer over.
    if ! ip -n "$NS_EDGE2" link show dev lan2 >/dev/null 2>&1; then
        if ip -n "$NS_CLIENT2" link show dev eth0 >/dev/null 2>&1; then
            die "p6-client2 eth0 exists without p6-edge2 lan2; inconsistent lab state, teardown first"
        fi
        ip -n "$NS_EDGE2" link add lan2 type veth peer name eth0 ||
            die "creating veth lan2/eth0 failed"
        record "if-in-ns $NS_EDGE2 lan2"
        ip -n "$NS_EDGE2" link set dev eth0 netns "$NS_CLIENT2" ||
            die "moving client2 eth0 into $NS_CLIENT2 failed"
    fi
    ip -n "$NS_EDGE2" link set dev lan2 up
    ip -n "$NS_CLIENT2" link set dev lo up
    ip -n "$NS_CLIENT2" link set dev eth0 up
    ip -n "$NS_CLIENT1" link set dev lo up

    # Peer addressing, runbook section 1.3 (fictional, fixed).
    # client1: 192.168.50.10/24, fd00:50::10/64, gw edge .1/::1
    addr "$NS_CLIENT1" eth0 192.168.50.10/24
    addr "$NS_CLIENT1" eth0 fd00:50::10/64
    route "$NS_CLIENT1" default via 192.168.50.1
    route6 "$NS_CLIENT1" default via fd00:50::1
    # edge2: wan-a 10.10.1.2/30 fd00:a::2/64,
    #        wan-b 10.10.2.2/30 fd00:b::2/64,
    #        lan2 192.168.60.1/24 fd00:60::1/64
    addr "$NS_EDGE2" wan-a 10.10.1.2/30
    addr "$NS_EDGE2" wan-a fd00:a::2/64
    addr "$NS_EDGE2" wan-b 10.10.2.2/30
    addr "$NS_EDGE2" wan-b fd00:b::2/64
    addr "$NS_EDGE2" lan2 192.168.60.1/24
    addr "$NS_EDGE2" lan2 fd00:60::1/64
    # client2: 192.168.60.10/24, fd00:60::10/64, gw edge2 .1/::1
    addr "$NS_CLIENT2" eth0 192.168.60.10/24
    addr "$NS_CLIENT2" eth0 fd00:60::10/64
    route "$NS_CLIENT2" default via 192.168.60.1
    route6 "$NS_CLIENT2" default via fd00:60::1

    # edge2 is a plain router between its LAN and the WANs.
    ip netns exec "$NS_EDGE2" sysctl -qw net.ipv4.ip_forward=1
    ip netns exec "$NS_EDGE2" sysctl -qw net.ipv6.conf.all.forwarding=1
    # Return routes toward lan1 on both WANs (wan-b higher
    # metric: the peer side is plain routing, path selection
    # under test is edge1's egress policy).
    route "$NS_EDGE2" 192.168.50.0/24 via 10.10.1.1 dev wan-a metric 10
    route "$NS_EDGE2" 192.168.50.0/24 via 10.10.2.1 dev wan-b metric 20
    route6 "$NS_EDGE2" fd00:50::/64 via fd00:a::1 dev wan-a metric 10
    route6 "$NS_EDGE2" fd00:50::/64 via fd00:b::1 dev wan-b metric 20

    # Finding F22: no partial-checksum / GSO frames into
    # AF-XDP. Every lab veth end, both sides, re-asserted
    # on every setup run (idempotent convergence).
    command -v ethtool >/dev/null 2>&1 ||
        die "ethtool not found (needed to disable lab veth offloads, finding F22)"
    for host_if in $HOST_IFS; do
        offloads_off "" "$host_if"
    done
    offloads_off "$NS_CLIENT1" eth0
    offloads_off "$NS_EDGE2" wan-a
    offloads_off "$NS_EDGE2" wan-b
    offloads_off "$NS_EDGE2" lan2
    offloads_off "$NS_CLIENT2" eth0

    echo "phase6-netns: lab up (state: $STATE)"
    echo "  host veth ends (unaddressed, agent-owned): $HOST_IFS"
    echo "  namespaces: $NAMESPACES"
    echo "  next: configure edge1 interfaces via the management"
    echo "  workflow (runbook 12.3), then run the tests."
}

cmd_teardown() {
    check_mgmt
    need_root teardown
    if [ ! -f "$STATE" ]; then
        # Nothing recorded: delete nothing. Foreign p6- objects
        # are the operator's problem to inspect, not ours to
        # guess at.
        for ns in $NAMESPACES; do
            if ns_exists "$ns"; then
                die "no state file but namespace $ns exists; refusing to guess ownership"
            fi
        done
        echo "phase6-netns: nothing recorded, nothing to tear down"
        return 0
    fi
    # Namespaces first: deleting one destroys its veth ends,
    # which destroys the host ends with them.
    for ns in $NAMESPACES; do
        if grep -qx "ns $ns" "$STATE" && ns_exists "$ns"; then
            ip netns del "$ns" || die "ip netns del $ns failed"
        fi
    done
    for host_if in $HOST_IFS; do
        if grep -qx "if $host_if" "$STATE" && if_exists "$host_if"; then
            ip link del "$host_if" || die "ip link del $host_if failed"
        fi
    done
    rm -f "$STATE"
    echo "phase6-netns: lab torn down, prior state restored"
}

cmd_status() {
    check_mgmt
    echo "state file: $STATE $( [ -f "$STATE" ] && echo '(present)' || echo '(absent)' )"
    for ns in $NAMESPACES; do
        if ns_exists "$ns"; then
            echo "== namespace $ns"
            ip -n "$ns" -brief address 2>/dev/null
            ip -n "$ns" route 2>/dev/null | sed 's/^/   /'
        else
            echo "== namespace $ns (absent)"
        fi
    done
    for host_if in $HOST_IFS; do
        echo "== host $host_if"
        ip -brief link show dev "$host_if" 2>/dev/null ||
            echo "   (absent)"
        tc qdisc show dev "$host_if" 2>/dev/null | sed 's/^/   /'
    done
}

netem_args() {
    case $1 in
        mild)     echo "delay 50ms 10ms loss 0.5%" ;;
        delay400) echo "delay 400ms loss 5%" ;;
        jitter)   echo "delay 100ms 50ms distribution normal" ;;
        loss)     echo "loss 10% 25%" ;;
        *)        return 1 ;;
    esac
}

cmd_netem() {
    check_mgmt
    link=${1:?usage: netem <wan-a|wan-b> <profile> [--both]}
    profile=${2:?usage: netem <wan-a|wan-b> <profile> [--both]}
    both=${3:-}
    case $link in
        wan-a|wan-b) ;;
        *) die "netem link must be wan-a or wan-b (got $link)" ;;
    esac
    if [ "$profile" != "clear" ]; then
        args=$(netem_args "$profile") ||
            die "unknown netem profile $profile (clear mild delay400 jitter loss)"
    fi
    need_root netem
    ns_exists "$NS_EDGE2" || die "$NS_EDGE2 absent; run setup first"
    if [ "$profile" = "clear" ]; then
        ip netns exec "$NS_EDGE2" tc qdisc del dev "$link" root 2>/dev/null || true
        if [ "$both" = "--both" ]; then
            tc qdisc del dev "p6-$link" root 2>/dev/null || true
        fi
        echo "phase6-netns: netem cleared on $link"
        return 0
    fi
    # Peer egress (edge2 -> edge1) by default: this is the
    # impairment the quality monitor measures on the link, and
    # it leaves edge1's own tc tree (P6-12 HTB) untouched.
    # shellcheck disable=SC2086
    ip netns exec "$NS_EDGE2" tc qdisc replace dev "$link" root netem $args ||
        die "applying netem in $NS_EDGE2 failed"
    if [ "$both" = "--both" ]; then
        # shellcheck disable=SC2086
        tc qdisc replace dev "p6-$link" root netem $args ||
            die "applying netem on p6-$link failed"
    fi
    echo "phase6-netns: netem $profile on $link${both:+ (both directions)}"
}

cmd_carrier() {
    check_mgmt
    link=${1:?usage: carrier <wan-a|wan-b|lan1> <down|up>}
    state=${2:?usage: carrier <wan-a|wan-b|lan1> <down|up>}
    case $state in
        down|up) ;;
        *) die "carrier state must be down or up (got $state)" ;;
    esac
    need_root carrier
    case $link in
        wan-a|wan-b)
            ns_exists "$NS_EDGE2" || die "$NS_EDGE2 absent; run setup first"
            ip -n "$NS_EDGE2" link set dev "$link" "$state" ;;
        lan1)
            ns_exists "$NS_CLIENT1" || die "$NS_CLIENT1 absent; run setup first"
            ip -n "$NS_CLIENT1" link set dev eth0 "$state" ;;
        *) die "carrier link must be wan-a, wan-b or lan1 (got $link)" ;;
    esac
    echo "phase6-netns: $link carrier $state (peer end toggled)"
}

cmd_exec() {
    check_mgmt
    who=${1:?usage: exec <client1|edge2|client2> <cmd...>}
    shift
    [ $# -ge 1 ] || die "exec needs a command"
    case $who in
        client1) ns=$NS_CLIENT1 ;;
        edge2)   ns=$NS_EDGE2 ;;
        client2) ns=$NS_CLIENT2 ;;
        *) die "exec target must be client1, edge2 or client2 (got $who)" ;;
    esac
    need_root exec
    ns_exists "$ns" || die "$ns absent; run setup first"
    exec ip netns exec "$ns" "$@"
}

case ${1:-} in
    setup)    shift; cmd_setup "$@" ;;
    teardown) shift; cmd_teardown "$@" ;;
    status)   shift; cmd_status "$@" ;;
    netem)    shift; cmd_netem "$@" ;;
    carrier)  shift; cmd_carrier "$@" ;;
    exec)     shift; cmd_exec "$@" ;;
    -h|--help|help|"") usage ;;
    *) die "unknown subcommand $1 (setup teardown status netem carrier exec)" ;;
esac
