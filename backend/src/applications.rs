// SPDX-License-Identifier: Apache-2.0
//! The application catalogue feed.
//!
//! The fork keeps no local seed for its application store:
//! a periodic task (`periodic/applications.js`, driving
//! `deviceLogic/ApplicationsUpdateManager.pollApplications`)
//! fetches a JSON file (the `applicationsUrl` setting,
//! `APPLICATIONS_URL`) once at startup and then hourly, and
//! upserts its entries into the catalogue collection keyed
//! by `identifier`, stamping each with the file's
//! `meta.time` as `repositoryTime`. Entries whose stored
//! `repositoryTime` already matches are skipped, entries
//! that disappear from the file are never deleted, and a
//! failed fetch is only logged — the catalogue simply stays
//! as it was. This module is that task; [`crate::generic`]'s
//! appstore handlers read the collection it maintains.

use crate::auth;
use crate::store::{DocRecord, Store};
use serde_json::Value;
use std::time::Duration;

/// The catalogue collection (global: no organization or
/// account scope, as in the fork, whose `GET /api/appstore`
/// reads the whole store).
pub const CATALOG_COLLECTION: &str = "appstoreCatalog";

/// One catalogue poll: fetch the file and upsert its
/// entries. Best effort throughout — every failure is
/// logged and leaves the stored catalogue untouched.
pub async fn poll_applications(store: &Store, url: &str) {
    if url.is_empty() {
        return;
    }
    let body = match fetch_catalogue(url).await {
        Ok(body) => body,
        Err(err) => {
            eprintln!("[applications] failed to query applications file: {err}");
            return;
        }
    };
    if let Err(err) = upsert_catalogue(store, &body).await {
        eprintln!("[applications] failed to update the catalogue: {err}");
    }
}

/// Fetches and parses the catalogue file, with the fork's
/// three attempts (`fetchUtils.fetchWithRetry`).
async fn fetch_catalogue(url: &str) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| err.to_string())?;
    let mut last_error = String::new();
    for _ in 0..3 {
        match client.get(url).send().await {
            Ok(response) => match response.error_for_status() {
                Ok(response) => {
                    return response
                        .json::<Value>()
                        .await
                        .map_err(|err| err.to_string());
                }
                Err(err) => last_error = err.to_string(),
            },
            Err(err) => last_error = err.to_string(),
        }
    }
    Err(last_error)
}

/// Upserts one fetched catalogue file into the store.
async fn upsert_catalogue(store: &Store, body: &Value) -> Result<(), String> {
    let repository_time = body
        .get("meta")
        .and_then(|meta| meta.get("time"))
        .cloned()
        .unwrap_or(Value::Null);
    let entries = body
        .get("applications")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let existing = store
        .list_docs(CATALOG_COLLECTION, "", "")
        .await
        .map_err(|err| err.to_string())?;
    for entry in &entries {
        let Some(identifier) = entry.get("identifier").and_then(Value::as_str) else {
            continue;
        };
        let mut payload = entry.clone();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("repositoryTime".to_string(), repository_time.clone());
        }
        match existing
            .iter()
            .find(|doc| doc.payload.get("identifier").and_then(Value::as_str) == Some(identifier))
        {
            Some(doc) if doc.payload.get("repositoryTime") == Some(&repository_time) => {
                // Unchanged repository: the fork skips the entry.
            }
            Some(doc) => {
                let updated = DocRecord {
                    id: doc.id.clone(),
                    collection: CATALOG_COLLECTION.to_string(),
                    org_id: String::new(),
                    account_id: String::new(),
                    payload,
                };
                store
                    .replace_doc(&updated)
                    .await
                    .map_err(|err| err.to_string())?;
            }
            None => {
                let doc = DocRecord {
                    id: auth::new_id(),
                    collection: CATALOG_COLLECTION.to_string(),
                    org_id: String::new(),
                    account_id: String::new(),
                    payload,
                };
                store
                    .insert_doc(&doc)
                    .await
                    .map_err(|err| err.to_string())?;
            }
        }
    }
    Ok(())
}

/// Spawns the catalogue task: one poll immediately, then
/// one every hour (the fork's `check_applications` period).
pub fn spawn_poller(state: std::sync::Arc<crate::app::AppState>) {
    tokio::spawn(async move {
        let url = state
            .config
            .get_string("applicationsUrl")
            .unwrap_or_default();
        let mut ticker = tokio::time::interval(Duration::from_secs(3600));
        loop {
            ticker.tick().await;
            poll_applications(&state.store, &url).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serves one fixed JSON body to every GET, counting
    /// the requests.
    fn catalogue_server(body: String) -> (String, std::sync::Arc<std::sync::Mutex<usize>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(stream) => stream,
                    Err(_) => break,
                };
                *counted.lock().unwrap() += 1;
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{port}/applications.json"), hits)
    }

    async fn test_store() -> Store {
        let store = Store::connect("sqlite::memory:").await.unwrap();
        store.init_doc_schema().await.unwrap();
        store
    }

    fn catalogue_file(time: i64, name: &str) -> String {
        json!({
            "meta": { "time": time },
            "applications": [{
                "name": name,
                "description": "Remote access VPN",
                "identifier": "com.flexiwan.remotevpn",
                "versions": [{
                    "version": "1.2",
                    "components": { "agent": {}, "client": { "version": "1.2" } },
                }],
                "creator": "flexiWAN",
            }],
        })
        .to_string()
    }

    #[tokio::test]
    async fn poll_upserts_by_identifier_and_skips_unchanged() {
        let store = test_store().await;
        let (url, hits) = catalogue_server(catalogue_file(100, "Remote VPN"));
        poll_applications(&store, &url).await;
        let docs = store.list_docs(CATALOG_COLLECTION, "", "").await.unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].payload["identifier"], "com.flexiwan.remotevpn");
        assert_eq!(docs[0].payload["repositoryTime"], 100);
        let first_id = docs[0].id.clone();

        // Same repository time: the entry is skipped, the
        // document is untouched even though the name differs.
        let (url, _) = catalogue_server(catalogue_file(100, "Renamed VPN"));
        poll_applications(&store, &url).await;
        let docs = store.list_docs(CATALOG_COLLECTION, "", "").await.unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].id, first_id);
        assert_eq!(docs[0].payload["name"], "Remote VPN");

        // A newer repository time updates the same document.
        let (url, _) = catalogue_server(catalogue_file(101, "Renamed VPN"));
        poll_applications(&store, &url).await;
        let docs = store.list_docs(CATALOG_COLLECTION, "", "").await.unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].id, first_id);
        assert_eq!(docs[0].payload["name"], "Renamed VPN");
        assert_eq!(docs[0].payload["repositoryTime"], 101);
        assert_eq!(*hits.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn failed_poll_leaves_the_catalogue_alone() {
        let store = test_store().await;
        // Nothing listens on this port: every attempt fails.
        poll_applications(&store, "http://127.0.0.1:9/applications.json").await;
        let docs = store.list_docs(CATALOG_COLLECTION, "", "").await.unwrap();
        assert!(docs.is_empty());
    }
}
