use sqlx::PgPool;
use sync_server::ports::store::{Epoch, MetaRepository};

use crate::claims::PgClaims;
use crate::errors::{ToolError, store_fault};
use crate::meta::PgMeta;

// The store's epoch changed, which drops every cursor of every client: each boots again, under a new
// replica id, and sends again what the old epoch had acknowledged and its pages do not show.
pub struct RotateEpoch<'p> {
    pool: &'p PgPool,
}

impl<'p> RotateEpoch<'p> {
    pub fn new(pool: &'p PgPool) -> Self {
        Self { pool }
    }

    // The fresh epoch, in place of the one expected and of no other, while nothing else has the store. What
    // stops it drops the transaction, which the tool's end undoes.
    pub async fn run(&self, expected: &Epoch) -> Result<Epoch, ToolError> {
        let mut transaction = self.pool.begin().await.map_err(store_fault)?;
        if !PgClaims::new(&mut transaction).take_for_transaction().await? {
            return Err(ToolError::Claimed);
        }

        let mut meta = PgMeta::new(&mut transaction);
        let Some(epoch) = meta.rotate(expected).await? else {
            let stored = meta.find_epoch().await?;
            let expected = expected.clone();
            return Err(ToolError::OtherEpoch { expected, stored });
        };

        transaction.commit().await.map_err(store_fault)?;
        Ok(epoch)
    }
}
