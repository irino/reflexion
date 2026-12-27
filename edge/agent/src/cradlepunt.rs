// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cradle tcx punt component (findings F68/F74/F76,
//! open item ED-02): a small SCHED_CLS eBPF program
//! attached at `LinkOrder::first()` on every cradle
//! port and bridge SVI, ahead of cradle's `cradle_tc`,
//! returning `TCX_PASS` for the traffic the kernel
//! stack must see (multicast/ND/RA/MLD, ARP, L2 and
//! limited broadcast, link-local destinations, NS/NA,
//! unicast to this host's own addresses, and — F76 —
//! every IPv4 frame addressed to a routed port's MAC,
//! so NAT/firewall/LAN-NAT/QoS rendered into the host
//! nftables/tc actually see the traffic cradle eBPF
//! forwarding bypassed) and `TCX_NEXT` for everything
//! else (IPv6 routed transit stays on cradle). The predicate and
//! its evidence live in `ebpf/reflexion_punt.bpf.c`;
//! this module is the loader/lifecycle half.
//!
//! Why not clsact flower (patch 199): tcx ingress runs
//! before clsact filters (tranche 29, bpftool), so the
//! flower filters never saw a frame cradle consumed.
//! Why not a bpffs pin: tranche 30's pin/adopt path
//! returned EPERM on the live VM (tranche 31's
//! `bpftool prog pin` succeeded, so the cause is
//! unproven either way); the agent therefore holds the
//! link fds itself and re-attaches at startup and on
//! every convergence, which is also what heals a
//! zebra-rs restart re-attaching `cradle_tc` (aya's
//! default order is last, so ours stays first; the
//! order is still verified by `query_tcx` after every
//! apply and repaired by re-attach if it ever drifts).
//!
//! Verification level: tranche 30 proved the punt5
//! core live (order, cold ND, no WAN emission, unicast
//! unregressed) with a probe harness. This component,
//! the local-address map, QinQ parsing and the
//! lifecycle below are unit/object-parse verified
//! only; live proof is the next tranche's, and no
//! claim here says otherwise. The upstream cradle
//! datapath punt remains the proper fix; when a pinned
//! cradle passes cold ND unaided, this component is
//! removed whole.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

/// The embedded precompiled object
/// (`scripts/build-cradle-punt.sh` regenerates it from
/// `ebpf/reflexion_punt.bpf.c`; `--check` compares).
pub const PUNT_OBJECT: &[u8] = include_bytes!("../ebpf/reflexion_punt.bpf.o");

/// The program's name in the object (and in
/// `query_tcx` readback, truncated to the kernel's
/// 16-byte name field — this name fits whole).
pub const PUNT_PROGRAM_NAME: &str = "reflexion_punt";

/// The local-address map's name in the object.
pub const PUNT_MAP_NAME: &str = "local_addrs";

/// The bridge-SVI MAC map's name in the object
/// (F74 transit: SVI-MAC-destination frames punt to
/// the kernel bridge because cradle's per-port
/// L2/L3-exclusive dispatch never raises bridge
/// ingress transit to the L3 FIB).
pub const PUNT_MAC_MAP_NAME: &str = "local_macs";

/// The routed-port MAC map's name in the object
/// (F76: IPv4 addressed to a routed port's MAC punts
/// whole to the kernel stack, through the fwd VRF,
/// nftables and tc; tranche 36 proved the shape live
/// with a probe harness — masquerade, LAN-NAT, QoS,
/// steering priority/swap — and this component is
/// that shape as product code, live-unproven until
/// the re-verification tranche; the fail-closed guard
/// stays until then).
pub const PUNT_ROUTED_MAC_MAP_NAME: &str = "routed_macs";

/// The MAC map's capacity, matching `max_entries`
/// in the C source.
pub const PUNT_MAC_MAP_CAPACITY: usize = 256;

/// The map's capacity, matching `max_entries` in the
/// C source. Convergence refuses by name past it
/// instead of truncating the local set silently (a
/// truncated set is a silent local-delivery hole).
pub const PUNT_MAP_CAPACITY: usize = 1024;

/// The minimum kernel for tcx link attach.
pub const PUNT_MIN_KERNEL: (u64, u64) = (6, 6);

/// The desired punt state one plan carries: the
/// interfaces to attach on (cradle ports and bridge
/// SVIs, kernel names) and this host's own addresses
/// for the local map (plan-static; the real target
/// folds runtime-collected addresses in at converge
/// time, so the plan record stays the static truth).
/// Empty on every non-cradle plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CradlePunt {
    /// Interface names to attach `reflexion_punt` on,
    /// sorted and deduplicated by the translator.
    #[serde(default)]
    pub interfaces: Vec<String>,
    /// Local addresses (bare, no prefix) the map
    /// punts unicast for, sorted and deduplicated.
    #[serde(default)]
    pub local_addresses: Vec<IpAddr>,
    /// Bridge SVI interface names (`br{N}`) whose
    /// MACs the real target collects at converge
    /// time into `local_macs`. Plan-static; routed
    /// ports are never listed here, so their MACs
    /// never punt WAN transit off cradle's L3 stage.
    #[serde(default)]
    pub svi_interfaces: Vec<String>,
    /// SVI MACs for the MAC map. Runtime-collected
    /// only (the kernel assigns bridge MACs), so the
    /// plan record carries this empty and the real
    /// target folds the collected set in.
    #[serde(default)]
    pub local_macs: Vec<[u8; 6]>,
    /// Routed (non-bridge-member) port names whose
    /// MACs the real target collects at converge time
    /// into `routed_macs` (F76). Plan-static; bridge
    /// members are never listed here (their SVI MAC
    /// punts by `local_macs`, and member L2 traffic
    /// must stay on cradle's L2 stage).
    #[serde(default)]
    pub routed_interfaces: Vec<String>,
    /// Routed-port MACs for the routed map.
    /// Runtime-collected only, like `local_macs`.
    #[serde(default)]
    pub routed_macs: Vec<[u8; 6]>,
}

impl CradlePunt {
    /// Whether the plan wants no punt at all (every
    /// non-cradle plan, and an empty cradle shape).
    pub fn is_empty(&self) -> bool {
        self.interfaces.is_empty()
    }

    /// The same state with interfaces and addresses
    /// sorted and deduplicated — the canonical form
    /// convergence and diffing judge by.
    pub fn normalised(mut self) -> Self {
        self.interfaces.sort();
        self.interfaces.dedup();
        self.local_addresses.sort();
        self.local_addresses.dedup();
        self.svi_interfaces.sort();
        self.svi_interfaces.dedup();
        self.local_macs.sort();
        self.local_macs.dedup();
        self.routed_interfaces.sort();
        self.routed_interfaces.dedup();
        self.routed_macs.sort();
        self.routed_macs.dedup();
        self
    }
}

/// One program in a tcx ingress chain, as `query_tcx`
/// reports it (name lossy-decoded; ids are the
/// identity, names the diagnosis).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcxProgram {
    /// Kernel program id.
    pub id: u32,
    /// Program name (`cradle_tc`, `reflexion_punt`, …).
    pub name: String,
}

/// Parses a kernel release string (`7.0.0-48-generic`,
/// `6.6.1`) into `(major, minor)`. Anything else is an
/// error naming the string — a version the agent
/// cannot read must not silently pass the tcx gate.
pub fn parse_kernel_release(release: &str) -> Result<(u64, u64), String> {
    let mut parts = release.trim().split(['.', '-']);
    let major = parts.next().and_then(|part| part.parse::<u64>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u64>().ok());
    match (major, minor) {
        (Some(major), Some(minor)) => Ok((major, minor)),
        _ => Err(format!(
            "cannot parse kernel release {release:?} for the cradle punt tcx gate"
        )),
    }
}

/// The tcx kernel gate: a non-empty desired punt on a
/// kernel older than 6.6 fails by name (tcx link
/// attach does not exist there, and falling back to
/// clsact ordering is the proven-dead F68 shape). An
/// empty desired set never gates: retracting the punt
/// must work on any kernel.
pub fn check_kernel(release: &str, desired: &CradlePunt) -> Result<(), String> {
    if desired.is_empty() {
        return Ok(());
    }
    let version = parse_kernel_release(release)?;
    if version < PUNT_MIN_KERNEL {
        return Err(format!(
            "cradle punt needs kernel >= {}.{} for tcx link attach, running {} ({}); \
             refusing to apply a cradle plan whose multicast/ND/local punt cannot attach (F68)",
            PUNT_MIN_KERNEL.0,
            PUNT_MIN_KERNEL.1,
            release.trim(),
            desired.interfaces.join(", ")
        ));
    }
    Ok(())
}

/// The map key for a local address: IPv6 as itself,
/// IPv4 as the v4-mapped form `::ffff:a.b.c.d` — the
/// exact bytes the eBPF program looks up.
pub fn local_key(address: IpAddr) -> [u8; 16] {
    match address {
        IpAddr::V6(v6) => v6.octets(),
        IpAddr::V4(v4) => v4.to_ipv6_mapped().octets(),
    }
}

/// Parses a colon MAC (`aa:bb:cc:dd:ee:ff`) into
/// its 6 bytes; anything else is `None` (a malformed
/// inventory MAC must not enter the punt map).
pub fn parse_mac(text: &str) -> Option<[u8; 6]> {
    let mut mac = [0u8; 6];
    let mut parts = text.trim().split(':');
    for byte in &mut mac {
        *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(mac)
}

/// The order verdict for one interface's tcx ingress
/// chain, judged against our own program id when the
/// loader knows it (`None` before the first load: the
/// name alone identifies a punt then, and a same-name
/// program is foreign by construction — only this
/// agent loads it, and a restarted agent's predecessor
/// links died with its fds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderVerdict {
    /// Our punt is first; cradle (and anything else)
    /// follows.
    Ok,
    /// No punt program in the chain: re-attach.
    Missing,
    /// A `reflexion_punt` that is not ours (different
    /// id) is in the chain: another agent instance or
    /// a leftover the fd-held lifecycle cannot own.
    /// Named, never silently adopted or displaced.
    Foreign { id: u32 },
    /// Our punt is present but not first; the named
    /// program precedes it. Repaired by re-attach at
    /// `LinkOrder::first()`.
    NotFirst { preceding: String },
}

/// Judges one chain (see [`OrderVerdict`]).
pub fn judge_order(chain: &[TcxProgram], own_id: Option<u32>) -> OrderVerdict {
    for (index, program) in chain.iter().enumerate() {
        if program.name != PUNT_PROGRAM_NAME {
            continue;
        }
        if let Some(own) = own_id {
            if program.id != own {
                return OrderVerdict::Foreign { id: program.id };
            }
        }
        if index == 0 {
            return OrderVerdict::Ok;
        }
        return OrderVerdict::NotFirst {
            preceding: chain[0].name.clone(),
        };
    }
    OrderVerdict::Missing
}

/// The punt operations seam (the `VppApiOps` pattern):
/// production drives aya, tests drive [`FakePuntOps`].
/// Every method names the interface/program in its
/// error; idempotence is the convergence layer's, not
/// the seam's — `attach` on an interface this ops
/// already holds is a no-op success so repair paths
/// can re-assert freely.
pub trait PuntOps: Send {
    /// Proves the punt can attach before anything
    /// moves: kernel >= 6.6 and the embedded object
    /// loads (program + map) into the kernel. Called
    /// only with a non-empty desired set.
    fn preflight(&mut self, desired: &CradlePunt) -> Result<(), String>;
    /// Attaches at `LinkOrder::first()` on `interface`
    /// (no-op when already held there).
    fn attach(&mut self, interface: &str) -> Result<(), String>;
    /// Detaches from `interface` by dropping the held
    /// link (no-op when not held).
    fn detach(&mut self, interface: &str) -> Result<(), String>;
    /// Replaces the local-address map's contents with
    /// exactly `addresses`.
    fn set_local_addresses(&mut self, addresses: &[IpAddr]) -> Result<(), String>;
    /// Replaces the SVI MAC map's contents with
    /// exactly `macs`.
    fn set_local_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String>;
    /// Replaces the routed-port MAC map's contents
    /// with exactly `macs` (F76).
    fn set_routed_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String>;
    /// The tcx ingress chain on `interface`, in order.
    fn query_tcx(&mut self, interface: &str) -> Result<Vec<TcxProgram>, String>;
    /// Interfaces this ops currently holds links on.
    fn attached(&self) -> Vec<String>;
    /// Our loaded program's kernel id, once loaded.
    fn own_program_id(&self) -> Option<u32>;
}

/// Preflight phase: gate + load, only when the plan
/// wants a punt. Runs before any mutation in an apply,
/// so a kernel/object refusal leaves the edge
/// untouched.
pub fn preflight_punt(ops: &mut dyn PuntOps, desired: &CradlePunt) -> Result<(), String> {
    if desired.is_empty() {
        return Ok(());
    }
    if desired.local_addresses.len() > PUNT_MAP_CAPACITY {
        return Err(format!(
            "cradle punt local-address set has {} entries, over the map capacity {PUNT_MAP_CAPACITY}; \
             refusing to truncate local delivery silently (F68/F74)",
            desired.local_addresses.len()
        ));
    }
    if desired.local_macs.len() > PUNT_MAC_MAP_CAPACITY {
        return Err(format!(
            "cradle punt SVI MAC set has {} entries, over the map capacity {PUNT_MAC_MAP_CAPACITY}; \
             refusing to truncate bridge transit punt silently (F74)",
            desired.local_macs.len()
        ));
    }
    if desired.routed_macs.len() > PUNT_MAC_MAP_CAPACITY {
        return Err(format!(
            "cradle punt routed-port MAC set has {} entries, over the map capacity {PUNT_MAC_MAP_CAPACITY}; \
             refusing to truncate the routed IPv4 punt silently (F76)",
            desired.routed_macs.len()
        ));
    }
    ops.preflight(desired)
}

/// Attach phase: map first (so the first frame the
/// punt sees already judges local unicast), then
/// attach on every desired interface. Runs after the
/// host commands created the devices (bridge SVIs)
/// and before the zebra-rs document, so `cradle_tc`
/// attaches behind an already-first punt.
pub fn attach_punt(ops: &mut dyn PuntOps, desired: &CradlePunt) -> Result<(), String> {
    if desired.is_empty() {
        return Ok(());
    }
    // Re-checked here: the runtime-folded set can
    // exceed what the plan-static preflight judged.
    if desired.local_addresses.len() > PUNT_MAP_CAPACITY {
        return Err(format!(
            "cradle punt local-address set has {} entries, over the map capacity {PUNT_MAP_CAPACITY}; \
             refusing to truncate local delivery silently (F68/F74)",
            desired.local_addresses.len()
        ));
    }
    if desired.local_macs.len() > PUNT_MAC_MAP_CAPACITY {
        return Err(format!(
            "cradle punt SVI MAC set has {} entries, over the map capacity {PUNT_MAC_MAP_CAPACITY}; \
             refusing to truncate bridge transit punt silently (F74)",
            desired.local_macs.len()
        ));
    }
    if desired.routed_macs.len() > PUNT_MAC_MAP_CAPACITY {
        return Err(format!(
            "cradle punt routed-port MAC set has {} entries, over the map capacity {PUNT_MAC_MAP_CAPACITY}; \
             refusing to truncate the routed IPv4 punt silently (F76)",
            desired.routed_macs.len()
        ));
    }
    ops.set_local_addresses(&desired.local_addresses)?;
    ops.set_local_macs(&desired.local_macs)?;
    ops.set_routed_macs(&desired.routed_macs)?;
    for interface in &desired.interfaces {
        ops.attach(interface)?;
    }
    Ok(())
}

/// Finish phase, after the zebra-rs document applied:
/// detach links the desired set no longer names, then
/// verify order on every desired interface and repair
/// drift by re-attach (once per interface; a chain
/// still wrong after repair, or a foreign punt, fails
/// by name — success over a punt behind `cradle_tc`
/// is the F68 blackhole with a green apply).
pub fn finish_punt(ops: &mut dyn PuntOps, desired: &CradlePunt) -> Result<(), String> {
    let wanted: BTreeSet<&str> = desired.interfaces.iter().map(String::as_str).collect();
    for interface in ops.attached() {
        if !wanted.contains(interface.as_str()) {
            ops.detach(&interface)?;
        }
    }
    for interface in &desired.interfaces {
        let chain = ops.query_tcx(interface)?;
        match judge_order(&chain, ops.own_program_id()) {
            OrderVerdict::Ok => {}
            OrderVerdict::Foreign { id } => {
                return Err(format!(
                    "cradle punt on {interface}: a foreign {PUNT_PROGRAM_NAME} program (id {id}) \
                     is in the tcx ingress chain; refusing to adopt or displace another \
                     instance's punt (F68)"
                ));
            }
            OrderVerdict::Missing | OrderVerdict::NotFirst { .. } => {
                // Repair once: drop our link (if held)
                // and re-attach at first, then re-judge.
                ops.detach(interface)?;
                ops.attach(interface)?;
                let chain = ops.query_tcx(interface)?;
                match judge_order(&chain, ops.own_program_id()) {
                    OrderVerdict::Ok => {}
                    OrderVerdict::Foreign { id } => {
                        return Err(format!(
                            "cradle punt on {interface}: a foreign {PUNT_PROGRAM_NAME} program \
                             (id {id}) is in the tcx ingress chain after repair (F68)"
                        ));
                    }
                    verdict => {
                        return Err(format!(
                            "cradle punt on {interface}: tcx ingress order still {verdict:?} \
                             after re-attach repair; chain is [{}] (F68)",
                            chain
                                .iter()
                                .map(|program| format!("{}#{}", program.name, program.id))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Whole convergence (runtime re-convergence and
/// startup): preflight, attach, finish. An empty
/// desired set detaches everything held and gates
/// nothing.
pub fn converge_punt(ops: &mut dyn PuntOps, desired: &CradlePunt) -> Result<(), String> {
    preflight_punt(ops, desired)?;
    attach_punt(ops, desired)?;
    finish_punt(ops, desired)
}

/// Production [`PuntOps`] over aya 0.16: the embedded
/// object loads once (lazily, at first preflight),
/// link fds are held in-process (no bpffs pin — see
/// the module note), and the map is replaced by
/// key-diff so a convergence never leaves a stale
/// local address punting after its plan left.
pub struct ProdPuntOps {
    ebpf: Option<aya::Ebpf>,
    links: BTreeMap<String, aya::programs::links::FdLink>,
    program_id: Option<u32>,
    kernel_release: String,
}

impl ProdPuntOps {
    /// A production ops reading the running kernel
    /// release from `/proc/sys/kernel/osrelease` at
    /// preflight time.
    pub fn new() -> Self {
        ProdPuntOps {
            ebpf: None,
            links: BTreeMap::new(),
            program_id: None,
            kernel_release: String::new(),
        }
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        if self.ebpf.is_some() {
            return Ok(());
        }
        let mut ebpf = aya::Ebpf::load(PUNT_OBJECT)
            .map_err(|err| format!("cradle punt object failed to load (aya): {err} (F68)"))?;
        let program: &mut aya::programs::SchedClassifier = ebpf
            .program_mut(PUNT_PROGRAM_NAME)
            .ok_or_else(|| {
                format!("cradle punt object carries no {PUNT_PROGRAM_NAME} program (F68)")
            })?
            .try_into()
            .map_err(|err| {
                format!("cradle punt program is not a sched classifier: {err:?} (F68)")
            })?;
        program
            .load()
            .map_err(|err| format!("cradle punt program failed to load: {err} (F68)"))?;
        self.program_id = program.info().ok().map(|info| info.id());
        self.ebpf = Some(ebpf);
        Ok(())
    }
}

impl Default for ProdPuntOps {
    fn default() -> Self {
        Self::new()
    }
}

impl PuntOps for ProdPuntOps {
    fn preflight(&mut self, desired: &CradlePunt) -> Result<(), String> {
        if self.kernel_release.is_empty() {
            self.kernel_release =
                std::fs::read_to_string("/proc/sys/kernel/osrelease").map_err(|err| {
                    format!("cannot read kernel release for the cradle punt gate: {err} (F68)")
                })?;
        }
        check_kernel(&self.kernel_release, desired)?;
        self.ensure_loaded()
    }

    fn attach(&mut self, interface: &str) -> Result<(), String> {
        if self.links.contains_key(interface) {
            return Ok(());
        }
        self.ensure_loaded()?;
        let ebpf = self.ebpf.as_mut().expect("loaded above");
        let program: &mut aya::programs::SchedClassifier = ebpf
            .program_mut(PUNT_PROGRAM_NAME)
            .expect("program checked at load")
            .try_into()
            .expect("classifier checked at load");
        let name = std::ffi::CString::new(interface).map_err(|_| {
            format!("cradle punt interface name {interface:?} is not a valid C string (F68)")
        })?;
        let link_id = program
            .attach(
                name.as_c_str(),
                aya::programs::TcAttach::Tcx {
                    attach_type: aya::programs::TcAttachType::Ingress,
                    order: aya::programs::LinkOrder::first(),
                },
            )
            .map_err(|err| format!("cradle punt attach on {interface} failed: {err} (F68)"))?;
        let link = program
            .take_link(link_id)
            .map_err(|err| format!("cradle punt link on {interface}: {err} (F68)"))?;
        let fd_link: aya::programs::links::FdLink = link.try_into().map_err(|err| {
            format!("cradle punt link on {interface} is not an fd link: {err:?} (F68)")
        })?;
        self.links.insert(interface.to_string(), fd_link);
        Ok(())
    }

    fn detach(&mut self, interface: &str) -> Result<(), String> {
        // Dropping the last fd detaches the tcx link.
        self.links.remove(interface);
        Ok(())
    }

    fn set_local_addresses(&mut self, addresses: &[IpAddr]) -> Result<(), String> {
        self.ensure_loaded()?;
        let ebpf = self.ebpf.as_mut().expect("loaded above");
        let map = ebpf.map_mut(PUNT_MAP_NAME).ok_or_else(|| {
            format!("cradle punt object carries no {PUNT_MAP_NAME} map (F68/F74)")
        })?;
        let mut map: aya::maps::HashMap<&mut aya::maps::MapData, [u8; 16], u8> =
            aya::maps::HashMap::try_from(map)
                .map_err(|err| format!("cradle punt map shape: {err} (F68/F74)"))?;
        let wanted: BTreeSet<[u8; 16]> = addresses.iter().map(|addr| local_key(*addr)).collect();
        let present: Vec<[u8; 16]> = map
            .keys()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| format!("cradle punt map readback: {err} (F68/F74)"))?;
        for key in &present {
            if !wanted.contains(key) {
                map.remove(key)
                    .map_err(|err| format!("cradle punt map remove: {err} (F68/F74)"))?;
            }
        }
        for key in &wanted {
            map.insert(key, &1u8, 0)
                .map_err(|err| format!("cradle punt map insert: {err} (F68/F74)"))?;
        }
        Ok(())
    }

    fn set_local_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String> {
        self.ensure_loaded()?;
        let ebpf = self.ebpf.as_mut().expect("loaded above");
        let map = ebpf.map_mut(PUNT_MAC_MAP_NAME).ok_or_else(|| {
            format!("cradle punt object carries no {PUNT_MAC_MAP_NAME} map (F74)")
        })?;
        let mut map: aya::maps::HashMap<&mut aya::maps::MapData, [u8; 6], u8> =
            aya::maps::HashMap::try_from(map)
                .map_err(|err| format!("cradle punt MAC map shape: {err} (F74)"))?;
        let wanted: BTreeSet<[u8; 6]> = macs.iter().copied().collect();
        let present: Vec<[u8; 6]> = map
            .keys()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| format!("cradle punt MAC map readback: {err} (F74)"))?;
        for key in &present {
            if !wanted.contains(key) {
                map.remove(key)
                    .map_err(|err| format!("cradle punt MAC map remove: {err} (F74)"))?;
            }
        }
        for key in &wanted {
            map.insert(key, &1u8, 0)
                .map_err(|err| format!("cradle punt MAC map insert: {err} (F74)"))?;
        }
        Ok(())
    }

    fn set_routed_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String> {
        self.ensure_loaded()?;
        let ebpf = self.ebpf.as_mut().expect("loaded above");
        let map = ebpf.map_mut(PUNT_ROUTED_MAC_MAP_NAME).ok_or_else(|| {
            format!("cradle punt object carries no {PUNT_ROUTED_MAC_MAP_NAME} map (F76)")
        })?;
        let mut map: aya::maps::HashMap<&mut aya::maps::MapData, [u8; 6], u8> =
            aya::maps::HashMap::try_from(map)
                .map_err(|err| format!("cradle punt routed MAC map shape: {err} (F76)"))?;
        let wanted: BTreeSet<[u8; 6]> = macs.iter().copied().collect();
        let present: Vec<[u8; 6]> = map
            .keys()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| format!("cradle punt routed MAC map readback: {err} (F76)"))?;
        for key in &present {
            if !wanted.contains(key) {
                map.remove(key)
                    .map_err(|err| format!("cradle punt routed MAC map remove: {err} (F76)"))?;
            }
        }
        for key in &wanted {
            map.insert(key, &1u8, 0)
                .map_err(|err| format!("cradle punt routed MAC map insert: {err} (F76)"))?;
        }
        Ok(())
    }

    fn query_tcx(&mut self, interface: &str) -> Result<Vec<TcxProgram>, String> {
        let name = std::ffi::CString::new(interface).map_err(|_| {
            format!("cradle punt interface name {interface:?} is not a valid C string (F68)")
        })?;
        let (_revision, programs) = aya::programs::SchedClassifier::query_tcx(
            name.as_c_str(),
            aya::programs::TcAttachType::Ingress,
        )
        .map_err(|err| format!("cradle punt tcx query on {interface} failed: {err} (F68)"))?;
        Ok(programs
            .iter()
            .map(|info| TcxProgram {
                id: info.id(),
                name: String::from_utf8_lossy(info.name()).into_owned(),
            })
            .collect())
    }

    fn attached(&self) -> Vec<String> {
        self.links.keys().cloned().collect()
    }

    fn own_program_id(&self) -> Option<u32> {
        self.program_id
    }
}

/// Test [`PuntOps`]: records every call, holds a
/// scripted tcx chain per interface (attach puts our
/// program first, ahead of a scripted `cradle_tc`;
/// tests can script drift/foreign chains), and fails
/// calls whose record contains a needle.
#[derive(Debug)]
pub struct FakePuntOps {
    /// Recorded calls, in order (`preflight eth0,br1`,
    /// `attach eth0`, `map 192.168.50.1,fd00:50::1`,
    /// `detach eth0`, `query eth0`).
    pub calls: Vec<String>,
    /// Kernel release the preflight gate judges.
    pub kernel_release: String,
    attached: BTreeSet<String>,
    chains: BTreeMap<String, Vec<TcxProgram>>,
    failures: Vec<String>,
    /// Our program id in scripted chains.
    pub program_id: u32,
}

impl FakePuntOps {
    /// A fake on a tcx-capable kernel.
    pub fn new() -> Self {
        FakePuntOps {
            calls: Vec::new(),
            kernel_release: "7.0.0-48-generic".to_string(),
            attached: BTreeSet::new(),
            chains: BTreeMap::new(),
            failures: Vec::new(),
            program_id: 4242,
        }
    }

    /// Fails any call whose record contains `needle`.
    pub fn failing(mut self, needle: &str) -> Self {
        self.failures.push(needle.to_string());
        self
    }

    /// Scripts the chain `query_tcx` reports for
    /// `interface` until an attach/detach rewrites it.
    pub fn script_chain(mut self, interface: &str, chain: Vec<TcxProgram>) -> Self {
        self.chains.insert(interface.to_string(), chain);
        self
    }

    fn record(&mut self, call: String) -> Result<(), String> {
        self.calls.push(call.clone());
        if self.failures.iter().any(|needle| call.contains(needle)) {
            return Err(format!("fake punt failure: {call}"));
        }
        Ok(())
    }

    fn own(&self) -> TcxProgram {
        TcxProgram {
            id: self.program_id,
            name: PUNT_PROGRAM_NAME.to_string(),
        }
    }
}

impl Default for FakePuntOps {
    fn default() -> Self {
        Self::new()
    }
}

impl PuntOps for FakePuntOps {
    fn preflight(&mut self, desired: &CradlePunt) -> Result<(), String> {
        self.record(format!("preflight {}", desired.interfaces.join(",")))?;
        check_kernel(&self.kernel_release, desired)
    }

    fn attach(&mut self, interface: &str) -> Result<(), String> {
        self.record(format!("attach {interface}"))?;
        if self.attached.insert(interface.to_string()) {
            // First, ahead of whatever cradle holds.
            let own = self.own();
            let chain = self.chains.entry(interface.to_string()).or_insert_with(|| {
                vec![TcxProgram {
                    id: 777,
                    name: "cradle_tc".to_string(),
                }]
            });
            chain.retain(|program| program.name != PUNT_PROGRAM_NAME);
            chain.insert(0, own);
        }
        Ok(())
    }

    fn detach(&mut self, interface: &str) -> Result<(), String> {
        self.record(format!("detach {interface}"))?;
        self.attached.remove(interface);
        if let Some(chain) = self.chains.get_mut(interface) {
            let own = self.program_id;
            chain.retain(|program| program.id != own);
        }
        Ok(())
    }

    fn set_local_addresses(&mut self, addresses: &[IpAddr]) -> Result<(), String> {
        let rendered: Vec<String> = addresses.iter().map(|addr| addr.to_string()).collect();
        self.record(format!("map {}", rendered.join(",")))
    }

    fn set_local_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String> {
        let rendered: Vec<String> = macs
            .iter()
            .map(|mac| {
                mac.iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<Vec<_>>()
                    .join(":")
            })
            .collect();
        self.record(format!("macmap {}", rendered.join(",")))
    }

    fn set_routed_macs(&mut self, macs: &[[u8; 6]]) -> Result<(), String> {
        let rendered: Vec<String> = macs
            .iter()
            .map(|mac| {
                mac.iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<Vec<_>>()
                    .join(":")
            })
            .collect();
        self.record(format!("routedmacmap {}", rendered.join(",")))
    }

    fn query_tcx(&mut self, interface: &str) -> Result<Vec<TcxProgram>, String> {
        self.record(format!("query {interface}"))?;
        Ok(self.chains.get(interface).cloned().unwrap_or_default())
    }

    fn attached(&self) -> Vec<String> {
        self.attached.iter().cloned().collect()
    }

    fn own_program_id(&self) -> Option<u32> {
        Some(self.program_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn desired() -> CradlePunt {
        CradlePunt {
            interfaces: vec!["br1".to_string(), "eth1".to_string()],
            local_addresses: vec![
                IpAddr::from_str("192.168.50.1").unwrap(),
                IpAddr::from_str("fd00:50::1").unwrap(),
            ],
            svi_interfaces: vec!["br1".to_string()],
            local_macs: vec![[0x02, 0x00, 0x00, 0x00, 0x50, 0x01]],
            routed_interfaces: vec!["eth1".to_string()],
            routed_macs: vec![[0x02, 0x00, 0x00, 0x00, 0x99, 0x99]],
        }
    }

    #[test]
    fn embedded_object_parses_with_program_map_and_license() {
        // Object-parse verification (aya-obj, the same
        // parser the loader uses): the committed object
        // carries the classifier program, the BTF
        // .maps local-address hash (16-byte key), and
        // the GPL-compatible license string. Loading
        // into a kernel and live order/traffic are the
        // next tranche's proof, not this test's.
        let object = aya_obj::Object::parse(PUNT_OBJECT).expect("object parses");
        assert_eq!(object.license.to_str().unwrap(), "Dual MIT/GPL");
        let program = object
            .programs
            .get(PUNT_PROGRAM_NAME)
            .expect("punt program present");
        assert!(
            format!("{:?}", program.section).contains("SchedClassifier"),
            "{:?}",
            program.section
        );
        let map = object.maps.get(PUNT_MAP_NAME).expect("local map present");
        assert_eq!(map.key_size(), 16, "{map:?}");
        assert_eq!(map.value_size(), 1, "{map:?}");
        assert_eq!(map.max_entries(), PUNT_MAP_CAPACITY as u32, "{map:?}");
        let mac_map = object
            .maps
            .get(PUNT_MAC_MAP_NAME)
            .expect("SVI MAC map present");
        assert_eq!(mac_map.key_size(), 6, "{mac_map:?}");
        assert_eq!(mac_map.max_entries(), PUNT_MAC_MAP_CAPACITY as u32);
        let routed_map = object
            .maps
            .get(PUNT_ROUTED_MAC_MAP_NAME)
            .expect("routed MAC map present (F76)");
        assert_eq!(routed_map.key_size(), 6, "{routed_map:?}");
        assert_eq!(routed_map.max_entries(), PUNT_MAC_MAP_CAPACITY as u32);
    }

    #[test]
    fn kernel_gate_names_old_kernels_only_when_desired() {
        assert_eq!(parse_kernel_release("7.0.0-48-generic").unwrap(), (7, 0));
        assert_eq!(parse_kernel_release("6.6.1").unwrap(), (6, 6));
        assert!(parse_kernel_release("unknown").is_err());
        assert!(check_kernel("6.6.0", &desired()).is_ok());
        let err = check_kernel("6.5.9", &desired()).unwrap_err();
        assert!(err.contains("6.6") && err.contains("eth1"), "{err}");
        // Retraction never gates.
        assert!(check_kernel("5.15.0", &CradlePunt::default()).is_ok());
        assert!(check_kernel("garbage", &CradlePunt::default()).is_ok());
    }

    #[test]
    fn local_keys_match_the_ebpf_lookup_bytes() {
        assert_eq!(
            local_key(IpAddr::from_str("192.168.50.1").unwrap()),
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 192, 168, 50, 1]
        );
        let mut key = [0u8; 16];
        key[0] = 0xfd;
        key[3] = 0x50;
        key[15] = 1;
        assert_eq!(local_key(IpAddr::from_str("fd00:50::1").unwrap()), key);
    }

    #[test]
    fn order_judgement_covers_ok_missing_foreign_and_drift() {
        let own = TcxProgram {
            id: 1,
            name: PUNT_PROGRAM_NAME.to_string(),
        };
        let cradle = TcxProgram {
            id: 2,
            name: "cradle_tc".to_string(),
        };
        assert_eq!(
            judge_order(&[own.clone(), cradle.clone()], Some(1)),
            OrderVerdict::Ok
        );
        assert_eq!(
            judge_order(std::slice::from_ref(&cradle), Some(1)),
            OrderVerdict::Missing
        );
        assert_eq!(judge_order(&[], Some(1)), OrderVerdict::Missing);
        let foreign = TcxProgram {
            id: 9,
            name: PUNT_PROGRAM_NAME.to_string(),
        };
        assert_eq!(
            judge_order(&[foreign.clone(), cradle.clone()], Some(1)),
            OrderVerdict::Foreign { id: 9 }
        );
        // Before our first load, a same-name program is
        // foreign by construction only when an id is
        // known to differ; with no id the name judges.
        assert_eq!(judge_order(&[foreign], None), OrderVerdict::Ok);
        assert_eq!(
            judge_order(&[cradle, own], Some(1)),
            OrderVerdict::NotFirst {
                preceding: "cradle_tc".to_string()
            }
        );
    }

    #[test]
    fn convergence_attaches_map_first_and_detaches_stale() {
        let mut ops = FakePuntOps::new();
        converge_punt(&mut ops, &desired()).unwrap();
        assert_eq!(
            ops.calls,
            [
                "preflight br1,eth1",
                "map 192.168.50.1,fd00:50::1",
                "macmap 02:00:00:00:50:01",
                "routedmacmap 02:00:00:00:99:99",
                "attach br1",
                "attach eth1",
                "query br1",
                "query eth1",
            ]
        );
        // Re-convergence re-asserts attach (the prod
        // seam no-ops a held link; the order verify is
        // what catches drift) and detaches nothing.
        ops.calls.clear();
        converge_punt(&mut ops, &desired()).unwrap();
        assert!(
            !ops.calls.iter().any(|call| call.starts_with("detach")),
            "{:?}",
            ops.calls
        );
        // Empty desired detaches everything, gates
        // nothing (old kernel included).
        ops.kernel_release = "5.15.0".to_string();
        ops.calls.clear();
        converge_punt(&mut ops, &CradlePunt::default()).unwrap();
        assert_eq!(ops.calls, ["detach br1", "detach eth1"]);
        assert!(ops.attached().is_empty());
    }

    #[test]
    fn finish_repairs_drift_and_names_foreign_punts() {
        // Drift: cradle ahead of us. Finish re-attaches
        // at first and re-judges.
        let mut ops = FakePuntOps::new().script_chain(
            "eth1",
            vec![
                TcxProgram {
                    id: 777,
                    name: "cradle_tc".to_string(),
                },
                TcxProgram {
                    id: 4242,
                    name: PUNT_PROGRAM_NAME.to_string(),
                },
            ],
        );
        ops.attached.insert("eth1".to_string());
        let one = CradlePunt {
            interfaces: vec!["eth1".to_string()],
            ..CradlePunt::default()
        };
        finish_punt(&mut ops, &one).unwrap();
        assert_eq!(
            ops.calls,
            ["query eth1", "detach eth1", "attach eth1", "query eth1"]
        );
        // Foreign: named, never displaced.
        let mut ops = FakePuntOps::new().script_chain(
            "eth1",
            vec![TcxProgram {
                id: 9999,
                name: PUNT_PROGRAM_NAME.to_string(),
            }],
        );
        let err = finish_punt(&mut ops, &one).unwrap_err();
        assert!(err.contains("foreign") && err.contains("9999"), "{err}");
    }

    #[test]
    fn preflight_refuses_oversized_local_set_and_old_kernel() {
        let mut ops = FakePuntOps::new();
        let mut big = desired();
        big.local_addresses = (0..=PUNT_MAP_CAPACITY)
            .map(|index| IpAddr::from([10, (index >> 8) as u8, index as u8, 1]))
            .collect();
        let err = preflight_punt(&mut ops, &big).unwrap_err();
        assert!(err.contains("capacity"), "{err}");
        assert!(
            ops.calls.is_empty(),
            "refused before the seam: {:?}",
            ops.calls
        );
        ops.kernel_release = "6.1.0".to_string();
        let err = converge_punt(&mut ops, &desired()).unwrap_err();
        assert!(err.contains("tcx"), "{err}");
    }

    #[test]
    fn normalised_sorts_and_deduplicates() {
        let punt = CradlePunt {
            interfaces: vec!["eth1".into(), "br1".into(), "eth1".into()],
            local_addresses: vec![
                IpAddr::from_str("fd00:50::1").unwrap(),
                IpAddr::from_str("192.168.50.1").unwrap(),
                IpAddr::from_str("fd00:50::1").unwrap(),
            ],
            svi_interfaces: vec!["br1".into(), "br1".into()],
            local_macs: vec![[2, 0, 0, 0, 0x50, 1], [2, 0, 0, 0, 0x50, 1]],
            routed_interfaces: vec!["eth1".into(), "eth1".into()],
            routed_macs: vec![[2, 0, 0, 0, 0x99, 0x99], [2, 0, 0, 0, 0x99, 0x99]],
        }
        .normalised();
        assert_eq!(punt.interfaces, ["br1", "eth1"]);
        assert_eq!(punt.local_addresses.len(), 2);
        assert_eq!(punt.svi_interfaces, ["br1"]);
        assert_eq!(punt.local_macs.len(), 1);
        assert_eq!(punt.routed_interfaces, ["eth1"]);
        assert_eq!(punt.routed_macs.len(), 1);
        assert_eq!(parse_mac("02:00:00:00:50:01"), Some([2, 0, 0, 0, 0x50, 1]));
        assert_eq!(parse_mac("02:00:00:00:50"), None);
        assert_eq!(parse_mac("zz:00:00:00:50:01"), None);
        // Serde round-trip: the plan section persists.
        let text = serde_json::to_string(&punt).unwrap();
        assert_eq!(serde_json::from_str::<CradlePunt>(&text).unwrap(), punt);
        assert_eq!(
            serde_json::from_str::<CradlePunt>("{}").unwrap(),
            CradlePunt::default()
        );
    }
}
