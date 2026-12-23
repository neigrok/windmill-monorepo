use std::future::Future;

use echoes::echo_page::EchoPage;
use echoes::ids::AccountId;
use pages::clock::EpochMillis;
use pages::day::Day;
use sync_server::errors::StoreFault;

// What an admission writes of Echoes' tables, through the handle `H` it is admitted in.

// The echoes of a passage go with it, and the passages of a page with the page's row.
pub trait EchoPageTable<H>: Send + Sync {
    // The pages of these days, held until the admission ends, so that no worker writes one in between.
    fn lock(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> impl Future<Output = Result<Vec<EchoPage>, StoreFault>> + Send;

    // Each at a new version, by which a worker that loaded the one before is refused.
    fn save(
        &self,
        handle: &mut H,
        pages: &[EchoPage],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // `Reopening::Later`, in one statement.
    fn reopen_later(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
        now: EpochMillis,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    fn erase(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

pub trait SpanTable<H>: Send + Sync {
    // Every passage of these days, and with it each echo from it or into it.
    fn clear(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}
