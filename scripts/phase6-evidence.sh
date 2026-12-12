#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
#
# phase6-evidence.sh -- capture one Phase 6 evidence bundle on an edge
# (or client) VM. See docs/phase6-validation-runbook.md section 3.
#
# Usage:  sh phase6-evidence.sh <test-id> [output-dir]
#         e.g. sh phase6-evidence.sh P6-07 ~/phase6-results
#
# The bundle is a directory of plain-text captures plus a SHA256SUMS
# over them, tarred next to itself. It deliberately captures NO
# secrets: no identity.json, no environment files, no private keys,
# no tokens. Review the bundle before sharing it anyway -- interface
# addresses and hostnames are in there by design.
#
# Every probe is best-effort: a missing tool or a stopped service is
# recorded as such instead of aborting the capture, because "vpp was
# down at capture time" is itself evidence.
set -u

TEST_ID=${1:?usage: phase6-evidence.sh <test-id> [output-dir]}
OUT_ROOT=${2:-"$HOME/phase6-results"}
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
HOST=$(hostname -s 2>/dev/null || echo unknown)
DIR="$OUT_ROOT/${TEST_ID}-${HOST}-${STAMP}"
mkdir -p "$DIR"

# run <name> <command...> -- capture stdout+stderr and the exit code.
run() {
    name=$1; shift
    {
        echo "\$ $*"
        "$@" 2>&1
        echo "[exit $?]"
    } > "$DIR/$name.txt" 2>&1 || true
}

# run_sh <name> <shell snippet> -- for pipelines/redirections.
run_sh() {
    name=$1; snippet=$2
    {
        echo "\$ $snippet"
        sh -c "$snippet" 2>&1
        echo "[exit $?]"
    } > "$DIR/$name.txt" 2>&1 || true
}

# --- identity of the run -------------------------------------------------
{
    echo "test-id: $TEST_ID"
    echo "host: $HOST"
    echo "captured-utc: $STAMP"
    echo "kernel: $(uname -srmo 2>/dev/null)"
    grep -E '^(PRETTY_NAME|VERSION_ID)=' /etc/os-release 2>/dev/null
    echo "uptime: $(uptime 2>/dev/null)"
} > "$DIR/00-meta.txt"

# --- versions / pins ------------------------------------------------------
run 01-agent-version reflexion-agent version
run_sh 02-packages "dpkg-query -W -f='\${Package} \${Version}\n' 'vpp*' 'frr*' zebra-rs cradle-rs strongswan-swanctl docker.io ntopng 2>/dev/null | sort -u"
run_sh 03-apt-pins "apt-cache policy vpp frr zebra-rs cradle-rs 2>/dev/null"

# --- services -------------------------------------------------------------
run_sh 04-services "systemctl --no-pager --full status vpp frr zebra-rs reflexion-agent reflexion-agent-ui strongswan 2>&1 | head -n 200"
run_sh 05-journal-agent "journalctl -u reflexion-agent --no-pager -n 300 2>&1"
run_sh 06-journal-vpp "journalctl -u vpp --no-pager -n 100 2>&1"

# --- agent state (no secrets: status output and file listing only) -------
run 07-agent-status reflexion-agent status
run_sh 08-state-dir "ls -la /var/lib/reflexion-agent 2>&1"
if [ -r /var/lib/reflexion-agent/upgrade.json ]; then
    cp /var/lib/reflexion-agent/upgrade.json "$DIR/09-upgrade.json" 2>/dev/null || true
fi
run_sh 10-agent-layout "ls -la /usr/local/lib/reflexion-agent /usr/local/lib/reflexion-agent/versions 2>&1; readlink /usr/local/lib/reflexion-agent/current /usr/local/lib/reflexion-agent/previous 2>&1"

# --- kernel networking ----------------------------------------------------
run_sh 11-ip-addr "ip -brief address; echo; ip -brief link"
run_sh 12-ip-route "ip route show table all; echo; ip -6 route show table all"
run_sh 13-ip-rule "ip rule show; echo; ip -6 rule show"
run_sh 14-nft "nft list ruleset 2>&1"
run_sh 15-tc "for d in \$(ls /sys/class/net); do echo \"== \$d\"; tc qdisc show dev \$d; tc class show dev \$d; tc filter show dev \$d; done 2>&1"
run_sh 16-lspci "lspci -D -k 2>&1 | grep -A3 -i ethernet"
run_sh 17-hugepages "grep -i huge /proc/meminfo"

# --- VPP (absent on kernel/cradle planes; recorded, not fatal) -----------
if command -v vppctl >/dev/null 2>&1; then
    run_sh 20-vpp-version "vppctl show version"
    run_sh 21-vpp-interfaces "vppctl show interface; echo; vppctl show hardware-interfaces"
    run_sh 22-vpp-fib "vppctl show ip fib; echo; vppctl show ip6 fib"
    run_sh 23-vpp-fwabf "vppctl show fwabf policy; echo; vppctl show fwabf label; echo; vppctl show fwabf policy6; echo; vppctl show fwabf label6; echo; vppctl show fwabf quality-requirements"
    run_sh 24-vpp-lannat "vppctl show reflexion-lannat"
    run_sh 25-vpp-features "vppctl show features ip4-unicast; echo; vppctl show features ip6-unicast"
    run_sh 26-vpp-errors "vppctl show errors"
fi

# --- routing daemons -------------------------------------------------------
if command -v vtysh >/dev/null 2>&1; then
    run_sh 30-frr-running "vtysh -c 'show running-config' 2>&1"
    run_sh 31-frr-routes "vtysh -c 'show ip route' -c 'show ipv6 route' -c 'show ip ospf neighbor' -c 'show bgp summary' 2>&1"
fi
if command -v vtyctl >/dev/null 2>&1; then
    run_sh 32-zebrars-running "vtyctl vtysh -c 'show running-config' 2>&1"
fi
if command -v swanctl >/dev/null 2>&1; then
    run_sh 33-swanctl "swanctl --list-conns 2>&1; echo; swanctl --list-sas 2>&1"
fi
if command -v docker >/dev/null 2>&1; then
    run_sh 34-docker "docker ps -a 2>&1; echo; docker images 2>&1"
fi

# --- seal ------------------------------------------------------------------
( cd "$DIR" && sha256sum ./*.txt ./*.json 2>/dev/null > SHA256SUMS )
tar -czf "$DIR.tar.gz" -C "$OUT_ROOT" "$(basename "$DIR")" 2>/dev/null || true
echo "evidence bundle: $DIR"
echo "tarball:         $DIR.tar.gz"
