use std::collections::HashSet;
use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};

use app_store::decoding::Awaiting;
use app_store::server_api::{ApiFailure, NotificationHistoryRequest};
use domain::{Environment, Instant as EpochInstant, Lineage, Store};
use futures_util::FutureExt;
use sentry::{Hub, SentryFutureExt};
use storage::{InboxBacklog, Ledger, StorageError, SweepCandidate, SweepCursor};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::store_doors::{
    Acknowledged, AppStoreDoor, HintWritten, HistoryEntryOutcome, KeptOutcome, POSTPONED_FOR,
    PlayStoreDoor, PullScope, SweepPull,
};
use crate::telemetry::{self, Throttle};

const INBOX_OPERATION: &str = "sweep.inbox";
const DUE_OPERATION: &str = "sweep.due";
const DRIFT_OPERATION: &str = "sweep.drift";
const HISTORY_OPERATION: &str = "sweep.history";

// How often step 1 passes in the service (spec §7).
pub const EVERY: Duration = Duration::from_secs(60);

// How often steps 2 to 4 pass in the service (spec §7).
pub const HOURLY: Duration = Duration::from_secs(60 * 60);

// Sentry Cron Monitor slug and interval for the hourly sweep (steps 2 to 4).
pub const HOURLY_MONITOR_SLUG: &str = "subscriptions-hourly-sweep";
const HOURLY_MONITOR_INTERVAL_MINUTES: u64 = 60;

// Rows read at once. A pass reads page after page until exhausted or capped.
const PAGE: i64 = 100;
const MAX_PAGES: usize = 100;

// §7 step 2: pull subscriptions whose accessUntil falls within this horizon (or has passed).
const DUE_WITHIN: Duration = Duration::from_secs(60 * 60);

// §7 step 3: pull non-terminal subscriptions whose verifiedAt is older than seven days (or absent).
const STALE_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

// §7 step 4: lookback overlap before the newest inbox row, and bounded windows when replaying history.
const HISTORY_OVERLAP: Duration = Duration::from_secs(5 * 60);
const EMPTY_INBOX_HISTORY_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
const PRODUCTION_HISTORY_WINDOW: Duration = Duration::from_secs(180 * 24 * 60 * 60);
const SANDBOX_HISTORY_WINDOW: Duration = Duration::from_secs(30 * 24 * 60 * 60);

// A failure that lasts reports once in this long, though every pass meets it.
const REPORTED_EVERY: Duration = Duration::from_secs(10 * 60);

// §10: alert when unsettled (non-failed) inbox rows pile up or sit older than this after a sweep pass.
pub const INBOX_BACKLOG_MAX_ROWS: i64 = 100;
pub const INBOX_BACKLOG_MAX_AGE: Duration = Duration::from_secs(15 * 60);

pub fn history_max_window(environment: Environment) -> Duration {
    match environment {
        Environment::Production => PRODUCTION_HISTORY_WINDOW,
        Environment::Sandbox => SANDBOX_HISTORY_WINDOW,
    }
}

// The sweep (spec §7): on start and every `every` (a minute in the service), step 1 (the inbox) and beside it the
// hints and the acknowledgements claims owe the stores; on start and every `hourly_every` (an hour in the service), steps
// 2, 3 and 4 in order. The hint, acknowledgement and hourly steps each run as tasks of their own, so the inbox's step
// waits on no store's API but where a message of Google Play's asks for a reading.
pub struct Sweep {
    inbox: InboxSweep,
    store_hints: StoreHintSweep,
    acknowledgements: Option<AcknowledgementSweep>,
    hourly: HourlySweep,
    every: Duration,
    hourly_every: Duration,
}

impl Sweep {
    pub fn new(
        ledger: Ledger,
        app_store: AppStoreDoor,
        play_store: Option<PlayStoreDoor>,
        every: Duration,
        hourly_every: Duration,
    ) -> Sweep {
        Sweep {
            inbox: InboxSweep::new(ledger.clone(), app_store.clone())
                .with_play_store(play_store.clone()),
            store_hints: StoreHintSweep::new(app_store.clone()),
            acknowledgements: play_store.clone().map(AcknowledgementSweep::new),
            hourly: HourlySweep::new(ledger, app_store).with_play_store(play_store),
            every,
            hourly_every,
        }
    }

    // Every task passes until `stop`, and the sweep returns once all have.
    pub async fn run(self, stop: CancellationToken) {
        let Sweep {
            inbox,
            store_hints,
            acknowledgements,
            hourly,
            every,
            hourly_every,
        } = self;
        let hub = Hub::current();
        let hints = tokio::spawn(store_hints.run(stop.clone(), every).bind_hub(hub.clone()));
        let acknowledgements = acknowledgements.map(|acknowledgements| {
            tokio::spawn(
                acknowledgements
                    .run(stop.clone(), every)
                    .bind_hub(hub.clone()),
            )
        });
        let hourly = tokio::spawn(hourly.run(stop.clone(), hourly_every).bind_hub(hub));
        inbox.run(stop, every).await;
        let _ = hints.await;
        if let Some(acknowledgements) = acknowledgements {
            let _ = acknowledgements.await;
        }
        let _ = hourly.await;
    }
}

// One step's passes: one at once, then one `every` after each, until `stop`, which also ends a pass between two rows.
// A pass that panics is reported by the panic hook, and the next one runs on time.
async fn passing<F: Future>(
    every: Duration,
    stop: &CancellationToken,
    mut pass: impl FnMut() -> F,
) {
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticks.tick() => {}
            () = stop.cancelled() => return,
        }
        let _ = AssertUnwindSafe(pass()).catch_unwind().await;
    }
}

// Step 1 (§7): each notification the inbox holds unsettled and not waiting after a failed attempt is applied through
// its door's own step 4, so none waits on its store's redelivery schedule (§5.1).
pub struct InboxSweep {
    ledger: Ledger,
    app_store: AppStoreDoor,
    play_store: Option<PlayStoreDoor>,
    reports: Throttle,
}

impl InboxSweep {
    pub fn new(ledger: Ledger, app_store: AppStoreDoor) -> InboxSweep {
        InboxSweep {
            ledger,
            app_store,
            play_store: None,
            reports: Throttle::every(REPORTED_EVERY),
        }
    }

    pub fn with_play_store(self, play_store: Option<PlayStoreDoor>) -> InboxSweep {
        InboxSweep { play_store, ..self }
    }

    pub async fn run(self, stop: CancellationToken, every: Duration) {
        let (sweep, stop) = (&self, &stop);
        passing(every, stop, move || sweep.pass(stop)).await;
    }

    // One pass, written as one `sweep.inbox` line.
    pub async fn pass(&self, stop: &CancellationToken) -> Pass {
        let started = Instant::now();
        let mut pass = Pass::default();
        // Why Google Play took no question in this pass, once it has not: it is asked no other.
        let mut play_store_unavailable: Option<&'static str> = None;
        'pages: while !stop.is_cancelled() {
            let page = match self.ledger.unsettled(PAGE).await {
                Ok(page) => page,
                Err(failure) => {
                    pass.unread = Some(failure);
                    break;
                }
            };
            if page.is_empty() {
                break;
            }
            let mut moved = false;
            for kept in page {
                if stop.is_cancelled() {
                    break 'pages;
                }
                let outcome = match (kept.notification().store, &self.play_store) {
                    (Store::AppStore, _) => self.app_store.apply_kept(&kept).await,
                    (Store::PlayStore, Some(play_store)) => match play_store_unavailable {
                        None => play_store.apply_kept(&kept).await,
                        Some(code) => play_store.leave_unread(&kept, code).await,
                    },
                    // No door of this deployment takes such a notification, so none can be applied yet.
                    (Store::PlayStore, None) | (Store::Paddle, _) => {
                        match self
                            .ledger
                            .postpone(&kept, POSTPONED_FOR.as_millis() as i64)
                            .await
                        {
                            Ok(()) => {
                                pass.without_door += 1;
                                moved = true;
                                continue;
                            }
                            Err(failure) => KeptOutcome::Failed(failure),
                        }
                    }
                };
                if let KeptOutcome::StoreUnavailable(code) = outcome {
                    play_store_unavailable = Some(code);
                }
                moved |= !matches!(outcome, KeptOutcome::Failed(_));
                pass.count(outcome);
            }
            // Every row failed as the ledger answered: the next pass tries them again.
            if !moved {
                break;
            }
        }
        if pass.unread.is_none() && !stop.is_cancelled() {
            match self.ledger.inbox_backlog().await {
                Ok(backlog) => {
                    let max_age_ms = INBOX_BACKLOG_MAX_AGE.as_millis() as i64;
                    let stale = backlog.oldest_age_ms.is_some_and(|age| age >= max_age_ms);
                    if backlog.unsettled >= INBOX_BACKLOG_MAX_ROWS || stale {
                        pass.backlog = Some(backlog);
                        let oldest_age_s = backlog.oldest_age_ms.map_or(0, |age| age / 1000);
                        if let Some(sentry_event_id) = self.reports.try_report_with_extras(
                            sentry::Level::Warning,
                            INBOX_OPERATION,
                            "backlog",
                            None,
                            &[
                                (
                                    "unsettled",
                                    sentry::protocol::Value::from(backlog.unsettled),
                                ),
                                ("oldest_age_s", sentry::protocol::Value::from(oldest_age_s)),
                            ],
                        ) {
                            tracing::warn!(
                                operation = INBOX_OPERATION,
                                outcome = "backlog",
                                code = "backlog",
                                unsettled = backlog.unsettled,
                                oldest_age_s,
                                sentry_event_id,
                                "{INBOX_OPERATION} backlog"
                            );
                        }
                    }
                }
                Err(failure) => {
                    pass.unread = Some(failure);
                }
            }
        }
        pass.log(started.elapsed(), &self.reports);
        pass
    }
}

// The hints claims owe the stores (§4), written through each store's door: the longest owed first, at most a page of
// each environment's a pass, but for those waiting after a refusal. A failure every hint of an environment would meet
// now, as an API that does not answer, counts against no hint and skips that environment's other hints for the pass.
// Without a key for the store's API nothing is read.
pub struct StoreHintSweep {
    app_store: AppStoreDoor,
}

impl StoreHintSweep {
    pub fn new(app_store: AppStoreDoor) -> StoreHintSweep {
        StoreHintSweep { app_store }
    }

    pub async fn run(self, stop: CancellationToken, every: Duration) {
        let (sweep, stop) = (&self, &stop);
        passing(every, stop, move || sweep.pass(stop)).await;
    }

    // One pass; each hint written logs its own `store.hint` line.
    pub async fn pass(&self, stop: &CancellationToken) -> HintPass {
        let mut pass = HintPass::default();
        if !self.app_store.has_store_api() {
            return pass;
        }
        let hints = match self.app_store.store_hints_due(PAGE).await {
            Ok(hints) => hints,
            Err(failure) => {
                pass.unread = Some(failure);
                return pass;
            }
        };
        let mut down = DownEnvironments::default();
        for hint in hints {
            if stop.is_cancelled() || down.all_down() {
                break;
            }
            // Only the App Store has a door that writes hints; no other store's subscription binds by claim yet.
            if hint.lineage.store != Store::AppStore || down.is_down(hint.lineage.environment) {
                continue;
            }
            match self.app_store.write_store_hint(&hint).await {
                HintWritten::Written => pass.written += 1,
                HintWritten::Refused(_) => pass.refused += 1,
                HintWritten::Abandoned(_) => pass.abandoned += 1,
                HintWritten::WriteFailed(_) => {
                    pass.failed += 1;
                    down.mark_down(hint.lineage.environment);
                }
                HintWritten::StoreApiUnavailable | HintWritten::Unrecorded(_) => {
                    pass.failed += 1;
                    break;
                }
            }
        }
        pass
    }
}

// The acknowledgements Google Play waits for (§8a), sent at once when a purchase comes to be somebody's and here when
// that did not reach Google.
pub struct AcknowledgementSweep {
    play_store: PlayStoreDoor,
}

impl AcknowledgementSweep {
    pub fn new(play_store: PlayStoreDoor) -> AcknowledgementSweep {
        AcknowledgementSweep { play_store }
    }

    pub async fn run(self, stop: CancellationToken, every: Duration) {
        let sweep = &self;
        passing(every, &stop, move || sweep.pass()).await;
    }

    // One pass; each acknowledgement logs its own `store.acknowledgement` line.
    pub async fn pass(&self) -> Acknowledged {
        self.play_store.acknowledge_owed().await
    }
}

// A store the hourly pass pulls subscriptions from. Each store has passes of its own, so one that is down keeps no other
// from being asked.
#[derive(Clone, Copy)]
enum PulledStore<'a> {
    AppStore(&'a AppStoreDoor),
    PlayStore(&'a PlayStoreDoor),
}

impl PulledStore<'_> {
    fn store(self) -> Store {
        match self {
            PulledStore::AppStore(_) => Store::AppStore,
            PulledStore::PlayStore(_) => Store::PlayStore,
        }
    }

    fn now(self) -> EpochInstant {
        match self {
            PulledStore::AppStore(door) => door.now(),
            PulledStore::PlayStore(door) => door.now(),
        }
    }

    async fn pull(self, lineage: &Lineage) -> SweepPull {
        match self {
            PulledStore::AppStore(door) => door.pull_for_sweep(lineage).await,
            PulledStore::PlayStore(door) => door.pull_for_sweep(lineage).await,
        }
    }
}

// Steps 2, 3 and 4 (§7): due subscriptions, stale-record drift detection, and notification history replay, run in
// strict order each hour and watched by a Sentry Cron Monitor. A store whose API the deployment holds no key for is left
// out, and without any the pass skips cleanly. Google Play has no step 4: Google Cloud itself keeps a message until the
// service has taken it (§8a).
pub struct HourlySweep {
    ledger: Ledger,
    app_store: AppStoreDoor,
    play_store: Option<PlayStoreDoor>,
    reports: Throttle,
    max_pages: usize,
}

impl HourlySweep {
    pub fn new(ledger: Ledger, app_store: AppStoreDoor) -> HourlySweep {
        HourlySweep {
            ledger,
            app_store,
            play_store: None,
            reports: Throttle::every(REPORTED_EVERY),
            max_pages: MAX_PAGES,
        }
    }

    pub fn with_play_store(self, play_store: Option<PlayStoreDoor>) -> HourlySweep {
        HourlySweep { play_store, ..self }
    }

    pub fn with_max_pages(mut self, max_pages: usize) -> HourlySweep {
        self.max_pages = max_pages.max(1);
        self
    }

    pub async fn run(self, stop: CancellationToken, every: Duration) {
        let (sweep, stop) = (&self, &stop);
        passing(every, stop, move || sweep.pass(stop)).await;
    }

    // Runs steps 2, 3 and 4 in strict order, watched by the Sentry Cron Monitor.
    pub async fn pass(&self, stop: &CancellationToken) -> HourlyPass {
        let pulls_nothing = !self.app_store.has_store_api() && self.play_store.is_none();
        if pulls_nothing || stop.is_cancelled() {
            return HourlyPass {
                skipped: true,
                ..Default::default()
            };
        }
        let check_in =
            telemetry::start_monitor_check_in(HOURLY_MONITOR_SLUG, HOURLY_MONITOR_INTERVAL_MINUTES);
        let due = self.pass_due(stop).await;
        let play_store_due = self.pass_play_store_due(stop).await;
        let drift = self.pass_drift(stop).await;
        let play_store_drift = self.pass_play_store_drift(stop).await;
        let history = if stop.is_cancelled() {
            HistoryPass::default()
        } else {
            self.pass_history(stop).await
        };
        let pass = HourlyPass {
            skipped: false,
            due,
            play_store_due,
            drift,
            play_store_drift,
            history,
        };
        check_in.finish(pass.ok());
        pass
    }

    // Step 2 (§7): pull store state for every subscription whose accessUntil falls within the next hour or has passed
    // while its state still grants access, or is on_hold.
    pub async fn pass_due(&self, stop: &CancellationToken) -> DuePass {
        if !self.app_store.has_store_api() || stop.is_cancelled() {
            return DuePass::default();
        }
        self.pull_due(PulledStore::AppStore(&self.app_store), stop)
            .await
    }

    // Step 2 for Google Play, which also reads a plan whose pause was to end within the hour.
    pub async fn pass_play_store_due(&self, stop: &CancellationToken) -> DuePass {
        match &self.play_store {
            Some(play_store) if !stop.is_cancelled() => {
                self.pull_due(PulledStore::PlayStore(play_store), stop)
                    .await
            }
            Some(_) | None => DuePass::default(),
        }
    }

    async fn pull_due(&self, pulled: PulledStore<'_>, stop: &CancellationToken) -> DuePass {
        let started = Instant::now();
        let mut pass = DuePass::default();
        let pass_started_at = pulled.now();
        let horizon = pass_started_at + DUE_WITHIN;
        let mut cursor: Option<SweepCursor> = None;
        let mut down = DownEnvironments::default();

        'pages: for _ in 0..self.max_pages {
            if stop.is_cancelled() || down.all_down() {
                break;
            }
            let page = match self
                .ledger
                .due_subscriptions(
                    pulled.store(),
                    horizon,
                    pass_started_at,
                    cursor.as_ref(),
                    PAGE,
                )
                .await
            {
                Ok(page) => page,
                Err(failure) => {
                    pass.unread = Some(failure);
                    break;
                }
            };
            if page.is_empty() {
                break;
            }
            let exhausted = (page.len() as i64) < PAGE;
            cursor = page.last().map(SweepCandidate::cursor);
            for candidate in page {
                if stop.is_cancelled() {
                    break 'pages;
                }
                if down.is_down(candidate.lineage.environment) {
                    continue;
                }
                match pulled.pull(&candidate.lineage).await {
                    SweepPull::Applied { events } => {
                        pass.checked += 1;
                        if events > 0 {
                            pass.updated += 1;
                        } else {
                            pass.unchanged += 1;
                        }
                    }
                    other => {
                        if record_pull_failure(
                            candidate.lineage.environment,
                            &mut down,
                            &mut pass.failed,
                            &mut pass.reported,
                            other,
                        ) {
                            break 'pages;
                        }
                    }
                }
            }
            if exhausted {
                break;
            }
        }
        pass.log(pulled.store(), started.elapsed(), &self.reports);
        pass
    }

    // Step 3 (§7): pull every non-expired, non-revoked subscription whose verifiedAt is absent or older than 7 days.
    // A pull that records any event means a notification was missed (or ledger state drifted): log and report Warning.
    pub async fn pass_drift(&self, stop: &CancellationToken) -> DriftPass {
        if !self.app_store.has_store_api() || stop.is_cancelled() {
            return DriftPass::default();
        }
        self.pull_drift(PulledStore::AppStore(&self.app_store), stop)
            .await
    }

    pub async fn pass_play_store_drift(&self, stop: &CancellationToken) -> DriftPass {
        match &self.play_store {
            Some(play_store) if !stop.is_cancelled() => {
                self.pull_drift(PulledStore::PlayStore(play_store), stop)
                    .await
            }
            Some(_) | None => DriftPass::default(),
        }
    }

    async fn pull_drift(&self, pulled: PulledStore<'_>, stop: &CancellationToken) -> DriftPass {
        let started = Instant::now();
        let mut pass = DriftPass::default();
        let pass_started_at = pulled.now();
        let stale_before = EpochInstant::from_epoch_millis(
            pass_started_at
                .epoch_millis()
                .saturating_sub(STALE_AFTER.as_millis() as i64),
        );
        let mut cursor: Option<SweepCursor> = None;
        let mut down = DownEnvironments::default();
        let mut drift_event_id: Option<String> = None;

        'pages: for _ in 0..self.max_pages {
            if stop.is_cancelled() || down.all_down() {
                break;
            }
            let page = match self
                .ledger
                .stale_subscriptions(pulled.store(), stale_before, cursor.as_ref(), PAGE)
                .await
            {
                Ok(page) => page,
                Err(failure) => {
                    pass.unread = Some(failure);
                    break;
                }
            };
            if page.is_empty() {
                break;
            }
            let exhausted = (page.len() as i64) < PAGE;
            cursor = page.last().map(SweepCandidate::cursor);
            for candidate in page {
                if stop.is_cancelled() {
                    break 'pages;
                }
                if down.is_down(candidate.lineage.environment) {
                    continue;
                }
                match pulled.pull(&candidate.lineage).await {
                    SweepPull::Applied { events } => {
                        pass.checked += 1;
                        if events > 0 {
                            pass.drifted += 1;
                            let event_id = self.reports.report_in(
                                Some(candidate.lineage.environment),
                                sentry::Level::Warning,
                                DRIFT_OPERATION,
                                "drift",
                                None,
                            );
                            drift_event_id = drift_event_id.or(event_id.clone());
                            tracing::warn!(
                                operation = DRIFT_OPERATION,
                                store = candidate.lineage.store.name(),
                                store_environment = candidate.lineage.environment.name(),
                                outcome = "drift",
                                events,
                                sentry_event_id = event_id,
                                "{DRIFT_OPERATION}"
                            );
                        } else {
                            pass.unchanged += 1;
                        }
                    }
                    other => {
                        if record_pull_failure(
                            candidate.lineage.environment,
                            &mut down,
                            &mut pass.failed,
                            &mut pass.reported,
                            other,
                        ) {
                            break 'pages;
                        }
                    }
                }
            }
            if exhausted {
                break;
            }
        }
        pass.log(
            pulled.store(),
            started.elapsed(),
            &self.reports,
            drift_event_id,
        );
        pass
    }

    // Step 4 (§7): read Apple's notification history since the persisted per-environment watermark (falling back to
    // the newest inbox row, then 24h when empty, with overlap and bounded to Apple's retention window) and feed every
    // returned payload through §5.1 verification, inbox insert and apply. Production and Sandbox run independently,
    // each through its own host, so a failure of one, a 401 among them, leaves the other's read.
    pub async fn pass_history(&self, stop: &CancellationToken) -> HistoryPass {
        let mut pass = HistoryPass::default();
        if !self.app_store.has_store_api() {
            return pass;
        }
        for environment in [Environment::Production, Environment::Sandbox] {
            if stop.is_cancelled() {
                break;
            }
            pass.environments
                .push(self.pass_history_environment(environment, stop).await);
        }
        pass
    }

    async fn pass_history_environment(
        &self,
        environment: Environment,
        stop: &CancellationToken,
    ) -> EnvironmentHistoryPass {
        let started = Instant::now();
        let mut pass = EnvironmentHistoryPass::new(environment);
        let synced_through = match self
            .ledger
            .history_synced_through(Store::AppStore, environment)
            .await
        {
            Ok(synced_through) => synced_through,
            Err(failure) => {
                pass.unread = Some(failure);
                pass.log(started.elapsed(), &self.reports, false);
                return pass;
            }
        };

        let end_date = self.app_store.now().epoch_millis();
        let max_window = history_max_window(environment);
        let earliest = end_date.saturating_sub(max_window.as_millis() as i64);
        let start_date = match synced_through {
            Some(through) => through
                .epoch_millis()
                .saturating_sub(HISTORY_OVERLAP.as_millis() as i64)
                .clamp(earliest, end_date),
            None => {
                let fallback = match self
                    .ledger
                    .newest_inbox_received_at(Store::AppStore, environment)
                    .await
                {
                    Ok(newest) => newest,
                    Err(failure) => {
                        pass.unread = Some(failure);
                        pass.log(started.elapsed(), &self.reports, false);
                        return pass;
                    }
                };
                let (seed, start_date) = match fallback {
                    Some(newest) => (
                        newest,
                        newest
                            .epoch_millis()
                            .saturating_sub(HISTORY_OVERLAP.as_millis() as i64)
                            .clamp(earliest, end_date),
                    ),
                    None => {
                        let start = end_date
                            .saturating_sub(EMPTY_INBOX_HISTORY_WINDOW.as_millis() as i64)
                            .max(earliest);
                        (EpochInstant::from_epoch_millis(start), start)
                    }
                };
                if let Err(failure) = self
                    .ledger
                    .seed_history_watermark(Store::AppStore, environment, seed)
                    .await
                {
                    pass.unread = Some(failure);
                    pass.log(started.elapsed(), &self.reports, false);
                    return pass;
                }
                start_date
            }
        };
        self.replay_history_window(environment, start_date, end_date, true, stop)
            .await
    }

    // Pages Apple's notification history over `[start_date, end_date]` (epoch millis), feeding each payload through
    // verification, inbox insert and apply. Advances `history_watermarks` only when `advance_watermark` is true and
    // every page finished cleanly.
    pub async fn replay_history_window(
        &self,
        environment: Environment,
        start_date: i64,
        end_date: i64,
        advance_watermark: bool,
        stop: &CancellationToken,
    ) -> EnvironmentHistoryPass {
        let started = Instant::now();
        let mut pass = EnvironmentHistoryPass::new(environment);
        let request = NotificationHistoryRequest {
            start_date,
            end_date,
            notification_type: None,
            notification_subtype: None,
            only_failures: None,
            transaction_id: None,
        };

        let mut cursor: Option<String> = None;
        let mut seen_cursors: HashSet<String> = HashSet::new();
        let mut completed_pages = true;

        for page_index in 0..self.max_pages {
            if stop.is_cancelled() {
                completed_pages = false;
                break;
            }
            // Without a key nothing is read.
            let Some(result) = self
                .app_store
                .notification_history(environment, &request, cursor.as_deref())
                .await
            else {
                completed_pages = false;
                break;
            };
            let page = match result {
                Ok(page) => page,
                Err(failure) => {
                    completed_pages = false;
                    match self.refused_before_release(&pass, failure).await {
                        Ok(unreleased) => pass.unreleased = unreleased,
                        Err(unread) => pass.unread = Some(unread),
                    }
                    if !pass.unreleased {
                        pass.fail(failure.code(), None);
                    }
                    break;
                }
            };
            pass.pages += 1;
            pass.fetched += page.entries.len();
            for entry in page.entries {
                if stop.is_cancelled() {
                    completed_pages = false;
                    break;
                }
                let outcome = self
                    .app_store
                    .ingest_history_notification(environment, entry.signed_payload)
                    .await;
                pass.count(outcome);
            }
            if stop.is_cancelled() {
                completed_pages = false;
                break;
            }
            if !page.has_more {
                break;
            }
            let Some(next_token) = page.pagination_token.filter(|token| !token.is_empty()) else {
                pass.fail("api_malformed", None);
                completed_pages = false;
                break;
            };
            if !seen_cursors.insert(next_token.clone()) {
                pass.fail("pagination_loop", None);
                completed_pages = false;
                break;
            }
            if page_index + 1 == self.max_pages {
                pass.truncated = true;
                completed_pages = false;
                break;
            }
            cursor = Some(next_token);
        }

        if advance_watermark
            && completed_pages
            && !pass.truncated
            && !stop.is_cancelled()
            && pass.failed == 0
            && pass.unread.is_none()
            && let Err(failure) = self
                .ledger
                .advance_history_watermark(
                    Store::AppStore,
                    environment,
                    EpochInstant::from_epoch_millis(end_date),
                )
                .await
        {
            pass.fail(failure.code(), failure.sqlstate());
        }

        pass.log(started.elapsed(), &self.reports, !advance_watermark);
        pass
    }

    // Apple answers 401 to an app's production API until the app's first release there, while sandbox takes the same
    // key. A production 401 is that answer when Apple served no page of the pass and the ledger holds no production
    // subscription; any other 401 means the key is refused.
    async fn refused_before_release(
        &self,
        pass: &EnvironmentHistoryPass,
        failure: ApiFailure,
    ) -> Result<bool, StorageError> {
        if pass.environment != Environment::Production
            || pass.pages > 0
            || failure != ApiFailure::Unauthorized
        {
            return Ok(false);
        }
        let holds_production = self
            .ledger
            .holds_subscriptions(Store::AppStore, pass.environment)
            .await?;
        Ok(!holds_production)
    }
}

#[derive(Default)]
struct DownEnvironments {
    production: bool,
    sandbox: bool,
}

impl DownEnvironments {
    fn is_down(&self, environment: Environment) -> bool {
        match environment {
            Environment::Production => self.production,
            Environment::Sandbox => self.sandbox,
        }
    }

    fn mark_down(&mut self, environment: Environment) {
        match environment {
            Environment::Production => self.production = true,
            Environment::Sandbox => self.sandbox = true,
        }
    }

    fn mark_all_down(&mut self) {
        self.production = true;
        self.sandbox = true;
    }

    fn all_down(&self) -> bool {
        self.production && self.sandbox
    }
}

// Records a non-applied pull outcome, updates per-environment API health, and answers whether the whole pass should
// stop immediately (both environments down, no API key, or the ledger unreachable or busy).
fn record_pull_failure(
    environment: Environment,
    down: &mut DownEnvironments,
    failed: &mut usize,
    reported: &mut Vec<Reported>,
    outcome: SweepPull,
) -> bool {
    match outcome {
        SweepPull::Applied { .. } => false,
        SweepPull::StoreApiUnavailable => {
            down.mark_all_down();
            true
        }
        SweepPull::PullFailed { code, scope } => {
            *failed += 1;
            record_report(reported, Some(environment), code, None);
            match scope {
                PullScope::Subscription => false,
                PullScope::Environment => {
                    down.mark_down(environment);
                    down.all_down()
                }
                PullScope::Store => {
                    down.mark_all_down();
                    true
                }
            }
        }
        SweepPull::LedgerFailed(failure) => {
            let ends_the_pass = matches!(
                failure,
                StorageError::Unreachable | StorageError::Busy | StorageError::Refused { .. }
            );
            *failed += 1;
            record_report(
                reported,
                Some(environment),
                failure.code(),
                failure.sqlstate(),
            );
            ends_the_pass
        }
        SweepPull::Refused(code) => {
            *failed += 1;
            record_report(reported, Some(environment), code, None);
            false
        }
    }
}

// A failure a pass reports, the first of its code in its store environment: with the ledger's SQLSTATE when the
// ledger failed, and the environment whose work failed when it was one environment's, so each environment's failures
// are Issues of their own.
#[derive(Debug, PartialEq)]
pub struct Reported {
    pub environment: Option<Environment>,
    pub code: &'static str,
    pub sqlstate: Option<String>,
}

fn record_report(
    reported: &mut Vec<Reported>,
    environment: Option<Environment>,
    code: &'static str,
    sqlstate: Option<&str>,
) {
    if !reported
        .iter()
        .any(|met| met.code == code && met.environment == environment)
    {
        reported.push(Reported {
            environment,
            code,
            sqlstate: sqlstate.map(str::to_owned),
        });
    }
}

// Reports what the pass met, the ledger failure that left it unread first, as met in `environment` when the whole
// pass is one environment's.
fn report_errors(
    operation: &'static str,
    environment: Option<Environment>,
    unread: Option<&StorageError>,
    reported: &mut Vec<Reported>,
    reports: &Throttle,
) -> Option<String> {
    if let Some(unread) = unread {
        reported.insert(
            0,
            Reported {
                environment,
                code: unread.code(),
                sqlstate: unread.sqlstate().map(str::to_owned),
            },
        );
    }
    let mut sentry_event_id = None;
    for Reported {
        environment,
        code,
        sqlstate,
    } in reported.iter()
    {
        let event_id = reports.report_in(
            *environment,
            sentry::Level::Error,
            operation,
            code,
            sqlstate.as_deref(),
        );
        sentry_event_id = sentry_event_id.or(event_id);
    }
    sentry_event_id
}

fn elapsed_ms(elapsed: Duration) -> f64 {
    (elapsed.as_secs_f64() * 100_000.0).round() / 100.0
}

// What one hint pass came to: how many hints were written, refused and left to wait, refused a fifth time and
// abandoned, or met a failure that ended the pass.
#[derive(Debug, Default, PartialEq)]
pub struct HintPass {
    pub written: usize,
    pub refused: usize,
    pub abandoned: usize,
    pub failed: usize,
    pub unread: Option<StorageError>,
}

// What one hourly pass (steps 2, 3 and 4) came to.
#[derive(Debug, Default, PartialEq)]
pub struct HourlyPass {
    pub skipped: bool,
    pub due: DuePass,
    pub play_store_due: DuePass,
    pub drift: DriftPass,
    pub play_store_drift: DriftPass,
    pub history: HistoryPass,
}

impl HourlyPass {
    pub fn ok(&self) -> bool {
        self.due.ok()
            && self.play_store_due.ok()
            && self.drift.ok()
            && self.play_store_drift.ok()
            && self.history.ok()
    }
}

// What one `sweep.due` pass came to.
#[derive(Debug, Default, PartialEq)]
pub struct DuePass {
    pub checked: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub reported: Vec<Reported>,
    pub unread: Option<StorageError>,
}

impl DuePass {
    pub fn ok(&self) -> bool {
        self.unread.is_none() && self.failed == 0
    }

    fn log(&mut self, store: Store, elapsed: Duration, reports: &Throttle) {
        let sentry_event_id = report_errors(
            DUE_OPERATION,
            None,
            self.unread.as_ref(),
            &mut self.reported,
            reports,
        );
        let nonzero = |count: usize| (count > 0).then_some(count);
        let (updated, unchanged, failed) = (
            nonzero(self.updated),
            nonzero(self.unchanged),
            nonzero(self.failed),
        );
        let code = self.reported.first().map(|reported| reported.code);
        let sqlstate = self
            .reported
            .first()
            .and_then(|reported| reported.sqlstate.as_deref());
        let duration_ms = elapsed_ms(elapsed);
        let store = store.name();
        macro_rules! due_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = DUE_OPERATION,
                    store,
                    checked = self.checked,
                    updated,
                    unchanged,
                    failed,
                    code,
                    sqlstate,
                    duration_ms,
                    sentry_event_id,
                    "{DUE_OPERATION}"
                )
            };
        }
        match () {
            _ if code.is_some() => due_line!(error),
            _ if self.checked == 0 && self.failed == 0 => due_line!(debug),
            _ => due_line!(info),
        }
    }
}

// What one `sweep.drift` pass came to.
#[derive(Debug, Default, PartialEq)]
pub struct DriftPass {
    pub checked: usize,
    pub drifted: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub reported: Vec<Reported>,
    pub unread: Option<StorageError>,
}

impl DriftPass {
    pub fn ok(&self) -> bool {
        self.unread.is_none() && self.failed == 0
    }

    fn log(
        &mut self,
        store: Store,
        elapsed: Duration,
        reports: &Throttle,
        drift_event_id: Option<String>,
    ) {
        let sentry_event_id = report_errors(
            DRIFT_OPERATION,
            None,
            self.unread.as_ref(),
            &mut self.reported,
            reports,
        )
        .or(drift_event_id);
        let nonzero = |count: usize| (count > 0).then_some(count);
        let (drifted, unchanged, failed) = (
            nonzero(self.drifted),
            nonzero(self.unchanged),
            nonzero(self.failed),
        );
        let code = self.reported.first().map(|reported| reported.code);
        let sqlstate = self
            .reported
            .first()
            .and_then(|reported| reported.sqlstate.as_deref());
        let duration_ms = elapsed_ms(elapsed);
        let store = store.name();
        macro_rules! drift_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = DRIFT_OPERATION,
                    store,
                    checked = self.checked,
                    drifted,
                    unchanged,
                    failed,
                    code,
                    sqlstate,
                    duration_ms,
                    sentry_event_id,
                    "{DRIFT_OPERATION}"
                )
            };
        }
        match () {
            _ if code.is_some() => drift_line!(error),
            _ if self.drifted > 0 => drift_line!(warn),
            _ if self.checked == 0 && self.failed == 0 => drift_line!(debug),
            _ => drift_line!(info),
        }
    }
}

// What one `sweep.history` pass came to across the environments it checked.
#[derive(Debug, Default, PartialEq)]
pub struct HistoryPass {
    pub environments: Vec<EnvironmentHistoryPass>,
}

impl HistoryPass {
    pub fn ok(&self) -> bool {
        self.environments.iter().all(EnvironmentHistoryPass::ok)
    }

    pub fn environment(&self, environment: Environment) -> Option<&EnvironmentHistoryPass> {
        self.environments
            .iter()
            .find(|entry| entry.environment == environment)
    }
}

// What `sweep.history` came to for one environment.
#[derive(Debug, PartialEq)]
pub struct EnvironmentHistoryPass {
    pub environment: Environment,
    pub pages: usize,
    pub fetched: usize,
    pub applied: usize,
    pub settled: usize,
    pub duplicates: usize,
    pub awaiting: usize,
    pub refused: usize,
    pub failed: usize,
    pub truncated: bool,
    pub reported: Vec<Reported>,
    pub unread: Option<StorageError>,
    // Production answered 401 before serving any page, while the ledger holds no production subscription: the app has
    // no release there yet, and its history is not read. The line carries the 401's code, and nothing is reported.
    pub unreleased: bool,
}

impl EnvironmentHistoryPass {
    fn new(environment: Environment) -> EnvironmentHistoryPass {
        EnvironmentHistoryPass {
            environment,
            pages: 0,
            fetched: 0,
            applied: 0,
            settled: 0,
            duplicates: 0,
            awaiting: 0,
            refused: 0,
            failed: 0,
            truncated: false,
            reported: Vec::new(),
            unread: None,
            unreleased: false,
        }
    }

    pub fn ok(&self) -> bool {
        self.unread.is_none() && self.failed == 0 && self.refused == 0 && !self.truncated
    }

    fn count(&mut self, outcome: HistoryEntryOutcome) {
        match outcome {
            HistoryEntryOutcome::Applied { .. } => self.applied += 1,
            HistoryEntryOutcome::Settled(_) => self.settled += 1,
            HistoryEntryOutcome::Duplicate => self.duplicates += 1,
            HistoryEntryOutcome::AwaitsStatus(awaiting) => {
                self.awaiting += 1;
                if matches!(awaiting, Awaiting::LatestUnconfirmed) {
                    record_report(
                        &mut self.reported,
                        Some(self.environment),
                        awaiting.code(),
                        None,
                    );
                }
            }
            HistoryEntryOutcome::Refused(code)
            | HistoryEntryOutcome::Unsupported(code)
            | HistoryEntryOutcome::Unverifiable(code) => {
                self.refused += 1;
                record_report(&mut self.reported, Some(self.environment), code, None);
            }
            HistoryEntryOutcome::Failed(failure) => self.fail(failure.code(), failure.sqlstate()),
        }
    }

    fn fail(&mut self, code: &'static str, sqlstate: Option<&str>) {
        self.failed += 1;
        record_report(&mut self.reported, Some(self.environment), code, sqlstate);
    }

    fn log(&mut self, elapsed: Duration, reports: &Throttle, log_empty_as_info: bool) {
        let error_event_id = report_errors(
            HISTORY_OPERATION,
            Some(self.environment),
            self.unread.as_ref(),
            &mut self.reported,
            reports,
        );
        let has_errors = !self.reported.is_empty();
        let truncated_event_id = self
            .truncated
            .then(|| {
                reports.report_in(
                    Some(self.environment),
                    sentry::Level::Warning,
                    HISTORY_OPERATION,
                    "truncated",
                    None,
                )
            })
            .flatten();
        let sentry_event_id = error_event_id.or(truncated_event_id);
        let nonzero = |count: usize| (count > 0).then_some(count);
        let (applied, settled, duplicates, awaiting, refused, failed) = (
            nonzero(self.applied),
            nonzero(self.settled),
            nonzero(self.duplicates),
            nonzero(self.awaiting),
            nonzero(self.refused),
            nonzero(self.failed),
        );
        let truncated = self.truncated.then_some(true);
        let code = self
            .reported
            .first()
            .map(|reported| reported.code)
            .or(self.truncated.then_some("truncated"))
            .or(self.unreleased.then_some(ApiFailure::Unauthorized.code()));
        let sqlstate = self
            .reported
            .first()
            .and_then(|reported| reported.sqlstate.as_deref());
        let duration_ms = elapsed_ms(elapsed);
        let store = Store::AppStore.name();
        let store_environment = self.environment.name();
        macro_rules! history_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = HISTORY_OPERATION,
                    store,
                    store_environment,
                    pages = self.pages,
                    fetched = self.fetched,
                    applied,
                    settled,
                    duplicates,
                    awaiting,
                    refused,
                    failed,
                    truncated,
                    code,
                    sqlstate,
                    duration_ms,
                    sentry_event_id,
                    "{HISTORY_OPERATION}"
                )
            };
        }
        match () {
            _ if has_errors => history_line!(error),
            _ if self.truncated || self.awaiting > 0 => history_line!(warn),
            _ if self.fetched == 0 && !self.unreleased && !log_empty_as_info => {
                history_line!(debug)
            }
            _ => history_line!(info),
        }
    }
}

// What one pass came to: how many rows it met with each outcome, and the reportable ones by code.
#[derive(Debug, Default, PartialEq)]
pub struct Pass {
    pub applied: usize,
    pub settled: usize,
    pub awaiting: usize,
    pub duplicate: usize,
    pub failed: usize,
    // Left for the next pass: messages of a Google Play that takes no question now.
    pub store_unavailable: usize,
    // Kept notifications the ledger cannot take, settled: unsupported, or no longer verifiable.
    pub refused: usize,
    // Postponed: notifications of a store no door of this build serves.
    pub without_door: usize,
    // The first code of each kind the pass reports, in the order met.
    pub reported: Vec<Reported>,
    pub unread: Option<StorageError>,
    // Set when unsettled inbox rows exceed the row-count or age backlog threshold after this pass.
    pub backlog: Option<InboxBacklog>,
}

impl Pass {
    fn count(&mut self, outcome: KeptOutcome) {
        let reported = outcome.reported();
        if let (true, Some(code)) = (reported, outcome.code()) {
            record_report(&mut self.reported, None, code, outcome.sqlstate());
        }
        match outcome {
            KeptOutcome::Applied { .. } => self.applied += 1,
            KeptOutcome::Settled(_) => self.settled += 1,
            KeptOutcome::AwaitsStatus(_)
            | KeptOutcome::AwaitsSuccessor
            | KeptOutcome::AwaitsReading(_) => self.awaiting += 1,
            KeptOutcome::StoreUnavailable(_) => self.store_unavailable += 1,
            KeptOutcome::AlreadySettled => self.duplicate += 1,
            KeptOutcome::Failed(_) => self.failed += 1,
            KeptOutcome::Unsupported(_) | KeptOutcome::Unverifiable(_) => self.refused += 1,
        }
    }

    pub fn rows(&self) -> usize {
        self.applied
            + self.settled
            + self.awaiting
            + self.duplicate
            + self.failed
            + self.store_unavailable
            + self.refused
            + self.without_door
    }

    fn log(&mut self, elapsed: Duration, reports: &Throttle) {
        let sentry_event_id = report_errors(
            INBOX_OPERATION,
            None,
            self.unread.as_ref(),
            &mut self.reported,
            reports,
        );
        let rows = self.rows();
        let nonzero = |count: usize| (count > 0).then_some(count);
        let (
            applied,
            settled,
            awaiting,
            duplicate,
            failed,
            store_unavailable,
            refused,
            without_door,
        ) = (
            nonzero(self.applied),
            nonzero(self.settled),
            nonzero(self.awaiting),
            nonzero(self.duplicate),
            nonzero(self.failed),
            nonzero(self.store_unavailable),
            nonzero(self.refused),
            nonzero(self.without_door),
        );
        let code = self.reported.first().map(|reported| reported.code);
        let sqlstate = self
            .reported
            .first()
            .and_then(|reported| reported.sqlstate.as_deref());
        let duration_ms = elapsed_ms(elapsed);
        // tracing fixes a line's level at the call, so the line is written once, placed below.
        macro_rules! pass_line {
            ($level:ident) => {
                tracing::$level!(
                    operation = INBOX_OPERATION,
                    rows,
                    applied,
                    settled,
                    awaiting,
                    duplicate,
                    failed,
                    store_unavailable,
                    refused,
                    without_door,
                    code,
                    sqlstate,
                    duration_ms,
                    sentry_event_id,
                    "{INBOX_OPERATION}"
                )
            };
        }
        match () {
            _ if code.is_some() => pass_line!(error),
            // A pass that met nothing wrote nothing: one a minute, forever.
            _ if rows == 0 => pass_line!(debug),
            _ => pass_line!(info),
        }
    }
}
