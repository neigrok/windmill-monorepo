use std::sync::Arc;
use std::time::Duration;

use actions::claim_listing_refresh::ClaimListingRefresh;
use actions::refresh_listing::RefreshListing;
use binding::codec::RecordCodec;
use domain::time::EpochMillis;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Clock;
use tokio_util::sync::CancellationToken;

use crate::clock::WallClock;

// The listing worker: claims the longest stale listing and refreshes it, one after
// another, and rests while none is stale.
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
            let now = EpochMillis::new(WallClock.now().get());
            match self.claim.run(now).await {
                Ok(Some(claimed)) => {
                    if let Err(failure) = self.refresh.run(claimed.tree()).await {
                        tracing::warn!(%failure, "a listing was not refreshed: its claim lapses for another try");
                    }
                    continue;
                }
                Ok(None) => {}
                Err(failure) => tracing::warn!(%failure, "no listing was claimed"),
            }

            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep(Self::REST) => {}
            }
        }
    }
}
