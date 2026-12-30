use domain::batch::{Batch, VersionedBatch};
use domain::errors::BatchError;
use domain::repositories::BatchWriter;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Batch as EngineBatch, WriteTransaction};

// Writes the batch and commits, the engine's tables untouched; a failed write rolls back.
pub async fn write_batch<T, W>(writer: &W, mut write: T, batch: &Batch) -> Result<(), StoreFault>
where
    T: WriteTransaction,
    W: BatchWriter<T::ProductStorage, Fault = StoreFault>,
{
    match writer.write(write.product_storage(), batch).await {
        Ok(()) => write.commit(EngineBatch::new()).await,
        Err(fault) => {
            write.rollback().await?;
            Err(fault)
        }
    }
}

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
