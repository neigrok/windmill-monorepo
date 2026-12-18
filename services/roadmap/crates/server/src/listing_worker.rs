use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use actions::claim_listing_refresh::ClaimListingRefresh;
use actions::errors::RefreshFailure;
use actions::refresh_listing::RefreshListing;
use binding::codec::RecordCodec;
use domain::ids::TreeId;
use domain::time::EpochMillis;
use futures_util::FutureExt;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Clock;
use tokio_util::sync::CancellationToken;

use crate::clock::WallClock;

// The listing worker: claims the longest stale listing and refreshes it, one after another, and rests while none is
// stale. A pass that fails or panics is logged and its claim lapses for another try; the worker rests and goes on
// until it is stopped.
pub struct ListingWorker {
    claim: ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter>,
    refresh: RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter>,
}

impl ListingWorker {
    pub const REST: Duration = Duration::from_secs(2);

    pub fn new(store: PgStore, codec: Arc<RecordCodec>) -> Self {
        let store = Arc::new(store);
        let claim = ClaimListingRefresh::new(
            Arc::clone(&store),
            PgRefreshes::new(),
            PgBatchWriter::tables(),
        );
        let refresh = RefreshListing::new(
            store,
            codec,
            PgRefreshes::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );

        Self { claim, refresh }
    }

    pub async fn run(self, stop: CancellationToken) {
        loop {
            let pass = AssertUnwindSafe(self.refresh_next()).catch_unwind().await;
            let rest = match pass {
                Ok(Ok(Some(_))) => Duration::ZERO,
                Ok(Ok(None)) => Self::REST,
                Ok(Err(failure)) => {
                    tracing::warn!(%failure, "the listing worker's pass failed: it rests and tries again");
                    Self::REST
                }
                Err(_) => {
                    tracing::error!("the listing worker's pass panicked: it rests and tries again");
                    Self::REST
                }
            };

            tokio::select! {
                biased;
                () = stop.cancelled() => return,
                () = tokio::time::sleep(rest) => {}
            }
        }
    }

    // One pass: the longest stale listing claimed and refreshed, answered by its tree; none while no listing is stale.
    pub async fn refresh_next(&self) -> Result<Option<TreeId>, RefreshFailure> {
        let now = EpochMillis::new(WallClock.now().get());
        let Some(claimed) = self.claim.run(now).await? else {
            return Ok(None);
        };

        self.refresh.run(claimed.tree()).await?;

        Ok(Some(claimed.tree()))
    }
}
