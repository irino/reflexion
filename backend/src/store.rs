// SPDX-License-Identifier: Apache-2.0
//! Storage layer (Phase 1c decision): sqlx with runtime queries
//! and a hand-written repository, one typed pool per backend
//! (`PgPool` / `SqlitePool`) behind a single store type — no
//! `AnyPool`, whose `Json<Value>` support is incomplete.
//!
//! Documents follow the project's PostgreSQL + JSONB design:
//! extracted key columns (ids, the login name, the account link,
//! the user state) plus one JSON payload column carrying the rest
//! of the document, mirroring the MongoDB shapes. On SQLite the
//! payload column is TEXT holding the same JSON.
//!
//! Dialect differences are confined to the spots marked
//! DIALECT, as the Phase 1c spike predicted: the payload column
//! type in the DDL, and the placeholder style (`?` vs `$n`).

use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{PgPool, Row, SqlitePool};
use std::str::FromStr;

/// A user document as the auth flows need it.
#[derive(Debug, Clone)]
pub struct UserRecord {
    /// 24-hex identifier (Mongo ObjectId shape).
    pub id: String,
    /// Login name (the account e-mail address).
    pub username: String,
    /// Owning account identifier.
    pub account_id: String,
    /// `unverified` or `verified`.
    pub state: String,
    /// The rest of the document: profile fields, the
    /// passport-local-mongoose `hash`/`salt` pair, the verification
    /// token, flags.
    pub payload: Value,
}

/// An account document.
#[derive(Debug, Clone)]
pub struct AccountRecord {
    /// 24-hex identifier.
    pub id: String,
    /// Account (company) name.
    pub name: String,
    /// The rest of the document.
    pub payload: Value,
}

/// The store: one typed pool per supported backend.
#[derive(Debug, Clone)]
pub enum Store {
    /// Embedded SQLite (single-binary form).
    Sqlite(SqlitePool),
    /// PostgreSQL with JSONB payloads.
    Postgres(PgPool),
}

impl Store {
    /// Connects from a database URL: `postgres://…` selects
    /// PostgreSQL, anything else is treated as a SQLite URL
    /// (`sqlite://file.db`, `sqlite::memory:`).
    ///
    /// The SQLite form is the standalone deployment (BE-05), so
    /// connecting creates the database file when it is missing
    /// (a fresh install must not need a pre-created empty file)
    /// and selects WAL journalling: readers then do not block
    /// the single writer, and the online-backup procedure in
    /// the user guide (section 5.5) can take a consistent copy
    /// with `VACUUM INTO` while the backend is running. The
    /// synchronous level stays at SQLite's FULL default.
    pub async fn connect(url: &str) -> Result<Store, sqlx::Error> {
        if url.starts_with("postgres://") || url.starts_with("postgresql://") {
            Ok(Store::Postgres(PgPool::connect(url).await?))
        } else {
            let options = SqliteConnectOptions::from_str(url)?
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                // Statistics rewrites queue on the single
                // writer at fleet scale; the sqlx default
                // 5 s busy timeout drops entries under a
                // synchronized poll burst (measured, see
                // docs/sqlite-standalone.md). Thirty seconds
                // matches the poll period the queue drains
                // within.
                .busy_timeout(std::time::Duration::from_secs(30));
            Ok(Store::Sqlite(
                SqlitePoolOptions::new().connect_with(options).await?,
            ))
        }
    }

    fn is_postgres(&self) -> bool {
        matches!(self, Store::Postgres(_))
    }

    /// Placeholder for parameter `index` (1-based) in this
    /// backend's dialect. DIALECT.
    fn ph(&self, index: usize) -> String {
        if self.is_postgres() {
            format!("${index}")
        } else {
            "?".to_string()
        }
    }

    /// Placeholder for a payload parameter: PostgreSQL
    /// stores payloads as JSONB and a text bind does not
    /// coerce into it, so the parameter needs an explicit
    /// cast; SQLite stores the JSON as TEXT already.
    /// DIALECT.
    fn php(&self, index: usize) -> String {
        if self.is_postgres() {
            format!("${index}::jsonb")
        } else {
            "?".to_string()
        }
    }

    /// Creates the tables when missing. DIALECT: the payload
    /// column is JSONB on PostgreSQL, TEXT on SQLite.
    pub async fn init_schema(&self) -> Result<(), sqlx::Error> {
        let payload_type = if self.is_postgres() { "JSONB" } else { "TEXT" };
        let accounts = format!(
            "CREATE TABLE IF NOT EXISTS accounts (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, payload {payload_type} NOT NULL)"
        );
        let users = format!(
            "CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY, username TEXT NOT NULL UNIQUE,
                account_id TEXT NOT NULL, state TEXT NOT NULL, payload {payload_type} NOT NULL)"
        );
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&accounts).execute(pool).await?;
                sqlx::query(&users).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&accounts).execute(pool).await?;
                sqlx::query(&users).execute(pool).await?;
            }
        }
        Ok(())
    }

    /// Inserts an account.
    pub async fn insert_account(&self, account: &AccountRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO accounts (id, name, payload) VALUES ({}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.php(3)
        );
        let payload = account.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&account.id)
                    .bind(&account.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&account.id)
                    .bind(&account.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Payload column read expression: JSONB needs a text cast on
    /// PostgreSQL; SQLite stores the JSON as TEXT already. DIALECT.
    fn payload_expr(&self) -> &'static str {
        if self.is_postgres() {
            "payload::text AS payload"
        } else {
            "payload"
        }
    }

    /// Fetches an account by id.
    pub async fn get_account(&self, id: &str) -> Result<Option<AccountRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, name, {} FROM accounts WHERE id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| AccountRecord {
                    id: row.get("id"),
                    name: row.get("name"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| AccountRecord {
                    id: row.get("id"),
                    name: row.get("name"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
        }
    }

    /// Inserts a user.
    pub async fn insert_user(&self, user: &UserRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO users (id, username, account_id, state, payload)
             VALUES ({}, {}, {}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.ph(3),
            self.ph(4),
            self.php(5)
        );
        let payload = user.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&user.id)
                    .bind(&user.username)
                    .bind(&user.account_id)
                    .bind(&user.state)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&user.id)
                    .bind(&user.username)
                    .bind(&user.account_id)
                    .bind(&user.state)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Fetches a user by login name.
    pub async fn get_user_by_username(
        &self,
        username: &str,
    ) -> Result<Option<UserRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, username, account_id, state, {} FROM users WHERE username = {}",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql)
                    .bind(username)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.map(|row| {
                    user_from_parts(
                        row.get("id"),
                        row.get("username"),
                        row.get("account_id"),
                        row.get("state"),
                        &row.get::<String, _>("payload"),
                    )
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql)
                    .bind(username)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.map(|row| {
                    user_from_parts(
                        row.get("id"),
                        row.get("username"),
                        row.get("account_id"),
                        row.get("state"),
                        &row.get::<String, _>("payload"),
                    )
                }))
            }
        }
    }

    /// Fetches a user by id.
    pub async fn get_user_by_id(&self, id: &str) -> Result<Option<UserRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, username, account_id, state, {} FROM users WHERE id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| {
                    user_from_parts(
                        row.get("id"),
                        row.get("username"),
                        row.get("account_id"),
                        row.get("state"),
                        &row.get::<String, _>("payload"),
                    )
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| {
                    user_from_parts(
                        row.get("id"),
                        row.get("username"),
                        row.get("account_id"),
                        row.get("state"),
                        &row.get::<String, _>("payload"),
                    )
                }))
            }
        }
    }

    /// Updates a user's state and payload (verification flow).
    pub async fn update_user(&self, user: &UserRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE users SET state = {}, payload = {} WHERE id = {}",
            self.ph(1),
            self.php(2),
            self.ph(3)
        );
        let payload = user.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&user.state)
                    .bind(&payload)
                    .bind(&user.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&user.state)
                    .bind(&payload)
                    .bind(&user.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }
}

fn user_from_parts(
    id: String,
    username: String,
    account_id: String,
    state: String,
    payload_text: &str,
) -> UserRecord {
    UserRecord {
        id,
        username,
        account_id,
        state,
        payload: parse_payload(payload_text),
    }
}

fn parse_payload(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// An organization document.
#[derive(Debug, Clone)]
pub struct OrganizationRecord {
    /// 24-hex identifier.
    pub id: String,
    /// Owning account identifier.
    pub account_id: String,
    /// Organization name.
    pub name: String,
    /// The rest of the document (group, description, ...).
    pub payload: Value,
}

/// A membership: one user's membership in one organization.
#[derive(Debug, Clone)]
pub struct MemberRecord {
    /// 24-hex identifier.
    pub id: String,
    /// Organization identifier.
    pub org_id: String,
    /// User identifier.
    pub user_id: String,
    /// The rest of the document (role, group, ...).
    pub payload: Value,
}

/// A device registration token.
#[derive(Debug, Clone)]
pub struct TokenRecord {
    /// 24-hex identifier.
    pub id: String,
    /// Owning account identifier.
    pub account_id: String,
    /// Organization the token registers devices into.
    pub org_id: String,
    /// Token name.
    pub name: String,
    /// The rest of the document (the token value, timestamps).
    pub payload: Value,
}

impl Store {
    /// Creates the resource tables (organizations, members,
    /// tokens) when missing.
    pub async fn init_resource_schema(&self) -> Result<(), sqlx::Error> {
        let payload_type = if self.is_postgres() { "JSONB" } else { "TEXT" };
        let ddl = [
            format!(
                "CREATE TABLE IF NOT EXISTS organizations (
                    id TEXT PRIMARY KEY, account_id TEXT NOT NULL,
                    name TEXT NOT NULL, payload {payload_type} NOT NULL)"
            ),
            format!(
                "CREATE TABLE IF NOT EXISTS members (
                    id TEXT PRIMARY KEY, org_id TEXT NOT NULL,
                    user_id TEXT NOT NULL, payload {payload_type} NOT NULL)"
            ),
            format!(
                "CREATE TABLE IF NOT EXISTS tokens (
                    id TEXT PRIMARY KEY, account_id TEXT NOT NULL,
                    org_id TEXT NOT NULL, name TEXT NOT NULL,
                    payload {payload_type} NOT NULL)"
            ),
        ];
        for sql in &ddl {
            match self {
                Store::Sqlite(pool) => {
                    sqlx::query(sql).execute(pool).await?;
                }
                Store::Postgres(pool) => {
                    sqlx::query(sql).execute(pool).await?;
                }
            }
        }
        Ok(())
    }

    /// Inserts an organization.
    pub async fn insert_organization(&self, org: &OrganizationRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO organizations (id, account_id, name, payload) VALUES ({}, {}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.ph(3),
            self.php(4)
        );
        let payload = org.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&org.id)
                    .bind(&org.account_id)
                    .bind(&org.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&org.id)
                    .bind(&org.account_id)
                    .bind(&org.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Lists the organizations of one account.
    pub async fn list_organizations(
        &self,
        account_id: &str,
    ) -> Result<Vec<OrganizationRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, account_id, name, {} FROM organizations WHERE account_id = {} ORDER BY name",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).bind(account_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| OrganizationRecord {
                        id: row.get("id"),
                        account_id: row.get("account_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).bind(account_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| OrganizationRecord {
                        id: row.get("id"),
                        account_id: row.get("account_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Fetches one organization by id.
    pub async fn get_organization(
        &self,
        id: &str,
    ) -> Result<Option<OrganizationRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, account_id, name, {} FROM organizations WHERE id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        let map = |row: (String, String, String, String)| OrganizationRecord {
            id: row.0,
            account_id: row.1,
            name: row.2,
            payload: parse_payload(&row.3),
        };
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| {
                    map((
                        row.get("id"),
                        row.get("account_id"),
                        row.get("name"),
                        row.get::<String, _>("payload"),
                    ))
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| {
                    map((
                        row.get("id"),
                        row.get("account_id"),
                        row.get("name"),
                        row.get::<String, _>("payload"),
                    ))
                }))
            }
        }
    }

    /// Deletes one organization and its memberships.
    pub async fn delete_organization(&self, id: &str) -> Result<(), sqlx::Error> {
        let members_sql = format!("DELETE FROM members WHERE org_id = {}", self.ph(1));
        let org_sql = format!("DELETE FROM organizations WHERE id = {}", self.ph(1));
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&members_sql).bind(id).execute(pool).await?;
                sqlx::query(&org_sql).bind(id).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&members_sql).bind(id).execute(pool).await?;
                sqlx::query(&org_sql).bind(id).execute(pool).await?;
            }
        }
        Ok(())
    }

    /// Inserts a membership.
    pub async fn insert_member(&self, member: &MemberRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO members (id, org_id, user_id, payload) VALUES ({}, {}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.ph(3),
            self.php(4)
        );
        let payload = member.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&member.id)
                    .bind(&member.org_id)
                    .bind(&member.user_id)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&member.id)
                    .bind(&member.org_id)
                    .bind(&member.user_id)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Lists the memberships of one organization.
    pub async fn list_members(&self, org_id: &str) -> Result<Vec<MemberRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, org_id, user_id, {} FROM members WHERE org_id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).bind(org_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| MemberRecord {
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        user_id: row.get("user_id"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).bind(org_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| MemberRecord {
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        user_id: row.get("user_id"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Lists the organizations a user is a member of.
    pub async fn member_org_ids(&self, user_id: &str) -> Result<Vec<String>, sqlx::Error> {
        let sql = format!(
            "SELECT DISTINCT org_id FROM members WHERE user_id = {}",
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).bind(user_id).fetch_all(pool).await?;
                Ok(rows.into_iter().map(|row| row.get("org_id")).collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).bind(user_id).fetch_all(pool).await?;
                Ok(rows.into_iter().map(|row| row.get("org_id")).collect())
            }
        }
    }

    /// Deletes one membership by id.
    pub async fn delete_member(&self, id: &str) -> Result<(), sqlx::Error> {
        let sql = format!("DELETE FROM members WHERE id = {}", self.ph(1));
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql).bind(id).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql).bind(id).execute(pool).await?;
            }
        }
        Ok(())
    }

    /// Inserts a registration token.
    pub async fn insert_token(&self, token: &TokenRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO tokens (id, account_id, org_id, name, payload) VALUES ({}, {}, {}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.ph(3),
            self.ph(4),
            self.php(5)
        );
        let payload = token.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&token.id)
                    .bind(&token.account_id)
                    .bind(&token.org_id)
                    .bind(&token.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&token.id)
                    .bind(&token.account_id)
                    .bind(&token.org_id)
                    .bind(&token.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Lists the registration tokens of one account.
    pub async fn list_tokens(&self, account_id: &str) -> Result<Vec<TokenRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, account_id, org_id, name, {} FROM tokens WHERE account_id = {} ORDER BY name",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).bind(account_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| TokenRecord {
                        id: row.get("id"),
                        account_id: row.get("account_id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).bind(account_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| TokenRecord {
                        id: row.get("id"),
                        account_id: row.get("account_id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Deletes one registration token by id.
    pub async fn delete_token(&self, id: &str) -> Result<(), sqlx::Error> {
        let sql = format!("DELETE FROM tokens WHERE id = {}", self.ph(1));
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql).bind(id).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql).bind(id).execute(pool).await?;
            }
        }
        Ok(())
    }
}

/// A managed device (flexiEdge) document.
#[derive(Debug, Clone)]
pub struct DeviceRecord {
    /// 24-hex identifier.
    pub id: String,
    /// Owning organization identifier.
    pub org_id: String,
    /// Device name.
    pub name: String,
    /// The rest of the document (approval, connection state,
    /// versions, configuration, ...).
    pub payload: Value,
}

impl Store {
    /// Creates the devices table when missing.
    pub async fn init_device_schema(&self) -> Result<(), sqlx::Error> {
        let payload_type = if self.is_postgres() { "JSONB" } else { "TEXT" };
        let sql = format!(
            "CREATE TABLE IF NOT EXISTS devices (
                id TEXT PRIMARY KEY, org_id TEXT NOT NULL,
                name TEXT NOT NULL, payload {payload_type} NOT NULL)"
        );
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql).execute(pool).await?;
            }
        }
        Ok(())
    }

    /// Inserts a device.
    pub async fn insert_device(&self, device: &DeviceRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO devices (id, org_id, name, payload) VALUES ({}, {}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.ph(3),
            self.php(4)
        );
        let payload = device.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&device.id)
                    .bind(&device.org_id)
                    .bind(&device.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&device.id)
                    .bind(&device.org_id)
                    .bind(&device.name)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Fetches one device by id.
    pub async fn get_device(&self, id: &str) -> Result<Option<DeviceRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, org_id, name, {} FROM devices WHERE id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        let map = |id: String, org_id: String, name: String, payload: String| DeviceRecord {
            id,
            org_id,
            name,
            payload: parse_payload(&payload),
        };
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| {
                    map(
                        row.get("id"),
                        row.get("org_id"),
                        row.get("name"),
                        row.get::<String, _>("payload"),
                    )
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| {
                    map(
                        row.get("id"),
                        row.get("org_id"),
                        row.get("name"),
                        row.get::<String, _>("payload"),
                    )
                }))
            }
        }
    }

    /// Lists the devices of one organization.
    pub async fn list_devices(&self, org_id: &str) -> Result<Vec<DeviceRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, org_id, name, {} FROM devices WHERE org_id = {} ORDER BY name",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).bind(org_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| DeviceRecord {
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).bind(org_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| DeviceRecord {
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Lists every device in every organization. The fork's
    /// policy `/meta` aggregation looks devices up by policy
    /// reference alone (its `$lookup` carries no organization
    /// filter), so the tally needs the unscoped read.
    pub async fn list_all_devices(&self) -> Result<Vec<DeviceRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, org_id, name, {} FROM devices ORDER BY name",
            self.payload_expr()
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| DeviceRecord {
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| DeviceRecord {
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Replaces a device's name and payload wholesale.
    /// Production writers must use
    /// [`Store::mutate_device`] instead: writing a loaded
    /// snapshot back resurrects concurrent transitions
    /// (patch 106). This remains for test seeding.
    pub async fn update_device(&self, device: &DeviceRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE devices SET name = {}, payload = {} WHERE id = {}",
            self.ph(1),
            self.php(2),
            self.ph(3)
        );
        let payload = device.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&device.name)
                    .bind(&payload)
                    .bind(&device.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&device.name)
                    .bind(&payload)
                    .bind(&device.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Atomically read-modify-writes one device: the row is
    /// loaded, `mutate` edits it (returning whether anything
    /// changed), and the result is written back, all inside
    /// one transaction that excludes other writers. Every
    /// device-document writer must go through here (or hold
    /// an equivalent serialization): a plain
    /// load-then-[`Store::update_device`] sequence writes a
    /// whole stale payload back over concurrent transitions
    /// — the token-rotation promotion was resurrected to
    /// `delivered` that way by a session-teardown write that
    /// had loaded the record before the promotion landed
    /// (patch 106). Returns the post-mutation record, or
    /// `None` when the device does not exist.
    pub async fn mutate_device(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut DeviceRecord) -> bool,
    ) -> Result<Option<DeviceRecord>, sqlx::Error> {
        let select = format!(
            "SELECT id, org_id, name, {} FROM devices WHERE id = {}{}",
            self.payload_expr(),
            self.ph(1),
            // DIALECT: PostgreSQL locks the row for the
            // transaction; SQLite takes the write lock up
            // front with BEGIN IMMEDIATE below.
            if self.is_postgres() {
                " FOR UPDATE"
            } else {
                ""
            }
        );
        let update = format!(
            "UPDATE devices SET name = {}, payload = {} WHERE id = {}",
            self.ph(1),
            self.php(2),
            self.ph(3)
        );
        macro_rules! run {
            ($tx:expr) => {{
                let mut tx = $tx;
                let row = sqlx::query(&select)
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await?;
                let Some(row) = row else {
                    return Ok(None);
                };
                let mut device = DeviceRecord {
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    name: row.get("name"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                };
                if mutate(&mut device) {
                    sqlx::query(&update)
                        .bind(&device.name)
                        .bind(device.payload.to_string())
                        .bind(&device.id)
                        .execute(&mut *tx)
                        .await?;
                }
                tx.commit().await?;
                Ok(Some(device))
            }};
        }
        match self {
            Store::Sqlite(pool) => run!(pool.begin_with("BEGIN IMMEDIATE").await?),
            Store::Postgres(pool) => run!(pool.begin().await?),
        }
    }

    /// Deletes one device by id.
    pub async fn delete_device(&self, id: &str) -> Result<(), sqlx::Error> {
        let sql = format!("DELETE FROM devices WHERE id = {}", self.ph(1));
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql).bind(id).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql).bind(id).execute(pool).await?;
            }
        }
        Ok(())
    }
}

impl Store {
    /// Finds a registration token of `org_id` by its secret value
    /// (compared in Rust; token counts per org are small).
    pub async fn find_token_by_value(
        &self,
        org_id: &str,
        value: &str,
    ) -> Result<Option<TokenRecord>, sqlx::Error> {
        let tokens = self.list_tokens_by_org(org_id).await?;
        Ok(tokens
            .into_iter()
            .find(|token| token.payload.get("token").and_then(Value::as_str) == Some(value)))
    }

    /// Lists the registration tokens of one organization.
    pub async fn list_tokens_by_org(&self, org_id: &str) -> Result<Vec<TokenRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, account_id, org_id, name, {} FROM tokens WHERE org_id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql).bind(org_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| TokenRecord {
                        id: row.get("id"),
                        account_id: row.get("account_id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql).bind(org_id).fetch_all(pool).await?;
                Ok(rows
                    .into_iter()
                    .map(|row| TokenRecord {
                        id: row.get("id"),
                        account_id: row.get("account_id"),
                        org_id: row.get("org_id"),
                        name: row.get("name"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Finds a device by its machine id (payload field), across
    /// all organizations — machine ids are globally unique.
    pub async fn find_device_by_machine_id(
        &self,
        machine_id: &str,
    ) -> Result<Option<DeviceRecord>, sqlx::Error> {
        let extract = if self.is_postgres() {
            "payload ->> 'machineId'"
        } else {
            "json_extract(payload, '$.machineId')"
        };
        let sql = format!(
            "SELECT id, org_id, name, {} FROM devices WHERE {} = {}",
            self.payload_expr(),
            extract,
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql)
                    .bind(machine_id)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.map(|row| DeviceRecord {
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    name: row.get("name"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql)
                    .bind(machine_id)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.map(|row| DeviceRecord {
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    name: row.get("name"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
        }
    }
}

/// One document of a generic resource collection (the Phase 3
/// long tail: path labels, peers, policies, notifications and
/// the other organization/account scoped document resources of
/// the golden master). Documents live in a single table keyed
/// by (collection, id); `org_id` / `account_id` carry the
/// visibility scope (empty string when not applicable).
#[derive(Debug, Clone)]
pub struct DocRecord {
    /// 24-hex identifier.
    pub id: String,
    /// Collection name (e.g. `pathlabels`).
    pub collection: String,
    /// Owning organization id, empty for account-scoped docs.
    pub org_id: String,
    /// Owning account id.
    pub account_id: String,
    /// The document itself (without `_id` / `org`).
    pub payload: Value,
}

impl Store {
    /// Creates the generic documents table when missing.
    pub async fn init_doc_schema(&self) -> Result<(), sqlx::Error> {
        let payload_type = if self.is_postgres() { "JSONB" } else { "TEXT" };
        let ddl = format!(
            "CREATE TABLE IF NOT EXISTS docs (
                collection TEXT NOT NULL, id TEXT NOT NULL,
                org_id TEXT NOT NULL, account_id TEXT NOT NULL,
                payload {payload_type} NOT NULL,
                PRIMARY KEY (collection, id))"
        );
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&ddl).execute(pool).await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&ddl).execute(pool).await?;
            }
        }
        Ok(())
    }

    /// Inserts a generic document.
    pub async fn insert_doc(&self, doc: &DocRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO docs (collection, id, org_id, account_id, payload) VALUES ({}, {}, {}, {}, {})",
            self.ph(1),
            self.ph(2),
            self.ph(3),
            self.ph(4),
            self.php(5)
        );
        let payload = doc.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&doc.collection)
                    .bind(&doc.id)
                    .bind(&doc.org_id)
                    .bind(&doc.account_id)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&doc.collection)
                    .bind(&doc.id)
                    .bind(&doc.org_id)
                    .bind(&doc.account_id)
                    .bind(&payload)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Lists the documents of one collection in one scope:
    /// by organization when `org_id` is non-empty, otherwise
    /// by account.
    pub async fn list_docs(
        &self,
        collection: &str,
        org_id: &str,
        account_id: &str,
    ) -> Result<Vec<DocRecord>, sqlx::Error> {
        let (scope_col, scope_val) = if org_id.is_empty() {
            ("account_id", account_id)
        } else {
            ("org_id", org_id)
        };
        let sql = format!(
            "SELECT collection, id, org_id, account_id, {} FROM docs WHERE collection = {} AND {scope_col} = {} ORDER BY id",
            self.payload_expr(),
            self.ph(1),
            self.ph(2)
        );
        match self {
            Store::Sqlite(pool) => {
                let rows = sqlx::query(&sql)
                    .bind(collection)
                    .bind(scope_val)
                    .fetch_all(pool)
                    .await?;
                Ok(rows
                    .iter()
                    .map(|row| DocRecord {
                        collection: row.get("collection"),
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        account_id: row.get("account_id"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
            Store::Postgres(pool) => {
                let rows = sqlx::query(&sql)
                    .bind(collection)
                    .bind(scope_val)
                    .fetch_all(pool)
                    .await?;
                Ok(rows
                    .iter()
                    .map(|row| DocRecord {
                        collection: row.get("collection"),
                        id: row.get("id"),
                        org_id: row.get("org_id"),
                        account_id: row.get("account_id"),
                        payload: parse_payload(&row.get::<String, _>("payload")),
                    })
                    .collect())
            }
        }
    }

    /// Loads one generic document by collection and id.
    pub async fn get_doc(
        &self,
        collection: &str,
        id: &str,
    ) -> Result<Option<DocRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT collection, id, org_id, account_id, {} FROM docs WHERE collection = {} AND id = {}",
            self.payload_expr(),
            self.ph(1),
            self.ph(2)
        );
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql)
                    .bind(collection)
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.map(|row| DocRecord {
                    collection: row.get("collection"),
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    account_id: row.get("account_id"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql)
                    .bind(collection)
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
                Ok(row.map(|row| DocRecord {
                    collection: row.get("collection"),
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    account_id: row.get("account_id"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
        }
    }

    /// Replaces the payload of one generic document.
    pub async fn replace_doc(&self, doc: &DocRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE docs SET payload = {} WHERE collection = {} AND id = {}",
            self.php(1),
            self.ph(2),
            self.ph(3)
        );
        let payload = doc.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&payload)
                    .bind(&doc.collection)
                    .bind(&doc.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&payload)
                    .bind(&doc.collection)
                    .bind(&doc.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Deletes one generic document.
    pub async fn delete_doc(&self, collection: &str, id: &str) -> Result<(), sqlx::Error> {
        let sql = format!(
            "DELETE FROM docs WHERE collection = {} AND id = {}",
            self.ph(1),
            self.ph(2)
        );
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(collection)
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(collection)
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Deletes every document of a collection in one
    /// organization (e.g. clearing notifications).
    pub async fn delete_docs(&self, collection: &str, org_id: &str) -> Result<(), sqlx::Error> {
        let sql = format!(
            "DELETE FROM docs WHERE collection = {} AND org_id = {}",
            self.ph(1),
            self.ph(2)
        );
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(collection)
                    .bind(org_id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(collection)
                    .bind(org_id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }
}

impl Store {
    /// Loads one membership by id.
    pub async fn get_member(&self, id: &str) -> Result<Option<MemberRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT id, org_id, user_id, {} FROM members WHERE id = {}",
            self.payload_expr(),
            self.ph(1)
        );
        match self {
            Store::Sqlite(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| MemberRecord {
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    user_id: row.get("user_id"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
            Store::Postgres(pool) => {
                let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
                Ok(row.map(|row| MemberRecord {
                    id: row.get("id"),
                    org_id: row.get("org_id"),
                    user_id: row.get("user_id"),
                    payload: parse_payload(&row.get::<String, _>("payload")),
                }))
            }
        }
    }

    /// Replaces a membership's payload.
    pub async fn update_member(&self, member: &MemberRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE members SET payload = {} WHERE id = {}",
            self.php(1),
            self.ph(2)
        );
        let payload = member.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&payload)
                    .bind(&member.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&payload)
                    .bind(&member.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Replaces a registration token's name and payload.
    pub async fn update_token(&self, token: &TokenRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE tokens SET name = {}, payload = {} WHERE id = {}",
            self.ph(1),
            self.php(2),
            self.ph(3)
        );
        let payload = token.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&token.name)
                    .bind(&payload)
                    .bind(&token.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&token.name)
                    .bind(&payload)
                    .bind(&token.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Replaces an account's name and payload.
    pub async fn update_account(&self, account: &AccountRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE accounts SET name = {}, payload = {} WHERE id = {}",
            self.ph(1),
            self.php(2),
            self.ph(3)
        );
        let payload = account.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&account.name)
                    .bind(&payload)
                    .bind(&account.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&account.name)
                    .bind(&payload)
                    .bind(&account.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }
}

impl Store {
    /// Replaces an organization's name and payload.
    pub async fn update_organization(&self, org: &OrganizationRecord) -> Result<(), sqlx::Error> {
        let sql = format!(
            "UPDATE organizations SET name = {}, payload = {} WHERE id = {}",
            self.ph(1),
            self.php(2),
            self.ph(3)
        );
        let payload = org.payload.to_string();
        match self {
            Store::Sqlite(pool) => {
                sqlx::query(&sql)
                    .bind(&org.name)
                    .bind(&payload)
                    .bind(&org.id)
                    .execute(pool)
                    .await?;
            }
            Store::Postgres(pool) => {
                sqlx::query(&sql)
                    .bind(&org.name)
                    .bind(&payload)
                    .bind(&org.id)
                    .execute(pool)
                    .await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_connect_creates_a_missing_file_in_wal_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fresh.db");
        assert!(!path.exists());
        let store = Store::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        store.init_schema().await.unwrap();
        assert!(path.exists(), "connect created the database file");
        let Store::Sqlite(pool) = &store else {
            panic!("sqlite store expected");
        };
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(mode, "wal");
    }

    /// Regression (patch 106): concurrent device writers
    /// must not lose each other's fields. Whole-payload
    /// load-then-write resurrected a superseded
    /// token-rotation state when a session teardown landed
    /// after the promotion; `mutate_device` serializes the
    /// read-modify-write instead.
    #[tokio::test]
    async fn concurrent_mutate_device_writers_do_not_lose_fields() {
        let store = Store::connect("sqlite::memory:").await.unwrap();
        store.init_device_schema().await.unwrap();
        store
            .insert_device(&DeviceRecord {
                id: "dev1".into(),
                org_id: "org1".into(),
                name: "edge".into(),
                payload: serde_json::json!({ "counter": 0 }),
            })
            .await
            .unwrap();
        let mut tasks = Vec::new();
        for n in 0..16 {
            let store = store.clone();
            tasks.push(tokio::spawn(async move {
                store
                    .mutate_device("dev1", |device| {
                        let obj = device.payload.as_object_mut().unwrap();
                        let counter = obj["counter"].as_u64().unwrap();
                        obj.insert("counter".into(), serde_json::json!(counter + 1));
                        obj.insert(format!("field{n}"), serde_json::json!(n));
                        true
                    })
                    .await
                    .unwrap()
                    .expect("device exists");
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        let device = store.get_device("dev1").await.unwrap().unwrap();
        assert_eq!(device.payload["counter"], 16);
        for n in 0..16 {
            assert_eq!(device.payload[format!("field{n}")], n);
        }
        // Missing device: no row, no error.
        assert!(store
            .mutate_device("nope", |_| true)
            .await
            .unwrap()
            .is_none());
    }
}
