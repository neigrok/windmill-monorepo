use std::time::Duration;

use actions::errors::ActionFailure;
use actions::measure_owed_work::MeasureOwedWork;
use echoes::owed_work::OwedWork;
use futures_util::future::BoxFuture;
use service_shell::running::Worker;
use storage::echo_tables::PgEchoTables;
use sync_postgres::store::PgStore;
use tokio_util::sync::CancellationToken;

use crate::product::JOURNAL;

// What the watch asks: how much Echoes owes now.
pub trait OwedMeasure: Send + Sync {
    fn measure(&self) -> impl Future<Output = Result<OwedWork, ActionFailure>> + Send;
}

impl OwedMeasure for MeasureOwedWork<PgStore, PgEchoTables> {
    async fn measure(&self) -> Result<OwedWork, ActionFailure> {
        self.run().await
    }
}

// Tells every hour what Echoes owes, and reports where a day of it came to nothing, not taken up or without an answer.
pub struct OwedWatch<M> {
    owed: M,
}

impl<M: OwedMeasure> OwedWatch<M> {
    pub const REST: Duration = Duration::from_secs(60 * 60);

    pub fn new(owed: M) -> Self {
        Self { owed }
    }
}

impl<M: OwedMeasure + 'static> Worker for OwedWatch<M> {
    fn name(&self) -> &'static str {
        "echoes_watch"
    }

    fn rest(&self) -> Duration {
        Self::REST
    }

    fn pass<'a>(&'a mut self, _: &'a CancellationToken) -> BoxFuture<'a, Duration> {
        Box::pin(async {
            let operation = JOURNAL.operation("echo.owed");

            match self.owed.measure().await {
                Ok(owed) => {
                    let ready = owed.ready_count();
                    let oldest_wait_ms = owed.oldest_wait_millis();
                    let unanswered_ms = owed.unanswered_millis();
                    let neglected = owed.neglected_count();
                    if neglected == 0 {
                        tracing::info!(
                            operation,
                            outcome = "ok",
                            ready,
                            oldest_wait_ms,
                            unanswered_ms
                        );
                    } else {
                        tracing::error!(
                            operation,
                            outcome = "neglected",
                            ready,
                            oldest_wait_ms,
                            unanswered_ms,
                            neglected,
                            "pages are owed their echoes and none were derived for a day"
                        );
                    }
                }
                Err(failure) if failure.is_transient() => {
                    tracing::warn!(operation, outcome = "transient", error = %failure);
                }
                Err(failure) => {
                    tracing::error!(operation, outcome = "fault", error = %failure);
                }
            }

            Self::REST
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    use echoes::echo_account::{EchoAccount, EchoesAnswer};
    use echoes::ids::AccountId;
    use echoes::owed_work::Backlog;
    use product_journal::clock::EpochMillis;
    use serde_json::{Value, json};
    use service_process::telemetry::CapturedLines;
    use sync_server::errors::{AdapterReport, StoreFault, TransientCause};

    use super::*;

    // Measures what it was told to, one after another.
    struct FakeMeasure(Mutex<VecDeque<Result<OwedWork, ActionFailure>>>);

    impl OwedMeasure for FakeMeasure {
        async fn measure(&self) -> Result<OwedWork, ActionFailure> {
            self.0.lock().unwrap().pop_front().unwrap()
        }
    }

    #[tokio::test]
    async fn the_watch_tells_what_is_owed_every_hour_and_reports_what_nobody_did_for_a_day() {
        let captured = CapturedLines::new();
        let _installed = captured.install();

        let day = EpochMillis::DAY_MILLIS;
        let john = AccountId::new("John");
        let answer = EchoesAnswer::new(true, EpochMillis::new(1));
        let account = EchoAccount::first(john.clone()).hear(answer).unwrap();
        let accounts = HashMap::from([(john.clone(), account)]);
        let since = EpochMillis::new(100 * day);
        let owed_after = |waited: u64, ready_since, unanswered_since| {
            let backlog = Backlog::new(john.clone(), 3, ready_since, unanswered_since);
            let now = EpochMillis::new(100 * day + waited);
            OwedWork::new(&[backlog], &accounts, EpochMillis::new(day), now)
        };
        let outage = AdapterReport::new("postgres", "Big outage");
        let measures = VecDeque::from([
            Ok(owed_after(1_000, Some(since), Some(since))),
            Ok(owed_after(2 * day, Some(since), None)),
            Ok(owed_after(2 * day, None, Some(since))),
            Err(ActionFailure::Store(StoreFault::Transient(
                TransientCause::Connection(outage),
            ))),
        ]);

        let mut watch = OwedWatch::new(FakeMeasure(Mutex::new(measures)));
        let stop = CancellationToken::new();
        let mut rests = Vec::new();
        for _ in 0..4 {
            rests.push(watch.pass(&stop).await.as_secs());
        }

        let told = captured.lines();
        let lines = told.lines().map(|line| {
            let mut line = serde_json::from_str::<Value>(line).unwrap();
            line.as_object_mut().unwrap().remove("timestamp");
            line
        });
        assert_eq!(rests, [3_600; 4]);
        assert_eq!(
            lines.collect::<Vec<_>>(),
            [
                json!({"level": "INFO", "operation": "journal.echo.owed", "outcome": "ok",
                    "ready": 3, "oldest_wait_ms": 1_000, "unanswered_ms": 1_000}),
                json!({"level": "ERROR", "operation": "journal.echo.owed", "outcome": "neglected",
                    "ready": 3, "oldest_wait_ms": 2 * day, "unanswered_ms": 0, "neglected": 1,
                    "message": "pages are owed their echoes and none were derived for a day"}),
                json!({"level": "ERROR", "operation": "journal.echo.owed", "outcome": "neglected",
                    "ready": 3, "oldest_wait_ms": 0, "unanswered_ms": 2 * day, "neglected": 1,
                    "message": "pages are owed their echoes and none were derived for a day"}),
                json!({"level": "WARN", "operation": "journal.echo.owed", "outcome": "transient",
                    "error": "transient connection failure (postgres: Big outage)"}),
            ]
        );
    }
}
