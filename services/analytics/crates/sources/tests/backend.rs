use analytics_domain::{
    Answer, Cause, ClosedDay, Counted, CountedDay, CursorMove, Day, EVENT_STEP_MAX, Event, EventId,
    EventStep, Feedback, Metric, Product, Sample, Sqlstate, TimeZone, UnixMillis,
};
use analytics_sources::{BackendSource, SetupFailure};
use sqlx::{Connection, PgConnection};
use std::fmt::{Debug, Display};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, MutexGuard};

static_assertions::assert_not_impl_any!(BackendSource: Debug, Display);
static_assertions::assert_not_impl_any!(TimeZone: Debug, Display);

// The reader's role, its password and its two sessions belong to the whole server, so one test at a time holds a backend.
static TURN: Mutex<()> = Mutex::const_new(());

// The accounts service's database for one test, built by its migrations, with windmill_analytics_reader
// provisioned on it as analytics-db's provision.sh provisions it, counting days in New York; dropped by `finish`.
struct Backend {
    name: String,
    url: String,
    source: String,
    reader: String,
    _turn: MutexGuard<'static, ()>,
}

impl Backend {
    async fn new() -> Self {
        let turn = TURN.lock().await;
        let source = std::env::var("ANALYTICS_TEST_DATABASE_URL")
            .expect("source tests need a disposable PostgreSQL in ANALYTICS_TEST_DATABASE_URL");
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("windmill_{}_{nanos}", std::process::id());
        let password = format!("{nanos:x}{:x}", std::process::id());
        let mut admin = PgConnection::connect(&source).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut admin)
            .await
            .unwrap();
        // The role as provision.sh signs it in.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DO $$ BEGIN IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'windmill_analytics_reader') \
             THEN CREATE ROLE windmill_analytics_reader; END IF; END $$; \
             ALTER ROLE windmill_analytics_reader WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION \
             NOBYPASSRLS PASSWORD '{password}'"
        )))
        .execute(&mut admin)
        .await
        .unwrap();
        admin.close().await.unwrap();
        let (base, _) = source.rsplit_once('/').unwrap();
        let url = format!("{base}/{name}");
        let (_, host) = base.split_once('@').unwrap();
        let backend = Self {
            reader: format!("postgresql://windmill_analytics_reader:{password}@{host}/{name}"),
            url,
            name,
            source,
            _turn: turn,
        };
        let migrations = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../accounts/migrations");
        let mut migrations: Vec<_> = std::fs::read_dir(migrations)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        migrations.sort();
        for migration in &migrations {
            let migrated = psql(&backend.url, &["-f", migration.to_str().unwrap()]);
            assert!(
                migrated.status.success(),
                "{} failed: {}",
                migration.display(),
                String::from_utf8_lossy(&migrated.stderr)
            );
        }
        let provisioned = provision(&backend.url);
        assert!(
            provisioned.status.success(),
            "reader.sql failed: {}",
            String::from_utf8_lossy(&provisioned.stderr)
        );
        backend
    }

    async fn admin(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    async fn run(&self, sql: &str) {
        let mut admin = self.admin().await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&mut admin)
            .await
            .unwrap();
        admin.close().await.unwrap();
    }

    // The instant `moment` names, as the backend's database reads it.
    async fn at(&self, moment: &str) -> UnixMillis {
        let mut admin = self.admin().await;
        let at = sqlx::query_scalar("SELECT (extract(epoch FROM $1::timestamptz) * 1000)::bigint")
            .bind(moment)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        admin.close().await.unwrap();
        UnixMillis(at)
    }

    fn source(&self) -> BackendSource {
        BackendSource::new(&self.reader, TimeZone::new("America/New_York".to_owned())).unwrap()
    }

    async fn finish(self) {
        let mut admin = PgConnection::connect(&self.source).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}

// A day closed in New York, which closes as the next begins there. Daylight time, four hours behind UTC, runs until 02:00
// on 2026-11-01: each day through 2026-10-31 closes at 04:00 UTC the next day, 2026-11-01 runs 25 hours, and each day from
// it closes at 05:00 UTC.
fn closed_in_new_york(day: i32) -> ClosedDay {
    let behind = if day < 20_758 { 4 } else { 5 };
    ClosedDay {
        day: Day(day),
        closes_at: UnixMillis((i64::from(day) + 1) * 86_400_000 + behind * 3_600_000),
    }
}

fn psql(url: &str, arguments: &[&str]) -> std::process::Output {
    Command::new("psql")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../.."))
        .args(["-XAq", "-v", "ON_ERROR_STOP=1"])
        .args(arguments)
        .arg(url)
        .output()
        .expect("source tests provision the reader with psql")
}

// reader.sql applied as provision.sh applies it: in one transaction, counting days in New York.
fn provision(url: &str) -> std::process::Output {
    psql(
        url,
        &[
            "-1",
            "-v",
            "VERBOSITY=terse",
            "-v",
            "zone=America/New_York",
            "-c",
            "set client_min_messages = warning",
            "-f",
            "deploy/analytics-db/reader.sql",
        ],
    )
}

// A closed day's counts: accounts created, accounts active in roadmap, journal and gym, periods started and refunded, and
// reports of roadmaps, of Coach's answers and other feedback.
fn closed(
    day: i32,
    created: i64,
    active: [i64; 3],
    started: i64,
    refunded: i64,
    feedback: [i64; 3],
) -> CountedDay {
    CountedDay::new(
        closed_in_new_york(day),
        created,
        |product| match product {
            Product::Roadmap => active[0],
            Product::Journal => active[1],
            Product::Gym => active[2],
        },
        started,
        refunded,
        |kept| match kept {
            Feedback::RoadmapReport => feedback[0],
            Feedback::CoachAnswer => feedback[1],
            Feedback::Other => feedback[2],
        },
    )
}

// A step's samples: each allowlisted name's count, 0 for every name not listed.
fn counted(counts: &[(Event, i64)]) -> Vec<Sample> {
    Event::ALL
        .iter()
        .map(|&event| {
            let count = counts
                .iter()
                .find(|(named, _)| *named == event)
                .map_or(0, |(_, count)| *count);
            Sample::count(Metric::EventsCounted(event), count)
        })
        .collect()
}

fn paying(count: i64) -> Vec<Sample> {
    vec![Sample::count(Metric::OnePaying, count)]
}

const ACCOUNTS: &str = "
    INSERT INTO users (id, email, created_at) VALUES
      ('00000000-0000-0000-0000-000000000001', 'one@example.invalid', '2026-12-01T04:59:59.999Z'),
      ('00000000-0000-0000-0000-000000000002', 'two@example.invalid', '2026-12-01T05:00:00Z'),
      ('00000000-0000-0000-0000-000000000003', 'three@example.invalid', '2026-12-02T04:59:59Z'),
      ('00000000-0000-0000-0000-000000000004', 'four@example.invalid', '2026-12-02T05:00:00Z'),
      ('00000000-0000-0000-0000-000000000005', 'five@example.invalid', '2026-12-03T05:00:00Z'),
      ('00000000-0000-0000-0000-000000000006', 'six@example.invalid', '2026-10-29T03:59:59Z'),
      ('00000000-0000-0000-0000-000000000007', 'seven@example.invalid', '2026-10-29T04:00:00Z');
    INSERT INTO account_entitlements (account_id, production_access_until, entitlement, seq) VALUES
      ('00000000-0000-0000-0000-000000000001', (extract(epoch from now() + interval '1 day') * 1000)::bigint, '{}', 1),
      ('00000000-0000-0000-0000-000000000002', (extract(epoch from now() + interval '1 hour') * 1000)::bigint, '{}', 2),
      ('00000000-0000-0000-0000-000000000003', null, '{}', 3),
      ('00000000-0000-0000-0000-000000000004', (extract(epoch from now() - interval '1 second') * 1000)::bigint, '{}', 4);
    INSERT INTO period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, refunded_at_ms,
                               statement_epoch, statement_seq) VALUES
      ('00000000-0000-0000-0000-000000000011', '00000000-0000-0000-0000-000000000001',
       (extract(epoch from timestamptz '2026-12-01T05:00:00Z') * 1000)::bigint,
       (extract(epoch from timestamptz '2026-12-31T05:00:00Z') * 1000)::bigint, 1, null, 'e', 1),
      ('00000000-0000-0000-0000-000000000012', '00000000-0000-0000-0000-000000000002',
       (extract(epoch from timestamptz '2026-12-02T04:00:00Z') * 1000)::bigint,
       (extract(epoch from timestamptz '2027-01-02T04:00:00Z') * 1000)::bigint, 2,
       (extract(epoch from timestamptz '2026-12-01T04:59:59.999Z') * 1000)::bigint, 'e', 2),
      ('00000000-0000-0000-0000-000000000013', '00000000-0000-0000-0000-000000000003',
       (extract(epoch from timestamptz '2026-12-01T04:59:59.999Z') * 1000)::bigint,
       (extract(epoch from timestamptz '2026-12-31T04:59:59.999Z') * 1000)::bigint, 3,
       (extract(epoch from timestamptz '2026-12-01T05:00:00Z') * 1000)::bigint, 'e', 3),
      ('00000000-0000-0000-0000-000000000014', '00000000-0000-0000-0000-000000000004',
       (extract(epoch from timestamptz '2026-12-02T05:00:00Z') * 1000)::bigint,
       (extract(epoch from timestamptz '2027-01-02T05:00:00Z') * 1000)::bigint, 4,
       (extract(epoch from timestamptz '2026-12-02T04:00:00Z') * 1000)::bigint, 'e', 4);
";

#[tokio::test]
async fn each_metric_is_counted_exactly_by_the_owners_day_and_events_only_past_the_cursor_the_service_holds()
 {
    let backend = Backend::new().await;
    backend.run(ACCOUNTS).await;
    // In New York, 2026-12-01 runs from 05:00 UTC to 05:00 UTC the next day.
    backend
        .run(
            "INSERT INTO events (id, ts, user_id, name) VALUES
              (1, '2026-12-01T04:30:00Z', '00000000-0000-0000-0000-000000000002', 'journal_talk_started'),
              (2, '2026-12-01T06:00:00Z', '00000000-0000-0000-0000-000000000001', 'birth'),
              (3, '2026-12-01T20:00:00Z', '00000000-0000-0000-0000-000000000001', 'roadmap_board_edit'),
              (4, '2026-12-01T21:00:00Z', '00000000-0000-0000-0000-000000000001', 'gym_set_logged'),
              (5, '2026-12-01T07:00:00Z', '00000000-0000-0000-0000-000000000002', 'journal_line_saved'),
              (6, '2026-12-01T08:00:00Z', '00000000-0000-0000-0000-000000000002', 'gym_screen_viewed'),
              (7, '2026-12-01T09:00:00Z', null, 'birth'),
              (8, '2026-12-01T10:00:00Z', '00000000-0000-0000-0000-000000000004', 'subscription_started'),
              (9, '2026-12-02T04:59:59Z', '00000000-0000-0000-0000-000000000003', 'gym_session_started'),
              (10, '2026-12-02T05:00:00Z', '00000000-0000-0000-0000-000000000003', 'gym_set_logged'),
              (11, '2026-12-03T06:00:00Z', '00000000-0000-0000-0000-000000000001', 'gym_set_logged')",
        )
        .await;
    backend
        .run(
            "INSERT INTO feedback (ts, message, context) VALUES
              ('2026-12-01T04:59:59.999Z', 'A test of a report', 'roadmap-report'),
              ('2026-12-01T05:00:00Z', 'A test of a report', 'roadmap-report'),
              ('2026-12-01T20:00:00Z', 'A test of a report', 'roadmap-report'),
              ('2026-12-01T21:00:00Z', 'A test of an answer', 'coach-answer'),
              ('2026-12-01T22:00:00Z', 'A test message', null),
              ('2026-12-01T23:00:00Z', 'A test message', '/t/t_0000000000000001'),
              ('2026-12-02T04:59:59.999Z', 'A test message', 'Roadmap-Report'),
              ('2026-12-02T05:00:00Z', 'A test of an answer', 'coach-answer')",
        )
        .await;
    let source = backend.source();
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    let window: Vec<Day> = (20_755..20_790).map(Day).collect();

    let first = source.read(noon, &Counted::default()).await;
    backend
        .run(
            "INSERT INTO events (id, ts, user_id, name) VALUES
              (12, '2026-12-03T11:00:00Z', '00000000-0000-0000-0000-000000000001', 'gym_set_logged'),
              (13, '2026-12-03T11:10:00Z', '00000000-0000-0000-0000-000000000002', 'gym_set_logged'),
              (14, '2026-12-03T11:20:00Z', '00000000-0000-0000-0000-000000000002', 'journal_line_saved'),
              (15, '2026-12-03T11:30:00Z', '00000000-0000-0000-0000-000000000003', 'birth'),
              (16, '2026-12-03T11:40:00Z', '00000000-0000-0000-0000-000000000003', 'gym_screen_viewed'),
              (17, '2026-12-03T11:58:59.999Z', '00000000-0000-0000-0000-000000000001', 'roadmap_coach_turn'),
              (18, '2026-12-03T11:59:00Z', '00000000-0000-0000-0000-000000000001', 'gym_ask_started')",
        )
        .await;
    let second = source
        .read(
            noon,
            &Counted {
                cursor: Some(EventId(11)),
                days: window.clone(),
            },
        )
        .await;
    let missed = source
        .read(
            backend.at("2026-12-03T12:01:00Z").await,
            &Counted {
                cursor: Some(EventId(17)),
                days: window
                    .iter()
                    .copied()
                    .filter(|day| ![Day(20_787), Day(20_788)].contains(day))
                    .collect(),
            },
        )
        .await;
    backend.finish().await;

    let november_30 = closed(20_787, 1, [0, 1, 0], 1, 1, [1, 0, 0]);
    let december_1 = closed(20_788, 2, [1, 1, 2], 2, 2, [2, 1, 3]);
    let mut days: Vec<CountedDay> = (20_755..20_790)
        .map(|day| closed(day, 0, [0, 0, 0], 0, 0, [0, 0, 0]))
        .collect();
    days[0] = closed(20_755, 1, [0, 0, 0], 0, 0, [0, 0, 0]);
    days[32] = november_30.clone();
    days[33] = december_1.clone();
    days[34] = closed(20_789, 1, [0, 0, 1], 1, 0, [0, 1, 0]);
    assert_eq!(
        first,
        Ok(Answer {
            samples: paying(2),
            days,
            events: Some(EventStep {
                cursor: CursorMove::Place { at: EventId(11) },
                samples: vec![]
            }),
            ..Answer::default()
        })
    );
    assert_eq!(
        second,
        Ok(Answer {
            samples: paying(2),
            events: Some(EventStep {
                cursor: CursorMove::Count {
                    from: EventId(11),
                    through: EventId(17)
                },
                samples: counted(&[
                    (Event::GymSetLogged, 2),
                    (Event::JournalLineSaved, 1),
                    (Event::Birth, 1),
                    (Event::RoadmapCoachTurn, 1),
                ]),
            }),
            ..Answer::default()
        })
    );
    assert_eq!(
        missed,
        Ok(Answer {
            samples: paying(2),
            days: vec![november_30, december_1],
            events: Some(EventStep {
                cursor: CursorMove::Count {
                    from: EventId(17),
                    through: EventId(18)
                },
                samples: counted(&[(Event::GymAskStarted, 1)]),
            }),
            ..Answer::default()
        })
    );
}

#[tokio::test]
async fn a_day_closes_as_the_next_begins_in_the_owners_zone_ahead_of_utc_and_when_its_clocks_go_forward()
 {
    let backend = Backend::new().await;
    let ahead = BackendSource::new(
        &backend.reader,
        TimeZone::new("Pacific/Auckland".to_owned()),
    )
    .unwrap();
    // 2026-10-10 at 18:00 UTC is 07:00 on 2026-10-11 in Auckland, so 2026-10-10 closed there seven hours before.
    let early = ahead
        .read(
            backend.at("2026-10-10T18:00:00Z").await,
            &Counted::default(),
        )
        .await;
    let behind = backend
        .source()
        .read(
            backend.at("2026-12-03T12:00:00Z").await,
            &Counted::default(),
        )
        .await;
    backend.finish().await;

    let closes = |answer: Result<Answer, Cause>| -> Vec<ClosedDay> {
        answer
            .unwrap()
            .days
            .iter()
            .map(|counted| counted.closed)
            .collect()
    };
    // Auckland is twelve hours ahead of UTC until 02:00 on 2026-09-27, when its clocks go forward to thirteen: each day
    // through 2026-09-26 closes at 12:00 UTC on its own date, 2026-09-27 runs 23 hours, and each day from it closes at
    // 11:00 UTC.
    let auckland: Vec<ClosedDay> = (20_702..20_737)
        .map(|day| {
            let ahead = if day < 20_723 { 12 } else { 13 };
            ClosedDay {
                day: Day(day),
                closes_at: UnixMillis((i64::from(day) + 1) * 86_400_000 - ahead * 3_600_000),
            }
        })
        .collect();
    assert_eq!(closes(early), auckland);
    assert_eq!(
        closes(behind),
        (20_755..20_790).map(closed_in_new_york).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_person_active_at_several_readings_of_a_day_is_counted_once_and_only_once_the_day_has_settled()
 {
    let backend = Backend::new().await;
    backend
        .run(
            "INSERT INTO events (id, ts, user_id, name) VALUES
              (1, '2026-12-01T10:00:00Z', '00000000-0000-0000-0000-000000000001', 'gym_set_logged'),
              (2, '2026-12-01T15:00:00Z', '00000000-0000-0000-0000-000000000001', 'gym_session_started'),
              (3, '2026-12-01T20:00:00Z', '00000000-0000-0000-0000-000000000001', 'gym_set_logged')",
        )
        .await;
    let source = backend.source();
    let before = Counted {
        cursor: None,
        days: (20_700..20_788).map(Day).collect(),
    };

    let mut readings = Vec::new();
    // 2026-12-01 closes in New York at 05:00 UTC on 2026-12-02, and settles six hours later.
    for moment in [
        "2026-12-01T15:00:00Z",
        "2026-12-01T21:00:00Z",
        "2026-12-02T06:00:00Z",
        "2026-12-02T10:59:59.999Z",
        "2026-12-02T11:00:00Z",
    ] {
        readings.push(source.read(backend.at(moment).await, &before).await);
    }
    backend.finish().await;

    let answer = |to: i64, days: Vec<CountedDay>| {
        Ok(Answer {
            samples: paying(0),
            days,
            events: Some(EventStep {
                cursor: CursorMove::Place { at: EventId(to) },
                samples: vec![],
            }),
            ..Answer::default()
        })
    };
    assert_eq!(
        readings,
        [
            answer(1, vec![]),
            answer(3, vec![]),
            answer(3, vec![]),
            answer(3, vec![]),
            answer(3, vec![closed(20_788, 0, [0, 0, 1], 0, 0, [0, 0, 0])]),
        ]
    );
}

#[tokio::test]
async fn an_event_committed_after_a_later_one_is_counted_once_when_its_commit_falls_within_the_cursor_lag()
 {
    let backend = Backend::new().await;
    let source = backend.source();
    let mut admin = backend.admin().await;
    let today: i32 = sqlx::query_scalar(
        "SELECT (now() AT TIME ZONE 'America/New_York')::date - date '1970-01-01'",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let counted_through = |cursor: i64| Counted {
        cursor: Some(EventId(cursor)),
        days: (today - 40..today + 2).map(Day).collect(),
    };
    let now = || {
        UnixMillis(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64,
        )
    };
    let later = |minutes: i64| UnixMillis(now().0 + minutes * 60_000);
    let insert = "INSERT INTO events (user_id, name) \
                  VALUES ('00000000-0000-0000-0000-000000000001', 'gym_set_logged') RETURNING id";
    let mut early = backend.admin().await;
    let step = |answer: Result<Answer, Cause>| answer.unwrap().events.unwrap();
    let through = |step: &EventStep| match step.cursor {
        CursorMove::Count { through, .. } => through.0,
        _ => panic!("a step from a cursor counts"),
    };

    // The earlier transaction takes its id and its time first and commits after a later one, within the lag.
    let mut open = early.begin().await.unwrap();
    let first: i64 = sqlx::query_scalar(insert)
        .fetch_one(&mut *open)
        .await
        .unwrap();
    let second: i64 = sqlx::query_scalar(insert)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let within = step(source.read(now(), &counted_through(0)).await);
    open.commit().await.unwrap();
    let passed = step(
        source
            .read(later(3), &counted_through(through(&within)))
            .await,
    );
    let after = step(
        source
            .read(later(6), &counted_through(through(&passed)))
            .await,
    );
    // One left open past the lag, as no client's single insert is, is passed by the cursor before it commits.
    let mut open = early.begin().await.unwrap();
    let third: i64 = sqlx::query_scalar(insert)
        .fetch_one(&mut *open)
        .await
        .unwrap();
    let fourth: i64 = sqlx::query_scalar(insert)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let outlived = step(
        source
            .read(later(9), &counted_through(through(&after)))
            .await,
    );
    open.commit().await.unwrap();
    let never = step(
        source
            .read(later(12), &counted_through(through(&outlived)))
            .await,
    );
    early.close().await.unwrap();
    admin.close().await.unwrap();
    backend.finish().await;

    assert_eq!((second, third, fourth), (first + 1, first + 2, first + 3));
    let step = |from: i64, through: i64, samples: Vec<Sample>| EventStep {
        cursor: CursorMove::Count {
            from: EventId(from),
            through: EventId(through),
        },
        samples,
    };
    assert_eq!(
        [within, passed, after, outlived, never],
        [
            step(0, 0, counted(&[])),
            step(0, second, counted(&[(Event::GymSetLogged, 2)])),
            step(second, second, counted(&[])),
            step(second, fourth, counted(&[(Event::GymSetLogged, 1)])),
            step(fourth, fourth, counted(&[])),
        ]
    );
}

#[tokio::test]
async fn a_backlog_past_event_step_max_ids_drains_over_readings_each_counting_at_most_event_step_max_ids()
 {
    let backend = Backend::new().await;
    // Ids 1 to 200,005, an hour before the readings: every third a set logged, a birth, and a name the allowlist leaves
    // out.
    backend
        .run(&format!(
            "INSERT INTO events (id, ts, user_id, name) SELECT n, '2026-12-03T11:00:00Z', \
             '00000000-0000-0000-0000-000000000001', \
             (ARRAY['gym_set_logged', 'birth', 'gym_screen_viewed'])[n % 3 + 1] \
             FROM generate_series(1, {}) AS n",
            2 * EVENT_STEP_MAX + 5
        ))
        .await;
    let source = backend.source();
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    let mut steps = Vec::new();
    let mut cursor = 0;
    for _ in 0..4 {
        let counted = Counted {
            cursor: Some(EventId(cursor)),
            days: (20_700..20_800).map(Day).collect(),
        };
        let step = source.read(noon, &counted).await.unwrap().events.unwrap();
        if let CursorMove::Count { through, .. } = step.cursor {
            cursor = through.0;
        }
        steps.push(step);
    }
    backend.finish().await;

    let step = |from: i64, through: i64, logged: i64, births: i64| EventStep {
        cursor: CursorMove::Count {
            from: EventId(from),
            through: EventId(through),
        },
        samples: counted(&[(Event::GymSetLogged, logged), (Event::Birth, births)]),
    };
    assert_eq!(
        steps,
        [
            step(0, 100_000, 33_333, 33_334),
            step(100_000, 200_000, 33_333, 33_333),
            step(200_000, 200_005, 2, 2),
            step(200_005, 200_005, 0, 0),
        ]
    );
}

#[tokio::test]
async fn a_backend_restored_to_a_dump_behind_the_cursor_has_the_cursor_placed_again_and_counts_nothing()
 {
    let backend = Backend::new().await;
    backend
        .run(
            "INSERT INTO events (ts, user_id, name, server_key) SELECT '2026-12-03T11:00:00Z', \
             '00000000-0000-0000-0000-000000000001', 'gym_set_logged', NULL FROM generate_series(1, 10); \
             INSERT INTO events (ts, user_id, name, server_key) VALUES \
              ('2026-12-03T11:00:00Z', '00000000-0000-0000-0000-000000000001', 'birth', 'k1'), \
              ('2026-12-03T11:00:00Z', '00000000-0000-0000-0000-000000000001', 'birth', 'k2')",
        )
        .await;
    let source = backend.source();
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    let read = |cursor: i64| {
        let source = &source;
        async move {
            let counted = Counted {
                cursor: Some(EventId(cursor)),
                days: (20_700..20_800).map(Day).collect(),
            };
            source.read(noon, &counted).await.unwrap().events.unwrap()
        }
    };
    // A cursor at 11 or 12 stands past every client's event, as no cursor does but after a restore: the server's own
    // events are not counted as the backend's.
    let steps = [read(10).await, read(11).await, read(12).await];
    backend.finish().await;

    let restored = |from: i64| EventStep {
        cursor: CursorMove::Restore {
            from: EventId(from),
            at: EventId(10),
        },
        samples: vec![],
    };
    assert_eq!(
        steps,
        [
            EventStep {
                cursor: CursorMove::Count {
                    from: EventId(10),
                    through: EventId(10)
                },
                samples: counted(&[]),
            },
            restored(11),
            restored(12),
        ]
    );
}

// The server records its own events, some late in a transaction begun minutes before, which takes their time from that
// start: the cursor passes them by, so it never passes a client's event still committing.
#[tokio::test]
async fn the_cursor_moves_by_the_clients_events_alone_so_a_server_event_timed_minutes_back_never_carries_it_past_one()
 {
    let backend = Backend::new().await;
    backend
        .run(
            "INSERT INTO events (id, ts, user_id, name) VALUES \
             (1, now() - interval '10 minutes', '00000000-0000-0000-0000-000000000001', 'gym_set_logged'); \
             SELECT setval('events_id_seq', 1)",
        )
        .await;
    let source = backend.source();
    let now = || {
        UnixMillis(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64,
        )
    };
    let from = |cursor: i64| Counted {
        cursor: Some(EventId(cursor)),
        days: Vec::new(),
    };
    let mut client = backend.admin().await;
    let mut committing = client.begin().await.unwrap();
    let logged: i64 = sqlx::query_scalar(
        "INSERT INTO events (user_id, name) VALUES ('00000000-0000-0000-0000-000000000001', 'gym_set_logged') \
         RETURNING id",
    )
    .fetch_one(&mut *committing)
    .await
    .unwrap();
    backend
        .run(
            "INSERT INTO events (ts, user_id, name, server_key) VALUES \
             (now() - interval '3 minutes', '00000000-0000-0000-0000-000000000001', 'birth', 'k1')",
        )
        .await;
    let during = source.read(now(), &from(1)).await.unwrap().events.unwrap();
    committing.commit().await.unwrap();
    client.close().await.unwrap();
    let later = UnixMillis(now().0 + 3 * 60_000);
    let after = source.read(later, &from(1)).await.unwrap().events.unwrap();
    backend.finish().await;

    assert_eq!(logged, 2);
    assert_eq!(
        [during, after],
        [
            EventStep {
                cursor: CursorMove::Count {
                    from: EventId(1),
                    through: EventId(1)
                },
                samples: counted(&[]),
            },
            EventStep {
                cursor: CursorMove::Count {
                    from: EventId(1),
                    through: EventId(2)
                },
                samples: counted(&[(Event::GymSetLogged, 1)]),
            },
        ]
    );
}

#[tokio::test]
async fn a_function_that_reads_a_column_a_migration_renamed_or_dropped_fails_the_reading_with_its_sqlstate()
 {
    let backend = Backend::new().await;
    let source = backend.source();
    let noon = backend.at("2026-12-03T12:00:00Z").await;

    backend
        .run("ALTER TABLE events RENAME COLUMN name TO name_renamed")
        .await;
    let renamed = source.read(noon, &Counted::default()).await;
    backend
        .run("ALTER TABLE events RENAME COLUMN name_renamed TO name")
        .await;
    let back = source.read(noon, &Counted::default()).await;
    backend.run("ALTER TABLE events DROP COLUMN name").await;
    let dropped = source.read(noon, &Counted::default()).await;
    backend
        .run("ALTER TABLE events ADD COLUMN name text NOT NULL DEFAULT ''")
        .await;
    // A column made anew carries none of the grants the dropped one had.
    let ungranted = source.read(noon, &Counted::default()).await;
    backend.finish().await;

    let code = |text| Err(Cause::Sqlstate(Sqlstate::parse(text).unwrap()));
    assert_eq!(
        (renamed, dropped, ungranted),
        (code("42703"), code("42703"), code("42501"))
    );
    assert_eq!(back.map(|answer| answer.days.len()), Ok(35));
}

#[tokio::test]
async fn a_reading_kept_waiting_on_a_lock_or_whose_session_the_server_ends_fails_with_a_closed_cause()
 {
    let backend = Backend::new().await;
    let source = backend.source();
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    let mut holder = backend.admin().await;
    let mut admin = backend.admin().await;
    let lock = "LOCK TABLE account_entitlements IN ACCESS EXCLUSIVE MODE";

    let mut held = holder.begin().await.unwrap();
    sqlx::query(lock).execute(&mut *held).await.unwrap();
    let waited = source.read(noon, &Counted::default()).await;
    let never = Counted::default();
    let (ended, terminated) = tokio::join!(source.read(noon, &never), async {
        let started = Instant::now();
        loop {
            let waiting: Option<i32> = sqlx::query_scalar(
                "SELECT pid FROM pg_stat_activity WHERE usename = 'windmill_analytics_reader' \
                 AND application_name = 'analytics' AND wait_event_type = 'Lock'",
            )
            .fetch_optional(&mut admin)
            .await
            .unwrap();
            if let Some(pid) = waiting {
                return sqlx::query_scalar::<_, bool>("SELECT pg_terminate_backend($1)")
                    .bind(pid)
                    .fetch_one(&mut admin)
                    .await
                    .unwrap();
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the reader never waited on the lock"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    held.rollback().await.unwrap();
    let freed = source.read(noon, &Counted::default()).await;
    holder.close().await.unwrap();
    admin.close().await.unwrap();
    backend.finish().await;

    let code = |text| Cause::Sqlstate(Sqlstate::parse(text).unwrap());
    assert_eq!(
        (waited, terminated, ended),
        (Err(code("55P03")), true, Err(code("57P01")))
    );
    assert_eq!(freed.map(|answer| answer.samples), Ok(paying(0)));
}

#[tokio::test]
async fn a_call_the_readers_statement_timeout_cancels_fails_the_reading_as_timeout() {
    let backend = Backend::new().await;
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    backend
        .run(
            "INSERT INTO events (ts, user_id, name) SELECT '2026-12-02T12:00:00Z', gen_random_uuid(), 'birth' \
             FROM generate_series(1, 300000)",
        )
        .await;
    // The reader's next session starts under a timeout no day's count ends within; provisioning sets it back to 5 s.
    backend
        .run("ALTER ROLE windmill_analytics_reader SET statement_timeout = '5ms'")
        .await;
    let cancelled = backend.source().read(noon, &Counted::default()).await;
    backend
        .run("ALTER ROLE windmill_analytics_reader SET statement_timeout = '5s'")
        .await;
    backend.finish().await;

    assert_eq!(cancelled, Err(Cause::Timeout));
}

#[tokio::test]
async fn a_reader_refused_unreachable_out_of_sessions_or_in_a_zone_postgres_does_not_know_fails_with_a_closed_cause()
 {
    let backend = Backend::new().await;
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    let (credentials, place) = backend.reader.rsplit_once('@').unwrap();
    let (server, _) = place.split_once('/').unwrap();
    let zone = |name: &str| TimeZone::new(name.to_owned());
    let read = |url: &str, time_zone: &str| {
        let source = BackendSource::new(url, zone(time_zone)).unwrap();
        async move { source.read(noon, &Counted::default()).await }
    };

    let refused = read(
        &format!("postgresql://windmill_analytics_reader:not-its-password@{place}"),
        "America/New_York",
    )
    .await;
    let unreachable = read(
        "postgresql://windmill_analytics_reader:password@127.0.0.1:18539/windmill",
        "America/New_York",
    )
    .await;
    let elsewhere = read(
        &format!("{credentials}@{server}/no_such_database"),
        "America/New_York",
    )
    .await;
    let unknown = read(&backend.reader, "Atlantis/Nowhere").await;
    let mut sessions = Vec::new();
    for _ in 0..2 {
        sessions.push(PgConnection::connect(&backend.reader).await.unwrap());
    }
    let crowded = read(&backend.reader, "America/New_York").await;
    for session in sessions {
        session.close().await.unwrap();
    }
    let malformed = BackendSource::new("not a database address", zone("America/New_York")).err();
    backend.finish().await;

    let causes = [refused, unreachable, elsewhere, unknown, crowded]
        .map(|read| read.unwrap_err().to_string());
    assert_eq!(causes, ["28P01", "connect", "3D000", "22023", "53300"]);
    assert_eq!(malformed, Some(SetupFailure::Url));
}

#[tokio::test]
async fn readings_run_whole_while_the_reader_is_provisioned_again_beside_them() {
    let backend = Backend::new().await;
    let noon = backend.at("2026-12-03T12:00:00Z").await;
    let url = backend.url.clone();
    let provisioning = tokio::task::spawn_blocking(move || {
        (0..600)
            .map(|_| provision(&url).status.success())
            .collect::<Vec<bool>>()
    });
    let finished = std::sync::atomic::AtomicBool::new(false);
    // Each of the reader's two sessions reads every day back, some 200 calls a reading, until provisioning ends.
    let reading = |source: BackendSource| {
        let finished = &finished;
        async move {
            let mut failed: Vec<String> = Vec::new();
            while !finished.load(std::sync::atomic::Ordering::Relaxed) {
                if let Err(cause) = source.read(noon, &Counted::default()).await {
                    failed.push(cause.to_string());
                }
            }
            failed
        }
    };
    let provisioned = async {
        let provisioned = provisioning.await.unwrap();
        finished.store(true, std::sync::atomic::Ordering::Relaxed);
        provisioned
    };
    let (provisioned, one, two) = tokio::join!(
        provisioned,
        reading(backend.source()),
        reading(backend.source())
    );
    backend.finish().await;

    assert_eq!(provisioned, vec![true; 600]);
    assert_eq!([one, two], [Vec::<String>::new(), Vec::new()]);
}
