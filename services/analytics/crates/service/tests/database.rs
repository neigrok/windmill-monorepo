mod support;

use analytics_domain::{Backoff, Rules, UNSENT_AFTER};
use analytics_service::cycle::Health;
use analytics_service::database::{Fenced, Lease};
use analytics_service::{Pace, Service, database, telemetry};
use analytics_storage::{LockAttempt, Store};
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
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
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
            Ok(open.len())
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
