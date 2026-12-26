use std::sync::Arc;
use std::time::{Duration, Instant};

use actions::derive_echoes::{DerivationEnd, DeriveEchoes, Passed};
use actions::errors::ActionFailure;
use echoes::answers::Refusal;
use echoes::echo_page::DueCause;
use echoes::work::Work;
use futures_util::future::BoxFuture;
use models::ai_service::AiServiceClient;
use models::embedder::EmbedderClient;
use models::platform::PlatformClient;
use product_journal::clock::EpochMillis;
use service_shell::running::Worker;
use storage::echo_tables::PgEchoTables;
use sync_postgres::store::PgStore;
use sync_server::ports::clock::Clock;
use tokio_util::sync::CancellationToken;

use crate::product::JOURNAL;

// One pass of Echoes' worker: the page owed first brought one step further.
pub trait EchoPass: Send + Sync {
    fn derive_next(
        &mut self,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<Passed, ActionFailure>> + Send;
}

impl EchoPass
    for DeriveEchoes<PgStore, PgEchoTables, PlatformClient, AiServiceClient, EmbedderClient>
{
    async fn derive_next(&mut self, stop: &CancellationToken) -> Result<Passed, ActionFailure> {
        self.run(stop).await
    }
}

// Derives echoes a page a pass, and tells each derivation once, by what it was, made and ended with, and by no one's words.
pub struct EchoesWorker<P> {
    pass: P,
    clock: Arc<dyn Clock>,
}

impl<P: EchoPass> EchoesWorker<P> {
    // After a pass the store refused for a moment, and after one that failed or panicked.
    pub const SHORT_REST: Duration = Duration::from_secs(10);
    pub const LONG_REST: Duration = Duration::from_secs(5 * 60);

    pub fn new(pass: P, clock: Arc<dyn Clock>) -> Self {
        Self { pass, clock }
    }

    pub fn log(passed: Passed, duration_ms: u64) {
        match passed {
            Passed::Derived { cause, work, end } => {
                Self::log_derivation(cause, work, end, duration_ms);
            }
            Passed::Reopened { accounts } => {
                let operation = JOURNAL.operation("echo.reopen");
                tracing::info!(operation, outcome = "ok", accounts, duration_ms);
            }
            Passed::NoEmbedder => {
                let operation = JOURNAL.operation("echo.derive");
                tracing::warn!(operation, outcome = "waiting", code = "no_embedder");
            }
            Passed::EmbedderMoving => {
                let operation = JOURNAL.operation("echo.derive");
                tracing::warn!(operation, outcome = "waiting", code = "embedder_moving");
            }
            Passed::Idle | Passed::Paused { .. } => {}
        }
    }

    // One that is told to Sentry is titled by the name its history goes by.
    fn log_derivation(cause: DueCause, work: Work, end: DerivationEnd, duration_ms: u64) {
        let operation = JOURNAL.operation("echo.derive");
        let cause = cause.name();
        let work = work.name();

        match end {
            DerivationEnd::Done { cut_count, judged } => {
                let proposed = judged.proposed_count;
                let kept = judged.kept_count;
                tracing::info!(
                    operation,
                    outcome = "ok",
                    cause,
                    work,
                    cut = cut_count,
                    proposed,
                    kept,
                    duration_ms
                );
            }
            DerivationEnd::Lost => {
                tracing::info!(operation, outcome = "lost", cause, work, duration_ms);
            }
            DerivationEnd::Refused(refusal) => {
                let code = Refusal::code(refusal);
                let outcome = "refused";
                match refusal.report() {
                    Some(report) => {
                        let title = report.name();
                        tracing::error!(
                            operation,
                            outcome,
                            cause,
                            work,
                            code,
                            duration_ms,
                            "{title}"
                        );
                    }
                    None => {
                        tracing::warn!(operation, outcome, cause, work, code, duration_ms);
                    }
                }
            }
        }
    }
}

impl<P: EchoPass + 'static> Worker for EchoesWorker<P> {
    fn name(&self) -> &'static str {
        "echoes"
    }

    fn rest(&self) -> Duration {
        Self::LONG_REST
    }

    fn pass<'a>(&'a mut self, stop: &'a CancellationToken) -> BoxFuture<'a, Duration> {
        Box::pin(async {
            let began = Instant::now();
            let passed = self.pass.derive_next(stop).await;
            let duration_ms = began.elapsed().as_millis() as u64;

            let failure = match passed {
                Ok(passed) => {
                    Self::log(passed, duration_ms);
                    return passed.rest(EpochMillis::new(self.clock.now().get()));
                }
                Err(failure) => failure,
            };

            let operation = JOURNAL.operation("echo.derive");
            if failure.is_transient() {
                tracing::warn!(operation, outcome = "transient", duration_ms, error = %failure);
                return Self::SHORT_REST;
            }
            tracing::error!(operation, outcome = "fault", duration_ms, error = %failure);
            Self::LONG_REST
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use actions::judge_page::Judged;
    use serde_json::{Value, json};
    use service_process::telemetry::CapturedLines;
    use sync_core::clock::EpochMs;
    use sync_server::errors::{AdapterReport, FaultCause, StoreFault, TransientCause};

    use super::*;

    // Ends its passes as it was told to, one after another.
    struct FakePass(VecDeque<Result<Passed, ActionFailure>>);

    impl EchoPass for FakePass {
        async fn derive_next(&mut self, _: &CancellationToken) -> Result<Passed, ActionFailure> {
            self.0.pop_front().unwrap()
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> EpochMs {
            EpochMs::new(10_000).unwrap()
        }
    }

    // How long each pass has the worker rest, and the lines it told, but for how long it took.
    async fn worked(passes: Vec<Result<Passed, ActionFailure>>) -> (Vec<u64>, Vec<Value>) {
        let captured = CapturedLines::default();
        let _capturing = captured.install();
        let count = passes.len();
        let mut worker = EchoesWorker::new(FakePass(passes.into()), Arc::new(FixedClock));
        let stop = CancellationToken::new();

        let mut rests = Vec::new();
        for _ in 0..count {
            rests.push(worker.pass(&stop).await.as_secs());
        }

        let told = captured.lines();
        let lines = told.lines().map(|line| {
            let mut line = serde_json::from_str::<Value>(line).unwrap();
            let fields = line.as_object_mut().unwrap();
            for name in ["timestamp", "target", "duration_ms"] {
                fields.remove(name);
            }
            line
        });
        (rests, lines.collect())
    }

    fn derived(cause: DueCause, work: Work, end: DerivationEnd) -> Result<Passed, ActionFailure> {
        Ok(Passed::Derived { cause, work, end })
    }

    #[tokio::test]
    async fn a_derivation_is_told_once_by_what_it_made_or_what_stopped_it() {
        let saved = DueCause::Saved { opened_bytes: 40 };
        let judged = Judged {
            proposed_count: 3,
            kept_count: 2,
        };
        let refused = DerivationEnd::Refused;

        let (rests, lines) = worked(vec![
            derived(
                saved,
                Work::Derive,
                DerivationEnd::Done {
                    cut_count: 4,
                    judged,
                },
            ),
            derived(DueCause::HistoryChanged, Work::Derive, DerivationEnd::Lost),
            derived(saved, Work::CutAlone, refused(Refusal::EchoesOff)),
            derived(saved, Work::Derive, refused(Refusal::ProviderFailed)),
            derived(saved, Work::Derive, refused(Refusal::PassRefused)),
            derived(saved, Work::Derive, refused(Refusal::Unexpected)),
        ])
        .await;

        assert_eq!(rests, [0; 6]);
        assert_eq!(
            lines,
            [
                json!({"level": "INFO", "operation": "journal.echo.derive", "outcome": "ok",
                    "cause": "saved", "work": "derive", "cut": 4, "proposed": 3, "kept": 2}),
                json!({"level": "INFO", "operation": "journal.echo.derive", "outcome": "lost",
                    "cause": "history_changed", "work": "derive"}),
                json!({"level": "WARN", "operation": "journal.echo.derive", "outcome": "refused",
                    "cause": "saved", "work": "cut_alone", "code": "echoes_off"}),
                json!({"level": "ERROR", "message": "journal.echo.derive",
                    "operation": "journal.echo.derive", "outcome": "refused",
                    "cause": "saved", "work": "derive", "code": "provider_failed"}),
                json!({"level": "ERROR", "message": "journal.echo.pass_refused",
                    "operation": "journal.echo.derive", "outcome": "refused",
                    "cause": "saved", "work": "derive", "code": "pass_refused"}),
                json!({"level": "ERROR", "message": "journal.echo.unexpected_answer",
                    "operation": "journal.echo.derive", "outcome": "refused",
                    "cause": "saved", "work": "derive", "code": "unexpected"}),
            ]
        );
    }

    #[tokio::test]
    async fn a_worker_with_nothing_to_do_rests_and_one_whose_store_is_down_does_not_spin() {
        let report = || AdapterReport::new("postgres", "Big outage");
        let transient = StoreFault::Transient(TransientCause::Connection(report()));
        let fault = StoreFault::Fault(FaultCause::Adapter(report()));

        let (rests, lines) = worked(vec![
            Ok(Passed::Idle),
            Ok(Passed::Paused {
                until: EpochMillis::new(610_000),
            }),
            Ok(Passed::Reopened { accounts: 2 }),
            Ok(Passed::NoEmbedder),
            Ok(Passed::EmbedderMoving),
            Err(ActionFailure::Store(transient)),
            Err(ActionFailure::Store(fault)),
        ])
        .await;

        assert_eq!(rests, [5, 600, 0, 60, 60, 10, 300]);
        assert_eq!(
            lines,
            [
                json!({"level": "INFO", "operation": "journal.echo.reopen", "outcome": "ok", "accounts": 2}),
                json!({"level": "WARN", "operation": "journal.echo.derive", "outcome": "waiting",
                    "code": "no_embedder"}),
                json!({"level": "WARN", "operation": "journal.echo.derive", "outcome": "waiting",
                    "code": "embedder_moving"}),
                json!({"level": "WARN", "operation": "journal.echo.derive", "outcome": "transient",
                    "error": "transient connection failure (postgres: Big outage)"}),
                json!({"level": "ERROR", "operation": "journal.echo.derive", "outcome": "fault",
                    "error": "fault: postgres: Big outage"}),
            ]
        );
    }
}
