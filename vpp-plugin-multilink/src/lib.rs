// SPDX-License-Identifier: AGPL-3.0-or-later
//! reflexion-fwabf: the multilink feature plugin for VPP,
//! written in Rust with the `vpp-plugin` crate.
//!
//! This is D3 of the multilink design
//! (`phase5-multilink-node-design.md` sections 3, 4 and 7):
//! the skeleton of D2 (node registration, the `fwabf` CLI
//! and the binary API on top of the `ml-core` tables) with
//! the forwarding path wired in. The node runs as a feature
//! on the `ip4-unicast` arc in the ABF position (before
//! `ip4-lookup`); per packet it matches the attached
//! policies' ACLs, makes its own FIB lookup for the
//! default-route gate, and enforces `ml-core`'s decision by
//! imposing the chosen link's load-balance DPO (built at
//! link-add time by the C shim, `src/shim.c`, which also
//! bridges the ACL plugin's exported methods and the FIB
//! lookup the `vpp-plugin` bindings do not cover). Policy
//! and label counters are ml-core's, surfaced by the
//! section 2.5 dumps. Attaching a policy to an interface
//! enables the feature on it; detaching the last one
//! disables it.

use vpp_plugin::vlib::{self, BufferIndex};
use vpp_plugin::vppinfra::error::ErrorStack;
use vpp_plugin::{
    ErrorCounters, NextNodes, vlib_init_function, vlib_node, vlib_plugin_register,
    vnet_feature_init,
};

mod api;
mod cli;
mod control;
mod datapath;
mod shim;
mod state;

#[derive(NextNodes)]
enum FwabfNextNode {
    // Fallback-drop policies enqueue here; label
    // enforcement enqueues to slots created dynamically by
    // dpo_stack_from_node (see datapath.rs).
    #[next_node = "drop"]
    Drop,
}

#[derive(ErrorCounters)]
enum FwabfErrorCounter {
    #[error_counter(description = "Drops", severity = ERROR)]
    Drop,
}

static FWABF_NODE: FwabfNode = FwabfNode::new();

#[vlib_node(name = "reflexion-fwabf", instance = FWABF_NODE)]
struct FwabfNode;

impl FwabfNode {
    const fn new() -> Self {
        Self
    }
}

impl vlib::node::Node for FwabfNode {
    type Vector = BufferIndex;
    type Scalar = ();
    type Aux = ();

    type NextNodes = FwabfNextNode;
    type RuntimeData = ();
    type TraceData = ();
    type Errors = FwabfErrorCounter;
    type FeatureData = ();

    #[inline(always)]
    unsafe fn function(
        &self,
        vm: &mut vlib::MainRef,
        node: &mut vlib::NodeRuntimeRef<Self>,
        frame: &mut vlib::FrameRef<Self>,
    ) -> u16 {
        // SAFETY: the datapath walker upholds the buffer
        // invariants; its own preconditions (feature-arc
        // invocation, buffers pointing at the IPv4 header)
        // are the ones this registration guarantees.
        unsafe { datapath::run(vm, node, frame) }
    }
}

vnet_feature_init! {
    identifier: FWABF_FEAT,
    arc_name: "ip4-unicast",
    node: FwabfNode,
    runs_before: ["ip4-lookup"],
}

#[vlib_init_function]
fn fwabf_init(_vm: &mut vlib::BarrierHeldMainRef) -> Result<(), ErrorStack> {
    api::register();
    // Best effort: the ACL plugin may not be loaded yet at
    // init time. Policy adds retry (control::ensure_acl);
    // until it succeeds, ACL-carrying policies never match.
    control::ensure_acl();
    Ok(())
}

vlib_plugin_register! {
    version: "0.1.0",
    description: "reflexion multilink (fwabf-equivalent) feature plugin",
}
