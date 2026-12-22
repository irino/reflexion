// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `reflexion-fwabf` packet path (D3): design section 3
//! wired to `ml-core`.
//!
//! This is the crate's generic feature-node walker with one
//! change: a buffer's next can be an arbitrary slot of this
//! node's next-node table, because enforcing a label means
//! enqueueing to the slot `dpo_stack_from_node` created for
//! the link's DPO - not one of the statically declared next
//! nodes. That slot (and the DPO index stamped into the
//! buffer) is read from the shim per packet, never cached:
//! the link is a FIB child of its path list and a back-walk
//! swaps the contribution when the next hop's resolution
//! changes after link add (F52). Per buffer:
//!
//! 1. The policies attached to the receive interface are
//!    tried in attach-priority order. A policy with an
//!    `acl_index` is matched through the ACL plugin (via the
//!    shim); a policy without one matches every packet. The
//!    first matching policy decides; no match at all passes
//!    the packet to the next feature, uncounted.
//! 2. For the matching policy, the node's own FIB lookup of
//!    the destination feeds `ml-core`'s default-route gate.
//! 3. `Engine::decide` applies the policy (counters included,
//!    in ml-core). `Forward` stamps the link's DPO index
//!    into the buffer and enqueues to the DPO's slot;
//!    `ByDestination` continues the feature arc; `Drop` sets
//!    the buffer error and enqueues to the drop node.
//!
//! Interface admin/link state is refreshed from VPP into
//! the engine for the involved link interfaces before the
//! decisions, so the engine's usable check and the quality
//! machinery (fed by the `fwabf quality` handlers) see live
//! values. The plugin state lock is taken once per frame -
//! see state.rs for why that is the D3 locking model.
//!
//! The node serves both unicast arcs (the ML-02 IPv6
//! extension): the packet's family is read from the IP
//! version nibble of the header at the buffer's current
//! data, and everything downstream - the attached-policy
//! set, the ACL match's 5-tuple family, the FIB lookup,
//! the via-label and the counters - is that family's.

use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use arrayvec::ArrayVec;
use ml_core::{Decision, Family, FibInfo, LabelId, Policy};

use vpp_plugin::vlib::node::{FRAME_SIZE, FrameRef, NextNodes, NodeRuntimeRef};
use vpp_plugin::vlib::{BufferRef, MainRef};

use crate::state::{PluginState, with_state};
use crate::{FwabfErrorCounter, FwabfNextNode, FwabfNode, shim};

/// Where a processed buffer goes next.
enum Next {
    /// Continue the feature arc (the packet is not the
    /// node's to steer: no policy matched, or the decision
    /// was by-destination).
    Feature,
    /// A concrete slot of this node's next-node table (a
    /// link DPO's slot, or the drop node).
    Raw(u16),
}

/// Runs one frame through the node. Called from
/// `FwabfNode`'s `Node::function`.
///
/// # Safety
///
/// The generic walker's preconditions: the frame carries
/// valid buffer indices, and the node is invoked from the
/// ip4-unicast or ip6-unicast feature arc (so buffers carry
/// feature config indices and their current data points at
/// the IP header of the arc's family).
pub unsafe fn run(
    vm: &mut MainRef,
    node: &mut NodeRuntimeRef<FwabfNode>,
    frame: &mut FrameRef<FwabfNode>,
) -> u16 {
    // SAFETY: the caller (the node's function) upholds the
    // frame preconditions documented above; every buffer in
    // the frame is assigned a next before the enqueue.
    unsafe {
        let mut nexts: [MaybeUninit<u16>; FRAME_SIZE] = [MaybeUninit::uninit(); FRAME_SIZE];
        let mut b = ArrayVec::new();
        let from = frame.get_buffers::<FRAME_SIZE>(vm, &mut b);

        with_state(|s| {
            for (i, b0) in b.iter_mut().enumerate() {
                let next = process_buffer(s, node, b0);
                let next = match next {
                    Next::Feature => b0.vnet_feature_next().0 as u16,
                    Next::Raw(slot) => slot,
                };
                nexts.get_unchecked_mut(i).write(next);
            }
        });

        let initialized_nexts = nexts.get_unchecked(..b.len()).assume_init_ref();
        vm.buffer_enqueue_to_next(node, from, initialized_nexts);

        frame.vector().len() as u16
    }
}

/// Decides one buffer (design section 3 steps 1-5). The
/// counters live in ml-core: `decide` counts matched /
/// applied / dropped / fallback and the label hits/misses;
/// packets no policy matches are counted nowhere.
fn process_buffer(
    s: &mut PluginState,
    node: &mut NodeRuntimeRef<FwabfNode>,
    b0: &mut BufferRef<()>,
) -> Next {
    let rx_if: u32 = b0.vnet_buffer().rx_sw_if_index().into();
    // The packet's family: the version nibble of the IP
    // header at the buffer's current data. The node serves
    // both unicast arcs, and each arc guarantees its own
    // family's header here.
    // SAFETY: the arc guarantees at least an IP header at
    // the current data; one byte is read.
    let family = if unsafe { *b0.current_ptr_mut() } >> 4 == 6 {
        Family::V6
    } else {
        Family::V4
    };
    let policies = s.engine.attached_policies(rx_if, family);
    if policies.is_empty() {
        return Next::Feature;
    }
    refresh_if_states(s, &policies);

    // The destination address: at offset 16 (4 bytes) in an
    // IPv4 header, offset 24 (16 bytes) in an IPv6 header.
    // SAFETY: the arc guarantees the family's full header
    // at the current data; at most 40 bytes are read.
    let dst: IpAddr = unsafe {
        match family {
            Family::V4 => {
                let mut dst = [0u8; 4];
                std::ptr::copy_nonoverlapping(b0.current_ptr_mut().add(16), dst.as_mut_ptr(), 4);
                IpAddr::V4(Ipv4Addr::from(dst))
            }
            Family::V6 => {
                let mut dst = [0u8; 16];
                std::ptr::copy_nonoverlapping(b0.current_ptr_mut().add(24), dst.as_mut_ptr(), 16);
                IpAddr::V6(Ipv6Addr::from(dst))
            }
        }
    };

    for policy_id in policies {
        let Some(acl_index) = s.engine.policy(policy_id).map(|p| p.acl_index) else {
            continue;
        };
        let matched = match acl_index {
            None => true,
            Some(_) => acl_matches(s, policy_id, b0, family),
        };
        if !matched {
            continue;
        }

        let fib_result = match dst {
            IpAddr::V4(dst4) => shim::fib_lookup(rx_if, dst4),
            IpAddr::V6(dst6) => shim::fib_lookup6(rx_if, dst6),
        };
        let (is_default_route, egress) = fib_result.unwrap_or((false, None));
        let via_label = egress.and_then(|e| via_label(s, policy_id, e, family));
        let fib = FibInfo {
            family,
            is_default_route,
            via_label,
        };
        let decision = s.engine.decide(policy_id, fib, &mut s.rng);
        return match decision {
            Decision::Forward { link, .. } => {
                let l = s.engine.links()[link].clone();
                // The current pair from the shim, under the
                // state lock this frame already holds: a
                // back-walk may have swapped the contribution
                // since the link was added (F52), so nothing
                // here may cache it across packets.
                match s
                    .link_dpos
                    .get(&(l.labels, l.next_hop, l.if_index))
                    .and_then(shim::link_dpo_current)
                {
                    Some((dpo_index, next_node)) => {
                        // SAFETY: b0 is a valid buffer owned
                        // by this node for the frame's
                        // duration.
                        unsafe { shim::buffer_set_adj(b0.as_ptr(), dpo_index) };
                        Next::Raw(next_node)
                    }
                    // The DPO build failed at link-add time
                    // would have failed the add; reaching
                    // this means the tables drifted. Fall
                    // back to normal lookup rather than
                    // blackholing the packet.
                    None => Next::Feature,
                }
            }
            Decision::ByDestination => Next::Feature,
            Decision::Drop => {
                b0.set_error(node, FwabfErrorCounter::Drop);
                Next::Raw(FwabfNextNode::Drop.into_u16())
            }
        };
    }
    Next::Feature
}

/// Whether a packet matches a policy's classification ACL:
/// the ACL plugin must be initialised, the policy must hold
/// a lookup context, and a rule must match with the permit
/// action. The classification ACLs the agent builds carry
/// permit rules for the classified traffic; a deny match is
/// an explicit non-match, and a policy whose ACL does not
/// exist never matches (the ACL plugin's own semantics for
/// policy use).
fn acl_matches(s: &PluginState, policy_id: u32, b0: &mut BufferRef<()>, family: Family) -> bool {
    if !s.acl_ready {
        return false;
    }
    let Some(&lc) = s.acl_contexts.get(&policy_id) else {
        return false;
    };
    // SAFETY: b0 is a valid buffer on the family's unicast
    // arc, so its current data points at the family's IP
    // header - the shim's precondition.
    let action = unsafe { shim::acl_match(lc, b0.as_ptr(), family == Family::V6) };
    action == Some(shim::ACL_ACTION_PERMIT)
}

/// The label whose link the FIB result egresses through:
/// the first label of the policy (in group order) carried
/// by a link of the packet's family on the egress
/// interface, when there is one.
fn via_label(s: &PluginState, policy_id: u32, egress_if: u32, family: Family) -> Option<LabelId> {
    let policy: &Policy = s.engine.policy(policy_id)?;
    for group in &policy.groups {
        for &label in &group.labels {
            let carried = s.engine.links().iter().any(|l| {
                l.if_index == egress_if
                    && Family::of(l.next_hop) == family
                    && l.labels.contains(&label)
            });
            if carried {
                return Some(label);
            }
        }
    }
    None
}

/// Refreshes the engine's interface states for every
/// interface a link of the given policies sits on, so the
/// usable checks inside `decide` see the live admin/link
/// state (nothing else feeds `set_interface_state`).
fn refresh_if_states(s: &mut PluginState, policies: &[u32]) {
    let mut ifs: Vec<u32> = Vec::new();
    for &policy_id in policies {
        if let Some(policy) = s.engine.policy(policy_id) {
            for group in &policy.groups {
                for &label in &group.labels {
                    for link in s.engine.links() {
                        if link.labels.contains(&label) && !ifs.contains(&link.if_index) {
                            ifs.push(link.if_index);
                        }
                    }
                }
            }
        }
    }
    let now_ms = s.now_ms();
    for if_index in ifs {
        let (admin_up, hw_link_up) = shim::if_state(if_index);
        // Carrier-down failover: a fresh host-carrier
        // feed is ANDed into the hardware flag (on
        // AF-XDP the flag alone never drops with the
        // host carrier); unfed or stale, the flag alone
        // decides, exactly as before.
        let link_up = s
            .carrier_feed
            .effective_link_up(if_index, hw_link_up, now_ms);
        s.engine.set_interface_state(if_index, admin_up, link_up);
    }
}
