mod support;

use analytics_service::cycle::Health;
use analytics_service::{Pace, telemetry};
use analytics_sources::{AiSource, ReaderSecret};
use analytics_storage::Store;
use sentry::protocol::EnvelopeItem;
use sentry::test::TestTransport;
use sentry::{ClientOptions, Envelope, Hub};
use serde_json::{Value, json};
use sqlx::Connection;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{Database, FakeDoor, Lines, execute, steps, unique, until, without_timestamp};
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
