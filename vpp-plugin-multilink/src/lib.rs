//! reflexion-fwabf: the multilink feature plugin for VPP,
//! written in Rust with the `vpp-plugin` crate.
//!
//! This is D2 of the multilink design
//! (`phase5-multilink-node-design.md` sections 4 and 7): the
//! plugin skeleton. It registers the `reflexion-fwabf` node
//! as a feature on the `ip4-unicast` arc in the ABF position
//! (runs before `ip4-lookup`), and implements the whole
//! control surface — the `fwabf` CLI (section 2) and the
//! binary API (`reflexion_fwabf.api`, sections 2 and 2.5) —
//! on top of the `ml-core` tables and selection engine.
//! Attaching a policy to an interface enables the feature
//! on it; detaching the last one disables it.
//!
//! The packet path is a pass-through in D2: every packet
//! continues to the next feature untouched. Wiring
//! `ml-core`'s decision (ACL lookup, FIB disposition, dpo
//! imposition, counters) into the node is D3.

use vpp_plugin::vlib::node_generic::{
    FeatureNextNode, GenericFeatureNodeX1, generic_feature_node_x1,
};
use vpp_plugin::vlib::{self, BufferIndex};
use vpp_plugin::vppinfra::error::ErrorStack;
use vpp_plugin::{
    ErrorCounters, NextNodes, vlib_init_function, vlib_node, vlib_plugin_register,
    vnet_feature_init,
};

mod api;
mod cli;
mod control;
mod state;

#[derive(NextNodes)]
enum FwabfNextNode {
    // Selected by the D3 packet path for fallback-drop
    // policies; the D2 pass-through never selects it.
    #[allow(dead_code)]
    #[next_node = "drop"]
    Drop,
}

#[derive(ErrorCounters)]
enum FwabfErrorCounter {
    // Recorded by the D3 packet path; unused in D2.
    #[allow(dead_code)]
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
        // SAFETY: the generic feature-node walker upholds
        // the buffer invariants; the D2 mapping never looks
        // at the packet and always selects the next feature.
        unsafe {
            struct Impl;
            impl GenericFeatureNodeX1<FwabfNode> for Impl {
                #[inline(always)]
                unsafe fn map_buffer_to_next(
                    &self,
                    _vm: &vlib::MainRef,
                    _node: &mut vlib::NodeRuntimeRef<FwabfNode>,
                    _b0: &mut vlib::BufferRef<()>,
                ) -> FeatureNextNode<FwabfNextNode> {
                    FeatureNextNode::NextFeature
                }
            }
            generic_feature_node_x1(vm, node, frame, Impl)
        }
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
    Ok(())
}

vlib_plugin_register! {
    version: "0.1.0",
    description: "reflexion multilink (fwabf-equivalent) feature plugin",
}
