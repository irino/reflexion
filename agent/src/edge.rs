//! Translation of a device configuration into an edge plan
//! (Phase 5, slice 1).
//!
//! The backend delivers configuration as a *request set*: the
//! `requests` array of a `sync-device` payload, whose entries are
//! `{entity, message, params}` verbs in the fork's deviceLogic
//! vocabulary (`add-interface`, `add-route`, ...). This module
//! translates a whole request set into an [`EdgePlan`] — a
//! deterministic, side-effect-free description of what the edge
//! must look like:
//!
//! - `vpp_cli`: VPP CLI commands, in application order. Only
//!   dataplane constructs live here (interfaces, tunnels, NAT,
//!   ACLs). Routes are *never* programmed into VPP by the agent.
//! - `frr_config`: the routing daemon's configuration text.
//!   Static routes and OSPF/BGP live here; they reach the VPP
//!   FIB through the kernel FIB and linux-cp, exactly as FRR's
//!   routes did on the original flexiEdge through VPPSB
//!   tap-inject (see `phase5-frr-vpp-sync-findings.md`).
//! - `notes`: decisions a human or the applier must know about
//!   (deferred device types, DHCP direction, lifecycle verbs).
//!
//! VPP interface names are not knowable at translation time —
//! they depend on the machine's PCI topology — so the caller
//! supplies a resolver map from the backend's `dev_id` (a PCI
//! address) to the VPP interface name, built by the applier from
//! `show interface`. Linux host names for the linux-cp pairs
//! follow the legacy convention: `vpp<N>`, numbered in
//! `add-interface` order.
//!
//! An unknown verb fails the whole translation
//! ([`EdgeError::Unsupported`]): silently applying half a
//! configuration is worse than applying none of it.

use serde_json::Value;
use std::collections::HashMap;
use std::fmt;

/// A translated edge configuration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EdgePlan {
    /// VPP CLI commands in application order.
    pub vpp_cli: Vec<String>,
    /// Routing-daemon configuration lines (FRR text format).
    pub frr_config: Vec<String>,
    /// Notes for the operator / applier.
    pub notes: Vec<String>,
}

/// Why a request set could not be translated.
#[derive(Debug, Clone, PartialEq)]
pub enum EdgeError {
    /// A verb this translator does not implement yet.
    Unsupported(String),
    /// A request is malformed or references an unknown device.
    Invalid(String),
}

impl fmt::Display for EdgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EdgeError::Unsupported(verb) => write!(f, "unsupported device verb: {verb}"),
            EdgeError::Invalid(why) => write!(f, "invalid device request: {why}"),
        }
    }
}

impl std::error::Error for EdgeError {}

/// One interface seen in the request set.
struct Iface {
    /// Backend device id (PCI address).
    dev_id: String,
    /// Linux host name of the linux-cp pair (`vpp<N>`).
    host_name: String,
}

/// Mutable translation state for one request set.
#[derive(Default)]
struct Translator {
    ifaces: Vec<Iface>,
    vpp_cli: Vec<String>,
    notes: Vec<String>,
    /// `interface <host>` FRR blocks, keyed by host name.
    frr_interfaces: Vec<(String, Vec<String>)>,
    /// Lines for the `router ospf` block.
    frr_ospf: Vec<String>,
    /// Static route lines (`ip route ...`).
    frr_routes: Vec<String>,
    /// Any static route asked for OSPF redistribution.
    redistribute_static: bool,
}

impl Translator {
    fn host_name_for(&self, dev_id: &str) -> Result<String, EdgeError> {
        self.ifaces
            .iter()
            .find(|iface| iface.dev_id == dev_id)
            .map(|iface| iface.host_name.clone())
            .ok_or_else(|| EdgeError::Invalid(format!("unknown dev_id {dev_id}")))
    }

    fn add_interface(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let device_type = params
            .get("deviceType")
            .and_then(Value::as_str)
            .unwrap_or("dpdk");
        if device_type != "dpdk" {
            // LTE / WiFi interfaces stay Linux-owned and are
            // bridged into VPP by a plain tap (a later slice);
            // they are not DPDK interfaces and get no linux-cp
            // pair here.
            self.notes.push(format!(
                "add-interface {dev_id}: deviceType {device_type} is Linux-owned; deferred to a later slice"
            ));
            return Ok(());
        }
        let vpp_name = names.get(dev_id).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "no VPP interface name resolved for dev_id {dev_id}"
            ))
        })?;
        let host_name = format!("vpp{}", self.ifaces.len());
        let dhcp = params.get("dhcp").and_then(Value::as_str) == Some("yes");
        if dhcp {
            // The address is acquired on the Linux side and
            // linux-nl syncs it into VPP — the reverse of the
            // static case. No address command is emitted.
            self.notes.push(format!(
                "add-interface {dev_id}: DHCP interface; address is learned on {host_name} and synced into VPP by linux-nl"
            ));
        } else {
            for key in ["addr", "addr6"] {
                if let Some(addr) = params.get(key).and_then(Value::as_str) {
                    if !addr.is_empty() {
                        self.vpp_cli
                            .push(format!("set interface ip address {vpp_name} {addr}"));
                    }
                }
            }
        }
        self.vpp_cli
            .push(format!("set interface state {vpp_name} up"));
        self.vpp_cli
            .push(format!("lcp create {vpp_name} host-if {host_name}"));
        self.ifaces.push(Iface {
            dev_id: dev_id.to_string(),
            host_name,
        });
        Ok(())
    }

    fn remove_interface(
        &mut self,
        params: &Value,
        names: &HashMap<String, String>,
    ) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let Some(pos) = self.ifaces.iter().position(|iface| iface.dev_id == dev_id) else {
            // Removing an interface the set never added (or a
            // Linux-owned one) is a no-op for the dataplane.
            self.notes.push(format!(
                "remove-interface {dev_id}: not a DPDK interface in this set; ignored"
            ));
            return Ok(());
        };
        let iface = self.ifaces.remove(pos);
        let vpp_name = names.get(dev_id).ok_or_else(|| {
            EdgeError::Invalid(format!(
                "no VPP interface name resolved for dev_id {dev_id}"
            ))
        })?;
        for key in ["addr", "addr6"] {
            if let Some(addr) = params.get(key).and_then(Value::as_str) {
                if !addr.is_empty() {
                    self.vpp_cli
                        .push(format!("set interface ip address del {vpp_name} {addr}"));
                }
            }
        }
        self.vpp_cli
            .push(format!("set interface state {vpp_name} down"));
        self.vpp_cli.push(format!("lcp delete {vpp_name}"));
        let _ = iface;
        Ok(())
    }

    fn add_ospf_interface(&mut self, params: &Value) -> Result<(), EdgeError> {
        let dev_id = str_field(params, "dev_id")?;
        let host_name = self.host_name_for(dev_id)?;
        let mut lines = Vec::new();
        if let Some(area) = params.get("area").and_then(Value::as_str) {
            if !area.is_empty() {
                lines.push(format!(" ip ospf area {area}"));
            }
        }
        if let Some(cost) = params.get("cost").and_then(Value::as_u64) {
            lines.push(format!(" ip ospf cost {cost}"));
        }
        if let Some(priority) = params.get("priority").and_then(Value::as_u64) {
            lines.push(format!(" ip ospf priority {priority}"));
        }
        if let Some(network) = params.get("networkType").and_then(Value::as_str) {
            if !network.is_empty() {
                lines.push(format!(
                    " ip ospf network {}",
                    network.to_lowercase().replace('_', "-")
                ));
            }
        }
        if lines.is_empty() {
            return Err(EdgeError::Invalid(format!(
                "add-ospf-interface for {dev_id} carries no OSPF settings"
            )));
        }
        match self
            .frr_interfaces
            .iter_mut()
            .find(|(name, _)| *name == host_name)
        {
            Some((_, existing)) => existing.extend(lines),
            None => self.frr_interfaces.push((host_name, lines)),
        }
        Ok(())
    }

    fn add_route(&mut self, params: &Value, remove: bool) -> Result<(), EdgeError> {
        let addr = str_field(params, "addr")?;
        let via = params.get("via").and_then(Value::as_str).unwrap_or("");
        let mut line = format!("{}ip route {addr}", if remove { "no " } else { "" });
        if !via.is_empty() {
            line.push_str(&format!(" {via}"));
        }
        if let Some(dev_id) = params.get("dev_id").and_then(Value::as_str) {
            if !dev_id.is_empty() {
                let host_name = self.host_name_for(dev_id)?;
                line.push_str(&format!(" {host_name}"));
            }
        }
        if via.is_empty() && params.get("dev_id").is_none() {
            return Err(EdgeError::Invalid(format!(
                "add-route {addr} has neither a gateway nor an interface"
            )));
        }
        if !remove
            && params
                .get("redistributeViaOSPF")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            self.redistribute_static = true;
        }
        self.frr_routes.push(line);
        Ok(())
    }

    fn finish(mut self) -> EdgePlan {
        let mut frr_config = Vec::new();
        for (name, lines) in &self.frr_interfaces {
            frr_config.push(format!("interface {name}"));
            frr_config.extend(lines.iter().cloned());
            frr_config.push("!".to_string());
        }
        if !self.frr_interfaces.is_empty() || self.redistribute_static {
            frr_config.push("router ospf".to_string());
            if self.redistribute_static {
                frr_config.push(" redistribute static".to_string());
            }
            frr_config.extend(self.frr_ospf.iter().cloned());
            frr_config.push("!".to_string());
        }
        frr_config.extend(self.frr_routes.iter().cloned());
        if !self.frr_routes.is_empty() {
            frr_config.push("!".to_string());
        }
        EdgePlan {
            vpp_cli: std::mem::take(&mut self.vpp_cli),
            frr_config,
            notes: std::mem::take(&mut self.notes),
        }
    }
}

fn str_field<'a>(params: &'a Value, key: &str) -> Result<&'a str, EdgeError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| EdgeError::Invalid(format!("missing or empty field {key}")))
}

/// Translates one sync request set into an [`EdgePlan`].
///
/// `names` maps each `dev_id` (PCI address) to the VPP
/// interface name the applier resolved on this machine.
pub fn translate(
    requests: &[Value],
    names: &HashMap<String, String>,
) -> Result<EdgePlan, EdgeError> {
    let mut translator = Translator::default();
    for request in requests {
        let verb = request
            .get("message")
            .and_then(Value::as_str)
            .ok_or_else(|| EdgeError::Invalid("request without a message verb".into()))?;
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match verb {
            "add-interface" => translator.add_interface(&params, names)?,
            "remove-interface" => translator.remove_interface(&params, names)?,
            "add-ospf-interface" => translator.add_ospf_interface(&params)?,
            "add-route" => translator.add_route(&params, false)?,
            "remove-route" => translator.add_route(&params, true)?,
            "start-router" => translator
                .notes
                .push("start-router: activation is performed by the applier".into()),
            "stop-router" => translator
                .notes
                .push("stop-router: deactivation is performed by the applier".into()),
            other => return Err(EdgeError::Unsupported(other.to_string())),
        }
    }
    Ok(translator.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names() -> HashMap<String, String> {
        HashMap::from([
            (
                "pci:0000:00:08.0".to_string(),
                "GigabitEthernet0/8/0".to_string(),
            ),
            (
                "pci:0000:00:09.0".to_string(),
                "GigabitEthernet0/9/0".to_string(),
            ),
        ])
    }

    #[test]
    fn translates_a_small_sync_set() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "no", "addr": "203.0.113.2/30", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "deviceType": "dpdk", "type": "LAN",
                "dhcp": "no", "addr": "192.168.1.1/24", "addr6": ""
            }}),
            json!({"entity": "agent", "message": "add-ospf-interface", "params": {
                "dev_id": "pci:0000:00:09.0", "area": "0.0.0.0", "cost": 10,
                "priority": 1, "networkType": "broadcast"
            }}),
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.20.0.0/16", "via": "203.0.113.1", "redistributeViaOSPF": true
            }}),
            json!({"entity": "agent", "message": "start-router", "params": {}}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "set interface ip address GigabitEthernet0/8/0 203.0.113.2/30",
                "set interface state GigabitEthernet0/8/0 up",
                "lcp create GigabitEthernet0/8/0 host-if vpp0",
                "set interface ip address GigabitEthernet0/9/0 192.168.1.1/24",
                "set interface state GigabitEthernet0/9/0 up",
                "lcp create GigabitEthernet0/9/0 host-if vpp1",
            ]
        );
        assert_eq!(
            plan.frr_config,
            vec![
                "interface vpp1",
                " ip ospf area 0.0.0.0",
                " ip ospf cost 10",
                " ip ospf priority 1",
                " ip ospf network broadcast",
                "!",
                "router ospf",
                " redistribute static",
                "!",
                "ip route 10.20.0.0/16 203.0.113.1",
                "!",
            ]
        );
        assert_eq!(plan.notes.len(), 1);
    }

    #[test]
    fn dhcp_interfaces_get_no_address_command() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {
                "dev_id": "pci:0000:00:08.0", "deviceType": "dpdk", "type": "WAN",
                "dhcp": "yes", "addr": "", "addr6": ""
            }}),
        ];
        let plan = translate(&requests, &names()).unwrap();
        assert_eq!(
            plan.vpp_cli,
            vec![
                "set interface state GigabitEthernet0/8/0 up",
                "lcp create GigabitEthernet0/8/0 host-if vpp0",
            ]
        );
        assert!(plan.notes[0].contains("DHCP"));
    }

    #[test]
    fn unknown_verbs_fail_the_translation() {
        let requests = vec![json!({"entity": "agent", "message": "add-tunnel", "params": {}})];
        let err = translate(&requests, &names()).unwrap_err();
        assert_eq!(err, EdgeError::Unsupported("add-tunnel".to_string()));
    }

    #[test]
    fn routes_need_a_gateway_or_an_interface() {
        let requests = vec![
            json!({"entity": "agent", "message": "add-route", "params": {
                "addr": "10.0.0.0/8"
            }}),
        ];
        assert!(matches!(
            translate(&requests, &names()),
            Err(EdgeError::Invalid(_))
        ));
    }
}
