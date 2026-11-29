//! Spike 1(a): sqlx runtime queries + hand-written repository layer.
//!
//! One repository implementation runs on both SQLite and PostgreSQL via
//! `sqlx::AnyPool` (driver chosen from the URL scheme at connect time).
//!
//! Friction discovered while writing this (sqlx 0.8.6):
//! * `AnyPool` no longer reports which backend it connected to:
//!   `AnyKind` is deprecated ("not used or returned by any API"), so the
//!   repository parses the backend from the URL itself and carries a
//!   dialect flag.
//! * `sqlx::types::Json<Value>` has no `Type<Any>`/`Decode<Any>` impls,
//!   so through Any the payload must travel as a serialized `String`
//!   (bind `serde_json::to_string`, decode `String`, parse). Typed
//!   per-driver pools do support `Json<Value>` natively.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::any::AnyRow;
use sqlx::{AnyPool, Row};

/// One flexiWAN-style document: extracted key columns + JSON payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Organization {
    pub id: String,
    pub name: String,
    pub account_id: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    Postgres,
    Sqlite,
}

pub struct OrgRepo {
    pool: AnyPool,
    backend: Backend,
}

impl OrgRepo {
    pub async fn connect(url: &str) -> Result<Self> {
        sqlx::any::install_default_drivers();
        let backend = if url.starts_with("postgres") {
            Backend::Postgres
        } else {
            Backend::Sqlite
        };
        // NOTE: with `sqlite::memory:`, every pooled connection is a
        // separate database, so an in-memory pool must be capped at 1.
        let pool = if url.contains(":memory:") {
            sqlx::any::AnyPoolOptions::new()
                .max_connections(1)
                .connect(url)
                .await?
        } else {
            AnyPool::connect(url).await?
        };
        Ok(Self { pool, backend })
    }

    /// DIALECT LEAK #1: column type for the payload differs
    /// (PostgreSQL JSONB vs SQLite TEXT holding JSON text).
    pub async fn migrate(&self) -> Result<()> {
        let ddl = match self.backend {
            Backend::Postgres => {
                "CREATE TABLE IF NOT EXISTS organizations (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    account_id TEXT NOT NULL,
                    payload JSONB NOT NULL
                )"
            }
            Backend::Sqlite => {
                "CREATE TABLE IF NOT EXISTS organizations (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    account_id TEXT NOT NULL,
                    payload TEXT NOT NULL
                )"
            }
        };
        sqlx::query(ddl).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn insert(&self, org: &Organization) -> Result<()> {
        sqlx::query(
            "INSERT INTO organizations (id, name, account_id, payload) VALUES (?, ?, ?, ?)",
        )
        .bind(&org.id)
        .bind(&org.name)
        .bind(&org.account_id)
        .bind(serde_json::to_string(&org.payload)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// DIALECT LEAK #2: upsert. Both dialects accept
    /// `ON CONFLICT ... DO UPDATE`, but the excluded-row qualifier is
    /// `EXCLUDED` on PostgreSQL and `excluded` on SQLite, and sqlx-Any
    /// cannot type-check either spelling, so the branch stays manual.
    pub async fn upsert(&self, org: &Organization) -> Result<()> {
        let sql = match self.backend {
            Backend::Postgres => {
                "INSERT INTO organizations (id, name, account_id, payload) VALUES (?, ?, ?, ?)
                 ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name,
                     account_id = EXCLUDED.account_id, payload = EXCLUDED.payload"
            }
            Backend::Sqlite => {
                "INSERT INTO organizations (id, name, account_id, payload) VALUES (?, ?, ?, ?)
                 ON CONFLICT (id) DO UPDATE SET name = excluded.name,
                     account_id = excluded.account_id, payload = excluded.payload"
            }
        };
        sqlx::query(sql)
            .bind(&org.id)
            .bind(&org.name)
            .bind(&org.account_id)
            .bind(serde_json::to_string(&org.payload)?)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    fn from_row(row: &AnyRow) -> Result<Organization> {
        let payload_text: String = row.try_get("payload")?;
        Ok(Organization {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            account_id: row.try_get("account_id")?,
            payload: serde_json::from_str(&payload_text)?,
        })
    }

    pub async fn get_by_id(&self, id: &str) -> Result<Option<Organization>> {
        let row = sqlx::query("SELECT id, name, account_id, payload FROM organizations WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(Self::from_row).transpose()
    }

    pub async fn list_by_account(&self, account_id: &str) -> Result<Vec<Organization>> {
        let rows = sqlx::query(
            "SELECT id, name, account_id, payload FROM organizations WHERE account_id = ? ORDER BY id",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(Self::from_row).collect()
    }

    pub async fn update_payload(&self, id: &str, payload: &Value) -> Result<bool> {
        let res = sqlx::query("UPDATE organizations SET payload = ? WHERE id = ?")
            .bind(serde_json::to_string(payload)?)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// DIALECT LEAK #3: querying *inside* the JSON payload.
    /// PostgreSQL: `payload ->> 'key'`. SQLite: `json_extract(payload, '$.key')`.
    /// No portable spelling exists, so the branch is unavoidable.
    pub async fn find_by_payload_key(&self, key: &str, value: &str) -> Result<Vec<Organization>> {
        let sql = match self.backend {
            Backend::Postgres => format!(
                "SELECT id, name, account_id, payload FROM organizations WHERE payload ->> '{key}' = ? ORDER BY id"
            ),
            Backend::Sqlite => format!(
                "SELECT id, name, account_id, payload FROM organizations WHERE json_extract(payload, '$.{key}') = ? ORDER BY id"
            ),
        };
        let rows = sqlx::query(&sql)
            .bind(value)
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(Self::from_row).collect()
    }
}

/// Compile-level PostgreSQL check (never executed in this spike: no PG
/// server in the VM). A PgPool-typed JSONB query using native `$n`
/// placeholders and the `@>` containment operator, with the typed
/// `Json<Value>` binding that the per-driver pool supports (and Any
/// does not). If this compiles, the PostgreSQL side type-checks.
#[allow(dead_code)]
async fn pg_only_jsonb_containment(
    pool: &sqlx::PgPool,
    fragment: &Value,
) -> Result<Vec<String>> {
    use sqlx::types::Json;
    let rows = sqlx::query("SELECT id FROM organizations WHERE payload @> $1")
        .bind(Json(fragment))
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(|r| r.get::<String, _>("id")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn repo() -> OrgRepo {
        let repo = OrgRepo::connect("sqlite::memory:").await.unwrap();
        repo.migrate().await.unwrap();
        repo
    }

    fn org(id: &str, account: &str) -> Organization {
        Organization {
            id: id.into(),
            name: format!("Org {id}"),
            account_id: account.into(),
            payload: json!({"name": format!("Org {id}"), "plan": "pro", "sites": 3}),
        }
    }

    #[tokio::test]
    async fn crud_roundtrip_sqlite() {
        let repo = repo().await;
        repo.insert(&org("o1", "a1")).await.unwrap();
        repo.insert(&org("o2", "a1")).await.unwrap();
        repo.insert(&org("o3", "a2")).await.unwrap();

        let got = repo.get_by_id("o1").await.unwrap().unwrap();
        assert_eq!(got.name, "Org o1");
        assert_eq!(got.payload["plan"], "pro");

        let list = repo.list_by_account("a1").await.unwrap();
        assert_eq!(list.len(), 2);

        let new_payload = json!({"name": "Org o1", "plan": "enterprise"});
        assert!(repo.update_payload("o1", &new_payload).await.unwrap());
        let got = repo.get_by_id("o1").await.unwrap().unwrap();
        assert_eq!(got.payload["plan"], "enterprise");

        // upsert over an existing id
        let mut changed = org("o1", "a1");
        changed.name = "Renamed".into();
        changed.payload = json!({"name": "Renamed", "plan": "enterprise"});
        repo.upsert(&changed).await.unwrap();
        assert_eq!(repo.get_by_id("o1").await.unwrap().unwrap().name, "Renamed");

        // query inside the JSON payload (SQLite spelling)
        let hits = repo.find_by_payload_key("plan", "enterprise").await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "o1");
    }
}
