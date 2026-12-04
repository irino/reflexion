// SPDX-License-Identifier: Apache-2.0
//! Login session state and its persistence.
//!
//! A [`Session`] is everything the UI needs to resume work after a page
//! reload: the backend base URL, the JWT obtained at login, and the user
//! display name. Persistence goes through the [`SessionStore`] trait so
//! tests and non-web builds can use [`MemoryStore`], while the web build
//! uses browser local storage ([`LocalStorageStore`]).

use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// An authenticated session with one backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Base URL of the backend the session belongs to.
    pub base_url: String,
    /// JWT returned by the backend in the `Refresh-JWT` header at login.
    pub token: String,
    /// Display name of the logged-in user.
    pub user_name: String,
    /// Identifier of the organization selected as default, when known.
    ///
    /// A few endpoints (notification settings, notification updates)
    /// take the organization as an explicit parameter, so the UI
    /// remembers which organization was created or selected. Sessions
    /// stored before this field existed load with `None`.
    #[serde(default)]
    pub org_id: Option<String>,
}

/// Storage backend for the login [`Session`].
pub trait SessionStore {
    /// Returns the stored session, if any.
    fn load(&self) -> Option<Session>;
    /// Stores (or replaces) the current session.
    fn save(&self, session: &Session);
    /// Removes any stored session.
    fn clear(&self);
}

/// In-memory [`SessionStore`]; the session is lost when the process ends.
///
/// Used on non-web platforms and in tests.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<Option<Session>>,
}

impl MemoryStore {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SessionStore for MemoryStore {
    fn load(&self) -> Option<Session> {
        self.inner.lock().ok().and_then(|guard| guard.clone())
    }

    fn save(&self, session: &Session) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some(session.clone());
        }
    }

    fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

/// [`SessionStore`] backed by the browser's local storage.
///
/// Available with the `web` feature. Storage failures (for example a
/// browser that denies access) degrade gracefully to "no session".
#[cfg(feature = "web")]
#[derive(Debug, Default)]
pub struct LocalStorageStore;

#[cfg(feature = "web")]
impl LocalStorageStore {
    /// Key under which the serialized session is stored.
    const KEY: &'static str = "reflexion.session";

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    }
}

#[cfg(feature = "web")]
impl SessionStore for LocalStorageStore {
    fn load(&self) -> Option<Session> {
        let raw = Self::storage()?.get_item(Self::KEY).ok().flatten()?;
        serde_json::from_str(&raw).ok()
    }

    fn save(&self, session: &Session) {
        if let (Some(storage), Ok(raw)) = (Self::storage(), serde_json::to_string(session)) {
            let _ = storage.set_item(Self::KEY, &raw);
        }
    }

    fn clear(&self) {
        if let Some(storage) = Self::storage() {
            let _ = storage.remove_item(Self::KEY);
        }
    }
}

/// Returns the platform's default session store.
///
/// Local storage on the web, in-memory storage elsewhere.
pub fn default_store() -> Box<dyn SessionStore> {
    #[cfg(feature = "web")]
    {
        Box::new(LocalStorageStore)
    }
    #[cfg(not(feature = "web"))]
    {
        Box::new(MemoryStore::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session() -> Session {
        Session {
            base_url: "https://localhost:3443".to_string(),
            token: "header.payload.signature".to_string(),
            user_name: "Ansible".to_string(),
            org_id: None,
        }
    }

    #[test]
    fn memory_store_round_trips_a_session() {
        let store = MemoryStore::new();
        assert_eq!(store.load(), None);

        store.save(&sample_session());
        assert_eq!(store.load(), Some(sample_session()));

        store.clear();
        assert_eq!(store.load(), None);
    }

    #[test]
    fn legacy_session_without_org_id_still_loads() {
        // Sessions persisted before org_id existed must not be dropped.
        let raw = r#"{"base_url":"https://localhost:3443","token":"t","user_name":"A"}"#;
        let parsed: Session = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.org_id, None);
    }

    #[test]
    fn session_survives_json_round_trip() {
        // LocalStorageStore persists sessions as JSON; the shape must be stable.
        let session = sample_session();
        let raw = serde_json::to_string(&session).unwrap();
        let parsed: Session = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, session);
    }
}
