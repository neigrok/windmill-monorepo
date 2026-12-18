use std::future::Future;

use crate::batch::Batch;
use crate::deeds::ActivityRow;
use crate::errors::BatchError;
use crate::gallery::{Fork, Listing};
use crate::ids::{GestureId, TreeId};
use crate::refresh::ListingRefresh;
use crate::time::EpochMillis;

// The ports of the product's own tables. Each reads its own table through a handle `H` the caller holds: the
// admitting transaction's storage, or a read snapshot. Every write goes through one `Batch`.

pub trait ActivityRepository<H>: Send + Sync {
    type Fault: Send;

    // The rows these trees keep of the gesture: each tree keeps one, its latest intents folded into it.
    fn find_by_gesture(
        &self,
        handle: &mut H,
        gesture: &GestureId,
        trees: &[TreeId],
    ) -> impl Future<Output = Result<Vec<ActivityRow>, Self::Fault>> + Send;
}

pub trait ForkRepository<H>: Send + Sync {
    type Fault: Send;

    fn find(
        &self,
        handle: &mut H,
        forks: &[TreeId],
    ) -> impl Future<Output = Result<Vec<Fork>, Self::Fault>> + Send;

    fn count_by_source(
        &self,
        handle: &mut H,
        source: TreeId,
    ) -> impl Future<Output = Result<usize, Self::Fault>> + Send;
}

pub trait ListingRepository<H>: Send + Sync {
    type Fault: Send;

    // One page of the public listings in `Listing::rank` order.
    fn find_public_page(
        &self,
        handle: &mut H,
        offset: usize,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Listing>, Self::Fault>> + Send;
}

pub trait RefreshRepository<H>: Send + Sync {
    type Fault: Send;

    fn find(
        &self,
        handle: &mut H,
        tree: TreeId,
    ) -> impl Future<Output = Result<Option<ListingRefresh>, Self::Fault>> + Send;

    // Stale refreshes, and claimed ones whose lease ended by `now`, the longest stale first.
    fn find_claimable(
        &self,
        handle: &mut H,
        now: EpochMillis,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ListingRefresh>, Self::Fault>> + Send;
}

// Writes a batch table by table, each saved refresh at the version it was loaded at: one the store holds at another
// refuses the whole batch with an `OptimisticLockingError`.
pub trait BatchWriter<H>: Send + Sync {
    type Fault: Send;

    fn apply(
        &self,
        handle: &mut H,
        batch: &Batch,
    ) -> impl Future<Output = Result<(), BatchError<Self::Fault>>> + Send;
}
