use std::future::Future;

use product_gym::ids::{LogShareId, WorkoutId};
use product_gym::reads::history::{HistoryWorkout, PageLimit};
use product_gym::share::{LogShare, ShareToken, WorkoutShare};
use product_gym::time::EpochMillis;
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

    // The link the token opens, over or not, and whose workout it is.
    fn find_by_token(
        &self,
        handle: &mut H,
        token: &ShareToken,
    ) -> impl Future<Output = Result<Option<(AccountId, WorkoutShare)>, StoreFault>> + Send;

    // Every link of the account's workouts, over or not, in the order of the workouts' ids.
    fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<WorkoutShare>, StoreFault>> + Send;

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

// `gym.log_shares`, every link to a log its account ever made, and beside it the workouts a snapshot froze.
pub trait LogShareTable<H>: Send + Sync {
    // The link as it was made, over or not.
    fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        id: &LogShareId,
    ) -> impl Future<Output = Result<Option<LogShare>, StoreFault>> + Send;

    // The links that open something at an instant, newest first.
    fn find_live(
        &self,
        handle: &mut H,
        account: &AccountId,
        now: EpochMillis,
        limit: PageLimit,
        offset: u32,
    ) -> impl Future<Output = Result<Vec<LogShare>, StoreFault>> + Send;

    // The link the token opens, over or not, and whose log it is.
    fn find_by_token(
        &self,
        handle: &mut H,
        token: &ShareToken,
    ) -> impl Future<Output = Result<Option<(AccountId, LogShare)>, StoreFault>> + Send;

    // Every link the account ever made, over or not, in the order of their ids.
    fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<Vec<LogShare>, StoreFault>> + Send;

    // What a snapshot froze; a live link froze nothing.
    fn find_frozen(
        &self,
        handle: &mut H,
        account: &AccountId,
        id: &LogShareId,
    ) -> impl Future<Output = Result<Vec<HistoryWorkout>, StoreFault>> + Send;

    // The link as it is given, a revoked one too, with what it froze.
    fn add(
        &self,
        handle: &mut H,
        account: &AccountId,
        share: &LogShare,
        frozen: &[HistoryWorkout],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // The link opens nothing from here on, and what it froze is gone.
    fn revoke(
        &self,
        handle: &mut H,
        account: &AccountId,
        id: &LogShareId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // What the links froze that are over by an instant: no one can open it again.
    fn remove_lapsed(
        &self,
        handle: &mut H,
        account: &AccountId,
        now: EpochMillis,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn erase(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}
