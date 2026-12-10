// SPDX-License-Identifier: AGPL-3.0-or-later
//! The local configure store: the desired state owned by
//! the `configure` command tree (AG-05), as opposed to the
//! configuration the backend pushes.
//!
//! The original fwagent's `configure` commands are
//! imperative RPC calls into the running daemon: they create
//! and delete router interfaces and spans in VPP on the
//! spot, and nothing about them is recorded in the device
//! configuration flexiManage owns — the next configuration
//! the backend sends rebuilds the router without them.
//!
//! This agent has one applier of configuration, the sync
//! engine, so the tree cannot work that way. Instead the
//! store holds the tree's requests (the `add-local-*` verbs
//! of the translation layer) as a small request set in the
//! state directory, and a `configure` command converges the
//! union of the applied (backend) request set and this
//! store through the same sync engine the channel uses.
//! The precedence falls out of that shape and is deliberate:
//!
//! - a backend `sync-device` push supersedes the local
//!   slice entirely — the engine diffs it away and the
//!   channel clears this store (see [`crate::client`]);
//! - backend incremental jobs merge into the applied set
//!   without touching local entities, so local configuration
//!   survives them, as the original's survived everything
//!   short of a configuration rebuild.
//!
//! The store also allocates the VPP tap ids of locally
//! created interfaces: the id is carried in the request
//! itself (`tap_id`), so translation is deterministic and
//! a delete request can name the exact interface its create
//! made, whichever set either appears in.

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The state-dir file holding the local configure store.
pub const LOCAL_REQUESTS_FILE: &str = "local-requests.json";

/// The local configure store: the tree's request set plus
/// the tap-id counter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalStore {
    /// Next VPP tap id to allocate (`tap<N>`); persisted so
    /// ids are never reused while their create is recorded.
    pub next_tap_id: u64,
    /// The store's requests (`add-local-*` verbs only).
    pub requests: Vec<Value>,
}

impl LocalStore {
    /// Allocates the next tap id.
    pub fn alloc_tap_id(&mut self) -> u64 {
        let id = self.next_tap_id;
        self.next_tap_id += 1;
        id
    }

    /// Finds a stored request by entity key.
    pub fn find(&self, key: &str) -> Option<&Value> {
        self.requests
            .iter()
            .find(|request| crate::sync::entity_key(request) == key)
    }

    /// Inserts or replaces a request, keyed by its entity
    /// (the original's create recreates an existing
    /// interface, so a repeated create replaces).
    pub fn upsert(&mut self, request: Value) {
        let key = crate::sync::entity_key(&request);
        match self
            .requests
            .iter()
            .position(|existing| crate::sync::entity_key(existing) == key)
        {
            Some(pos) => self.requests[pos] = request,
            None => self.requests.push(request),
        }
    }

    /// Removes and returns the request with `key`, if any.
    pub fn take(&mut self, key: &str) -> Option<Value> {
        let pos = self
            .requests
            .iter()
            .position(|request| crate::sync::entity_key(request) == key)?;
        Some(self.requests.remove(pos))
    }
}

/// Whether a request belongs to the local slice (an
/// `add-local-*` verb — the verbs only the configure tree
/// produces).
pub fn is_local_request(request: &Value) -> bool {
    request
        .get("message")
        .and_then(Value::as_str)
        .is_some_and(|verb| verb.starts_with("add-local-"))
}

/// The desired set a configure command converges: the
/// applied set with its local slice replaced by the
/// store's content. Backend entities pass through
/// untouched; the store is the single source of truth for
/// the local slice, so a store edit (or a store the
/// channel cleared) is exactly what the next converge
/// applies.
pub fn merge_with_store(applied: &[Value], store: &LocalStore) -> Vec<Value> {
    let mut out: Vec<Value> = applied
        .iter()
        .filter(|request| !is_local_request(request))
        .cloned()
        .collect();
    out.extend(store.requests.iter().cloned());
    out
}

fn store_path(state_dir: &Path) -> PathBuf {
    state_dir.join(LOCAL_REQUESTS_FILE)
}

/// Converges the union of the applied (backend)
/// request set and `store` — plus one-shot `extra`
/// requests, the delete branches' teardown carriers —
/// through `engine`. The one converge behind every
/// local desired-state edit: the `configure` tree
/// (AG-05) and the applications subsystem's VPP
/// wiring (AG-06) both drive the sync engine exactly
/// this way, so a local edit can never become a
/// second applier.
pub fn converge(
    engine: &crate::sync::SyncEngine,
    store: &LocalStore,
    extra: &[Value],
) -> Result<crate::sync::SyncReport, String> {
    let applied = engine
        .applier()
        .applied_state()
        .map_err(|err| format!("cannot read the applied state: {err}"))?
        .map(|state| state.requests)
        .unwrap_or_default();
    let mut desired = merge_with_store(&applied, store);
    desired.extend(extra.iter().cloned());
    engine.sync(&desired, false)
}

/// Loads the store; an absent file is an empty store.
pub fn load(state_dir: &Path) -> Result<LocalStore, String> {
    let path = store_path(state_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(LocalStore::default()),
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|err| format!("cannot parse {}: {err}", path.display()))?;
    let next_tap_id = value
        .get("next_tap_id")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let requests = value
        .get("requests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(LocalStore {
        next_tap_id,
        requests,
    })
}

/// Persists the store with the stage + fsync + rename
/// discipline the other state stores use.
pub fn save(state_dir: &Path, store: &LocalStore) -> Result<(), String> {
    fs::create_dir_all(state_dir)
        .map_err(|err| format!("cannot create {}: {err}", state_dir.display()))?;
    let value = json!({
        "next_tap_id": store.next_tap_id,
        "requests": store.requests,
    });
    let text = serde_json::to_string_pretty(&value)
        .map_err(|err| format!("cannot serialize the local configure store: {err}"))?;
    let staging = state_dir.join("local-requests-staging.json");
    let target = store_path(state_dir);
    let write = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&staging)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&staging, &target)
    })();
    write.map_err(|err| format!("cannot persist {}: {err}", target.display()))
}

/// Removes the store (a backend configuration push
/// superseding the local slice). An absent store is fine.
pub fn clear(state_dir: &Path) -> Result<(), String> {
    match fs::remove_file(store_path(state_dir)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "cannot remove {}: {err}",
            store_path(state_dir).display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn local_iface(dev_id: &str, tap_id: u64) -> Value {
        json!({
            "entity": "agent",
            "message": "add-local-interface",
            "params": { "dev_id": dev_id, "tap_id": tap_id, "addr": "10.0.0.1/24" },
        })
    }

    #[test]
    fn store_roundtrips_through_the_state_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap(), LocalStore::default());
        let mut store = LocalStore::default();
        let id = store.alloc_tap_id();
        store.upsert(local_iface("pci:0000:00:08.0", id));
        save(dir.path(), &store).unwrap();
        let back = load(dir.path()).unwrap();
        assert_eq!(back, store);
        assert_eq!(back.next_tap_id, 1);
        clear(dir.path()).unwrap();
        assert_eq!(load(dir.path()).unwrap(), LocalStore::default());
        // Clearing an absent store is fine.
        clear(dir.path()).unwrap();
    }

    #[test]
    fn upsert_replaces_by_entity_and_take_removes() {
        let mut store = LocalStore::default();
        store.upsert(local_iface("pci:1", 0));
        store.upsert(local_iface("pci:1", 0));
        assert_eq!(store.requests.len(), 1);
        let mut changed = local_iface("pci:1", 0);
        changed["params"]["addr"] = json!("10.0.0.2/24");
        store.upsert(changed);
        assert_eq!(store.requests.len(), 1);
        assert_eq!(store.requests[0]["params"]["addr"], "10.0.0.2/24");
        assert!(store.find("local-interface:pci:1").is_some());
        assert!(store.take("local-interface:pci:1").is_some());
        assert!(store.take("local-interface:pci:1").is_none());
        assert!(store.requests.is_empty());
    }

    #[test]
    fn merge_replaces_only_the_local_slice() {
        let backend = vec![
            json!({"entity": "agent", "message": "add-interface", "params": {"dev_id": "pci:9"}}),
            local_iface("pci:stale", 3),
        ];
        let mut store = LocalStore::default();
        store.upsert(local_iface("pci:1", 0));
        let merged = merge_with_store(&backend, &store);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0]["message"], "add-interface");
        assert_eq!(merged[1]["params"]["dev_id"], "pci:1");
        // An empty store strips the local slice entirely:
        // the shape of a backend push superseding it.
        let merged = merge_with_store(&backend, &LocalStore::default());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0]["message"], "add-interface");
    }
}
