// SPDX-License-Identifier: AGPL-3.0-or-later
//! The control-plane operations shared by the CLI and the
//! binary API: link/policy programming, attach (which also
//! toggles the `reflexion-fwabf` feature per interface),
//! quality inputs and the requirement table. Keeping one
//! implementation here is what keeps the two surfaces from
//! drifting apart.

use std::net::IpAddr;

use ml_core::{Fallback, Family, Link, Policy, Requirement, RequirementOverride};
use vpp_plugin::vlib::BarrierHeldMainRef;
use vpp_plugin::vnet::types::SwIfIndex;

use crate::shim;
use crate::state::with_state;
use crate::{FWABF_FEAT, FWABF_FEAT6};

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
/// the link to the engine. Only the shim handle is kept -
/// the DPO index / next-node pair lives in the shim and is
/// swapped there by FIB back-walk when the next hop's
/// resolution changes (F52), so re-adding an unchanged link
/// needs no DPO rebuild for resolution to heal. A failed
/// DPO build fails the whole add, as a failed
/// `fwabf link add` would in the original - a link the node
/// cannot forward through must not exist in the tables.
pub fn add_link(labels: Vec<u8>, next_hop: IpAddr, sw_if_index: u32) -> ControlResult {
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

pub fn del_link(labels: Vec<u8>, next_hop: IpAddr, sw_if_index: u32) -> ControlResult {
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

/// Enables or disables the `reflexion-fwabf` feature on
/// one interface on one family's arc.
fn feature_set(
    vm: &BarrierHeldMainRef,
    family: Family,
    sw_if_index: u32,
    enable: bool,
) -> ControlResult {
    let idx = SwIfIndex::new(sw_if_index);
    let r = match (family, enable) {
        (Family::V4, true) => FWABF_FEAT.enable(vm, idx, ()),
        (Family::V4, false) => FWABF_FEAT.disable(vm, idx),
        (Family::V6, true) => FWABF_FEAT6.enable(vm, idx, ()),
        (Family::V6, false) => FWABF_FEAT6.disable(vm, idx),
    };
    let what = if enable { "enable" } else { "disable" };
    r.map_err(|e| format!("failed to {what} feature: {e:?}"))
}

/// The per-family set of interfaces with at least one
/// attached policy (the feature is enabled exactly on
/// these, per arc).
fn attach_ifs(
    s: &mut crate::state::PluginState,
    family: Family,
) -> &mut std::collections::BTreeSet<u32> {
    match family {
        Family::V4 => &mut s.attach_ifs,
        Family::V6 => &mut s.attach6_ifs,
    }
}

/// Deletes a policy and disables the feature on any
/// interface it was the last attached policy on, on either
/// arc (`Engine::del_policy` drops the attach entries
/// itself).
pub fn del_policy(vm: &BarrierHeldMainRef, policy_id: u32) -> ControlResult {
    // The feature toggles go first, before any state is
    // recorded (F26 audit): recording the delete first and
    // failing a disable afterwards would leave the feature
    // enabled with no policy left to retry the delete
    // against ("no such policy"). Disabling first keeps
    // the policy intact on failure, so a retry recomputes
    // the same orphan set; re-disabling an already
    // disabled feature is a no-op success in VPP (the
    // lannat plugin's repeated detach proved the same
    // vnet call). The barrier is held throughout, so no
    // packet sees the feature off while still attached.
    let orphaned = with_state(|s| {
        if !s.policy_ids.contains(&policy_id) {
            return None;
        }
        let mut orphaned: Vec<(u32, Family)> = Vec::new();
        for family in [Family::V4, Family::V6] {
            let ifs: Vec<u32> = attach_ifs(s, family).iter().copied().collect();
            for i in ifs {
                if s.engine.attached_policies(i, family) == [policy_id] {
                    orphaned.push((i, family));
                }
            }
        }
        Some(orphaned)
    });
    let Some(orphaned) = orphaned else {
        return err("no such policy");
    };
    for &(if_index, family) in &orphaned {
        feature_set(vm, family, if_index, false)?;
    }
    with_state(|s| {
        s.policy_ids.remove(&policy_id);
        if let Some(lc) = s.acl_contexts.remove(&policy_id) {
            shim::acl_put_context(lc);
        }
        s.engine.del_policy(policy_id);
        for &(if_index, family) in &orphaned {
            attach_ifs(s, family).remove(&if_index);
        }
    });
    Ok(())
}

/// Attaches a policy to an interface in one family,
/// enabling the feature on that family's arc when this is
/// the interface's first attached policy there.
pub fn attach(
    vm: &BarrierHeldMainRef,
    sw_if_index: u32,
    policy_id: u32,
    priority: u32,
    family: Family,
) -> ControlResult {
    // Enable before recording (F26 audit): recording the
    // attach first and failing the enable afterwards would
    // make a retry a no-op success ("not first") with the
    // feature never enabled. The per-interface set is the
    // transition tracker - a re-attach never re-enables,
    // so the node cannot land on the arc twice - and it
    // is only updated once the toggle has succeeded.
    let first = with_state(|s| {
        if !s.policy_ids.contains(&policy_id) {
            return None;
        }
        Some(!attach_ifs(s, family).contains(&sw_if_index))
    });
    match first {
        None => return err("no such policy"),
        Some(true) => feature_set(vm, family, sw_if_index, true)?,
        Some(false) => {}
    }
    with_state(|s| {
        s.engine.attach(sw_if_index, policy_id, priority, family);
        attach_ifs(s, family).insert(sw_if_index);
    });
    Ok(())
}

/// Detaches a policy from an interface in one family,
/// disabling the feature on that arc when it was the
/// interface's last attached policy there.
pub fn detach(
    vm: &BarrierHeldMainRef,
    sw_if_index: u32,
    policy_id: u32,
    family: Family,
) -> ControlResult {
    // Disable before recording, the mirror of attach
    // (F26 audit): recording the detach first and failing
    // the disable afterwards would leave the feature
    // enabled with the retry answering "not attached".
    let last = with_state(|s| {
        let attached = s.engine.attached_policies(sw_if_index, family);
        if !attached.contains(&policy_id) {
            return None;
        }
        Some(attached == [policy_id])
    });
    match last {
        None => return err("policy not attached to that interface"),
        Some(true) => feature_set(vm, family, sw_if_index, false)?,
        Some(false) => {}
    }
    with_state(|s| {
        s.engine.detach(sw_if_index, policy_id, family);
        if s.engine.attached_policies(sw_if_index, family).is_empty() {
            attach_ifs(s, family).remove(&sw_if_index);
        }
    });
    Ok(())
}

/// Feeds quality values for one interface in one family
/// (F57: the IPv4 and IPv6 gateways on one interface are
/// probed separately and judged separately). `None`
/// components keep the previously fed value, so the CLI
/// can update one metric at a time; the binary API
/// always sends all three, as the original's monitors do.
pub fn set_quality(
    sw_if_index: u32,
    family: Family,
    loss: Option<f64>,
    delay: Option<f64>,
    jitter: Option<f64>,
) -> ControlResult {
    with_state(|s| {
        let q = s.quality.entry((sw_if_index, family)).or_default();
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
        s.engine.set_quality(sw_if_index, family, q);
    });
    Ok(())
}

/// Feeds (`Some(up)`) or clears (`None`) one
/// interface's host-carrier state (carrier-down
/// failover). The datapath ANDs a fresh feed into the
/// hardware link flag it supplies the engine; a stale
/// feed (5 s without refresh) is ignored there, so
/// clearing is the deliberate-stop form and staleness
/// the dead-feeder fail-safe. Feeding an interface no
/// link sits on is accepted and simply never consulted
/// until a link lands there -- the agent feeds by
/// interface, ahead of or behind link programming.
pub fn set_link_state(sw_if_index: u32, host_carrier_up: Option<bool>) -> ControlResult {
    with_state(|s| match host_carrier_up {
        Some(up) => {
            let now = s.now_ms();
            s.carrier_feed.set(sw_if_index, up, now);
        }
        None => s.carrier_feed.clear(sw_if_index),
    });
    Ok(())
}

/// The fed host-carrier states with age/freshness, for
/// the dump surfaces.
pub fn link_state_dump() -> Vec<ml_core::CarrierFeedEntry> {
    with_state(|s| {
        let now = s.now_ms();
        s.carrier_feed.dump(now)
    })
}

pub fn set_requirement(class: &str, requirement: Requirement) -> ControlResult {
    if class.is_empty() {
        return err("missing class name");
    }
    with_state(|s| s.engine.set_requirement(class, requirement));
    Ok(())
}

/// Sets or clears (`None`, or an empty override) one
/// policy's quality-requirement override (ML-03, a
/// reflexion extension). The override merges over the
/// policy's class profile in both families; clearing
/// returns the policy to the class profile exactly.
pub fn set_policy_requirement(policy_id: u32, over: Option<RequirementOverride>) -> ControlResult {
    let applied = with_state(|s| s.engine.set_policy_requirement_override(policy_id, over));
    match applied {
        Ok(true) => Ok(()),
        Ok(false) => err("no such policy"),
        Err(why) => err(why),
    }
}

/// Renders an override for the show commands: only the
/// overridden fields, `none` for a non-binding ceiling.
pub fn describe_override(over: &RequirementOverride) -> String {
    fn ceiling(name: &str, value: Option<Option<f64>>, parts: &mut Vec<String>) {
        match value {
            None => {}
            Some(None) => parts.push(format!("{name}=none")),
            Some(Some(v)) => parts.push(format!("{name}={v}")),
        }
    }
    let mut parts = Vec::new();
    ceiling("rtt", over.max_delay_ms, &mut parts);
    ceiling("loss", over.max_loss_pct, &mut parts);
    ceiling("jitter", over.max_jitter_ms, &mut parts);
    if let Some(metric) = over.metric {
        parts.push(format!(
            "metric={}",
            match metric {
                ml_core::Metric::Loss => "loss",
                ml_core::Metric::Delay => "delay",
                ml_core::Metric::Jitter => "jitter",
            }
        ));
    }
    parts.join(",")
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
    let requirements = match &policy.requirement_override {
        Some(over) => format!(" requirements {}", describe_override(over)),
        None => String::new(),
    };
    format!(
        "fwabf: policy id {}{}{}{}{} class {}{}{}",
        policy.id, acl, override_dr, fallback, order, policy.class, requirements, groups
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
