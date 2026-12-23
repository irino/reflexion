// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plugin state: the `ml-core` engine plus the bookkeeping
//! the plugin needs around it.
//!
//! D2 accessed this state only from the control plane (CLI
//! and binary-API handlers, main thread, barrier held). D3
//! puts the data path on it too. The design (section 4)
//! calls for barrier writes and lock-free per-worker reads
//! with counter shards; the simplest correct step from here
//! is one mutex, taken by the node once per frame and by the
//! control plane per operation. A worker holds it only for
//! the duration of a frame dispatch, and the control plane
//! runs with the barrier held (workers parked between
//! dispatches), so the lock can delay a CLI/API operation by
//! at most one in-flight frame and never deadlocks. The cost
//! is that parallel workers serialise on the decision - a
//! deliberate D3 simplification, recorded in design
//! section 4, to be revisited if multilink throughput on
//! many-core workers ever becomes a concern.

use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::{LazyLock, Mutex};

use ml_core::{CarrierFeed, Engine, Family, Quality, Rng};

use crate::shim::LinkDpo;

/// The key of the link-DPO table: exactly the `ml-core`
/// link triple, so a decision's link index resolves to its
/// DPO without a parallel ordering to keep in sync (link
/// indexes shift when a link is deleted; triples do not).
/// The next hop is an `IpAddr`: a link's family is its
/// next hop's family.
pub type LinkKey = (Vec<u8>, IpAddr, u32);

pub struct PluginState {
    pub engine: Engine,
    /// Randomness for load-balancing selections in
    /// `Engine::decide`; seeded once at load.
    pub rng: Rng,
    /// Policy IDs currently programmed. `ml-core` keys
    /// policies in a map without an enumeration accessor, so
    /// the plugin tracks the ID set itself for dumps.
    pub policy_ids: BTreeSet<u32>,
    /// Interfaces with at least one policy attached on the
    /// ip4 arc (the feature is enabled exactly on these).
    pub attach_ifs: BTreeSet<u32>,
    /// Interfaces with at least one policy attached on the
    /// ip6 arc (the IPv6 extension's counterpart of
    /// `attach_ifs`; the feature is enabled per arc, so the
    /// two sets are independent).
    pub attach6_ifs: BTreeSet<u32>,
    /// Last quality values fed per (interface, family),
    /// so the CLI's partial `fwabf quality` updates can
    /// merge with what the monitors reported before.
    /// Per family since F57: one interface's two
    /// gateways are distinct probe targets.
    pub quality: HashMap<(u32, Family), Quality>,
    /// Forwarding DPO handle per programmed link, built by
    /// the shim at link add and released at link delete.
    /// The current DPO index / next-node pair stays in the
    /// shim (swapped there by FIB back-walk, F52) and is
    /// read per packet under this state lock.
    pub link_dpos: HashMap<LinkKey, LinkDpo>,
    /// ACL lookup context per policy (policies carrying an
    /// `acl_index`), allocated at policy add.
    pub acl_contexts: HashMap<u32, u32>,
    /// Whether the ACL plugin's method table has been
    /// initialised. Retried on every policy add until it
    /// succeeds; while false, ACL-carrying policies never
    /// match (the same outcome as a policy whose ACL does
    /// not exist).
    pub acl_ready: bool,
    /// Fed host-carrier states (carrier-down failover):
    /// ANDed into the hardware link flag the datapath
    /// supplies the engine while fresh; see
    /// `ml_core::CarrierFeed`.
    pub carrier_feed: CarrierFeed,
    /// Monotonic epoch for carrier-feed timestamps.
    pub epoch: std::time::Instant,
}

impl PluginState {
    fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x2545_f491_4f6c_dd1d)
            ^ 0x9e37_79b9_7f4a_7c15;
        PluginState {
            engine: Engine::new(),
            rng: Rng::new(seed),
            policy_ids: BTreeSet::new(),
            attach_ifs: BTreeSet::new(),
            attach6_ifs: BTreeSet::new(),
            quality: HashMap::new(),
            link_dpos: HashMap::new(),
            acl_contexts: HashMap::new(),
            acl_ready: false,
            carrier_feed: CarrierFeed::new(),
            epoch: std::time::Instant::now(),
        }
    }
}

static STATE: LazyLock<Mutex<PluginState>> = LazyLock::new(|| Mutex::new(PluginState::new()));

impl PluginState {
    /// Milliseconds on the state's monotonic clock (the
    /// carrier feed's timestamp base).
    pub fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }
}

/// Runs `f` against the plugin state.
pub fn with_state<R>(f: impl FnOnce(&mut PluginState) -> R) -> R {
    let mut guard = STATE.lock().expect("multilink plugin state poisoned");
    f(&mut guard)
}
