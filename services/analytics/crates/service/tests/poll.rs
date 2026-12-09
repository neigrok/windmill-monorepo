mod support;

use analytics_service::cycle::Health;
use analytics_service::{Pace, telemetry};
use analytics_sources::{AiSource, BackendSource, ReaderSecret, TimeZone};
use analytics_storage::Store;
use sentry::protocol::EnvelopeItem;
use sentry::test::TestTransport;
use sentry::{ClientOptions, Envelope, Hub};
use serde_json::{Value, json};
use sqlx::Connection;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{
    Backend, Database, FakeDoor, Lines, execute, steps, unique, until, without_timestamp,
};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;

// The door's answer around `now`: a pool drawn on in its current period, one in its current and its past period, one
// not drawn on, both fuses and the background hour; 19 samples.
fn ledger(now: i64) -> Value {
    let hour = 3_600_000;
    let budget = |id, kind, start, end, limit, spent, held| {
        json!({"id": id, "kind": kind, "period": {"start": start, "end": end},
               "limit": limit, "spent": spent, "held": held})
    };
    json!({
        "budgets": [
            budget(1, "free_day", now - hour, now + hour, "5", "4.5", "0.25"),
            budget(2, "free_month", now - 2 * hour, now + 10 * hour, "100", "50", "1"),
            budget(3, "background_day", now - 3 * hour, now - hour, "3", "2.75", "0"),
            budget(4, "background_day", now - hour, now + hour, "3", "0.5", "0.25"),
        ],
        "fuses": [
            {"provider": "anthropic", "spent": "20.000000001", "limit": "20", "paused": true},
            {"provider": "openai", "spent": "0", "limit": "20", "paused": false},
        ],
        "backgroundHour": {"spent": "0.4", "held": "0.16015", "limit": "1"},
    })
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn pace() -> Pace {
    Pace {
        cycle: Duration::from_millis(100),
        probe: Duration::from_millis(50),
        retry: Duration::from_millis(100),
        statement: Duration::from_secs(1),
        migration: Duration::from_secs(5),
        read_ai: Duration::from_millis(100),
        read_backend: Duration::from_millis(100),
    }
}

fn capture() -> (Lines, tracing::subscriber::DefaultGuard, Arc<TestTransport>) {
    let lines = Lines::default();
    let writer = lines.clone();
    let logs = tracing::subscriber::set_default(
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
    (lines, logs, transport)
}

fn count(lines: &Lines, operation: &str, outcome: &str) -> usize {
    lines
        .parsed()
        .iter()
        .filter(|line| line["operation"] == operation && line["outcome"] == outcome)
        .count()
}

#[tokio::test]
async fn the_ai_source_is_read_only_while_the_lock_is_held_and_a_refused_secret_is_kept_logged_and_reported_once()
 {
    let database = Database::new().await;
    let (lines, _logs, transport) = capture();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let now = now();
    let door = FakeDoor::start(&secret, &ledger(now));
    let mut holder = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("SELECT pg_advisory_lock(7020655987639216483)")
        .execute(&mut holder)
        .await
        .unwrap();
    let pace = pace();
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(analytics_service::run(
        Store::new(&database.url).unwrap(),
        Some(AiSource::new(&door.url, ReaderSecret::new(secret.clone())).unwrap()),
        None,
        pace,
        Health::at(health.clone()),
        stop.clone(),
    ));

    until("another holds the lock", Duration::from_secs(10), || {
        lines.text().contains("\"lock.wait\"")
    })
    .await;
    tokio::time::sleep(pace.read_ai * 5).await;
    let unheld = door.requests();
    holder.close().await.unwrap();
    until("two readings are kept", Duration::from_secs(10), || {
        count(&lines, "source.read", "ok") >= 2
    })
    .await;
    door.accept(&unique("rotated_secret_0123456789abcdefghij"));
    until("two readings are refused", Duration::from_secs(10), || {
        count(&lines, "source.read", "failed") >= 2
    })
    .await;
    stop.cancel();
    let ended = service.await.unwrap();

    let envelopes = transport.fetch_and_clear_envelopes();
    let events: Vec<_> = envelopes.iter().filter_map(Envelope::event).collect();
    let check_ins = envelopes
        .iter()
        .flat_map(Envelope::items)
        .filter(|item| matches!(item, EnvelopeItem::MonitorCheckIn(_)))
        .count();
    let parsed: Vec<Value> = lines
        .parsed()
        .into_iter()
        .map(without_timestamp)
        .map(|mut line| {
            line.as_object_mut().unwrap().remove("duration_ms");
            line
        })
        .collect();
    let reads: Vec<&Value> = parsed
        .iter()
        .filter(|line| line["operation"] == "source.read")
        .collect();
    let first_refusal = reads
        .iter()
        .position(|line| line["outcome"] == "failed")
        .unwrap();
    let (kept, refused) = reads.split_at(first_refusal);
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let last_ok: i64 = sqlx::query_scalar("SELECT max(read_at_ms) FROM samples")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let readings: i64 = sqlx::query_scalar("SELECT count(DISTINCT read_at_ms) FROM samples")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let stored: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT metric, subject, value FROM samples WHERE read_at_ms = $1 \
         ORDER BY metric COLLATE \"C\", subject COLLATE \"C\"",
    )
    .bind(last_ok)
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let source: (String, Option<i64>, bool, Option<String>) = sqlx::query_as(
        "SELECT source, last_ok_ms, last_failed_ms > last_ok_ms, last_cause FROM sources",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let hour = 3_600_000;
    let row = |metric: &str, subject: Option<&str>, value: i64| {
        (metric.to_owned(), subject.map(str::to_owned), value)
    };

    assert_eq!(ended, Ok(()));
    assert_eq!(unheld, 0);
    assert!(check_ins > 0);
    assert_eq!(
        steps(&parsed),
        [
            ("store.migrate".to_owned(), None),
            ("lock.wait".to_owned(), None),
            ("lock.held".to_owned(), None),
            ("source.read".to_owned(), None),
            ("source.read".to_owned(), Some("status_401".to_owned())),
        ]
    );
    let read = json!({"level": "INFO", "message": "read", "operation": "source.read", "product": "analytics",
                      "door": "poll", "source": "ai", "outcome": "ok", "samples": 19});
    assert_eq!(kept, vec![&read; kept.len()]);
    assert_eq!(i64::try_from(kept.len()).unwrap(), readings);
    let refusal = json!({"level": "ERROR", "message": "failed", "operation": "source.read", "product": "analytics",
                         "door": "poll", "source": "ai", "outcome": "failed", "cause": "status_401",
                         "stale": false});
    let mut reported = refusal.clone();
    reported["sentry_event_id"] = json!(events[0].event_id.simple().to_string());
    assert_eq!(refused[0], &reported);
    assert_eq!(refused[1..], vec![&refusal; refused.len() - 1]);
    assert_eq!(
        events
            .iter()
            .map(|event| (event.message.as_deref(), &event.tags, &event.fingerprint))
            .collect::<Vec<_>>(),
        [(
            Some("source.read"),
            &[
                ("operation", "source.read"),
                ("cause", "status_401"),
                ("source", "ai")
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
            &vec!["source.read".into(), "ai".into(), "status_401".into()].into(),
        )]
    );
    assert_eq!(
        stored,
        [
            row("ai.background_hour.used", None, 560_150_000),
            row("ai.fuse.paused", Some("anthropic"), 1),
            row("ai.fuse.paused", Some("openai"), 0),
            row("ai.fuse.spent", Some("anthropic"), 20_000_000_001),
            row("ai.fuse.spent", Some("openai"), 0),
            row("ai.pool.held", Some("background_day"), 250_000_000),
            row("ai.pool.held", Some("background_month"), 0),
            row("ai.pool.held", Some("free_day"), 250_000_000),
            row("ai.pool.held", Some("free_month"), 1_000_000_000),
            row("ai.pool.limit", Some("background_day"), 3_000_000_000),
            row("ai.pool.limit", Some("free_day"), 5_000_000_000),
            row("ai.pool.limit", Some("free_month"), 100_000_000_000),
            row("ai.pool.resets_at", Some("background_day"), now + hour),
            row("ai.pool.resets_at", Some("free_day"), now + hour),
            row("ai.pool.resets_at", Some("free_month"), now + 10 * hour),
            row("ai.pool.spent", Some("background_day"), 500_000_000),
            row("ai.pool.spent", Some("background_month"), 0),
            row("ai.pool.spent", Some("free_day"), 4_500_000_000),
            row("ai.pool.spent", Some("free_month"), 50_000_000_000),
        ]
    );
    assert_eq!(
        source,
        (
            "ai".to_owned(),
            Some(last_ok),
            true,
            Some("status_401".to_owned())
        )
    );
    let sent: Vec<String> = envelopes
        .iter()
        .map(|envelope| {
            let mut bytes = Vec::new();
            envelope.to_writer(&mut bytes).unwrap();
            String::from_utf8_lossy(&bytes).into_owned()
        })
        .collect();
    let authority = door.url.trim_start_matches("http://");
    for leak in [
        secret.as_str(),
        "Bearer",
        authority,
        "pass_signature",
        "internal/v1",
    ] {
        assert!(!lines.text().contains(leak), "a log line carries {leak}");
        assert!(!sent.concat().contains(leak), "Sentry receives {leak}");
    }
    std::fs::remove_file(health).unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_reading_its_own_database_cannot_keep_is_logged_as_read_beside_the_stores_failure_and_kept_again_once_it_returns()
 {
    let database = Database::new().await;
    let (lines, _logs, transport) = capture();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let now = now();
    let door = FakeDoor::start(&secret, &ledger(now));
    let mut repeated_fuse = ledger(now);
    repeated_fuse["fuses"][1] = repeated_fuse["fuses"][0].clone();
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(analytics_service::run(
        Store::new(&database.url).unwrap(),
        Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
        None,
        pace(),
        Health::at(health.clone()),
        stop.clone(),
    ));
    let mut admin = database.admin().await;

    until("a reading is kept", Duration::from_secs(10), || {
        count(&lines, "source.read", "ok") >= 1
    })
    .await;
    execute(
        &mut admin,
        format!("ALTER DATABASE {} ALLOW_CONNECTIONS false", database.name),
    )
    .await;
    until(
        "the store refuses a session",
        Duration::from_secs(10),
        || lines.text().contains("\"store.connect\""),
    )
    .await;
    door.answer(&repeated_fuse);
    until(
        "a failed reading is not kept",
        Duration::from_secs(10),
        || {
            lines
                .parsed()
                .iter()
                .any(|line| line["outcome"] == "failed" && line.get("stale").is_none())
        },
    )
    .await;
    execute(
        &mut admin,
        format!("ALTER DATABASE {} ALLOW_CONNECTIONS true", database.name),
    )
    .await;
    until(
        "a failed reading is kept again",
        Duration::from_secs(10),
        || lines.parsed().iter().any(|line| line["stale"] == false),
    )
    .await;
    stop.cancel();
    let ended = service.await.unwrap();

    let reports: Vec<(String, String)> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| (event.tags["operation"].clone(), event.tags["cause"].clone()))
        .collect();
    let mut kinds: Vec<(Value, Value, Option<Value>)> = Vec::new();
    for line in lines.parsed() {
        let kind = (
            line["operation"].clone(),
            line["cause"].clone(),
            line.get("stale").cloned(),
        );
        let read =
            ["source.read", "store.connect", "store.record"].contains(&kind.0.as_str().unwrap());
        if read && !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    assert_eq!(ended, Ok(()));
    assert_eq!(
        kinds,
        [
            (json!("source.read"), Value::Null, None),
            (json!("store.connect"), json!("55000"), None),
            (json!("source.read"), json!("decode"), None),
            (json!("source.read"), json!("decode"), Some(json!(false))),
        ]
    );
    assert_eq!(
        reports,
        [
            ("store.connect".to_owned(), "55000".to_owned()),
            ("source.read".to_owned(), "decode".to_owned()),
        ]
    );
    std::fs::remove_file(health).unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_reading_begun_under_a_lock_since_lost_is_dropped_and_none_is_read_while_another_holds_the_lock()
 {
    let database = Database::new().await;
    let (lines, _logs, transport) = capture();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(now()));
    door.delay(Duration::from_secs(2));
    let pace = pace();
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(analytics_service::run(
        Store::new(&database.url).unwrap(),
        Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
        None,
        pace,
        Health::at(health.clone()),
        stop.clone(),
    ));
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let mut thief = sqlx::PgConnection::connect(&database.url).await.unwrap();

    until("a reading is under way", Duration::from_secs(10), || {
        door.requests() == 1
    })
    .await;
    let ended: Vec<bool> = sqlx::query_scalar(
        "SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype = 'advisory' AND granted \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    tokio::time::timeout(
        Duration::from_secs(5),
        sqlx::query("SELECT pg_advisory_lock(7020655987639216483)").execute(&mut thief),
    )
    .await
    .unwrap()
    .unwrap();
    until("the reading is dropped", Duration::from_secs(10), || {
        count(&lines, "source.read", "dropped") == 1
    })
    .await;
    door.delay(Duration::ZERO);
    tokio::time::sleep(pace.read_ai * 5).await;
    let while_another_holds = door.requests();
    let kept_while_another_holds: i64 = sqlx::query_scalar("SELECT count(*) FROM samples")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let released_at = now();
    thief.close().await.unwrap();
    until("a reading is kept again", Duration::from_secs(10), || {
        count(&lines, "source.read", "ok") >= 1
    })
    .await;
    stop.cancel();
    let stopped = service.await.unwrap();

    let first_kept: i64 = sqlx::query_scalar("SELECT min(read_at_ms) FROM samples")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let parsed: Vec<Value> = lines
        .parsed()
        .into_iter()
        .map(without_timestamp)
        .map(|mut line| {
            line.as_object_mut().unwrap().remove("duration_ms");
            line
        })
        .collect();
    let dropped: Vec<&Value> = parsed
        .iter()
        .filter(|line| line["outcome"] == "dropped")
        .collect();
    let sequence: Vec<(String, Option<String>)> = steps(&parsed)
        .into_iter()
        .filter(|(operation, _)| operation.starts_with("lock.") || operation == "source.read")
        .collect();
    let reports: Vec<String> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| event.tags["operation"].clone())
        .collect();
    assert_eq!(stopped, Ok(()));
    assert_eq!(ended, [true]);
    assert_eq!(
        dropped,
        [
            &json!({"level": "WARN", "message": "dropped", "operation": "source.read", "product": "analytics",
                 "door": "poll", "source": "ai", "outcome": "dropped", "cause": "lock_lost"})
        ]
    );
    assert_eq!(
        sequence,
        [
            ("lock.held".to_owned(), None),
            ("lock.lost".to_owned(), None),
            ("lock.wait".to_owned(), None),
            ("source.read".to_owned(), Some("lock_lost".to_owned())),
            ("lock.held".to_owned(), None),
            ("source.read".to_owned(), None),
        ]
    );
    assert_eq!((while_another_holds, kept_while_another_holds), (1, 0));
    assert!(first_kept >= released_at, "{first_kept} < {released_at}");
    assert!(!reports.contains(&"source.read".to_owned()), "{reports:?}");
    std::fs::remove_file(health).unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_pool_with_two_budgets_in_its_current_period_is_left_unread_and_the_rest_of_the_reading_is_kept()
 {
    let database = Database::new().await;
    let (lines, _logs, transport) = capture();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let now = now();
    let mut renamed = ledger(now);
    let mut twin = renamed["budgets"][0].clone();
    twin["id"] = json!(9);
    renamed["budgets"].as_array_mut().unwrap().push(twin);
    let door = FakeDoor::start(&secret, &renamed);
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(analytics_service::run(
        Store::new(&database.url).unwrap(),
        Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
        None,
        pace(),
        Health::at(health.clone()),
        stop.clone(),
    ));

    until(
        "two partial readings are kept",
        Duration::from_secs(10),
        || count(&lines, "source.read", "partial") >= 2,
    )
    .await;
    stop.cancel();
    let stopped = service.await.unwrap();

    let events: Vec<_> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| {
            (
                event.event_id,
                event.tags.clone(),
                event.fingerprint.clone(),
            )
        })
        .collect();
    let partials: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "source.read")
        .map(without_timestamp)
        .map(|mut line| {
            line.as_object_mut().unwrap().remove("duration_ms");
            line
        })
        .collect();
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let readings: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT read_at_ms FROM samples ORDER BY 1")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    let pools: Vec<(String, i64)> = sqlx::query_as(
        "SELECT subject, count(*) FROM samples WHERE read_at_ms = $1 AND metric LIKE 'ai.pool.%' \
         GROUP BY subject ORDER BY subject COLLATE \"C\"",
    )
    .bind(readings[readings.len() - 1])
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let source: (Option<i64>, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT last_ok_ms, last_failed_ms, last_cause FROM sources")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    let partial = json!({"level": "WARN", "message": "partial", "operation": "source.read", "product": "analytics",
                         "door": "poll", "source": "ai", "outcome": "partial", "cause": "ambiguous_budget",
                         "ambiguous": "free_day", "samples": 15});
    let mut reported = partial.clone();
    reported["sentry_event_id"] = json!(events[0].0.simple().to_string());

    assert_eq!(stopped, Ok(()));
    assert_eq!(partials[0], reported);
    assert_eq!(partials[1..], vec![partial; partials.len() - 1]);
    assert_eq!(
        i64::try_from(partials.len()).unwrap(),
        i64::try_from(readings.len()).unwrap()
    );
    assert_eq!(
        events
            .iter()
            .map(|(_, tags, fingerprint)| (tags, fingerprint))
            .collect::<Vec<_>>(),
        [(
            &[
                ("operation", "source.read"),
                ("cause", "ambiguous_budget"),
                ("source", "ai")
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
            &vec!["source.read".into(), "ai".into(), "ambiguous_budget".into()].into(),
        )]
    );
    assert_eq!(
        pools,
        [
            ("background_day".to_owned(), 4),
            ("background_month".to_owned(), 2),
            ("free_month".to_owned(), 4),
        ]
    );
    assert_eq!(source, (readings.last().copied(), None, None));
    std::fs::remove_file(health).unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

// The source.read lines of `source`, each without its time, its duration and its Sentry event's id.
fn reads(lines: &Lines, source: &str) -> Vec<Value> {
    lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "source.read" && line["source"] == source)
        .map(|mut line| {
            let fields = line.as_object_mut().unwrap();
            for field in ["timestamp", "duration_ms", "sentry_event_id"] {
                fields.remove(field);
            }
            line
        })
        .collect()
}

#[tokio::test]
async fn the_backend_is_read_as_the_lock_is_taken_and_no_event_or_day_is_counted_twice_across_restarts()
 {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let (lines, _logs, _transport) = capture();
    let noon = "(((now() AT TIME ZONE 'America/New_York')::date - 1) + time '12:00') \
                AT TIME ZONE 'America/New_York'";
    backend
        .run(&format!(
            "INSERT INTO users (id, email, created_at) VALUES
              ('00000000-0000-0000-0000-000000000001', 'one@example.invalid', {noon}),
              ('00000000-0000-0000-0000-000000000002', 'two@example.invalid', {noon} + interval '1 hour');
             INSERT INTO account_entitlements (account_id, production_access_until, entitlement, seq) VALUES
              ('00000000-0000-0000-0000-000000000001',
               (extract(epoch FROM now() + interval '1 day') * 1000)::bigint, '{{}}', 1);
             INSERT INTO period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq,
                                        statement_epoch, statement_seq) VALUES
              ('00000000-0000-0000-0000-000000000011', '00000000-0000-0000-0000-000000000001',
               (extract(epoch FROM {noon}) * 1000)::bigint,
               (extract(epoch FROM {noon} + interval '30 days') * 1000)::bigint, 1, 'e', 1);
             INSERT INTO events (ts, user_id, name) VALUES
              ({noon}, '00000000-0000-0000-0000-000000000001', 'gym_set_logged'),
              ({noon} + interval '1 hour', '00000000-0000-0000-0000-000000000001', 'gym_set_logged'),
              ({noon} + interval '2 hours', '00000000-0000-0000-0000-000000000002', 'journal_line_saved')"
        ))
        .await;
    // Each process reads only as it takes the lock: its next reading is a minute away.
    let pace = Pace {
        read_backend: Duration::from_secs(60),
        ..pace()
    };
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let mut ended = Vec::new();

    for (read, events) in [
        (1, ""),
        (
            2,
            "('00000000-0000-0000-0000-000000000001', 'gym_set_logged'), \
             ('00000000-0000-0000-0000-000000000001', 'gym_set_logged'), \
             ('00000000-0000-0000-0000-000000000001', 'gym_set_logged'), \
             ('00000000-0000-0000-0000-000000000002', 'birth')",
        ),
        (
            3,
            "('00000000-0000-0000-0000-000000000002', 'journal_line_saved'), \
             ('00000000-0000-0000-0000-000000000002', 'journal_line_saved')",
        ),
    ] {
        if !events.is_empty() {
            backend
                .run(&format!(
                    "INSERT INTO events (user_id, name) VALUES {events}; \
                     UPDATE events SET ts = now() - interval '5 minutes' WHERE ts > now() - interval '1 minute'"
                ))
                .await;
        }
        let stop = CancellationToken::new();
        let service = tokio::spawn(analytics_service::run(
            Store::new(&database.url).unwrap(),
            None,
            Some(
                BackendSource::new(
                    &backend.reader,
                    TimeZone::new("America/New_York".to_owned()),
                )
                .unwrap(),
            ),
            pace,
            Health::at(health.clone()),
            stop.clone(),
        ));
        until("the backend is read", Duration::from_secs(10), || {
            reads(&lines, "backend").len() == read
        })
        .await;
        stop.cancel();
        ended.push(service.await.unwrap());
    }

    let mut store = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let counted: Vec<(String, i64)> = sqlx::query_as(
        "SELECT subject, sum(value)::bigint FROM samples WHERE metric = 'events.counted' \
         GROUP BY subject HAVING sum(value) > 0 ORDER BY subject COLLATE \"C\"",
    )
    .fetch_all(&mut store)
    .await
    .unwrap();
    let cursor: i64 = sqlx::query_scalar("SELECT event_id FROM events_cursor")
        .fetch_one(&mut store)
        .await
        .unwrap();
    let days: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), count(DISTINCT day), count(DISTINCT read_at_ms), count(*) FILTER (WHERE closes_at_ms = \
         extract(epoch FROM (day + 1)::timestamp AT TIME ZONE 'America/New_York') * 1000) FROM day_counts",
    )
    .fetch_one(&mut store)
    .await
    .unwrap();
    let yesterday: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT metric, subject, value FROM day_counts WHERE value <> 0 \
         ORDER BY metric COLLATE \"C\", subject COLLATE \"C\"",
    )
    .fetch_all(&mut store)
    .await
    .unwrap();
    let paying: Vec<i64> = sqlx::query_scalar(
        "SELECT value FROM samples WHERE metric = 'one.paying' ORDER BY read_at_ms",
    )
    .fetch_all(&mut store)
    .await
    .unwrap();
    store.close().await.unwrap();
    let row = |metric: &str, subject: Option<&str>, value: i64| {
        (metric.to_owned(), subject.map(str::to_owned), value)
    };
    let read = |samples: u64, days: u64| {
        json!({"level": "INFO", "message": "read", "operation": "source.read", "product": "analytics",
               "door": "poll", "source": "backend", "outcome": "ok", "samples": samples, "days": days})
    };

    assert_eq!(ended, [Ok(()), Ok(()), Ok(())]);
    assert_eq!(
        reads(&lines, "backend"),
        [read(211, 35), read(13, 0), read(13, 0)]
    );
    assert_eq!(
        counted,
        [
            ("birth".to_owned(), 1),
            ("gym_set_logged".to_owned(), 3),
            ("journal_line_saved".to_owned(), 2)
        ]
    );
    assert_eq!(cursor, 9);
    assert_eq!(days, (210, 35, 1, 210));
    assert_eq!(
        yesterday,
        [
            row("accounts.active", Some("gym"), 1),
            row("accounts.active", Some("journal"), 1),
            row("accounts.created", None, 2),
            row("one.periods_started", None, 1),
        ]
    );
    assert_eq!(paying, [1, 1, 1]);
    std::fs::remove_file(health).unwrap();
    backend.finish().await;
    database.finish().await;
}

#[tokio::test]
async fn a_backend_reading_that_fails_is_logged_and_reported_with_its_sqlstate_and_the_service_and_the_ai_readings_run_on()
 {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let (lines, _logs, transport) = capture();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(now()));
    let pace = Pace {
        read_backend: Duration::from_secs(1),
        ..pace()
    };
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(analytics_service::run(
        Store::new(&database.url).unwrap(),
        Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
        Some(
            BackendSource::new(
                &backend.reader,
                TimeZone::new("America/New_York".to_owned()),
            )
            .unwrap(),
        ),
        pace,
        Health::at(health.clone()),
        stop.clone(),
    ));
    let outcomes = |outcome: &str| {
        reads(&lines, "backend")
            .iter()
            .filter(|line| line["outcome"] == outcome)
            .count()
    };

    until("the backend is read", Duration::from_secs(10), || {
        outcomes("ok") == 1
    })
    .await;
    backend
        .run("ALTER TABLE account_entitlements RENAME COLUMN production_access_until TO access_renamed")
        .await;
    until("a reading fails", Duration::from_secs(10), || {
        outcomes("failed") == 1
    })
    .await;
    backend
        .run("ALTER TABLE account_entitlements RENAME COLUMN access_renamed TO production_access_until")
        .await;
    until("the backend is read again", Duration::from_secs(10), || {
        outcomes("ok") == 2
    })
    .await;
    let mut holder = backend.admin().await;
    let mut admin = backend.admin().await;
    let mut held = holder.begin().await.unwrap();
    sqlx::query("LOCK TABLE account_entitlements IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *held)
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let terminated = loop {
        let waiting: Option<i32> = sqlx::query_scalar(
            "SELECT pid FROM pg_stat_activity WHERE usename = 'windmill_analytics_reader' \
             AND wait_event_type = 'Lock'",
        )
        .fetch_optional(&mut admin)
        .await
        .unwrap();
        if let Some(pid) = waiting {
            break sqlx::query_scalar::<_, bool>("SELECT pg_terminate_backend($1)")
                .bind(pid)
                .fetch_one(&mut admin)
                .await
                .unwrap();
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the reader never waited on the lock"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    until(
        "the ended session fails a reading",
        Duration::from_secs(10),
        || outcomes("failed") == 2,
    )
    .await;
    held.rollback().await.unwrap();
    until(
        "the backend is read once more",
        Duration::from_secs(10),
        || outcomes("ok") == 3,
    )
    .await;
    stop.cancel();
    let ended = service.await.unwrap();

    let parsed = lines.parsed();
    let first_failure = parsed
        .iter()
        .position(|line| line["source"] == "backend" && line["outcome"] == "failed")
        .unwrap();
    let last_ok = parsed
        .iter()
        .rposition(|line| line["source"] == "backend" && line["outcome"] == "ok")
        .unwrap();
    let ai_meanwhile = parsed[first_failure..last_ok]
        .iter()
        .filter(|line| line["source"] == "ai" && line["outcome"] == "ok")
        .count();
    let events: Vec<_> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| {
            (
                event.message.clone(),
                event.tags.clone(),
                event.fingerprint.clone(),
            )
        })
        .collect();
    let mut store = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let sources: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT source, last_cause, last_ok_ms > coalesce(last_failed_ms, 0) FROM sources ORDER BY source",
    )
    .fetch_all(&mut store)
    .await
    .unwrap();
    store.close().await.unwrap();
    let backend_reads: Vec<(Value, Value)> = reads(&lines, "backend")
        .iter()
        .map(|line| (line["outcome"].clone(), line["cause"].clone()))
        .fold(Vec::new(), |mut kept, read| {
            if kept.last() != Some(&read) {
                kept.push(read);
            }
            kept
        });
    let failed = |cause: &str| {
        json!({"level": "ERROR", "message": "failed", "operation": "source.read", "product": "analytics",
               "door": "poll", "source": "backend", "outcome": "failed", "cause": cause, "stale": false})
    };
    let report = |cause: &'static str| {
        (
            Some("source.read".to_owned()),
            [
                ("operation", "source.read"),
                ("cause", cause),
                ("source", "backend"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
            vec!["source.read".into(), "backend".into(), cause.into()].into(),
        )
    };

    assert_eq!(ended, Ok(()));
    assert!(terminated);
    assert_eq!(
        backend_reads,
        [
            (json!("ok"), Value::Null),
            (json!("failed"), json!("42703")),
            (json!("ok"), Value::Null),
            (json!("failed"), json!("57P01")),
            (json!("ok"), Value::Null),
        ]
    );
    assert_eq!(
        reads(&lines, "backend")
            .into_iter()
            .filter(|line| line["outcome"] == "failed")
            .collect::<Vec<_>>(),
        [failed("42703"), failed("57P01")]
    );
    assert!(ai_meanwhile > 0);
    assert_eq!(
        reads(&lines, "ai")
            .iter()
            .filter(|line| line["outcome"] != "ok")
            .count(),
        0
    );
    assert_eq!(events, [report("42703"), report("57P01")]);
    assert_eq!(
        sources,
        [
            ("ai".to_owned(), None, true),
            ("backend".to_owned(), Some("57P01".to_owned()), true)
        ]
    );
    let text = lines.text();
    for leak in [
        backend.reader.as_str(),
        "America/New_York",
        "name_renamed",
        "account_entitlements",
    ] {
        assert!(!text.contains(leak), "a log line carries {leak}");
    }
    std::fs::remove_file(health).unwrap();
    holder.close().await.unwrap();
    admin.close().await.unwrap();
    backend.finish().await;
    database.finish().await;
}

#[tokio::test]
async fn a_backend_reading_whose_counts_the_store_cannot_load_reads_nothing_and_says_store_read() {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let (lines, _logs, transport) = capture();
    let pace = Pace {
        read_backend: Duration::from_millis(300),
        ..pace()
    };
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(analytics_service::run(
        Store::new(&database.url).unwrap(),
        None,
        Some(
            BackendSource::new(
                &backend.reader,
                TimeZone::new("America/New_York".to_owned()),
            )
            .unwrap(),
        ),
        pace,
        Health::at(health.clone()),
        stop.clone(),
    ));
    let mut store = sqlx::PgConnection::connect(&database.url).await.unwrap();

    until("the backend is read", Duration::from_secs(10), || {
        reads(&lines, "backend").len() == 1
    })
    .await;
    execute(
        &mut store,
        "ALTER TABLE events_cursor RENAME TO events_cursor_moved".to_owned(),
    )
    .await;
    until(
        "the counts cannot be loaded",
        Duration::from_secs(10),
        || lines.text().contains("\"store.read\""),
    )
    .await;
    let unread = reads(&lines, "backend").len();
    execute(
        &mut store,
        "ALTER TABLE events_cursor_moved RENAME TO events_cursor".to_owned(),
    )
    .await;
    until("the backend is read again", Duration::from_secs(10), || {
        reads(&lines, "backend").len() > unread
    })
    .await;
    stop.cancel();
    let ended = service.await.unwrap();

    let parsed: Vec<Value> = lines.parsed().into_iter().map(without_timestamp).collect();
    let reports: Vec<(String, String)> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| (event.tags["operation"].clone(), event.tags["cause"].clone()))
        .collect();

    assert_eq!(ended, Ok(()));
    assert_eq!(
        steps(&parsed),
        [
            ("store.migrate".to_owned(), None),
            ("lock.held".to_owned(), None),
            ("source.read".to_owned(), None),
            ("store.read".to_owned(), Some("42P01".to_owned())),
            ("source.read".to_owned(), None),
        ]
    );
    assert_eq!(unread, 1);
    assert_eq!(reports, [("store.read".to_owned(), "42P01".to_owned())]);
    std::fs::remove_file(health).unwrap();
    store.close().await.unwrap();
    backend.finish().await;
    database.finish().await;
}
