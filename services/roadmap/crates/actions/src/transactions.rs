use domain::batch::Batch;
use domain::errors::BatchError;
use domain::repositories::BatchWriter;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch as EngineBatch, WriteTransaction};

// Writes the batch in the transaction and commits it, the engine's tables untouched; a refused or failed write
// undoes the transaction.
pub async fn commit_batch<T, W>(
    writer: &W,
    mut write: T,
    batch: &Batch,
) -> Result<(), BatchError<StoreFault>>
where
    T: WriteTransaction,
    W: BatchWriter<T::ProductStorage, Fault = StoreFault>,
{
    match writer.apply(write.product_storage(), batch).await {
        Ok(()) => write.commit(EngineBatch::new()).await.map_err(BatchError::Fault),
        Err(refused) => {
            write.rollback().await.map_err(BatchError::Fault)?;
            Err(refused)
        }
    }
}
