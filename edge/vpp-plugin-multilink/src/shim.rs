// SPDX-License-Identifier: AGPL-3.0-or-later
//! Safe wrappers over the C shim (`src/shim.c`), which
//! bridges the VPP pieces the `vpp-plugin` crate's bindings
//! do not cover: the ACL plugin's exported methods, the
//! per-family FIB lookups for the default-route gate,
//! interface state, and the per-link forwarding DPOs
//! (design sections 3 and 4).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::raw::c_int;

use vpp_plugin::bindings::vlib_buffer_t;

/// The ACL action a matched rule carries (the ACL plugin's
/// `is_permit` encoding).
pub const ACL_ACTION_PERMIT: u32 = 1;

/// One programmed link's forwarding DPO: only the shim-side
/// handle. The DPO index / next-node pair is deliberately
/// not cached here (F52): the shim registers the link as a
/// FIB child of its path list and a back-walk swaps the
/// contribution when the next hop's resolution changes
/// (neighbour completing after link add, interface coming
/// up later), so any pair copied out at add time goes stale
/// and blackholes steered traffic. The data path reads the
/// current pair through [`link_dpo_current`] per packet,
/// under the plugin state lock.
#[derive(Clone, Copy, Debug)]
pub struct LinkDpo {
    /// Shim-side handle for the getter and for release at
    /// link delete.
    pub handle: u32,
}

unsafe extern "C" {
    fn fwabf_acl_init() -> c_int;
    fn fwabf_acl_get_context(policy_id: u32, lc_index: *mut u32) -> c_int;
    fn fwabf_acl_put_context(lc_index: u32);
    fn fwabf_acl_set_vec(lc_index: u32, acl_index: u32) -> c_int;
    fn fwabf_acl_match(
        lc_index: u32,
        b: *mut vlib_buffer_t,
        is_ip6: c_int,
        action: *mut u32,
    ) -> c_int;
    fn fwabf_fib_lookup(
        rx_sw_if_index: u32,
        dst: *const u8,
        is_default: *mut c_int,
        egress: *mut u32,
    ) -> c_int;
    fn fwabf_fib6_lookup(
        rx_sw_if_index: u32,
        dst: *const u8,
        is_default: *mut c_int,
        egress: *mut u32,
    ) -> c_int;
    fn fwabf_if_state(sw_if_index: u32, admin_up: *mut c_int, link_up: *mut c_int);
    fn fwabf_link_dpo_add(
        nh: *const u8,
        is_ip6: c_int,
        sw_if_index: u32,
        handle: *mut u32,
    ) -> c_int;
    fn fwabf_link_dpo_get(handle: u32, dpo_index: *mut u32, next_node: *mut u16) -> c_int;
    fn fwabf_link_dpo_del(handle: u32);
    fn fwabf_buffer_set_adj(b: *mut vlib_buffer_t, dpo_index: u32);
}

/// Initialises the ACL plugin method table and registers
/// this plugin as an ACL user module. Cheap to retry: once
/// it has succeeded it is a no-op. False while the ACL
/// plugin is unavailable.
pub fn acl_init() -> bool {
    // SAFETY: the shim keeps its own one-shot state and the
    // call is safe from any thread.
    unsafe { fwabf_acl_init() == 0 }
}

/// Allocates an ACL lookup context for a policy.
pub fn acl_get_context(policy_id: u32) -> Option<u32> {
    let mut lc = 0u32;
    // SAFETY: lc is a valid out-pointer.
    let rv = unsafe { fwabf_acl_get_context(policy_id, &mut lc) };
    if rv == 0 { Some(lc) } else { None }
}

/// Releases a policy's ACL lookup context.
pub fn acl_put_context(lc_index: u32) {
    // SAFETY: lc_index came from acl_get_context.
    unsafe { fwabf_acl_put_context(lc_index) }
}

/// Points a context's ACL vector at a single ACL.
pub fn acl_set_vec(lc_index: u32, acl_index: u32) -> bool {
    // SAFETY: lc_index came from acl_get_context.
    unsafe { fwabf_acl_set_vec(lc_index, acl_index) == 0 }
}

/// Matches one packet against a context's ACLs, returning
/// the matched rule's action (0 deny, 1 permit, 2 reflect),
/// or `None` when no rule matched. `is_ip6` selects the
/// family's 5-tuple extraction; the ACL's rules of the
/// other family simply never match.
///
/// # Safety
///
/// `b` must be a valid buffer whose current data points at
/// the IP header of the family `is_ip6` names (true on the
/// ip4-unicast and ip6-unicast feature arcs).
pub unsafe fn acl_match(lc_index: u32, b: *mut vlib_buffer_t, is_ip6: bool) -> Option<u32> {
    let mut action = 0u32;
    // SAFETY: the caller guarantees the buffer precondition;
    // action is a valid out-pointer.
    let rv = unsafe { fwabf_acl_match(lc_index, b, c_int::from(is_ip6), &mut action) };
    if rv == 1 { Some(action) } else { None }
}

/// The node's own IPv4 FIB lookup of a destination (design
/// section 3 step 2): whether the best match is the default
/// route, and the interface the route's forwarding chain
/// egresses through, when it ends in an adjacency. `None`
/// when the table has no entry at all.
pub fn fib_lookup(rx_sw_if_index: u32, dst: Ipv4Addr) -> Option<(bool, Option<u32>)> {
    let mut is_default: c_int = 0;
    let mut egress: u32 = u32::MAX;
    // SAFETY: both out-pointers are valid; dst points at the
    // address bytes in network order, as the shim expects.
    let rv = unsafe {
        fwabf_fib_lookup(
            rx_sw_if_index,
            dst.octets().as_ptr(),
            &mut is_default,
            &mut egress,
        )
    };
    if rv != 0 {
        return None;
    }
    Some((
        is_default != 0,
        if egress == u32::MAX {
            None
        } else {
            Some(egress)
        },
    ))
}

/// The IPv6 twin of [`fib_lookup`], over the IPv6 FIB.
pub fn fib_lookup6(rx_sw_if_index: u32, dst: Ipv6Addr) -> Option<(bool, Option<u32>)> {
    let mut is_default: c_int = 0;
    let mut egress: u32 = u32::MAX;
    // SAFETY: both out-pointers are valid; dst points at the
    // address bytes in network order, as the shim expects.
    let rv = unsafe {
        fwabf_fib6_lookup(
            rx_sw_if_index,
            dst.octets().as_ptr(),
            &mut is_default,
            &mut egress,
        )
    };
    if rv != 0 {
        return None;
    }
    Some((
        is_default != 0,
        if egress == u32::MAX {
            None
        } else {
            Some(egress)
        },
    ))
}

/// An interface's (admin_up, link_up) state, the live values
/// behind ml-core's usable check.
pub fn if_state(sw_if_index: u32) -> (bool, bool) {
    let mut admin_up: c_int = 0;
    let mut link_up: c_int = 0;
    // SAFETY: both out-pointers are valid.
    unsafe { fwabf_if_state(sw_if_index, &mut admin_up, &mut link_up) };
    (admin_up != 0, link_up != 0)
}

/// Builds the forwarding DPO for one link (a shared path
/// list over the next-hop/interface adjacency, its
/// load-balance DPO stacked from the `reflexion-fwabf`
/// node). The next hop's family selects the path protocol
/// and forwarding chain, so an IPv6 link's DPO is an ip6
/// load-balance. The shim registers the link as a FIB child
/// of the path list, so the contribution is refreshed by
/// back-walk when the resolution changes (F52); read the
/// current pair with [`link_dpo_current`], never cache it.
/// Control plane only (CLI/API handlers).
pub fn link_dpo_add(next_hop: IpAddr, sw_if_index: u32) -> Option<LinkDpo> {
    let mut handle = 0u32;
    let bytes4;
    let bytes6;
    let octets: &[u8] = match &next_hop {
        IpAddr::V4(a) => {
            bytes4 = a.octets();
            &bytes4
        }
        IpAddr::V6(a) => {
            bytes6 = a.octets();
            &bytes6
        }
    };
    // SAFETY: the out-pointer is valid; the address bytes
    // are in network order, as the shim expects, and the
    // shim reads 4 or 16 of them per the family flag.
    let rv = unsafe {
        fwabf_link_dpo_add(
            octets.as_ptr(),
            c_int::from(next_hop.is_ipv6()),
            sw_if_index,
            &mut handle,
        )
    };
    if rv == 0 {
        Some(LinkDpo { handle })
    } else {
        None
    }
}

/// The link's current (DPO index, next-node slot) pair, as
/// last contributed by the shim - at link add, or by the
/// most recent FIB back-walk after a resolution change
/// (F52). `None` when the handle names no live link. The
/// caller holds the plugin state lock (the data path does,
/// for the whole frame), as it does for link add/delete.
pub fn link_dpo_current(dpo: &LinkDpo) -> Option<(u32, u16)> {
    let mut dpo_index = 0u32;
    let mut next_node = 0u16;
    // SAFETY: both out-pointers are valid; the handle came
    // from link_dpo_add.
    let rv = unsafe { fwabf_link_dpo_get(dpo.handle, &mut dpo_index, &mut next_node) };
    if rv == 0 {
        Some((dpo_index, next_node))
    } else {
        None
    }
}

/// Releases a link's forwarding DPO.
pub fn link_dpo_del(dpo: &LinkDpo) {
    // SAFETY: the handle came from link_dpo_add and is
    // released at most once (the caller owns the map entry).
    unsafe { fwabf_link_dpo_del(dpo.handle) }
}

/// Stamps a DPO index into a buffer's
/// `ip.adj_index[VLIB_TX]`, the ABF hand-off the
/// load-balance/adjacency nodes read.
///
/// # Safety
///
/// `b` must be a valid buffer owned by the calling node.
pub unsafe fn buffer_set_adj(b: *mut vlib_buffer_t, dpo_index: u32) {
    // SAFETY: the caller guarantees the buffer precondition.
    unsafe { fwabf_buffer_set_adj(b, dpo_index) }
}
