use crate::cycle::Progress;
use crate::database::{Fenced, Holding, Term};
use crate::send::Wake;
use crate::telemetry::{self, Door, Failure};
use crate::{Pace, unix_now};
use analytics_domain::{
    DailyReport, Day, Observed, ReportClock, ReportKind, ReportReads, Source, TimeZone, UnixMillis,
};
use analytics_storage::Store;
use analytics_telegram::Message;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

// The daily report's clock (spec §7): while the lock is held, at its take, at each REPORT_AT and at least each cycle, it
// asks the service's own database which report is owed, the one covering the date before the latest REPORT_AT passed in
// the owner's time zone, and makes it unless it is kept. A report for an earlier date that was never made is never made.
pub struct Clock {
    pub zone: TimeZone,
    // The sources the service reads; every number of one it does not is not read.
    pub configured: Vec<Source>,
    pub store: Store,
    pub pace: Pace,
    pub holding: Holding,
    pub wake: Wake,
}

// What the clock did about the report owed at an instant: made it, rendering in `parts`; found it kept, by this process
// or another; or made it under a lock lost before its commit, which dropped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Made { parts: usize },
    Exists,
    Dropped,
}

impl Clock {
    // The longest the loop goes without progress, where `fenced` bounds fenced work: a wait of at most a cycle, then the
    // clock, whether its report is kept and what the report reads, each a statement on a session of its own, and its
    // fenced commit.
    pub fn bound(pace: Pace, fenced: Duration) -> Duration {
        pace.cycle + Store::CONNECT_DEADLINE + pace.statement * 3 + fenced
    }

    pub async fn run(self, progress: Progress, stop: CancellationToken) {
        // The date whose report this loop found kept, or made, in a term: it is not asked about again in that term.
        let mut known: Option<(Term, Day)> = None;
        loop {
            let Some(term) = self.holding.term() else {
                progress.made();
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = self.holding.taken() => {}
                    _ = tokio::time::sleep(self.pace.cycle) => {}
                }
                continue;
            };
            let kept = known.filter(|(of, _)| *of == term).map(|(_, day)| day);
            let Some(asked) = stop
                .run_until_cancelled(self.make(term, unix_now(), kept))
                .await
            else {
                return;
            };
            if let Some((clock, made)) = asked
                && made != Some(Outcome::Dropped)
            {
                known = Some((term, clock.covers.day));
            }
            progress.made();
            // The next REPORT_AT, and at least each cycle so a clock that jumped is caught within one; after a failure of
            // the store, a retry's wait.
            let wait = match asked {
                Some((clock, _)) => {
                    let until = clock.next.0.saturating_sub(unix_now().0);
                    let until = Duration::from_millis(u64::try_from(until).unwrap_or(0));
                    until.clamp(Duration::from_millis(1), self.pace.cycle)
                }
                None => self.pace.retry,
            };
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
        }
    }

    // Reads the clock at `at` and, unless the date its report covers is `kept`, already found kept in `term`, makes that
    // report: unless one is kept for its date, it reads what the report reads, assembles it, keeps it on the lock's session
    // in `term` and wakes the sender. The clock and what was done, nothing when the date was known kept; none when the
    // service's own database failed, which its line says.
    pub async fn make(
        &self,
        term: Term,
        at: UnixMillis,
        kept: Option<Day>,
    ) -> Option<(ReportClock, Option<Outcome>)> {
        // What the store answered for the clock's date: nothing asked, the date being known kept; kept; or not kept, with
        // what the report reads and how many alerts this build left out.
        enum Found {
            Known,
            Kept,
            Unkept(Observed, usize),
        }
        let started = Instant::now();
        let kind = ReportKind::Daily;
        let loaded = async {
            let mut session = self
                .store
                .connect(self.pace.statement)
                .await
                .map_err(|error| (Failure::StoreConnect(Door::Clock), error, None))?;
            let loaded = async {
                let clock = session.report_clock(&self.zone, at).await?;
                let day = clock.covers.day;
                if kept == Some(day) {
                    return Ok((clock, Found::Known));
                }
                if session.reported(kind, day).await? {
                    return Ok((clock, Found::Kept));
                }
                let (observed, undecodable) =
                    session.observe(&ReportReads::new(clock.covers, at)).await?;
                Ok((clock, Found::Unkept(observed, undecodable)))
            }
            .await;
            session.close().await;
            loaded.map_err(|error| (Failure::StoreRead(Door::Clock), error, Some("report")))
        }
        .await;
        let (clock, found) = match loaded {
            Ok(loaded) => loaded,
            Err((failure, error, what)) => {
                telemetry::store_failed(failure, error, "failed", what, None, started);
                said(None, Err(("failed", error.cause())), started);
                return None;
            }
        };
        let period = clock.covers.day;
        let (observed, undecodable) = match found {
            Found::Known => return Some((clock, None)),
            Found::Kept => {
                said(Some(period), Ok(Outcome::Exists), started);
                return Some((clock, Some(Outcome::Exists)));
            }
            Found::Unkept(observed, undecodable) => (observed, undecodable),
        };
        telemetry::undecodable(Door::Clock, "alerts", undecodable);
        let report = DailyReport::new(clock.covers, at, &self.configured, &observed);
        let parts = Message::report(&report).len();
        let committed = self
            .holding
            .fenced(term, self.pace.statement, async |lock| {
                lock.keep_report(kind, &report).await
            })
            .await;
        let made = match committed {
            Fenced::Done(Some(_)) => Outcome::Made { parts },
            Fenced::Done(None) => Outcome::Exists,
            Fenced::Dropped => Outcome::Dropped,
            Fenced::Failed(error) => {
                let failure = Failure::StoreRecord(Door::Clock);
                telemetry::store_failed(failure, error, "failed", None, None, started);
                said(Some(period), Err(("failed", error.cause())), started);
                return None;
            }
            // The term ended with it, and what landed is sent at once.
            Fenced::Unknown(error) => {
                let failure = Failure::StoreRecord(Door::Clock);
                telemetry::store_failed(failure, error, "unknown", None, None, started);
                said(Some(period), Err(("unknown", error.cause())), started);
                self.wake.wake(Door::Clock);
                return None;
            }
        };
        said(Some(period), Ok(made), started);
        if let Outcome::Made { .. } = made {
            self.wake.wake(Door::Clock);
        }
        Some((clock, Some(made)))
    }
}

// The line of what the clock did about the report of `period` (spec §11): made, with its parts; found kept; dropped with
// the lock; or a failure of the service's own database, `failed` or `unknown`, with its cause, after that failure's own
// line. Never the zone, nor a number the report shows.
fn said(period: Option<Day>, made: Result<Outcome, (&'static str, &str)>, started: Instant) {
    let period = period.map(|day| day.to_string());
    let kind = ReportKind::Daily.as_str();
    let duration_ms = started.elapsed().as_millis() as u64;
    let door = Door::Clock.as_str();
    match made {
        Ok(Outcome::Made { parts }) => tracing::info!(
            operation = "report.make",
            product = "analytics",
            door,
            kind,
            period,
            outcome = "made",
            parts,
            duration_ms,
            "made"
        ),
        Ok(Outcome::Exists) => tracing::info!(
            operation = "report.make",
            product = "analytics",
            door,
            kind,
            period,
            outcome = "exists",
            duration_ms,
            "exists"
        ),
        Ok(Outcome::Dropped) => tracing::warn!(
            operation = "report.make",
            product = "analytics",
            door,
            kind,
            period,
            outcome = "dropped",
            cause = "lock_lost",
            duration_ms,
            "dropped"
        ),
        Err((outcome, cause)) => tracing::error!(
            operation = "report.make",
            product = "analytics",
            door,
            kind,
            period,
            outcome,
            cause,
            duration_ms,
            "{outcome}"
        ),
    }
}
