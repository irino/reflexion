#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# fwkill — the reflexion counterpart of the original flexiWAN
# fwkill: shut the edge down and hand the host back to plain
# netplan networking.
#
# The original (tools/common/fwkill.py) does:
#   fwagent stop --dont_stop_vpp   (disconnect the daemon)
#   systemctl stop flexiwan-router
#   stop VPP
#   restore the VPP startup.conf from its backup
#   [--clean_cfg] reset the router configuration database
#
# Here, in the same order of effects:
#   reflexion-agent stop -r -q     (record the connection stop)
#   systemctl stop reflexion-agent reflexion-agent-ui
#   systemctl stop vpp frr
#   restore /etc/vpp/startup.conf from the .baseline copy the
#     edge playbook keeps (when present)
#   netplan apply                  (re-apply host networking)
#   [--clean_cfg] reflexion-agent reset -s -p -q
#     (clear the applied configuration and PPPoE entries; the
#     registration is kept, as with the original's
#     reset_device_config)
#
# Usage: fwkill [--quiet] [--clean_cfg]
# Must be run as root. REFLEXION_AGENT_BIN overrides the agent
# binary path (default /usr/local/bin/reflexion-agent).

set -u

AGENT_BIN="${REFLEXION_AGENT_BIN:-/usr/local/bin/reflexion-agent}"
QUIET=0
CLEAN_CFG=0

for arg in "$@"; do
    case "$arg" in
        --quiet) QUIET=1 ;;
        --clean_cfg) CLEAN_CFG=1 ;;
        *)
            echo "fwkill: unsupported option $arg" >&2
            echo "usage: fwkill [--quiet] [--clean_cfg]" >&2
            exit 2
            ;;
    esac
done

say() {
    if [ "$QUIET" -eq 0 ]; then
        echo "$@"
    fi
}

if [ "$(id -u)" != "0" ]; then
    echo "fwkill: must be run as root" >&2
    exit 1
fi

say "Shutting down reflexion-agent..."
# Record the connection stop first (the daemon drops its
# channel and idles), then stop the services themselves. -r:
# the router services are stopped explicitly below.
if [ -x "$AGENT_BIN" ]; then
    "$AGENT_BIN" stop -r -q || true
fi
systemctl stop reflexion-agent 2>/dev/null || true
systemctl stop reflexion-agent-ui 2>/dev/null || true

say "Stopping the data plane..."
for unit in vpp frr; do
    if systemctl cat "$unit" >/dev/null 2>&1; then
        systemctl stop "$unit" || true
    fi
done

# Restore the packaged VPP startup configuration from the
# baseline the playbook saved before rendering its own.
if [ -f /etc/vpp/startup.conf.baseline ]; then
    cp /etc/vpp/startup.conf.baseline /etc/vpp/startup.conf
fi

if [ "$CLEAN_CFG" -eq 1 ]; then
    say "Clearing the applied configuration..."
    if [ -x "$AGENT_BIN" ]; then
        "$AGENT_BIN" reset -s -p -q || true
    fi
fi

say "Restoring netplan networking..."
if command -v netplan >/dev/null 2>&1; then
    netplan apply || true
fi

say "Done"
