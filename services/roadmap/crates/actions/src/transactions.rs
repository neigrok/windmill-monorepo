use product_roadmap::batch::VersionedBatch;
use product_roadmap::errors::BatchError;
use product_roadmap::repositories::BatchWriter;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch as EngineBatch, WriteTransaction};

// Saves the batch and commits, the engine's tables untouched; a refused or failed save rolls back.
pub async fn commit_batch<T, W>(
    writer: &W,
    mut write: T,
    batch: &VersionedBatch,
) -> Result<(), BatchError<StoreFault>>
where
    T: WriteTransaction,
    W: BatchWriter<T::ProductStorage, Fault = StoreFault>,
{
    match writer.save(write.product_storage(), batch).await {
        Ok(()) => write.commit(EngineBatch::new()).await.map_err(BatchError::Fault),
        Err(refused) => {
            write.rollback().await.map_err(BatchError::Fault)?;
            Err(refused)
        }
    }
}
