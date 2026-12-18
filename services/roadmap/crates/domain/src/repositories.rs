use std::future::Future;

use crate::batch::{Batch, VersionedBatch};
use crate::deeds::ActivityRow;
use crate::errors::BatchError;
use crate::gallery::{Fork, Listing};
use crate::ids::{AccountId, GestureId, TreeId, TreeSeq};
use crate::refresh::ListingRefresh;
use crate::time::EpochMillis;

// The ports of the product's own tables, each read through the handle `H` its caller holds.

pub trait ActivityRepository<H>: Send + Sync {
    type Fault: Send;

    // The rows these trees keep of the gesture: each tree keeps one, its latest intents folded into it.
    fn find_by_gesture(
        &self,
        handle: &mut H,
        gesture: &GestureId,
        trees: &[TreeId],
    ) -> impl Future<Output = Result<Vec<ActivityRow>, Self::Fault>> + Send;

    // The tree's latest rows after `since`, at most `limit` of them, oldest first.
    fn find_latest_after(
        &self,
        handle: &mut H,
        tree: TreeId,
        since: TreeSeq,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ActivityRow>, Self::Fault>> + Send;
}

pub trait ForkRepository<H>: Send + Sync {
    type Fault: Send;

    fn find(
        &self,
        handle: &mut H,
        forks: &[TreeId],
    ) -> impl Future<Output = Result<Vec<Fork>, Self::Fault>> + Send;

    // The forks the account made.
    fn find_by_owner(
        &self,
        handle: &mut H,
        owner: &AccountId,
    ) -> impl Future<Output = Result<Vec<Fork>, Self::Fault>> + Send;

    fn count_by_source(
        &self,
        handle: &mut H,
        source: TreeId,
    ) -> impl Future<Output = Result<usize, Self::Fault>> + Send;
}

pub trait ListingRepository<H>: Send + Sync {
    type Fault: Send;

    fn count_public(
        &self,
        handle: &mut H,
    ) -> impl Future<Output = Result<usize, Self::Fault>> + Send;

    // The tree's listing while it is public.
    fn find_public(
        &self,
        handle: &mut H,
        tree: TreeId,
    ) -> impl Future<Output = Result<Option<Listing>, Self::Fault>> + Send;

    // Up to `limit` public listings in `Listing::rank` order, the first of them ranked after `after`.
    fn find_public_after(
        &self,
        handle: &mut H,
        after: Option<&Listing>,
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

// Writes a blind batch, failing only by a fault, or saves a versioned one, refused whole where a refresh moved.
pub trait BatchWriter<H>: Send + Sync {
    type Fault: Send;

    fn write(
        &self,
        handle: &mut H,
        batch: &Batch,
    ) -> impl Future<Output = Result<(), Self::Fault>> + Send;

    fn save(
        &self,
        handle: &mut H,
        batch: &VersionedBatch,
    ) -> impl Future<Output = Result<(), BatchError<Self::Fault>>> + Send;
}
