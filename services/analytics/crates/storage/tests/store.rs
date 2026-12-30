use analytics_domain::{
    Answer, Cause, ClosedDay, Counted, CountedDay, CursorMove, DAYS_BACK, Day, Event, EventId,
    EventStep, Metric, NanoUsd, Pool, Product, Provider, ReadState, Reading, Retention, Sample,
    Source, UnixMillis,
};
use analytics_storage::{Lock, LockAttempt, Recorded, Retained, Session, Store, StoreError};
use sqlx::{Connection, PgConnection};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Database {
    name: String,
    url: String,
    source: String,
}

impl Database {
    async fn new() -> Self {
        let source = std::env::var("ANALYTICS_TEST_DATABASE_URL")
            .expect("storage tests need a disposable PostgreSQL in ANALYTICS_TEST_DATABASE_URL");
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("analytics_store_{}_{nanos}_{next}", std::process::id());
        let mut admin = PgConnection::connect(&source).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut admin)
            .await
            .unwrap();
        let (base, _) = source.rsplit_once('/').unwrap();
        Self {
            url: format!("{base}/{name}"),
            name,
            source,
        }
    }

    async fn admin(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    async fn finish(self) {
        let mut admin = PgConnection::connect(&self.source).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}

async fn held(store: &Store) -> Lock {
    match store
        .connect(Duration::from_secs(2))
        .await
        .unwrap()
        .try_lock()
        .await
        .unwrap()
    {
        LockAttempt::Held(lock) => lock,
        LockAttempt::Busy(_) => panic!("the lock is free"),
    }
}

async fn busy(session: Session) -> Session {
    match session.try_lock().await.unwrap() {
        LockAttempt::Held(_) => panic!("another session holds the lock"),
        LockAttempt::Busy(session) => session,
    }
}

// The lock and its waiters in `database`, as the server counts them: (granted, waiting).
async fn advisory_locks(admin: &mut PgConnection, database: &Database) -> (i64, i64) {
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE granted), count(*) FILTER (WHERE NOT granted) FROM pg_locks \
         WHERE locktype = 'advisory' AND database = (SELECT oid FROM pg_database WHERE datname = $1)",
    )
    .bind(&database.name)
    .fetch_one(admin)
    .await
    .unwrap()
}

async fn migrated(database: &Database) -> Store {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    store
}

#[tokio::test]
async fn the_migration_applies_to_an_empty_database_and_running_it_again_changes_nothing() {
    let database = Database::new().await;
    migrated(&database).await;
    migrated(&database).await;

    let mut admin = database.admin().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public' ORDER BY 1",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT column_name::text, data_type::text, is_nullable::text FROM information_schema.columns \
         WHERE table_name = 'heartbeat' ORDER BY ordinal_position",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let applied: Vec<(i64, bool)> =
        sqlx::query_as("SELECT version, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    assert_eq!(
        tables,
        [
            "_sqlx_migrations",
            "alert_messages",
            "alerts",
            "daily_samples",
            "day_counts",
            "events_cursor",
            "heartbeat",
            "reports",
            "samples",
            "sources",
            "telegram_connected",
            "telegram_offset"
        ]
    );
    assert_eq!(
        columns,
        [
            ("singleton".into(), "boolean".into(), "NO".into()),
            (
                "beat_at".into(),
                "timestamp with time zone".into(),
                "NO".into()
            ),
        ]
    );
    assert_eq!(
        applied,
        [
            (1, true),
            (2, true),
            (3, true),
            (4, true),
            (5, true),
            (6, true)
        ]
    );
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_second_session_is_refused_the_lock_without_waiting_on_the_server_and_takes_it_once_the_first_ends()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut first = held(&store).await;
    first.beat().await.unwrap();

    let mut admin = database.admin().await;
    let mut asking = busy(busy(store.connect(Duration::from_secs(2)).await.unwrap()).await).await;
    let while_refused = advisory_locks(&mut admin, &database).await;
    first.release().await;
    let released = Instant::now();
    let mut second = loop {
        match asking.try_lock().await.unwrap() {
            LockAttempt::Held(lock) => break lock,
            LockAttempt::Busy(session) => asking = session,
        }
        assert!(
            released.elapsed() < Duration::from_secs(2),
            "the lock stays taken after the first session ends"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    second.beat().await.unwrap();
    let beats: i64 = sqlx::query_scalar("SELECT count(*) FROM heartbeat")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let after = advisory_locks(&mut admin, &database).await;

    assert_eq!(while_refused, (1, 0));
    assert_eq!(beats, 1);
    assert_eq!(after, (1, 0));
    second.release().await;
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_migration_that_cannot_take_its_own_lock_ends_at_its_deadline_and_leaves_nothing_waiting()
{
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut admin = database.admin().await;
    let mut migrating = database.admin().await;
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(sqlx_migration_lock(&database.name))
        .execute(&mut migrating)
        .await
        .unwrap();

    let mut session = store.connect(Duration::from_millis(300)).await.unwrap();
    let started = Instant::now();
    let migrated = session.migrate().await;
    let took = started.elapsed();
    session.close().await;
    // The server ends the waiting statement at its statement_timeout, which can come just after the client's deadline.
    let mut left = advisory_locks(&mut admin, &database).await;
    while left != (1, 0) && started.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(20)).await;
        left = advisory_locks(&mut admin, &database).await;
    }

    assert_eq!(migrated, Err(StoreError::Timeout));
    assert!(
        took < Duration::from_secs(2),
        "the migration ended after {took:?}"
    );
    assert_eq!(left, (1, 0));
    migrating.close().await.unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

// The advisory lock sqlx's Postgres migrator takes on a database: 0x3d32ad9e times the CRC-32 of the database's name.
fn sqlx_migration_lock(database: &str) -> i64 {
    let mut crc = !0u32;
    for byte in database.bytes() {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    0x3d32_ad9e * i64::from(!crc)
}

#[tokio::test]
async fn a_lock_whose_session_was_ended_fails_its_beat_and_frees_the_lock() {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut lock = held(&store).await;
    lock.beat().await.unwrap();

    let mut admin = database.admin().await;
    let ended: Vec<bool> = sqlx::query_scalar(
        "SELECT pg_terminate_backend(pid) FROM pg_locks \
         WHERE locktype = 'advisory' AND granted AND database = (SELECT oid FROM pg_database WHERE datname = $1)",
    )
    .bind(&database.name)
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let lost = lock.beat().await;
    let next = held(&store).await;

    assert_eq!(ended, [true]);
    assert_eq!(
        lost.map_err(|error| error.cause().to_owned()),
        Err("57P01".to_owned())
    );
    next.release().await;
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_reading_keeps_its_samples_and_the_sources_last_good_read_and_a_failed_one_keeps_its_cause()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let usd = |amount| NanoUsd::parse(amount).unwrap();
    let reading = |at: i64, outcome| Reading {
        source: Source::Ai,
        at: UnixMillis(at),
        outcome,
    };
    let answer = |samples, ambiguous| {
        Ok(Answer {
            samples,
            ambiguous,
            ..Answer::default()
        })
    };
    let kept = |last_ok: Option<i64>, samples: u64| Recorded::Kept {
        state: ReadState {
            source: Source::Ai,
            last_ok: last_ok.map(UnixMillis),
        },
        samples,
        days: 0,
    };
    let held = || true;
    let lost = || false;

    let never = session
        .record(&reading(1_000, Err(Cause::Connect)), held)
        .await
        .unwrap();
    let partial = session
        .record(
            &reading(
                2_000,
                answer(
                    vec![
                        Sample::money(Metric::PoolSpent(Pool::FreeDay), usd("4.5")),
                        Sample::instant(
                            Metric::PoolResetsAt(Pool::FreeDay),
                            UnixMillis(86_400_000),
                        ),
                        Sample::flag(Metric::FusePaused(Provider::OpenAi), true),
                        Sample::money(Metric::BackgroundHourUsed, usd("0.56015")),
                    ],
                    vec![Pool::BackgroundDay],
                ),
            ),
            held,
        )
        .await
        .unwrap();
    let refused = session
        .record(&reading(3_000, Err(Cause::Status(401))), held)
        .await
        .unwrap();
    let late = session
        .record(
            &reading(
                1_500,
                answer(
                    vec![Sample::money(Metric::BackgroundHourUsed, usd("0"))],
                    vec![],
                ),
            ),
            held,
        )
        .await
        .unwrap();
    let late_failure = session
        .record(&reading(2_500, Err(Cause::Timeout)), held)
        .await
        .unwrap();
    let dropped = [
        session
            .record(
                &reading(
                    4_000,
                    answer(
                        vec![Sample::money(Metric::BackgroundHourUsed, usd("1"))],
                        vec![],
                    ),
                ),
                lost,
            )
            .await
            .unwrap(),
        session
            .record(&reading(5_000, Err(Cause::Decode)), lost)
            .await
            .unwrap(),
    ];
    session.close().await;

    let mut admin = database.admin().await;
    let samples: Vec<(String, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT metric, subject, read_at_ms, value FROM samples ORDER BY read_at_ms, metric",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let source: (String, Option<i64>, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT source, last_ok_ms, last_failed_ms, last_cause FROM sources")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    let row = |metric: &str, subject: Option<&str>, at, value| {
        (metric.to_owned(), subject.map(str::to_owned), at, value)
    };
    assert_eq!(
        [never, partial, refused, late, late_failure],
        [
            kept(None, 0),
            kept(Some(2_000), 4),
            kept(Some(2_000), 0),
            kept(Some(2_000), 1),
            kept(Some(2_000), 0)
        ]
    );
    assert_eq!(dropped, [Recorded::Dropped, Recorded::Dropped]);
    assert_eq!(
        samples,
        [
            row("ai.background_hour.used", None, 1_500, 0),
            row("ai.background_hour.used", None, 2_000, 560_150_000),
            row("ai.fuse.paused", Some("openai"), 2_000, 1),
            row("ai.pool.resets_at", Some("free_day"), 2_000, 86_400_000),
            row("ai.pool.spent", Some("free_day"), 2_000, 4_500_000_000),
        ]
    );
    assert_eq!(
        source,
        (
            "ai".to_owned(),
            Some(2_000),
            Some(3_000),
            Some("status_401".to_owned())
        )
    );
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_closed_day_is_kept_once_and_a_step_only_from_where_the_cursor_stands_and_never_back_but_after_a_restore()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let closed = |day: i32| ClosedDay {
        day: Day(day),
        closes_at: UnixMillis((i64::from(day) + 1) * 86_400_000 + 5 * 3_600_000),
    };
    let day = |day: i32, created: i64| {
        CountedDay::new(closed(day), created, |_| created + 1, 1, 0, |_| 2)
    };
    let count = |from: i64, through: i64, count: i64| {
        EventStep::new(
            CursorMove::Count {
                from: EventId(from),
                through: EventId(through),
            },
            |_| count,
        )
    };
    let reading = |at: i64, paying: i64, days: Vec<CountedDay>, events: EventStep| Reading {
        source: Source::Backend,
        at: UnixMillis(at),
        outcome: Ok(Answer {
            samples: vec![Sample::count(Metric::OnePaying, paying)],
            days,
            events: Some(events),
            ..Answer::default()
        }),
    };
    let held = || true;

    let never = session.counted().await.unwrap();
    let mut recorded = Vec::new();
    let place = EventStep::new(CursorMove::Place { at: EventId(50) }, |_| 9);
    recorded.push(
        session
            .record(
                &reading(1_000, 2, vec![day(20_400, 3), day(20_401, 5)], place),
                held,
            )
            .await
            .unwrap(),
    );
    let after_first = session.counted().await.unwrap();
    recorded.push(
        session
            .record(
                &reading(
                    2_000,
                    3,
                    vec![day(20_401, 99), day(20_402, 7)],
                    count(50, 80, 4),
                ),
                held,
            )
            .await
            .unwrap(),
    );
    // A second process that read from the same cursor, and counted the same day, in the moment both held the lock.
    recorded.push(
        session
            .record(
                &reading(3_000, 4, vec![day(20_402, 98)], count(50, 90, 6)),
                held,
            )
            .await
            .unwrap(),
    );
    // A step that would take the cursor back, which the domain never makes, is refused all the same.
    recorded.push(
        session
            .record(&reading(4_000, 5, vec![], count(80, 70, 0)), held)
            .await
            .unwrap(),
    );
    let restore = CursorMove::Restore {
        from: EventId(80),
        at: EventId(40),
    };
    recorded.push(
        session
            .record(
                &reading(5_000, 6, vec![], EventStep::new(restore, |_| 0)),
                held,
            )
            .await
            .unwrap(),
    );
    recorded.push(
        session
            .record(
                &reading(6_000, 7, vec![day(20_403, 1)], count(40, 100, 1)),
                || false,
            )
            .await
            .unwrap(),
    );
    let after = session.counted().await.unwrap();
    session.close().await;

    let mut admin = database.admin().await;
    let days: Vec<(String, String, Option<String>, i64, i64, i64)> = sqlx::query_as(
        "SELECT day::text, metric, subject, value, closes_at_ms, read_at_ms FROM day_counts \
         ORDER BY day, metric COLLATE \"C\", subject COLLATE \"C\"",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let samples: Vec<(i64, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT read_at_ms, metric, subject, value FROM samples \
         ORDER BY read_at_ms, metric COLLATE \"C\", subject COLLATE \"C\"",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let cursor: Vec<i64> = sqlx::query_scalar("SELECT event_id FROM events_cursor")
        .fetch_all(&mut admin)
        .await
        .unwrap();
    let counted_day = |day: i32, text: &str, created: i64, at: i64| {
        let row = |metric: &str, subject: Option<&str>, value: i64| {
            (
                text.to_owned(),
                metric.to_owned(),
                subject.map(str::to_owned),
                value,
                closed(day).closes_at.0,
                at,
            )
        };
        [
            row("accounts.active", Some("gym"), created + 1),
            row("accounts.active", Some("journal"), created + 1),
            row("accounts.active", Some("roadmap"), created + 1),
            row("accounts.created", None, created),
            row("feedback.kept", Some("coach-answer"), 2),
            row("feedback.kept", Some("other"), 2),
            row("feedback.kept", Some("roadmap-report"), 2),
            row("one.periods_refunded", None, 0),
            row("one.periods_started", None, 1),
        ]
    };
    let mut names: Vec<&str> = Event::ALL.iter().map(|event| event.as_str()).collect();
    names.sort_unstable();
    let paying = |at: i64, value: i64| (at, "one.paying".to_owned(), None, value);
    let mut expected_samples = vec![paying(1_000, 2)];
    expected_samples.extend(names.iter().map(|name| {
        (
            2_000,
            "events.counted".to_owned(),
            Some((*name).to_owned()),
            4,
        )
    }));
    expected_samples.extend([
        paying(2_000, 3),
        paying(3_000, 4),
        paying(4_000, 5),
        paying(5_000, 6),
    ]);
    let kept = |at: i64, samples: u64, days: u64| Recorded::Kept {
        state: ReadState {
            source: Source::Backend,
            last_ok: Some(UnixMillis(at)),
        },
        samples,
        days,
    };

    assert_eq!(never, Counted::default());
    assert_eq!(
        recorded,
        [
            kept(1_000, 19, 2),
            kept(2_000, 22, 1),
            kept(3_000, 1, 0),
            kept(4_000, 1, 0),
            kept(5_000, 1, 0),
            Recorded::Dropped,
        ]
    );
    assert_eq!(
        after_first,
        Counted {
            cursor: Some(EventId(50)),
            days: vec![Day(20_401), Day(20_400)]
        }
    );
    assert_eq!(
        after,
        Counted {
            cursor: Some(EventId(40)),
            days: vec![Day(20_402), Day(20_401), Day(20_400)]
        }
    );
    assert_eq!(cursor, [40]);
    assert_eq!(
        days,
        [
            counted_day(20_400, "2025-11-08", 3, 1_000),
            counted_day(20_401, "2025-11-09", 5, 1_000),
            counted_day(20_402, "2025-11-10", 7, 2_000),
        ]
        .concat()
    );
    assert_eq!(samples, expected_samples);
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn the_counted_days_loaded_are_the_latest_days_back_however_many_are_kept() {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let days: Vec<CountedDay> = (20_300..20_400)
        .map(|day| {
            let closed = ClosedDay {
                day: Day(day),
                closes_at: UnixMillis(i64::from(day + 1) * 86_400_000),
            };
            CountedDay::new(closed, 1, |_| 1, 0, 0, |_| 0)
        })
        .collect();
    session
        .record(
            &Reading {
                source: Source::Backend,
                at: UnixMillis(1_000),
                outcome: Ok(Answer {
                    days,
                    ..Answer::default()
                }),
            },
            || true,
        )
        .await
        .unwrap();
    let counted = session.counted().await.unwrap();
    session.close().await;

    assert_eq!(
        counted,
        Counted {
            cursor: None,
            days: (20_400 - DAYS_BACK..20_400).rev().map(Day).collect()
        }
    );
    database.finish().await;
}

#[tokio::test]
async fn day_counts_are_loaded_at_the_instant_their_day_closed_when_it_falls_after_a_windows_start_and_by_its_end()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let hour = 3_600_000;
    let closed = |day: i32, closes_at: i64| ClosedDay {
        day: Day(day),
        closes_at: UnixMillis(closes_at),
    };
    // One reading counts three missed days; the third runs 23 hours, as a day whose clocks go forward does.
    let days = vec![
        CountedDay::new(closed(20_400, 10 * hour), 1, |_| 2, 3, 4, |_| 0),
        CountedDay::new(closed(20_401, 34 * hour), 5, |_| 6, 7, 8, |_| 0),
        CountedDay::new(closed(20_402, 57 * hour), 9, |_| 10, 11, 12, |_| 0),
    ];
    session
        .record(
            &Reading {
                source: Source::Backend,
                at: UnixMillis(100 * hour),
                outcome: Ok(Answer {
                    days,
                    ..Answer::default()
                }),
            },
            || true,
        )
        .await
        .unwrap();
    let refunded = [Metric::OnePeriodsRefunded];
    let refunds = session
        .day_counts(&refunded, UnixMillis(10 * hour), UnixMillis(57 * hour))
        .await;
    let earlier = session
        .day_counts(
            &[
                Metric::OnePeriodsRefunded,
                Metric::AccountsActive(Product::Gym),
            ],
            UnixMillis(10 * hour - 1),
            UnixMillis(57 * hour - 1),
        )
        .await;
    let after_the_last = session
        .day_counts(&refunded, UnixMillis(57 * hour), UnixMillis(100 * hour))
        .await;
    let mut admin = database.admin().await;
    sqlx::query(
        "INSERT INTO day_counts (day, metric, subject, value, closes_at_ms, read_at_ms) \
         VALUES ('2025-11-11', 'one.refund', NULL, 1, $1, $2)",
    )
    .bind(80 * hour)
    .bind(100 * hour)
    .execute(&mut admin)
    .await
    .unwrap();
    let beside_an_unknown = session
        .day_counts(&refunded, UnixMillis(0), UnixMillis(100 * hour))
        .await;
    session.close().await;
    admin.close().await.unwrap();

    let refund = |at: i64, value: i64| {
        (
            UnixMillis(at),
            Sample::count(Metric::OnePeriodsRefunded, value),
        )
    };
    let gym = |at: i64, value: i64| {
        (
            UnixMillis(at),
            Sample::count(Metric::AccountsActive(Product::Gym), value),
        )
    };
    assert_eq!(
        refunds,
        Ok(vec![refund(34 * hour, 8), refund(57 * hour, 12)])
    );
    assert_eq!(
        earlier,
        Ok(vec![
            gym(10 * hour, 2),
            refund(10 * hour, 4),
            gym(34 * hour, 6),
            refund(34 * hour, 8),
        ])
    );
    assert_eq!(after_the_last, Ok(vec![]));
    // A count of a metric this build no longer knows is left out.
    assert_eq!(
        beside_an_unknown,
        Ok(vec![
            refund(10 * hour, 4),
            refund(34 * hour, 8),
            refund(57 * hour, 12)
        ])
    );
    database.finish().await;
}

// Keeps one reading of the AI's samples at `at`.
async fn read(session: &mut Session, at: i64, samples: Vec<Sample>) {
    let reading = Reading {
        source: Source::Ai,
        at: UnixMillis(at),
        outcome: Ok(Answer {
            samples,
            ..Answer::default()
        }),
    };
    session.record(&reading, || true).await.unwrap();
}

#[tokio::test]
async fn a_history_holds_samples_at_their_reading_and_day_counts_at_their_close_within_its_lookback()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let minute = 60_000;
    let spent = |value| Sample::count(Metric::PoolSpent(Pool::FreeDay), value);
    let limit = |value| Sample::count(Metric::PoolLimit(Pool::FreeDay), value);
    let held = |value| Sample::count(Metric::PoolHeld(Pool::FreeDay), value);
    let month = Sample::count(Metric::PoolSpent(Pool::FreeMonth), 9);
    read(
        &mut session,
        10 * minute,
        vec![spent(1), limit(100), held(0)],
    )
    .await;
    read(&mut session, 20 * minute, vec![spent(2), limit(100), month]).await;
    read(&mut session, 30 * minute, vec![spent(3), limit(100)]).await;
    read(&mut session, 31 * minute, vec![spent(4)]).await;
    let closed = |day: i32, closes_at: i64| ClosedDay {
        day: Day(day),
        closes_at: UnixMillis(closes_at),
    };
    session
        .record(
            &Reading {
                source: Source::Backend,
                at: UnixMillis(40 * minute),
                outcome: Ok(Answer {
                    days: vec![
                        CountedDay::new(closed(20_400, 10 * minute), 1, |_| 2, 3, 4, |_| 0),
                        CountedDay::new(closed(20_401, 25 * minute), 5, |_| 6, 7, 8, |_| 0),
                    ],
                    ..Answer::default()
                }),
            },
            || true,
        )
        .await
        .unwrap();
    let read_state = [
        session.read_state(Source::Ai).await,
        session.read_state(Source::Backend).await,
    ];

    let history = session
        .history(
            &[
                Metric::PoolSpent(Pool::FreeDay),
                Metric::PoolLimit(Pool::FreeDay),
                Metric::OnePeriodsRefunded,
            ],
            UnixMillis(10 * minute),
            UnixMillis(30 * minute),
        )
        .await;
    let nothing = session
        .history(&[], UnixMillis(0), UnixMillis(40 * minute))
        .await;
    session.close().await;

    let at = |minutes: i64, sample| (UnixMillis(minutes * minute), sample);
    assert_eq!(
        history,
        Ok(vec![
            at(10, limit(100)),
            at(10, spent(1)),
            at(20, limit(100)),
            at(20, spent(2)),
            at(25, Sample::count(Metric::OnePeriodsRefunded, 8)),
            at(30, limit(100)),
            at(30, spent(3)),
        ])
    );
    assert_eq!(nothing, Ok(vec![]));
    assert_eq!(
        read_state,
        [
            Ok(ReadState {
                source: Source::Ai,
                last_ok: Some(UnixMillis(31 * minute)),
            }),
            Ok(ReadState {
                source: Source::Backend,
                last_ok: Some(UnixMillis(40 * minute)),
            }),
        ]
    );
    let mut empty = store.connect(Duration::from_secs(2)).await.unwrap();
    sqlx::query("DELETE FROM sources")
        .execute(&mut database.admin().await)
        .await
        .unwrap();
    assert_eq!(
        empty.read_state(Source::Ai).await,
        Ok(ReadState {
            source: Source::Ai,
            last_ok: None,
        })
    );
    empty.close().await;
    database.finish().await;
}

#[tokio::test]
async fn retention_rolls_each_whole_utc_day_once_and_deletes_one_whole_day_past_retention_a_pass() {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let hour = 3_600_000;
    let first: i32 = 20_400;
    let at = |day: i64, hours: i64| (i64::from(first) + day) * 24 * hour + hours * hour;
    let spent = |value| Sample::count(Metric::PoolSpent(Pool::FreeDay), value);
    let counted = |value| Sample::count(Metric::EventsCounted(Event::GymSetLogged), value);
    read(&mut session, at(0, 4), vec![spent(5)]).await;
    read(&mut session, at(1, 1), vec![spent(10), counted(3)]).await;
    read(&mut session, at(1, 5), vec![counted(4)]).await;
    read(&mut session, at(1, 23), vec![spent(20)]).await;
    read(&mut session, at(2, 1), vec![spent(30)]).await;
    read(&mut session, at(37, 2), vec![spent(40)]).await;
    let kept = |days, daily, deleted| {
        Ok(Retained::Kept {
            days,
            daily,
            deleted,
        })
    };
    // At day 37 13:00 the cutoff is the start of day 2: days 0 and 1 have aged out, one a pass.
    let afternoon = Retention::at(UnixMillis(at(37, 13)));

    let passes = vec![
        session.retain(afternoon, || false).await,
        session.retain(afternoon, || true).await,
        session.retain(afternoon, || true).await,
        session.retain(afternoon, || true).await,
        // Half an hour into day 38, day 2 has aged out and day 37 has not settled.
        session
            .retain(Retention::at(UnixMillis(at(38, 0) + hour / 2)), || true)
            .await,
        session
            .retain(Retention::at(UnixMillis(at(38, 1))), || true)
            .await,
    ];
    let mut admin = database.admin().await;
    let daily: Vec<(i32, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT day - date '1970-01-01', metric, subject, value FROM daily_samples ORDER BY 1, 2",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let samples: Vec<i64> = sqlx::query_scalar("SELECT read_at_ms FROM samples ORDER BY 1")
        .fetch_all(&mut admin)
        .await
        .unwrap();
    session.close().await;
    admin.close().await.unwrap();

    assert_eq!(
        passes,
        [
            Ok(Retained::Dropped),
            kept(3, 4, 1),
            kept(0, 0, 4),
            kept(0, 0, 0),
            kept(0, 0, 1),
            kept(1, 1, 0),
        ]
    );
    let row = |day: i32, metric: &str, subject: &str, value: i64| {
        (
            first + day,
            metric.to_owned(),
            Some(subject.to_owned()),
            value,
        )
    };
    assert_eq!(
        daily,
        [
            row(0, "ai.pool.spent", "free_day", 5),
            row(1, "ai.pool.spent", "free_day", 20),
            row(1, "events.counted", "gym_set_logged", 7),
            row(2, "ai.pool.spent", "free_day", 30),
            row(37, "ai.pool.spent", "free_day", 40),
        ]
    );
    assert_eq!(samples, [at(37, 2)]);
    database.finish().await;
}

#[test]
fn a_url_that_does_not_parse_is_a_configuration_error() {
    assert_eq!(
        Store::new("not a url").err(),
        Some(StoreError::Configuration)
    );
}
