mod support;

use analytics_domain::{Backoff, Reading, Rules, Source, TimeZone, UNSENT_AFTER, UnixMillis};
use analytics_service::cycle::Health;
use analytics_service::{Pace, Service, telemetry};
use analytics_sources::{AiSource, BackendSource, ReaderSecret};
use analytics_storage::{Recorded, Store};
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
        retain_every: Duration::from_secs(3600),
        retain_within: Duration::from_secs(5),
        backoff: Backoff::DELIVERY,
        unsent_after: UNSENT_AFTER,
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
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret.clone())).unwrap()),
            backend: None,
            rules: Rules::default(),
            sink: None,
            report: None,
            pace,
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );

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
async fn a_reading_its_own_database_cannot_keep_is_logged_as_the_stores_failure_and_kept_again_once_it_returns()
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
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
            backend: None,
            rules: Rules::default(),
            sink: None,
            report: None,
            pace: pace(),
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );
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
        "the store refuses each loop that connects",
        Duration::from_secs(10),
        || {
            let parsed = lines.parsed();
            ["clock", "poll"].iter().all(|door| {
                parsed
                    .iter()
                    .any(|line| line["operation"] == "store.connect" && line["door"] == *door)
            })
        },
    )
    .await;
    door.answer(&repeated_fuse);
    until(
        "a failed reading is not kept",
        Duration::from_secs(10),
        || {
            lines.parsed().iter().any(|line| {
                line["operation"] == "source.read"
                    && line["outcome"] == "failed"
                    && line.get("stale").is_none()
            })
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

    // Each loop that connects reports the refusal once, under its own door.
    let mut reports: Vec<(String, Option<String>, String)> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| {
            (
                event.tags["operation"].clone(),
                event.tags.get("door").cloned(),
                event.tags["cause"].clone(),
            )
        })
        .collect();
    reports.sort();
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
    let parsed = lines.parsed();
    // The clock's loop connects too, and either may be refused first.
    let refused = parsed
        .iter()
        .position(|line| line["operation"] == "store.connect" && line["door"] == "poll")
        .unwrap();
    let mut first_refusal = parsed[refused].clone();
    let fields = first_refusal.as_object_mut().unwrap();
    let duration_ms = fields.remove("duration_ms").unwrap();
    fields.remove("timestamp");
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
    // A reading the store could not keep writes the store's line alone: none says `ok` once the store refuses.
    assert!(parsed[refused..].iter().all(|line| line["outcome"] != "ok"));
    assert!(duration_ms.as_u64().is_some());
    assert_eq!(
        first_refusal,
        json!({"level": "ERROR", "message": "store.connect failed", "operation": "store.connect",
               "product": "analytics", "door": "poll", "source": "ai", "outcome": "failed", "cause": "55000",
               "sentry_event_id": first_refusal["sentry_event_id"]})
    );
    assert_eq!(
        first_refusal["sentry_event_id"].as_str().map(str::len),
        Some(32)
    );
    assert_eq!(
        reports,
        [
            ("source.read".to_owned(), None, "decode".to_owned()),
            (
                "store.connect".to_owned(),
                Some("clock".to_owned()),
                "55000".to_owned()
            ),
            (
                "store.connect".to_owned(),
                Some("poll".to_owned()),
                "55000".to_owned()
            ),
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
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
            backend: None,
            rules: Rules::default(),
            sink: None,
            report: None,
            pace,
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );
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
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
            backend: None,
            rules: Rules::default(),
            sink: None,
            report: None,
            pace: pace(),
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );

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

// A door that answers within the reading's deadline but slower than the reading interval and a statement together: the
// cycle checks in all along, since a loop's bound holds its reading's deadline.
#[tokio::test]
async fn an_ai_reading_slower_than_its_interval_but_within_its_deadline_never_stalls_the_cycle() {
    let database = Database::new().await;
    let (lines, _logs, _transport) = capture();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(now()));
    door.delay(Duration::from_secs(3));
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
            backend: None,
            rules: Rules::default(),
            sink: None,
            report: None,
            pace: pace(),
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );
    until("two readings are kept", Duration::from_secs(20), || {
        count(&lines, "source.read", "ok") == 2
    })
    .await;
    stop.cancel();
    let ended = service.await.unwrap();
    std::fs::remove_file(health).unwrap();
    database.finish().await;

    assert_eq!(ended, Ok(()));
    assert_eq!(
        steps(&lines.parsed()),
        [
            ("store.migrate".to_owned(), None),
            ("lock.held".to_owned(), None),
            ("source.read".to_owned(), None),
        ]
    );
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
    // Noon two days back in New York: a day settled whatever the hour the test runs at. Yesterday has settled only from
    // 06:00 New York time today.
    let noon = "(((now() AT TIME ZONE 'America/New_York')::date - 2) + time '12:00') \
                AT TIME ZONE 'America/New_York'";
    let settled: bool = sqlx::query_scalar(
        "SELECT now() >= (date_trunc('day', now() AT TIME ZONE 'America/New_York') + interval '6 hours') \
         AT TIME ZONE 'America/New_York'",
    )
    .fetch_one(&mut backend.admin().await)
    .await
    .unwrap();
    let days_back: u64 = if settled { 35 } else { 34 };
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
        let service = tokio::spawn(
            Service {
                store: Store::new(&database.url).unwrap(),
                ai: None,
                backend: Some(
                    BackendSource::new(
                        &backend.reader,
                        TimeZone::new("America/New_York".to_owned()),
                    )
                    .unwrap(),
                ),
                rules: Rules::default(),
                sink: None,
                report: None,
                pace,
                health: Health::at(health.clone()),
            }
            .run(stop.clone()),
        );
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
    let two_days_back: Vec<(String, Option<String>, i64)> = sqlx::query_as(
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
        [read(1 + 9 * days_back, days_back), read(13, 0), read(13, 0)]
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
    let rows = 9 * days_back as i64;
    assert_eq!(days, (rows, days_back as i64, 1, rows));
    assert_eq!(
        two_days_back,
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
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret)).unwrap()),
            backend: Some(
                BackendSource::new(
                    &backend.reader,
                    TimeZone::new("America/New_York".to_owned()),
                )
                .unwrap(),
            ),
            rules: Rules::default(),
            sink: None,
            report: None,
            pace,
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );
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
    let service = tokio::spawn(
        Service {
            store: Store::new(&database.url).unwrap(),
            ai: None,
            backend: Some(
                BackendSource::new(
                    &backend.reader,
                    TimeZone::new("America/New_York".to_owned()),
                )
                .unwrap(),
            ),
            rules: Rules::default(),
            sink: None,
            report: None,
            pace,
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );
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
    let reports: Vec<_> = transport
        .fetch_and_clear_envelopes()
        .iter()
        .filter_map(Envelope::event)
        .map(|event| event.tags.clone())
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
    let failed = parsed
        .iter()
        .find(|line| line["operation"] == "store.read")
        .unwrap();
    assert_eq!(
        failed,
        &json!({"level": "ERROR", "message": "store.read failed", "operation": "store.read",
                "product": "analytics", "door": "poll", "source": "backend", "what": "counts", "outcome": "failed",
                "cause": "42P01", "duration_ms": failed["duration_ms"], "sentry_event_id": failed["sentry_event_id"]})
    );
    assert!(failed["duration_ms"].as_u64().is_some());
    assert_eq!(failed["sentry_event_id"].as_str().map(str::len), Some(32));
    assert_eq!(unread, 1);
    assert_eq!(
        reports,
        [[
            ("operation", "store.read"),
            ("cause", "42P01"),
            ("door", "poll"),
            ("source", "backend"),
            ("what", "counts"),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()]
    );
    std::fs::remove_file(health).unwrap();
    store.close().await.unwrap();
    backend.finish().await;
    database.finish().await;
}

// One reading as the poll loop makes it at `at`: load what the store holds, read the backend, keep the reading while held.
async fn keep(store: &Store, source: &BackendSource, at: i64) -> Recorded {
    let mut session = store.connect(Duration::from_secs(5)).await.unwrap();
    let counted = session.counted().await.unwrap();
    let outcome = source.read(UnixMillis(at), &counted).await;
    let reading = Reading {
        source: Source::Backend,
        at: UnixMillis(at),
        outcome,
    };
    let recorded = session.record(&reading, || true).await.unwrap();
    session.close().await;
    recorded
}

// What the store holds of the backend's events: where its cursor stands, and the sets logged it has counted.
async fn events_kept(database: &Database) -> (i64, i64) {
    let mut store = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let kept = sqlx::query_as(
        "SELECT (SELECT event_id FROM events_cursor), (SELECT coalesce(sum(value), 0)::bigint FROM samples \
         WHERE metric = 'events.counted' AND subject = 'gym_set_logged')",
    )
    .fetch_one(&mut store)
    .await
    .unwrap();
    store.close().await.unwrap();
    kept
}

async fn migrated(database: &Database) -> Store {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    store
}

// A reading's instant is its own process's clock: one at an earlier instant, after the clock moved back or from a second
// process in the moment both count themselves holders (INV-8), sees the backend's cursor behind the service's.
#[tokio::test]
async fn a_reading_at_an_earlier_instant_or_from_a_second_holder_never_takes_the_cursor_back() {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let store = migrated(&database).await;
    let source = BackendSource::new(
        &backend.reader,
        TimeZone::new("America/New_York".to_owned()),
    )
    .unwrap();
    let insert = |count: i64, back: &str| {
        format!(
            "INSERT INTO events (ts, user_id, name) SELECT now() - interval '{back}', \
             '00000000-0000-0000-0000-000000000001', 'gym_set_logged' FROM generate_series(1, {count})"
        )
    };
    let at = now();
    let minute = (at / 60_000 - 1) * 60_000;
    let mut kept = Vec::new();

    backend.run(&insert(5, "30 minutes")).await;
    keep(&store, &source, at).await;
    backend.run(&insert(10, "5 minutes")).await;
    keep(&store, &source, at + 1).await;
    kept.push(events_kept(&database).await);
    // The clock steps back ten minutes, then on again.
    keep(&store, &source, at - 10 * 60_000).await;
    kept.push(events_kept(&database).await);
    keep(&store, &source, at + 60_000).await;
    kept.push(events_kept(&database).await);
    // Three sets logged 90 s before a whole minute: a holder whose instant falls 100 ms after it keeps their step, and
    // one whose instant falls 100 ms before it reads after that.
    let mut admin = backend.admin().await;
    sqlx::query(
        "INSERT INTO events (ts, user_id, name) SELECT to_timestamp(($1 - 90000) / 1000.0), \
         '00000000-0000-0000-0000-000000000001', 'gym_set_logged' FROM generate_series(1, 3)",
    )
    .bind(minute)
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    keep(&store, &source, minute + 100).await;
    keep(&store, &source, minute - 100).await;
    kept.push(events_kept(&database).await);
    keep(&store, &source, at + 15 * 60_000).await;
    kept.push(events_kept(&database).await);
    backend.finish().await;
    database.finish().await;

    assert_eq!(kept, [(15, 10), (15, 10), (15, 10), (18, 13), (18, 13)]);
}

// The restore procedure: analytics-db, then the service's first backend reading, then the server. The reading finds no
// client event as high as the cursor and places it again, so every event recorded after the restore is counted once,
// whether its id has passed the old cursor or not.
#[tokio::test]
async fn after_a_restore_read_before_the_server_starts_every_event_recorded_since_is_counted_once()
{
    let database = Database::new().await;
    let backend = Backend::new().await;
    let store = migrated(&database).await;
    let source = BackendSource::new(
        &backend.reader,
        TimeZone::new("America/New_York".to_owned()),
    )
    .unwrap();
    let insert = |count: i64| {
        format!(
            "INSERT INTO events (ts, user_id, name) SELECT now() - interval '5 minutes', \
             '00000000-0000-0000-0000-000000000001', 'gym_set_logged' FROM generate_series(1, {count})"
        )
    };
    let mut kept = Vec::new();

    backend.run(&insert(10)).await;
    keep(&store, &source, now()).await;
    backend.run(&insert(10)).await;
    keep(&store, &source, now()).await;
    kept.push(events_kept(&database).await);
    // The backend is restored from a dump taken when it held events 1 to 10.
    backend
        .run("DELETE FROM events WHERE id > 10; SELECT setval('events_id_seq', 10)")
        .await;
    keep(&store, &source, now()).await;
    kept.push(events_kept(&database).await);
    backend.run(&insert(5)).await;
    keep(&store, &source, now()).await;
    kept.push(events_kept(&database).await);
    backend.run(&insert(15)).await;
    keep(&store, &source, now()).await;
    kept.push(events_kept(&database).await);
    backend.finish().await;
    database.finish().await;

    assert_eq!(kept, [(20, 10), (10, 10), (15, 15), (30, 30)]);
}

// A sign-up and a set logged in a day's last 100 ms, still committing as it closes, and a paid period the subscription
// feed brings hours later: the day is counted once it has settled, with all of them.
#[tokio::test]
async fn a_day_is_counted_once_it_has_settled_with_what_committed_or_arrived_for_it_after_it_closed()
 {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let store = migrated(&database).await;
    let source = BackendSource::new(
        &backend.reader,
        TimeZone::new("America/New_York".to_owned()),
    )
    .unwrap();
    let millis = |moment: &str| {
        let moment = moment.to_owned();
        let backend = &backend;
        async move {
            let mut admin = backend.admin().await;
            let at: i64 =
                sqlx::query_scalar("SELECT (extract(epoch FROM $1::timestamptz) * 1000)::bigint")
                    .bind(moment)
                    .fetch_one(&mut admin)
                    .await
                    .unwrap();
            admin.close().await.unwrap();
            at
        }
    };
    backend
        .run(
            "INSERT INTO users (id, email, created_at) VALUES \
             ('00000000-0000-0000-0000-000000000001', 'one@example.invalid', '2026-11-20T12:00:00Z')",
        )
        .await;
    // 2026-12-01 closes in New York at 05:00 UTC on 2026-12-02.
    let mut signing_up = backend.admin().await;
    let mut signup = signing_up.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO users (id, email, created_at) VALUES \
         ('00000000-0000-0000-0000-000000000002', 'two@example.invalid', '2026-12-02T04:59:59.900Z')",
    )
    .execute(&mut *signup)
    .await
    .unwrap();
    let mut logging = backend.admin().await;
    let mut set = logging.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO events (ts, user_id, name) VALUES \
         ('2026-12-02T04:59:59.900Z', '00000000-0000-0000-0000-000000000001', 'gym_set_logged')",
    )
    .execute(&mut *set)
    .await
    .unwrap();
    let mut recorded = vec![keep(&store, &source, millis("2026-12-02T05:00:00.050Z").await).await];
    signup.commit().await.unwrap();
    set.commit().await.unwrap();
    signing_up.close().await.unwrap();
    logging.close().await.unwrap();
    // A period that started at 15:00 New York time on 2026-12-01 and was refunded an hour later.
    backend
        .run(
            "INSERT INTO period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, \
             refunded_at_ms, statement_epoch, statement_seq) VALUES \
             ('00000000-0000-0000-0000-000000000011', '00000000-0000-0000-0000-000000000001', \
              (extract(epoch FROM timestamptz '2026-12-01T20:00:00Z') * 1000)::bigint, \
              (extract(epoch FROM timestamptz '2026-12-31T20:00:00Z') * 1000)::bigint, 1, \
              (extract(epoch FROM timestamptz '2026-12-01T21:00:00Z') * 1000)::bigint, 'e', 1)",
        )
        .await;
    backend
        .run(
            "INSERT INTO feedback (ts, message, context) \
             VALUES ('2026-12-02T04:59:59.900Z', 'A test of a report', 'roadmap-report')",
        )
        .await;
    recorded.push(keep(&store, &source, millis("2026-12-02T10:59:59.999Z").await).await);
    recorded.push(keep(&store, &source, millis("2026-12-02T11:00:00Z").await).await);
    let mut kept = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let counts: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT metric, subject, value FROM day_counts WHERE day = '2026-12-01' \
         ORDER BY metric COLLATE \"C\", subject COLLATE \"C\"",
    )
    .fetch_all(&mut kept)
    .await
    .unwrap();
    kept.close().await.unwrap();
    backend.finish().await;
    database.finish().await;

    let days: Vec<Option<u64>> = recorded
        .iter()
        .map(|recorded| match recorded {
            Recorded::Kept { days, .. } => Some(*days),
            Recorded::Dropped => None,
        })
        .collect();
    let row = |metric: &str, subject: Option<&str>, value: i64| {
        (metric.to_owned(), subject.map(str::to_owned), value)
    };
    assert_eq!(days, [Some(34), Some(0), Some(1)]);
    assert_eq!(
        counts,
        [
            row("accounts.active", Some("gym"), 1),
            row("accounts.active", Some("journal"), 0),
            row("accounts.active", Some("roadmap"), 0),
            row("accounts.created", None, 1),
            row("feedback.kept", Some("coach-answer"), 0),
            row("feedback.kept", Some("other"), 0),
            row("feedback.kept", Some("roadmap-report"), 1),
            row("one.periods_refunded", None, 1),
            row("one.periods_started", None, 1),
        ]
    );
}

// Readings after a gap longer than DAYS_BACK, then with the clock moved back: each day is kept once, and what each reading
// says it kept is what it added.
#[tokio::test]
async fn days_counted_after_a_long_gap_and_a_clock_moved_back_are_kept_once_and_said_kept_as_they_are()
 {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let store = migrated(&database).await;
    let source = BackendSource::new(
        &backend.reader,
        TimeZone::new("America/New_York".to_owned()),
    )
    .unwrap();
    let day_rows = || {
        let database = &database;
        async move {
            let mut store = sqlx::PgConnection::connect(&database.url).await.unwrap();
            let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM day_counts")
                .fetch_one(&mut store)
                .await
                .unwrap();
            store.close().await.unwrap();
            rows
        }
    };
    let mut said = Vec::new();
    let mut added = Vec::new();
    // Noon in New York on 2026-06-01, fifty days on, then back to forty and twenty days on.
    for noon in [
        "2026-06-01T16:00:00Z",
        "2026-07-21T16:00:00Z",
        "2026-07-11T16:00:00Z",
        "2026-06-21T16:00:00Z",
    ] {
        let mut admin = backend.admin().await;
        let at: i64 =
            sqlx::query_scalar("SELECT (extract(epoch FROM $1::timestamptz) * 1000)::bigint")
                .bind(noon)
                .fetch_one(&mut admin)
                .await
                .unwrap();
        admin.close().await.unwrap();
        let before = day_rows().await;
        match keep(&store, &source, at).await {
            Recorded::Kept { days, .. } => said.push(days),
            Recorded::Dropped => panic!("a reading under a held lock is kept"),
        }
        added.push(u64::try_from((day_rows().await - before) / 9).unwrap());
    }
    let mut kept = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let (rows, days, first, last): (i64, i64, String, String) = sqlx::query_as(
        "SELECT count(*), count(DISTINCT day), min(day)::text, max(day)::text FROM day_counts",
    )
    .fetch_one(&mut kept)
    .await
    .unwrap();
    kept.close().await.unwrap();
    backend.finish().await;
    database.finish().await;

    assert_eq!(said, [35, 35, 10, 5]);
    assert_eq!(said, added);
    assert_eq!(
        (rows, days, first.as_str(), last.as_str()),
        (85 * 9, 85, "2026-04-27", "2026-07-20")
    );
}

// The store holds 35 days later than the backend's today, as after the clock moved back, and one of the days the reading
// counts: the reading counts every settled day back and keeps all but that one, and its line says what it kept.
#[tokio::test]
async fn a_reading_logs_the_samples_and_days_it_kept_not_those_it_read() {
    let database = Database::new().await;
    let backend = Backend::new().await;
    let (lines, _logs, _transport) = capture();
    let store = migrated(&database).await;
    let mut admin = backend.admin().await;
    let settled: bool = sqlx::query_scalar(
        "SELECT now() >= (date_trunc('day', now() AT TIME ZONE 'America/New_York') + interval '6 hours') \
         AT TIME ZONE 'America/New_York'",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let today: i32 = sqlx::query_scalar(
        "SELECT (now() AT TIME ZONE 'America/New_York')::date - date '1970-01-01'",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let mut kept = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query(
        "INSERT INTO day_counts (day, metric, subject, value, closes_at_ms, read_at_ms) \
         SELECT date '1970-01-01' + day, 'accounts.created', NULL, 0, 0, 0 FROM unnest($1::int4[]) AS day",
    )
    .bind((today + 1..=today + 35).collect::<Vec<i32>>())
    .execute(&mut kept)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO day_counts (day, metric, subject, value, closes_at_ms, read_at_ms) \
         SELECT date '1970-01-01' + $1, metric, subject, 0, 0, 0 FROM (VALUES ('accounts.created', NULL), \
         ('accounts.active', 'roadmap'), ('accounts.active', 'journal'), ('accounts.active', 'gym'), \
         ('one.periods_started', NULL), ('one.periods_refunded', NULL), ('feedback.kept', 'roadmap-report'), \
         ('feedback.kept', 'coach-answer'), ('feedback.kept', 'other')) AS held (metric, subject)",
    )
    .bind(today - 2)
    .execute(&mut kept)
    .await
    .unwrap();
    kept.close().await.unwrap();
    let health = std::env::temp_dir().join(unique("analytics_health"));
    let stop = CancellationToken::new();
    let service = tokio::spawn(
        Service {
            store,
            ai: None,
            backend: Some(
                BackendSource::new(
                    &backend.reader,
                    TimeZone::new("America/New_York".to_owned()),
                )
                .unwrap(),
            ),
            rules: Rules::default(),
            sink: None,
            report: None,
            pace: Pace {
                read_backend: Duration::from_secs(60),
                ..pace()
            },
            health: Health::at(health.clone()),
        }
        .run(stop.clone()),
    );
    until("the backend is read", Duration::from_secs(10), || {
        reads(&lines, "backend").len() == 1
    })
    .await;
    stop.cancel();
    let ended = service.await.unwrap();
    std::fs::remove_file(health).unwrap();
    backend.finish().await;
    database.finish().await;

    // Every settled day back but the one already held: 34 or, before 06:00 in New York, 33.
    let days: u64 = if settled { 34 } else { 33 };
    assert_eq!(ended, Ok(()));
    assert_eq!(
        reads(&lines, "backend"),
        [
            json!({"level": "INFO", "message": "read", "operation": "source.read", "product": "analytics",
                "door": "poll", "source": "backend", "outcome": "ok", "samples": 1 + 9 * days, "days": days})
        ]
    );
}
