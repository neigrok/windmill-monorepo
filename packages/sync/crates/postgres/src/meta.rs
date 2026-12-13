use sqlx::PgConnection;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Epoch, MetaRepository};

use crate::columns::Column;
use crate::errors::store_fault;

// The store's one row of its own: its epoch, in `sync.meta`.
pub struct PgMeta<'t> {
    connection: &'t mut PgConnection,
}

impl<'t> PgMeta<'t> {
    pub fn new(connection: &'t mut PgConnection) -> Self {
        Self { connection }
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
}

impl MetaRepository for PgMeta<'_> {
    async fn find_epoch(&mut self) -> Result<Epoch, StoreFault> {
        let epoch: Option<String> = sqlx::query_scalar("select epoch from sync.meta")
            .fetch_optional(&mut *self.connection)
            .await
            .map_err(store_fault)?;

        let Some(epoch) = epoch else {
            let column = Column::new("sync.meta.epoch");
            return Err(column.unexpected("no row".into(), "the store's epoch").into());
        };
        Ok(Epoch::new(&epoch))
    }
}
