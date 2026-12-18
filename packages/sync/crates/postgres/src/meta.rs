use sqlx::PgConnection;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Epoch;

use crate::columns::Column;
use crate::errors::store_fault;
use crate::visibility::VisibilityRules;

// The store's one row of its own, its epoch and the rules its `visible` flags follow, in `sync.meta`.
pub struct PgMeta<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgMeta<'t> {
    pub(crate) fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
    }

    // The epoch the store holds; a store without its row is no store an engine serves.
    pub async fn find_epoch(&mut self) -> Result<Epoch, StoreFault> {
        let epoch: Option<String> = sqlx::query_scalar("select epoch from sync.meta")
            .fetch_optional(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        let column = Column::new("sync.meta.epoch");
        let Some(epoch) = epoch else {
            return Err(column.unexpected("no row".into(), "the store's epoch").into());
        };
        Ok(column.epoch(&epoch)?)
    }

    // The epoch a new store is created with; a store holds one, so a second is refused.
    pub async fn insert(&mut self, epoch: &Epoch) -> Result<(), StoreFault> {
        sqlx::query("insert into sync.meta (epoch) values ($1)")
            .bind(epoch.as_str())
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }

    // A new store's epoch, drawn as `rotate` draws one, and whether this created it; a created store keeps its own.
    pub async fn create(&mut self) -> Result<bool, StoreFault> {
        let created = sqlx::query(
            "insert into sync.meta (epoch) values (replace(gen_random_uuid()::text, '-', ''))
             on conflict (singleton) do nothing",
        )
        .execute(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        Ok(created.rows_affected() == 1)
    }

    // A fresh epoch in place of the one expected; none, and nothing written, where the store holds another.
    // The server draws it, 122 random bits in 32 hex digits, so no store ever held it.
    pub async fn rotate(&mut self, expected: &Epoch) -> Result<Option<Epoch>, StoreFault> {
        let epoch: Option<String> = sqlx::query_scalar(
            "update sync.meta set epoch = replace(gen_random_uuid()::text, '-', '')
             where epoch = $1
             returning epoch",
        )
        .bind(expected.as_str())
        .fetch_optional(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let column = Column::new("sync.meta.epoch");
        let epoch = epoch.map(|epoch| column.epoch(&epoch)).transpose()?;
        Ok(epoch)
    }

    // A fresh epoch for a store filled from elsewhere, whatever it held before, and the rules its flags follow.
    pub async fn renew(&mut self, visibility: &VisibilityRules) -> Result<Epoch, StoreFault> {
        let epoch: String = sqlx::query_scalar(
            "insert into sync.meta (epoch, visibility)
             values (replace(gen_random_uuid()::text, '-', ''), $1)
             on conflict (singleton) do update set
               epoch = excluded.epoch, visibility = excluded.visibility
             returning epoch",
        )
        .bind(visibility.encode().as_str())
        .fetch_one(&mut *self.connection)
        .await
        .map_err(store_fault)?;

        let column = Column::new("sync.meta.epoch");
        Ok(column.epoch(&epoch)?)
    }

    // Locked until the transaction ends, so that two services never write theirs over one reading.
    pub async fn lock_visibility(&mut self) -> Result<VisibilityRules, StoreFault> {
        let rules: Option<String> =
            sqlx::query_scalar("select visibility from sync.meta for update")
                .fetch_optional(&mut *self.connection)
                .await
                .map_err(store_fault)?;

        let Some(rules) = rules else {
            let column = Column::new("sync.meta.visibility");
            return Err(column.unexpected("no row".into(), "the rules on record").into());
        };
        Ok(VisibilityRules::decode(&rules)?)
    }

    pub async fn put_visibility(&mut self, rules: &VisibilityRules) -> Result<(), StoreFault> {
        sqlx::query("update sync.meta set visibility = $1")
            .bind(rules.encode().as_str())
            .execute(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
