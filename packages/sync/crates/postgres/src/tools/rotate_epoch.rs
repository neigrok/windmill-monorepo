use sqlx::PgPool;
use sync_server::ports::store::Epoch;

use crate::claims::PgClaims;
use crate::errors::{ToolError, store_fault};
use crate::meta::PgMeta;

// A new epoch drops every client's cursor: each boots again under a new replica id and resends what its pages lack.
pub struct RotateEpoch<'p> {
    pool: &'p PgPool,
}

impl<'p> RotateEpoch<'p> {
    pub fn new(pool: &'p PgPool) -> Self {
        Self { pool }
    }

    // The fresh epoch in place of the expected one, while nothing else has the store; a stop drops it undone.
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
