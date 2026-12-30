#[path = "../../telegram/tests/support/fake_bot_api.rs"]
mod fake_bot_api;
mod support;

use analytics_domain::{
    Accounts, AiMoney, Alert, AlertLine, Alerting, Backoff, Count, DailyReport, Day, Facts, Firing,
    Metric, Pool, PoolUse, Product, Provider, REPORT_ALERTS_SHOWN, REPORT_STALE_SHOWN, Read,
    ReportKind, RuleId, Rules, Severity, Source, Stretch, TimeZone, UNSENT_AFTER, UnixMillis, Week,
    WindmillOne,
};
use analytics_service::cycle::{Health, Liveness};
use analytics_service::database::Lease;
use analytics_service::report::{Clock, Outcome};
use analytics_service::send::Wake;
use analytics_service::telemetry::Door;
use analytics_service::{Pace, Service, rules_file, telemetry, unix_now};
use analytics_sources::{AiSource, ReaderSecret};
use analytics_storage::{Batch, LockAttempt, ReportDelivery, ReportId, Store};
use analytics_telegram::Telegram;
use fake_bot_api::FakeBotApi;
use serde_json::{Value, json};
use sqlx::Connection;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{Database, FakeDoor, Lines, unique, until, without_timestamp};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;

fn pace() -> Pace {
    Pace {
        cycle: Duration::from_millis(500),
        probe: Duration::from_millis(50),
        retry: Duration::from_millis(100),
        statement: Duration::from_secs(1),
        migration: Duration::from_secs(5),
        read_ai: Duration::from_millis(100),
        read_backend: Duration::from_millis(100),
        retain_every: Duration::from_secs(3600),
        retain_within: Duration::from_secs(5),
        backoff: Backoff {
            first: Duration::from_millis(200),
            most: Duration::from_millis(400),
        },
        unsent_after: UNSENT_AFTER,
    }
}

// The service's lines written in this thread while the guard lives.
fn captured() -> (Lines, tracing::subscriber::DefaultGuard) {
    let lines = Lines::default();
    let writer = lines.clone();
    let guard = tracing::subscriber::set_default(
        tracing_subscriber::registry()
            .with(filter_fn(|metadata| {
                telemetry::is_service_target(metadata.target())
            }))
            .with(telemetry::json_lines(move || writer.clone())),
    );
    (lines, guard)
}

// The lines of `operation`, without what varies from run to run.
fn of(lines: &Lines, operation: &str) -> Vec<Value> {
    lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == operation)
        .map(without_timestamp)
        .map(|mut line| {
            line.as_object_mut().unwrap().remove("duration_ms");
            line
        })
        .collect()
}

// Each report kept: its date, when it was built, and how it finished.
async fn kept(database: &Database) -> Vec<(i32, i64, Option<String>)> {
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let rows = sqlx::query_as(
        "SELECT period - date '1970-01-01', built_at_ms, finished FROM reports ORDER BY period",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    rows
}

// Until every report kept has finished: a send's line is written before its record, so a stop between them would leave
// the record unmade. Bounded at 20 s.
async fn finished(database: &Database) {
    let started = Instant::now();
    while kept(database)
        .await
        .iter()
        .any(|(_, _, finished)| finished.is_none())
    {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "a report did not finish within 20 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// The report's clock in `zone` over a migrated store whose lock this process holds, reading both sources.
async fn clock(
    database: &Database,
    zone: &str,
) -> (Clock, Lease, tokio::sync::mpsc::Receiver<Door>) {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    let LockAttempt::Held(lock) = session.try_lock().await.unwrap() else {
        panic!("the lock is free");
    };
    let lease = Lease::default();
    lease.keep(lock).await;
    lease.hold();
    let (wake, wakes) = Wake::channel();
    let clock = Clock {
        zone: TimeZone::new(zone.to_owned()),
        configured: vec![Source::Ai, Source::Backend],
        store,
        pace: pace(),
        holding: lease.holding(),
        wake,
    };
    (clock, lease, wakes)
}

#[tokio::test]
async fn the_report_owed_is_made_once_at_nine_and_a_restart_half_a_minute_later_makes_none() {
    let database = Database::new().await;
    let (lines, _guard) = captured();
    let (clock, lease, mut wakes) = clock(&database, "UTC").await;
    let term = lease.holding().term().unwrap();
    // 2026-12-10 09:00:00 UTC, then half a minute and a minute later.
    let nine = UnixMillis(1_796_893_200_000);

    let made = clock.make(term, nine, None).await.unwrap();
    let woken = wakes.try_recv();
    let restarted = clock
        .make(term, UnixMillis(nine.0 + 30_000), None)
        .await
        .unwrap();
    let known = clock
        .make(term, UnixMillis(nine.0 + 60_000), Some(Day(20_796)))
        .await
        .unwrap();

    assert_eq!(
        (
            made.0.covers.day,
            made.1,
            woken,
            restarted.1,
            known.1,
            wakes.try_recv().is_err()
        ),
        (
            Day(20_796),
            Some(Outcome::Made { parts: 1 }),
            Ok(Door::Clock),
            Some(Outcome::Exists),
            None,
            true
        )
    );
    assert_eq!(kept(&database).await, [(20_796, nine.0, None::<String>)]);
    let make = |outcome: &str| {
        json!({"level": "INFO", "message": outcome, "operation": "report.make", "product": "analytics",
               "door": "clock", "kind": "daily", "period": "2026-12-09", "outcome": outcome})
    };
    let mut first = make("made");
    first["parts"] = json!(1);
    assert_eq!(of(&lines, "report.make"), [first, make("exists")]);
    assert!(!lines.text().contains("\"UTC\""));
    lease.release().await;
    database.finish().await;
}

#[tokio::test]
async fn a_service_down_at_nine_makes_the_latest_report_when_it_starts_and_never_one_for_an_older_missed_date()
 {
    let database = Database::new().await;
    let (lines, _guard) = captured();
    let (clock, lease, _wakes) = clock(&database, "America/St_Johns").await;
    let term = lease.holding().term().unwrap();
    // 11:00 in St John's on 2026-12-12, the first start, then a millisecond past 09:00 there on 2026-12-14: neither
    // 2026-12-09, 2026-12-10 nor 2026-12-12 is ever reported.
    let first = UnixMillis(1_797_085_800_000);
    let later = UnixMillis(1_797_251_400_001);

    let made = [
        clock.make(term, first, None).await.unwrap(),
        clock.make(term, later, None).await.unwrap(),
    ];

    assert_eq!(
        made.map(|(clock, made)| (clock.covers.day, made)),
        [
            (Day(20_798), Some(Outcome::Made { parts: 1 })),
            (Day(20_800), Some(Outcome::Made { parts: 1 })),
        ]
    );
    assert_eq!(
        kept(&database).await,
        [(20_798, first.0, None), (20_800, later.0, None)]
    );
    assert!(!lines.text().contains("St_Johns"));
    lease.release().await;
    database.finish().await;
}

#[tokio::test]
async fn a_report_made_after_the_lock_was_lost_is_dropped_and_one_the_store_cannot_read_for_is_said_failed_with_its_date_and_kept_by_none()
 {
    let database = Database::new().await;
    let (lines, _guard) = captured();
    let (clock, lease, mut wakes) = clock(&database, "Europe/Berlin").await;
    let term = lease.holding().term().unwrap();
    // 2026-12-10 09:00 in Berlin.
    let nine = UnixMillis(1_796_889_600_000);

    lease.lose();
    let dropped = clock.make(term, nine, None).await.unwrap();
    lease.hold();
    let held = lease.holding().term().unwrap();
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("DROP TABLE reports")
        .execute(&mut admin)
        .await
        .unwrap();
    let failed = clock.make(held, nine, None).await;

    assert_eq!(
        (dropped.1, failed, wakes.try_recv().is_err()),
        (Some(Outcome::Dropped), None, true)
    );
    assert_eq!(
        [of(&lines, "report.make"), of(&lines, "store.read")],
        [
            vec![
                json!({"level": "WARN", "message": "dropped", "operation": "report.make",
                       "product": "analytics", "door": "clock", "kind": "daily", "period": "2026-12-09",
                       "outcome": "dropped", "cause": "lock_lost"}),
                json!({"level": "ERROR", "message": "failed", "operation": "report.make",
                       "product": "analytics", "door": "clock", "kind": "daily", "period": "2026-12-09",
                       "outcome": "failed", "cause": "42P01"}),
            ],
            vec![
                json!({"level": "ERROR", "message": "store.read failed", "operation": "store.read",
                       "product": "analytics", "door": "clock", "what": "report", "outcome": "failed",
                       "cause": "42P01"}),
            ]
        ]
    );
    admin.close().await.unwrap();
    lease.release().await;
    database.finish().await;
}

#[tokio::test]
async fn a_wall_clock_stepped_back_across_nine_owes_no_report_for_the_older_date_once_a_newer_one_is_kept()
 {
    let database = Database::new().await;
    let (lines, _guard) = captured();
    let (clock, lease, _wakes) = clock(&database, "UTC").await;
    let term = lease.holding().term().unwrap();
    // 09:00:10 UTC on 2026-12-10, then 08:59:50 the same morning.
    let after_nine = UnixMillis(1_796_893_210_000);
    let stepped_back = UnixMillis(1_796_893_190_000);

    let made = clock.make(term, after_nine, None).await.unwrap();
    let after_step = clock
        .make(term, stepped_back, Some(made.0.covers.day))
        .await
        .unwrap();

    assert_eq!(
        [made, after_step].map(|(clock, made)| (clock.covers.day, made)),
        [
            (Day(20_796), Some(Outcome::Made { parts: 1 })),
            (Day(20_795), Some(Outcome::Exists)),
        ]
    );
    assert_eq!(kept(&database).await, [(20_796, after_nine.0, None)]);
    assert_eq!(
        of(&lines, "report.make")
            .iter()
            .map(|line| (line["period"].clone(), line["outcome"].clone()))
            .collect::<Vec<_>>(),
        [
            (json!("2026-12-09"), json!("made")),
            (json!("2026-12-08"), json!("exists"))
        ]
    );
    lease.release().await;
    database.finish().await;
}

#[tokio::test]
async fn a_deleted_report_row_is_made_again_only_once_the_lock_is_taken_again() {
    let database = Database::new().await;
    let (clock, lease, mut wakes) = clock(&database, "UTC").await;
    let woken = tokio::spawn(async move { while wakes.recv().await.is_some() {} });
    let progress = Arc::new(Liveness::default()).register("report", Duration::from_secs(60));
    let stop = CancellationToken::new();
    let running = tokio::spawn(clock.run(progress, stop.clone()));
    let made = async || {
        let started = Instant::now();
        while kept(&database).await.is_empty() {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "no report was made within 20 s"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };

    made().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("DELETE FROM reports")
        .execute(&mut admin)
        .await
        .unwrap();
    // Four of the clock's cycles in the same term.
    tokio::time::sleep(pace().cycle * 4).await;
    let within_the_term = kept(&database).await;
    lease.lose();
    lease.hold();
    made().await;
    stop.cancel();
    running.await.unwrap();
    woken.abort();

    assert_eq!(within_the_term, []);
    assert_eq!(kept(&database).await.len(), 1);
    admin.close().await.unwrap();
    lease.release().await;
    database.finish().await;
}

#[tokio::test]
async fn a_zone_the_service_does_not_take_fails_each_make_as_zone_unknown_backing_off_and_makes_no_report()
 {
    let database = Database::new().await;
    let (lines, _guard) = captured();
    let (mut clock, lease, _wakes) = clock(&database, "Mars/Olympus_Mons").await;
    // Makes at 0, 0.4 s and 1.2 s, where a retry's 100 ms would bring the third in 0.2 s. A slow machine is only later.
    clock.pace.backoff = Backoff {
        first: Duration::from_millis(400),
        most: Duration::from_millis(800),
    };
    let progress = Arc::new(Liveness::default()).register("report", Duration::from_secs(60));
    let stop = CancellationToken::new();
    let started = Instant::now();
    let running = tokio::spawn(clock.run(progress, stop.clone()));

    until("a third make", Duration::from_secs(20), || {
        of(&lines, "report.make").len() == 3
    })
    .await;
    let third_after = started.elapsed();
    stop.cancel();
    running.await.unwrap();

    let failed = json!({"level": "ERROR", "message": "failed", "operation": "report.make", "product": "analytics",
                        "door": "clock", "kind": "daily", "outcome": "failed", "cause": "zone_unknown"});
    assert_eq!(
        of(&lines, "report.make"),
        [failed.clone(), failed.clone(), failed]
    );
    assert!(
        third_after >= Duration::from_millis(1_200),
        "{third_after:?}"
    );
    assert_eq!(kept(&database).await, []);
    assert!(!lines.text().contains("Mars"));
    lease.release().await;
    database.finish().await;
}

// The service in this process, its lines captured, sending to `sink` with its chat told already.
struct Running {
    lines: Lines,
    stop: CancellationToken,
    service: JoinHandle<Result<(), &'static str>>,
    _logs: tracing::subscriber::DefaultGuard,
}

impl Running {
    async fn start(database: &Database, service: Service) -> Self {
        let mut session = service
            .store
            .connect(Duration::from_secs(10))
            .await
            .unwrap();
        session.migrate().await.unwrap();
        session.close().await;
        if let Some(telegram) = &service.sink {
            let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
            sqlx::query(
                "INSERT INTO telegram_connected (chat_digest, told_at_ms) VALUES ($1, 0) \
                 ON CONFLICT DO NOTHING",
            )
            .bind(&telegram.chat_digest().0[..])
            .execute(&mut admin)
            .await
            .unwrap();
            admin.close().await.unwrap();
        }
        let (lines, logs) = captured();
        let stop = CancellationToken::new();
        Self {
            lines,
            service: tokio::spawn(service.run(stop.clone())),
            stop,
            _logs: logs,
        }
    }

    // Until `count` lines of `operation` say `outcome`, or are written whatever they say, in 20 s; and then fails with
    // every line the service wrote.
    async fn until(&self, operation: &str, outcome: Option<&str>, count: usize) {
        let started = Instant::now();
        while of(&self.lines, operation)
            .iter()
            .filter(|line| outcome.is_none_or(|outcome| line["outcome"] == outcome))
            .count()
            < count
        {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{count} {operation} {outcome:?} did not happen within 20 s:\n{}",
                self.lines.text()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn stop(self) -> Lines {
        self.stop.cancel();
        assert_eq!(self.service.await.unwrap(), Ok(()));
        self.lines
    }
}

fn service(database: &Database, sink: Option<Telegram>, report: Option<&str>) -> Service {
    Service {
        store: Store::new(&database.url).unwrap(),
        ai: None,
        backend: None,
        rules: Rules::default(),
        sink,
        report: report.map(|zone| TimeZone::new(zone.to_owned())),
        pace: pace(),
        health: Health::at(std::env::temp_dir().join(unique("analytics_health"))),
    }
}

// A report of 2026-12-09 built now, each of its lists full and each number at its longest, so it renders in two parts:
// its first three sections, then its alerts.
fn a_long_report() -> DailyReport {
    fn stale<T>(value: T) -> Read<T> {
        Read::Stale {
            value,
            read_at: UnixMillis(i64::MIN),
        }
    }
    let money = stale(PoolUse {
        spent: i64::MIN,
        limit: Some(1),
    });
    DailyReport {
        period: Day(20_796),
        built_at: unix_now(),
        ai: AiMoney {
            day: UnixMillis(1_796_774_400_000),
            day_pools: [(Pool::FreeDay, money), (Pool::BackgroundDay, money)],
            month_pools: [(Pool::FreeMonth, money), (Pool::BackgroundMonth, money)],
            fuses: Provider::ALL.map(|provider| (provider, stale(Duration::from_millis(u64::MAX)))),
            background_hour: stale(i64::MIN),
            unread: Duration::from_millis(u64::MAX),
        },
        accounts: Accounts {
            created: Count::Counted(i64::MIN),
            week: Week::Counted {
                sum: i64::MIN,
                days: 6,
            },
            active: Product::ALL.map(|product| (product, Count::Counted(i64::MIN))),
        },
        one: WindmillOne {
            paying: stale(i64::MIN),
            started: Count::NotCounted,
            refunded: Count::NotRead,
        },
        alerts: Alerting {
            opened: u64::MAX,
            resolved: u64::MAX,
            open: u64::MAX,
            listed: vec![
                AlertLine {
                    rule: RuleId::new(&"a".repeat(64)).unwrap(),
                    subject: Metric::FusePaused(Provider::Anthropic),
                    peak: Severity::Critical,
                    opened_at: UnixMillis(i64::MIN),
                    resolved_at: Some(UnixMillis(i64::MIN)),
                };
                REPORT_ALERTS_SHOWN
            ],
            unlisted: u64::MAX,
            stale: vec![
                Stretch {
                    source: Source::Backend,
                    from: UnixMillis(i64::MIN),
                    until: UnixMillis(i64::MAX),
                };
                REPORT_STALE_SHOWN
            ],
            unlisted_stale: u64::MAX,
        },
    }
}

// Keeps `report` on the lock's session, as the clock does, with its first `sent` parts recorded taken by the sink.
async fn keep(database: &Database, report: &DailyReport, sent: usize) -> ReportId {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    let LockAttempt::Held(mut lock) = session.try_lock().await.unwrap() else {
        panic!("the lock is free");
    };
    let id = lock
        .keep_report(ReportKind::Daily, report)
        .await
        .unwrap()
        .unwrap();
    if sent > 0 {
        let mut batch = Batch::default();
        batch.report(id, ReportDelivery::Part { sent, whole: false }, unix_now());
        lock.commit(batch).await.unwrap();
    }
    lock.release().await;
    id
}

// Each message the fake was given: its first line, a report's opening without the instant it was built; whether it was
// quiet; and whether it carried a button.
fn given(fake: &FakeBotApi) -> Vec<(String, Option<bool>, bool)> {
    fake.requests()
        .into_iter()
        .filter(|(method, _)| method == "sendMessage")
        .map(|(_, body)| {
            let first = body["text"].as_str().unwrap().lines().next().unwrap();
            (
                first.split(" · as of ").next().unwrap().to_owned(),
                body["disable_notification"].as_bool(),
                body.get("reply_markup").is_some(),
            )
        })
        .collect()
}

fn sent(period: &str, part: u64) -> Value {
    json!({"level": "INFO", "message": "sent", "operation": "sink.send", "product": "analytics",
           "door": "clock", "kind": "report", "period": period, "part": part, "loud": false, "outcome": "sent"})
}

#[tokio::test]
async fn a_report_the_clock_makes_is_sent_once_quietly_with_no_button_and_a_restart_sends_it_no_more()
 {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    // A zone whose 09:00 is not within half an hour of now, so a restart in this test owes the same report.
    let minute_of_day = unix_now().0 / 60_000 % 1_440;
    let zone = match (minute_of_day - 540).abs() < 30 {
        true => "America/St_Johns",
        false => "UTC",
    };

    let first = Running::start(
        &database,
        service(&database, Some(fake.telegram()), Some(zone)),
    )
    .await;
    first.until("sink.send", Some("sent"), 1).await;
    finished(&database).await;
    let first = first.stop().await;
    let again = Running::start(
        &database,
        service(&database, Some(fake.telegram()), Some(zone)),
    )
    .await;
    again.until("report.make", Some("exists"), 1).await;
    // Two of the sender's cycles, so it passes over the reports at least once more.
    tokio::time::sleep(pace().cycle * 3).await;
    let again = again.stop().await;

    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let (period, day, built): (String, String, String) = sqlx::query_as(
        "SELECT period::text, to_char(to_timestamp(built_at_ms / 1000.0) AT TIME ZONE 'UTC' - interval '1 day', \
         'YYYY-MM-DD'), to_char(to_timestamp(built_at_ms / 1000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') \
         FROM reports",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let bodies: Vec<Value> = fake
        .requests()
        .into_iter()
        .filter(|(method, _)| method == "sendMessage")
        .map(|(_, body)| body)
        .collect();
    assert_eq!(
        bodies,
        [
            json!({"chat_id": FakeBotApi::CHAT, "parse_mode": "HTML", "disable_notification": true,
                "text": format!("\
<b>Daily report</b> · as of {built} UTC

<b>AI money · {day} UTC</b>
free_day: not read
background_day: not read
free_month: not read
background_month: not read
anthropic fuse: not read
openai fuse: not read
Background hour peak: not read

<b>Accounts · {period}</b>
Created: not read (7 days: not read)
Active: roadmap not read · journal not read · gym not read

<b>Windmill One · {period}</b>
Paying now: not read
Periods started: not read · refunded: not read

<b>Alerts · {period}</b>
Opened: 0 · resolved: 0 · open now: 0
Stale: none")})
        ]
    );
    assert_eq!(of(&first, "sink.send"), [sent(&period, 1)]);
    assert_eq!(of(&again, "sink.send"), Vec::<Value>::new());
    assert_eq!(kept(&database).await.len(), 1);
    database.finish().await;
}

#[tokio::test]
async fn a_report_longer_than_one_message_is_sent_in_parts_split_between_its_sections() {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    let report = a_long_report();
    keep(&database, &report, 0).await;

    let running = Running::start(&database, service(&database, Some(fake.telegram()), None)).await;
    running.until("sink.send", Some("sent"), 2).await;
    finished(&database).await;
    let lines = running.stop().await;

    assert_eq!(
        given(&fake),
        [
            ("<b>Daily report</b>".to_owned(), Some(true), false),
            ("<b>Alerts · 2026-12-09</b>".to_owned(), Some(true), false),
        ]
    );
    assert_eq!(
        of(&lines, "sink.send"),
        [sent("2026-12-09", 1), sent("2026-12-09", 2)]
    );
    assert_eq!(
        kept(&database).await,
        [(20_796, report.built_at.0, Some("sent".to_owned()))]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_crash_between_parts_sends_again_only_the_part_the_store_has_not_recorded() {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    let report = a_long_report();
    keep(&database, &report, 1).await;

    let running = Running::start(&database, service(&database, Some(fake.telegram()), None)).await;
    running.until("sink.send", Some("sent"), 1).await;
    finished(&database).await;
    let lines = running.stop().await;

    assert_eq!(
        given(&fake),
        [("<b>Alerts · 2026-12-09</b>".to_owned(), Some(true), false)]
    );
    assert_eq!(of(&lines, "sink.send"), [sent("2026-12-09", 2)]);
    assert_eq!(
        kept(&database).await,
        [(20_796, report.built_at.0, Some("sent".to_owned()))]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_report_telegram_refuses_backs_off_alone_while_an_alert_is_sent_and_is_sent_once_its_backoff_ends()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let ledger = |used: u32| {
        let now = unix_now().0;
        json!({
            "budgets": [{"id": 1, "kind": "free_day", "period": {"start": now - 3_600_000, "end": now + 36_000_000},
                         "limit": "5", "spent": format!("{}", f64::from(5 * used) / 100.0), "held": "0"}],
            "fuses": [
                {"provider": "anthropic", "spent": "0", "limit": "20", "paused": false},
                {"provider": "openai", "spent": "0", "limit": "20", "paused": false},
            ],
            "backgroundHour": {"spent": "0", "held": "0", "limit": "1"},
        })
    };
    let door = FakeDoor::start(&secret, &ledger(10));
    let fake = FakeBotApi::start();
    fake.reply(
        "sendMessage",
        400,
        r#"{"ok": false, "error_code": 400, "description": "Bad Request: message is too long"}"#,
    );
    keep(&database, &a_long_report(), 1).await;
    let rules = rules_file::parse(
        "[[rules]]\nid = \"ai.free_day.level\"\nkind = \"level\"\nmetric = \"ai.pool.spent\"\n\
         subject = \"free_day\"\nwarning = 80\ncritical = 95\n",
    )
    .unwrap();
    let backoff = Backoff {
        first: Duration::from_secs(3),
        most: Duration::from_secs(3),
    };
    let running = Running::start(
        &database,
        Service {
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret.clone())).unwrap()),
            rules,
            pace: Pace { backoff, ..pace() },
            ..service(&database, Some(fake.telegram()), None)
        },
    )
    .await;

    running.until("sink.telegram", None, 1).await;
    door.answer(&ledger(96));
    running.until("sink.send", Some("sent"), 2).await;
    finished(&database).await;
    let lines = running.stop().await;

    assert_eq!(
        given(&fake),
        [
            ("<b>Alerts · 2026-12-09</b>".to_owned(), Some(true), false),
            (
                "<b>Critical</b> · <code>ai.free_day.level</code>".to_owned(),
                Some(false),
                true
            ),
            ("<b>Alerts · 2026-12-09</b>".to_owned(), Some(true), false),
        ]
    );
    assert_eq!(
        of(&lines, "sink.telegram"),
        [
            json!({"level": "ERROR", "message": "sink.telegram failed", "operation": "sink.telegram",
                "product": "analytics", "door": "clock", "scope": "message", "kind": "report",
                "period": "2026-12-09", "part": 2, "cause": "too_long", "backoff_ms": 3000})
        ]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_report_kept_while_no_sink_is_set_is_spared_and_one_this_build_cannot_read_is_never_sent()
{
    let database = Database::new().await;
    let report = a_long_report();
    keep(&database, &report, 0).await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query(
        "INSERT INTO reports (kind, period, built_at_ms, numbers) \
         VALUES ('daily', date '2026-12-10', 0, '{\"ai\": 1}')",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();

    let unset = Running::start(&database, service(&database, None, None)).await;
    unset.until("sink.send", Some("spared"), 1).await;
    unset.until("sink.send", Some("undecodable"), 1).await;
    finished(&database).await;
    let unset = unset.stop().await;

    let quiet = |outcome: &str, period: &str| {
        json!({"level": "INFO", "message": outcome, "operation": "sink.send", "product": "analytics",
               "door": "clock", "kind": "report", "period": period, "loud": false, "outcome": outcome})
    };
    assert_eq!(
        (of(&unset, "sink.send"), of(&unset, "store.read")),
        (
            vec![
                quiet("undecodable", "2026-12-10"),
                quiet("spared", "2026-12-09")
            ],
            vec![
                json!({"level": "WARN", "message": "store.read partial", "operation": "store.read",
                        "product": "analytics", "door": "clock", "what": "reports", "outcome": "partial",
                        "cause": "decode", "undecodable": 1})
            ],
        )
    );
    assert_eq!(
        kept(&database).await,
        [
            (20_796, report.built_at.0, Some("spared".to_owned())),
            (20_797, 0, Some("undecodable".to_owned())),
        ]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_report_waiting_on_the_sink_past_unsent_after_is_counted_unsent() {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    for _ in 0..50 {
        fake.reply(
            "sendMessage",
            502,
            r#"{"ok": false, "error_code": 502, "description": "Bad Gateway"}"#,
        );
    }
    let mut report = a_long_report();
    report.alerts.listed.clear();
    report.alerts.stale.clear();
    keep(&database, &report, 0).await;

    let running = Running::start(
        &database,
        Service {
            pace: Pace {
                unsent_after: Duration::from_millis(300),
                ..pace()
            },
            ..service(&database, Some(fake.telegram()), None)
        },
    )
    .await;
    running.until("sink.unsent", None, 1).await;
    let lines = running.stop().await;

    // The report waits from the sink's start, so the first count comes within the test's few seconds.
    let mut unsent = of(&lines, "sink.unsent").remove(0);
    let waited = unsent.as_object_mut().unwrap().remove("oldest_s").unwrap();
    assert_eq!(
        (unsent, waited.as_u64().is_some_and(|waited| waited < 20)),
        (
            json!({"level": "WARN", "message": "messages wait unsent", "operation": "sink.unsent",
                   "product": "analytics", "door": "clock", "unsent": 1, "cause": "status_502"}),
            true
        )
    );
    database.finish().await;
}

#[tokio::test]
async fn a_reports_read_that_fails_holds_back_no_alert_and_the_report_follows_once_reports_read() {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    let mut report = a_long_report();
    report.alerts.listed.clear();
    report.alerts.stale.clear();
    keep(&database, &report, 0).await;
    {
        let store = Store::new(&database.url).unwrap();
        let session = store.connect(Duration::from_secs(10)).await.unwrap();
        let LockAttempt::Held(mut lock) = session.try_lock().await.unwrap() else {
            panic!("the lock is free");
        };
        let mut batch = Batch::default();
        let at = UnixMillis(unix_now().0 - 60_000);
        batch.open(Alert::open(
            RuleId::new("ai.fuse.open").unwrap(),
            Metric::FusePaused(Provider::Anthropic),
            Firing::new(Severity::Critical, Facts::Flag, at),
            at,
        ));
        lock.commit(batch).await.unwrap();
        lock.release().await;
    }
    // Something else holds the reports table, as a manual VACUUM FULL would; the alerts table is free. No rule watches
    // the alert, so the take of the lock retires it and it is owed its quiet collapsed message.
    let mut holder = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("BEGIN").execute(&mut holder).await.unwrap();
    sqlx::query("LOCK TABLE reports IN ACCESS EXCLUSIVE MODE")
        .execute(&mut holder)
        .await
        .unwrap();

    let running = Running::start(&database, service(&database, Some(fake.telegram()), None)).await;
    running.until("store.read", Some("failed"), 1).await;
    running.until("sink.send", Some("sent"), 1).await;
    let given_while_locked = given(&fake).len();
    sqlx::query("COMMIT").execute(&mut holder).await.unwrap();
    finished(&database).await;
    let lines = running.stop().await;
    holder.close().await.unwrap();

    let reads = of(&lines, "store.read");
    assert_eq!(
        reads[0],
        json!({"level": "ERROR", "message": "store.read failed", "operation": "store.read", "product": "analytics",
               "door": "clock", "what": "reports", "outcome": "failed", "cause": "timeout"})
    );
    assert!(reads.iter().all(|line| line["what"] == "reports"));
    assert_eq!(given_while_locked, 1);
    assert_eq!(
        of(&lines, "sink.send")
            .iter()
            .map(|line| (line["kind"].clone(), line["outcome"].clone()))
            .collect::<Vec<_>>(),
        [
            (json!("collapsed"), json!("sent")),
            (json!("report"), json!("sent"))
        ]
    );
    database.finish().await;
}

// A transaction left open on a message's row: reads go on, and its record waits past its 1 s deadline. With a backoff past
// that deadline, as production's first 5 s is past its 2 s, the message is given at 0 s, its record is cut off at 1 s, it
// is given again at 3 s, cut off at 4 s, and not given again until 8 s: twice while the row is held 6 s.
fn held_record_backoff() -> Backoff {
    Backoff {
        first: Duration::from_secs(2),
        most: Duration::from_secs(4),
    }
}

#[tokio::test]
async fn a_report_part_whose_record_keeps_failing_is_given_again_only_as_its_backoff_ends() {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    let mut report = a_long_report();
    report.alerts.listed.clear();
    report.alerts.stale.clear();
    keep(&database, &report, 0).await;
    let mut holder = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("BEGIN").execute(&mut holder).await.unwrap();
    sqlx::query("SELECT id FROM reports FOR UPDATE")
        .execute(&mut holder)
        .await
        .unwrap();

    let running = Running::start(
        &database,
        Service {
            pace: Pace {
                backoff: held_record_backoff(),
                ..pace()
            },
            ..service(&database, Some(fake.telegram()), None)
        },
    )
    .await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let given_while_held = given(&fake);
    sqlx::query("ROLLBACK").execute(&mut holder).await.unwrap();
    finished(&database).await;
    let lines = running.stop().await;
    holder.close().await.unwrap();

    let part = ("<b>Daily report</b>".to_owned(), Some(true), false);
    assert_eq!(
        (given_while_held, given(&fake).len()),
        (vec![part.clone(), part], 3)
    );
    assert_eq!(
        of(&lines, "store.record")
            .iter()
            .map(|line| (
                line["door"].clone(),
                line["outcome"].clone(),
                line["cause"].clone()
            ))
            .collect::<Vec<_>>(),
        vec![(json!("clock"), json!("unknown"), json!("timeout")); 2]
    );
    assert_eq!(
        kept(&database).await,
        [(20_796, report.built_at.0, Some("sent".to_owned()))]
    );
    database.finish().await;
}

// The record step the sender shares between a report's parts and alerts' messages backs an alert off alike.
#[tokio::test]
async fn an_alert_whose_record_keeps_failing_is_given_again_only_as_its_backoff_ends() {
    let database = Database::new().await;
    let fake = FakeBotApi::start();
    {
        let store = Store::new(&database.url).unwrap();
        let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
        session.migrate().await.unwrap();
        let LockAttempt::Held(mut lock) = session.try_lock().await.unwrap() else {
            panic!("the lock is free");
        };
        let mut batch = Batch::default();
        let at = UnixMillis(unix_now().0 - 60_000);
        batch.open(Alert::open(
            RuleId::new("ai.fuse.open").unwrap(),
            Metric::FusePaused(Provider::Anthropic),
            Firing::new(Severity::Critical, Facts::Flag, at),
            at,
        ));
        lock.commit(batch).await.unwrap();
        lock.release().await;
    }
    let mut holder = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("BEGIN").execute(&mut holder).await.unwrap();
    sqlx::query("SELECT id FROM alerts FOR UPDATE")
        .execute(&mut holder)
        .await
        .unwrap();

    let running = Running::start(
        &database,
        Service {
            rules: rules_file::parse(
                "[[rules]]\nid = \"ai.fuse.open\"\nkind = \"flag\"\nmetric = \"ai.fuse.paused\"\n\
                 subject = \"each\"\nduration = \"1min\"\nseverity = \"critical\"\n",
            )
            .unwrap(),
            pace: Pace {
                backoff: held_record_backoff(),
                ..pace()
            },
            ..service(&database, Some(fake.telegram()), None)
        },
    )
    .await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let given_while_held = given(&fake);
    sqlx::query("ROLLBACK").execute(&mut holder).await.unwrap();
    running.until("sink.send", Some("sent"), 3).await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let started = Instant::now();
    while sqlx::query_scalar::<_, Option<String>>("SELECT sent_state FROM alerts")
        .fetch_one(&mut admin)
        .await
        .unwrap()
        .is_none()
    {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the alert was not recorded within 20 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lines = running.stop().await;
    admin.close().await.unwrap();
    holder.close().await.unwrap();

    let message = (
        "<b>Critical</b> · <code>ai.fuse.open</code>".to_owned(),
        Some(false),
        true,
    );
    assert_eq!(
        (given_while_held, given(&fake).len()),
        (vec![message.clone(), message], 3)
    );
    assert_eq!(
        of(&lines, "store.record")
            .iter()
            .map(|line| (
                line["door"].clone(),
                line["outcome"].clone(),
                line["cause"].clone()
            ))
            .collect::<Vec<_>>(),
        vec![(json!("clock"), json!("unknown"), json!("timeout")); 2]
    );
    database.finish().await;
}
