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

// The listing worker's pass: one stale listing refreshed, answered by its tree; none while no listing is stale.
pub trait ListingPass: Send + Sync {
    fn refresh_next(&self) -> impl Future<Output = Result<Option<TreeId>, RefreshFailure>> + Send;
}

// Runs its pass in turn until stopped, resting while no listing is stale or after a failed or panicked pass.
pub struct ListingWorker<P> {
    pass: P,
    rest: Duration,
}

impl<P: ListingPass> ListingWorker<P> {
    pub fn new(pass: P, rest: Duration) -> Self {
        Self { pass, rest }
    }

    // A stop lets the pass under way finish, and ends a rest at once.
    pub async fn run(self, stop: CancellationToken) {
        loop {
            let pass = AssertUnwindSafe(self.pass.refresh_next()).catch_unwind().await;
            let rest = match pass {
                Ok(Ok(Some(_))) => Duration::ZERO,
                Ok(Ok(None)) => self.rest,
                Ok(Err(failure)) => {
                    tracing::warn!(%failure, "the listing worker's pass failed: it rests and tries again");
                    self.rest
                }
                Err(_) => {
                    tracing::error!("the listing worker's pass panicked: it rests and tries again");
                    self.rest
                }
            };

            let Some(()) = stop.run_until_cancelled(tokio::time::sleep(rest)).await else {
                return;
            };
        }
    }
}

// The pass over the store: the longest stale listing claimed for a lease at the clock's now, then refreshed.
pub struct PgListingPass {
    claim: ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter>,
    refresh: RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter>,
    clock: Arc<dyn Clock>,
}

impl PgListingPass {
    pub fn new(store: PgStore, codec: Arc<RecordCodec>, clock: Arc<dyn Clock>) -> Self {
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
    use tokio::time::Instant;
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;
    use crate::telemetry::{CapturedLines, Telemetry};

    // What one of the fake's passes does.
    enum Step {
        Fail,
        Panic,
        FindNone,
        StopAndRefresh(CancellationToken),
    }

    // Plays its steps in turn, then finds none stale; notes how each pass ended, in whole seconds since it was made.
    struct ScriptedPass {
        steps: Mutex<VecDeque<Step>>,
        made: Instant,
        notes: Arc<Mutex<Vec<String>>>,
    }

    impl ScriptedPass {
        fn new(steps: Vec<Step>, notes: Arc<Mutex<Vec<String>>>) -> Self {
            Self {
                steps: Mutex::new(VecDeque::from(steps)),
                made: Instant::now(),
                notes,
            }
        }

        fn note(&self, ended: &str) {
            let at = self.made.elapsed().as_secs();
            self.notes.lock().unwrap().push(format!("{ended} at {at}s"));
        }
    }

    impl ListingPass for ScriptedPass {
        async fn refresh_next(&self) -> Result<Option<TreeId>, RefreshFailure> {
            let step = self.steps.lock().unwrap().pop_front();

            match step {
                Some(Step::Fail) => {
                    self.note("failed");
                    Err(RefreshFailure::Contended {
                        tree: Some(TreeId::derived(1)),
                        attempts: 3,
                    })
                }
                Some(Step::Panic) => {
                    self.note("panicked");
                    panic!("Big panic");
                }
                Some(Step::StopAndRefresh(stop)) => {
                    stop.cancel();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    self.note("refreshed");
                    Ok(Some(TreeId::derived(1)))
                }
                Some(Step::FindNone) | None => {
                    self.note("found none");
                    Ok(None)
                }
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_pass_that_fails_or_panics_is_logged_and_the_worker_rests_and_goes_on() {
        let stop = CancellationToken::new();
        let notes = Arc::new(Mutex::new(Vec::new()));
        let steps = vec![Step::Fail, Step::Panic, Step::StopAndRefresh(stop.clone())];
        let pass = ScriptedPass::new(steps, Arc::clone(&notes));

        let captured = CapturedLines::new();
        let subscriber =
            tracing_subscriber::registry().with(Telemetry::json_lines(captured.clone()));
        let _lines = tracing::subscriber::set_default(subscriber);

        ListingWorker::new(pass, Duration::from_secs(2)).run(stop).await;

        let logged: Vec<Value> = captured
            .text()
            .lines()
            .map(|line| {
                let mut event: Value = serde_json::from_str(line).unwrap();
                event.as_object_mut().unwrap().remove("timestamp");
                event
            })
            .collect();

        assert_eq!(
            *notes.lock().unwrap(),
            ["failed at 0s", "panicked at 2s", "refreshed at 5s"]
        );
        assert_eq!(
            logged,
            [
                json!({
                    "level": "WARN",
                    "failure": "the refresh of t_0000000000000001 moved under each of 3 attempts",
                    "message": "the listing worker's pass failed: it rests and tries again",
                }),
                json!({
                    "level": "ERROR",
                    "message": "the listing worker's pass panicked: it rests and tries again",
                }),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_during_the_rest_ends_the_worker_at_once() {
        let stop = CancellationToken::new();
        let notes = Arc::new(Mutex::new(Vec::new()));
        let pass = ScriptedPass::new(vec![Step::FindNone], Arc::clone(&notes));
        let rest = Duration::from_secs(2);
        let started = Instant::now();

        let worker = tokio::spawn(ListingWorker::new(pass, rest).run(stop.clone()));
        tokio::time::sleep(rest / 2).await;
        stop.cancel();
        worker.await.unwrap();

        assert_eq!(*notes.lock().unwrap(), ["found none at 0s"]);
        assert_eq!(started.elapsed(), rest / 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_during_a_pass_lets_it_finish_and_runs_nothing_after_it() {
        let stop = CancellationToken::new();
        let notes = Arc::new(Mutex::new(Vec::new()));
        let pass = ScriptedPass::new(vec![Step::StopAndRefresh(stop.clone())], Arc::clone(&notes));
        let started = Instant::now();

        ListingWorker::new(pass, Duration::from_secs(2)).run(stop).await;

        assert_eq!(*notes.lock().unwrap(), ["refreshed at 1s"]);
        assert_eq!(started.elapsed(), Duration::from_secs(1));
    }
}
