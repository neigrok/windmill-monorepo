use std::sync::Arc;
use std::time::Duration;

use actions::claim_listing_refresh::ClaimListingRefresh;
use actions::errors::RefreshFailure;
use actions::refresh_listing::RefreshListing;
use binding::codec::RecordCodec;
use futures_util::future::BoxFuture;
use product_roadmap::ids::TreeId;
use product_roadmap::time::EpochMillis;
use service_shell::running::Worker;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Clock;
use tokio_util::sync::CancellationToken;

// The listing worker's pass: one stale listing refreshed, answered by its tree; none while no listing is stale.
pub trait ListingPass: Send + Sync {
    fn refresh_next(&self) -> impl Future<Output = Result<Option<TreeId>, RefreshFailure>> + Send;
}

// Refreshes one stale listing a pass, resting while none is stale or after a pass that failed.
pub struct ListingWorker<P> {
    pass: P,
    rest: Duration,
}

impl<P: ListingPass> ListingWorker<P> {
    pub fn new(pass: P, rest: Duration) -> Self {
        Self { pass, rest }
    }
}

impl<P: ListingPass + 'static> Worker for ListingWorker<P> {
    fn name(&self) -> &'static str {
        "listing"
    }

    fn rest(&self) -> Duration {
        self.rest
    }

    fn pass<'a>(&'a mut self, _: &'a CancellationToken) -> BoxFuture<'a, Duration> {
        Box::pin(async {
            match self.pass.refresh_next().await {
                Ok(Some(_)) => Duration::ZERO,
                Ok(None) => self.rest,
                Err(failure) => {
                    tracing::warn!(%failure, "the listing worker's pass failed: it rests and tries again");
                    self.rest
                }
            }
        })
    }
}

// The pass over the store: the longest stale listing claimed for a lease at the clock's now, then refreshed.
pub struct PgListingPass {
    claim: ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter>,
    refresh: RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter>,
    clock: Arc<dyn Clock>,
}

impl PgListingPass {
    pub fn new(store: Arc<PgStore>, codec: Arc<RecordCodec>, clock: Arc<dyn Clock>) -> Self {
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

        Self {
            claim,
            refresh,
            clock,
        }
    }
}

impl ListingPass for PgListingPass {
    async fn refresh_next(&self) -> Result<Option<TreeId>, RefreshFailure> {
        let now = EpochMillis::new(self.clock.now().get());
        let Some(claimed) = self.claim.run(now).await? else {
            return Ok(None);
        };

        self.refresh.run(claimed.tree()).await?;

        Ok(Some(claimed.tree()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use serde_json::{Value, json};
    use service_process::telemetry::CapturedLines;

    use super::*;

    // Answers its passes in turn as they are given.
    struct ScriptedPass(Mutex<VecDeque<Result<Option<TreeId>, RefreshFailure>>>);

    impl ListingPass for ScriptedPass {
        async fn refresh_next(&self) -> Result<Option<TreeId>, RefreshFailure> {
            self.0.lock().unwrap().pop_front().unwrap()
        }
    }

    #[tokio::test]
    async fn a_pass_that_found_a_stale_listing_is_followed_at_once_and_any_other_after_the_rest() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let contended = RefreshFailure::Contended {
            tree: Some(TreeId::derived(1)),
            attempts: 3,
        };
        let passes = VecDeque::from([Ok(Some(TreeId::derived(1))), Ok(None), Err(contended)]);
        let mut worker =
            ListingWorker::new(ScriptedPass(Mutex::new(passes)), Duration::from_secs(2));
        let stop = CancellationToken::new();

        let rests = [
            worker.pass(&stop).await,
            worker.pass(&stop).await,
            worker.pass(&stop).await,
        ];

        assert_eq!(rests.map(|rest| rest.as_secs()), [0, 2, 2]);
        let mut logged: Value = serde_json::from_str(captured.lines().trim()).unwrap();
        logged.as_object_mut().unwrap().remove("timestamp");
        assert_eq!(
            logged,
            json!({
                "level": "WARN",
                "failure": "the refresh of t_0000000000000001 moved under each of 3 attempts",
                "message": "the listing worker's pass failed: it rests and tries again",
            })
        );
    }
}
