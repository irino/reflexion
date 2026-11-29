//! Spike 1(b): SeaORM with the same entity and operations as the
//! sqlx repository spike. Backend is chosen at runtime by the
//! connection URL (`Database::connect`), and both the SQLite and
//! PostgreSQL sqlx backends are compiled in.

use anyhow::Result;
use sea_orm::entity::prelude::*;
use sea_orm::{ActiveValue::Set, Database, DatabaseConnection, QueryOrder};
use serde_json::Value;

pub mod organization {
    use sea_orm::entity::prelude::*;

    /// One flexiWAN-style document. `payload` is a JSON column:
    /// SeaORM maps `Json` (serde_json::Value) to JSONB on PostgreSQL
    /// and to TEXT holding JSON on SQLite.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "organizations")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,
        pub name: String,
        pub account_id: String,
        pub payload: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub use organization::Entity as OrganizationEntity;
use organization::Column;

pub struct OrgRepo {
    db: DatabaseConnection,
}

impl OrgRepo {
    pub async fn connect(url: &str) -> Result<Self> {
        let db = Database::connect(url).await?;
        Ok(Self { db })
    }

    pub async fn migrate(&self) -> Result<()> {
        // SeaORM does not create tables from entities by itself;
        // the Schema helper derives DDL from the entity per backend
        // (payload Json -> JSONB on PostgreSQL, TEXT on SQLite).
        let builder = self.db.get_database_backend();
        let schema = sea_orm::Schema::new(builder);
        let stmt = schema.create_table_from_entity(OrganizationEntity);
        self.db.execute(builder.build(&stmt)).await?;
        Ok(())
    }

    pub async fn insert(&self, id: &str, name: &str, account_id: &str, payload: Value) -> Result<()> {
        let model = organization::ActiveModel {
            id: Set(id.to_owned()),
            name: Set(name.to_owned()),
            account_id: Set(account_id.to_owned()),
            payload: Set(payload),
        };
        model.insert(&self.db).await?;
        Ok(())
    }

    pub async fn get_by_id(&self, id: &str) -> Result<Option<organization::Model>> {
        Ok(OrganizationEntity::find_by_id(id.to_owned())
            .one(&self.db)
            .await?)
    }

    pub async fn list_by_account(&self, account_id: &str) -> Result<Vec<organization::Model>> {
        Ok(OrganizationEntity::find()
            .filter(Column::AccountId.eq(account_id))
            .order_by_asc(Column::Id)
            .all(&self.db)
            .await?)
    }

    pub async fn update_payload(&self, id: &str, payload: Value) -> Result<bool> {
        let Some(existing) = self.get_by_id(id).await? else {
            return Ok(false);
        };
        let mut active: organization::ActiveModel = existing.into();
        active.payload = Set(payload);
        active.update(&self.db).await?;
        Ok(true)
    }

    /// Querying *inside* the JSON payload: SeaORM/sea-query has no
    /// portable JSON-path predicate. On SQLite we drop to a raw
    /// statement with `json_extract`; on PostgreSQL the equivalent
    /// needs `payload ->> 'key'` spelled as raw SQL too. The ORM
    /// abstraction leaks here exactly where the sqlx version does.
    pub async fn find_by_payload_key(&self, key: &str, value: &str) -> Result<Vec<organization::Model>> {
        let stmt = sea_orm::Statement::from_sql_and_values(
            self.db.get_database_backend(),
            "SELECT id, name, account_id, payload FROM organizations \
             WHERE json_extract(payload, ?) = ? ORDER BY id",
            [format!("$.{key}").into(), value.into()],
        );
        Ok(OrganizationEntity::find()
            .from_raw_sql(stmt)
            .all(&self.db)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn crud_roundtrip_sqlite() {
        let repo = OrgRepo::connect("sqlite::memory:").await.unwrap();
        repo.migrate().await.unwrap();

        repo.insert("o1", "Org o1", "a1", json!({"plan": "pro", "sites": 3}))
            .await
            .unwrap();
        repo.insert("o2", "Org o2", "a1", json!({"plan": "free"}))
            .await
            .unwrap();
        repo.insert("o3", "Org o3", "a2", json!({"plan": "pro"}))
            .await
            .unwrap();

        let got = repo.get_by_id("o1").await.unwrap().unwrap();
        assert_eq!(got.payload["plan"], "pro");

        assert_eq!(repo.list_by_account("a1").await.unwrap().len(), 2);

        assert!(repo
            .update_payload("o1", json!({"plan": "enterprise"}))
            .await
            .unwrap());
        assert_eq!(
            repo.get_by_id("o1").await.unwrap().unwrap().payload["plan"],
            "enterprise"
        );

        let hits = repo.find_by_payload_key("plan", "enterprise").await.unwrap();
        assert_eq!(hits.len(), 1);
    }
}
