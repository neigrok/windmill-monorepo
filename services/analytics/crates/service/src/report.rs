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
// the owner's time zone, and makes it unless it, or one for a later date, is kept. A report for an earlier date that was
// never made is never made. Makes that fail in a row back off on `pace.backoff`.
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
    // The longest the loop goes without progress, where `fenced` bounds fenced work: a wait of at most a cycle, then
    // whether the zone is one it takes, the clock, whether its report is kept and what the report reads, each a statement
    // on a session of its own, and its fenced commit.
    pub fn bound(pace: Pace, fenced: Duration) -> Duration {
        pace.cycle + Store::CONNECT_DEADLINE + pace.statement * 4 + fenced
    }

    pub async fn run(self, progress: Progress, stop: CancellationToken) {
        // The date whose report this loop found kept, or made, in a term: it is not asked about again in that term.
        let mut known: Option<(Term, Day)> = None;
        // The makes in a row that the clock did not answer.
        let mut failures: u32 = 0;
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
            // The next REPORT_AT, and at least each cycle so a clock that jumped is caught within one; after failures in a
            // row, their backoff, making progress each cycle of it.
            let wait = match asked {
                Some((clock, _)) => {
                    failures = 0;
                    let until = clock.next.0.saturating_sub(unix_now().0);
                    let until = Duration::from_millis(u64::try_from(until).unwrap_or(0));
                    until.clamp(Duration::from_millis(1), self.pace.cycle)
                }
                None => {
                    failures = failures.saturating_add(1);
                    self.pace.backoff.after(failures)
                }
            };
            let until = Instant::now() + wait;
            while let Some(left) = until
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
            {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tokio::time::sleep(left.min(self.pace.cycle)) => progress.made(),
                }
            }
        }
    }

    // Reads the clock at `at` and, unless the date its report covers is `kept`, already found kept in `term`, makes that
    // report: unless one is kept for its date or a later one, it reads what the report reads, assembles it, keeps it on
    // the lock's session in `term` and wakes the sender. The clock and what was done, nothing when the date was known
    // kept; none when the zone is one the service does not take or its own database failed, which its line says.
    pub async fn make(
        &self,
        term: Term,
        at: UnixMillis,
        kept: Option<Day>,
    ) -> Option<(ReportClock, Option<Outcome>)> {
        // What the store answered: no clock, the zone being one the service does not take; the clock, and nothing asked,
        // its date being known kept; kept; or not kept, with what the report reads and how many alerts this build left out.
        enum Found {
            ZoneUnknown,
            Known(ReportClock),
            Kept(ReportClock),
            Unkept(ReportClock, Observed, usize),
        }
        let started = Instant::now();
        let kind = ReportKind::Daily;
        // The date the clock answered with, which every line after it names.
        let mut period = None;
        let loaded = async {
            let mut session = self
                .store
                .connect(self.pace.statement)
                .await
                .map_err(|error| (Failure::StoreConnect(Door::Clock), error, None))?;
            let found = async {
                let Some(clock) = session.report_clock(&self.zone, at).await? else {
                    return Ok(Found::ZoneUnknown);
                };
                let day = clock.covers.day;
                period = Some(day);
                if kept == Some(day) {
                    return Ok(Found::Known(clock));
                }
                if session.reported(kind, day).await? {
                    return Ok(Found::Kept(clock));
                }
                let (observed, undecodable) =
                    session.observe(&ReportReads::new(clock.covers, at)).await?;
                Ok(Found::Unkept(clock, observed, undecodable))
            }
            .await;
            session.close().await;
            found.map_err(|error| (Failure::StoreRead(Door::Clock), error, Some("report")))
        }
        .await;
        let found = match loaded {
            Ok(found) => found,
            Err((failure, error, what)) => {
                telemetry::store_failed(failure, error, "failed", what, None, started);
                said(period, Err(("failed", error.cause(), None)), started);
                return None;
            }
        };
        let (clock, observed, undecodable) = match found {
            // Never a report on an offset the zone does not have: the make fails, and is reported, until the zone is
            // one the service takes.
            Found::ZoneUnknown => {
                let sentry_event_id = telemetry::report(Failure::ReportMake, "zone_unknown", &[]);
                said(
                    None,
                    Err(("failed", "zone_unknown", sentry_event_id)),
                    started,
                );
                return None;
            }
            Found::Known(clock) => return Some((clock, None)),
            Found::Kept(clock) => {
                said(period, Ok(Outcome::Exists), started);
                return Some((clock, Some(Outcome::Exists)));
            }
            Found::Unkept(clock, observed, undecodable) => (clock, observed, undecodable),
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
                said(period, Err(("failed", error.cause(), None)), started);
                return None;
            }
            // The term ended with it, and what landed is sent at once.
            Fenced::Unknown(error) => {
                let failure = Failure::StoreRecord(Door::Clock);
                telemetry::store_failed(failure, error, "unknown", None, None, started);
                said(period, Err(("unknown", error.cause(), None)), started);
                self.wake.wake(Door::Clock);
                return None;
            }
        };
        said(period, Ok(made), started);
        if let Outcome::Made { .. } = made {
            self.wake.wake(Door::Clock);
        }
        Some((clock, Some(made)))
    }
}

// The line of what the clock did about the report of `period`, once the clock answered with it (spec §11): made, with
// its parts; found kept; dropped with the lock; or a failure, `failed` or `unknown`, with its cause: of the service's own
// database after that failure's own line, or `zone_unknown`, which this line reports with its Sentry event. Never the
// zone, nor a number the report shows.
fn said(
    period: Option<Day>,
    made: Result<Outcome, (&'static str, &str, Option<String>)>,
    started: Instant,
) {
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
        Err((outcome, cause, sentry_event_id)) => tracing::error!(
            operation = "report.make",
            product = "analytics",
            door,
            kind,
            period,
            outcome,
            cause,
            sentry_event_id,
            duration_ms,
            "{outcome}"
        ),
    }
}
