#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Live smoke test for the reflexion-lannat VPP plugin.

Runs against a VPP started from an extracted pinned tree
with this plugin on its plugin path (see the crate
README's "Smoke test" section for the startup config).
Verifies, over the binary-API socket:

  * the plugin's messages are in the server's table (the
    plugin loaded and registered its API),
  * the translator's example LAN NAT policy (edge.rs
    `translates_lan_nat`) programs end to end: the actions
    array, the input attach on the LAN interface, the
    output attach on the loopback,
  * both dumps read the programmed state back byte-for-
    byte (action/attach readback),
  * the DSCP-mark rules (F41) program, read back and
    clear the same way,
  * detach + clear-all converge the plugin back to empty.

It does NOT verify per-packet translation; traffic
verification is Phase 6 work (the sandbox cannot inject
traffic into the extracted VPP).

Usage: smoke.py <api.sock> <vppctl> <cli.sock>
Exits 0 and prints PASS when every check holds.
"""
import socket
import struct
import subprocess
import sys

SOCKCLNT_CREATE = 15
SOCKCLNT_MAGIC = 0xCEFAEDFE


def frame(payload: bytes) -> bytes:
    return b"\x00" * 8 + struct.pack(">I", len(payload)) + b"\x00" * 4 + payload


class Client:
    def __init__(self, path: str):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(10)
        self.sock.connect(path)
        self.buf = b""
        self.context = 0
        body = struct.pack(">I", SOCKCLNT_MAGIC) + b"lannat-smoke".ljust(64, b"\x00")
        reply = self._round_trip(SOCKCLNT_CREATE, body, None)
        (_id, _ci, _ctx, response, self.client_index, count) = struct.unpack(
            ">HIIiIH", reply[:20]
        )
        if response != 0:
            raise RuntimeError(f"sockclnt_create response {response}")
        self.ids = {}
        off = 20
        for _ in range(count):
            (index,) = struct.unpack(">H", reply[off:off + 2])
            name = reply[off + 2:off + 66].split(b"\x00")[0].decode()
            off += 66
            base = name.rsplit("_", 1)[0]
            self.ids[base] = index

    def _send(self, payload: bytes):
        self.sock.sendall(frame(payload))

    def _recv(self) -> bytes:
        while True:
            if len(self.buf) >= 16:
                (ln,) = struct.unpack(">I", self.buf[8:12])
                if len(self.buf) >= 16 + ln:
                    out = self.buf[16:16 + ln]
                    self.buf = self.buf[16 + ln:]
                    return out
            chunk = self.sock.recv(65536)
            if not chunk:
                raise RuntimeError("vpp closed the api socket")
            self.buf += chunk

    def _round_trip(self, msg_id: int, body: bytes, client_index):
        payload = struct.pack(">H", msg_id)
        if client_index is not None:
            payload += struct.pack(">I", client_index)
        payload += body
        self._send(payload)
        return self._recv()

    def call(self, name: str, body: bytes) -> bytes:
        self.context += 1
        full = struct.pack(">I", self.context) + body
        reply = self._round_trip(self.ids[name], full, self.client_index)
        (got,) = struct.unpack(">H", reply[:2])
        want = self.ids[name + "_reply"]
        if got != want:
            raise RuntimeError(f"{name}: expected reply id {want}, got {got}")
        (retval,) = struct.unpack(">i", reply[6:10])
        if retval != 0:
            raise RuntimeError(f"{name}: retval {retval}")
        return reply

    def dump(self, name: str, details_name: str) -> list:
        self.context += 1
        ctx = self.context
        payload = struct.pack(">H", self.ids[name])
        payload += struct.pack(">I", self.client_index)
        payload += struct.pack(">I", ctx)
        self._send(payload)
        payload = struct.pack(">H", self.ids["control_ping"])
        payload += struct.pack(">I", self.client_index)
        payload += struct.pack(">I", ctx)
        self._send(payload)
        out = []
        while True:
            msg = self._recv()
            (mid,) = struct.unpack(">H", msg[:2])
            if mid == self.ids["control_ping_reply"]:
                (rctx,) = struct.unpack(">I", msg[2:6])
                if rctx != ctx:
                    raise RuntimeError(f"{name}: ping reply context {rctx} != {ctx}")
                return out
            if mid != self.ids[details_name]:
                raise RuntimeError(f"{name}: unexpected message id {mid}")
            out.append(msg)


def prefix(text: str) -> bytes:
    addr, _, ln = text.partition("/")
    return socket.inet_aton(addr) + struct.pack("B", int(ln) if ln else 32)


def action(has_src, nat_src, has_dst, nat_dst) -> bytes:
    out = struct.pack("B", 1 if has_src else 0)
    out += prefix(nat_src) if has_src else b"\x00" * 5
    out += struct.pack("B", 1 if has_dst else 0)
    out += prefix(nat_dst) if has_dst else b"\x00" * 5
    return out


def match(src: str, dst: str, action_index: int) -> bytes:
    return prefix(src) + prefix(dst) + struct.pack(">I", action_index)


def parse_action(raw: bytes, off: int):
    has_src = raw[off]
    nat_src = (socket.inet_ntoa(raw[off + 1:off + 5]), raw[off + 5])
    has_dst = raw[off + 6]
    nat_dst = (socket.inet_ntoa(raw[off + 7:off + 11]), raw[off + 11])
    return (has_src, nat_src, has_dst, nat_dst)


def mark_rule(dst_form, pfx, proto, ports, dscp) -> bytes:
    out = struct.pack("B", 1 if dst_form else 0) + prefix(pfx)
    out += struct.pack("B", proto or 0)
    out += struct.pack("B", 1 if ports else 0)
    out += struct.pack(">HH", ports[0] if ports else 0,
                       ports[1] if ports else 0)
    out += struct.pack("B", dscp)
    return out


def parse_mark_rule(raw: bytes, off: int):
    dst_form = raw[off]
    pfx = (socket.inet_ntoa(raw[off + 1:off + 5]), raw[off + 5])
    proto = raw[off + 6]
    has_ports = raw[off + 7]
    first, last = struct.unpack(">HH", raw[off + 8:off + 12])
    return (dst_form, pfx, proto, has_ports, first, last, raw[off + 12])


def parse_match(raw: bytes, off: int):
    src = (socket.inet_ntoa(raw[off:off + 4]), raw[off + 4])
    dst = (socket.inet_ntoa(raw[off + 5:off + 9]), raw[off + 9])
    (idx,) = struct.unpack(">I", raw[off + 10:off + 14])
    return (src, dst, idx)


def cli(vppctl: str, sock: str, *args: str) -> str:
    out = subprocess.run(
        [vppctl, "-s", sock, *args], capture_output=True, text=True, timeout=30
    )
    return out.stdout + out.stderr


def main() -> int:
    api_sock, vppctl, cli_sock = sys.argv[1], sys.argv[2], sys.argv[3]
    failures = []

    def check(what: str, cond: bool):
        print(f"{'ok  ' if cond else 'FAIL'} {what}")
        if not cond:
            failures.append(what)

    # Two loopbacks: loop0 plays the LAN NAT loopback,
    # loop1 the LAN interface.
    cli(vppctl, cli_sock, "create loopback interface instance 0")
    cli(vppctl, cli_sock, "create loopback interface instance 1")
    cli(vppctl, cli_sock, "set interface state loop0 up")
    cli(vppctl, cli_sock, "set interface state loop1 up")
    listing = cli(vppctl, cli_sock, "show interface")
    indexes = {}
    for line in listing.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[0] in ("loop0", "loop1"):
            indexes[parts[0]] = int(parts[1])
    check("loopbacks created", indexes.get("loop0") is not None
          and indexes.get("loop1") is not None)
    loopback = indexes["loop0"]
    lan = indexes["loop1"]

    c = Client(api_sock)
    for name in (
        "reflexion_lannat_action_add_del",
        "reflexion_lannat_attach_detach_match_acls",
        "reflexion_lannat_action_dump",
        "reflexion_lannat_attach_dump",
        "reflexion_dscp_mark_set",
        "reflexion_dscp_mark_dump",
        "reflexion_local_control_set",
        "reflexion_local_control_dump",
    ):
        check(f"message {name} registered", name in c.ids)

    # The translator's example policy (edge.rs
    # translates_lan_nat), expanded to the fork's action
    # pairs exactly as the agent builds them:
    #   rule: source match 10.0.0.0/24 action 100.64.0.0/24
    #         destination match 100.64.1.0/24 action 10.0.1.0/24
    # forward action 0: nat_src = source.action,
    #                   nat_dst = destination.action
    # return action 1:  nat_src = (destination.match addr,
    #                              destination.action len)
    #                   nat_dst = (source.match addr,
    #                              source.action len)
    fwd = action(True, "100.64.0.0/24", True, "10.0.1.0/24")
    ret = action(True, "100.64.1.0/24", True, "10.0.0.0/24")
    body = struct.pack("B", 1) + struct.pack(">I", 2) + fwd + ret
    c.call("reflexion_lannat_action_add_del", body)
    check("actions programmed", True)

    fwd_match = match("10.0.0.0/24", "100.64.1.0/24", 0)
    body = (
        struct.pack("B", 1) + struct.pack(">I", lan)
        + struct.pack(">I", 1) + struct.pack(">I", 1) + fwd_match
    )
    c.call("reflexion_lannat_attach_detach_match_acls", body)
    check("input attach on LAN interface", True)

    ret_match = match("10.0.1.0/24", "100.64.0.0/24", 1)
    body = (
        struct.pack("B", 1) + struct.pack(">I", loopback)
        + struct.pack(">I", 1) + struct.pack(">I", 0) + ret_match
    )
    c.call("reflexion_lannat_attach_detach_match_acls", body)
    check("output attach on loopback", True)

    details = c.dump("reflexion_lannat_action_dump",
                     "reflexion_lannat_action_details")
    got = []
    for d in details:
        (idx,) = struct.unpack(">I", d[6:10])
        got.append((idx, parse_action(d, 10)))
    want = [
        (0, (1, ("100.64.0.0", 24), 1, ("10.0.1.0", 24))),
        (1, (1, ("100.64.1.0", 24), 1, ("10.0.0.0", 24))),
    ]
    check(f"action dump reads back {want}", got == want)

    details = c.dump("reflexion_lannat_attach_dump",
                     "reflexion_lannat_attach_details")
    got = []
    for d in details:
        (sw_if_index,) = struct.unpack(">I", d[6:10])
        is_input = d[10]
        got.append((sw_if_index, is_input, parse_match(d, 11)))
    want = [
        (loopback, 0, (("10.0.1.0", 24), ("100.64.0.0", 24), 1)),
        (lan, 1, (("10.0.0.0", 24), ("100.64.1.0", 24), 0)),
    ]
    check(f"attach dump reads back {sorted(want)}", sorted(got) == sorted(want))

    shown = cli(vppctl, cli_sock, "show reflexion-lannat")
    check("show CLI lists the actions", "100.64.0.0/24" in shown
          and "10.0.1.0/24" in shown)

    # DSCP-mark rules (F41) on the LAN interface: set,
    # read back, show, clear. Re-setting the same list
    # must not stack a second feature entry (the
    # plugin tracks the enable transition).
    rules = (
        mark_rule(True, "192.168.60.0/24", 6, (5201, 5201), 46)
        + mark_rule(False, "10.0.0.0/8", 0, None, 10)
    )
    body = struct.pack("B", 1) + struct.pack(">I", lan) \
        + struct.pack(">I", 2) + rules
    c.call("reflexion_dscp_mark_set", body)
    c.call("reflexion_dscp_mark_set", body)
    check("dscp-mark rules programmed (twice)", True)
    details = c.dump("reflexion_dscp_mark_dump",
                     "reflexion_dscp_mark_details")
    got = []
    for d in details:
        (sw_if_index,) = struct.unpack(">I", d[6:10])
        got.append((sw_if_index, parse_mark_rule(d, 10)))
    want = [
        (lan, (1, ("192.168.60.0", 24), 6, 1, 5201, 5201, 46)),
        (lan, (0, ("10.0.0.0", 8), 0, 0, 0, 0, 10)),
    ]
    check(f"dscp-mark dump reads back {want}", got == want)
    shown = cli(vppctl, cli_sock, "show reflexion-lannat")
    check("show CLI lists the dscp-mark rules",
          "dscp-mark dst 192.168.60.0/24" in shown)
    body = struct.pack("B", 0) + struct.pack(">I", lan) + struct.pack(">I", 0)
    c.call("reflexion_dscp_mark_set", body)
    got = c.dump("reflexion_dscp_mark_dump", "reflexion_dscp_mark_details")
    check("dscp-mark rules cleared", got == [])

    # Local-control delivery (F46) on the LAN
    # interface: enable, read back, show, disable.
    # Re-enabling must not stack a second feature
    # entry (the plugin tracks the enable transition),
    # and a repeated disable is a no-op.
    body = struct.pack("B", 1) + struct.pack(">I", lan)
    c.call("reflexion_local_control_set", body)
    c.call("reflexion_local_control_set", body)
    check("local-control enabled (twice)", True)
    details = c.dump("reflexion_local_control_dump",
                     "reflexion_local_control_details")
    got = [struct.unpack(">I", d[6:10])[0] for d in details]
    check(f"local-control dump reads back [{lan}]", got == [lan])
    shown = cli(vppctl, cli_sock, "show reflexion-lannat")
    check("show CLI lists local-control",
          "local-control enabled" in shown)
    body = struct.pack("B", 0) + struct.pack(">I", lan)
    c.call("reflexion_local_control_set", body)
    c.call("reflexion_local_control_set", body)
    got = c.dump("reflexion_local_control_dump",
                 "reflexion_local_control_details")
    check("local-control cleared", got == [])

    # Converge back to empty: detach both interfaces,
    # then the clear-all delete.
    for sw in (lan, loopback):
        body = (
            struct.pack("B", 0) + struct.pack(">I", sw)
            + struct.pack(">I", 0) + struct.pack(">I", 0)
        )
        c.call("reflexion_lannat_attach_detach_match_acls", body)
    c.call("reflexion_lannat_action_add_del", struct.pack("B", 0) + struct.pack(">I", 0))
    got = c.dump("reflexion_lannat_action_dump", "reflexion_lannat_action_details")
    check("actions cleared", got == [])
    got = c.dump("reflexion_lannat_attach_dump", "reflexion_lannat_attach_details")
    check("attaches cleared", got == [])

    if failures:
        print(f"FAIL: {len(failures)} check(s) failed")
        return 1
    print("PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
