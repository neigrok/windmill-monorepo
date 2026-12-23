use std::future::Future;

use domain::ids::WorkoutId;
use domain::share::WorkoutShare;
use sync_core::id::AccountId;
use sync_server::errors::StoreFault;

// `gym.session_shares`, one row a shared workout. A row goes with its workout's row, so nothing here ends one for it.
pub trait WorkoutShareTable<H>: Send + Sync {
    // The link as it was minted, over or not.
    fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        workout: &WorkoutId,
    ) -> impl Future<Output = Result<Option<WorkoutShare>, StoreFault>> + Send;

    fn put(
        &self,
        handle: &mut H,
        account: &AccountId,
        share: &WorkoutShare,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn remove(
        &self,
        handle: &mut H,
        account: &AccountId,
        workout: &WorkoutId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}
