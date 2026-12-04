//! Plugin state: the `ml-core` engine plus the bookkeeping
//! the plugin needs around it.
//!
//! All of this is control-plane state. In D2 every access
//! happens from CLI or binary-API handlers, which run on the
//! VPP main thread with the barrier held, so a plain mutex is
//! never contended; it exists to make the shared state
//! `Sync`. D3 puts the data path on this state too and will
//! revisit the access pattern (the design calls for barrier
//! writes and lock-free per-worker reads there).

use std::collections::{BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};

use ml_core::{Engine, Quality, Rng};

pub struct PluginState {
    pub engine: Engine,
    /// Randomness for load-balancing selections in
    /// `Engine::decide` (D3); seeded once at load.
    #[allow(dead_code)]
    pub rng: Rng,
    /// Policy IDs currently programmed. `ml-core` keys
    /// policies in a map without an enumeration accessor, so
    /// the plugin tracks the ID set itself for dumps.
    pub policy_ids: BTreeSet<u32>,
    /// Interfaces with at least one attached policy (the
    /// feature is enabled exactly on these).
    pub attach_ifs: BTreeSet<u32>,
    /// Last quality values fed per interface, so the CLI's
    /// partial `fwabf quality` updates can merge with what
    /// the monitors reported before.
    pub quality: HashMap<u32, Quality>,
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
            quality: HashMap::new(),
        }
    }
}

static STATE: LazyLock<Mutex<PluginState>> = LazyLock::new(|| Mutex::new(PluginState::new()));

/// Runs `f` against the plugin state.
pub fn with_state<R>(f: impl FnOnce(&mut PluginState) -> R) -> R {
    let mut guard = STATE.lock().expect("multilink plugin state poisoned");
    f(&mut guard)
}
