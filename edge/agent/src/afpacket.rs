// SPDX-License-Identifier: AGPL-3.0-or-later
//! The ED-18a hybrid plane's name resolution and
//! pre-flight logic (design
//! `docs/edge/phase5/ed18-wan-af-packet-tc-design.md`
//! sections 3.1, 3.7, 4.2, 4.3, 5; implementation step
//! 2, patch 102): the pure half. The real target
//! ([`crate::realtarget`]) owns the I/O — inventory,
//! binary-API dumps, `vppctl`, `ip`, `tc` — and feeds
//! the results through the functions here, so every
//! refusal rule is unit-testable without a live edge.
//!
//! Resolution discipline (design section 3.1): a WAN
//! interface resolves `dev_id` -> physical netdev name
//! (host inventory, or the explicit
//! `REFLEXION_INTERFACE_MAP` for lab devices the
//! inventory cannot derive a `dev_id` for) ->
//! `sw_if_index` (the `af_packet_dump` binary API,
//! `host_if_name` -> index) -> VPP interface name (the
//! `sw_interface_dump`). No step assumes a name
//! spelling: the plugin's current `host-<name>`
//! convention is never constructed or parsed here.
//!
//! Qdisc-bypass state is not in the binary API (the
//! pinned `af_packet_details` carries only
//! `sw_if_index` and `host_if_name`), so it is proven
//! from the CLI detail output instead: on the pinned
//! VPP (27.02-rc0~975-g84d995637) there is no
//! `show host-interface` command — verified against the
//! pinned binary, which answers `unknown input` — and
//! the readable state is `show hardware-interfaces
//! <vpp-name>`, whose device detail carries a
//! `Linux PACKET socket interface <netdev>` identity
//! line and a `FEATURES:` list naming only the
//! *enabled* features, including the upstream-spelled
//! `qdisc-bpass-enabled`. Bypass disabled is therefore
//! proven by the identity line being present for the
//! expected netdev *and* no enabled-bypass feature
//! line; anything else is unproven and refuses
//! (design section 5: bypass-on is the variant's
//! silent no-op).
//!
//! Step 4 (patch 104) formalises retraction and the
//! watchdog: the HTB tree is rebuild-managed host state
//! whose convergence the real target owns (old-or-new
//! plan interfaces, listed WAN netdevs on a full apply
//! entering or leaving the variant, management never
//! touched, a partial rebuild restoring the previous
//! tree), and the VPP watchdog treats a VPP that
//! returns without its af-packet interfaces — or with
//! bypass unproven — as the named `af-packet-unverified`
//! error state instead of a silent partial restore
//! (design section 5).

use crate::edge::PlanInterface;
use crate::vppgen::AfPacketInterface;

/// The named prefix of every af-packet pre-flight
/// refusal. The real target builds its refusal error
/// with it and the VPP watchdog recognises it to enter
/// the named `af-packet-unverified` error state
/// (design section 5, step 4): one spelling, defined
/// once, so the classification cannot drift from the
/// refusal it classifies.
pub const PREFLIGHT_REFUSAL: &str = "af-packet WAN pre-flight refused";

/// Parses `REFLEXION_AF_PACKET_WAN_INTERFACES`: the
/// comma-separated kernel netdev names of
/// `edge_af_packet_wan_interfaces`, passed to the agent
/// in its unit (design section 4.2, following the
/// `REFLEXION_INTERFACE_MAP` precedent). A duplicate, an
/// empty entry, or a name that cannot be a kernel
/// netdev (whitespace, `/`, `=`, longer than the
/// kernel's 15-byte `IFNAMSIZ - 1`) is an error naming
/// the entry — a malformed list must fail loudly at
/// startup, never silently misresolve. An empty value
/// parses to an empty list; whether that is acceptable
/// is the caller's decision (on the hybrid plane it is
/// refused at apply time, design section 4.3 item 3).
pub fn parse_wan_list(text: &str) -> Result<Vec<String>, String> {
    parse_netdev_list(text, "af-packet WAN")
}

/// [`parse_wan_list`] for the other kernel-owned host
/// netdev list the agent is handed: the AF_XDP plane's
/// `edge_af_xdp_interfaces`, passed as
/// `REFLEXION_AF_XDP_INTERFACES` (finding F18). Same
/// strictness, same reasoning — the list is the explicit
/// set of netdevs the plane owns, and a malformed entry
/// must fail loudly at startup rather than silently
/// widen or narrow that set. `label` names the list in
/// every error.
pub fn parse_netdev_list(text: &str, label: &str) -> Result<Vec<String>, String> {
    let mut list: Vec<String> = Vec::new();
    if text.trim().is_empty() {
        return Ok(list);
    }
    for entry in text.split(',') {
        let name = entry.trim();
        if name.is_empty()
            || name.len() > 15
            || name
                .chars()
                .any(|ch| ch.is_whitespace() || ch == '/' || ch == '=')
        {
            return Err(format!(
                "{label} interface list entry {entry:?} is not a kernel netdev name"
            ));
        }
        if list.iter().any(|seen| seen == name) {
            return Err(format!("{label} interface list names {name} twice"));
        }
        list.push(name.to_string());
    }
    Ok(list)
}

/// The canonical form of a `dev_id` for correspondence
/// checks: PCI addresses lowercased with the function
/// zero-padded to two hex digits (the inventory's
/// form, `pci:0000:00:08.00`), so a request or an
/// operator mapping written `pci:0000:00:08.0` still
/// corresponds to the same device. Anything else is
/// returned unchanged.
pub fn canonical_dev_id(dev_id: &str) -> String {
    let Some(pos) = dev_id.find("pci:") else {
        return dev_id.to_string();
    };
    let (head, tail) = dev_id.split_at(pos + 4);
    let tail = tail.to_ascii_lowercase();
    match tail.rsplit_once('.') {
        Some((addr, function)) if function.len() == 1 => {
            format!("{head}{addr}.0{function}")
        }
        _ => format!("{head}{tail}"),
    }
}

/// One type-`WAN` interface of the applied
/// configuration, resolved as far as the evidence
/// allows: the physical netdev it corresponds to and,
/// when both dumps confirm it, its VPP name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedWan {
    /// The backend `dev_id` from the request set.
    pub dev_id: String,
    /// The physical kernel netdev name.
    pub physical: String,
    /// The VPP interface name the dumps resolve to, when
    /// the `af_packet_dump` row's `sw_if_index` is also
    /// in the `sw_interface_dump`.
    pub vpp_name: Option<String>,
    /// The `sw_if_index` from the `af_packet_dump` row,
    /// when the row exists.
    pub sw_if_index: Option<u32>,
}

/// The outcome of cross-checking the operator's
/// af-packet WAN list against the applied
/// configuration (design sections 4.2 and 4.3 items
/// 1, 4 and the correspondence half of 5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrossCheck {
    /// Every type-`WAN` DPDK-style interface that
    /// corresponds to a listed netdev, in plan order.
    pub resolved: Vec<ResolvedWan>,
    /// Every refusal found, each naming the offender.
    /// Non-empty means the apply must not proceed.
    pub refusals: Vec<String>,
}

/// Cross-checks `listed` (the
/// `edge_af_packet_wan_interfaces` netdev names)
/// against the plan's physical interfaces.
///
/// `physical_by_dev_id` is the `dev_id` -> kernel
/// netdev evidence: the host inventory merged with the
/// explicit interface map (the map wins; lab veth
/// devices have no inventory `dev_id`). `af_rows` and
/// `sw_rows` are the two binary-API dumps. `management`
/// is the management interface identity when known.
///
/// Rules (design section 4.3): the management
/// interface in the list refuses (item 1, section
/// 3.7); every type-`WAN` DPDK-style interface —
/// type `WAN` and not kernel-owned, so LTE/WiFi WANs
/// keep their existing kernel treatment — must
/// correspond to a listed netdev (item 4: mixed
/// scheduled/unscheduled WANs are refused, decision
/// D5); every listed netdev must correspond to such an
/// interface (a listed LAN, or a listed netdev no
/// configured interface corresponds to, refuses —
/// the list and the configuration disagree about what
/// this box is). A resolved VPP name that disagrees
/// with the name the plan was translated against also
/// refuses: applying would program a different
/// interface than the dumps prove this netdev is.
pub fn cross_check(
    listed: &[String],
    interfaces: &[PlanInterface],
    physical_by_dev_id: &[(String, String)],
    af_rows: &[AfPacketInterface],
    sw_rows: &[(u32, String)],
    management: Option<&str>,
) -> CrossCheck {
    let mut check = CrossCheck::default();
    if listed.is_empty() {
        check.refusals.push(
            "dataplane vpp-dpdk-afpacket-wan has an empty af-packet WAN \
             interface list (edge_af_packet_wan_interfaces / \
             REFLEXION_AF_PACKET_WAN_INTERFACES); that is vpp-dpdk with \
             extra steps — list the kernel-owned WAN netdevs or select \
             vpp-dpdk"
                .to_string(),
        );
        return check;
    }
    let mut seen: Vec<&str> = Vec::new();
    for name in listed {
        if seen.contains(&name.as_str()) {
            check
                .refusals
                .push(format!("af-packet WAN interface list names {name} twice"));
        }
        seen.push(name.as_str());
        if management == Some(name.as_str()) {
            check.refusals.push(format!(
                "af-packet WAN interface {name} is the management \
                 interface; the management interface can never be an \
                 af-packet WAN interface"
            ));
        }
    }
    let physical_of = |dev_id: &str| -> Option<&str> {
        let wanted = canonical_dev_id(dev_id);
        physical_by_dev_id
            .iter()
            .find(|(candidate, _)| canonical_dev_id(candidate) == wanted)
            .map(|(_, physical)| physical.as_str())
    };
    let wan: Vec<&PlanInterface> = interfaces
        .iter()
        .filter(|iface| iface.iface_type == "WAN" && !iface.kernel_owned)
        .collect();
    for iface in &wan {
        match physical_of(&iface.dev_id) {
            None => check.refusals.push(format!(
                "type-WAN interface {} ({}) has no kernel netdev in the \
                 host inventory and no REFLEXION_INTERFACE_MAP entry; on \
                 vpp-dpdk-afpacket-wan every WAN port must be a listed \
                 kernel-owned af-packet netdev (is the device still \
                 vfio-bound?)",
                iface.dev_id, iface.resolved_name
            )),
            Some(physical) if !listed.iter().any(|name| name == physical) => {
                check.refusals.push(format!(
                    "type-WAN interface {} is kernel netdev {physical}, \
                     which is not in edge_af_packet_wan_interfaces; mixed \
                     scheduled/unscheduled WANs are refused on \
                     vpp-dpdk-afpacket-wan (decision D5)",
                    iface.dev_id
                ))
            }
            Some(physical) => {
                let row = af_rows.iter().find(|row| row.host_if_name == physical);
                let vpp_name = row.and_then(|row| {
                    sw_rows
                        .iter()
                        .find(|(index, _)| *index == row.sw_if_index)
                        .map(|(_, name)| name.clone())
                });
                if let Some(vpp_name) = &vpp_name {
                    if *vpp_name != iface.resolved_name {
                        check.refusals.push(format!(
                            "type-WAN interface {} (kernel netdev {physical}) \
                             resolves through af_packet_dump to VPP interface \
                             {vpp_name}, but the plan was translated against \
                             {}; refusing to program a different interface \
                             than the dumps prove",
                            iface.dev_id, iface.resolved_name
                        ));
                    }
                }
                check.resolved.push(ResolvedWan {
                    dev_id: iface.dev_id.clone(),
                    physical: physical.to_string(),
                    vpp_name,
                    sw_if_index: row.map(|row| row.sw_if_index),
                });
            }
        }
    }
    for name in listed {
        let corresponds = wan
            .iter()
            .any(|iface| physical_of(&iface.dev_id) == Some(name));
        if corresponds {
            continue;
        }
        // Name what it does correspond to, when the
        // evidence says: a configured non-WAN interface
        // is a different operator error than a netdev
        // nothing in the configuration knows.
        let other = interfaces
            .iter()
            .find(|iface| physical_of(&iface.dev_id) == Some(name.as_str()));
        match other {
            Some(iface) => check.refusals.push(format!(
                "af-packet WAN interface {name} corresponds to {} \
                 interface {} ({}), not a type-WAN DPDK-style interface; \
                 edge_af_packet_wan_interfaces must list exactly the \
                 WAN netdevs",
                if iface.iface_type.is_empty() {
                    "untyped"
                } else {
                    iface.iface_type.as_str()
                },
                iface.dev_id,
                iface.resolved_name
            )),
            None => check.refusals.push(format!(
                "af-packet WAN interface {name} corresponds to no \
                 type-WAN interface in the applied configuration; \
                 edge_af_packet_wan_interfaces and the configuration \
                 disagree"
            )),
        }
    }
    check
}

/// Resolves `dev_id` -> VPP interface name for every
/// device whose physical netdev is listed and whose
/// dump chain is complete (`af_packet_dump` row plus
/// the `sw_interface_dump` name for its index).
/// Returns `(dev_id, physical, vpp_name, sw_if_index)`
/// rows; devices the chain cannot prove are absent —
/// the caller falls back to its existing precedence
/// and the apply-time pre-flight refuses by name.
pub fn resolve_vpp_names(
    listed: &[String],
    physical_by_dev_id: &[(String, String)],
    af_rows: &[AfPacketInterface],
    sw_rows: &[(u32, String)],
) -> Vec<(String, String, String, u32)> {
    let mut resolved = Vec::new();
    for (dev_id, physical) in physical_by_dev_id {
        if !listed.iter().any(|name| name == physical) {
            continue;
        }
        let Some(row) = af_rows.iter().find(|row| &row.host_if_name == physical) else {
            continue;
        };
        let Some((_, vpp_name)) = sw_rows.iter().find(|(index, _)| *index == row.sw_if_index)
        else {
            continue;
        };
        resolved.push((
            dev_id.clone(),
            physical.clone(),
            vpp_name.clone(),
            row.sw_if_index,
        ));
    }
    resolved
}

/// The qdisc-bypass state proven by one interface's
/// `show hardware-interfaces <vpp-name>` detail output
/// (see the module documentation for the pinned
/// format).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BypassState {
    /// The identity line names the expected netdev and
    /// no enabled-bypass feature is listed.
    Disabled,
    /// The identity line names the expected netdev and
    /// the enabled-bypass feature is listed: transmit
    /// skips the kernel qdisc and tc HTB would never
    /// schedule.
    Enabled,
    /// The output does not prove the state for this
    /// netdev (no identity line): absence of evidence
    /// is not evidence of bypass-off.
    Unproven,
}

/// Judges `output` (one interface's hardware detail)
/// for the physical netdev `physical`.
pub fn bypass_state(output: &str, physical: &str) -> BypassState {
    let identity = output.lines().any(|line| {
        line.contains("Linux PACKET socket interface")
            && line.split_whitespace().any(|token| {
                token.trim_matches(|ch: char| {
                    !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_' && ch != '.'
                }) == physical
            })
    });
    if !identity {
        return BypassState::Unproven;
    }
    // The pinned build spells the feature
    // `qdisc-bpass-enabled`; accept the corrected
    // spelling too so a future pin that fixes the typo
    // is still caught.
    let enabled = output
        .lines()
        .any(|line| line.contains("qdisc-bpass-enabled") || line.contains("qdisc-bypass-enabled"));
    if enabled {
        BypassState::Enabled
    } else {
        BypassState::Disabled
    }
}

/// The global-scope addresses on `physical` from
/// `ip -json addr` output, in `address/prefixlen`
/// form. Design section 3.3: the physical WAN netdev
/// carries no IP address — addressing lives on the VPP
/// interface / linux-cp tap — so any global address
/// refuses (link-local and host scope do not attract
/// kernel-originated traffic and are allowed). An
/// absent interface entry or malformed output is an
/// error: the absence of a global address must be
/// proven, not assumed.
pub fn global_addresses(ip_json: &str, physical: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value = serde_json::from_str(ip_json)
        .map_err(|err| format!("cannot parse `ip -json addr` output: {err}"))?;
    let entries = value
        .as_array()
        .ok_or_else(|| "`ip -json addr` output is not an array".to_string())?;
    let entry = entries
        .iter()
        .find(|entry| entry.get("ifname").and_then(serde_json::Value::as_str) == Some(physical))
        .ok_or_else(|| {
            format!("`ip -json addr` has no entry for {physical}; cannot prove it carries no global address")
        })?;
    let mut addresses = Vec::new();
    if let Some(infos) = entry.get("addr_info").and_then(serde_json::Value::as_array) {
        for info in infos {
            if info.get("scope").and_then(serde_json::Value::as_str) != Some("global") {
                continue;
            }
            let local = info
                .get("local")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?");
            match info.get("prefixlen").and_then(serde_json::Value::as_u64) {
                Some(prefixlen) => addresses.push(format!("{local}/{prefixlen}")),
                None => addresses.push(local.to_string()),
            }
        }
    }
    Ok(addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(dev_id: &str, iface_type: &str, resolved: &str, kernel_owned: bool) -> PlanInterface {
        PlanInterface {
            dev_id: dev_id.to_string(),
            iface_type: iface_type.to_string(),
            resolved_name: resolved.to_string(),
            kernel_owned,
        }
    }

    fn af(sw_if_index: u32, host_if_name: &str) -> AfPacketInterface {
        AfPacketInterface {
            sw_if_index,
            host_if_name: host_if_name.to_string(),
        }
    }

    #[test]
    fn wan_list_parsing_is_strict() {
        assert_eq!(
            parse_wan_list("eth1, eth2").unwrap(),
            vec!["eth1".to_string(), "eth2".to_string()]
        );
        assert_eq!(parse_wan_list("").unwrap(), Vec::<String>::new());
        assert_eq!(parse_wan_list("  ").unwrap(), Vec::<String>::new());
        assert!(parse_wan_list("eth1,eth1").unwrap_err().contains("eth1"));
        assert!(parse_wan_list("eth1,,eth2").is_err());
        assert!(parse_wan_list("eth 1").is_err());
        assert!(parse_wan_list("a-very-long-netdev-name").is_err());
        // The AF_XDP list (F18) parses under its own
        // label with the same strictness.
        assert_eq!(
            parse_netdev_list("p6-lan1,p6-wan-a", "AF_XDP").unwrap(),
            vec!["p6-lan1".to_string(), "p6-wan-a".to_string()]
        );
        assert!(parse_netdev_list("eth1,eth1", "AF_XDP")
            .unwrap_err()
            .contains("AF_XDP interface list names eth1 twice"));
    }

    #[test]
    fn canonical_dev_id_pads_the_pci_function() {
        assert_eq!(canonical_dev_id("pci:0000:00:08.0"), "pci:0000:00:08.00");
        assert_eq!(canonical_dev_id("pci:0000:00:08.00"), "pci:0000:00:08.00");
        assert_eq!(
            canonical_dev_id("usb:usb1/1-2/1-2:1.0"),
            "usb:usb1/1-2/1-2:1.0"
        );
        assert_eq!(canonical_dev_id("loopback:0"), "loopback:0");
    }

    #[test]
    fn cross_check_resolves_the_matching_configuration() {
        let listed = vec!["eth1".to_string()];
        let interfaces = vec![
            iface("pci:0000:00:08.0", "WAN", "host-eth1", false),
            iface("pci:0000:00:09.00", "LAN", "GigabitEthernet0/9/0", false),
            // A kernel-owned LTE WAN keeps its kernel
            // treatment and needs no listing.
            iface("usb:usb1/1-2/1-2:1.0", "WAN", "wwan0", true),
        ];
        let physical = vec![
            ("pci:0000:00:08.00".to_string(), "eth1".to_string()),
            ("pci:0000:00:09.00".to_string(), "eth2".to_string()),
        ];
        let check = cross_check(
            &listed,
            &interfaces,
            &physical,
            &[af(3, "eth1")],
            &[(3, "host-eth1".to_string())],
            Some("mgmt0"),
        );
        assert!(check.refusals.is_empty(), "{:?}", check.refusals);
        assert_eq!(check.resolved.len(), 1);
        assert_eq!(check.resolved[0].physical, "eth1");
        assert_eq!(check.resolved[0].vpp_name.as_deref(), Some("host-eth1"));
        assert_eq!(check.resolved[0].sw_if_index, Some(3));
    }

    #[test]
    fn cross_check_refusals_name_the_offender() {
        let interfaces = vec![
            iface("pci:0000:00:08.00", "WAN", "host-eth1", false),
            iface("pci:0000:00:09.00", "LAN", "GigabitEthernet0/9/0", false),
        ];
        let physical = vec![
            ("pci:0000:00:08.00".to_string(), "eth1".to_string()),
            ("pci:0000:00:09.00".to_string(), "eth2".to_string()),
        ];
        // Rule 4: the WAN netdev is not listed.
        let check = cross_check(
            &["eth9".to_string()],
            &interfaces,
            &physical,
            &[],
            &[],
            Some("mgmt0"),
        );
        assert!(
            check
                .refusals
                .iter()
                .any(|r| r.contains("eth1") && r.contains("not in")),
            "{:?}",
            check.refusals
        );
        // A listed LAN refuses as a LAN.
        let check = cross_check(
            &["eth1".to_string(), "eth2".to_string()],
            &interfaces,
            &physical,
            &[af(3, "eth1")],
            &[(3, "host-eth1".to_string())],
            Some("mgmt0"),
        );
        assert!(
            check
                .refusals
                .iter()
                .any(|r| r.contains("eth2") && r.contains("LAN")),
            "{:?}",
            check.refusals
        );
        // Rule 1: the management interface listed.
        let check = cross_check(
            &["eth1".to_string(), "mgmt0".to_string()],
            &interfaces,
            &physical,
            &[af(3, "eth1")],
            &[(3, "host-eth1".to_string())],
            Some("mgmt0"),
        );
        assert!(
            check
                .refusals
                .iter()
                .any(|r| r.contains("mgmt0") && r.contains("management")),
            "{:?}",
            check.refusals
        );
        // Rule 3: empty list.
        let check = cross_check(&[], &interfaces, &physical, &[], &[], None);
        assert_eq!(check.refusals.len(), 1);
        assert!(check.refusals[0].contains("empty"));
        // A WAN with no kernel netdev evidence refuses.
        let check = cross_check(&["eth1".to_string()], &interfaces, &[], &[], &[], None);
        assert!(
            check
                .refusals
                .iter()
                .any(|r| r.contains("pci:0000:00:08.00") && r.contains("vfio")),
            "{:?}",
            check.refusals
        );
        // A dump-resolved name disagreeing with the
        // plan refuses, naming both.
        let check = cross_check(
            &["eth1".to_string()],
            &interfaces,
            &physical,
            &[af(3, "eth1")],
            &[(3, "host-renamed".to_string())],
            None,
        );
        assert!(
            check
                .refusals
                .iter()
                .any(|r| r.contains("host-renamed") && r.contains("host-eth1")),
            "{:?}",
            check.refusals
        );
    }

    #[test]
    fn resolve_vpp_names_needs_the_whole_chain() {
        let listed = vec!["eth1".to_string(), "eth2".to_string()];
        let physical = vec![
            ("pci:0000:00:08.00".to_string(), "eth1".to_string()),
            ("pci:0000:00:09.00".to_string(), "eth2".to_string()),
            ("pci:0000:00:0a.00".to_string(), "eth3".to_string()),
        ];
        // eth2 has an af-packet row but no sw name;
        // eth3 is not listed.
        let resolved = resolve_vpp_names(
            &listed,
            &physical,
            &[af(3, "eth1"), af(4, "eth2"), af(5, "eth3")],
            &[(3, "host-eth1".to_string())],
        );
        assert_eq!(
            resolved,
            vec![(
                "pci:0000:00:08.00".to_string(),
                "eth1".to_string(),
                "host-eth1".to_string(),
                3
            )]
        );
    }

    #[test]
    fn bypass_state_reads_the_pinned_detail_format() {
        // The pinned device detail: identity line plus
        // a FEATURES list of enabled features only.
        let disabled = "\
              Name                Idx   Link  Hardware
host-eth1                          3    up    host-eth1
  Link speed: 1 Gbps
  Ethernet address 52:54:00:aa:bb:01
  Linux PACKET socket interface eth1
  FEATURES:
    cksum-gso-enabled
";
        assert_eq!(bypass_state(disabled, "eth1"), BypassState::Disabled);
        let enabled = disabled.replace(
            "cksum-gso-enabled",
            "qdisc-bpass-enabled\n    cksum-gso-enabled",
        );
        assert_eq!(bypass_state(&enabled, "eth1"), BypassState::Enabled);
        // The corrected spelling is caught too.
        let enabled = disabled.replace("cksum-gso-enabled", "qdisc-bypass-enabled");
        assert_eq!(bypass_state(&enabled, "eth1"), BypassState::Enabled);
        // No identity line for this netdev: unproven,
        // even with no enabled feature in sight.
        assert_eq!(bypass_state(disabled, "eth2"), BypassState::Unproven);
        assert_eq!(bypass_state("", "eth1"), BypassState::Unproven);
        assert_eq!(
            bypass_state("show: unknown input `host-interface'", "eth1"),
            BypassState::Unproven
        );
    }

    #[test]
    fn global_addresses_proves_absence_or_names_them() {
        let json = r#"[
          {"ifname":"eth1","addr_info":[
            {"family":"inet6","local":"fe80::1","prefixlen":64,"scope":"link"}]},
          {"ifname":"eth2","addr_info":[
            {"family":"inet","local":"203.0.113.2","prefixlen":24,"scope":"global"},
            {"family":"inet6","local":"2001:db8::2","prefixlen":64,"scope":"global"}]}
        ]"#;
        assert_eq!(
            global_addresses(json, "eth1").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            global_addresses(json, "eth2").unwrap(),
            vec!["203.0.113.2/24".to_string(), "2001:db8::2/64".to_string()]
        );
        assert!(global_addresses(json, "eth9").is_err());
        assert!(global_addresses("not json", "eth1").is_err());
    }
}
