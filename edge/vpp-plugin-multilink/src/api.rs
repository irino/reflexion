// SPDX-License-Identifier: AGPL-3.0-or-later
//! Binary-API handlers for `reflexion_fwabf.api` (generated
//! into `fwabf_api` by build.rs). Every handler converts its
//! message into `ml-core` values and calls the same
//! control-plane operations as the CLI ([`crate::control`]),
//! so the two surfaces cannot drift apart.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use ml_core::{
    Fallback, Family, Group, GroupOrder, Metric, Policy, Requirement, RequirementOverride,
};
use vpp_plugin::vlib::BarrierHeldMainRef;
use vpp_plugin::vlibapi;
use vpp_plugin::vnet::error::VNET_ERR_INVALID_ARGUMENT;

use crate::control;
use crate::state::with_state;

#[allow(clippy::all, dead_code)]
mod fwabf_api {
    include!(concat!(env!("OUT_DIR"), "/src/reflexion_fwabf_api.rs"));
}

use fwabf_api::*;

fn invalid<T>() -> Result<T, i32> {
    Err(VNET_ERR_INVALID_ARGUMENT.into())
}

fn to_api<T>(r: control::ControlResult, ok: T) -> Result<T, i32> {
    match r {
        Ok(()) => Ok(ok),
        Err(_) => invalid(),
    }
}

fn metric_of(m: FwabfMetric) -> Result<Metric, i32> {
    match m {
        FWABF_METRIC_LOSS => Ok(Metric::Loss),
        FWABF_METRIC_DELAY => Ok(Metric::Delay),
        FWABF_METRIC_JITTER => Ok(Metric::Jitter),
        _ => invalid(),
    }
}

fn metric_wire(m: Metric) -> FwabfMetric {
    match m {
        Metric::Loss => FWABF_METRIC_LOSS,
        Metric::Delay => FWABF_METRIC_DELAY,
        Metric::Jitter => FWABF_METRIC_JITTER,
    }
}

fn order_of(o: FwabfGroupOrder) -> Result<GroupOrder, i32> {
    match o {
        FWABF_GROUP_ORDER_PRIORITY => Ok(GroupOrder::Priority),
        FWABF_GROUP_ORDER_LOAD_BALANCING => Ok(GroupOrder::LoadBalancing),
        FWABF_GROUP_ORDER_LINK_QUALITY => Ok(GroupOrder::LinkQuality),
        _ => invalid(),
    }
}

pub struct ApiHandler;

impl Handlers for ApiHandler {
    unsafe fn fwabf_link_add_del(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLinkAddDel,
    ) -> Result<vlibapi::Message<FwabfLinkAddDelReply>, i32> {
        // SAFETY: the message carries label_count label IDs;
        // the generated accessor bounds the slice by it.
        let labels: Vec<u8> = unsafe { mp.labels() }.to_vec();
        let next_hop = IpAddr::V4(Ipv4Addr::from(mp.next_hop.address));
        let r = if mp.is_add {
            control::add_link(labels, next_hop, mp.sw_if_index)
        } else {
            control::del_link(labels, next_hop, mp.sw_if_index)
        };
        to_api(r, Default::default())
    }

    unsafe fn fwabf_link6_add_del(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLink6AddDel,
    ) -> Result<vlibapi::Message<FwabfLink6AddDelReply>, i32> {
        // SAFETY: as for fwabf_link_add_del.
        let labels: Vec<u8> = unsafe { mp.labels() }.to_vec();
        let next_hop = IpAddr::V6(Ipv6Addr::from(mp.next_hop.address));
        let r = if mp.is_add {
            control::add_link(labels, next_hop, mp.sw_if_index)
        } else {
            control::del_link(labels, next_hop, mp.sw_if_index)
        };
        to_api(r, Default::default())
    }

    fn fwabf_policy_add_del(
        vm: &BarrierHeldMainRef,
        mp: &FwabfPolicyAddDel,
    ) -> Result<vlibapi::Message<FwabfPolicyAddDelReply>, i32> {
        if !mp.is_add {
            return to_api(control::del_policy(vm, mp.policy_id), Default::default());
        }
        if mp.group_count as usize > mp.groups.len() {
            return invalid();
        }
        let mut groups = Vec::new();
        for g in &mp.groups[..mp.group_count as usize] {
            if g.label_count as usize > g.labels.len() {
                return invalid();
            }
            groups.push(Group {
                order: order_of(g.order)?,
                labels: g.labels[..g.label_count as usize].to_vec(),
            });
        }
        let class = mp.class.to_str().unwrap_or("").trim().to_string();
        let policy = Policy {
            id: mp.policy_id,
            acl_index: if mp.acl_index == u32::MAX {
                None
            } else {
                Some(mp.acl_index)
            },
            override_default_route: mp.override_default_route,
            fallback: if mp.fallback_drop {
                Fallback::Drop
            } else {
                Fallback::ByDestination
            },
            select_group_random: mp.select_group_random,
            class: if class.is_empty() {
                "default".to_string()
            } else {
                class
            },
            requirement_override: None,
            groups,
        };
        to_api(control::add_policy(policy), Default::default())
    }

    fn fwabf_attach_add_del(
        vm: &BarrierHeldMainRef,
        mp: &FwabfAttachAddDel,
    ) -> Result<vlibapi::Message<FwabfAttachAddDelReply>, i32> {
        let r = if mp.is_add {
            control::attach(vm, mp.sw_if_index, mp.policy_id, mp.priority, Family::V4)
        } else {
            control::detach(vm, mp.sw_if_index, mp.policy_id, Family::V4)
        };
        to_api(r, Default::default())
    }

    fn fwabf_attach6_add_del(
        vm: &BarrierHeldMainRef,
        mp: &FwabfAttach6AddDel,
    ) -> Result<vlibapi::Message<FwabfAttach6AddDelReply>, i32> {
        let r = if mp.is_add {
            control::attach(vm, mp.sw_if_index, mp.policy_id, mp.priority, Family::V6)
        } else {
            control::detach(vm, mp.sw_if_index, mp.policy_id, Family::V6)
        };
        to_api(r, Default::default())
    }

    fn fwabf_quality_set(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfQualitySet,
    ) -> Result<vlibapi::Message<FwabfQualitySetReply>, i32> {
        let r = control::set_quality(
            mp.sw_if_index,
            Family::V4,
            Some(mp.loss),
            Some(mp.delay),
            Some(mp.jitter),
        );
        to_api(r, Default::default())
    }

    fn fwabf_quality6_set(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfQuality6Set,
    ) -> Result<vlibapi::Message<FwabfQuality6SetReply>, i32> {
        let r = control::set_quality(
            mp.sw_if_index,
            Family::V6,
            Some(mp.loss),
            Some(mp.delay),
            Some(mp.jitter),
        );
        to_api(r, Default::default())
    }

    fn fwabf_quality_requirements_set(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfQualityRequirementsSet,
    ) -> Result<vlibapi::Message<FwabfQualityRequirementsSetReply>, i32> {
        let class = mp.class.to_str().map_err(|_| VNET_ERR_INVALID_ARGUMENT)?;
        let req = Requirement {
            max_delay_ms: if mp.has_rtt { Some(mp.rtt) } else { None },
            max_loss_pct: if mp.has_loss { Some(mp.loss) } else { None },
            max_jitter_ms: if mp.has_jitter { Some(mp.jitter) } else { None },
            metric: metric_of(mp.metric)?,
        };
        to_api(
            control::set_requirement(class.trim(), req),
            Default::default(),
        )
    }

    fn fwabf_policy_dump(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfPolicyDump,
        mut stream: vlibapi::Stream<FwabfPolicyDetails>,
    ) {
        let rows: Vec<(u32, ml_core::PolicyStats)> = with_state(|s| {
            s.policy_ids
                .iter()
                .map(|&id| (id, s.engine.policy_stats(id)))
                .collect()
        });
        for (policy_id, st) in rows {
            // SAFETY: stream is the dump's reply channel;
            // each details message is fully initialised.
            unsafe {
                stream.send_message(
                    FwabfPolicyDetails {
                        context: mp.context,
                        policy_id,
                        matched: st.matched,
                        applied: st.applied,
                        dropped: st.dropped,
                        fallback: st.fallback,
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
    }

    fn fwabf_label_dump(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLabelDump,
        mut stream: vlibapi::Stream<FwabfLabelDetails>,
    ) {
        let rows = with_state(|s| s.engine.label_dump());
        for (label_id, ifs, st) in rows {
            let mut sw_if_indexes = [0u32; 16];
            let n = ifs.len().min(sw_if_indexes.len());
            sw_if_indexes[..n].copy_from_slice(&ifs[..n]);
            // SAFETY: as for fwabf_policy_dump.
            unsafe {
                stream.send_message(
                    FwabfLabelDetails {
                        context: mp.context,
                        label_id,
                        sw_if_index_count: n as u8,
                        sw_if_indexes,
                        hits: st.hits,
                        misses: st.misses,
                        enforced_hits: st.enforced_hits,
                        enforced_misses: st.enforced_misses,
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
    }

    fn fwabf_policy_reset_stats(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfPolicyResetStats,
    ) -> Result<vlibapi::Message<FwabfPolicyResetStatsReply>, i32> {
        with_state(|s| s.engine.reset_policy_stats(mp.policy_id));
        Ok(Default::default())
    }

    fn fwabf_label_reset_stats(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLabelResetStats,
    ) -> Result<vlibapi::Message<FwabfLabelResetStatsReply>, i32> {
        with_state(|s| s.engine.reset_label_stats(mp.label_id));
        Ok(Default::default())
    }

    fn fwabf_policy6_dump(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfPolicy6Dump,
        mut stream: vlibapi::Stream<FwabfPolicy6Details>,
    ) {
        let rows: Vec<(u32, ml_core::PolicyStats)> = with_state(|s| {
            s.policy_ids
                .iter()
                .map(|&id| (id, s.engine.policy_stats6(id)))
                .collect()
        });
        for (policy_id, st) in rows {
            // SAFETY: as for fwabf_policy_dump.
            unsafe {
                stream.send_message(
                    FwabfPolicy6Details {
                        context: mp.context,
                        policy_id,
                        matched: st.matched,
                        applied: st.applied,
                        dropped: st.dropped,
                        fallback: st.fallback,
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
    }

    fn fwabf_label6_dump(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLabel6Dump,
        mut stream: vlibapi::Stream<FwabfLabel6Details>,
    ) {
        let rows = with_state(|s| s.engine.label_dump6());
        for (label_id, ifs, st) in rows {
            let mut sw_if_indexes = [0u32; 16];
            let n = ifs.len().min(sw_if_indexes.len());
            sw_if_indexes[..n].copy_from_slice(&ifs[..n]);
            // SAFETY: as for fwabf_label_dump.
            unsafe {
                stream.send_message(
                    FwabfLabel6Details {
                        context: mp.context,
                        label_id,
                        sw_if_index_count: n as u8,
                        sw_if_indexes,
                        hits: st.hits,
                        misses: st.misses,
                        enforced_hits: st.enforced_hits,
                        enforced_misses: st.enforced_misses,
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
    }

    fn fwabf_policy6_reset_stats(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfPolicy6ResetStats,
    ) -> Result<vlibapi::Message<FwabfPolicy6ResetStatsReply>, i32> {
        with_state(|s| s.engine.reset_policy_stats6(mp.policy_id));
        Ok(Default::default())
    }

    fn fwabf_label6_reset_stats(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLabel6ResetStats,
    ) -> Result<vlibapi::Message<FwabfLabel6ResetStatsReply>, i32> {
        with_state(|s| s.engine.reset_label_stats6(mp.label_id));
        Ok(Default::default())
    }
    fn fwabf_policy_quality_requirements_set(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfPolicyQualityRequirementsSet,
    ) -> Result<vlibapi::Message<FwabfPolicyQualityRequirementsSetReply>, i32> {
        fn ceiling(overridden: bool, has: bool, value: f64) -> Option<Option<f64>> {
            if overridden {
                Some(if has { Some(value) } else { None })
            } else {
                None
            }
        }
        let over = if mp.is_add {
            Some(RequirementOverride {
                max_delay_ms: ceiling(mp.override_rtt, mp.has_rtt, mp.rtt),
                max_loss_pct: ceiling(mp.override_loss, mp.has_loss, mp.loss),
                max_jitter_ms: ceiling(mp.override_jitter, mp.has_jitter, mp.jitter),
                metric: if mp.override_metric {
                    Some(metric_of(mp.metric)?)
                } else {
                    None
                },
            })
        } else {
            None
        };
        to_api(
            control::set_policy_requirement(mp.policy_id, over),
            Default::default(),
        )
    }

    fn fwabf_policy_quality_requirements_dump(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfPolicyQualityRequirementsDump,
        mut stream: vlibapi::Stream<FwabfPolicyQualityRequirementsDetails>,
    ) {
        let rows: Vec<FwabfPolicyQualityRequirementsDetails> = with_state(|s| {
            s.policy_ids
                .iter()
                .filter_map(|&id| s.engine.policy(id))
                .map(|policy| {
                    let over = policy.requirement_override;
                    let effective = s.engine.effective_requirement(policy);
                    let empty = RequirementOverride::default();
                    let over = over.as_ref().unwrap_or(&empty);
                    FwabfPolicyQualityRequirementsDetails {
                        context: mp.context,
                        policy_id: policy.id,
                        has_override: policy.requirement_override.is_some(),
                        override_rtt: over.max_delay_ms.is_some(),
                        has_rtt: over.max_delay_ms.flatten().is_some(),
                        rtt: over.max_delay_ms.flatten().unwrap_or(0.0),
                        override_loss: over.max_loss_pct.is_some(),
                        has_loss: over.max_loss_pct.flatten().is_some(),
                        loss: over.max_loss_pct.flatten().unwrap_or(0.0),
                        override_jitter: over.max_jitter_ms.is_some(),
                        has_jitter: over.max_jitter_ms.flatten().is_some(),
                        jitter: over.max_jitter_ms.flatten().unwrap_or(0.0),
                        override_metric: over.metric.is_some(),
                        metric: metric_wire(over.metric.unwrap_or(Metric::Loss)),
                        effective_has_rtt: effective.max_delay_ms.is_some(),
                        effective_rtt: effective.max_delay_ms.unwrap_or(0.0),
                        effective_has_loss: effective.max_loss_pct.is_some(),
                        effective_loss: effective.max_loss_pct.unwrap_or(0.0),
                        effective_has_jitter: effective.max_jitter_ms.is_some(),
                        effective_jitter: effective.max_jitter_ms.unwrap_or(0.0),
                        effective_metric: metric_wire(effective.metric),
                        ..Default::default()
                    }
                })
                .collect()
        });
        for row in rows {
            // SAFETY: stream is the dump's reply channel;
            // each details message is fully initialised.
            unsafe {
                stream.send_message(row.into());
            }
        }
    }
    fn fwabf_link_state_set(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLinkStateSet,
    ) -> Result<vlibapi::Message<FwabfLinkStateSetReply>, i32> {
        let r = control::set_link_state(
            mp.sw_if_index,
            if mp.is_add {
                Some(mp.host_carrier_up)
            } else {
                None
            },
        );
        to_api(r, Default::default())
    }

    fn fwabf_link_state_dump(
        _vm: &BarrierHeldMainRef,
        mp: &FwabfLinkStateDump,
        mut stream: vlibapi::Stream<FwabfLinkStateDetails>,
    ) {
        for entry in control::link_state_dump() {
            // SAFETY: stream is the dump's reply channel;
            // each details message is fully initialised.
            unsafe {
                stream.send_message(
                    FwabfLinkStateDetails {
                        context: mp.context,
                        sw_if_index: entry.if_index,
                        host_carrier_up: entry.host_carrier_up,
                        age_ms: entry.age_ms,
                        fresh: entry.fresh,
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
    }
}

/// Registers all binary-API handlers with VPP. Called from
/// the plugin's init function.
pub fn register() {
    fwabf_api::reflexion_fwabf_register_messages::<ApiHandler>();
}
