// SPDX-License-Identifier: AGPL-3.0-or-later
//! The host-carrier feeder (carrier-down failover,
//! maintainer decision 2026-12-23, option (a)): the
//! agent half of patch 172's plugin link-state feed.
//!
//! On the AF-XDP plane the VPP hardware link flag does
//! not follow the host netdev's carrier (Phase 6
//! tranches 20/21: carrier down, label hits kept rising
//! on the down WAN, ping 10/10 loss, no failover), and
//! the quality monitor cannot rescue priority /
//! load-balancing selection (it only runs for
//! link-quality groups, and those orders never consult
//! quality). So while multilink is applied on the
//! AF-XDP plane, this feeder polls each link
//! interface's host netdev carrier once per second --
//! on the quality monitor's resident thread, but
//! independent of its link-quality gate -- and feeds it
//! to the plugin, which supplies the selection engine
//! `hw_link_up AND host_carrier_up` while the feed is
//! fresh (5 s staleness bound, `ml_core::CarrierFeed`).
//! Detection is therefore about a second, failback on
//! carrier restore likewise, and the usable semantics
//! match the original (DPDK) and the kernel form
//! (operstate) exactly: priority stays "first usable
//! label", quality keeps its link-quality role.
//!
//! Plane parity, audited for this change:
//!
//! - **AF-XDP**: fed, as above. The only plane whose
//!   hardware flag is known not to track carrier.
//! - **DPDK**: not fed. VPP owns the NIC and its
//!   hardware link flag is the carrier (the original's
//!   premise); there is no host netdev to read, and
//!   feeding anything would only risk overriding the
//!   authoritative flag with a guess.
//! - **DPDK + af-packet WAN hybrid** (ED-18a): not
//!   fed. The WAN netdevs stay kernel-owned like
//!   AF-XDP's, so the same gap may exist there, but
//!   the plane has no live run yet and its hardware
//!   flag behaviour is unmeasured; the ED-18a legs
//!   must observe carrier behaviour before a feed is
//!   wired there, rather than assuming it.
//! - **kernel / cradle**: not fed, no plugin. Their
//!   steering loops already read `operstate` for the
//!   usable check (kernelml / cradleml), which is the
//!   same carrier truth this feeder transports.
//!
//! Convergence shapes: the feeder re-reads the
//! persisted applied multilink state every tick (the
//! monitor thread's existing pattern), so the first
//! tick after an apply feeds the initial state, a VPP
//! restart (plugin state lost) is re-fed within a
//! second, an agent restart resumes from the persisted
//! state, and removing multilink (or a link) clears
//! the fed entries on the next tick. Every desired
//! entry is re-fed every tick, not only on change:
//! that refresh is what keeps the plugin's freshness
//! window open, and it makes every recovery path the
//! same code path. A carrier that cannot be read
//! (netdev gone, unreadable) is not fed as down -- the
//! entry simply goes stale in the plugin and the
//! hardware flag decides, with a warning naming the
//! interface once per distinct failure.
//!
//! Mapping a link's VPP interface name to its host
//! netdev, in order: the explicit interface map
//! (dev_id -> VPP name; a `pci:` dev_id resolves
//! through `/sys/bus/pci/devices/<addr>/net`, a dev_id
//! that is itself a netdev name is used directly),
//! then the applied state's registered names the same
//! way, then the AF-XDP netdev list itself (the VPP
//! name is the netdev name, or `<netdev>/<instance>`
//! as VPP names AF-XDP interfaces). The interface map
//! is authoritative when it resolves; the list forms
//! cover the lab shape where the map's PCI key names
//! no host netdev (veth pairs) but the VPP name still
//! carries the netdev name.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crate::fwabf::FwabfTransport;
use crate::multilink::MultilinkState;

/// Resolves one dev_id to its physical host netdev
/// name, when it names one: a `pci:<addr>` dev_id
/// through the PCI device's net directory
/// (`/sys/bus/pci/devices/<addr>/net`), any other
/// dev_id when it is itself an existing netdev.
/// Shared by the carrier feeder and the default-route
/// observer (finding F61): on VPP planes a candidate's
/// `host_interface` is the linux-cp tap (`vpp0`-style),
/// whose carrier does not follow the physical link,
/// so carrier must be read from the device the
/// dev_id names, not from the tap.
pub(crate) fn netdev_for_dev_id(sys_root: &std::path::Path, dev_id: &str) -> Option<String> {
    if let Some(addr) = dev_id.strip_prefix("pci:") {
        let dir = sys_root.join("bus/pci/devices").join(addr).join("net");
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .ok()?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        return names.into_iter().next();
    }
    if sys_root.join("class/net").join(dev_id).exists() {
        return Some(dev_id.to_string());
    }
    None
}

/// The feeder's configuration: how to map VPP
/// interface names to host netdevs, and where sysfs
/// lives (a parameter so tests can build a fake tree).
#[derive(Debug, Clone)]
pub struct CarrierFeedConfig {
    /// The AF-XDP plane's host netdevs
    /// (`edge_af_xdp_interfaces` /
    /// `REFLEXION_AF_XDP_INTERFACES`).
    pub af_xdp_interfaces: Vec<String>,
    /// Explicit dev_id -> VPP interface name mappings
    /// (`REFLEXION_INTERFACE_MAP`), already parsed and
    /// normalized by the target's parser.
    pub interface_map: Vec<(String, String)>,
    /// Sysfs root (`/sys` in production).
    pub sys_root: PathBuf,
}

impl CarrierFeedConfig {
    /// Production configuration from the same
    /// environment the target config reads. A malformed
    /// list is an error here too, but the caller (the
    /// daemon's monitor spawn) treats it as "no feeder"
    /// with a log line: `build_engine` has already
    /// refused to start on the same malformed value, so
    /// reaching this with one is unreachable in the
    /// daemon path.
    pub fn from_env() -> Result<Self, String> {
        let af_xdp_interfaces = match std::env::var("REFLEXION_AF_XDP_INTERFACES") {
            Ok(text) if !text.trim().is_empty() => {
                crate::afpacket::parse_netdev_list(&text, "AF_XDP")?
            }
            _ => Vec::new(),
        };
        let interface_map = match std::env::var("REFLEXION_INTERFACE_MAP") {
            Ok(text) if !text.trim().is_empty() => crate::realtarget::parse_interface_map(&text)?,
            _ => Vec::new(),
        };
        Ok(CarrierFeedConfig {
            af_xdp_interfaces,
            interface_map,
            sys_root: PathBuf::from("/sys"),
        })
    }

    fn netdev_exists(&self, name: &str) -> bool {
        self.sys_root.join("class/net").join(name).exists()
    }

    /// Resolves one dev_id to a host netdev name, when
    /// it names one (see [`netdev_for_dev_id`]).
    fn netdev_for_dev_id(&self, dev_id: &str) -> Option<String> {
        netdev_for_dev_id(&self.sys_root, dev_id)
    }

    /// The host netdev behind a link's VPP interface
    /// name, or `None` when no mapping resolves (the
    /// caller warns by name and feeds nothing for it;
    /// the plugin's hardware flag then decides, the
    /// pre-feed behaviour).
    pub fn host_netdev(&self, state: &MultilinkState, vpp_name: &str) -> Option<String> {
        // The explicit interface map first, then the
        // applied state's registered names: both are
        // dev_id -> VPP name records.
        for (dev_id, mapped) in &self.interface_map {
            if mapped == vpp_name {
                if let Some(netdev) = self.netdev_for_dev_id(dev_id) {
                    return Some(netdev);
                }
            }
        }
        for (dev_id, mapped) in &state.registered_names {
            if mapped == vpp_name {
                if let Some(netdev) = self.netdev_for_dev_id(dev_id) {
                    return Some(netdev);
                }
            }
        }
        self.list_form_netdev(vpp_name)
    }

    /// The AF-XDP list forms: the VPP name is the
    /// netdev name, or `<netdev>/<instance>`.
    fn list_form_netdev(&self, vpp_name: &str) -> Option<String> {
        if self.af_xdp_interfaces.iter().any(|name| name == vpp_name) {
            return Some(vpp_name.to_string());
        }
        if let Some((prefix, _instance)) = vpp_name.rsplit_once('/') {
            if self.af_xdp_interfaces.iter().any(|name| name == prefix)
                || self.netdev_exists(prefix)
            {
                return Some(prefix.to_string());
            }
        }
        None
    }

    /// The physical host netdev behind one default-route
    /// candidate (finding F65). The observer must resolve
    /// carrier through the same records the multilink
    /// carrier feed uses: a candidate bridged by the
    /// explicit interface map (the lab veth shape, where
    /// the dev_id names no real PCI device) otherwise
    /// falls back to the linux-cp tap, whose carrier
    /// never follows the physical link, and carrier
    /// exclusion silently never actuates. Resolution
    /// order matches the feed: sysfs for the dev_id,
    /// then the interface map's name for the dev_id,
    /// then the candidate interface's own list form.
    pub fn host_netdev_for_candidate(&self, dev_id: &str, interface: &str) -> Option<String> {
        if let Some(netdev) = self.netdev_for_dev_id(dev_id) {
            return Some(netdev);
        }
        for (mapped_dev, mapped_name) in &self.interface_map {
            if mapped_dev == dev_id {
                if let Some(netdev) = self.list_form_netdev(mapped_name) {
                    return Some(netdev);
                }
            }
        }
        self.list_form_netdev(interface)
    }

    /// One netdev's carrier: `Some(true)` up,
    /// `Some(false)` down, `None` unreadable/unknown
    /// (the same `/sys/class/net/<dev>/carrier` read
    /// sysinfo reports; anything but `1`/`0` is
    /// unknown, never guessed down).
    pub fn read_carrier(&self, netdev: &str) -> Option<bool> {
        let text =
            std::fs::read_to_string(self.sys_root.join("class/net").join(netdev).join("carrier"))
                .ok()?;
        match text.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }
}

/// The dataplane operations the feeder needs. Blanket-
/// implemented for every [`FwabfTransport`], so the
/// production feeder rides the monitor thread's own
/// binary-API connection and tests drive a fake.
pub trait CarrierTransport: Send {
    /// The dataplane's interfaces as
    /// `(sw_if_index, name)` pairs.
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String>;
    /// Feeds (`Some(up)`) or clears (`None`) one
    /// interface's host-carrier state.
    fn set_link_state(
        &mut self,
        sw_if_index: u32,
        host_carrier_up: Option<bool>,
    ) -> Result<(), String>;
}

impl<T: FwabfTransport> CarrierTransport for T {
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String> {
        FwabfTransport::interfaces(self).map_err(|err| err.to_string())
    }

    fn set_link_state(
        &mut self,
        sw_if_index: u32,
        host_carrier_up: Option<bool>,
    ) -> Result<(), String> {
        FwabfTransport::set_link_state(self, sw_if_index, host_carrier_up)
            .map_err(|err| err.to_string())
    }
}

/// What one feeder cycle did, for logging and tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CarrierSummary {
    /// Entries fed (or refreshed) this cycle.
    pub fed: usize,
    /// Previously fed entries cleared this cycle
    /// (link or multilink removed).
    pub cleared: usize,
    /// Distinct warnings first seen this cycle
    /// (unresolvable mapping, unreadable carrier);
    /// each distinct warning is reported once until it
    /// resolves.
    pub warnings: Vec<String>,
    /// Feed/clear failures this cycle, by interface;
    /// retried next tick, and the plugin's staleness
    /// bound covers the gap.
    pub failures: Vec<String>,
}

/// The carrier feeder: configuration plus the set of
/// interfaces it has successfully fed (so removal can
/// clear exactly those) and the warnings already
/// reported.
pub struct CarrierFeeder {
    config: CarrierFeedConfig,
    fed: HashMap<u32, bool>,
    warned: HashSet<String>,
}

impl CarrierFeeder {
    /// A feeder with nothing fed yet.
    pub fn new(config: CarrierFeedConfig) -> Self {
        CarrierFeeder {
            config,
            fed: HashMap::new(),
            warned: HashSet::new(),
        }
    }

    fn warn(&mut self, summary: &mut CarrierSummary, warning: String) {
        if self.warned.insert(warning.clone()) {
            summary.warnings.push(warning);
        }
    }

    /// One cycle against a snapshot of the persisted
    /// multilink state. Runs regardless of link-quality
    /// groups -- carrier is a usable input for every
    /// selection order. With no links applied, clears
    /// everything previously fed and does not touch
    /// the dataplane otherwise (a device that never
    /// used multilink sends no plugin messages, F6).
    pub fn cycle(
        &mut self,
        state: &MultilinkState,
        feed: &mut dyn CarrierTransport,
    ) -> CarrierSummary {
        let mut summary = CarrierSummary::default();
        // Desired feeds by sw_if_index. Resolved before
        // any dataplane call so a mapping/carrier
        // problem is a warning, not a failed cycle.
        let mut desired_names: BTreeMap<String, (String, bool)> = BTreeMap::new();
        let mut seen_warnings: HashSet<String> = HashSet::new();
        for link in state.links.values() {
            // Carrier is a property of the interface,
            // not of the link family: a dual-stack
            // WAN's IPv4 and IPv6 links (F57, keys
            // {dev_id} / {dev_id}#v6) share one feed,
            // and removing one family's link keeps the
            // feed while the other remains.
            if desired_names.contains_key(&link.if_name) {
                continue;
            }
            let Some(netdev) = self.config.host_netdev(state, &link.if_name) else {
                let warning = format!(
                    "carrier feed: no host netdev resolves for VPP interface {} \
                     (interface map / AF-XDP list); its hardware link flag decides",
                    link.if_name
                );
                seen_warnings.insert(warning.clone());
                self.warn(&mut summary, warning);
                continue;
            };
            let Some(carrier_up) = self.config.read_carrier(&netdev) else {
                let warning = format!(
                    "carrier feed: carrier of host netdev {netdev} (VPP {}) is \
                     unreadable; not feeding it (the fed state goes stale and \
                     the hardware link flag decides)",
                    link.if_name
                );
                seen_warnings.insert(warning.clone());
                self.warn(&mut summary, warning);
                continue;
            };
            desired_names.insert(link.if_name.clone(), (netdev, carrier_up));
        }
        // Warnings that resolved are forgotten, so a
        // recurrence is reported again.
        self.warned
            .retain(|warning| seen_warnings.contains(warning));

        if desired_names.is_empty() && self.fed.is_empty() {
            return summary;
        }
        let indexes: HashMap<String, u32> = match feed.interfaces() {
            Ok(rows) => rows
                .into_iter()
                .map(|(index, name)| (name, index))
                .collect(),
            Err(err) => {
                summary
                    .failures
                    .push(format!("carrier feed: interface dump failed: {err}"));
                return summary;
            }
        };
        let mut desired: BTreeMap<u32, bool> = BTreeMap::new();
        for (vpp_name, (_netdev, carrier_up)) in &desired_names {
            // Not in the dataplane yet (VPP still
            // creating interfaces): next tick feeds
            // it; nothing to clear either.
            if let Some(&index) = indexes.get(vpp_name) {
                desired.insert(index, *carrier_up);
            }
        }
        // Feed/refresh every desired entry first, then
        // clear the rest: if an index was reused across
        // a VPP restart for a desired interface, it is
        // fed, never cleared.
        for (&index, &carrier_up) in &desired {
            match feed.set_link_state(index, Some(carrier_up)) {
                Ok(()) => {
                    self.fed.insert(index, carrier_up);
                    summary.fed += 1;
                }
                Err(err) => summary
                    .failures
                    .push(format!("carrier feed: interface {index}: {err}")),
            }
        }
        let stale: Vec<u32> = self
            .fed
            .keys()
            .filter(|index| !desired.contains_key(index))
            .copied()
            .collect();
        for index in stale {
            match feed.set_link_state(index, None) {
                Ok(()) => {
                    self.fed.remove(&index);
                    summary.cleared += 1;
                }
                Err(err) => summary
                    .failures
                    .push(format!("carrier feed: clearing interface {index}: {err}")),
            }
        }
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multilink::AppliedLink;
    use std::path::Path;

    /// A fake transport recording every call, with a
    /// fixed interface dump and injectable failures.
    #[derive(Default)]
    struct FakeFeed {
        interfaces: Vec<(u32, String)>,
        calls: Vec<(u32, Option<bool>)>,
        fail: bool,
    }

    impl CarrierTransport for FakeFeed {
        fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String> {
            if self.fail {
                return Err("injected dump failure".to_string());
            }
            Ok(self.interfaces.clone())
        }

        fn set_link_state(
            &mut self,
            sw_if_index: u32,
            host_carrier_up: Option<bool>,
        ) -> Result<(), String> {
            if self.fail {
                return Err("injected feed failure".to_string());
            }
            self.calls.push((sw_if_index, host_carrier_up));
            Ok(())
        }
    }

    fn fake_sys() -> (tempfile::TempDir, CarrierFeedConfig) {
        let dir = tempfile::tempdir().unwrap();
        for (netdev, carrier) in [("wan-a", "1"), ("wan-b", "0")] {
            let path = dir.path().join("class/net").join(netdev);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("carrier"), format!("{carrier}\n")).unwrap();
        }
        // A PCI device whose net directory names wan-a.
        let pci = dir.path().join("bus/pci/devices/0000:00:08.00/net/wan-a");
        std::fs::create_dir_all(&pci).unwrap();
        let config = CarrierFeedConfig {
            af_xdp_interfaces: vec!["wan-a".to_string(), "wan-b".to_string()],
            interface_map: Vec::new(),
            sys_root: dir.path().to_path_buf(),
        };
        (dir, config)
    }

    fn set_carrier(sys_root: &Path, netdev: &str, carrier: &str) {
        std::fs::write(
            sys_root.join("class/net").join(netdev).join("carrier"),
            carrier,
        )
        .unwrap();
    }

    fn state_with_links(names: &[&str]) -> MultilinkState {
        let mut state = MultilinkState::default();
        for (i, name) in names.iter().enumerate() {
            state.links.insert(
                format!("wan-{i}"),
                AppliedLink {
                    if_name: name.to_string(),
                    next_hop: "10.0.0.2".to_string(),
                    labels: vec!["gold".to_string()],
                },
            );
        }
        state
    }

    fn feed_with(names: &[&str]) -> FakeFeed {
        FakeFeed {
            interfaces: names
                .iter()
                .enumerate()
                .map(|(i, name)| (i as u32 + 3, name.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn feeds_carrier_for_applied_links_and_refreshes() {
        let (_dir, config) = fake_sys();
        let mut feeder = CarrierFeeder::new(config);
        // VPP names carry the /instance suffix.
        let state = state_with_links(&["wan-a/1", "wan-b/2"]);
        let mut feed = feed_with(&["wan-a/1", "wan-b/2"]);
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 2);
        assert_eq!(summary.cleared, 0);
        assert!(summary.warnings.is_empty(), "{summary:?}");
        assert_eq!(feed.calls, vec![(3, Some(true)), (4, Some(false))]);
        // Next tick refreshes even without a change
        // (freshness window), and a carrier transition
        // is fed as the new state.
        set_carrier(_dir.path(), "wan-a", "0\n");
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 2);
        assert_eq!(&feed.calls[2..], &[(3, Some(false)), (4, Some(false))]);
    }

    #[test]
    fn dual_stack_links_share_one_carrier_feed() {
        // F57: the IPv4 link (wan-0) and the IPv6 link
        // (wan-0#v6) sit on the same interface; carrier
        // is a property of the interface, so the feed
        // is one per interface, and removing only the
        // v6 link does not clear it.
        let (_dir, config) = fake_sys();
        let mut feeder = CarrierFeeder::new(config);
        let mut state = state_with_links(&["wan-a/1"]);
        state.links.insert(
            "wan-0#v6".to_string(),
            AppliedLink {
                if_name: "wan-a/1".to_string(),
                next_hop: "fe80::1".to_string(),
                labels: vec!["gold".to_string()],
            },
        );
        let mut feed = feed_with(&["wan-a/1"]);
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 1);
        assert_eq!(feed.calls, vec![(3, Some(true))]);
        state.links.remove("wan-0#v6");
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 1);
        assert_eq!(summary.cleared, 0);
        state.links.clear();
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.cleared, 1);
    }

    #[test]
    fn mapping_prefers_interface_map_then_list_forms() {
        let (_dir, mut config) = fake_sys();
        // PCI dev_id resolves through sysfs.
        config.interface_map = vec![("pci:0000:00:08.00".to_string(), "vpp-wan0".to_string())];
        let state = MultilinkState::default();
        assert_eq!(
            config.host_netdev(&state, "vpp-wan0").as_deref(),
            Some("wan-a")
        );
        // A map entry that resolves nowhere (lab veth
        // shape: PCI key, no such device) falls through
        // to the <netdev>/<instance> form.
        config.interface_map = vec![("pci:0000:00:09.00".to_string(), "wan-b/2".to_string())];
        assert_eq!(
            config.host_netdev(&state, "wan-b/2").as_deref(),
            Some("wan-b")
        );
        // Registered names resolve the same way; a
        // dev_id that is a netdev name is used directly.
        config.interface_map.clear();
        let mut state = MultilinkState::default();
        state
            .registered_names
            .insert("wan-b".to_string(), "vpp-wan1".to_string());
        assert_eq!(
            config.host_netdev(&state, "vpp-wan1").as_deref(),
            Some("wan-b")
        );
        // Bare list name, and no mapping at all.
        assert_eq!(
            config.host_netdev(&state, "wan-a").as_deref(),
            Some("wan-a")
        );
        assert_eq!(config.host_netdev(&state, "tunnel0"), None);
    }

    #[test]
    fn unresolvable_or_unreadable_warns_once_and_feeds_nothing() {
        let (dir, config) = fake_sys();
        // wan-b's carrier becomes unreadable.
        std::fs::write(dir.path().join("class/net/wan-b/carrier"), "unknown\n").unwrap();
        let mut feeder = CarrierFeeder::new(config);
        let state = state_with_links(&["wan-b/2", "mystery0"]);
        let mut feed = feed_with(&["wan-b/2", "mystery0"]);
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 0);
        assert_eq!(summary.warnings.len(), 2, "{summary:?}");
        assert!(feed.calls.is_empty());
        // Second cycle: same warnings, not repeated.
        let summary = feeder.cycle(&state, &mut feed);
        assert!(summary.warnings.is_empty(), "{summary:?}");
        // Carrier readable again: fed, warning forgotten.
        set_carrier(dir.path(), "wan-b", "1\n");
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 1);
        assert_eq!(feed.calls, vec![(3, Some(true))]);
    }

    #[test]
    fn removal_clears_and_empty_state_touches_nothing() {
        let (_dir, config) = fake_sys();
        let mut feeder = CarrierFeeder::new(config);
        let mut feed = feed_with(&["wan-a/1", "wan-b/2"]);
        // Nothing applied, nothing fed: no dataplane
        // calls at all (F6 shape).
        let summary = feeder.cycle(&MultilinkState::default(), &mut feed);
        assert_eq!(summary, CarrierSummary::default());
        assert!(feed.calls.is_empty());
        let state = state_with_links(&["wan-a/1", "wan-b/2"]);
        feeder.cycle(&state, &mut feed);
        // One link removed: its entry is cleared, the
        // other refreshed.
        let state = state_with_links(&["wan-a/1"]);
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!((summary.fed, summary.cleared), (1, 1));
        assert_eq!(feed.calls.last(), Some(&(4, None)));
        // Multilink removed entirely: the rest clears.
        let summary = feeder.cycle(&MultilinkState::default(), &mut feed);
        assert_eq!((summary.fed, summary.cleared), (0, 1));
        assert_eq!(feed.calls.last(), Some(&(3, None)));
    }

    #[test]
    fn failures_are_reported_and_retried_next_tick() {
        let (_dir, config) = fake_sys();
        let mut feeder = CarrierFeeder::new(config);
        let state = state_with_links(&["wan-a/1"]);
        let mut feed = feed_with(&["wan-a/1"]);
        feed.fail = true;
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 0);
        assert_eq!(summary.failures.len(), 1, "{summary:?}");
        // Recovery (VPP back): the same cycle now feeds
        // the initial state -- restart convergence.
        feed.fail = false;
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 1);
        assert_eq!(feed.calls, vec![(3, Some(true))]);
        // A link whose VPP interface is not in the dump
        // yet is skipped silently, then fed when it
        // appears.
        let state = state_with_links(&["wan-a/1", "wan-b/2"]);
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 1);
        assert!(summary.warnings.is_empty(), "{summary:?}");
        feed.interfaces.push((4, "wan-b/2".to_string()));
        let summary = feeder.cycle(&state, &mut feed);
        assert_eq!(summary.fed, 2);
    }

    #[test]
    fn candidate_resolution_uses_map_and_list_forms() {
        // F65: the lab shape — dev_id names no real PCI
        // device, the map bridges it to the VPP name, and
        // the netdev is the name's prefix.
        let (_dir, mut config) = fake_sys();
        config.interface_map = vec![("pci:0000:00:09.00".to_string(), "wan-b/0".to_string())];
        assert_eq!(
            config.host_netdev_for_candidate("pci:0000:00:09.00", "wan-b/0"),
            Some("wan-b".to_string())
        );
        // Sysfs PCI resolution still wins over the list
        // form.
        assert_eq!(
            config.host_netdev_for_candidate("pci:0000:00:08.00", "wan-b/0"),
            Some("wan-a".to_string())
        );
        // Kernel plain-name form resolves as itself.
        assert_eq!(
            config.host_netdev_for_candidate("wan-a", "wan-a"),
            Some("wan-a".to_string())
        );
        // Unresolvable stays unresolvable (the observer
        // falls back to the tap with a note).
        assert_eq!(config.host_netdev_for_candidate("tunnel-1", "loop0"), None);
    }
}
