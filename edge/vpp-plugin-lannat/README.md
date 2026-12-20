# vpp-plugin-lannat

The `reflexion-lannat` VPP plugin: flexiWAN's LAN NAT —
prefix-to-prefix 1:1 SNAT/SDNAT for resolving overlapping
LAN subnets between sites — as reflexion's own VPP
plugin, written in C against the pinned upstream VPP.
Design: `docs/edge/phase5/phase5-design.md` section 11.6
(in the repository root); the register entry is ED-03 in
`docs/open-items.md`.

## Why a plugin of our own

In flexiWAN's VPP fork the feature lives inside the
fork's nat44 plugin, programmed through two fork-only
binary-API messages (`nat44_1to1_add_del_acl_actions`,
`nat44_1to1_attach_detach_match_acls`). Neither exists in
the pinned upstream VPP. The fork's match encoding cannot
be reproduced upstream either: the fork's match ACLs are
ACL-plugin ACLs whose rules carry an `acl_user_attr`
user_value holding the action index, but the upstream
`acl_rule` type has no user-attribute field at all
(verified against the pinned tree's `acl.api.json`), and
the ACL plugin's exported method table offers no way to
read one back. So this plugin keeps the fork's semantics
— a global array of translation actions, and per-interface
match lists binding (src, dst) prefix pairs to action
indexes, split into input and output matches — and holds
the match prefixes itself instead of borrowing the ACL
plugin's.

The node sits on the `ip4-unicast` feature arc after the
firewall (`acl-plugin-in-ip4-fa`) and before `ip4-lookup`,
the position the original's design specifies. Per packet
the interface's input matches are tried in order, then
its output matches; the first entry whose src AND dst
prefixes both cover the packet selects the action, whose
prefix substitutions are applied with the host bits
preserved, the IPv4 header checksum recomputed and the
TCP/UDP checksum updated incrementally (RFC 1624). In
the deployed policy the LAN interfaces carry the input
(forward) matches and the shared LAN NAT loopback carries
the output (return) matches. The agent side (encoders,
the convergence logic, the fork's return-action prefix
length rule) is in `edge/agent/src/vppgen.rs` and
`edge/agent/src/realtarget.rs`.

The same plugin file also carries a second node,
`reflexion-dscp-mark` (F41): DSCP marking for
application identification. The upstream
policer-classify mark-and-transmit action writes the
DSCP at `b->data + 15`, ignoring `current_data`, so on
AF-XDP — where the packet sits 256 bytes past `b->data`
— the mark lands in the UMEM headroom and never reaches
the wire (Phase 6 tranche 12: skip-17 classify hits and
policing correct, tos 0x0 on the wire; disassembly and
offset-packet probe on the pinned 27.02).
Classification and policing stay with policer-classify,
its actions reduced to transmit/drop; this node,
ordered after `ip4-policer-classify` and before
`reflexion-lannat` on the ip4-unicast arc, re-matches
the same application rules (per-interface lists
programmed through `reflexion_dscp_mark_set`, read back
through the dump) against the packet at its current
data and writes the DSCP there, ECN preserved, header
checksum recomputed. A packet the threshold policer
dropped never reaches it. The node also repairs the
shallow virtual reassembly cache (`ip.reass`) that
`ip4-policer-classify` clobbers with the classify
entry's `opaque_index` and hash (F43, tranche 13:
the cached protocol and TCP flags / ICMP type read
back as 0xff, so NAT44 rejected every new session
once registering this node flipped the arc order to
sv-reassembly, policer-classify, mark, nat-pre); it
is pinned before `nat-pre-in2out` / `nat-pre-out2in`
and recomputes the clobbered fields from the packet
at its current data. It lives in this plugin file
rather than a third `.so` so the deployment plumbing
(tarball manifest, Ansible install/verify, startup
enable) is unchanged; the agent's preflight requires
the mark messages for application-identification plans,
so an older build fails by name.

A third node, `reflexion-local-control` (F46), carries
local control-plane delivery past NAT44: the out2in
feature runs before `ip4-lookup`, so WAN-address-destined
unicast was treated as a translation candidate (BGP
SYN-ACK dropped `no translation`; OSPF DBD, proto 89
TTL 1, forwarded as transit and answered with ICMP
time-exceeded — tranche 16, P6-11b). The agent covers
TCP/UDP/ICMP with an address-only NAT44 identity
mapping for the WAN address; this node, ordered after
`reflexion-dscp-mark` and before `nat-pre-out2in`,
diverts a packet whose destination is a local /32 in
the packet's FIB straight to `ip4-lookup` when its
protocol is one NAT44 cannot translate (not
TCP/UDP/ICMP, so no session or static mapping can
exist for it) or its TTL is 1 (F48: NAT44 out2in
applies its transit TTL check before any session,
static-mapping or identity-mapping arbitration, so a
TTL-1 packet addressed to this box — a BGP OPEN, sent
at IP_TTL 1 while the handshake rode the default TTL —
died with ICMP time-exceeded; session replies and
static forwards at TTL 1 died the same way, so the
diversion takes no delivery away from NAT44, though
such a packet now punts to the local stack instead of
drawing the time-exceeded). Per-interface
enable/disable and readback ride
`reflexion_local_control_set` / `_dump`; the agent's
preflight requires the messages for any plan with a
NAT WAN, so an older build fails by name.

## Building

Like vpp-plugin-multilink, the build runs against an
extracted pinned VPP prefix (the .deb tree the Edge
Ansible pins, extracted with `dpkg -x`) — no VPP source
tree, no fork:

```
make VPP_PREFIX=$HOME/vpp2702/root   # 27.02-rc0~975-g84d995637
make VPP_PREFIX=$HOME/vpp2606/root   # 26.06.0-36~ga342aed52
# -> build-<version>/reflexion_lannat_plugin.so
```

The API boilerplate (message structs, CRCs, the
registration table) is generated by the prefix's own
`vppapigen` from `reflexion_lannat.api`; the two pinned
versions generate different registration styles (26.06:
endian/print functions and a JSON repr header; 27.02:
descriptor tables) and each build uses its own tree's
output. `vppapigen` needs `python3-ply` (or an equivalent
`PYTHONPATH`). The generated `reflexion_lannat.api.json`
is written next to the `.so`; the copy committed beside
the `.api` file is what the agent's encoders are pinned
to. Our sources compile warning-free under the Makefile's
flag set (`-Wall`; the trees' own headers are not
`-Wextra` clean, and VPP's own build does not use it).

## Smoke test

`tests/smoke.py` runs against a VPP started from an
extracted tree with the build directory on its plugin
path, e.g. a startup config with

```
socksvr { socket-name /tmp/lannat/api.sock }
plugins {
  path <prefix>/usr/lib/x86_64-linux-gnu/vpp_plugins:<plugin-dir>/build-<version>
  plugin dpdk_plugin.so { disable }
}
```

and then `tests/smoke.py <api.sock> <vppctl> <cli.sock>`.
It programs the translator's example policy
(`edge.rs` `translates_lan_nat`) over the binary API,
reads both dumps back byte-for-byte, checks the
`show reflexion-lannat` CLI, programs and clears
DSCP-mark rules (F41) the same way, and converges back
to empty.

Verified 2026-12-07 in the Muse sandbox on both pinned
trees: the plugin loads (`show plugin` lists
`reflexion_lannat_plugin.so` with the tree's build
version), all smoke checks pass, and `show features`
places `reflexion-lannat` on `ip4-unicast` between
`acl-plugin-in-ip4-fa` and `ip4-lookup`. Per-packet
translation under traffic is NOT verified here (the
sandbox cannot inject traffic into the extracted VPP);
that remains Phase 6 on the user's VM, together with the
rest of ED-02.
