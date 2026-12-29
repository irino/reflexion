// SPDX-License-Identifier: AGPL-3.0-or-later
//! The generated-client slice for the generic real
//! target (ED-03): typed binary-API encoders for the
//! `nat44`, `ikev2` and `vrrp` verb families, plus the
//! degraded-form `qos` family (design 11.8, patch 47),
//! completing the
//! [`VppApiOps`](crate::realtarget::VppApiOps) seam
//! whose ACL family landed with patch 39.
//!
//! Route (decision B, PLAN 5.48, design 11 item 2): the
//! client covers only the commands the translator emits,
//! generated from the pinned VPP's `.api.json`
//! (fdio/master daily `27.02-rc0~975-g84d995637`). The
//! generation is by hand into this module — the same
//! shape patch 39 established for the ACL family and the
//! multilink client in [`fwabf`](crate::fwabf) — because
//! the vendored `vpp-plugin-api-gen` generates
//! *plugin-side* message types for writing VPP plug-ins
//! in Rust, not client encoders; every function here is a
//! pure body builder whose bytes are pinned by a fixture
//! test derived from the `.api.json` definition. The
//! transport is the hand-written socket client in
//! [`vppapi`](crate::vppapi) (message IDs are resolved
//! from the server's own table at connect time; the CRCs
//! below are recorded for provenance and drift checks).
//!
//! Message definitions used, from the pinned tree's
//! `usr/share/vpp/api`:
//!
//! | Message | File | CRC |
//! |---|---|---|
//! | `nat44_ed_plugin_enable_disable` | `plugins/nat44_ed.api.json` | `0xbe17f8dd` |
//! | `nat44_interface_add_del_feature` | `plugins/nat44_ed.api.json` | `0xf3699b83` |
//! | `nat44_add_del_static_mapping` | `plugins/nat44_ed.api.json` | `0x5ae5f03e` |
//! | `nat44_add_del_interface_addr` | `plugins/nat44_ed.api.json` | `0x4aed50c0` |
//! | `vrrp_vr_add_del` | `plugins/vrrp.api.json` | `0xc5cf15aa` |
//! | `vrrp_vr_start_stop` | `plugins/vrrp.api.json` | `0x0662a3b7` |
//! | `ikev2_profile_add_del` | `plugins/ikev2.api.json` | `0x2c925b55` |
//! | `ikev2_profile_set_auth` | `plugins/ikev2.api.json` | `0x642c97cd` |
//! | `ikev2_profile_set_id` | `plugins/ikev2.api.json` | `0x4d7e2418` |
//! | `ikev2_profile_set_ts` | `plugins/ikev2.api.json` | `0x8eb8cfd1` |
//! | `ikev2_set_tunnel_interface` | `plugins/ikev2.api.json` | `0xca67182c` |
//! | `ikev2_set_responder` | `plugins/ikev2.api.json` | `0xa2055df1` |
//! | `ikev2_set_ike_transforms` | `plugins/ikev2.api.json` | `0xaa99fec0` |
//! | `ikev2_set_esp_transforms` | `plugins/ikev2.api.json` | `0xa63dc205` |
//! | `ikev2_set_sa_lifetime` | `plugins/ikev2.api.json` | `0x7039feaa` |
//! | `ikev2_initiate_sa_init` | `plugins/ikev2.api.json` | `0xebf79a66` |
//! | `ikev2_profile_dump` | `plugins/ikev2.api.json` | `0x51077d14` |
//! | `ikev2_profile_details` | `plugins/ikev2.api.json` | `0x3e3e895b` |
//! | `policer_add_del` | `plugins/policer.api.json` | `0x2b31dd38` |
//! | `policer_input` | `plugins/policer.api.json` | `0x233f0ef5` |
//! | `qos_egress_map_update` | `core/qos.api.json` | `0x6d1c065f` |
//! | `qos_egress_map_delete` | `core/qos.api.json` | `0x3a91bde5` |
//! | `qos_mark_enable_disable` | `core/qos.api.json` | `0x1a010f74` |
//! | `classify_add_del_table` | `core/classify.api.json` | `0x6849e39e` |
//! | `classify_add_del_session` | `core/classify.api.json` | `0xf20879f0` |
//! | `policer_classify_set_interface` | `core/classify.api.json` | `0xde7ad708` |
//! | `af_packet_dump` | `plugins/af_packet.api.json` | `0x51077d14` |
//! | `af_packet_details` | `plugins/af_packet.api.json` | `0x58c7c042` |
//! | `ip_route_add_del_v2` | `core/ip.api.json` | `0x521ef330` |
//! | `ip_route_lookup_v2` | `core/ip.api.json` | `0x710d6471` |
//! | `fib_source_add` | `core/fib.api.json` | `0xb3ac2aec` |
//! | `fib_source_dump` | `core/fib.api.json` | `0x51077d14` |
//! | `fib_source_details` | `core/fib.api.json` | `0x8668acdb` |
//!
//! Field conventions measured from the same tree's
//! headers (F17 probe): a `string[N]` field is a fixed
//! `u8[N]`, NUL-padded — the IKEv2 and policer `name`
//! fields are `string[64]`, and encoding them as a
//! length-prefixed `vl_api_string_t` undersized every
//! such message and the pinned VPP never answered it
//! (the same class as the NAT44 tag, F16); only a
//! bare `string` (the dump `name_filter`) is a `u32`
//! length plus the bytes. `vl_api_address_t` is an
//! address-family byte (`0` = IPv4, `1` = IPv6) plus a
//! 16-byte union (IPv4 in the first four bytes).
//!
//! The IKEv2 transform tables are the original agent's
//! (`fwtranslate_add_tunnel.py`, whose values mirror
//! `ikev2.h`); the spellings accepted are that table plus
//! the key-size-suffixed forms the fork's requests carry
//! (`aes-cbc-128`, `modp2048`). Anything else is an
//! explicit error, never a guess.
//!
//! The proposal settings in the plan grammar carry the
//! pinned VPP's own CLI syntax (`ikev2 profile set
//! <profile> ike-crypto-alg <alg> <key-size>
//! [ike-integ-alg <alg>] ike-dh <group>` and the `esp-`
//! form, F39 probe of 27.02): the key size is explicit
//! (the pre-F39 internal form dropped it, so a modelled
//! AES-256 silently proposed AES-128), and the integrity
//! token is optional exactly where the pinned CLI makes
//! it optional (AEAD ciphers; a non-AEAD IKE proposal
//! without one is the CLI's `invalid cipher + integrity
//! algorithm`, and the parser/executor reject it by name
//! before any profile is created). The remaining profile
//! settings (`tunnel-interface`, `gateway`, `auth
//! shared-key`, `traffic-selector`, `lifetime`,
//! `replay-check`) are internal plan grammar executed
//! over the binary API, not CLI lines; every one was
//! probed against the pinned build in the F39 audit
//! (valid/repeat/absent-profile retvals recorded), and
//! the one true CLI line (anti-replay-window) already
//! carries the pinned syntax. The IKE transforms' PRF
//! is the pinned CLI's constant `hmac-sha2-256` (5) for
//! every integrity algorithm (profile-dump readback,
//! F39 probe); the pre-F39 body copied the integrity ID
//! into the PRF field, which for `hmac-sha2-256-128`
//! (12) is not a PRF transform at all.
//!
//! Three plan settings have **no upstream binary-API
//! counterpart** and are handled in
//! [`crate::realtarget::ProdVppApiOps`], not here: the
//! fork-only messages `ikev2_profile_replay_check_update`,
//! `ikev2_set_ike_lifetime` and `ikev2_set_pfs` do not
//! exist in the pinned tree's `ikev2.api.json`. What
//! upstream does instead differs per setting (anti-replay
//! is always on for IKE child SAs and its window setter
//! is CLI-only, so the converter emits the window as a
//! `vpp_cli` line the applier defers until after the
//! profile's creation — patch 48; the IKE SA
//! lifetime does not exist upstream; PFS cannot be
//! initiated but is honoured when the peer initiates
//! it) — see phase5-design §11.8. The `qos` line
//! family is served in the degraded form §11.8
//! prescribes (patch 47): classification, DSCP marking
//! and inbound policing over the upstream primitives
//! in the QoS section below (the original's own
//! `qos_egress_map_update` / `qos_mark_enable_disable`
//! / `policer_add_del` calls and their parameter
//! rules); only the outbound HQoS scheduling has no
//! upstream counterpart, and it is dropped with a
//! counted note in the plan, never silently.
//!
//! The `lan-nat` family is served by reflexion's own VPP
//! plugin instead (`edge/vpp-plugin-lannat`, the ED-03
//! plugin slice): the fork's `nat44_1to1_*` ACL-action
//! messages and its ACL `user_value` encoding have no
//! upstream counterpart, so the plugin carries the same
//! action/match semantics in its own namespace. Its
//! messages, from the `.api.json` committed beside the
//! plugin's `.api` file
//! (`edge/vpp-plugin-lannat/reflexion_lannat.api.json`,
//! file CRC `0x1c7b14fe`):
//!
//! | Message | CRC |
//! |---|---|
//! | `reflexion_lannat_action_add_del` | `0x0b72684c` |
//! | `reflexion_lannat_attach_detach_match_acls` | `0x35b75871` |
//! | `reflexion_lannat_action_dump` | `0x51077d14` |
//! | `reflexion_lannat_action_details` | `0xa6a2fce1` |
//! | `reflexion_lannat_attach_dump` | `0x51077d14` |
//! | `reflexion_lannat_attach_details` | `0xe3ff6668` |
//!
//! The same plugin also carries the DSCP-mark node
//! (`reflexion-dscp-mark`, F41): the upstream
//! policer-classify mark-and-transmit action writes
//! the DSCP at `b->data + 15`, ignoring
//! `current_data`, so on AF-XDP (packet 256 bytes
//! past `b->data`) the mark lands in the UMEM
//! headroom and never reaches the wire (tranche 12:
//! skip-17 hits and policing correct, tos 0x0 on the
//! wire; disassembly and offset-packet probe on the
//! pinned 27.02). Classification and policing stay
//! with policer-classify, its actions reduced to
//! transmit/drop; the plugin node, ordered after
//! `ip4-policer-classify`, re-matches the application
//! rules at the packet's current data and writes the
//! DSCP there. Its messages are
//! `reflexion_dscp_mark_set` / `_dump` / `_details`
//! in the same `.api.json`.

use crate::vppapi::{BeReader, BeWriter};
use std::net::IpAddr;

// ----------------------------------------------------------------
// Shared address helpers.
// ----------------------------------------------------------------

/// Parses an IPv4 address into its four octets.
pub fn ip4_bytes(text: &str) -> Result<[u8; 4], String> {
    text.parse::<std::net::Ipv4Addr>()
        .map(|addr| addr.octets())
        .map_err(|_| format!("not an IPv4 address: `{text}`"))
}

/// Encodes a `vl_api_address_t`: family byte plus the
/// 16-byte union.
pub fn address_bytes(text: &str) -> Result<([u8; 17], bool), String> {
    let addr: IpAddr = text
        .parse()
        .map_err(|_| format!("not an IP address: `{text}`"))?;
    let mut out = [0u8; 17];
    match addr {
        IpAddr::V4(v4) => {
            out[1..5].copy_from_slice(&v4.octets());
            Ok((out, false))
        }
        IpAddr::V6(v6) => {
            out[0] = 1;
            out[1..17].copy_from_slice(&v6.octets());
            Ok((out, true))
        }
    }
}

/// Splits a plan `ip` or `ip:port` token.
pub fn split_host_port(text: &str) -> Result<(String, Option<u16>), String> {
    match text.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.chars().all(|c| c.is_ascii_digit()) => {
            let port = port
                .parse::<u16>()
                .map_err(|_| format!("port out of range in `{text}`"))?;
            Ok((host.to_string(), Some(port)))
        }
        _ => Ok((text.to_string(), None)),
    }
}

// ----------------------------------------------------------------
// NAT44 (nat44_ed).
// ----------------------------------------------------------------

/// `NAT_IS_OUTSIDE` (`nat_config_flags`).
pub const NAT_FLAG_OUTSIDE: u8 = 16;
/// `NAT_IS_INSIDE` (`nat_config_flags`).
pub const NAT_FLAG_INSIDE: u8 = 32;
/// `NAT_IS_STATIC` (`nat_config_flags`).
pub const NAT_FLAG_STATIC: u8 = 64;
/// `NAT_IS_ADDR_ONLY` (`nat_config_flags`).
pub const NAT_FLAG_ADDR_ONLY: u8 = 8;
/// `NAT44_IS_ENDPOINT_DEPENDENT` (`nat44_config_flags`),
/// the ED plugin's own mode.
pub const NAT44_FLAG_ENDPOINT_DEPENDENT: u8 = 1;

/// The body of `nat44_ed_plugin_enable_disable` for
/// enabling: `{u32 inside_vrf, u32 outside_vrf,
/// u32 sessions, u32 session_memory, bool enable,
/// vl_api_nat44_config_flags_t flags}`. VRFs are the
/// default table (0), session sizing is VPP's default
/// (0), and the mode is endpoint-dependent — the
/// `nat44 plugin enable` CLI's defaults. The plugin
/// starts disabled in the pinned build: every other
/// NAT44 call answers `VNET_API_ERROR_UNSUPPORTED`
/// (-126) until this one has run (F16, measured on
/// the extracted 27.02 tree).
pub fn nat44_ed_plugin_enable_body() -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(0); // inside_vrf
    body.u32(0); // outside_vrf
    body.u32(0); // sessions (default)
    body.u32(0); // session_memory (default)
    body.u8(1); // enable
    body.u8(NAT44_FLAG_ENDPOINT_DEPENDENT);
    body.0
}

/// The body of `nat44_interface_add_del_feature`:
/// `{bool is_add, vl_api_nat_config_flags_t flags,
/// vl_api_interface_index_t sw_if_index}`.
pub fn nat44_interface_feature_body(is_add: bool, flags: u8, sw_if_index: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u8(flags);
    body.u32(sw_if_index);
    body.0
}

/// The body of `nat44_ed_add_del_output_interface`:
/// `{bool is_add, vl_api_interface_index_t
/// sw_if_index}` -- the NAT44 output registration on
/// the egress interface. Probe-measured on the pinned
/// VPP (F87): this registration alone enables both
/// arcs, `ip4-output` postrouting in2out (F86:
/// input-side in2out is bypassed by multilink
/// steering's DPO imposition, so steered egress left
/// untranslated; output translation runs after the
/// steering decision, matching the kernel/cradle nft
/// postrouting form) and `ip4-unicast` out2in
/// (port-forward replies and unsolicited-drop both
/// established). The feature-out registration
/// (`nat44_interface_add_del_feature` with
/// `NAT_IS_OUTSIDE`) does not enable postrouting, and
/// the two registrations are mutually exclusive:
/// whichever is added second answers -81
/// `VALUE_EXIST`, so -81 on this add means either the
/// output registration already holds (safe) or the
/// feature-only state holds (postrouting absent) --
/// indistinguishable without the
/// `nat44_ed_output_interface_get` readback below, and
/// never blindly classified as success. Re-add
/// answers -81, delete 0, re-delete -6; a cross delete
/// does not clear the other registration (all
/// probe-measured, F87). Pool selection is not bound
/// to the egress interface (the first registered pool
/// is chosen, F88 candidate), so no egress-pool claim
/// is made here.
pub fn nat44_output_interface_body(is_add: bool, sw_if_index: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(sw_if_index);
    body.0
}

/// The body of `nat44_ed_output_interface_get`:
/// `{u32 cursor}` after the standard
/// `{client_index, context}` header (finding F89:
/// patch 234 sent an empty body, the pinned VPP
/// answered no readback at all -- its log records
/// `Truncated message
/// 'nat44_ed_output_interface_get' calculated size
/// 14 is bigger than actual size 10` -- so the -81
/// readback never proved registration and every
/// convergent re-apply of a WAN NAT shape wedged at
/// 502 in tranche 41). The reply stream is one
/// `nat44_ed_output_interface_details` per registered
/// output interface from `cursor` on, closed by
/// `nat44_ed_output_interface_get_reply` carrying
/// `{i32 retval, u32 cursor}` -- the readback that
/// decides what an output add's -81 meant (F87).
/// Probe-measured on the pinned VPP (27.02 tree,
/// three loopback output registrations): cursor 0
/// streams every registration and the reply cursor
/// is `u32::MAX` (exhausted); cursor 1 streams from
/// the second registration on, reply cursor again
/// `u32::MAX`; an empty table at cursor 0 streams
/// nothing and the reply cursor is 0; a cursor at
/// or past the registration count answers retval
/// -7 with reply cursor `u32::MAX`. A reply cursor
/// that is neither 0 nor `u32::MAX` is therefore a
/// continuation point and the caller re-issues from
/// it (see `nat44_output_registered`); 0 and
/// `u32::MAX` both end the stream.
///
/// Same-shape audit (F89): every dump/get call this
/// agent makes was checked against its definition
/// in the pinned tree (or the reflexion plugins'
/// own `.api` files). `sw_interface_dump` carries
/// `{sw_if_index, name_filter_valid, name_filter}`
/// and is sent in that shape; `ikev2_profile_dump`,
/// `fib_source_dump`, `af_packet_dump`, the fwabf
/// policy/label/link-state dumps and the reflexion
/// lannat/dscp-mark/local-control dumps define no
/// fields after the standard header and are sent
/// empty. This get was the only call missing a
/// defined body field.
pub fn nat44_output_interface_get_body(cursor: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(cursor);
    body.0
}

/// Parses one `nat44_ed_output_interface_details`
/// payload (the whole reply, starting with the message
/// ID): `{u16 id, u32 context, vl_api_interface_index_t
/// sw_if_index}` -- one registered output interface.
pub fn nat44_output_interface_details_parse(reply: &[u8]) -> Result<u32, String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    reader.u32().map_err(|err| err.to_string())
}

/// The body of `nat44_add_del_interface_addr`:
/// `{bool is_add, vl_api_interface_index_t sw_if_index,
/// vl_api_nat_config_flags_t flags}` — the interface's
/// own address joins (or leaves) the NAT44 pool, the
/// general outbound NAT programming (F4). Flags are 0:
/// not twice-NAT.
pub fn nat44_interface_addr_body(is_add: bool, sw_if_index: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(sw_if_index);
    body.u8(0);
    body.0
}

/// The body of `nat44_add_del_static_mapping`:
/// `{bool is_add, flags, ip4 local, ip4 external,
/// u8 protocol, u16 local_port, u16 external_port,
/// interface_index external_sw_if_index, u32 vrf_id,
/// string[64] tag}`. `external_sw_if_index` is `~0`
/// (the mapping is by address, not by interface) and
/// the tag is empty, as the original agent sends them.
/// The tag is a fixed `string[64]`, NUL-padded — not a
/// length-prefixed `vl_api_string_t`; encoding it as
/// the latter undersized the message by 60 bytes and
/// the pinned VPP never answered it (measured on the
/// extracted 27.02 tree, F16).
#[allow(clippy::too_many_arguments)]
pub fn nat44_static_mapping_body(
    is_add: bool,
    flags: u8,
    local: [u8; 4],
    external: [u8; 4],
    protocol: u8,
    local_port: u16,
    external_port: u16,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u8(flags);
    body.bytes(&local);
    body.bytes(&external);
    body.u8(protocol);
    body.u16(local_port);
    body.u16(external_port);
    body.u32(u32::MAX);
    body.u32(0);
    body.fixed_string("", 64);
    body.0
}

/// The body of `nat44_add_del_identity_mapping`:
/// `{bool is_add, flags, ip4 ip_address, u8 protocol,
/// u16 port, interface_index sw_if_index, u32 vrf_id,
/// string[64] tag}`. The mapping is by interface (the
/// original agent's form: `sw_if_index` set, address
/// ignored), flags 0 (not address-only), VRF `~0`
/// (default), tag empty. An identity mapping lets
/// inbound traffic to the interface's own
/// address:port pass the NAT44 out2in feature
/// untranslated instead of dropping as `no
/// translation` — the tunnel-endpoint bypass (F24;
/// the original programs it for the VXLAN port on
/// every WAN). Re-add answers -81 `VALUE_EXIST` and
/// re-delete -6 `NO_SUCH_ENTRY` (probe-measured on
/// the extracted pinned 27.02, F24).
pub fn nat44_identity_mapping_body(
    is_add: bool,
    protocol: u8,
    port: u16,
    sw_if_index: u32,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u8(0); // flags
    body.bytes(&[0, 0, 0, 0]); // ip_address (ignored: by interface)
    body.u8(protocol);
    body.u16(port);
    body.u32(sw_if_index);
    body.u32(u32::MAX); // vrf_id: default
    body.fixed_string("", 64);
    body.0
}

/// The address-only form of
/// `nat44_add_del_identity_mapping` (F33): flags 8
/// (`ADDR_ONLY`, as the pinned CLI's
/// `nat44 add identity mapping <addr>` encodes it —
/// read back from `nat44_identity_mapping_dump` on
/// the extracted pinned 27.02), the mapped address,
/// protocol 0 and port 0 (all protocols and ports),
/// `sw_if_index` `~0` (no interface) and VRF 0. The
/// by-interface shape above with a mapped address
/// filled in is accepted by the API (retval 0) but
/// inert — inbound traffic still drops as `no
/// translation` — so the two shapes are not
/// interchangeable; this exact encoding is the one
/// the combined probe (plugin, rx route, NAT44
/// in/out and pool) passed both directions with.
/// Re-add answers -81 `VALUE_EXIST` and re-delete -6
/// `NO_SUCH_ENTRY`, as the by-interface form does.
pub fn nat44_identity_mapping_address_body(is_add: bool, address: [u8; 4]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u8(8); // flags: ADDR_ONLY
    body.bytes(&address);
    body.u8(0); // protocol: all
    body.u16(0); // port: all
    body.u32(u32::MAX); // sw_if_index: none
    body.u32(0); // vrf_id
    body.fixed_string("", 64);
    body.0
}

// ----------------------------------------------------------------
// VRRP.
// ----------------------------------------------------------------

/// `VRRP_API_VR_PREEMPT`.
pub const VRRP_FLAG_PREEMPT: u32 = 1;
/// `VRRP_API_VR_ACCEPT`.
pub const VRRP_FLAG_ACCEPT: u32 = 2;
/// `VRRP_API_VR_IPV6`.
pub const VRRP_FLAG_IPV6: u32 = 8;

/// The body of `vrrp_vr_add_del`: `{u8 is_add,
/// interface_index sw_if_index, u8 vr_id, u8 priority,
/// u16 interval, vl_api_vrrp_vr_flags_t flags,
/// u8 n_addrs, vl_api_address_t addrs[n_addrs]}`.
pub fn vrrp_vr_add_del_body(
    is_add: bool,
    sw_if_index: u32,
    vr_id: u8,
    priority: u8,
    interval: u16,
    flags: u32,
    addrs: &[[u8; 17]],
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(sw_if_index);
    body.u8(vr_id);
    body.u8(priority);
    body.u16(interval);
    body.u32(flags);
    body.u8(addrs.len() as u8);
    for addr in addrs {
        body.bytes(addr);
    }
    body.0
}

/// The body of `vrrp_vr_start_stop`:
/// `{interface_index sw_if_index, u8 vr_id, u8 is_ipv6,
/// u8 is_start}`.
pub fn vrrp_vr_start_stop_body(
    sw_if_index: u32,
    vr_id: u8,
    is_ipv6: bool,
    is_start: bool,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(sw_if_index);
    body.u8(vr_id);
    body.u8(is_ipv6 as u8);
    body.u8(is_start as u8);
    body.0
}

// ----------------------------------------------------------------
// IKEv2: transform tables (the original agent's, mirroring
// ikev2.h).
// ----------------------------------------------------------------

/// IKEv2 encryption transform IDs by name, with the
/// default key size in bits. Accepts the original's
/// spellings plus the key-size-suffixed CBC/CTR forms
/// (`aes-cbc-128`).
pub fn ikev2_crypto_alg(name: &str) -> Result<(u8, u32), String> {
    let exact = match name {
        "des-iv64" => Some((1, 0)),
        "des" => Some((2, 0)),
        "3des" => Some((3, 0)),
        "rc5" => Some((4, 0)),
        "idea" => Some((5, 0)),
        "cast" => Some((6, 0)),
        "blowfish" => Some((7, 0)),
        "3idea" => Some((8, 0)),
        "des-iv32" => Some((9, 0)),
        "null" => Some((11, 0)),
        "aes-cbc" => Some((12, 128)),
        "aes-ctr" => Some((13, 128)),
        "aes-gcm-16" => Some((20, 128)),
        "chacha20-poly1305" => Some((28, 256)),
        _ => None,
    };
    if let Some(found) = exact {
        return Ok(found);
    }
    // The strongSwan-style compact spellings the stored
    // peer model can carry (`aes256`): CBC with the size
    // in the name.
    if let Some(bits) = name
        .strip_prefix("aes")
        .and_then(|rest| rest.parse::<u32>().ok())
        .filter(|bits| matches!(bits, 128 | 192 | 256))
    {
        return Ok((12, bits));
    }
    for base in ["aes-cbc", "aes-ctr", "aes-gcm-16"] {
        if let Some(size) = name
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('-'))
        {
            if let Ok(bits) = size.parse::<u32>() {
                if matches!(bits, 128 | 192 | 256) {
                    let (alg, _) = ikev2_crypto_alg(base)?;
                    return Ok((alg, bits));
                }
            }
        }
    }
    Err(format!("ikev2 crypto-alg `{name}` is not supported"))
}

/// IKEv2 integrity transform IDs by name (the original
/// agent's table).
pub fn ikev2_integ_alg(name: &str) -> Result<u8, String> {
    match name {
        "none" => Ok(0),
        "md5-96" => Ok(1),
        "sha1-96" => Ok(2),
        "des-mac" => Ok(3),
        "kpdk-md5" => Ok(4),
        "aes-xcbc-96" => Ok(5),
        "md5-128" => Ok(6),
        "sha1-160" => Ok(7),
        "cmac-96" => Ok(8),
        "aes-128-gmac" => Ok(9),
        "aes-192-gmac" => Ok(10),
        "aes-256-gmac" => Ok(11),
        "hmac-sha2-256-128" => Ok(12),
        "hmac-sha2-384-192" => Ok(13),
        "hmac-sha2-512-256" => Ok(14),
        _ => Err(format!("ikev2 integ-alg `{name}` is not supported")),
    }
}

/// IKEv2 Diffie-Hellman group IDs by name (the original
/// agent's table). The undashed spellings the translator
/// emits (`modp2048`) are normalised to the table's
/// dashed forms first.
pub fn ikev2_dh_group(name: &str) -> Result<u8, String> {
    let normalised = normalise_dh_name(name);
    match normalised.as_str() {
        "none" => Ok(0),
        "modp-768" => Ok(1),
        "modp-1024" => Ok(2),
        "modp-1536" => Ok(5),
        "modp-2048" => Ok(14),
        "modp-3072" => Ok(15),
        "modp-4096" => Ok(16),
        "modp-6144" => Ok(17),
        "modp-8192" => Ok(18),
        "ecp-256" => Ok(19),
        "ecp-384" => Ok(20),
        "ecp-521" => Ok(21),
        "modp-1024-160" => Ok(22),
        "modp-2048-224" => Ok(23),
        "modp-2048-256" => Ok(24),
        "ecp-192" => Ok(25),
        "ecp-224" => Ok(26),
        "brainpool-224" => Ok(27),
        "brainpool-256" => Ok(28),
        "brainpool-384" => Ok(29),
        "brainpool-512" => Ok(30),
        "curve25519" => Ok(31),
        "curve448" => Ok(32),
        _ => Err(format!("ikev2 dh-group `{name}` is not supported")),
    }
}

fn normalise_dh_name(name: &str) -> String {
    for prefix in ["modp", "ecp"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if !rest.starts_with('-') {
                return format!("{prefix}-{rest}");
            }
        }
    }
    name.to_string()
}

/// Whether a crypto algorithm name is an AEAD cipher
/// (its proposal carries no separate integrity
/// transform; the pinned CLI rejects an integrity
/// algorithm alongside one, F39 probe).
pub fn ikev2_crypto_is_aead(name: &str) -> bool {
    name.starts_with("aes-gcm-16") || name == "chacha20-poly1305"
}

/// Validates one IKE/ESP proposal against the pinned
/// VPP's rules (F39 probe): the binary API accepts any
/// transform IDs and key sizes with retval 0 (a key
/// size of 999 and crypto ID 99 both stored), so the
/// CLI's `invalid cipher + integrity algorithm`
/// discipline has to live here — a non-AEAD IKE
/// proposal needs an integrity algorithm, an AEAD
/// proposal must not carry one, AES key sizes are
/// 128/192/256, and every named transform must be in
/// the tables. Returns the resolved
/// `(crypto_id, key_bits, integ_id, dh_id)`.
pub fn ikev2_validate_proposal(
    ike: bool,
    crypto: &str,
    key_size: Option<u32>,
    integ: Option<&str>,
    dh: Option<&str>,
) -> Result<(u8, u32, u8, u8), String> {
    let (alg, default_bits) = ikev2_crypto_alg(crypto)?;
    let bits = key_size.filter(|bits| *bits != 0).unwrap_or(default_bits);
    if matches!(alg, 12 | 13 | 20) && !matches!(bits, 128 | 192 | 256) {
        return Err(format!(
            "ikev2 crypto-alg `{crypto}` key size {bits} is not 128, 192 or 256"
        ));
    }
    let aead = ikev2_crypto_is_aead(crypto);
    let integ_id = match integ {
        None | Some("none") if aead => 0,
        None | Some("none") if ike => {
            return Err(format!(
                "ikev2 ike proposal crypto `{crypto}` without an integ-alg for a non-AEAD cipher"
            ))
        }
        // The pinned CLI accepts an ESP proposal with
        // no integrity algorithm (stored as `none`);
        // keep that shape rather than inventing one.
        None | Some("none") => 0,
        Some(_) if aead => {
            return Err(format!(
                "ikev2 proposal crypto `{crypto}` is AEAD and takes no integ-alg"
            ))
        }
        Some(name) => ikev2_integ_alg(name)?,
    };
    let dh_id = match dh {
        Some(group) => ikev2_dh_group(group)?,
        None if ike => {
            return Err("ikev2 ike proposal without a dh-group".to_string());
        }
        None => 0,
    };
    Ok((alg, bits, integ_id, dh_id))
}

/// Masks secret values in a plan line or command text
/// before it reaches an error, a log line or a
/// diagnostic capture (F39): the token after
/// `shared-key` / `crypto-key` / `integ-key`, and the
/// rest of a `show ikev2 profile` auth-data line (the
/// pinned VPP prints the PSK there in plaintext).
pub fn redact_secrets(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines() {
        if let Some(at) = line.find("auth-method shared-key-mic auth data ") {
            lines.push(format!(
                "{}auth-method shared-key-mic auth data <redacted>",
                &line[..at]
            ));
            continue;
        }
        let mut redact_next = false;
        let mut redact_rest = false;
        for tok in line.split_whitespace() {
            if redact_rest {
                continue;
            }
            if redact_next {
                out.push("<redacted>".to_string());
                redact_next = false;
                continue;
            }
            // Everything after `shared-key` is the PSK
            // (the plan grammar joins the rest of the
            // line into it, spaces included).
            if tok == "shared-key" {
                out.push(tok.to_string());
                out.push("<redacted>".to_string());
                redact_rest = true;
                continue;
            }
            redact_next = matches!(tok, "crypto-key" | "integ-key");
            out.push(tok.to_string());
        }
        lines.push(out.join(" "));
        out.clear();
    }
    let mut joined = lines.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// IKEv2 identification type + wire data for a plan
/// `id` value, inferred the way the original's callers
/// had it from the request: an IP address is sent packed
/// (`ID_IPV4_ADDR` 1 / `ID_IPV6_ADDR` 5), an `@` value
/// is an RFC822 name (3), anything else a FQDN (2).
pub fn ikev2_id_data(value: &str) -> (u8, Vec<u8>) {
    match value.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => (1, v4.octets().to_vec()),
        Ok(IpAddr::V6(v6)) => (5, v6.octets().to_vec()),
        Err(_) if value.contains('@') => (3, value.as_bytes().to_vec()),
        Err(_) => (2, value.as_bytes().to_vec()),
    }
}

/// The identification type names the pinned VPP CLI
/// accepts (`id {local|remote} {ip4-addr|fqdn|rfc822|
/// ip6-addr|der-asn1-dn|der-asn1-gn|key-id} <value>`,
/// F39 probe), with their `ikev2.h` IDs.
pub fn ikev2_id_type_id(name: &str) -> Option<u8> {
    match name {
        "ip4-addr" => Some(1),
        "fqdn" => Some(2),
        "rfc822" => Some(3),
        "ip6-addr" => Some(5),
        "der-asn1-dn" => Some(9),
        "der-asn1-gn" => Some(10),
        "key-id" => Some(11),
        _ => None,
    }
}

/// IKEv2 identification type + wire data honouring an
/// explicit modelled type (the peer model's
/// `idType`/`remoteIdType`, carried through syncgen as
/// `local/remote-device-id-type` and dropped by the
/// pre-F39 rendering, which inferred from the value —
/// an `fqdn` identity that happens to look like an IP
/// address went out as `ID_IPV4_ADDR`). Address types
/// pack the address and reject a value that is not
/// one; text types send the bytes. No explicit type
/// keeps the inference above.
pub fn ikev2_id_data_typed(id_type: Option<&str>, value: &str) -> Result<(u8, Vec<u8>), String> {
    let Some(name) = id_type else {
        return Ok(ikev2_id_data(value));
    };
    let id =
        ikev2_id_type_id(name).ok_or_else(|| format!("ikev2 id-type `{name}` is not supported"))?;
    match id {
        1 => value
            .parse::<std::net::Ipv4Addr>()
            .map(|addr| (1, addr.octets().to_vec()))
            .map_err(|_| format!("ikev2 id-type ip4-addr value `{value}` is not an IPv4 address")),
        5 => value
            .parse::<std::net::Ipv6Addr>()
            .map(|addr| (5, addr.octets().to_vec()))
            .map_err(|_| format!("ikev2 id-type ip6-addr value `{value}` is not an IPv6 address")),
        _ => Ok((id, value.as_bytes().to_vec())),
    }
}

// ----------------------------------------------------------------
// IKEv2: the `profile set` grammar.
// ----------------------------------------------------------------

/// One parsed `ikev2 profile set <name> <setting...>`
/// plan setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ikev2Setting {
    /// `tunnel-interface <if>`.
    TunnelInterface(String),
    /// `gateway interface <if> address <ip>`.
    Gateway {
        /// The gateway interface name.
        interface: String,
        /// The gateway (responder) address.
        address: String,
    },
    /// `auth shared-key <psk>`.
    AuthSharedKey(String),
    /// `auth certificate <remote-device-id>`.
    AuthCertificate(String),
    /// `replay-check on|off` (fork-only on the wire; the
    /// executor reports it, see the module doc).
    ReplayCheck(bool),
    /// `id local|remote [<id-type>] <value>` (the type
    /// token is the pinned CLI's; absent keeps the
    /// value inference).
    Id {
        /// Whether this is the local identity.
        local: bool,
        /// The explicit identification type name, when
        /// the plan carries one.
        id_type: Option<String>,
        /// The identity value.
        value: String,
    },
    /// `traffic-selector local|remote [proto N]
    /// [addr A-B] [port P-Q]`.
    TrafficSelector {
        /// Whether this is the local selector.
        local: bool,
        /// The protocol number, when given.
        proto: Option<u8>,
        /// The address range, when given.
        addrs: Option<(String, String)>,
        /// The port range, when given.
        ports: Option<(u16, u16)>,
    },
    /// `ike-crypto-alg <alg> <key-size>
    /// [ike-integ-alg <alg>] ike-dh <group>` (the
    /// pinned CLI syntax, F39).
    IkeProposal {
        /// The encryption algorithm name.
        crypto: String,
        /// The explicit key size in bits, when given.
        key_size: Option<u32>,
        /// The integrity algorithm name, when given
        /// (absent only for AEAD ciphers).
        integ: Option<String>,
        /// The DH group name, when given.
        dh: Option<String>,
    },
    /// `esp-crypto-alg <alg> <key-size>
    /// [esp-integ-alg <alg>]` (the pinned CLI syntax,
    /// F39).
    EspProposal {
        /// The encryption algorithm name.
        crypto: String,
        /// The explicit key size in bits, when given.
        key_size: Option<u32>,
        /// The integrity algorithm name, when given.
        integ: Option<String>,
    },
    /// `lifetime [ike N] [child N] [pfs true|false]`.
    Lifetime {
        /// The IKE SA lifetime in seconds, when given
        /// (fork-only on the wire).
        ike: Option<u64>,
        /// The child SA lifetime in seconds, when given.
        child: Option<u64>,
        /// The PFS toggle, when given (fork-only on the
        /// wire).
        pfs: Option<bool>,
    },
}

/// Splits tokens into consecutive key/value pairs; an
/// odd token count is not pairs at all.
fn key_value_pairs<'a>(toks: &[&'a str]) -> Option<Vec<(&'a str, &'a str)>> {
    let (chunks, rest) = toks.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    Some(chunks.iter().map(|pair| (pair[0], pair[1])).collect())
}

/// Parses the tokens after `ikev2 profile set <name>`
/// into one typed setting. Unknown shapes are errors.
pub fn parse_ikev2_setting(rest: &[String]) -> Result<Ikev2Setting, String> {
    let toks: Vec<&str> = rest.iter().map(String::as_str).collect();
    let err = || {
        format!(
            "ikev2 profile set: unparseable setting `{}`",
            redact_secrets(&rest.join(" "))
        )
    };
    match toks.as_slice() {
        ["tunnel-interface", interface] => Ok(Ikev2Setting::TunnelInterface(interface.to_string())),
        ["gateway", "interface", interface, "address", address] => Ok(Ikev2Setting::Gateway {
            interface: interface.to_string(),
            address: address.to_string(),
        }),
        ["auth", "shared-key", _, ..] => Ok(Ikev2Setting::AuthSharedKey(toks[2..].join(" "))),
        ["auth", "certificate", id] => Ok(Ikev2Setting::AuthCertificate(id.to_string())),
        ["replay-check", "on"] => Ok(Ikev2Setting::ReplayCheck(true)),
        ["replay-check", "off"] => Ok(Ikev2Setting::ReplayCheck(false)),
        ["id", side, maybe_type, _, ..]
            if matches!(*side, "local" | "remote") && ikev2_id_type_id(maybe_type).is_some() =>
        {
            Ok(Ikev2Setting::Id {
                local: *side == "local",
                id_type: Some(maybe_type.to_string()),
                value: toks[3..].join(" "),
            })
        }
        ["id", side, _, ..] if matches!(*side, "local" | "remote") => Ok(Ikev2Setting::Id {
            local: *side == "local",
            id_type: None,
            value: toks[2..].join(" "),
        }),
        ["traffic-selector", side, ..] if matches!(*side, "local" | "remote") => {
            let mut setting = Ikev2Setting::TrafficSelector {
                local: *side == "local",
                proto: None,
                addrs: None,
                ports: None,
            };
            for (key, value) in key_value_pairs(&toks[2..]).ok_or_else(err)? {
                match (key, value) {
                    ("proto", number) => {
                        if let Ikev2Setting::TrafficSelector { proto, .. } = &mut setting {
                            *proto = Some(number.parse().map_err(|_| err())?);
                        }
                    }
                    ("addr", range) => {
                        let (start, end) = range.split_once('-').ok_or_else(err)?;
                        if let Ikev2Setting::TrafficSelector { addrs, .. } = &mut setting {
                            *addrs = Some((start.to_string(), end.to_string()));
                        }
                    }
                    ("port", range) => {
                        let (start, end) = range.split_once('-').ok_or_else(err)?;
                        if let Ikev2Setting::TrafficSelector { ports, .. } = &mut setting {
                            *ports = Some((
                                start.parse().map_err(|_| err())?,
                                end.parse().map_err(|_| err())?,
                            ));
                        }
                    }
                    _ => return Err(err()),
                }
            }
            Ok(setting)
        }
        // The pinned CLI proposal syntax (F39):
        // `ike-crypto-alg <alg> <key-size>
        // [ike-integ-alg <alg>] ike-dh <group>` and
        // `esp-crypto-alg <alg> <key-size>
        // [esp-integ-alg <alg>]`.
        ["ike-crypto-alg", crypto, key_size, rest @ ..] => {
            let key_size = key_size.parse::<u32>().map_err(|_| err())?;
            let mut integ = None;
            let mut dh = None;
            for (key, value) in key_value_pairs(rest).ok_or_else(err)? {
                match (key, value) {
                    ("ike-integ-alg", value) => integ = Some(value.to_string()),
                    ("ike-dh", value) => dh = Some(value.to_string()),
                    _ => return Err(err()),
                }
            }
            Ok(Ikev2Setting::IkeProposal {
                crypto: crypto.to_string(),
                key_size: Some(key_size),
                integ,
                dh,
            })
        }
        ["esp-crypto-alg", crypto, key_size, rest @ ..] => {
            let key_size = key_size.parse::<u32>().map_err(|_| err())?;
            let mut integ = None;
            for (key, value) in key_value_pairs(rest).ok_or_else(err)? {
                match (key, value) {
                    ("esp-integ-alg", value) => integ = Some(value.to_string()),
                    _ => return Err(err()),
                }
            }
            Ok(Ikev2Setting::EspProposal {
                crypto: crypto.to_string(),
                key_size: Some(key_size),
                integ,
            })
        }
        // The pre-F39 internal proposal form, kept
        // parseable for a displaced saved plan. Its
        // integrity token is optional here: requiring
        // it is what made the tranche-11 line
        // (`ike-proposal crypto aes-cbc dh modp-2048`,
        // rendered while the integ-alg field was still
        // misread, F40) fail apply after the profile
        // had already been created.
        ["ike-proposal", ..] | ["esp-proposal", ..] => {
            let ike = toks[0] == "ike-proposal";
            let mut crypto = None;
            let mut integ = None;
            let mut dh = None;
            for (key, value) in key_value_pairs(&toks[1..]).ok_or_else(err)? {
                match (key, value) {
                    ("crypto", value) => crypto = Some(value.to_string()),
                    ("integ", value) => integ = Some(value.to_string()),
                    ("dh", value) if ike => dh = Some(value.to_string()),
                    _ => return Err(err()),
                }
            }
            let crypto = crypto.ok_or_else(err)?;
            if ike {
                Ok(Ikev2Setting::IkeProposal {
                    crypto,
                    key_size: None,
                    integ,
                    dh,
                })
            } else {
                Ok(Ikev2Setting::EspProposal {
                    crypto,
                    key_size: None,
                    integ,
                })
            }
        }
        ["lifetime", ..] => {
            let mut setting = Ikev2Setting::Lifetime {
                ike: None,
                child: None,
                pfs: None,
            };
            for (key, value) in key_value_pairs(&toks[1..]).ok_or_else(err)? {
                match (key, value) {
                    ("ike", seconds) => {
                        if let Ikev2Setting::Lifetime { ike, .. } = &mut setting {
                            *ike = Some(seconds.parse().map_err(|_| err())?);
                        }
                    }
                    ("child", seconds) => {
                        if let Ikev2Setting::Lifetime { child, .. } = &mut setting {
                            *child = Some(seconds.parse().map_err(|_| err())?);
                        }
                    }
                    ("pfs", flag) => {
                        if let Ikev2Setting::Lifetime { pfs, .. } = &mut setting {
                            *pfs = Some(match flag {
                                "true" => true,
                                "false" => false,
                                _ => return Err(err()),
                            });
                        }
                    }
                    _ => return Err(err()),
                }
            }
            Ok(setting)
        }
        _ => Err(err()),
    }
}

// ----------------------------------------------------------------
// IKEv2: message bodies.
// ----------------------------------------------------------------

/// `IKEV2_AUTH_METHOD_RSA_SIG`.
pub const IKEV2_AUTH_RSA_SIG: u8 = 1;
/// `IKEV2_AUTH_METHOD_SHARED_KEY_MIC`.
pub const IKEV2_AUTH_SHARED_KEY: u8 = 2;

/// The body of `ikev2_profile_add_del`:
/// `{string[64] name, bool is_add}`.
pub fn ikev2_profile_add_del_body(name: &str, is_add: bool) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u8(is_add as u8);
    body.0
}

/// The profile name from one `ikev2_profile_details`
/// dump row: `{u16 id, u32 context, profile}` where
/// the profile struct's first field is
/// `string[64] name` (pinned `plugins/ikev2.api.json`;
/// probe-verified against the pinned VPP, F42). Only
/// the name is read: the row also carries the auth
/// data (the PSK for shared-key profiles), which must
/// never reach an error, a log line or a record (F39),
/// so nothing past the name is parsed or echoed.
pub fn ikev2_profile_details_name_parse(reply: &[u8]) -> Result<String, String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    reader.fixed_string(64).map_err(|err| err.to_string())
}

/// The body of `ikev2_profile_set_auth`: `{string[64] name,
/// u8 auth_method, bool is_hex, u32 data_len,
/// u8 data[data_len]}`.
pub fn ikev2_profile_set_auth_body(name: &str, method: u8, data: &[u8]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u8(method);
    body.u8(0);
    body.u32(data.len() as u32);
    body.bytes(data);
    body.0
}

/// The body of `ikev2_set_local_key`:
/// `{string[256] key_file}` (pinned
/// `plugins/ikev2.api`; the upstream CLI form is
/// `set ikev2 local key <file>`). The call names the
/// key file the `get-device-certificate` job wrote
/// on this device — the key bytes themselves never
/// cross the API from the agent, VPP reads the file.
pub fn ikev2_set_local_key_body(key_file: &str) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(key_file, 256);
    body.0
}

/// The body of `ikev2_profile_set_id`: `{string[64] name,
/// bool is_local, u8 id_type, u32 data_len,
/// u8 data[data_len]}`.
pub fn ikev2_profile_set_id_body(name: &str, is_local: bool, id_type: u8, data: &[u8]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u8(is_local as u8);
    body.u8(id_type);
    body.u32(data.len() as u32);
    body.bytes(data);
    body.0
}

/// The body of `ikev2_profile_set_ts`: `{string[64] name,
/// vl_api_ikev2_ts_t ts}` where the ts is `{u32
/// sa_index, u32 child_sa_index, bool is_local,
/// u8 protocol_id, u16 start_port, u16 end_port,
/// vl_api_address_t start_addr, vl_api_address_t
/// end_addr}`. Unset ranges take the original agent's
/// defaults (any protocol, ports 0–65535, the whole
/// IPv4 space).
#[allow(clippy::too_many_arguments)]
pub fn ikev2_profile_set_ts_body(
    name: &str,
    is_local: bool,
    proto: Option<u8>,
    addrs: Option<(&str, &str)>,
    ports: Option<(u16, u16)>,
) -> Result<Vec<u8>, String> {
    let (start_text, end_text) = addrs.unwrap_or(("0.0.0.0", "255.255.255.255"));
    let (start_addr, start_v6) = address_bytes(start_text)?;
    let (end_addr, end_v6) = address_bytes(end_text)?;
    if start_v6 != end_v6 {
        return Err(format!(
            "ikev2 traffic selector mixes address families: {start_text} / {end_text}"
        ));
    }
    let (start_port, end_port) = ports.unwrap_or((0, 65535));
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u32(0);
    body.u32(0);
    body.u8(is_local as u8);
    body.u8(proto.unwrap_or(0));
    body.u16(start_port);
    body.u16(end_port);
    body.bytes(&start_addr);
    body.bytes(&end_addr);
    Ok(body.0)
}

/// The body of `ikev2_set_tunnel_interface`:
/// `{string[64] name, vl_api_interface_index_t sw_if_index}`.
pub fn ikev2_set_tunnel_interface_body(name: &str, sw_if_index: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u32(sw_if_index);
    body.0
}

/// The body of `ikev2_set_responder`: `{string[64] name,
/// vl_api_ikev2_responder_t responder}` where the
/// responder is `{interface_index sw_if_index,
/// vl_api_address_t addr}`.
pub fn ikev2_set_responder_body(name: &str, sw_if_index: u32, addr: &[u8; 17]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u32(sw_if_index);
    body.bytes(addr);
    body.0
}

/// The PRF transform the pinned VPP CLI sets for every
/// IKE proposal: `hmac-sha2-256` (5), measured by
/// profile-dump readback across integrity algorithms
/// (F39 probe). It is not the integrity ID — those are
/// a different transform table, and copying one into
/// the PRF field (the pre-F39 body) put 12 there for
/// `hmac-sha2-256-128`, which is no PRF at all.
pub const IKEV2_PRF_HMAC_SHA2_256: u8 = 5;

/// The body of `ikev2_set_ike_transforms`: `{string[64]
/// name, vl_api_ikev2_ike_transforms_t tr}` where the
/// transforms are `{u8 crypto_alg, u32 crypto_key_size,
/// u8 integ_alg, u8 prf_alg, u8 dh_group}`.
pub fn ikev2_set_ike_transforms_body(
    name: &str,
    crypto_alg: u8,
    crypto_key_size: u32,
    integ_alg: u8,
    dh_group: u8,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u8(crypto_alg);
    body.u32(crypto_key_size);
    body.u8(integ_alg);
    body.u8(IKEV2_PRF_HMAC_SHA2_256);
    body.u8(dh_group);
    body.0
}

/// The body of `ikev2_set_esp_transforms`: `{string[64]
/// name, vl_api_ikev2_esp_transforms_t tr}` where the
/// transforms are `{u8 crypto_alg, u32 crypto_key_size,
/// u8 integ_alg}`.
pub fn ikev2_set_esp_transforms_body(
    name: &str,
    crypto_alg: u8,
    crypto_key_size: u32,
    integ_alg: u8,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u8(crypto_alg);
    body.u32(crypto_key_size);
    body.u8(integ_alg);
    body.0
}

/// The body of `ikev2_set_sa_lifetime`: `{string[64] name,
/// u64 lifetime, u32 lifetime_jitter, u32 handover,
/// u64 lifetime_maxdata}`. Jitter and handover take the
/// original agent's constants (10 s / 5 s); maxdata is
/// unlimited (0), as on the original.
pub fn ikev2_set_sa_lifetime_body(name: &str, lifetime: u64) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u64(lifetime);
    body.u32(10);
    body.u32(5);
    body.u64(0);
    body.0
}

/// The body of `ikev2_initiate_sa_init`: `{string[64] name}`.
pub fn ikev2_initiate_sa_init_body(name: &str) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.0
}

// ----------------------------------------------------------------
// LAN NAT (the reflexion-lannat plugin, ED-03).
// ----------------------------------------------------------------

/// One IPv4 prefix in `reflexion_lannat.api` form:
/// four address octets plus a prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanNatPrefix {
    /// The prefix address octets.
    pub address: [u8; 4],
    /// The prefix length (0..=32).
    pub len: u8,
}

impl LanNatPrefix {
    /// Parses a plan prefix token (`10.0.0.0/24`; a bare
    /// address is a `/32`).
    pub fn parse(text: &str) -> Result<Self, String> {
        let (addr, len) = match text.split_once('/') {
            Some((addr, len)) => {
                let len: u8 = len
                    .parse()
                    .map_err(|_| format!("not a prefix length in `{text}`"))?;
                if len > 32 {
                    return Err(format!("prefix length over 32 in `{text}`"));
                }
                (addr, len)
            }
            None => (text, 32),
        };
        Ok(LanNatPrefix {
            address: ip4_bytes(addr)?,
            len,
        })
    }

    fn write(&self, body: &mut BeWriter) {
        body.bytes(&self.address);
        body.u8(self.len);
    }

    fn read(reader: &mut BeReader) -> Result<Self, String> {
        let raw = reader.bytes(4).map_err(|err| err.to_string())?;
        let mut address = [0u8; 4];
        address.copy_from_slice(raw);
        let len = reader.u8().map_err(|err| err.to_string())?;
        Ok(LanNatPrefix { address, len })
    }
}

/// One translation action of the reflexion-lannat
/// plugin: the optional source and destination prefix
/// substitutions (the fork's `nat_src` / `nat_dst`
/// members, absent when `None`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LanNatAction {
    /// The source-address substitution, if any.
    pub nat_src: Option<LanNatPrefix>,
    /// The destination-address substitution, if any.
    pub nat_dst: Option<LanNatPrefix>,
}

impl LanNatAction {
    fn write(&self, body: &mut BeWriter) {
        for part in [self.nat_src, self.nat_dst] {
            match part {
                Some(prefix) => {
                    body.u8(1);
                    prefix.write(body);
                }
                None => {
                    body.u8(0);
                    body.bytes(&[0u8; 5]);
                }
            }
        }
    }

    fn read(reader: &mut BeReader) -> Result<Self, String> {
        let mut parts = [None, None];
        for part in &mut parts {
            let has = reader.u8().map_err(|err| err.to_string())?;
            let prefix = LanNatPrefix::read(reader)?;
            if has != 0 {
                *part = Some(prefix);
            }
        }
        Ok(LanNatAction {
            nat_src: parts[0],
            nat_dst: parts[1],
        })
    }
}

/// One match entry of the reflexion-lannat plugin: a
/// packet whose source falls in `src` and whose
/// destination falls in `dst` is translated by the
/// action at `action_index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanNatMatch {
    /// The source match prefix.
    pub src: LanNatPrefix,
    /// The destination match prefix.
    pub dst: LanNatPrefix,
    /// The index into the actions array.
    pub action_index: u32,
}

impl LanNatMatch {
    fn write(&self, body: &mut BeWriter) {
        self.src.write(body);
        self.dst.write(body);
        body.u32(self.action_index);
    }

    fn read(reader: &mut BeReader) -> Result<Self, String> {
        Ok(LanNatMatch {
            src: LanNatPrefix::read(reader)?,
            dst: LanNatPrefix::read(reader)?,
            action_index: reader.u32().map_err(|err| err.to_string())?,
        })
    }
}

/// The body of `reflexion_lannat_action_add_del`:
/// `{bool is_add, u32 count, actions[count]}`. The add
/// carries the whole array and replaces it; the delete
/// is the clear-all form (no array), as in the fork.
pub fn lannat_action_add_del_body(is_add: bool, actions: &[LanNatAction]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(if is_add { actions.len() as u32 } else { 0 });
    if is_add {
        for action in actions {
            action.write(&mut body);
        }
    }
    body.0
}

/// The body of
/// `reflexion_lannat_attach_detach_match_acls`:
/// `{bool is_add, interface_index sw_if_index,
/// u32 total_match_count, u32 input_match_count,
/// matches[total_match_count]}`. The attach carries the
/// interface's whole list and replaces it; the first
/// `input_count` entries are the input matches. The
/// detach carries no list.
pub fn lannat_attach_body(
    is_add: bool,
    sw_if_index: u32,
    matches: &[LanNatMatch],
    input_count: usize,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(sw_if_index);
    if is_add {
        body.u32(matches.len() as u32);
        body.u32(input_count as u32);
        for entry in matches {
            entry.write(&mut body);
        }
    } else {
        body.u32(0);
        body.u32(0);
    }
    body.0
}

/// Parses one `reflexion_lannat_action_details` payload
/// (the whole reply, starting with the message ID) into
/// `(action_index, action)`.
pub fn lannat_action_details_parse(reply: &[u8]) -> Result<(u32, LanNatAction), String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    let index = reader.u32().map_err(|err| err.to_string())?;
    let action = LanNatAction::read(&mut reader)?;
    Ok((index, action))
}

/// Parses one `reflexion_lannat_attach_details` payload
/// into `(sw_if_index, is_input, match)`.
pub fn lannat_attach_details_parse(reply: &[u8]) -> Result<(u32, bool, LanNatMatch), String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    let sw_if_index = reader.u32().map_err(|err| err.to_string())?;
    let is_input = reader.u8().map_err(|err| err.to_string())? != 0;
    let entry = LanNatMatch::read(&mut reader)?;
    Ok((sw_if_index, is_input, entry))
}

/// One DSCP-mark rule of the reflexion-dscp-mark
/// plugin node (F41, `reflexion_lannat.api`): a
/// prefix matched as destination (`dst_form`, ports
/// are destination ports) or source (ports are
/// source ports), an optional protocol (`None` =
/// any; a rule with ports only matches TCP/UDP
/// packets carrying the L4 header in the first
/// segment), an optional inclusive port range, and
/// the DSCP the node writes at the packet's current
/// data. Rules are tried in list order, first match
/// wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DscpMarkRule {
    /// True for the destination form.
    pub dst_form: bool,
    /// The matched IPv4 prefix.
    pub prefix: LanNatPrefix,
    /// The IP protocol number (`None` = any).
    pub proto: Option<u8>,
    /// The inclusive port range (`None` = any).
    pub ports: Option<(u16, u16)>,
    /// The DSCP to write (0..=63).
    pub dscp: u8,
}

impl DscpMarkRule {
    fn write(&self, body: &mut BeWriter) {
        body.u8(self.dst_form as u8);
        self.prefix.write(body);
        body.u8(self.proto.unwrap_or(0));
        body.u8(self.ports.is_some() as u8);
        let (first, last) = self.ports.unwrap_or((0, 0));
        body.u16(first);
        body.u16(last);
        body.u8(self.dscp);
    }

    fn read(reader: &mut BeReader) -> Result<Self, String> {
        let dst_form = reader.u8().map_err(|err| err.to_string())? != 0;
        let prefix = LanNatPrefix::read(reader)?;
        let proto = reader.u8().map_err(|err| err.to_string())?;
        let has_ports = reader.u8().map_err(|err| err.to_string())? != 0;
        let first = reader.u16().map_err(|err| err.to_string())?;
        let last = reader.u16().map_err(|err| err.to_string())?;
        let dscp = reader.u8().map_err(|err| err.to_string())?;
        Ok(DscpMarkRule {
            dst_form,
            prefix,
            proto: (proto != 0).then_some(proto),
            ports: has_ports.then_some((first, last)),
            dscp,
        })
    }
}

/// The body of `reflexion_dscp_mark_set`: `{bool
/// is_add, u32 sw_if_index, u32 count,
/// rules[count]}`. An add carries the interface's
/// whole rule list and replaces it; a delete (or an
/// add with no rules) clears the list and disables
/// the feature.
pub fn dscp_mark_set_body(is_add: bool, sw_if_index: u32, rules: &[DscpMarkRule]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(sw_if_index);
    body.u32(if is_add { rules.len() as u32 } else { 0 });
    if is_add {
        for rule in rules {
            rule.write(&mut body);
        }
    }
    body.0
}

/// Parses one `reflexion_dscp_mark_details` payload
/// (the whole reply, starting with the message ID)
/// into `(sw_if_index, rule)`.
pub fn dscp_mark_details_parse(reply: &[u8]) -> Result<(u32, DscpMarkRule), String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    let sw_if_index = reader.u32().map_err(|err| err.to_string())?;
    let rule = DscpMarkRule::read(&mut reader)?;
    Ok((sw_if_index, rule))
}

/// The body of `reflexion_local_control_set`:
/// `{bool is_add, u32 sw_if_index}`. An add enables
/// the reflexion-local-control feature on the
/// interface (F46: local-destined packets in protocols
/// NAT44 cannot translate -- OSPF proto 89 is the live
/// case -- divert to ip4-lookup before nat-pre-out2in
/// instead of dying as transit in the NAT44 out2in
/// fast path); a delete disables it. A repeated add
/// or delete is a no-op in the plugin, which tracks
/// the enable itself (VPP does not dedupe feature
/// enables, F26).
pub fn local_control_set_body(is_add: bool, sw_if_index: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(sw_if_index);
    body.0
}

/// Parses one `reflexion_local_control_details`
/// payload (the whole reply, starting with the
/// message ID) into the enabled interface's
/// `sw_if_index`.
pub fn local_control_details_parse(reply: &[u8]) -> Result<u32, String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    reader.u32().map_err(|err| err.to_string())
}

// ----------------------------------------------------------------
// af-packet host interfaces (af_packet.api): the ED-18a
// hybrid plane's name resolution (design section 3.1,
// step 2). The dump is the only authority mapping a
// kernel netdev to its VPP interface: the agent never
// assumes the `host-<name>` spelling the plugin happens
// to use today. The details message carries no flags, so
// qdisc-bypass state is *not* readable here — the real
// target proves it from the CLI detail output instead
// (see `crate::afpacket`).
// ----------------------------------------------------------------

/// One af-packet host interface, from an
/// `af_packet_details` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfPacketInterface {
    /// The VPP `sw_if_index` of the host interface.
    pub sw_if_index: u32,
    /// The kernel netdev the interface attaches to
    /// (`host_if_name`).
    pub host_if_name: String,
}

/// Parses one `af_packet_details` payload (the whole
/// reply, starting with the message ID):
/// `{u16 id, u32 context, u32 sw_if_index,
/// string host_if_name[64]}` — the fixed-width,
/// NUL-padded string form the pinned
/// `plugins/af_packet.api.json` declares.
pub fn af_packet_details_parse(reply: &[u8]) -> Result<AfPacketInterface, String> {
    let mut reader = BeReader::new(reply);
    let _id = reader.u16().map_err(|err| err.to_string())?;
    let _context = reader.u32().map_err(|err| err.to_string())?;
    let sw_if_index = reader.u32().map_err(|err| err.to_string())?;
    let host_if_name = reader.fixed_string(64).map_err(|err| err.to_string())?;
    Ok(AfPacketInterface {
        sw_if_index,
        host_if_name,
    })
}

// ----------------------------------------------------------------
// QoS (qos.api + policer.api): the degraded form of the
// original's QoS, per design 11.8 (patch 47).
// ----------------------------------------------------------------

/// `QOS_API_SOURCE_IP` (`qos_source`): the output layer
/// the original marks (its egress map fills only row 3).
pub const QOS_SOURCE_IP: u8 = 3;

/// `SSE2_QOS_POLICER_TYPE_API_1R2C` — the value the
/// original's interface-policer call leaves in place
/// (its argument dict sets no `type`).
pub const POLICER_TYPE_1R2C: u8 = 0;
/// `SSE2_QOS_POLICER_TYPE_API_2R3C_RFC_2698` — the
/// original's classification-policer type.
pub const POLICER_TYPE_2R3C_RFC2698: u8 = 2;
/// `SSE2_QOS_ACTION_API_DROP`.
pub const POLICER_ACTION_DROP: u8 = 0;
// `SSE2_QOS_ACTION_API_MARK_AND_TRANSMIT` (2) is
// deliberately not used anywhere: the pinned VPP's
// policer-classify node writes the action's DSCP at
// `b->data + 15`, ignoring `current_data`, so the
// mark misses AF-XDP packets sitting 256 bytes past
// `b->data` (F41, tranche 12). DSCP marking is the
// reflexion-dscp-mark plugin node's job (see the
// module documentation); policers only transmit or
// drop.
/// `SSE2_QOS_ACTION_API_TRANSMIT`.
pub const POLICER_ACTION_TRANSMIT: u8 = 1;

/// The original's service-class table
/// (`fw_traffic_identification.TRAFFIC_SERVICE_CLASS_VALUES`).
/// `default` shares id 10 with the custom class, as in
/// the original.
pub fn qos_service_class_id(name: &str) -> Result<u8, String> {
    Ok(match name {
        "telephony" => 0,
        "broadcast-video" => 1,
        "real-time" => 2,
        "signaling" => 3,
        "network-control" => 4,
        "low-latency" => 5,
        "oam" => 6,
        "high-throughput" => 7,
        "multimedia-conferencing" => 8,
        "multimedia-streaming" => 9,
        "custom:new service class" | "default" => 10,
        other => return Err(format!("qos traffic-map: unknown service class `{other}`")),
    })
}

/// The original's importance table
/// (`fw_traffic_identification.TRAFFIC_IMPORTANCE_VALUES`).
pub fn qos_importance_id(name: &str) -> Result<u8, String> {
    Ok(match name {
        "low" => 0,
        "medium" => 1,
        "high" => 2,
        other => return Err(format!("qos traffic-map: unknown importance `{other}`")),
    })
}

/// Whether `name` is one of the original's five queue
/// names (`fwqos.QOS_QUEUES`).
pub fn qos_queue_known(name: &str) -> bool {
    matches!(
        name,
        "realtimeQueue"
            | "controlSignalingQueue"
            | "primeSelectQueue"
            | "standardSelectQueue"
            | "bestEffortQueue"
    )
}

/// The original's DSCP table (`fwqos.DSCP_MAP`).
pub fn qos_dscp_value(name: &str) -> Result<u8, String> {
    Ok(match name {
        "CS0" => 0,
        "CS1" => 8,
        "CS2" => 16,
        "CS3" => 24,
        "CS4" => 32,
        "CS5" => 40,
        "CS6" => 48,
        "CS7" => 56,
        "AF11" => 10,
        "AF12" => 12,
        "AF13" => 14,
        "AF21" => 18,
        "AF22" => 20,
        "AF23" => 22,
        "AF31" => 26,
        "AF32" => 28,
        "AF33" => 30,
        "AF41" => 34,
        "AF42" => 36,
        "AF43" => 38,
        "EF" => 46,
        "VA" => 44,
        other => return Err(format!("qos policy: unknown DSCP tag `{other}`")),
    })
}

/// Builds the `qos_egress_map` rows (4 rows of 256
/// outputs) the way the original's `build_egress_map`
/// does: only row 3 (the IP output source) is filled,
/// with the DSCP each (service class, importance) slot
/// rewrites to — the queue from `traffic_map`
/// ((class, importance, queue) name triples, the
/// original's default `bestEffortQueue` everywhere
/// else), the DSCP from `queue_dscp` ((queue, DSCP tag)
/// pairs, the original's default `CS0`). Slot layout is
/// the original's: slot `(class << 2) | importance`
/// over 16 classes × 4 importances; class ids above
/// the highest in use (10) fall back to `default`, and
/// importance slot 3 falls back to `low`, exactly as
/// `build_egress_map` clamps them. The map's scheduler
/// projection (the HQoS TC table the same slots feed in
/// the original) has no upstream counterpart and is
/// not built here — see design 11.8.
pub fn qos_egress_map_rows(
    traffic_map: &[(String, String, String)],
    queue_dscp: &[(String, String)],
) -> Result<[u8; 1024], String> {
    let mut slot_queue: std::collections::HashMap<(u8, u8), &str> =
        std::collections::HashMap::new();
    for (class, importance, queue) in traffic_map {
        if !qos_queue_known(queue) {
            return Err(format!("qos traffic-map: unknown queue `{queue}`"));
        }
        slot_queue.insert(
            (qos_service_class_id(class)?, qos_importance_id(importance)?),
            queue,
        );
    }
    let mut dscp_by_queue: std::collections::HashMap<&str, u8> = std::collections::HashMap::new();
    for (queue, dscp) in queue_dscp {
        if !qos_queue_known(queue) {
            return Err(format!("qos policy: unknown queue `{queue}`"));
        }
        dscp_by_queue.insert(queue, qos_dscp_value(dscp)?);
    }
    let mut rows = [0u8; 1024];
    for slot in 0..64usize {
        let mut class_id = ((slot >> 2) & 0xF) as u8;
        if class_id > 10 {
            class_id = 10;
        }
        let mut importance_id = (slot & 0x3) as u8;
        if importance_id >= 3 {
            importance_id = 0;
        }
        let queue = slot_queue
            .get(&(class_id, importance_id))
            .copied()
            .unwrap_or("bestEffortQueue");
        rows[3 * 256 + slot] = dscp_by_queue.get(queue).copied().unwrap_or(0);
    }
    Ok(rows)
}

/// One policer's wire parameters (the `policer_config`
/// half of `policer_add_del`), in kbps as the API
/// carries them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolicerConfig {
    /// Committed rate (kbps).
    pub cir_kbps: u32,
    /// Excess rate (kbps).
    pub eir_kbps: u32,
    /// Committed burst (bytes).
    pub cb: u64,
    /// Excess burst (bytes).
    pub eb: u64,
    /// `sse2_qos_policer_type` value.
    pub policer_type: u8,
    /// Conform action (`sse2_qos_action_type`).
    pub conform: u8,
    /// Exceed action.
    pub exceed: u8,
    /// Violate action.
    pub violate: u8,
    /// The DSCP the conform action marks with
    /// (always 0: no policer marks since F41 — the
    /// reflexion-dscp-mark node does).
    pub conform_dscp: u8,
    /// The DSCP the exceed action marks with.
    pub exceed_dscp: u8,
    /// The DSCP the violate action marks with.
    pub violate_dscp: u8,
}

/// The original's policer burst rule
/// (`__get_policer_burst_size`): ~100 ms of the rate,
/// floored at `128 * 2048` bytes.
pub fn policer_burst_size(rate_bps: u64) -> u64 {
    let burst = rate_bps / 10;
    if burst > 128 * 2048 {
        burst
    } else {
        128 * 2048
    }
}

/// Bytes/second for a kbps rate (the original's
/// `__BYTES_TO_KBPS_MULTIPLIER` is 0.008, so
/// B/s = kbps / 0.008 = kbps × 125).
fn kbps_to_bps(kbps: u64) -> u64 {
    kbps * 125
}

/// The original's per-interface inbound policer
/// (`get_create_interface_policer_command`): a single
/// rate at the interface's full RX bandwidth, conform
/// transmits, exceed/violate keep the API defaults
/// (drop). `rx_kbps` is the interface's configured RX
/// bandwidth (the converter derives it from the
/// management config's `bandwidthMbps`, with the
/// original's 100 Mbps default).
pub fn qos_interface_policer_config(rx_kbps: u64) -> PolicerConfig {
    PolicerConfig {
        // VPP rejects a zero CIR with -7 (probed on the
        // pinned 27.02 for F28); a zero configured RX
        // bandwidth still has to create the policer.
        cir_kbps: rx_kbps.max(1) as u32,
        cb: policer_burst_size(kbps_to_bps(rx_kbps)),
        policer_type: POLICER_TYPE_1R2C,
        conform: POLICER_ACTION_TRANSMIT,
        exceed: POLICER_ACTION_DROP,
        violate: POLICER_ACTION_DROP,
        ..Default::default()
    }
}

/// The original's classification policer
/// (`get_create_classification_policer_command`): a
/// 2R3C RFC 2698 marker whose CIR is the RX bandwidth
/// × the policy's `low` percent and whose EIR is the
/// RX bandwidth × its `medium` percent; all three
/// actions transmit (it marks, the colour-based drop
/// decision is the classifier chain's — see design
/// 11.8 for why its attach has no upstream namesake).
/// `color_aware` follows the original's argument dict,
/// which leaves it unset.
pub fn qos_classification_policer_config(
    rx_kbps: u64,
    low_percent: u64,
    medium_percent: u64,
) -> PolicerConfig {
    // VPP validates the 2R3C shape and rejects -7 when
    // any of cir/eir/cb/eb is zero or eir < cir (probed
    // on the pinned 27.02 for F28), so a zero or
    // inverted stored percent pair is clamped into the
    // accepted shape: cir at least 1 kbps, eir at least
    // cir. The conform boundary (cir) is preserved; an
    // inverted pair simply never colours exceed.
    let cir_kbps = (rx_kbps * low_percent / 100).max(1);
    let eir_kbps = (rx_kbps * medium_percent / 100).max(cir_kbps);
    PolicerConfig {
        cir_kbps: cir_kbps as u32,
        eir_kbps: eir_kbps as u32,
        cb: policer_burst_size(kbps_to_bps(cir_kbps)),
        eb: policer_burst_size(kbps_to_bps(eir_kbps)),
        policer_type: POLICER_TYPE_2R3C_RFC2698,
        conform: POLICER_ACTION_TRANSMIT,
        exceed: POLICER_ACTION_TRANSMIT,
        violate: POLICER_ACTION_TRANSMIT,
        ..Default::default()
    }
}

/// The body of `policer_add_del`: `{bool is_add,
/// string[64] name, u32 cir, u32 eir, u64 cb, u64 eb,
/// rate_type, round_type, type, bool color_aware,
/// conform_action, exceed_action, violate_action}`
/// (each action is `{u8 type, u8 dscp}`). Rates are
/// kbps (`SSE2_QOS_RATE_API_KBPS`) rounded to closest,
/// the API defaults the original's dict leaves in
/// place; the delete form uses only the name.
pub fn policer_add_del_body(is_add: bool, name: &str, config: &PolicerConfig) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.fixed_string(name, 64);
    body.u32(config.cir_kbps);
    body.u32(config.eir_kbps);
    body.u64(config.cb);
    body.u64(config.eb);
    body.u8(0); // rate_type: KBPS
    body.u8(0); // round_type: to closest
    body.u8(config.policer_type);
    body.u8(0); // color_aware: the original leaves it unset
    for (action, dscp) in [
        (config.conform, config.conform_dscp),
        (config.exceed, config.exceed_dscp),
        (config.violate, config.violate_dscp),
    ] {
        body.u8(action);
        body.u8(dscp);
    }
    body.0
}

/// The body of `policer_input`: `{string[64] name,
/// sw_if_index, bool apply}` — the upstream input
/// feature attach, the counterpart of the fork's
/// `ip4_policer_add_del` attach.
pub fn policer_input_body(name: &str, sw_if_index: u32, apply: bool) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.fixed_string(name, 64);
    body.u32(sw_if_index);
    body.u8(apply as u8);
    body.0
}

/// The body of `qos_egress_map_update`:
/// `{vl_api_qos_egress_map_t map}` — `{u32 id,
/// rows[4] of u8 outputs[256]}`.
pub fn qos_egress_map_update_body(id: u32, rows: &[u8; 1024]) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(id);
    body.bytes(rows);
    body.0
}

/// The body of `qos_egress_map_delete`: `{u32 id}`.
pub fn qos_egress_map_delete_body(id: u32) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(id);
    body.0
}

/// The body of `qos_mark_enable_disable`:
/// `{bool enable, vl_api_qos_mark_t mark}` —
/// `{u32 sw_if_index, u32 map_id, qos_source
/// output_source}`.
pub fn qos_mark_enable_disable_body(
    enable: bool,
    sw_if_index: u32,
    map_id: u32,
    output_source: u8,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(enable as u8);
    body.u32(sw_if_index);
    body.u32(map_id);
    body.u8(output_source);
    body.0
}

// ----------------------------------------------------------------
// Application identification (ED-11, design 12.6): the
// upstream classify plugin's policer-classify feature
// is the attach point — sessions in an IPv4 classify
// table whose hit-next index is a policer index (the
// CLI's `policer-hit-next <policer_name>` form; the
// pinned tree's `vnet_classify.h` registers
// `unformat_policer_next_index` for exactly this), and
// the policer performs the dropping; the marking
// is the reflexion-dscp-mark plugin node's (F41:
// the policer's own mark write is anchored at
// `b->data` and misses AF-XDP packets). The
// fork's classifier-ACL chain (a classification ACL
// list whose entries carry service-class / importance
// user attributes, attached through fork-only
// `classifier_acls_*` messages) is not replicated.
// ----------------------------------------------------------------

/// The classify tables' memory size: the sessions are
/// few (one per application rule and port block), so
/// the API default (2 MiB per table) is wasteful
/// across the per-mask-shape tables the applier
/// builds; 256 KiB holds thousands of sessions.
pub const CLASSIFY_TABLE_MEMORY_SIZE: u32 = 262_144;

/// The marker policers' rate (kbps): immaterial to
/// behaviour — all three actions transmit, so the
/// token bucket never changes the outcome — and set
/// to 10 Gbps, the widest
/// interface bandwidth the original's model carries,
/// so conform is the ordinary path.
pub const APPID_MARKER_CIR_KBPS: u32 = 10_000_000;

/// A marker policer for one (service class,
/// importance) pair (ED-11): a 1R2C policer whose
/// every action transmits. It never drops and no
/// longer marks (F41: the policer mark write is
/// anchored at `b->data` and misses AF-XDP
/// packets); on interfaces without a QoS policy the
/// classification outcome is the
/// reflexion-dscp-mark node's DSCP write alone, and
/// the importance-aware drop lives in the threshold
/// policers below. The policer remains so the
/// classify sessions keep their hit-next target and
/// the conform counters keep counting classified
/// traffic.
pub fn appid_marker_policer_config() -> PolicerConfig {
    PolicerConfig {
        cir_kbps: APPID_MARKER_CIR_KBPS,
        cb: policer_burst_size(kbps_to_bps(APPID_MARKER_CIR_KBPS as u64)),
        // eir/eb stay zero: VPP requires both zero on a
        // 1R2C policer and rejects any nonzero value
        // with -7 (F28, probed on the pinned 27.02 —
        // the rate and burst themselves are accepted).
        policer_type: POLICER_TYPE_1R2C,
        conform: POLICER_ACTION_TRANSMIT,
        exceed: POLICER_ACTION_TRANSMIT,
        violate: POLICER_ACTION_TRANSMIT,
        ..Default::default()
    }
}

/// A threshold policer for one (service class,
/// importance) pair on one QoS policy interface
/// (ED-11): the per-importance form of the original's
/// classification policer. The rate is the interface
/// RX bandwidth × the policy's threshold percent for
/// the pair's importance (`low` for low-importance
/// applications, `medium` for medium); conforming
/// traffic transmits (and is marked by the
/// reflexion-dscp-mark node downstream, F41),
/// traffic over the rate drops — except for high
/// importance, which the original never drops, so
/// its over-rate actions transmit instead. The
/// accounting difference from the
/// original (one shared 2R3C policer coloured by the
/// aggregate classified rate, versus one 1R2C policer
/// per pair) is recorded in design 12.6.
pub fn appid_threshold_policer_config(
    rx_kbps: u64,
    percent: u64,
    never_drop: bool,
) -> PolicerConfig {
    let cir_kbps = (rx_kbps * percent / 100).max(1);
    let over = if never_drop {
        POLICER_ACTION_TRANSMIT
    } else {
        POLICER_ACTION_DROP
    };
    PolicerConfig {
        cir_kbps: cir_kbps as u32,
        cb: policer_burst_size(kbps_to_bps(cir_kbps)),
        // eir/eb stay zero, as on the marker: a nonzero
        // eb on a 1R2C policer is rejected -7 (F28).
        policer_type: POLICER_TYPE_1R2C,
        conform: POLICER_ACTION_TRANSMIT,
        exceed: over,
        violate: over,
        ..Default::default()
    }
}

/// The classify tables' skip values, in chain order
/// (F36 mechanism 2): the policer-classify node
/// hashes from `b->data`, ignoring the packet's
/// current-data offset and the table's
/// `current_data_flag`/`current_data_offset`
/// (disassembly of the pinned 27.02
/// `ip4_policer_classify_node_fn` and
/// `vnet_classify_hash_packet`, probe-confirmed), so
/// the window's anchor is wherever the input driver
/// left the packet relative to `b->data`. Drivers
/// that place the Ethernet header at `b->data`
/// (packet-generator, af-packet — its input iovecs
/// start at `b->data`, disassembly-measured) need
/// skip 1; AF-XDP leaves it 256 bytes past `b->data`
/// and needs skip 17. The AF-XDP plugin registers
/// its UMEM with `frame_headroom` 256
/// (`sizeof(vlib_buffer_t)`, disassembly-measured)
/// and the kernel adds `XDP_PACKET_HEADROOM` (256)
/// on top, so the packet lands at buffer+512 while
/// `b->data` is buffer+256; the input node records
/// exactly that as `current_data` 256
/// (`extract_offset(addr) - 256`), which every
/// current-data consumer honours and only the
/// `b->data`-anchored classify window misses
/// (tranche 11: binding correct, node processing,
/// hits 0). Both windows are chained with identical
/// sessions pointing at the same policers, so no
/// plane or interface-type keying decides which
/// window a packet needs: the first window it
/// matches classifies it, and a driver placement
/// neither window covers still misses — the
/// VLAN-tagged form (+4 bytes, F34) misses both,
/// the recorded limitation. The 256-byte value is
/// derived from the pinned constants and
/// probe-verified with simulated offset packets;
/// the live AF-XDP tranche must confirm it.
pub const CLASSIFY_SKIP_VECTORS: [u32; 2] = [1, 17];

/// The body of `classify_add_del_table`: `{bool
/// is_add, bool del_chain, u32 table_index, u32
/// nbuckets, u32 memory_size, u32 skip_n_vectors, u32
/// match_n_vectors, u32 next_table_index, u32
/// miss_next_index, u8 current_data_flag, i16
/// current_data_offset, u32 mask_len, u8 mask[]}`.
/// The application-identification tables skip
/// `skip_n_vectors` vectors ([`CLASSIFY_SKIP_VECTORS`])
/// and match on the next two: the classify window
/// is anchored at `b->data`, not the IPv4 header,
/// so the canonical `l3 ip4` form (probe-measured
/// on the pinned 27.02, F34) skips the 16 bytes
/// covering the Ethernet header and the first two
/// IPv4 bytes — plus, on the AF-XDP window, the
/// 256-byte headroom before it — and the 32-byte
/// mask window then holds the protocol byte, both
/// addresses and the L4 ports at the offsets
/// [`appid_session_matches`] lays out. The tables
/// chain to `next_table_index` on a miss (`~0` ends
/// the chain). The reply carries the created table's
/// index (`new_table_index`, at the standard reply
/// offset after `retval`).
pub fn classify_add_del_table_body(
    is_add: bool,
    table_index: u32,
    next_table_index: u32,
    skip_n_vectors: u32,
    mask: &[u8; 32],
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u8(0); // del_chain: tables are deleted one by one
    body.u32(table_index);
    body.u32(2); // nbuckets (the API default)
    body.u32(CLASSIFY_TABLE_MEMORY_SIZE);
    body.u32(skip_n_vectors);
    body.u32(2); // match_n_vectors
    body.u32(next_table_index);
    body.u32(u32::MAX); // miss_next_index: drop the lookup (no match)
    body.u8(0); // current_data_flag: match from the header start
    body.u16(0); // current_data_offset (i16, zero)
    body.u32(32); // mask_len
    body.bytes(mask);
    body.0
}

/// The body of `classify_add_del_session`: `{bool
/// is_add, u32 table_index, u32 hit_next_index, u32
/// opaque_index, i32 advance, classify_action action,
/// u32 metadata, u32 match_len, u8 match[]}`. For the
/// policer-classify feature the hit-next index is the
/// policer index (see the section header); the action
/// is NONE and opaque/metadata are unused. The match
/// array spans the skipped vectors too, so it is
/// `(skip_n_vectors + 2) * 16` bytes: zero bytes for
/// the skipped vectors, then the 32-byte window (a
/// 32-byte match against a skip-1 table is rejected
/// -7, probe-measured on the pinned 27.02, F34; the
/// skip-17 form's 304-byte match is accepted,
/// probe-measured for F36 mechanism 2).
pub fn classify_add_del_session_body(
    is_add: bool,
    table_index: u32,
    hit_next_index: u32,
    skip_n_vectors: u32,
    match_bytes: &[u8; 32],
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u32(table_index);
    body.u32(hit_next_index);
    body.u32(u32::MAX); // opaque_index (the API default)
    body.u32(0); // advance (i32, zero)
    body.u8(0); // action: NONE
    body.u32(0); // metadata
    body.u32((skip_n_vectors + 2) * 16); // match_len
    body.bytes(&vec![0u8; (skip_n_vectors * 16) as usize]);
    body.bytes(match_bytes);
    body.0
}

/// The body of `cli_inband`: `{string cmd}` — a
/// `u32` length plus the command bytes. The reply is
/// `{i32 retval, string reply}` after the standard
/// header (probe-measured on the pinned 27.02, F36).
/// Used to read the policer-classify interface
/// binding back (`show classify policer type ip4`):
/// `classify_table_by_interface` reports the ip/l2
/// classify namespace, not policer-classify, and
/// `policer_classify_dump` is broken on the pinned
/// build (unbounded garbage details), so the CLI
/// readback is the safe surface.
pub fn cli_inband_body(cmd: &str) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.string(cmd);
    body.0
}

/// The body of `policer_classify_set_interface`:
/// `{u32 sw_if_index, u32 ip4_table_index, u32
/// ip6_table_index, u32 l2_table_index, bool is_add}`.
/// Only the IPv4 table is set (`~0` skips the others,
/// per the message's own contract).
pub fn policer_classify_set_interface_body(
    sw_if_index: u32,
    ip4_table_index: u32,
    is_add: bool,
) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(sw_if_index);
    body.u32(ip4_table_index);
    body.u32(u32::MAX);
    body.u32(u32::MAX);
    body.u8(is_add as u8);
    body.0
}

/// Decomposes an inclusive port range into dyadic
/// (value, mask) blocks over the 16-bit port field —
/// the exact classify-table encoding of a range (a
/// block matches `port & mask == value & mask`). A
/// full-range input yields the single block `(0, 0)`,
/// which constrains nothing.
pub fn port_mask_blocks(first: u16, last: u16) -> Vec<(u16, u16)> {
    let mut blocks = Vec::new();
    let mut start = first as u32;
    let end = last as u32;
    while start <= end {
        // The largest block aligned at `start` that
        // still fits inside the range.
        let mut size: u32 = 1;
        while size < 65_536 && start.is_multiple_of(size * 2) && start + size * 2 - 1 <= end {
            size *= 2;
        }
        while start + size - 1 > end {
            size /= 2;
        }
        let mask = if size >= 65_536 {
            0
        } else {
            !(size - 1) as u16
        };
        blocks.push((start as u16 & mask, mask));
        start += size;
    }
    blocks
}

/// One classify session's (mask, match) byte pair
/// in the application-identification tables' layout.
pub type AppIdSessionBytes = ([u8; 32], [u8; 32]);

/// The (mask, match) byte pairs of one
/// application-identification rule, in the classify
/// tables' 32-byte match window. The window starts
/// 16 bytes into the packet (one skipped vector,
/// F34), which for an untagged Ethernet frame is two
/// bytes into the IPv4 header, so the fields sit at
/// the canonical `l3 ip4` offsets: the protocol byte
/// at 7, the source address at 10, the destination
/// address at 14, the source port at 18 and the
/// destination port at 20. The matched address is
/// laid out under its prefix mask, and the port
/// field is expanded into one session per dyadic
/// block of the rule's port range. `proto` is the IP
/// protocol number (`None` matches any); `ports` is
/// the inclusive range (`None` matches any). A
/// VLAN-tagged attach interface shifts the window
/// four bytes against the IPv4 header and does not
/// match this layout (probe-measured, F34); the
/// tables are shared per scope, so tagged interfaces
/// are a known limitation, not a silent variant of
/// this encoding.
pub fn appid_session_matches(
    prefix: &str,
    proto: Option<u8>,
    ports: Option<(u16, u16)>,
    dst_form: bool,
) -> Result<Vec<AppIdSessionBytes>, String> {
    let (addr, plen) = prefix
        .split_once('/')
        .ok_or_else(|| format!("application rule prefix `{prefix}` has no prefix length"))?;
    let addr: std::net::Ipv4Addr = addr
        .parse()
        .map_err(|_| format!("application rule prefix `{prefix}` is not an IPv4 prefix"))?;
    let plen: u32 = plen
        .parse()
        .map_err(|_| format!("application rule prefix `{prefix}` has a bad prefix length"))?;
    if plen > 32 {
        return Err(format!(
            "application rule prefix `{prefix}` has a prefix length over 32"
        ));
    }
    let addr = u32::from(addr);
    let addr_mask: u32 = if plen == 0 {
        0
    } else {
        u32::MAX << (32 - plen)
    };
    let mut base_mask = [0u8; 32];
    let mut base_match = [0u8; 32];
    if let Some(proto) = proto {
        base_mask[7] = 0xff;
        base_match[7] = proto;
    }
    let addr_off = if dst_form { 14 } else { 10 };
    base_mask[addr_off..addr_off + 4].copy_from_slice(&addr_mask.to_be_bytes());
    base_match[addr_off..addr_off + 4].copy_from_slice(&(addr & addr_mask).to_be_bytes());
    let blocks = match ports {
        Some((first, last)) => port_mask_blocks(first, last),
        None => vec![(0, 0)],
    };
    let port_off = if dst_form { 20 } else { 18 };
    Ok(blocks
        .into_iter()
        .map(|(value, mask)| {
            let mut session_mask = base_mask;
            let mut session_match = base_match;
            if mask != 0 {
                session_mask[port_off] = (mask >> 8) as u8;
                session_mask[port_off + 1] = (mask & 0xff) as u8;
                session_match[port_off] = (value >> 8) as u8;
                session_match[port_off + 1] = (value & 0xff) as u8;
            }
            (session_mask, session_match)
        })
        .collect())
}

// ----------------------------------------------------------------
// WAN default routes (F60): the FIB source + route-v2 family.
//
// Measured against the pinned 27.02 (F60 probe v2,
// 2026-12-25): FIB source priorities are lcp-rt 16,
// lcp-rt-dynamic 17, API 128, CLI 129, and preference
// only orders paths inside one source -- a plain CLI or
// API default is shadowed by any linux-cp-synced
// default. The candidate set therefore renders under
// the agent's own source (`reflexion-wan-default`,
// priority 15, just above both linux-cp sources) through
// `ip_route_add_del_v2`, whose `src` field is the u8
// source id `fib_source_add` returns. The v2 messages
// are `in_progress` in the pinned definition, so the
// caller checks the table CRCs before encoding.
// ----------------------------------------------------------------

/// The agent's FIB source name for WAN default-route
/// candidates.
pub const WAN_DEFAULT_SOURCE: &str = "reflexion-wan-default";
/// Its priority: above `lcp-rt` (16) and
/// `lcp-rt-dynamic` (17), below the interface /
/// adjacency / special sources.
pub const WAN_DEFAULT_SOURCE_PRIORITY: u8 = 15;

/// The pinned CRCs of the route-v2 family the caller
/// verifies against the server's message table.
pub const ROUTE_V2_CRCS: [(&str, &str); 6] = [
    ("ip_route_add_del_v2", "521ef330"),
    ("ip_route_add_del_v2_reply", "1992deab"),
    ("ip_route_lookup_v2", "710d6471"),
    ("ip_route_lookup_v2_reply", "84cc9e03"),
    ("fib_source_add", "b3ac2aec"),
    ("fib_source_details", "8668acdb"),
];

/// The body of `fib_source_add`: `{u8 priority, u8 id,
/// string name[64]}`. The input id is ignored by the
/// pinned VPP (the next free id is assigned and returned
/// in the reply); registering the same name twice makes
/// two sources, so the caller dumps first and reuses.
pub fn fib_source_add_body(priority: u8, name: &str) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u8(priority);
    body.u8(0); // id (ignored on input)
    body.fixed_string(name, 64);
    body.0
}

/// Parses one `fib_source_details` payload:
/// `{u16 id, u32 context, u8 priority, u8 source_id,
/// string name[64]}`.
pub fn fib_source_details_parse(payload: &[u8]) -> Result<(u8, u8, String), String> {
    let mut r = BeReader::new(payload);
    let _id = r.u16().map_err(|err| err.to_string())?;
    let _context = r.u32().map_err(|err| err.to_string())?;
    let priority = r.u8().map_err(|err| err.to_string())?;
    let source_id = r.u8().map_err(|err| err.to_string())?;
    let name = r.fixed_string(64).map_err(|err| err.to_string())?;
    Ok((priority, source_id, name))
}

/// One path of an `ip_route_add_del_v2` call, already
/// resolved to a `sw_if_index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteV2Path {
    /// Egress interface index.
    pub sw_if_index: u32,
    /// Nexthop address; `None` renders the unspecified
    /// address (an interface-only path).
    pub nexthop: Option<String>,
    /// Path preference (rank of the effective metric).
    pub preference: u8,
}

fn prefix_bytes(body: &mut BeWriter, v6: bool) {
    // The default prefix of the family: af byte, the
    // 16-byte union (all zero), length 0.
    body.u8(v6 as u8);
    body.bytes(&[0u8; 16]);
    body.u8(0);
}

fn fib_path_bytes(body: &mut BeWriter, v6: bool, path: &RouteV2Path) -> Result<(), String> {
    // fib_path (167 bytes): sw_if_index, table_id,
    // rpf_id, weight, preference, type, flags, proto,
    // nexthop union[16], via_label, obj_id, classify,
    // n_labels, label_stack[16] of 7 bytes.
    body.u32(path.sw_if_index);
    body.u32(0); // table_id
    body.u32(0); // rpf_id
    body.u8(1); // weight
    body.u8(path.preference);
    body.u32(0); // type: normal
    body.u32(0); // flags
    body.u32(v6 as u32); // proto: 0 = IPv4 nexthop, 1 = IPv6
    let mut union = [0u8; 16];
    if let Some(nexthop) = &path.nexthop {
        let addr: IpAddr = nexthop
            .parse()
            .map_err(|_| format!("not an IP address: `{nexthop}`"))?;
        match (v6, addr) {
            (false, IpAddr::V4(v4)) => union[..4].copy_from_slice(&v4.octets()),
            (true, IpAddr::V6(v6_addr)) => union.copy_from_slice(&v6_addr.octets()),
            _ => {
                return Err(format!(
                    "nexthop {nexthop} does not match the {} default family",
                    if v6 { "IPv6" } else { "IPv4" }
                ))
            }
        }
    }
    body.bytes(&union);
    body.u32(0xffff_ffff); // via_label: none
    body.u32(0); // obj_id
    body.u32(0); // classify
    body.u8(0); // n_labels
    body.bytes(&[0u8; 16 * 7]); // label_stack
    Ok(())
}

/// The body of `ip_route_add_del_v2` for one family's
/// default prefix under source `src`: `is_add` with
/// `is_multipath = 0` replaces the source's whole path
/// set in one call (preference changes included,
/// measured); `!is_add` with `is_multipath = 0` and no
/// paths deletes the set. An empty add is an error in
/// the pinned VPP (retval -52), so callers delete
/// instead.
pub fn ip_route_add_del_v2_body(
    is_add: bool,
    v6: bool,
    src: u8,
    paths: &[RouteV2Path],
) -> Result<Vec<u8>, String> {
    if paths.len() > u8::MAX as usize {
        return Err(format!(
            "default-route candidate set has {} paths; the v2 call carries at most 255",
            paths.len()
        ));
    }
    let mut body = BeWriter::default();
    body.u8(is_add as u8);
    body.u8(0); // is_multipath: replace / delete the set
    body.u32(0); // table_id
    body.u32(0); // stats_index (ignored on input)
    prefix_bytes(&mut body, v6);
    body.u8(paths.len() as u8);
    body.u8(src);
    for path in paths {
        fib_path_bytes(&mut body, v6, path)?;
    }
    Ok(body.0)
}

/// The body of `ip_route_lookup_v2` for one family's
/// default prefix, exact match.
pub fn ip_route_lookup_v2_body(v6: bool) -> Vec<u8> {
    let mut body = BeWriter::default();
    body.u32(0); // table_id
    body.u8(1); // exact
    prefix_bytes(&mut body, v6);
    body.0
}

/// Parses an `ip_route_lookup_v2_reply` payload:
/// `{u16 id, u32 context, i32 retval, ip_route_v2}`.
/// Returns the winning source id and its paths as
/// `(sw_if_index, nexthop, preference)` rows; a
/// non-zero retval is the error.
/// One path row of an `ip_route_lookup_v2` reply:
/// `(sw_if_index, nexthop, preference)`.
pub type RouteV2LookupPath = (u32, Option<String>, u8);

pub fn ip_route_lookup_v2_parse(
    payload: &[u8],
    v6: bool,
) -> Result<(u8, Vec<RouteV2LookupPath>), String> {
    let mut r = BeReader::new(payload);
    let _id = r.u16().map_err(|err| err.to_string())?;
    let _context = r.u32().map_err(|err| err.to_string())?;
    let retval = r.i32().map_err(|err| err.to_string())?;
    if retval != 0 {
        return Err(format!("ip_route_lookup_v2 retval {retval}"));
    }
    let _table_id = r.u32().map_err(|err| err.to_string())?;
    let _stats_index = r.u32().map_err(|err| err.to_string())?;
    let _af = r.u8().map_err(|err| err.to_string())?;
    let _prefix = r.bytes(16).map_err(|err| err.to_string())?;
    let _len = r.u8().map_err(|err| err.to_string())?;
    let n_paths = r.u8().map_err(|err| err.to_string())?;
    let src = r.u8().map_err(|err| err.to_string())?;
    let mut paths = Vec::new();
    for _ in 0..n_paths {
        let sw_if_index = r.u32().map_err(|err| err.to_string())?;
        let _table = r.u32().map_err(|err| err.to_string())?;
        let _rpf = r.u32().map_err(|err| err.to_string())?;
        let _weight = r.u8().map_err(|err| err.to_string())?;
        let preference = r.u8().map_err(|err| err.to_string())?;
        let _type = r.u32().map_err(|err| err.to_string())?;
        let _flags = r.u32().map_err(|err| err.to_string())?;
        let _proto = r.u32().map_err(|err| err.to_string())?;
        let union = r.bytes(16).map_err(|err| err.to_string())?;
        let nexthop = if v6 {
            let addr = std::net::Ipv6Addr::from(<[u8; 16]>::try_from(union).unwrap());
            (!addr.is_unspecified()).then(|| addr.to_string())
        } else {
            let addr = std::net::Ipv4Addr::new(union[0], union[1], union[2], union[3]);
            (!addr.is_unspecified()).then(|| addr.to_string())
        };
        let _via_label = r.u32().map_err(|err| err.to_string())?;
        let _obj_id = r.u32().map_err(|err| err.to_string())?;
        let _classify = r.u32().map_err(|err| err.to_string())?;
        let _n_labels = r.u8().map_err(|err| err.to_string())?;
        let _labels = r.bytes(16 * 7).map_err(|err| err.to_string())?;
        paths.push((sw_if_index, nexthop, preference));
    }
    Ok((src, paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- nat44 ------------------------------------------------

    #[test]
    fn route_v2_bodies_match_the_probe_encoding() {
        // fib_source_add {priority, id=0, name[64]}.
        let body = fib_source_add_body(15, WAN_DEFAULT_SOURCE);
        assert_eq!(body.len(), 66);
        assert_eq!(body[0], 15);
        assert_eq!(body[1], 0);
        assert!(body[2..].starts_with(WAN_DEFAULT_SOURCE.as_bytes()));
        // ip_route_add_del_v2 replace set, one v4 path:
        // is_add, is_multipath=0, table, stats, prefix
        // (af, union[16], len), n_paths, src, fib_path.
        let body = ip_route_add_del_v2_body(
            true,
            false,
            38,
            &[RouteV2Path {
                sw_if_index: 3,
                nexthop: Some("192.0.2.1".to_string()),
                preference: 0,
            }],
        )
        .unwrap();
        assert_eq!(body.len(), 2 + 8 + 18 + 2 + 167);
        assert_eq!(&body[..2], &[1, 0]);
        assert_eq!(body[10], 0); // af = IPv4
        assert_eq!(body[27], 0); // prefix length
        assert_eq!(body[28], 1); // n_paths
        assert_eq!(body[29], 38); // src
        assert_eq!(&body[30..34], &3u32.to_be_bytes()); // sw_if_index
        assert_eq!(body[30 + 12], 1); // weight
        assert_eq!(body[30 + 13], 0); // preference
                                      // Nexthop union sits after type/flags/proto.
        assert_eq!(&body[30 + 26..30 + 30], &[192, 0, 2, 1]);
        // Delete-all form: no paths.
        let body = ip_route_add_del_v2_body(false, true, 38, &[]).unwrap();
        assert_eq!(&body[..2], &[0, 0]);
        assert_eq!(body[10], 1); // af = IPv6
        assert_eq!(body[28], 0);
        // Family mismatch is refused agent-side.
        assert!(ip_route_add_del_v2_body(
            false,
            false,
            38,
            &[RouteV2Path {
                sw_if_index: 3,
                nexthop: Some("fe80::1".to_string()),
                preference: 0,
            }],
        )
        .is_err());
    }

    #[test]
    fn route_v2_lookup_reply_parses() {
        // {id, context, retval, table, stats, prefix,
        // n_paths, src, fib_path...} as the probe read.
        let mut payload = vec![0u8; 2 + 4 + 4 + 8 + 18 + 2];
        payload[24] = 1; // n_paths (after prefix at 18..36? see below)
                         // Rebuild precisely instead of offset arithmetic.
        let mut body = BeWriter::default();
        body.u16(7);
        body.u32(9);
        body.u32(0); // retval
        body.u32(0); // table
        body.u32(5); // stats
        body.u8(1); // af v6
        body.bytes(&[0u8; 16]);
        body.u8(0); // len
        body.u8(1); // n_paths
        body.u8(38); // src
        let mut path = BeWriter::default();
        fib_path_bytes(
            &mut path,
            true,
            &RouteV2Path {
                sw_if_index: 4,
                nexthop: Some("fe80::1".to_string()),
                preference: 2,
            },
        )
        .unwrap();
        body.bytes(&path.0);
        let _ = payload;
        let (src, paths) = ip_route_lookup_v2_parse(&body.0, true).unwrap();
        assert_eq!(src, 38);
        assert_eq!(paths, vec![(4, Some("fe80::1".to_string()), 2)]);
    }

    #[test]
    fn nat44_plugin_enable_body_matches_the_api_definition() {
        // {inside_vrf 0, outside_vrf 0, sessions 0,
        // session_memory 0, enable 1,
        // NAT44_IS_ENDPOINT_DEPENDENT 1} (F16).
        let mut expected = vec![0u8; 16];
        expected.extend([1, NAT44_FLAG_ENDPOINT_DEPENDENT]);
        assert_eq!(nat44_ed_plugin_enable_body(), expected);
    }

    #[test]
    fn nat44_feature_body_matches_the_api_definition() {
        // is_add=1, NAT_IS_INSIDE=32, sw_if_index 7.
        assert_eq!(
            nat44_interface_feature_body(true, NAT_FLAG_INSIDE, 7),
            vec![1, 32, 0, 0, 0, 7]
        );
        // is_add=1, NAT_IS_OUTSIDE=16, sw_if_index 3.
        assert_eq!(
            nat44_interface_feature_body(true, NAT_FLAG_OUTSIDE, 3),
            vec![1, 16, 0, 0, 0, 3]
        );
    }

    #[test]
    fn nat44_output_interface_bodies_match_the_api_definition() {
        // {bool is_add, u32 sw_if_index} (F86/F87; the
        // encoding the pinned-VPP probe answered).
        assert_eq!(nat44_output_interface_body(true, 3), vec![1, 0, 0, 0, 3]);
        assert_eq!(nat44_output_interface_body(false, 3), vec![0, 0, 0, 0, 3]);
        // The get readback carries {u32 cursor} (F89:
        // an empty body is truncated by 4 bytes and
        // the pinned VPP answers nothing).
        assert_eq!(nat44_output_interface_get_body(0), vec![0, 0, 0, 0]);
        assert_eq!(nat44_output_interface_get_body(3), vec![0, 0, 0, 3]);
        // One details row: {id, context, sw_if_index}.
        let mut row = BeWriter::default();
        row.u16(100);
        row.u32(7);
        row.u32(3);
        assert_eq!(nat44_output_interface_details_parse(&row.0).unwrap(), 3);
        assert!(nat44_output_interface_details_parse(&row.0[..8]).is_err());
        assert!(nat44_output_interface_details_parse(&[]).is_err());
    }

    #[test]
    fn nat44_interface_addr_body_matches_the_api_definition() {
        // {bool is_add, u32 sw_if_index, u8 flags=0}
        assert_eq!(nat44_interface_addr_body(true, 3), vec![1, 0, 0, 0, 3, 0]);
        assert_eq!(nat44_interface_addr_body(false, 3), vec![0, 0, 0, 0, 3, 0]);
    }

    #[test]
    fn nat44_identity_mapping_body_matches_the_api_definition() {
        // {is_add 1, flags 0, ip 0.0.0.0 (by
        // interface), proto 17, port 4789,
        // sw_if_index 3, vrf ~0, empty tag[64]} (F24;
        // the encoding the pinned-VPP probe answered).
        let body = nat44_identity_mapping_body(true, 17, 4789, 3);
        let mut expected = vec![1, 0];
        expected.extend([0, 0, 0, 0]);
        expected.push(17);
        expected.extend(4789u16.to_be_bytes());
        expected.extend(3u32.to_be_bytes());
        expected.extend(u32::MAX.to_be_bytes());
        expected.extend([0u8; 64]);
        assert_eq!(body, expected);
        assert_eq!(nat44_identity_mapping_body(false, 17, 4789, 3)[0], 0);
    }

    #[test]
    fn nat44_identity_mapping_address_body_matches_the_probe() {
        // {is_add 1, flags 8 ADDR_ONLY, ip 10.10.1.10,
        // proto 0, port 0, sw_if_index ~0, vrf 0, empty
        // tag[64]} (F33; the encoding read back from
        // the pinned dump and passed both directions
        // in the combined probe).
        let body = nat44_identity_mapping_address_body(true, [10, 10, 1, 10]);
        let mut expected = vec![1, 8];
        expected.extend([10, 10, 1, 10]);
        expected.push(0);
        expected.extend(0u16.to_be_bytes());
        expected.extend(u32::MAX.to_be_bytes());
        expected.extend(0u32.to_be_bytes());
        expected.extend([0u8; 64]);
        assert_eq!(body, expected);
        assert_eq!(
            nat44_identity_mapping_address_body(false, [10, 10, 1, 10])[0],
            0
        );
    }

    #[test]
    fn nat44_static_mapping_bodies_match_the_api_definition() {
        // Port-forward form: STATIC, proto 6,
        // external 203.0.113.2:8080 -> local
        // 192.168.1.10:80.
        let body = nat44_static_mapping_body(
            true,
            NAT_FLAG_STATIC,
            [192, 168, 1, 10],
            [203, 0, 113, 2],
            6,
            80,
            8080,
        );
        let mut expected = vec![1, NAT_FLAG_STATIC];
        expected.extend([192, 168, 1, 10]);
        expected.extend([203, 0, 113, 2]);
        expected.push(6);
        expected.extend(80u16.to_be_bytes());
        expected.extend(8080u16.to_be_bytes());
        expected.extend(u32::MAX.to_be_bytes()); // external_sw_if_index ~0
        expected.extend(0u32.to_be_bytes()); // vrf_id
        expected.extend([0u8; 64]); // empty tag, fixed string[64]
        assert_eq!(body, expected);

        // Address-only form: STATIC|ADDR_ONLY, no
        // protocol, no ports.
        let body = nat44_static_mapping_body(
            true,
            NAT_FLAG_STATIC | NAT_FLAG_ADDR_ONLY,
            [10, 0, 0, 5],
            [203, 0, 113, 9],
            0,
            0,
            0,
        );
        assert_eq!(body[1], NAT_FLAG_STATIC | NAT_FLAG_ADDR_ONLY);
        assert_eq!(body[10], 0);
        assert_eq!(&body[11..15], &[0, 0, 0, 0]);
    }

    // -- vrrp -------------------------------------------------

    #[test]
    fn vrrp_bodies_match_the_api_definition() {
        let (addr, is_v6) = address_bytes("192.0.2.1").unwrap();
        assert!(!is_v6);
        let body = vrrp_vr_add_del_body(
            true,
            5,
            10,
            100,
            100,
            VRRP_FLAG_PREEMPT,
            std::slice::from_ref(&addr),
        );
        let mut expected = vec![1];
        expected.extend(5u32.to_be_bytes());
        expected.extend([10, 100]);
        expected.extend(100u16.to_be_bytes());
        expected.extend(VRRP_FLAG_PREEMPT.to_be_bytes());
        expected.push(1);
        expected.extend([0, 192, 0, 2, 1]);
        expected.extend([0u8; 12]);
        assert_eq!(body, expected);

        assert_eq!(
            vrrp_vr_start_stop_body(5, 10, false, true),
            vec![0, 0, 0, 5, 10, 0, 1]
        );
    }

    // -- ikev2 tables ------------------------------------------

    #[test]
    fn ikev2_transform_tables_cover_the_translator_spellings() {
        assert_eq!(ikev2_crypto_alg("aes-cbc").unwrap(), (12, 128));
        assert_eq!(ikev2_crypto_alg("aes-cbc-128").unwrap(), (12, 128));
        assert_eq!(ikev2_crypto_alg("aes-cbc-256").unwrap(), (12, 256));
        assert_eq!(ikev2_crypto_alg("aes-gcm-16").unwrap(), (20, 128));
        assert_eq!(ikev2_crypto_alg("aes-gcm-16-256").unwrap(), (20, 256));
        assert_eq!(ikev2_crypto_alg("aes256").unwrap(), (12, 256));
        assert_eq!(ikev2_crypto_alg("chacha20-poly1305").unwrap(), (28, 256));
        assert!(ikev2_crypto_alg("chacha20").is_err());
        assert_eq!(ikev2_integ_alg("sha1-96").unwrap(), 2);
        assert_eq!(ikev2_integ_alg("hmac-sha2-256-128").unwrap(), 12);
        assert!(ikev2_integ_alg("sha-256").is_err());
        assert_eq!(ikev2_dh_group("modp2048").unwrap(), 14);
        assert_eq!(ikev2_dh_group("modp-2048").unwrap(), 14);
        assert_eq!(ikev2_dh_group("ecp-384").unwrap(), 20);
        assert_eq!(ikev2_dh_group("curve25519").unwrap(), 31);
    }

    #[test]
    fn ikev2_id_inference_matches_the_original_types() {
        assert_eq!(ikev2_id_data("192.0.2.1"), (1, vec![192, 0, 2, 1]));
        assert_eq!(ikev2_id_data("edge-a").0, 2);
        assert_eq!(ikev2_id_data("admin@example.com").0, 3);
        let (id_type, data) = ikev2_id_data("2001:db8::1");
        assert_eq!(id_type, 5);
        assert_eq!(data.len(), 16);
    }

    // -- ikev2 setting parser ----------------------------------

    fn setting(tokens: &[&str]) -> Result<Ikev2Setting, String> {
        parse_ikev2_setting(&tokens.iter().map(|t| t.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn ikev2_setting_parser_covers_the_translator_grammar() {
        assert_eq!(
            setting(&["tunnel-interface", "gre0"]).unwrap(),
            Ikev2Setting::TunnelInterface("gre0".to_string())
        );
        assert_eq!(
            setting(&["gateway", "interface", "loop1", "address", "10.101.0.6"]).unwrap(),
            Ikev2Setting::Gateway {
                interface: "loop1".to_string(),
                address: "10.101.0.6".to_string()
            }
        );
        assert_eq!(
            setting(&["auth", "shared-key", "shared-secret"]).unwrap(),
            Ikev2Setting::AuthSharedKey("shared-secret".to_string())
        );
        assert_eq!(
            setting(&["auth", "certificate", "edge-b"]).unwrap(),
            Ikev2Setting::AuthCertificate("edge-b".to_string())
        );
        assert_eq!(
            setting(&["replay-check", "on"]).unwrap(),
            Ikev2Setting::ReplayCheck(true)
        );
        assert_eq!(
            setting(&["id", "remote", "edge-b"]).unwrap(),
            Ikev2Setting::Id {
                local: false,
                id_type: None,
                value: "edge-b".to_string()
            }
        );
        assert_eq!(
            setting(&[
                "traffic-selector",
                "local",
                "proto",
                "6",
                "addr",
                "10.0.0.0-10.0.0.255",
                "port",
                "0-65535"
            ])
            .unwrap(),
            Ikev2Setting::TrafficSelector {
                local: true,
                proto: Some(6),
                addrs: Some(("10.0.0.0".to_string(), "10.0.0.255".to_string())),
                ports: Some((0, 65535))
            }
        );
        assert_eq!(
            setting(&[
                "ike-proposal",
                "crypto",
                "aes-cbc-128",
                "integ",
                "sha1-96",
                "dh",
                "modp2048"
            ])
            .unwrap(),
            Ikev2Setting::IkeProposal {
                crypto: "aes-cbc-128".to_string(),
                key_size: None,
                integ: Some("sha1-96".to_string()),
                dh: Some("modp2048".to_string())
            }
        );
        assert_eq!(
            setting(&["lifetime", "ike", "86400", "child", "3600", "pfs", "true"]).unwrap(),
            Ikev2Setting::Lifetime {
                ike: Some(86400),
                child: Some(3600),
                pfs: Some(true)
            }
        );
        assert!(setting(&["frobnicate", "x"]).is_err());
        assert!(setting(&["traffic-selector", "local", "proto"]).is_err());
    }

    #[test]
    fn ikev2_proposals_carry_the_pinned_cli_syntax() {
        // F39: the exact tranche-11 shape now renders
        // and parses with the key size explicit.
        assert_eq!(
            setting(&[
                "ike-crypto-alg",
                "aes-cbc",
                "256",
                "ike-integ-alg",
                "hmac-sha2-256-128",
                "ike-dh",
                "modp-2048"
            ])
            .unwrap(),
            Ikev2Setting::IkeProposal {
                crypto: "aes-cbc".to_string(),
                key_size: Some(256),
                integ: Some("hmac-sha2-256-128".to_string()),
                dh: Some("modp-2048".to_string())
            }
        );
        // AEAD: no integrity token, as the pinned CLI.
        assert_eq!(
            setting(&["esp-crypto-alg", "aes-gcm-16", "128"]).unwrap(),
            Ikev2Setting::EspProposal {
                crypto: "aes-gcm-16".to_string(),
                key_size: Some(128),
                integ: None
            }
        );
        // The pre-F39 line that failed tranche 11
        // parses (legacy form, integrity optional);
        // validation then rejects it by name before
        // any profile is created.
        let legacy = setting(&["ike-proposal", "crypto", "aes-cbc", "dh", "modp-2048"]).unwrap();
        assert_eq!(
            legacy,
            Ikev2Setting::IkeProposal {
                crypto: "aes-cbc".to_string(),
                key_size: None,
                integ: None,
                dh: Some("modp-2048".to_string())
            }
        );
        let err =
            ikev2_validate_proposal(true, "aes-cbc", None, None, Some("modp-2048")).unwrap_err();
        assert!(err.contains("without an integ-alg"), "{err}");
        // Validation mirrors the pinned CLI's
        // `invalid cipher + integrity algorithm` and
        // the key-size discipline the binary API does
        // not enforce (999 stored with retval 0).
        assert!(ikev2_validate_proposal(
            true,
            "aes-gcm-16",
            Some(256),
            Some("sha1-96"),
            Some("modp-2048")
        )
        .is_err());
        assert_eq!(
            ikev2_validate_proposal(true, "aes-gcm-16", Some(256), None, Some("modp-2048"))
                .unwrap(),
            (20, 256, 0, 14)
        );
        assert!(ikev2_validate_proposal(
            true,
            "aes-cbc",
            Some(999),
            Some("sha1-96"),
            Some("modp-2048")
        )
        .is_err());
        // ESP without integrity is the CLI-accepted
        // shape (stored `none`).
        assert_eq!(
            ikev2_validate_proposal(false, "aes-cbc", Some(256), None, None).unwrap(),
            (12, 256, 0, 0)
        );
        // Typed identity: the modelled type wins over
        // inference; an address type rejects a
        // non-address by name.
        assert_eq!(
            setting(&["id", "local", "ip4-addr", "10.10.1.1"]).unwrap(),
            Ikev2Setting::Id {
                local: true,
                id_type: Some("ip4-addr".to_string()),
                value: "10.10.1.1".to_string()
            }
        );
        assert_eq!(
            ikev2_id_data_typed(Some("fqdn"), "10.10.1.1").unwrap(),
            (2, b"10.10.1.1".to_vec())
        );
        assert!(ikev2_id_data_typed(Some("ip4-addr"), "edge-a").is_err());
        // Errors and captures never carry the PSK.
        let err = setting(&["auth", "shared-key"]).unwrap_err();
        assert!(!err.contains("shared-secret"), "{err}");
        let redacted = redact_secrets(
            "ikev2 profile set tunnel_1 auth shared-key my secret phrase\n  auth-method shared-key-mic auth data mysecret\nipsec sa add 100 spi 1 esp crypto-alg aes-cbc-128 crypto-key deadbeef integ-alg sha1-96 integ-key cafebabe",
        );
        assert!(!redacted.contains("my secret"), "{redacted}");
        assert!(!redacted.contains("mysecret"), "{redacted}");
        assert!(!redacted.contains("deadbeef"), "{redacted}");
        assert!(!redacted.contains("cafebabe"), "{redacted}");
        assert!(redacted.contains("<redacted>"), "{redacted}");
    }

    // -- ikev2 bodies ------------------------------------------

    #[test]
    fn ikev2_bodies_match_the_api_definitions() {
        // profile_add_del: string[64] name + is_add.
        let mut expected = Vec::new();
        expected.extend(b"tunnel_3");
        expected.extend([0u8; 56]); // string[64], NUL-padded
        expected.push(1);
        assert_eq!(ikev2_profile_add_del_body("tunnel_3", true), expected);

        // set_auth: name + method + is_hex + len + data.
        let body = ikev2_profile_set_auth_body("tunnel_3", IKEV2_AUTH_SHARED_KEY, b"shared-secret");
        let mut expected = Vec::new();
        expected.extend(b"tunnel_3");
        expected.extend([0u8; 56]); // string[64], NUL-padded
        expected.extend([2, 0]);
        expected.extend(13u32.to_be_bytes());
        expected.extend(b"shared-secret");
        assert_eq!(body, expected);

        // set_local_key: string[256] key_file only.
        let body = ikev2_set_local_key_body("/var/lib/reflexion-agent/ikev2/local_key_edge-a.pem");
        assert_eq!(body.len(), 256);
        assert!(body.starts_with(b"/var/lib/reflexion-agent/ikev2/local_key_edge-a.pem\0"));

        // set_ts: name + zero indexes + local + proto +
        // ports + the default whole-IPv4 range.
        let body = ikev2_profile_set_ts_body("tunnel_3", true, None, None, None).unwrap();
        let mut expected = Vec::new();
        expected.extend(b"tunnel_3");
        expected.extend([0u8; 56]); // string[64], NUL-padded
        expected.extend(0u32.to_be_bytes());
        expected.extend(0u32.to_be_bytes());
        expected.extend([1, 0]);
        expected.extend(0u16.to_be_bytes());
        expected.extend(65535u16.to_be_bytes());
        expected.extend([0, 0, 0, 0, 0]);
        expected.extend([0u8; 12]);
        expected.extend([0, 255, 255, 255, 255]);
        expected.extend([0u8; 12]);
        assert_eq!(body, expected);

        // set_ike_transforms: name + alg + key size +
        // integ + prf (the pinned CLI's constant
        // hmac-sha2-256 = 5, F39) + dh.
        let (alg, bits) = ikev2_crypto_alg("aes-cbc-128").unwrap();
        let body = ikev2_set_ike_transforms_body(
            "tunnel_3",
            alg,
            bits,
            ikev2_integ_alg("sha1-96").unwrap(),
            ikev2_dh_group("modp2048").unwrap(),
        );
        let mut expected = Vec::new();
        expected.extend(b"tunnel_3");
        expected.extend([0u8; 56]); // string[64], NUL-padded
        expected.push(12);
        expected.extend(128u32.to_be_bytes());
        expected.extend([2, 5, 14]);
        assert_eq!(body, expected);

        // set_sa_lifetime: name + lifetime + the
        // original's jitter/handover + unlimited data.
        let body = ikev2_set_sa_lifetime_body("tunnel_3", 3600);
        let mut expected = Vec::new();
        expected.extend(b"tunnel_3");
        expected.extend([0u8; 56]); // string[64], NUL-padded
        expected.extend(3600u64.to_be_bytes());
        expected.extend(10u32.to_be_bytes());
        expected.extend(5u32.to_be_bytes());
        expected.extend(0u64.to_be_bytes());
        assert_eq!(body, expected);
    }

    // -- lan-nat (reflexion-lannat) ------------------------------

    fn pfx(text: &str) -> LanNatPrefix {
        LanNatPrefix::parse(text).unwrap()
    }

    /// The translator's example policy (edge.rs
    /// `translates_lan_nat`) as the fork's action pair:
    /// forward = (source.action, destination.action),
    /// return = (destination.match with destination.
    /// action's length, source.match with source.action's
    /// length).
    fn example_actions() -> Vec<LanNatAction> {
        vec![
            LanNatAction {
                nat_src: Some(pfx("100.64.0.0/24")),
                nat_dst: Some(pfx("10.0.1.0/24")),
            },
            LanNatAction {
                nat_src: Some(pfx("100.64.1.0/24")),
                nat_dst: Some(pfx("10.0.0.0/24")),
            },
        ]
    }

    #[test]
    fn lannat_prefix_parsing() {
        assert_eq!(
            pfx("10.0.0.0/24"),
            LanNatPrefix {
                address: [10, 0, 0, 0],
                len: 24
            }
        );
        assert_eq!(pfx("192.0.2.1").len, 32);
        assert_eq!(pfx("0.0.0.0/0").len, 0);
        assert!(LanNatPrefix::parse("10.0.0.0/33").is_err());
        assert!(LanNatPrefix::parse("10.0.0.0/x").is_err());
        assert!(LanNatPrefix::parse("2001:db8::/32").is_err());
        assert!(LanNatPrefix::parse("10.0.0/24").is_err());
    }

    #[test]
    fn lannat_bodies_match_the_api_definition() {
        // action_add_del: is_add, count, then per action
        // (has_src, prefix, has_dst, prefix); a prefix is
        // 4 octets + len.
        let body = lannat_action_add_del_body(true, &example_actions());
        let mut expected = vec![1];
        expected.extend(2u32.to_be_bytes());
        expected.extend([1, 100, 64, 0, 0, 24, 1, 10, 0, 1, 0, 24]);
        expected.extend([1, 100, 64, 1, 0, 24, 1, 10, 0, 0, 0, 24]);
        assert_eq!(body, expected);

        // The delete is the clear-all form.
        assert_eq!(
            lannat_action_add_del_body(false, &example_actions()),
            vec![0, 0, 0, 0, 0]
        );

        // An action with an absent part writes has=0 and a
        // zeroed prefix.
        let body = lannat_action_add_del_body(
            true,
            &[LanNatAction {
                nat_src: Some(pfx("100.64.0.0/24")),
                nat_dst: None,
            }],
        );
        let mut expected = vec![1];
        expected.extend(1u32.to_be_bytes());
        expected.extend([1, 100, 64, 0, 0, 24, 0, 0, 0, 0, 0, 0]);
        assert_eq!(body, expected);

        // attach: is_add, sw_if_index, total, input, then
        // per match (src prefix, dst prefix, action u32).
        let entry = LanNatMatch {
            src: pfx("10.0.0.0/24"),
            dst: pfx("100.64.1.0/24"),
            action_index: 0,
        };
        let body = lannat_attach_body(true, 2, &[entry], 1);
        let mut expected = vec![1];
        expected.extend(2u32.to_be_bytes());
        expected.extend(1u32.to_be_bytes());
        expected.extend(1u32.to_be_bytes());
        expected.extend([10, 0, 0, 0, 24, 100, 64, 1, 0, 24]);
        expected.extend(0u32.to_be_bytes());
        assert_eq!(body, expected);

        // The detach carries no list.
        let mut expected = vec![0];
        expected.extend(2u32.to_be_bytes());
        expected.extend(0u32.to_be_bytes());
        expected.extend(0u32.to_be_bytes());
        assert_eq!(lannat_attach_body(false, 2, &[entry], 0), expected);
    }

    #[test]
    fn lannat_details_parse_round_trip() {
        // action_details: id, context, action_index,
        // action.
        let mut reply = Vec::new();
        reply.extend(1234u16.to_be_bytes());
        reply.extend(9u32.to_be_bytes());
        reply.extend(1u32.to_be_bytes());
        reply.extend([1, 100, 64, 1, 0, 24, 1, 10, 0, 0, 0, 24]);
        let (index, action) = lannat_action_details_parse(&reply).unwrap();
        assert_eq!(index, 1);
        assert_eq!(action, example_actions()[1]);

        // attach_details: id, context, sw_if_index,
        // is_input, match.
        let mut reply = Vec::new();
        reply.extend(1235u16.to_be_bytes());
        reply.extend(9u32.to_be_bytes());
        reply.extend(2u32.to_be_bytes());
        reply.push(1);
        reply.extend([10, 0, 0, 0, 24, 100, 64, 1, 0, 24]);
        reply.extend(0u32.to_be_bytes());
        let (sw_if_index, is_input, entry) = lannat_attach_details_parse(&reply).unwrap();
        assert_eq!(sw_if_index, 2);
        assert!(is_input);
        assert_eq!(
            entry,
            LanNatMatch {
                src: pfx("10.0.0.0/24"),
                dst: pfx("100.64.1.0/24"),
                action_index: 0,
            }
        );

        // Truncated replies are errors, not panics.
        assert!(lannat_action_details_parse(&reply[..8]).is_err());
        assert!(lannat_attach_details_parse(&[]).is_err());
    }

    #[test]
    fn af_packet_details_parse_matches_the_api_definition() {
        // af_packet_details (ED-18a step 2): id,
        // context, sw_if_index, host_if_name as a
        // fixed 64-byte NUL-padded string.
        let mut reply = Vec::new();
        reply.extend(4242u16.to_be_bytes());
        reply.extend(9u32.to_be_bytes());
        reply.extend(7u32.to_be_bytes());
        let mut name = b"enp1s0".to_vec();
        name.resize(64, 0);
        reply.extend(name);
        assert_eq!(
            af_packet_details_parse(&reply).unwrap(),
            AfPacketInterface {
                sw_if_index: 7,
                host_if_name: "enp1s0".to_string(),
            }
        );
        // A name filling the whole field (no NUL) still
        // parses; a truncated reply is an error.
        let mut reply = Vec::new();
        reply.extend(4242u16.to_be_bytes());
        reply.extend(9u32.to_be_bytes());
        reply.extend(8u32.to_be_bytes());
        reply.extend([b'x'; 64]);
        assert_eq!(
            af_packet_details_parse(&reply).unwrap().host_if_name,
            "x".repeat(64)
        );
        assert!(af_packet_details_parse(&reply[..20]).is_err());
        assert!(af_packet_details_parse(&[]).is_err());
    }

    #[test]
    fn ikev2_profile_details_name_parse_reads_only_the_name() {
        // ikev2_profile_details (F42): id, context, then
        // the profile struct whose first field is
        // string[64] name; the auth data (PSK) later in
        // the row is never read.
        let mut reply = Vec::new();
        reply.extend(276u16.to_be_bytes());
        reply.extend(77u32.to_be_bytes());
        let mut name = b"tunnel_1".to_vec();
        name.resize(64, 0);
        reply.extend(name);
        reply.extend(b"trailing-auth-bytes-never-read");
        assert_eq!(
            ikev2_profile_details_name_parse(&reply).unwrap(),
            "tunnel_1"
        );
        assert!(ikev2_profile_details_name_parse(&reply[..20]).is_err());
        assert!(ikev2_profile_details_name_parse(&[]).is_err());
    }

    // -- qos --------------------------------------------------

    #[test]
    fn policer_bodies_match_the_api_definition() {
        // The translator's example policy on a 100 Mbps
        // interface (the default rate): interface
        // policer cir 100_000 kbps, burst = 100 ms of
        // 12_500_000 B/s = 1_250_000.
        let config = qos_interface_policer_config(100_000);
        assert_eq!(config.cir_kbps, 100_000);
        assert_eq!(config.cb, 1_250_000);
        assert_eq!(config.policer_type, POLICER_TYPE_1R2C);
        let body = policer_add_del_body(true, "reflexion-qos-ge0", &config);
        let mut expected = vec![1u8];
        expected.extend(b"reflexion-qos-ge0");
        expected.extend([0u8; 47]); // string[64], NUL-padded
        expected.extend(100_000u32.to_be_bytes()); // cir
        expected.extend(0u32.to_be_bytes()); // eir
        expected.extend(1_250_000u64.to_be_bytes()); // cb
        expected.extend(0u64.to_be_bytes()); // eb
        expected.extend([0, 0, POLICER_TYPE_1R2C, 0]); // kbps, closest, type, color-blind
        expected.extend([POLICER_ACTION_TRANSMIT, 0]); // conform
        expected.extend([POLICER_ACTION_DROP, 0]); // exceed
        expected.extend([POLICER_ACTION_DROP, 0]); // violate
        assert_eq!(body, expected);

        // Classification policer: cir = 50% and eir =
        // 70% of 100_000 kbps, bursts at 100 ms of each
        // byte rate, all actions transmit.
        let config = qos_classification_policer_config(100_000, 50, 70);
        assert_eq!(config.cir_kbps, 50_000);
        assert_eq!(config.eir_kbps, 70_000);
        assert_eq!(config.cb, 625_000);
        assert_eq!(config.eb, 875_000);
        assert_eq!(config.policer_type, POLICER_TYPE_2R3C_RFC2698);
        let body = policer_add_del_body(true, "reflexion-qos-clfr-ge0", &config);
        let mut expected = vec![1u8];
        expected.extend(b"reflexion-qos-clfr-ge0");
        expected.extend([0u8; 42]); // string[64], NUL-padded
        expected.extend(50_000u32.to_be_bytes());
        expected.extend(70_000u32.to_be_bytes());
        expected.extend(625_000u64.to_be_bytes());
        expected.extend(875_000u64.to_be_bytes());
        expected.extend([0, 0, POLICER_TYPE_2R3C_RFC2698, 0]);
        expected.extend([POLICER_ACTION_TRANSMIT, 0]);
        expected.extend([POLICER_ACTION_TRANSMIT, 0]);
        expected.extend([POLICER_ACTION_TRANSMIT, 0]);
        assert_eq!(body, expected);

        // F28 shape clamps: a zero RX bandwidth still
        // creates the interface policer (cir 0 is -7),
        // and the classification policer clamps zero or
        // inverted percents into the 2R3C shape VPP
        // accepts (all rates nonzero, eir >= cir).
        assert_eq!(qos_interface_policer_config(0).cir_kbps, 1);
        let inverted = qos_classification_policer_config(100_000, 70, 50);
        assert_eq!(inverted.cir_kbps, 70_000);
        assert_eq!(inverted.eir_kbps, 70_000);
        let zero = qos_classification_policer_config(100_000, 0, 0);
        assert_eq!(zero.cir_kbps, 1);
        assert_eq!(zero.eir_kbps, 1);
        assert!(zero.cb > 0 && zero.eb > 0);

        // The burst floor: a 1 Mbps classification rate
        // bursts at the 128*2048 floor, not 100 ms.
        assert_eq!(policer_burst_size(125_000), 262_144);
        assert_eq!(policer_burst_size(12_500_000), 1_250_000);

        // policer_input: name, index, apply.
        let body = policer_input_body("reflexion-qos-ge0", 7, true);
        let mut expected = Vec::new();
        expected.extend(b"reflexion-qos-ge0");
        expected.extend([0u8; 47]); // string[64], NUL-padded
        expected.extend(7u32.to_be_bytes());
        expected.push(1);
        assert_eq!(body, expected);
    }

    #[test]
    fn qos_map_and_mark_bodies_match_the_api_definition() {
        let mut rows = [0u8; 1024];
        rows[3 * 256 + 8] = 46; // slot 8 -> EF
        let body = qos_egress_map_update_body(3, &rows);
        assert_eq!(body.len(), 4 + 1024);
        assert_eq!(&body[..4], &3u32.to_be_bytes());
        assert_eq!(body[4 + 3 * 256 + 8], 46);
        assert_eq!(qos_egress_map_delete_body(3), 3u32.to_be_bytes().to_vec());
        // mark: enable, sw_if_index 7, map 3, output IP.
        assert_eq!(
            qos_mark_enable_disable_body(true, 7, 3, QOS_SOURCE_IP),
            vec![1, 0, 0, 0, 7, 0, 0, 0, 3, QOS_SOURCE_IP]
        );
    }

    #[test]
    fn qos_egress_map_rows_follow_the_original_construction() {
        // The translator's example traffic map, with
        // the realtime queue rewriting to EF and the
        // best-effort queue to CS1.
        let traffic_map = vec![
            (
                "default".to_string(),
                "low".to_string(),
                "bestEffortQueue".to_string(),
            ),
            (
                "default".to_string(),
                "medium".to_string(),
                "standardSelectQueue".to_string(),
            ),
            (
                "default".to_string(),
                "high".to_string(),
                "primeSelectQueue".to_string(),
            ),
            (
                "telephony".to_string(),
                "low".to_string(),
                "bestEffortQueue".to_string(),
            ),
            (
                "telephony".to_string(),
                "medium".to_string(),
                "standardSelectQueue".to_string(),
            ),
            (
                "telephony".to_string(),
                "high".to_string(),
                "realtimeQueue".to_string(),
            ),
        ];
        let queue_dscp = vec![
            ("realtimeQueue".to_string(), "EF".to_string()),
            ("bestEffortQueue".to_string(), "CS1".to_string()),
        ];
        let rows = qos_egress_map_rows(&traffic_map, &queue_dscp).unwrap();
        // Rows 0..2 stay zero; row 3 carries the map.
        assert!(rows[..3 * 256].iter().all(|byte| *byte == 0));
        let row = &rows[3 * 256..];
        // telephony (0): low -> bestEffort CS1=8,
        // medium -> standardSelect (no rewrite -> CS0),
        // high -> realtime EF=46, slot 3 -> low.
        assert_eq!(row[0], 8);
        assert_eq!(row[1], 0);
        assert_eq!(row[2], 46);
        assert_eq!(row[3], 8);
        // default (10): slots 40..43.
        assert_eq!(row[42], 0); // high -> primeSelect, no rewrite
        assert_eq!(row[40], 8); // low -> bestEffort
                                // Classes above the highest in use (11..15)
                                // fall back to default (10): slot for class 12,
                                // low = 48 -> bestEffort CS1.
        assert_eq!(row[48], 8);
        // No traffic map at all: every slot is the
        // default queue's DSCP (CS0 here).
        let rows = qos_egress_map_rows(&[], &[]).unwrap();
        assert!(rows.iter().all(|byte| *byte == 0));
        // Unknown vocabulary is an error, never a guess.
        assert!(qos_egress_map_rows(
            &[("bogus".into(), "low".into(), "bestEffortQueue".into())],
            &[]
        )
        .is_err());
        assert!(qos_egress_map_rows(&[], &[("realtimeQueue".into(), "XX".into())]).is_err());
    }

    // -- application identification (ED-11) --------------------

    #[test]
    fn classify_table_body_matches_the_api_definition() {
        let mut mask = [0u8; 32];
        mask[7] = 0xff;
        mask[14..18].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
        let body = classify_add_del_table_body(true, u32::MAX, 7, 1, &mask);
        let mut expected = vec![
            1, 0, // is_add, del_chain
            0xff, 0xff, 0xff, 0xff, // table_index (~0: create)
            0, 0, 0, 2, // nbuckets
            0, 4, 0, 0, // memory_size 262144
            0, 0, 0, 1, // skip_n_vectors (F34)
            0, 0, 0, 2, // match_n_vectors
            0, 0, 0, 7, // next_table_index
            0xff, 0xff, 0xff, 0xff, // miss_next_index
            0,    // current_data_flag
            0, 0, // current_data_offset
            0, 0, 0, 32, // mask_len
        ];
        expected.extend_from_slice(&mask);
        assert_eq!(body, expected);
        // The AF-XDP window (F36 mechanism 2) differs
        // only in skip_n_vectors: 17 vectors reach the
        // packet 256 bytes past `b->data`.
        let body = classify_add_del_table_body(true, u32::MAX, 7, 17, &mask);
        let mut expected17 = expected.clone();
        expected17[14..18].copy_from_slice(&17u32.to_be_bytes());
        assert_eq!(body, expected17);
        assert_eq!(CLASSIFY_SKIP_VECTORS, [1, 17]);
    }

    #[test]
    fn classify_session_body_matches_the_api_definition() {
        let mut match_bytes = [0u8; 32];
        match_bytes[7] = 6;
        match_bytes[14..18].copy_from_slice(&[8, 8, 8, 8]);
        let body = classify_add_del_session_body(true, 3, 5, 1, &match_bytes);
        let mut expected = vec![
            1, // is_add
            0, 0, 0, 3, // table_index
            0, 0, 0, 5, // hit_next_index (the policer index)
            0xff, 0xff, 0xff, 0xff, // opaque_index
            0, 0, 0, 0, // advance
            0, // action NONE
            0, 0, 0, 0, // metadata
            0, 0, 0, 48, // match_len: skipped vector + window (F34)
        ];
        expected.extend_from_slice(&[0u8; 16]);
        expected.extend_from_slice(&match_bytes);
        assert_eq!(body, expected);
        // The AF-XDP window's session spans the 17
        // skipped vectors: match_len 304, 272 zero
        // bytes, then the same 32-byte window
        // (probe-accepted on the pinned 27.02).
        let body = classify_add_del_session_body(true, 3, 5, 17, &match_bytes);
        assert_eq!(body.len(), 26 + 304);
        assert_eq!(&body[22..26], &304u32.to_be_bytes());
        assert!(body[26..26 + 272].iter().all(|byte| *byte == 0));
        assert_eq!(&body[26 + 272..], &match_bytes);
    }

    #[test]
    fn policer_classify_set_interface_body_matches_the_api_definition() {
        assert_eq!(
            policer_classify_set_interface_body(9, 4, true),
            vec![
                0, 0, 0, 9, // sw_if_index
                0, 0, 0, 4, // ip4_table_index
                0xff, 0xff, 0xff, 0xff, // ip6 (skip)
                0xff, 0xff, 0xff, 0xff, // l2 (skip)
                1,    // is_add
            ]
        );
    }

    #[test]
    fn appid_policer_configs_transmit_and_drop_by_importance() {
        let marker = appid_marker_policer_config();
        assert_eq!(marker.policer_type, POLICER_TYPE_1R2C);
        // F28: a 1R2C policer must carry eir = eb = 0;
        // the pinned VPP rejects any nonzero value -7.
        assert_eq!(marker.eir_kbps, 0);
        assert_eq!(marker.eb, 0);
        assert_eq!(marker.cir_kbps, APPID_MARKER_CIR_KBPS);
        assert_eq!(marker.cb, 125_000_000);
        // F41: no policer action marks — the
        // reflexion-dscp-mark node writes the DSCP at
        // the packet's current data, where the
        // policer's b->data-anchored write cannot
        // reach AF-XDP packets.
        assert_eq!(marker.conform, POLICER_ACTION_TRANSMIT);
        assert_eq!(marker.exceed, POLICER_ACTION_TRANSMIT);
        assert_eq!(marker.violate, POLICER_ACTION_TRANSMIT);
        assert_eq!(marker.conform_dscp, 0);
        let body = policer_add_del_body(true, "reflexion-appid-mark-0-2", &marker);
        let tail = &body[body.len() - 6..];
        assert_eq!(tail, &[1, 0, 1, 0, 1, 0]);
        // Low importance at 65% of 200 Mbps: over-rate
        // drops; high importance never drops.
        let low = appid_threshold_policer_config(200_000, 65, false);
        assert_eq!(low.cir_kbps, 130_000);
        assert_eq!(low.eir_kbps, 0);
        assert_eq!(low.eb, 0);
        assert_eq!(low.exceed, POLICER_ACTION_DROP);
        let high = appid_threshold_policer_config(200_000, 100, true);
        assert_eq!(high.conform, POLICER_ACTION_TRANSMIT);
        assert_eq!(high.exceed, POLICER_ACTION_TRANSMIT);
    }

    #[test]
    fn dscp_mark_bodies_match_the_api_definition() {
        // F41: the mark rules the agent programs into
        // the reflexion-dscp-mark node.
        let rules = [
            DscpMarkRule {
                dst_form: true,
                prefix: LanNatPrefix::parse("192.168.60.0/24").unwrap(),
                proto: Some(6),
                ports: Some((5201, 5201)),
                dscp: 46,
            },
            DscpMarkRule {
                dst_form: false,
                prefix: LanNatPrefix::parse("10.0.0.0/8").unwrap(),
                proto: None,
                ports: None,
                dscp: 10,
            },
        ];
        let body = dscp_mark_set_body(true, 7, &rules);
        let mut expected = vec![1, 0, 0, 0, 7, 0, 0, 0, 2];
        expected.extend([1, 192, 168, 60, 0, 24, 6, 1, 0x14, 0x51, 0x14, 0x51, 46]);
        expected.extend([0, 10, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 10]);
        assert_eq!(body, expected);
        // The clear form carries no rules.
        assert_eq!(
            dscp_mark_set_body(false, 7, &rules),
            vec![0, 0, 0, 0, 7, 0, 0, 0, 0]
        );
        // A details row round-trips.
        let mut row = vec![0, 0x42, 0, 0, 0, 1, 0, 0, 0, 7];
        row.extend_from_slice(&body[9..22]);
        assert_eq!(dscp_mark_details_parse(&row).unwrap(), (7, rules[0]));
    }

    #[test]
    fn local_control_bodies_match_the_api_definition() {
        // F46: `{bool is_add, u32 sw_if_index}`.
        assert_eq!(local_control_set_body(true, 7), vec![1, 0, 0, 0, 7]);
        assert_eq!(local_control_set_body(false, 7), vec![0, 0, 0, 0, 7]);
        // A details row: id, context, sw_if_index.
        let row = vec![0, 0x42, 0, 0, 0, 1, 0, 0, 0, 7];
        assert_eq!(local_control_details_parse(&row).unwrap(), 7);
    }

    #[test]
    fn port_ranges_decompose_into_dyadic_blocks() {
        assert_eq!(port_mask_blocks(53, 53), vec![(53, 0xffff)]);
        assert_eq!(port_mask_blocks(0, 65_535), vec![(0, 0)]);
        assert_eq!(
            port_mask_blocks(8000, 8010),
            vec![(8000, 0xfff8), (8008, 0xfffe), (8010, 0xffff)]
        );
        // Every port in a random range is covered by
        // exactly one block.
        for port in 1024..=2047 {
            let blocks = port_mask_blocks(1024, 2047);
            assert_eq!(
                blocks
                    .iter()
                    .filter(|(value, mask)| port & mask == *value)
                    .count(),
                1,
                "port {port}"
            );
        }
    }

    #[test]
    fn appid_session_matches_lay_out_the_header_fields() {
        // Destination form: TCP, 8.8.8.8/32, port 53.
        let sessions = appid_session_matches("8.8.8.8/32", Some(6), Some((53, 53)), true).unwrap();
        assert_eq!(sessions.len(), 1);
        let (mask, matched) = sessions[0];
        // F34: the window starts 16 bytes into the
        // packet, so the protocol byte is at 7, the
        // destination address at 14 and the destination
        // port at 20 (the canonical `l3 ip4` offsets,
        // probe-measured on the pinned 27.02).
        assert_eq!(mask[7], 0xff);
        assert_eq!(matched[7], 6);
        assert_eq!(&mask[14..18], &[0xff, 0xff, 0xff, 0xff]);
        assert_eq!(&matched[14..18], &[8, 8, 8, 8]);
        assert_eq!(&mask[20..22], &[0xff, 0xff]);
        assert_eq!(&matched[20..22], &[0, 53]);
        // Source form: the address moves to offset 10
        // and the ports to the source-port field at 18;
        // a /24 prefix masks the last byte away.
        let sessions =
            appid_session_matches("10.0.0.0/24", Some(17), Some((8000, 8007)), false).unwrap();
        assert_eq!(sessions.len(), 1);
        let (mask, matched) = sessions[0];
        assert_eq!(&mask[10..14], &[0xff, 0xff, 0xff, 0]);
        assert_eq!(&matched[10..14], &[10, 0, 0, 0]);
        assert_eq!(&mask[18..20], &[0xff, 0xf8]);
        assert_eq!(&matched[18..20], &[0x1f, 0x40]);
        // The tranche-9 rule shape (192.168.60.0/24,
        // TCP, port 5201) in both forms, byte for byte
        // as probe-verified against the pinned 27.02:
        // these masks hit and mark EF, where the
        // pre-F34 layout (skip 0, IPv4-header offsets)
        // never matched (F34).
        let (mask, matched) =
            appid_session_matches("192.168.60.0/24", Some(6), Some((5201, 5201)), true).unwrap()[0];
        assert_eq!(
            mask,
            [
                0, 0, 0, 0, 0, 0, 0, 0xff, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0, 0, 0, 0xff, 0xff,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(&matched[14..18], &[192, 168, 60, 0]);
        assert_eq!(&matched[20..22], &[0x14, 0x51]);
        let (mask, matched) =
            appid_session_matches("192.168.60.0/24", Some(6), Some((5201, 5201)), false).unwrap()
                [0];
        assert_eq!(&mask[10..14], &[0xff, 0xff, 0xff, 0]);
        assert_eq!(&matched[10..14], &[192, 168, 60, 0]);
        assert_eq!(&mask[18..20], &[0xff, 0xff]);
        assert_eq!(&matched[18..20], &[0x14, 0x51]);
        // No protocol / ports: only the address is
        // constrained.
        let sessions = appid_session_matches("0.0.0.0/0", None, None, true).unwrap();
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].0.iter().all(|byte| *byte == 0));
        // Bad shapes are errors, never guesses.
        assert!(appid_session_matches("10.0.0.0/33", None, None, true).is_err());
        assert!(appid_session_matches("example.com/24", None, None, true).is_err());
        assert!(appid_session_matches("10.0.0.0", None, None, true).is_err());
    }

    // -- helpers ------------------------------------------------

    #[test]
    fn host_port_splitting() {
        assert_eq!(
            split_host_port("203.0.113.2:8080").unwrap(),
            ("203.0.113.2".to_string(), Some(8080))
        );
        assert_eq!(
            split_host_port("203.0.113.2").unwrap(),
            ("203.0.113.2".to_string(), None)
        );
        assert_eq!(
            split_host_port("2001:db8::1").unwrap(),
            ("2001:db8::1".to_string(), None)
        );
    }
}
