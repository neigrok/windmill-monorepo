use echoes::batch::EchoBatch;
use echoes::ports::BatchWriter;
use sync_server::errors::{OpenError, StoreFault};
use sync_server::ports::store::{Batch, WriteTransaction};

use crate::errors::CommitFailure;

// Stores the batch in its account's own write, which a push and an erasure of that account wait for. A refused one leaves nothing.
pub async fn commit_batch<W, T>(
    tables: &T,
    opened: Result<W, OpenError>,
    batch: &EchoBatch,
) -> Result<(), CommitFailure>
where
    W: WriteTransaction,
    T: BatchWriter<W::ProductStorage, Fault = StoreFault>,
{
    let mut write = opened?;

    match tables.write(write.product_storage(), batch).await {
        Ok(()) => Ok(write.commit(Batch::new()).await?),
        Err(refused) => {
            write.rollback().await?;
            Err(refused.into())
        }
    }
}
