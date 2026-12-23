mod support;

use analytics_domain::{
    Alert, Backoff, Facts, Firing, Metric, Provider, RuleId, Rules, Severity, UNSENT_AFTER,
    UnixMillis,
};
use analytics_service::cycle::{Health, Liveness};
use analytics_service::database::{Fenced, Holding, Lease, Term};
use analytics_service::{Pace, Service, database, telemetry};
use analytics_storage::{Batch, LockAttempt, Store, StoreError};
use sentry::protocol::{EnvelopeItem, MonitorCheckIn, MonitorCheckInStatus};
use sentry::test::TestTransport;
use sentry::{ClientOptions, Envelope, Hub};
use sqlx::{Connection, PgConnection};
use std::sync::Arc;
use std::time::Duration;
use support::{Database, Lines, execute, sqlx_migration_lock, steps, unique, until};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;

#[tokio::test]
async fn after_its_lock_session_ends_the_holder_stops_checking_in_and_takes_the_lock_again_when_the_database_returns()
 {
    let database = Database::new().await;
    let lines = Lines::default();
    let writer = lines.clone();
    let _logs = tracing::subscriber::set_default(
        tracing_subscriber::registry()
            .with(filter_fn(|metadata| {
                telemetry::is_service_target(metadata.target())
            }))
            .with(telemetry::json_lines(move || writer.clone())),
    );
    let transport = TestTransport::new();
    let mut options = ClientOptions::new();
    options.dsn = Some("https://public@sentry.invalid/1".parse().unwrap());
    options.environment = Some("test".into());
    options.transport = Some(Arc::new(transport.clone()));
    Hub::current().bind_client(Some(Arc::new(options.into())));
    let holding = |count: usize| {
        let lines = lines.clone();
        move || {
            lines
                .parsed()
                .iter()
                .filter(|line| line["operation"] == "lock.held")
                .count()
                == count
        }
    };
    let pace = Pace {
        cycle: Duration::from_millis(100),
        probe: Duration::from_millis(50),
        retry: Duration::from_millis(100),
        statement: Duration::from_secs(1),
        migration: Duration::from_secs(5),
        read_ai: Duration::from_millis(100),
        read_backend: Duration::from_millis(100),
        retain_every: Duration::from_secs(3600),
        retain_within: Duration::from_secs(5),
        backoff: Backoff::DELIVERY,
        unsent_after: UNSENT_AFTER,
    };
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: None,
            backend: None,
            rules: Rules::default(),
            sink: None,
            report: None,
            pace,
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );

    let mut envelopes = Vec::new();
    until("the lock is held", Duration::from_secs(10), holding(1)).await;
    until("a check-in arrives", Duration::from_secs(10), || {
        envelopes.extend(transport.fetch_and_clear_envelopes());
        !check_ins(&envelopes).is_empty()
    })
    .await;
    let before = check_ins(&envelopes);
    let mut admin = database.admin().await;
    execute(
        &mut admin,
        format!("ALTER DATABASE {} ALLOW_CONNECTIONS false", database.name),
    )
    .await;
    execute(
        &mut admin,
        format!(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '{}'",
            database.name
        ),
    )
    .await;
    until("the lock is lost", Duration::from_secs(10), || {
        lines.text().contains("\"lock.lost\"")
    })
    .await;
    envelopes.extend(transport.fetch_and_clear_envelopes());
    let lost = envelopes.len();
    until("a connection is refused", Duration::from_secs(10), || {
        lines.text().contains("\"store.connect\"")
    })
    .await;
    tokio::time::sleep(pace.cycle * 5).await;
    envelopes.extend(transport.fetch_and_clear_envelopes());
    let during = check_ins(&envelopes[lost..]);
    let returned = envelopes.len();
    execute(
        &mut admin,
        format!("ALTER DATABASE {} ALLOW_CONNECTIONS true", database.name),
    )
    .await;
    until(
        "the lock is held again",
        Duration::from_secs(10),
        holding(2),
    )
    .await;
    until("a check-in arrives again", Duration::from_secs(10), || {
        envelopes.extend(transport.fetch_and_clear_envelopes());
        !check_ins(&envelopes[returned..]).is_empty()
    })
    .await;
    stop.cancel();
    let ended = service.await.unwrap();

    let reports: Vec<(String, String)> = envelopes
        .iter()
        .filter_map(|envelope| envelope.event())
        .map(|event| (event.tags["operation"].clone(), event.tags["cause"].clone()))
        .collect();
    let first = &before[0];
    assert_eq!(ended, Ok(()));
    assert_eq!(
        steps(&lines.parsed()),
        [
            ("store.migrate".to_owned(), None),
            ("lock.held".to_owned(), None),
            ("lock.lost".to_owned(), None),
            ("store.lock".to_owned(), Some("57P01".to_owned())),
            ("store.connect".to_owned(), Some("55000".to_owned())),
            ("lock.held".to_owned(), None),
        ]
    );
    assert_eq!(
        (
            first.monitor_slug.as_str(),
            &first.status,
            first.environment.as_deref()
        ),
        ("analytics-cycle", &MonitorCheckInStatus::Ok, Some("test"))
    );
    assert_eq!(during.len(), 0);
    assert_eq!(
        reports,
        [
            ("store.lock".to_owned(), "57P01".to_owned()),
            ("store.connect".to_owned(), "55000".to_owned()),
        ]
    );
    std::fs::remove_file(health).unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_migration_that_outlasts_its_deadline_is_logged_as_a_timeout_each_time_reported_once_and_tried_until_it_applies()
 {
    let database = Database::new().await;
    let lines = Lines::default();
    let writer = lines.clone();
    let _logs = tracing::subscriber::set_default(
        tracing_subscriber::registry()
            .with(filter_fn(|metadata| {
                telemetry::is_service_target(metadata.target())
            }))
            .with(telemetry::json_lines(move || writer.clone())),
    );
    let transport = TestTransport::new();
    let mut options = ClientOptions::new();
    options.dsn = Some("https://public@sentry.invalid/1".parse().unwrap());
    options.environment = Some("test".into());
    options.transport = Some(Arc::new(transport.clone()));
    Hub::current().bind_client(Some(Arc::new(options.into())));
    let mut migrating = PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(sqlx_migration_lock(&database.name))
        .execute(&mut migrating)
        .await
        .unwrap();
    let pace = Pace {
        cycle: Duration::from_millis(100),
        probe: Duration::from_millis(50),
        retry: Duration::from_millis(100),
        statement: Duration::from_secs(1),
        migration: Duration::from_millis(300),
        read_ai: Duration::from_millis(100),
        read_backend: Duration::from_millis(100),
        retain_every: Duration::from_secs(3600),
        retain_within: Duration::from_secs(5),
        backoff: Backoff::DELIVERY,
        unsent_after: UNSENT_AFTER,
    };
    let store = Store::new(&database.url).unwrap();
    let migrated =
        tokio::spawn(
            async move { database::migrate(&store, pace, &CancellationToken::new()).await },
        );

    until(
        "the migration times out twice",
        Duration::from_secs(10),
        || lines.text().matches("\"cause\":\"timeout\"").count() >= 2,
    )
    .await;
    migrating.close().await.unwrap();
    let applied = tokio::time::timeout(Duration::from_secs(10), migrated)
        .await
        .unwrap()
        .unwrap();

    let reports: Vec<(String, String)> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(|envelope| envelope.event())
        .map(|event| (event.tags["operation"].clone(), event.tags["cause"].clone()))
        .collect();
    assert!(applied);
    assert_eq!(
        steps(&lines.parsed()),
        [
            ("store.migrate".to_owned(), Some("timeout".to_owned())),
            ("store.migrate".to_owned(), None),
        ]
    );
    assert_eq!(
        reports,
        [("store.migrate".to_owned(), "timeout".to_owned())]
    );
    database.finish().await;
}

fn check_ins(envelopes: &[Envelope]) -> Vec<MonitorCheckIn> {
    envelopes
        .iter()
        .flat_map(Envelope::items)
        .filter_map(|item| match item {
            EnvelopeItem::MonitorCheckIn(check_in) => Some(check_in.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_term_a_loss_ended_never_holds_again_even_once_the_lock_is_taken_anew() {
    let lease = Lease::default();
    let holding = lease.holding();
    let waiting = holding.term();
    lease.hold();
    let first = holding.term().unwrap();
    lease.hold();
    let proven_again = holding.holds(first);
    lease.lose();
    let lost = (holding.term(), holding.holds(first));
    lease.hold();
    let second = holding.term().unwrap();

    assert_eq!(
        (
            waiting,
            proven_again,
            lost,
            holding.holds(first),
            holding.holds(second),
            first == second
        ),
        (None, true, (None, false), false, true, false)
    );
}

#[tokio::test]
async fn work_fenced_to_a_term_a_loss_ended_is_dropped_unrun_even_on_the_session_of_the_lock_taken_anew()
 {
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    let LockAttempt::Held(lock) = session.try_lock().await.unwrap() else {
        panic!("the lock is free");
    };
    let lease = Lease::default();
    let holding = lease.holding();
    let ran = std::cell::Cell::new(Vec::new());
    let work = |name: &'static str| {
        let ran = &ran;
        async move |lock: &mut analytics_storage::Lock| {
            let open = lock.open_alerts().await?;
            ran.set([ran.take(), vec![name]].concat());
            Ok(open.stored.len())
        }
    };
    lease.keep(lock).await;
    lease.hold();
    let first = holding.term().unwrap();
    let held = holding
        .fenced(first, Duration::from_secs(2), work("first"))
        .await;
    lease.lose();
    lease.hold();
    let second = holding.term().unwrap();
    let ended = holding
        .fenced(first, Duration::from_secs(2), work("ended"))
        .await;
    let anew = holding
        .fenced(second, Duration::from_secs(2), work("second"))
        .await;
    lease.lose();
    lease.release().await;
    let released = holding
        .fenced(second, Duration::from_secs(2), work("released"))
        .await;

    assert_eq!(
        (held, ended, anew, released, ran.take()),
        (
            Fenced::Done(0),
            Fenced::Dropped,
            Fenced::Done(0),
            Fenced::Dropped,
            vec!["first", "second"]
        )
    );
    database.finish().await;
}

fn fuse(provider: Provider) -> Alert {
    Alert::open(
        RuleId::new("ai.fuse.open").unwrap(),
        Metric::FusePaused(provider),
        Firing::new(Severity::Critical, Facts::Flag, UnixMillis(1_000)),
        UnixMillis(1_000),
    )
}

// Waits on `holding` for a term other than `term`, for at most ten seconds; that term, or none.
async fn taken_after(holding: &Holding, term: Term) -> Option<Term> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            holding.taken().await;
            match holding.term() {
                Some(next) if next != term => return next,
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    })
    .await
    .ok()
}

// The lock's session cut off mid-statement, and then mid-BEGIN behind the statement left on it: neither session state
// is known, so the term ends at once, the session is never used again, and the lock is taken anew on a clean one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fenced_work_cut_off_ends_its_term_and_its_session_and_the_lock_is_taken_anew_on_a_clean_one()
 {
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    let pace = Pace {
        probe: Duration::from_millis(100),
        retry: Duration::from_millis(100),
        ..Pace::PRODUCTION
    };
    let liveness = Arc::new(Liveness::default());
    let lease = Lease::default();
    let holding = lease.holding();
    let stop = CancellationToken::new();
    let lock_loop = tokio::spawn(database::hold_lock(
        store.clone(),
        pace,
        lease,
        liveness.register("lock", Duration::from_secs(60)),
        stop.clone(),
    ));
    holding.taken().await;
    let first = holding.term().unwrap();
    let open = async |term, provider| {
        holding
            .fenced(term, Duration::from_millis(300), async |lock| {
                let mut batch = Batch::default();
                batch.open(fuse(provider));
                lock.commit(batch).await
            })
            .await
    };
    // A statement held on a lock: the alerts table, locked by another session until it commits.
    let mut admin = PgConnection::connect(&database.url).await.unwrap();
    execute(
        &mut admin,
        "BEGIN; LOCK TABLE alerts IN ACCESS EXCLUSIVE MODE".to_owned(),
    )
    .await;
    let cut = open(first, Provider::Anthropic).await;
    let after_cut = holding.term();
    let behind = open(first, Provider::OpenAi).await;
    execute(&mut admin, "COMMIT".to_owned()).await;
    let second = taken_after(&holding, first).await;
    let anew = match second {
        Some(second) => open(second, Provider::OpenAi).await,
        None => Fenced::Dropped,
    };
    // Once the cut session's server end is gone, the service holds one session, idle outside any transaction.
    let started = std::time::Instant::now();
    let states = loop {
        let states: Vec<String> = sqlx::query_scalar(
            "SELECT state FROM pg_stat_activity WHERE datname = current_database() AND application_name = 'analytics'",
        )
        .fetch_all(&mut admin)
        .await
        .unwrap();
        if states == ["idle"] || started.elapsed() > Duration::from_secs(5) {
            break states;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let alerts: Vec<String> = sqlx::query_scalar("SELECT subject FROM alerts")
        .fetch_all(&mut admin)
        .await
        .unwrap();
    stop.cancel();
    lock_loop.await.unwrap();
    admin.close().await.unwrap();

    assert_eq!(
        (cut, after_cut, behind),
        (Fenced::Unknown(StoreError::Timeout), None, Fenced::Dropped)
    );
    assert!(second.is_some_and(|second| second != first));
    assert!(matches!(anew, Fenced::Done(_)), "{anew:?}");
    assert_eq!(states, ["idle"]);
    assert_eq!(alerts, ["openai"]);
    database.finish().await;
}

// A beat queues behind the fenced work of every loop that fences, each taking nearly its whole deadline; the lock loop's
// bound counts them all, so it never stalls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_beat_behind_the_fenced_work_of_every_loop_stays_within_the_lock_loops_bound() {
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(30)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    let mut admin = PgConnection::connect(&database.url).await.unwrap();
    // A write that takes 1.8 s, under the 2 s it is given: a slow disk or a busy server.
    execute(
        &mut admin,
        "CREATE FUNCTION slow() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(1.8); RETURN NEW; END $$; \
         CREATE TRIGGER slow BEFORE UPDATE ON alerts FOR EACH ROW EXECUTE FUNCTION slow();"
            .to_owned(),
    )
    .await;
    admin.close().await.unwrap();
    let pace = Pace::PRODUCTION;
    // The AI's evaluation, the poller and the sender.
    let fencing = 3;
    let liveness = Arc::new(Liveness::default());
    let progress = liveness.register("lock", pace.probe + database::fenced_within(pace, fencing));
    let lease = Lease::default();
    let holding = lease.holding();
    let stop = CancellationToken::new();
    let lock_loop = tokio::spawn(database::hold_lock(
        store.clone(),
        pace,
        lease,
        progress,
        stop.clone(),
    ));
    holding.taken().await;
    let proven = std::time::Instant::now();
    let term = holding.term().unwrap();
    let opened = holding
        .fenced(term, pace.statement, async |lock| {
            let mut batch = Batch::default();
            batch.open(fuse(Provider::OpenAi));
            lock.commit(batch).await
        })
        .await;
    let Fenced::Done(ids) = opened else {
        panic!("{opened:?}")
    };
    // Just before the next beat, each loop queues one fenced write.
    tokio::time::sleep_until((proven + Duration::from_millis(4_500)).into()).await;
    let mut writes = Vec::new();
    for _ in 0..fencing {
        let holding = holding.clone();
        let id = ids[0];
        writes.push(tokio::spawn(async move {
            holding
                .fenced(term, pace.statement, async |lock| {
                    let mut batch = Batch::default();
                    batch.change(id, &fuse(Provider::OpenAi));
                    lock.commit(batch).await
                })
                .await
        }));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut stalled = None;
    while proven.elapsed() < Duration::from_secs(13) && stalled.is_none() {
        stalled = liveness.stalled(std::time::Instant::now());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut written = Vec::new();
    for write in writes {
        written.push(write.await.unwrap());
    }
    let still_held = holding.holds(term);
    stop.cancel();
    lock_loop.await.unwrap();

    assert_eq!(
        written,
        [
            Fenced::Done(vec![]),
            Fenced::Done(vec![]),
            Fenced::Done(vec![])
        ]
    );
    assert_eq!((stalled, still_held), (None, true));
    database.finish().await;
}

// A commit the server finishes after the client's deadline: the caller cannot know it landed, so it is told the outcome
// is unknown, and the term ends with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fenced_commit_that_outlasts_its_deadline_is_unknown_rather_than_failed_since_it_may_land()
 {
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(30)).await.unwrap();
    session.migrate().await.unwrap();
    let LockAttempt::Held(lock) = session.try_lock().await.unwrap() else {
        panic!("the lock is free");
    };
    let mut admin = PgConnection::connect(&database.url).await.unwrap();
    // Each statement within the 2 s deadline, the two past it.
    execute(
        &mut admin,
        "CREATE FUNCTION slow() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(0.7); RETURN NEW; END $$; \
         CREATE TRIGGER slow BEFORE INSERT ON alerts FOR EACH ROW EXECUTE FUNCTION slow(); \
         CREATE FUNCTION slow_commit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(1.6); RETURN NULL; END $$; \
         CREATE CONSTRAINT TRIGGER slow_commit AFTER INSERT ON alerts DEFERRABLE INITIALLY DEFERRED \
         FOR EACH ROW EXECUTE FUNCTION slow_commit();"
            .to_owned(),
    )
    .await;
    let lease = Lease::default();
    let holding = lease.holding();
    lease.keep(lock).await;
    lease.hold();
    let term = holding.term().unwrap();
    let outcome = holding
        .fenced(term, Duration::from_secs(2), async |lock| {
            let mut batch = Batch::default();
            batch.open(fuse(Provider::Anthropic));
            lock.commit(batch).await
        })
        .await;
    let after = holding.term();
    let started = std::time::Instant::now();
    let mut landed: i64 = 0;
    while landed == 0 && started.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        landed = sqlx::query_scalar("SELECT count(*) FROM alerts")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    }
    lease.release().await;
    admin.close().await.unwrap();

    assert_eq!(
        (outcome, after, landed),
        (Fenced::Unknown(StoreError::Timeout), None, 1)
    );
    database.finish().await;
}
