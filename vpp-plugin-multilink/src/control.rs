// SPDX-License-Identifier: AGPL-3.0-or-later
//! The control-plane operations shared by the CLI and the
//! binary API: link/policy programming, attach (which also
//! toggles the `reflexion-fwabf` feature per interface),
//! quality inputs and the requirement table. Keeping one
//! implementation here is what keeps the two surfaces from
//! drifting apart.

use std::net::Ipv4Addr;

use ml_core::{Fallback, Link, Policy, Requirement};
use vpp_plugin::vlib::BarrierHeldMainRef;
use vpp_plugin::vnet::types::SwIfIndex;

use crate::FWABF_FEAT;
use crate::shim;
use crate::state::with_state;

/// Tries to initialise the ACL plugin's method table
/// (idempotent once it has succeeded) and records the
/// outcome in the plugin state. Called at plugin init and
/// again from every policy add, so a policy programmed
/// before the ACL plugin became reachable still gets its
/// lookup context from a later add.
pub fn ensure_acl() {
    with_state(|s| {
        if !s.acl_ready {
            s.acl_ready = shim::acl_init();
        }
    });
}

/// A control-plane failure, as a message for the CLI. The
/// binary API maps every failure to
/// `VNET_ERR_INVALID_ARGUMENT`; the distinctions the original
/// makes are not observable from its code.
pub type ControlResult = Result<(), String>;

fn err<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

/// Programs a link: builds its forwarding DPO (design
/// section 4) the first time the triple is seen, then hands
/// the link to the engine. A failed DPO build fails the
/// whole add, as a failed `fwabf link add` would in the
/// original - a link the node cannot forward through must
/// not exist in the tables.
pub fn add_link(labels: Vec<u8>, next_hop: Ipv4Addr, sw_if_index: u32) -> ControlResult {
    let key = (labels.clone(), next_hop, sw_if_index);
    with_state(|s| {
        if let std::collections::hash_map::Entry::Vacant(slot) = s.link_dpos.entry(key) {
            let dpo = shim::link_dpo_add(next_hop, sw_if_index)
                .ok_or_else(|| "failed to build the link's forwarding DPO".to_string())?;
            slot.insert(dpo);
        }
        s.engine.add_link(Link {
            labels,
            next_hop,
            if_index: sw_if_index,
        });
        Ok(())
    })
}

pub fn del_link(labels: Vec<u8>, next_hop: Ipv4Addr, sw_if_index: u32) -> ControlResult {
    let link = Link {
        labels: labels.clone(),
        next_hop,
        if_index: sw_if_index,
    };
    let key = (labels, next_hop, sw_if_index);
    let removed = with_state(|s| {
        if !s.engine.del_link(&link) {
            return false;
        }
        if let Some(dpo) = s.link_dpos.remove(&key) {
            shim::link_dpo_del(&dpo);
        }
        true
    });
    if removed { Ok(()) } else { err("no such link") }
}

pub fn add_policy(policy: Policy) -> ControlResult {
    ensure_acl();
    with_state(|s| {
        // (Re)point the policy's ACL lookup context: a
        // re-add with a different - or no - acl_index must
        // not leave the old context matching.
        match policy.acl_index {
            Some(acl_index) if s.acl_ready => {
                let lc = match s.acl_contexts.get(&policy.id) {
                    Some(&lc) => Some(lc),
                    None => shim::acl_get_context(policy.id),
                };
                if let Some(lc) = lc {
                    s.acl_contexts.insert(policy.id, lc);
                    shim::acl_set_vec(lc, acl_index);
                }
            }
            _ => {
                if let Some(lc) = s.acl_contexts.remove(&policy.id) {
                    shim::acl_put_context(lc);
                }
            }
        }
        s.policy_ids.insert(policy.id);
        s.engine.add_policy(policy);
    });
    Ok(())
}

/// Deletes a policy and disables the feature on any
/// interface it was the last attached policy on
/// (`Engine::del_policy` drops the attach entries itself).
pub fn del_policy(vm: &BarrierHeldMainRef, policy_id: u32) -> ControlResult {
    let (existed, orphaned) = with_state(|s| {
        if !s.policy_ids.remove(&policy_id) {
            return (false, Vec::new());
        }
        if let Some(lc) = s.acl_contexts.remove(&policy_id) {
            shim::acl_put_context(lc);
        }
        s.engine.del_policy(policy_id);
        let orphaned: Vec<u32> = s
            .attach_ifs
            .iter()
            .copied()
            .filter(|&i| s.engine.attached_policies(i).is_empty())
            .collect();
        for i in &orphaned {
            s.attach_ifs.remove(i);
        }
        (true, orphaned)
    });
    if !existed {
        return err("no such policy");
    }
    for if_index in orphaned {
        FWABF_FEAT
            .disable(vm, SwIfIndex::new(if_index))
            .map_err(|e| format!("failed to disable feature: {e:?}"))?;
    }
    Ok(())
}

/// Attaches a policy to an interface, enabling the feature
/// when this is the interface's first attached policy.
pub fn attach(
    vm: &BarrierHeldMainRef,
    sw_if_index: u32,
    policy_id: u32,
    priority: u32,
) -> ControlResult {
    let first = with_state(|s| {
        if !s.policy_ids.contains(&policy_id) {
            return None;
        }
        let first = !s.attach_ifs.contains(&sw_if_index);
        s.engine.attach(sw_if_index, policy_id, priority);
        s.attach_ifs.insert(sw_if_index);
        Some(first)
    });
    match first {
        None => err("no such policy"),
        Some(false) => Ok(()),
        Some(true) => FWABF_FEAT
            .enable(vm, SwIfIndex::new(sw_if_index), ())
            .map_err(|e| format!("failed to enable feature: {e:?}")),
    }
}

/// Detaches a policy from an interface, disabling the
/// feature when it was the interface's last attached policy.
pub fn detach(vm: &BarrierHeldMainRef, sw_if_index: u32, policy_id: u32) -> ControlResult {
    let (was_attached, now_empty) = with_state(|s| {
        let was = s.engine.detach(sw_if_index, policy_id);
        let empty = s.engine.attached_policies(sw_if_index).is_empty();
        if empty {
            s.attach_ifs.remove(&sw_if_index);
        }
        (was, empty)
    });
    if !was_attached {
        return err("policy not attached to that interface");
    }
    if now_empty {
        FWABF_FEAT
            .disable(vm, SwIfIndex::new(sw_if_index))
            .map_err(|e| format!("failed to disable feature: {e:?}"))?;
    }
    Ok(())
}

/// Feeds quality values for one interface. `None` components
/// keep the previously fed value, so the CLI can update one
/// metric at a time; the binary API always sends all three,
/// as the original's monitors do.
pub fn set_quality(
    sw_if_index: u32,
    loss: Option<f64>,
    delay: Option<f64>,
    jitter: Option<f64>,
) -> ControlResult {
    with_state(|s| {
        let q = s.quality.entry(sw_if_index).or_default();
        if let Some(v) = loss {
            q.loss_pct = v;
        }
        if let Some(v) = delay {
            q.delay_ms = v;
        }
        if let Some(v) = jitter {
            q.jitter_ms = v;
        }
        let q = *q;
        s.engine.set_quality(sw_if_index, q);
    });
    Ok(())
}

pub fn set_requirement(class: &str, requirement: Requirement) -> ControlResult {
    if class.is_empty() {
        return err("missing class name");
    }
    with_state(|s| s.engine.set_requirement(class, requirement));
    Ok(())
}

/// Renders a policy the way `show fwabf policy` does in the
/// original (its test harness greps for the `fwabf:` prefix).
pub fn describe_policy(policy: &Policy) -> String {
    let acl = match policy.acl_index {
        Some(i) => format!(" acl {i}"),
        None => String::new(),
    };
    let override_dr = if policy.override_default_route {
        " override_default_route"
    } else {
        ""
    };
    let fallback = match policy.fallback {
        Fallback::Drop => " fallback drop",
        Fallback::ByDestination => "",
    };
    let order = if policy.select_group_random {
        " select_group random"
    } else {
        ""
    };
    let mut groups = String::new();
    for (i, g) in policy.groups.iter().enumerate() {
        let order = match g.order {
            ml_core::GroupOrder::Priority => "",
            ml_core::GroupOrder::LoadBalancing => " random",
            ml_core::GroupOrder::LinkQuality => " quality",
        };
        let labels: Vec<String> = g.labels.iter().map(u8::to_string).collect();
        groups += &format!(" group {}{} labels {}", i + 1, order, labels.join(","));
    }
    format!(
        "fwabf: policy id {}{}{}{}{} class {}{}",
        policy.id, acl, override_dr, fallback, order, policy.class, groups
    )
}

/// Renders one requirement profile for the show command.
pub fn describe_requirement(class: &str, req: &Requirement) -> String {
    fn opt(v: Option<f64>) -> String {
        v.map(|v| v.to_string()).unwrap_or_else(|| "-".into())
    }
    let metric = match req.metric {
        ml_core::Metric::Loss => "loss",
        ml_core::Metric::Delay => "delay",
        ml_core::Metric::Jitter => "jitter",
    };
    format!(
        "class {} rtt {} loss {} jitter {} metric {}",
        class,
        opt(req.max_delay_ms),
        opt(req.max_loss_pct),
        opt(req.max_jitter_ms),
        metric
    )
}
