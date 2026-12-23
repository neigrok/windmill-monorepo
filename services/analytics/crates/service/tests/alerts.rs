#[path = "../../telegram/tests/support/fake_bot_api.rs"]
mod fake_bot_api;
mod support;

use analytics_domain::{Backoff, CLEAR_AFTER, UNSENT_AFTER};
use analytics_service::cycle::Health;
use analytics_service::{Pace, Service, rules_file, telemetry, unix_now};
use analytics_sources::{AiSource, ReaderSecret};
use analytics_storage::Store;
use analytics_telegram::Telegram;
use fake_bot_api::FakeBotApi;
use serde_json::{Value, json};
use sqlx::Connection;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use support::{Database, FakeDoor, Lines, unique};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;

// The AI's budgets with the free day's pool at `used` percent of its $5 limit, all of it spent, and the free month's at
// `month` percent of its $100.
fn ledger(used: u32, month: u32) -> Value {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let hour = 3_600_000;
    let budget = |id, kind, limit: u32, used: u32| {
        json!({"id": id, "kind": kind, "period": {"start": now - hour, "end": now + 10 * hour},
               "limit": limit.to_string(), "spent": format!("{}", f64::from(limit * used) / 100.0), "held": "0"})
    };
    json!({
        "budgets": [budget(1, "free_day", 5, used), budget(2, "free_month", 100, month)],
        "fuses": [
            {"provider": "anthropic", "spent": "0", "limit": "20", "paused": false},
            {"provider": "openai", "spent": "0", "limit": "20", "paused": false},
        ],
        "backgroundHour": {"spent": "0", "held": "0", "limit": "1"},
    })
}

const LEVELS: &str = r#"
[[rules]]
id = "ai.free_day.level"
kind = "level"
metric = "ai.pool.spent"
subject = "free_day"
warning = 80
critical = 95

[[rules]]
id = "ai.free_month.level"
kind = "level"
metric = "ai.pool.spent"
subject = "free_month"
warning = 80
critical = 95
"#;

// The sender's own clock wakes it every 5 s, so in a test its passes are woken by what changed.
fn pace() -> Pace {
    Pace {
        cycle: Duration::from_secs(5),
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

// The service in this process, reading the fake door and sending to `sink`, its lines captured.
struct Running {
    lines: Lines,
    stop: CancellationToken,
    service: JoinHandle<Result<(), &'static str>>,
    _logs: tracing::subscriber::DefaultGuard,
}

impl Running {
    // A chat the test gives is already told that the service writes to it, so the first message the test sees is its
    // alert's.
    async fn start(
        database: &Database,
        door: &FakeDoor,
        secret: &str,
        sink: Option<Telegram>,
        pace: Pace,
    ) -> Self {
        if let Some(telegram) = &sink {
            tell(database, telegram).await;
        }
        Self::untold(database, door, secret, sink, pace)
    }

    // The service as it starts on a chat not yet told that it writes to it, judging the free pools' levels.
    fn untold(
        database: &Database,
        door: &FakeDoor,
        secret: &str,
        sink: Option<Telegram>,
        pace: Pace,
    ) -> Self {
        Self::serve(Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret.to_owned())).unwrap()),
            backend: None,
            rules: rules_file::parse(LEVELS).unwrap(),
            sink,
            report: None,
            pace,
            health: Health::at(std::env::temp_dir().join(unique("analytics_health"))),
        })
    }

    fn serve(service: Service) -> Self {
        let lines = Lines::default();
        let writer = lines.clone();
        let logs = tracing::subscriber::set_default(
            tracing_subscriber::registry()
                .with(filter_fn(|metadata| {
                    telemetry::is_service_target(metadata.target())
                }))
                .with(telemetry::json_lines(move || writer.clone())),
        );
        let stop = CancellationToken::new();
        Self {
            lines,
            service: tokio::spawn(service.run(stop.clone())),
            stop,
            _logs: logs,
        }
    }

    fn operations(&self, operation: &str) -> Vec<Value> {
        self.lines
            .parsed()
            .into_iter()
            .filter(|line| line["operation"] == operation)
            .collect()
    }

    async fn until(&self, what: &str, operation: &str, count: usize) {
        self.wait(what, || self.operations(operation).len() >= count)
            .await;
    }

    async fn sent(&self, what: &str, count: usize) {
        self.wait(what, || self.sends() >= count).await;
    }

    // The messages sent, not counting the sends the sink refused.
    fn sends(&self) -> usize {
        self.operations("sink.send")
            .iter()
            .filter(|line| line["outcome"] == "sent")
            .count()
    }

    // A wait that ends in 20 s, long enough for anything but a flag's minute.
    async fn wait(&self, what: &str, done: impl Fn() -> bool) {
        self.within(what, Duration::from_secs(20), done).await;
    }

    // A wait that ends in `bound`, and then fails with every line the service wrote.
    async fn within(&self, what: &str, bound: Duration, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < bound,
                "{what} did not happen within {bound:?}:\n{}",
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

// A message the fake was given: the message it edits, its first line, whether it rang, and the alert its button
// acknowledges; a message sent anew edits none and says whether it rang, an edit says neither.
#[derive(Debug, PartialEq)]
struct Given {
    edits: Option<i64>,
    head: String,
    rang: Option<bool>,
    button: Option<String>,
}

impl Given {
    fn send(head: String, rang: bool, button: Option<&str>) -> Self {
        Self {
            edits: None,
            head,
            rang: Some(rang),
            button: button.map(str::to_owned),
        }
    }

    fn edit(message: i64, head: String) -> Self {
        Self {
            edits: Some(message),
            head,
            rang: None,
            button: None,
        }
    }

    fn all(fake: &FakeBotApi) -> Vec<Self> {
        fake.requests()
            .into_iter()
            .filter(|(method, _)| method == "sendMessage" || method == "editMessageText")
            .map(|(_, body)| Self {
                edits: body["message_id"].as_i64(),
                head: body["text"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned(),
                rang: body["disable_notification"].as_bool().map(|quiet| !quiet),
                button: body["reply_markup"]["inline_keyboard"][0][0]["callback_data"]
                    .as_str()
                    .map(str::to_owned),
            })
            .collect()
    }
}

// Migrates the store and keeps the chat `telegram` writes to as told that the service writes to it.
async fn tell(database: &Database, telegram: &Telegram) {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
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

// Until the store records what was last sent for every alert as `state`: a send's line is written before its record.
async fn recorded(database: &Database, state: &str) {
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let started = Instant::now();
    loop {
        let (alerts, others): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE sent_state IS DISTINCT FROM $1) FROM alerts",
        )
        .bind(state)
        .fetch_one(&mut admin)
        .await
        .unwrap();
        if alerts > 0 && others == 0 {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{others} of {alerts} alerts were not recorded {state} within 20 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    admin.close().await.unwrap();
}

// Until the service has recorded `chats` chats as told, bounded.
async fn told(database: &Database, chats: i64) {
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let started = Instant::now();
    loop {
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM telegram_connected")
            .fetch_one(&mut admin)
            .await
            .unwrap();
        if kept == chats {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{kept} chats told, not {chats}, within 20 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    admin.close().await.unwrap();
}

fn press(update: i64, message: i64, alert: &str) -> Value {
    json!({
        "update_id": update,
        "callback_query": {
            "id": format!("q{update}"),
            "from": {"id": FakeBotApi::OWNER, "is_bot": false, "first_name": "Owner"},
            "message": {"message_id": message, "date": 1, "chat": {"id": FakeBotApi::CHAT, "type": "private"}, "text": "an alert"},
            "chat_instance": "instance",
            "data": alert
        }
    })
}

fn head(severity: &str) -> String {
    format!("<b>{severity}</b> · <code>ai.free_day.level</code>")
}

#[tokio::test]
async fn an_alert_opened_by_a_reading_is_sent_acknowledged_from_its_button_edited_and_resolved_with_one_quiet_message()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(10, 10));
    let fake = FakeBotApi::start();
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running
        .until("a quiet reading is judged", "rules.evaluate", 1)
        .await;
    door.answer(&ledger(96, 10));
    running.until("the critical is sent", "sink.send", 1).await;
    fake.push(press(1, 501, "1"));
    running
        .until("the press is taken", "alert.acknowledge", 1)
        .await;
    running
        .until("the acknowledgement is edited in", "sink.edit", 1)
        .await;
    door.answer(&ledger(20, 10));
    running
        .until("the resolution is sent", "sink.send", 2)
        .await;
    recorded(&database, "resolved").await;
    let lines = running.stop().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let row: (String, Option<i64>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT sent_state, message_id, acknowledged_severity, peak FROM alerts WHERE id = 1",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let shown: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT alert, message_id, severity FROM alert_messages")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    let offset: i64 = sqlx::query_scalar("SELECT next_update FROM telegram_offset")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();

    assert_eq!(
        Given::all(&fake),
        [
            Given::send(head("Critical"), true, Some("1")),
            Given::edit(501, head("Critical")),
            Given::edit(501, head("Resolved")),
            Given::send(head("Resolved"), false, None),
        ]
    );
    assert_eq!(
        row,
        (
            "resolved".to_owned(),
            Some(501),
            Some("critical".to_owned()),
            Some("critical".to_owned())
        )
    );
    assert_eq!(shown, [(1, 501, "critical".to_owned())]);
    assert_eq!(offset, 2);
    let parsed = lines.parsed();
    // Every line of a call to the sink names its door, alert, kind, severity and sound at its top level.
    let named = |operation: &str| {
        parsed
            .iter()
            .filter(|line| line["operation"] == operation)
            .map(|line| {
                let mut named = line.clone();
                for noise in ["timestamp", "level", "fields", "duration_ms", "message"] {
                    named.as_object_mut().unwrap().remove(noise);
                }
                assert!(line["duration_ms"].is_u64(), "{line}");
                named
            })
            .collect::<Vec<_>>()
    };
    let at = |operation: &str, door: &str, kind: &str, loud: bool, outcome: &str| {
        json!({"operation": operation, "product": "analytics", "door": door, "alert": 1, "kind": kind,
               "severity": "critical", "loud": loud, "outcome": outcome})
    };
    assert_eq!(
        named("sink.send"),
        [
            at("sink.send", "poll", "new", true, "sent"),
            at("sink.send", "poll", "resolution", false, "sent"),
        ]
    );
    assert_eq!(
        named("sink.edit"),
        [
            at("sink.edit", "telegram", "edit", false, "edited"),
            at("sink.edit", "poll", "resolution", false, "edited"),
        ]
    );
    let alert_lines: Vec<(Value, Value, Value, Value)> = parsed
        .iter()
        .filter(|line| line["operation"].as_str().unwrap().starts_with("alert."))
        .map(|line| {
            (
                line["operation"].clone(),
                line["door"].clone(),
                line["severity"].clone(),
                line["outcome"]
                    .clone()
                    .as_str()
                    .map_or(line["reason"].clone(), |outcome| json!(outcome)),
            )
        })
        .collect();
    assert_eq!(
        alert_lines,
        [
            (
                json!("alert.open"),
                json!("poll"),
                json!("critical"),
                Value::Null
            ),
            (
                json!("alert.acknowledge"),
                json!("telegram"),
                json!("critical"),
                json!("acknowledged")
            ),
            (
                json!("alert.resolve"),
                json!("poll"),
                json!("critical"),
                json!("clear")
            ),
        ]
    );
    let text = lines.text();
    for private in [
        FakeBotApi::TOKEN,
        &FakeBotApi::CHAT.to_string()[1..],
        &FakeBotApi::OWNER.to_string(),
        "Used:",
        "Owner",
        &secret,
    ] {
        assert!(!text.contains(private), "the lines hold {private}:\n{text}");
    }
    database.finish().await;
}

// The catalog as the image ships it, judged after each reading of the AI source alone, so `one.refund`, which reads the
// backend, is never judged here. Every pool it watches goes over its share and both fuses pause; the owner presses each
// critical; then the pools fall to a few percent and the fuses close.
#[tokio::test]
async fn every_ai_alert_of_the_shipped_catalog_reaches_the_bot_as_ruled_is_acknowledged_and_resolves()
 {
    // A message shows an instant of its own UTC day by its time alone, so a run that would cross midnight starts after it.
    let day = 86_400_000;
    let to_midnight = day - unix_now().0.rem_euclid(day);
    if to_midnight < 180_000 {
        tokio::time::sleep(Duration::from_millis(to_midnight as u64 + 1_000)).await;
    }
    // Every period ends a day and half an hour on, so each message says its pool resets `in 1 d 0 h`.
    let period_end = unix_now().0 + day + 1_800_000;
    // The AI's budgets with each pool the catalog watches at `used` percent of its limit in services/ai/config/tiers.toml,
    // and both providers' fuses past the $20 hourly cap there and paused, or closed.
    let budgets = |used: u32, paused: bool| {
        let budget = |id, kind, limit: u32| {
            json!({"id": id, "kind": kind, "period": {"start": period_end - 2 * day, "end": period_end},
                   "limit": limit.to_string(), "spent": format!("{}", f64::from(limit * used) / 100.0), "held": "0"})
        };
        let fuse = |provider| match paused {
            true => {
                json!({"provider": provider, "spent": "20.000000001", "limit": "20", "paused": true})
            }
            false => json!({"provider": provider, "spent": "0", "limit": "20", "paused": false}),
        };
        json!({
            "budgets": [budget(1, "free_day", 5), budget(2, "free_month", 100), budget(3, "background_month", 30)],
            "fuses": [fuse("anthropic"), fuse("openai")],
            "backgroundHour": {"spent": "0", "held": "0", "limit": "1"},
        })
    };
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &budgets(96, true));
    let fake = FakeBotApi::start();
    let telegram = fake.telegram();
    tell(&database, &telegram).await;
    let running = Running::serve(Service {
        store: Store::new(&database.url).unwrap(),
        ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret.clone())).unwrap()),
        backend: None,
        rules: rules_file::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/rules.toml"),
        )
        .unwrap(),
        sink: Some(telegram),
        report: None,
        // Nothing here waits on a statement's deadline, so a statement slowed by a loaded machine keeps the lock.
        pace: Pace {
            statement: Duration::from_secs(10),
            ..pace()
        },
        health: Health::at(std::env::temp_dir().join(unique("analytics_health"))),
    });

    // A fuse's alert opens once the fuse has been paused for its rule's minute less FLAG_TOLERANCE: half a minute.
    running
        .within("the five alerts open", Duration::from_secs(60), || {
            running.operations("alert.open").len() >= 5
        })
        .await;
    running.sent("the five are sent", 5).await;
    recorded(&database, "open").await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    // The message each alert was sent as, which its button's press names and its edits edit.
    let messages: Vec<(i64, i64)> = sqlx::query_as("SELECT id, message_id FROM alerts ORDER BY id")
        .fetch_all(&mut admin)
        .await
        .unwrap();
    let ids: Vec<i64> = messages.iter().map(|(alert, _)| *alert).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    let message_of = |alert: usize| messages[alert - 1].1;
    for (update, alert) in [(1, 1), (2, 2), (3, 4), (4, 5)] {
        fake.push(press(update, message_of(alert), &alert.to_string()));
    }
    running
        .until("each critical is acknowledged", "alert.acknowledge", 4)
        .await;
    running
        .until("each acknowledgement is edited in", "sink.edit", 4)
        .await;
    door.answer(&budgets(4, false));
    // Telegram takes a message a second from the service (spec §8), and each of the five resolutions is an edit and a
    // message: ten calls, after the three readings that clear them.
    let paced = Duration::from_secs(1) * 10;
    running
        .within(
            "each resolution is sent",
            paced + Duration::from_secs(20),
            || running.sends() >= 10,
        )
        .await;
    recorded(&database, "resolved").await;
    let lines = running.stop().await;
    // A lost lock, a failed statement or a failed reading skips or resends what the assertions below hold, so it fails
    // here, by its cause.
    let hiccups: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| {
            let operation = line["operation"].as_str().unwrap();
            operation == "lock.lost"
                || line["outcome"] == "dropped"
                || (operation.starts_with("store.") && line.get("cause").is_some())
                || (operation == "source.read" && line["outcome"] != "ok")
        })
        .collect();
    assert_eq!(hiccups, Vec::<Value>::new());
    // Each alert's instants: when it opened and resolved, then as its messages show them, with the last reading it judged.
    let alerts: Vec<(i64, i64, String, Option<String>, String, String)> = sqlx::query_as(
        "SELECT opened_at_ms, resolved_at_ms, \
         to_char(to_timestamp(opened_at_ms / 1000.0) AT TIME ZONE 'UTC', 'HH24:MI') || ' UTC', \
         to_char(to_timestamp(acknowledged_at_ms / 1000.0) AT TIME ZONE 'UTC', 'HH24:MI') || ' UTC', \
         to_char(to_timestamp(resolved_at_ms / 1000.0) AT TIME ZONE 'UTC', 'HH24:MI') || ' UTC', \
         to_char(to_timestamp(read_at_ms / 1000.0) AT TIME ZONE 'UTC', 'HH24:MI') || ' UTC' \
         FROM alerts ORDER BY id",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let readings: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT read_at_ms FROM samples ORDER BY 1")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    let (paused_first, paused_last): (i64, i64) = sqlx::query_as(
        "SELECT min(read_at_ms), max(read_at_ms) FROM samples WHERE metric = 'ai.fuse.paused' AND value = 1",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    let resets: String = sqlx::query_scalar(
        "SELECT to_char(to_timestamp($1::bigint / 1000.0) AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') || ' UTC'",
    )
    .bind(period_end)
    .fetch_one(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();

    // Which kept readings the service evaluated: a reading's `source.read` line comes before the `rules.evaluate` of its
    // evaluation, in the order the store kept them, and the reading kept as the service stopped may have neither.
    let mut evaluations: Vec<bool> = Vec::new();
    for line in lines.parsed() {
        match line["operation"].as_str().unwrap() {
            "source.read" => evaluations.push(false),
            "rules.evaluate" => {
                *evaluations
                    .last_mut()
                    .expect("a reading's line comes before its evaluation's") =
                    line["outcome"] == "ok"
            }
            _ => {}
        }
    }
    assert!(
        (evaluations.len()..=evaluations.len() + 1).contains(&readings.len()),
        "{} readings kept, {} read",
        readings.len(),
        evaluations.len()
    );
    let evaluated: Vec<i64> = readings
        .iter()
        .zip(&evaluations)
        .filter(|(_, evaluated)| **evaluated)
        .map(|(at, _)| *at)
        .collect();
    // The pools' alerts open at the first reading evaluated, over their shares from the start, and the fuses' at the
    // first evaluated that finds them paused half a minute, a flag holding from the first reading kept with it up; each
    // resolves at the CLEAR_AFTER-th reading evaluated after the last that fired it.
    let fuses_open = evaluated
        .iter()
        .copied()
        .find(|at| at - paused_first >= 30_000)
        .unwrap();
    let cleared = evaluated
        .iter()
        .copied()
        .filter(|at| *at > paused_last)
        .nth(usize::from(CLEAR_AFTER) - 1)
        .unwrap();
    let lived: Vec<(i64, i64)> = alerts
        .iter()
        .map(|(opened, resolved, ..)| (*opened, *resolved))
        .collect();
    assert_eq!(
        lived,
        [
            (evaluated[0], cleared),
            (evaluated[0], cleared),
            (evaluated[0], cleared),
            (fuses_open, cleared),
            (fuses_open, cleared)
        ]
    );
    // Each alert by its id: its rule, the metric and subject it watches, its severity, and for a pool what the reading
    // that fired it showed and what the last before its resolution did.
    let pool = |spent: &str, limit: &str, share: u32| {
        format!(
            "Used: {spent} of {limit} ({share}%)\nSpent: {spent}, held: $0.00\nResets: in 1 d 0 h ({resets})\n"
        )
    };
    let watched = [
        (
            "ai.free_day.level",
            "ai.pool.spent",
            "free_day",
            "Critical",
            pool("$4.80", "$5.00", 96),
            pool("$0.20", "$5.00", 4),
        ),
        (
            "ai.free_month.level",
            "ai.pool.spent",
            "free_month",
            "Critical",
            pool("$96.00", "$100.00", 96),
            pool("$4.00", "$100.00", 4),
        ),
        (
            "ai.background_month.level",
            "ai.pool.spent",
            "background_month",
            "Warning",
            pool("$28.80", "$30.00", 96),
            pool("$1.20", "$30.00", 4),
        ),
        (
            "ai.fuse.open",
            "ai.fuse.paused",
            "anthropic",
            "Critical",
            String::new(),
            String::new(),
        ),
        (
            "ai.fuse.open",
            "ai.fuse.paused",
            "openai",
            "Critical",
            String::new(),
            String::new(),
        ),
    ];
    #[derive(Clone, Copy)]
    enum Shown {
        Opened,
        Acknowledged,
        Resolved,
        ResolvedQuietly,
    }
    // A message the bot was given for an alert, as its request carries it; an edit edits the message the alert was sent
    // as.
    let message = |alert: usize, shown: Shown, read: &str| {
        let (rule, metric, subject, severity, fired, last) = &watched[alert - 1];
        let (_, _, opened, acknowledged, resolved, judged) = &alerts[alert - 1];
        let head =
            |head: &str| format!("<b>{head}</b> · <code>{rule}</code>\n{metric} · {subject}\n");
        let reached = severity.to_lowercase();
        let acknowledged = acknowledged
            .as_ref()
            .map_or(String::new(), |at| format!("\nAcknowledged: {at}"));
        let text = match shown {
            Shown::Opened => format!("{}{fired}Read: {read}\nOpened: {opened}", head(severity)),
            Shown::Acknowledged => format!(
                "{}{fired}Read: {read}\nOpened: {opened}{acknowledged}",
                head(severity)
            ),
            Shown::Resolved => format!(
                "{}{last}Read: {judged}\nOpened: {opened}{acknowledged}\nResolved: {resolved}, reached {reached}",
                head("Resolved")
            ),
            Shown::ResolvedQuietly => format!(
                "{}Reached: {reached}\nOpened: {opened}\nResolved: {resolved}",
                head("Resolved")
            ),
        };
        let button = json!({"inline_keyboard": [[{"text": "Acknowledge", "callback_data": alert.to_string()}]]});
        let (method, body) = match shown {
            Shown::Opened => (
                "sendMessage",
                json!({"chat_id": FakeBotApi::CHAT, "text": text, "parse_mode": "HTML",
                       "disable_notification": *severity == "Warning", "reply_markup": button}),
            ),
            Shown::Acknowledged | Shown::Resolved => (
                "editMessageText",
                json!({"chat_id": FakeBotApi::CHAT, "text": text, "parse_mode": "HTML", "message_id": message_of(alert)}),
            ),
            Shown::ResolvedQuietly => (
                "sendMessage",
                json!({"chat_id": FakeBotApi::CHAT, "text": text, "parse_mode": "HTML", "disable_notification": true}),
            ),
        };
        (method.to_owned(), body)
    };
    // The five open and are sent, the pools' first; each critical's press is edited in; then each resolution edits its
    // alert's message and says so in a quiet one of its own.
    let story = [
        (1, Shown::Opened),
        (2, Shown::Opened),
        (3, Shown::Opened),
        (4, Shown::Opened),
        (5, Shown::Opened),
        (1, Shown::Acknowledged),
        (2, Shown::Acknowledged),
        (4, Shown::Acknowledged),
        (5, Shown::Acknowledged),
        (1, Shown::Resolved),
        (1, Shown::ResolvedQuietly),
        (2, Shown::Resolved),
        (2, Shown::ResolvedQuietly),
        (3, Shown::Resolved),
        (3, Shown::ResolvedQuietly),
        (4, Shown::Resolved),
        (4, Shown::ResolvedQuietly),
        (5, Shown::Resolved),
        (5, Shown::ResolvedQuietly),
    ];
    let given: Vec<(String, Value)> = fake
        .requests()
        .into_iter()
        .filter(|(method, _)| method == "sendMessage" || method == "editMessageText")
        .collect();
    // The reading an alert's message shows before it resolves is the latest it judged when the sender made the message,
    // which a reading each 100 ms moves on: one from the alert's opening to the last reading it judged.
    let read = |index: usize, alert: usize| {
        let (_, _, opened, _, _, judged) = &alerts[alert - 1];
        given
            .get(index)
            .and_then(|(_, body)| body["text"].as_str())
            .and_then(|text| text.lines().find_map(|line| line.strip_prefix("Read: ")))
            .filter(|read| (opened.as_str()..=judged.as_str()).contains(read))
            .unwrap_or("a reading the alert did not judge")
            .to_owned()
    };
    let expected: Vec<(String, Value)> = story
        .iter()
        .enumerate()
        .map(|(index, &(alert, shown))| message(alert, shown, &read(index, alert)))
        .collect();
    assert_eq!(given, expected);
    let answers: Vec<Value> = fake
        .requests()
        .into_iter()
        .filter(|(method, _)| method == "answerCallbackQuery")
        .map(|(_, body)| body)
        .collect();
    assert_eq!(
        answers,
        ["q1", "q2", "q3", "q4"].map(|query| json!({"callback_query_id": query}))
    );
    let line = |operation: &str, door: &str, alert: usize, ended: Value| {
        let (rule, metric, subject, severity, ..) = &watched[alert - 1];
        let mut line = json!({"operation": operation, "product": "analytics", "door": door, "alert": alert,
                              "rule": rule, "metric": metric, "subject": subject, "severity": severity.to_lowercase()});
        line.as_object_mut()
            .unwrap()
            .extend(ended.as_object().unwrap().clone());
        line
    };
    let lifecycle: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"].as_str().unwrap().starts_with("alert."))
        .map(|mut line| {
            for noise in ["timestamp", "level", "message", "duration_ms"] {
                line.as_object_mut().unwrap().remove(noise);
            }
            line
        })
        .collect();
    let opened = [1, 2, 3, 4, 5].map(|alert| line("alert.open", "poll", alert, json!({})));
    let acknowledged = [1, 2, 4, 5].map(|alert| {
        line(
            "alert.acknowledge",
            "telegram",
            alert,
            json!({"outcome": "acknowledged"}),
        )
    });
    let resolved = [1, 2, 3, 4, 5]
        .map(|alert| line("alert.resolve", "poll", alert, json!({"reason": "clear"})));
    assert_eq!(lifecycle, [&opened[..], &acknowledged, &resolved].concat());
    let text = lines.text();
    let chat = FakeBotApi::CHAT.to_string();
    let owner = FakeBotApi::OWNER.to_string();
    let texts = given
        .iter()
        .flat_map(|(_, body)| body["text"].as_str().unwrap().lines());
    for private in [FakeBotApi::TOKEN, &chat[1..], &owner, &secret]
        .into_iter()
        .chain(texts)
    {
        assert!(!text.contains(private), "the lines hold {private}:\n{text}");
    }
    database.finish().await;
}

#[tokio::test]
async fn while_telegram_is_down_an_alert_that_opened_rose_and_resolved_is_sent_once_as_resolved_at_its_highest_severity()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(85, 10));
    let fake = FakeBotApi::start();
    for _ in 0..1000 {
        fake.reply(
            "sendMessage",
            502,
            r#"{"ok":false,"error_code":502,"description":"Bad Gateway"}"#,
        );
    }
    let pace = Pace {
        unsent_after: Duration::from_millis(300),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;

    running.until("a send is refused", "sink.telegram", 1).await;
    door.answer(&ledger(96, 10));
    running.until("it rises", "alert.escalate", 1).await;
    running
        .until("the change waits unsent", "sink.unsent", 1)
        .await;
    door.answer(&ledger(20, 10));
    running.until("it resolves", "alert.resolve", 1).await;
    // A refused pass ends, so the second refusal after the resolution is a pass that loaded the alert resolved.
    let refusals = running.operations("sink.telegram").len();
    running
        .until(
            "a pass after the resolution is refused",
            "sink.telegram",
            refusals + 2,
        )
        .await;
    let refused = fake.requests().len();
    fake.heal();
    running.sent("the collapse is sent", 1).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let lines = running.stop().await;

    let after: Vec<_> = fake.requests()[refused..]
        .iter()
        .filter(|(method, _)| method != "getUpdates" && method != "deleteWebhook")
        .map(|(method, body)| {
            (
                method.clone(),
                body["text"].as_str().unwrap().to_owned(),
                body["disable_notification"].clone(),
            )
        })
        .collect();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].0, "sendMessage");
    assert!(
        after[0].1.starts_with(&format!(
            "{}\nai.pool.spent · free_day\nReached: critical\n",
            head("Resolved")
        )),
        "{}",
        after[0].1
    );
    assert_eq!(after[0].2, json!(true));
    let unsent = &lines
        .parsed()
        .into_iter()
        .find(|line| line["operation"] == "sink.unsent")
        .unwrap();
    assert_eq!(
        (
            unsent["level"].clone(),
            unsent["unsent"].clone(),
            unsent["cause"].clone()
        ),
        (json!("WARN"), json!(1), json!("status_502"))
    );
    let refusals: Vec<(Value, Value)> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "sink.telegram")
        .map(|line| (line["scope"].clone(), line["cause"].clone()))
        .collect();
    assert!(
        refusals
            .iter()
            .all(|refusal| *refusal == (json!("sink"), json!("status_502")))
    );
    database.finish().await;
}

#[tokio::test]
async fn one_alerts_message_refused_as_too_long_does_not_keep_another_alerts_from_being_delivered()
{
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(85, 85));
    let fake = FakeBotApi::start();
    fake.reply(
        "sendMessage",
        400,
        r#"{"ok":false,"error_code":400,"description":"Bad Request: message is too long"}"#,
    );
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running.until("both are delivered", "sink.send", 3).await;
    let lines = running.stop().await;

    let buttons: Vec<Option<String>> = Given::all(&fake)
        .into_iter()
        .map(|given| given.button)
        .collect();
    assert_eq!(
        buttons,
        [Some("1".into()), Some("2".into()), Some("1".into())]
    );
    let refusals: Vec<(Value, Value)> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "sink.telegram")
        .map(|line| (line["scope"].clone(), line["cause"].clone()))
        .collect();
    assert_eq!(refusals, [(json!("message"), json!("too_long"))]);
    database.finish().await;
}

#[tokio::test]
async fn a_repeated_press_changes_nothing_an_edit_whose_message_is_gone_is_sent_anew_and_a_resolutions_is_not()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let gone =
        r#"{"ok":false,"error_code":400,"description":"Bad Request: message to edit not found"}"#;
    fake.reply("editMessageText", 400, gone);
    fake.reply("editMessageText", 400, gone);
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running.until("the critical is sent", "sink.send", 1).await;
    fake.push(press(1, 501, "1"));
    running
        .until("the acknowledgement is sent anew", "sink.send", 2)
        .await;
    fake.push(press(2, 501, "1"));
    fake.push(press(3, 777, "1"));
    fake.push(press(4, 501, "9"));
    running
        .until("the presses are taken", "alert.acknowledge", 4)
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let before_resolving = Given::all(&fake).len();
    let acknowledged_at: i64 = {
        let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
        sqlx::query_scalar("SELECT acknowledged_at_ms FROM alerts WHERE id = 1")
            .fetch_one(&mut admin)
            .await
            .unwrap()
    };
    door.answer(&ledger(20, 10));
    running
        .until("the resolution is sent", "sink.send", 3)
        .await;
    recorded(&database, "resolved").await;
    let lines = running.stop().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let row: (i64, String, Option<i64>) = sqlx::query_as(
        "SELECT acknowledged_at_ms, sent_state, message_id FROM alerts WHERE id = 1",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();

    assert_eq!(before_resolving, 3);
    assert_eq!(
        Given::all(&fake),
        [
            Given::send(head("Critical"), true, Some("1")),
            Given::edit(501, head("Critical")),
            Given::send(head("Critical"), false, None),
            Given::edit(502, head("Resolved")),
            Given::send(head("Resolved"), false, None),
        ]
    );
    assert_eq!(row, (acknowledged_at, "resolved".to_owned(), Some(502)));
    let outcomes: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "alert.acknowledge")
        .map(|line| line["outcome"].clone())
        .collect();
    assert_eq!(
        outcomes,
        [
            json!("acknowledged"),
            json!("covered"),
            json!("unknown_message"),
            json!("unknown_alert")
        ]
    );
    database.finish().await;
}

#[tokio::test]
async fn failed_sends_are_retried_after_a_backoff_that_doubles_to_its_most() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(85, 10));
    let fake = FakeBotApi::start();
    for _ in 0..4 {
        fake.reply(
            "sendMessage",
            500,
            r#"{"ok":false,"error_code":500,"description":"Internal"}"#,
        );
    }
    let pace = Pace {
        backoff: Backoff {
            first: Duration::from_millis(1_100),
            most: Duration::from_millis(3_000),
        },
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;

    running.until("the warning is sent", "sink.send", 5).await;
    running.stop().await;

    let sends: Vec<Instant> = fake
        .arrivals()
        .into_iter()
        .filter(|(method, _)| method == "sendMessage")
        .map(|(_, at)| at)
        .collect();
    let waited: Vec<u128> = sends
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_millis())
        .collect();
    // Each wait is its backoff, 1.1 s, 2.2 s, then 3 s twice, and a pass's time on a loaded machine: under 750 ms more, so
    // no wait can pass for the next one doubling or its most would give.
    let backoffs = [1_100, 2_200, 3_000, 3_000];
    assert!(
        waited.len() == backoffs.len()
            && waited
                .iter()
                .zip(backoffs)
                .all(|(waited, backoff)| (backoff..backoff + 750).contains(waited)),
        "{waited:?}"
    );
    database.finish().await;
}

#[tokio::test]
async fn with_the_sink_unset_alerts_open_and_resolve_and_each_resolution_is_recorded_unsent() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let running = Running::start(&database, &door, &secret, None, pace()).await;

    running.until("it opens", "alert.open", 1).await;
    door.answer(&ledger(20, 10));
    running.until("it is spared", "sink.send", 1).await;
    recorded(&database, "resolved").await;
    let lines = running.stop().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let row: (Option<String>, Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT sent_state, message_id, resolved_at_ms FROM alerts WHERE id = 1")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    admin.close().await.unwrap();

    assert_eq!(
        (row.0.as_deref(), row.1, row.2.is_some()),
        (Some("resolved"), None, true)
    );
    let spared: Vec<(Value, Value, Value)> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "sink.send")
        .map(|line| {
            (
                line["outcome"].clone(),
                line["kind"].clone(),
                line["severity"].clone(),
            )
        })
        .collect();
    assert_eq!(
        spared,
        [(json!("spared"), json!("resolution"), json!("critical"))]
    );
    database.finish().await;
}

#[tokio::test]
async fn an_alert_of_a_rule_no_longer_in_the_file_is_resolved_and_said_so_when_the_lock_is_taken() {
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query(
        "INSERT INTO alerts (rule, metric, subject, opened_at_ms, changed_at_ms, severity, read_at_ms, lower_readings, \
         clear_readings, facts, peak) VALUES ('ai.gone', 'ai.fuse.paused', 'openai', 1, 1, 'critical', 1, 0, 0, 'flag', 'critical')",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(10, 10));
    let fake = FakeBotApi::start();
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running
        .until("its resolution is sent", "sink.send", 1)
        .await;
    recorded(&database, "resolved").await;
    let lines = running.stop().await;
    let state: String = sqlx::query_scalar("SELECT sent_state FROM alerts WHERE id = 1")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();

    assert_eq!(
        Given::all(&fake),
        [Given::send(
            "<b>Resolved</b> · <code>ai.gone</code>".into(),
            false,
            None
        )]
    );
    assert_eq!(state, "resolved");
    let resolved: Vec<(Value, Value, Value)> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "alert.resolve")
        .map(|line| {
            (
                line["door"].clone(),
                line["reason"].clone(),
                line["rule"].clone(),
            )
        })
        .collect();
    assert_eq!(
        resolved,
        [(json!("clock"), json!("retired"), json!("ai.gone"))]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_press_on_an_older_warnings_message_acknowledges_the_warning_alone_and_the_critical_still_asks()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(85, 10));
    let fake = FakeBotApi::start();
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running.sent("the warning is sent", 1).await;
    door.answer(&ledger(96, 10));
    running.sent("the escalation is sent", 2).await;
    fake.push(press(1, 501, "1"));
    running
        .until("the warning is acknowledged", "alert.acknowledge", 1)
        .await;
    fake.push(press(2, 502, "1"));
    running
        .until("the critical is acknowledged", "alert.acknowledge", 2)
        .await;
    fake.push(press(3, 501, "1"));
    running
        .until("the older press is taken", "alert.acknowledge", 3)
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let lines = running.stop().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let shown: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT alert, message_id, severity FROM alert_messages ORDER BY message_id",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let acknowledged: Option<String> =
        sqlx::query_scalar("SELECT acknowledged_severity FROM alerts WHERE id = 1")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    admin.close().await.unwrap();

    assert_eq!(
        Given::all(&fake),
        [
            Given::send(head("Warning"), false, Some("1")),
            Given::send(
                "<b>Rose to critical</b> · <code>ai.free_day.level</code>".into(),
                true,
                Some("1")
            ),
            Given::edit(502, head("Critical")),
        ]
    );
    assert_eq!(
        shown,
        [
            (1, 501, "warning".to_owned()),
            (1, 502, "critical".to_owned())
        ]
    );
    assert_eq!(acknowledged.as_deref(), Some("critical"));
    let presses: Vec<(Value, Value)> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "alert.acknowledge")
        .map(|line| (line["severity"].clone(), line["outcome"].clone()))
        .collect();
    assert_eq!(
        presses,
        [
            (json!("warning"), json!("acknowledged")),
            (json!("critical"), json!("acknowledged")),
            (json!("warning"), json!("covered")),
        ]
    );
    database.finish().await;
}

// The sessions opened on the test's database over `window`: each sender pass opens one to load what is unfinished, and
// each reading two, to keep it and to load its history.
async fn sessions_over(database: &Database, window: Duration) -> i64 {
    let opened = async || -> i64 {
        let mut admin = database.admin().await;
        let count = sqlx::query_scalar("SELECT sessions FROM pg_stat_database WHERE datname = $1")
            .bind(&database.name)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        admin.close().await.unwrap();
        count
    };
    let before = opened().await;
    tokio::time::sleep(window).await;
    opened().await - before
}

// A reading each second opens six sessions in three seconds; a sender that waits as it should adds a pass or two.
const CALM: i64 = 15;

#[tokio::test]
async fn a_sink_refusal_that_outlived_the_edit_it_refused_never_hurries_the_sender() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let pace = Pace {
        read_ai: Duration::from_secs(1),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;

    running.sent("the critical is sent", 1).await;
    recorded(&database, "open").await;
    for _ in 0..1_000 {
        fake.reply(
            "editMessageText",
            502,
            r#"{"ok":false,"error_code":502,"description":"Bad Gateway"}"#,
        );
    }
    door.answer(&ledger(85, 10));
    running
        .until("the fall's edit is refused", "sink.telegram", 1)
        .await;
    door.answer(&ledger(96, 10));
    running.until("it rises back", "alert.escalate", 1).await;
    let opened = sessions_over(&database, Duration::from_secs(3)).await;
    let lines = running.stop().await;
    let refused: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "sink.telegram")
        .map(|line| {
            json!([
                line["scope"],
                line["alert"],
                line["kind"],
                line["severity"],
                line["cause"]
            ])
        })
        .collect();

    assert!(opened <= CALM, "{opened} sessions in 3 s");
    assert!(!refused.is_empty());
    assert!(
        refused
            .iter()
            .all(|line| *line == json!(["sink", 1, "edit", "warning", "status_502"])),
        "{refused:?}"
    );
    database.finish().await;
}

#[tokio::test]
async fn a_message_refusal_that_outlived_the_edit_it_refused_never_hurries_the_sender() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let pace = Pace {
        read_ai: Duration::from_secs(1),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;

    running.sent("the critical is sent", 1).await;
    recorded(&database, "open").await;
    for _ in 0..1_000 {
        fake.reply(
            "editMessageText",
            400,
            r#"{"ok":false,"error_code":400,"description":"Bad Request: something else"}"#,
        );
    }
    door.answer(&ledger(85, 10));
    running
        .until("the fall's edit is refused", "sink.telegram", 1)
        .await;
    door.answer(&ledger(96, 10));
    running.until("it rises back", "alert.escalate", 1).await;
    let opened = sessions_over(&database, Duration::from_secs(3)).await;
    running.stop().await;

    assert!(opened <= CALM, "{opened} sessions in 3 s");
    database.finish().await;
}

#[tokio::test]
async fn with_the_sink_unset_a_repeat_long_past_due_never_hurries_the_sender() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let pace = Pace {
        read_ai: Duration::from_secs(1),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;
    running.sent("the critical is sent", 1).await;
    recorded(&database, "open").await;
    running.stop().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("UPDATE alerts SET sent_repeat_at_ms = 1 WHERE id = 1")
        .execute(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();

    let running = Running::start(&database, &door, &secret, None, pace).await;
    running
        .until("a reading is judged", "rules.evaluate", 1)
        .await;
    let opened = sessions_over(&database, Duration::from_secs(3)).await;
    let lines = running.stop().await;

    assert!(opened <= CALM, "{opened} sessions in 3 s");
    assert_eq!(
        lines
            .parsed()
            .iter()
            .filter(|line| line["operation"].as_str().unwrap().starts_with("sink."))
            .count(),
        0
    );
    database.finish().await;
}

#[tokio::test]
async fn a_repeat_refused_waits_out_its_backoff_and_says_it_is_unsent_once_a_pass_at_most() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let pace = Pace {
        read_ai: Duration::from_secs(1),
        backoff: Backoff {
            first: Duration::from_millis(1_500),
            most: Duration::from_millis(1_500),
        },
        unsent_after: Duration::from_millis(300),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;
    running.sent("the critical is sent", 1).await;
    recorded(&database, "open").await;
    running.stop().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("UPDATE alerts SET sent_repeat_at_ms = 1 WHERE id = 1")
        .execute(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();
    for _ in 0..1_000 {
        fake.reply(
            "sendMessage",
            400,
            r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#,
        );
    }

    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;
    running
        .until("the repeat is refused", "sink.telegram", 1)
        .await;
    let opened = sessions_over(&database, Duration::from_secs(3)).await;
    let lines = running.stop().await;
    let said = |operation: &str| {
        lines
            .parsed()
            .into_iter()
            .filter(|line| line["operation"] == operation)
            .map(|line| json!([line["scope"], line["kind"], line["cause"]]))
            .collect::<Vec<_>>()
    };

    let refused = said("sink.telegram");
    let unsent = said("sink.unsent");
    assert!(opened <= CALM, "{opened} sessions in 3 s");
    // A pass when the repeat's backoff ends, each 1.5 s: two or three in the 3 s, and one unsent line a pass at most.
    assert!((2..=4).contains(&refused.len()), "{refused:?}");
    assert!((1..=refused.len()).contains(&unsent.len()), "{unsent:?}");
    assert!(
        refused
            .iter()
            .all(|line| *line == json!(["message", "repeat", "chat_not_found"])),
        "{refused:?}"
    );
    assert!(
        unsent
            .iter()
            .all(|line| *line == json!([null, null, "chat_not_found"])),
        "{unsent:?}"
    );
    database.finish().await;
}

#[tokio::test]
async fn a_press_on_a_message_whose_edit_down_to_warning_was_never_recorded_acknowledges_the_warning_alone()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let pace = Pace {
        read_ai: Duration::from_millis(300),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;

    running.sent("the critical is sent", 1).await;
    recorded(&database, "open").await;
    // The store cannot record what the sink took: the fall's edit reaches Telegram, and its record is refused.
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    support::execute(
        &mut admin,
        "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
         IF NEW.sent_severity = 'warning' THEN RAISE EXCEPTION 'refused'; END IF; RETURN NEW; END $$; \
         CREATE TRIGGER refuse BEFORE UPDATE ON alerts FOR EACH ROW EXECUTE FUNCTION refuse();"
            .to_owned(),
    )
    .await;
    door.answer(&ledger(85, 10));
    running
        .until("the fall's edit is taken", "sink.edit", 1)
        .await;
    fake.push(press(1, 501, "1"));
    running
        .until("the press is taken", "alert.acknowledge", 1)
        .await;
    support::execute(&mut admin, "DROP TRIGGER refuse ON alerts".to_owned()).await;
    let acknowledged: Option<String> =
        sqlx::query_scalar("SELECT acknowledged_severity FROM alerts WHERE id = 1")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    // The edit whose record failed backs off, then is given again and recorded once the store takes it.
    let started = Instant::now();
    while sqlx::query_scalar::<_, Option<String>>("SELECT sent_severity FROM alerts WHERE id = 1")
        .fetch_one(&mut admin)
        .await
        .unwrap()
        .as_deref()
        != Some("warning")
    {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the fall's edit was not recorded within 20 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    admin.close().await.unwrap();
    door.answer(&ledger(96, 10));
    running.until("it rises back", "alert.escalate", 1).await;
    // The warning acknowledged never covers the critical: the message shows it again, with its button.
    let asks = Given {
        edits: Some(501),
        head: head("Critical"),
        rang: None,
        button: Some("1".to_owned()),
    };
    running
        .wait("the rise is edited in", || {
            Given::all(&fake).last() == Some(&asks)
        })
        .await;
    let lines = running.stop().await;
    let pressed: Vec<(Value, Value)> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "alert.acknowledge")
        .map(|line| (line["severity"].clone(), line["outcome"].clone()))
        .collect();

    assert_eq!(acknowledged.as_deref(), Some("warning"));
    assert_eq!(pressed, [(json!("warning"), json!("acknowledged"))]);
    database.finish().await;
}

#[tokio::test]
async fn a_resolution_whose_edit_telegram_refuses_for_that_message_alone_still_sends_its_quiet_message()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running.sent("the critical is sent", 1).await;
    recorded(&database, "open").await;
    fake.reply(
        "editMessageText",
        400,
        r#"{"ok":false,"error_code":400,"description":"Bad Request: something else"}"#,
    );
    door.answer(&ledger(20, 10));
    running.sent("the quiet resolution is sent", 2).await;
    recorded(&database, "resolved").await;
    let lines = running.stop().await;
    let said = |operation: &str| {
        lines
            .parsed()
            .into_iter()
            .filter(|line| line["operation"] == operation)
            .map(|line| json!([line["kind"], line["outcome"], line["cause"]]))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        Given::all(&fake),
        [
            Given::send(head("Critical"), true, Some("1")),
            Given::edit(501, head("Resolved")),
            Given::send(head("Resolved"), false, None),
        ]
    );
    assert_eq!(
        said("sink.edit"),
        [json!(["resolution", "failed", "status_400"])]
    );
    assert_eq!(said("sink.telegram"), Vec::<Value>::new());
    database.finish().await;
}

#[tokio::test]
async fn an_evaluation_whose_commit_outlasts_its_deadline_says_its_outcome_is_unknown_and_what_landed_is_sent_at_once()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(10, 10));
    let fake = FakeBotApi::start();
    // A cycle far past the wait below, so only a wake sends the alert in time.
    let pace = Pace {
        cycle: Duration::from_secs(30),
        ..pace()
    };
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;
    running
        .until("a quiet reading is judged", "rules.evaluate", 1)
        .await;
    // Opening an alert takes 0.6 s and its commit 0.8 s: each statement within the 1 s deadline, the two past it.
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    support::execute(
        &mut admin,
        "CREATE FUNCTION slow() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(0.6); RETURN NEW; END $$; \
         CREATE TRIGGER slow BEFORE INSERT ON alerts FOR EACH ROW EXECUTE FUNCTION slow(); \
         CREATE FUNCTION slow_commit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(0.8); RETURN NULL; END $$; \
         CREATE CONSTRAINT TRIGGER slow_commit AFTER INSERT ON alerts DEFERRABLE INITIALLY DEFERRED \
         FOR EACH ROW EXECUTE FUNCTION slow_commit();"
            .to_owned(),
    )
    .await;
    admin.close().await.unwrap();
    door.answer(&ledger(96, 10));
    running
        .until("the commit is cut off", "store.record", 1)
        .await;
    let cut_off = Instant::now();
    running.sent("the critical that landed is sent", 1).await;
    let sent_after = cut_off.elapsed();
    let lines = running.stop().await;
    let cut: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "store.record")
        .map(|line| json!([line["door"], line["source"], line["outcome"], line["cause"]]))
        .collect();
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let opened: i64 = sqlx::query_scalar("SELECT count(*) FROM alerts")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();

    assert_eq!(cut, [json!(["poll", "ai", "unknown", "timeout"])]);
    assert!(
        sent_after < Duration::from_secs(10),
        "sent {sent_after:?} after"
    );
    assert_eq!(opened, 1);
    database.finish().await;
}

#[tokio::test]
async fn a_poll_telegram_refuses_is_said_with_its_cause_and_waits_out_a_backoff_that_a_poll_taken_ends()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(10, 10));
    let fake = FakeBotApi::start();
    let pace = Pace {
        backoff: Backoff {
            first: Duration::from_millis(500),
            most: Duration::from_secs(1),
        },
        ..pace()
    };
    let revoked = r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#;
    for _ in 0..1_000 {
        fake.reply("getUpdates", 401, revoked);
    }
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace).await;

    running.until("a poll is refused", "sink.telegram", 1).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let polls = || {
        fake.requests()
            .into_iter()
            .filter(|(method, _)| method == "getUpdates")
            .count()
    };
    let refused = polls();
    fake.heal();
    fake.push(press(1, 501, "1"));
    running.until("a poll is taken", "telegram.update", 1).await;
    fake.reply("getUpdates", 401, revoked);
    fake.push(press(2, 501, "1"));
    running
        .until("the next poll is refused", "sink.telegram", refused + 1)
        .await;
    let lines = running.stop().await;
    let said: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "sink.telegram")
        .map(|line| {
            json!([
                line["door"],
                line["scope"],
                line["cause"],
                line["backoff_ms"]
            ])
        })
        .collect();
    let backoff = |ms: u64| json!(["telegram", "poll", "status_401", ms]);

    // Refused at once, after 0.5 s, then each 1 s: four or five polls in the 3 s, never one each retry.
    assert!((4..=5).contains(&refused), "{refused} polls");
    assert_eq!(said.len(), refused + 1);
    assert_eq!(said[..3], [backoff(500), backoff(1_000), backoff(1_000)]);
    assert!(
        said[3..refused].iter().all(|line| *line == backoff(1_000)),
        "{said:?}"
    );
    assert_eq!(said[refused], backoff(500));
    database.finish().await;
}

// The lock's session ends while Telegram holds the first send: the sink took the message, its record is dropped with the
// term, and the next term sends it again (INV-5).
#[tokio::test]
async fn a_message_the_sink_took_after_the_lock_was_lost_has_its_record_dropped_and_is_sent_again()
{
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let taken = r#"{"ok":true,"result":{"message_id":900,"date":1,"chat":{"id":-1001234,"type":"group"},"text":"x"}}"#;
    fake.reply_after("sendMessage", 200, taken, Duration::from_secs(2));
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace()).await;

    running
        .wait("the first send reaches Telegram", || {
            fake.requests()
                .iter()
                .any(|(method, _)| method == "sendMessage")
        })
        .await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    support::execute(
        &mut admin,
        "SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype = 'advisory' AND granted \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())"
            .to_owned(),
    )
    .await;
    admin.close().await.unwrap();
    running.until("the lock is lost", "lock.lost", 1).await;
    running.sent("the message is sent again", 2).await;
    recorded(&database, "open").await;
    let lines = running.stop().await;
    let sends: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"] == "sink.send")
        .map(|line| {
            json!([
                line["alert"],
                line["kind"],
                line["loud"],
                line["outcome"],
                line["cause"]
            ])
        })
        .collect();

    assert_eq!(
        sends,
        [
            json!([1, "new", true, "sent", null]),
            json!([1, "new", true, "dropped", "lock_lost"]),
            json!([1, "new", true, "sent", null]),
        ]
    );
    assert_eq!(
        Given::all(&fake),
        [
            Given::send(head("Critical"), true, Some("1")),
            Given::send(head("Critical"), true, Some("1")),
        ]
    );
    database.finish().await;
}

// The connected message refused for its chat alone backs off alone: the critical is sent in the same pass, and the chat
// is told once its backoff ends.
#[tokio::test]
async fn a_connected_message_refused_for_its_chat_alone_holds_back_no_alert_and_follows_once_its_backoff_ends()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    fake.reply(
        "sendMessage",
        400,
        r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#,
    );
    let pace = Pace {
        backoff: Backoff {
            first: Duration::from_secs(3),
            most: Duration::from_secs(3),
        },
        ..pace()
    };
    let running = Running::untold(&database, &door, &secret, Some(fake.telegram()), pace);

    running
        .sent("the critical and the connected are sent", 2)
        .await;
    recorded(&database, "open").await;
    told(&database, 1).await;
    let lines = running.stop().await;
    let arrivals: Vec<Instant> = fake
        .arrivals()
        .into_iter()
        .filter(|(method, _)| method == "sendMessage")
        .map(|(_, at)| at)
        .collect();
    let heads: Vec<String> = Given::all(&fake)
        .into_iter()
        .map(|given| given.head)
        .collect();
    let said: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"].as_str().unwrap().starts_with("sink."))
        .map(|line| {
            json!([
                line["operation"],
                line["alert"],
                line["kind"],
                line["outcome"],
                line["scope"],
                line["cause"]
            ])
        })
        .collect();

    assert_eq!(
        said,
        [
            json!([
                "sink.send",
                null,
                "connected",
                "failed",
                null,
                "chat_not_found"
            ]),
            json!([
                "sink.telegram",
                null,
                "connected",
                null,
                "message",
                "chat_not_found"
            ]),
            json!(["sink.send", 1, "new", "sent", null, null]),
            json!(["sink.send", null, "connected", "sent", null, null]),
        ]
    );
    assert_eq!(
        heads,
        [
            "<b>Connected</b>".to_owned(),
            head("Critical"),
            "<b>Connected</b>".to_owned()
        ]
    );
    assert!(arrivals[1] - arrivals[0] < Duration::from_secs(2));
    assert!(arrivals[2] - arrivals[0] >= Duration::from_millis(2_900));
    database.finish().await;
}

// The lock's session ends while Telegram holds the connected message: its record is dropped with the term, the next
// term tells the chat again, and the chat is recorded once.
#[tokio::test]
async fn a_connected_message_the_sink_took_after_the_lock_was_lost_is_sent_again_and_recorded_once()
{
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(10, 10));
    let fake = FakeBotApi::start();
    let taken = r#"{"ok":true,"result":{"message_id":900,"date":1,"chat":{"id":-1001234,"type":"group"},"text":"x"}}"#;
    fake.reply_after("sendMessage", 200, taken, Duration::from_secs(2));
    let running = Running::untold(&database, &door, &secret, Some(fake.telegram()), pace());

    running
        .wait("the connected message reaches Telegram", || {
            fake.requests()
                .iter()
                .any(|(method, _)| method == "sendMessage")
        })
        .await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    support::execute(
        &mut admin,
        "SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype = 'advisory' AND granted \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())"
            .to_owned(),
    )
    .await;
    admin.close().await.unwrap();
    running.until("the lock is lost", "lock.lost", 1).await;
    running.sent("the connected message is sent again", 2).await;
    told(&database, 1).await;
    let lines = running.stop().await;
    let heads: Vec<String> = Given::all(&fake)
        .into_iter()
        .map(|given| given.head)
        .collect();
    let said: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"].as_str().unwrap().starts_with("sink."))
        .map(|line| json!([line["alert"], line["kind"], line["outcome"], line["cause"]]))
        .collect();

    assert_eq!(
        said,
        [
            json!([null, "connected", "sent", null]),
            json!([null, "connected", "dropped", "lock_lost"]),
            json!([null, "connected", "sent", null]),
        ]
    );
    assert_eq!(heads, ["<b>Connected</b>", "<b>Connected</b>"]);
    database.finish().await;
}

// A take that cannot read whether the chat was told leaves it untold: alerts go first, the read is said as a failed
// load of `told`, and the chat is told once a later read succeeds.
#[tokio::test]
async fn a_chat_a_take_could_not_read_is_told_once_a_read_succeeds_and_alerts_go_first_meanwhile() {
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    support::execute(
        &mut admin,
        "ALTER TABLE telegram_connected RENAME TO telegram_connected_away".to_owned(),
    )
    .await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let fake = FakeBotApi::start();
    let running = Running::untold(&database, &door, &secret, Some(fake.telegram()), pace());

    running.sent("the critical is sent", 1).await;
    running
        .until("a read of the chat fails", "store.read", 1)
        .await;
    support::execute(
        &mut admin,
        "ALTER TABLE telegram_connected_away RENAME TO telegram_connected".to_owned(),
    )
    .await;
    admin.close().await.unwrap();
    let healed = Instant::now();
    running.sent("the chat is told", 2).await;
    let told_after = healed.elapsed();
    told(&database, 1).await;
    let lines = running.stop().await;
    let heads: Vec<String> = Given::all(&fake)
        .into_iter()
        .map(|given| given.head)
        .collect();
    let failed: Vec<Value> = lines
        .parsed()
        .into_iter()
        .filter(|line| line["operation"].as_str().unwrap().starts_with("store."))
        .filter(|line| line["outcome"] != "ok")
        .map(|line| {
            json!([
                line["operation"],
                line["door"],
                line["what"],
                line["outcome"],
                line["cause"]
            ])
        })
        .collect();

    assert_eq!(heads, [head("Critical"), "<b>Connected</b>".to_owned()]);
    // A read is tried again at each turn of the sender's loop, each pass at most the cycle's 5 s apart.
    assert!(told_after < Duration::from_secs(7), "{told_after:?}");
    assert!(!failed.is_empty());
    assert!(
        failed
            .iter()
            .all(|line| *line == json!(["store.read", "clock", "told", "failed", "42P01"])),
        "{failed:?}"
    );
    database.finish().await;
}

// The take retires an alert of a rule gone from the file whether or not it can read whether the chat was told: the
// retirement commits before the read, so its door is the clock's with the sink set or unset.
#[tokio::test]
async fn the_take_retires_an_alert_no_rule_watches_even_when_it_cannot_read_whether_the_chat_was_told()
 {
    let mut retired = Vec::new();
    for configured in [true, false] {
        let database = Database::new().await;
        let store = Store::new(&database.url).unwrap();
        let mut session = store.connect(Duration::from_secs(10)).await.unwrap();
        session.migrate().await.unwrap();
        session.close().await;
        let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
        support::execute(
            &mut admin,
            "INSERT INTO alerts (rule, metric, subject, opened_at_ms, changed_at_ms, severity, read_at_ms, lower_readings, \
             clear_readings, facts, peak) VALUES ('ai.gone', 'ai.fuse.paused', 'openai', 1, 1, 'critical', 1, 0, 0, 'flag', 'critical'); \
             ALTER TABLE telegram_connected RENAME TO telegram_connected_away"
                .to_owned(),
        )
        .await;
        admin.close().await.unwrap();
        let secret = unique("reader_secret_0123456789abcdefghij");
        let door = FakeDoor::start(&secret, &ledger(10, 10));
        let fake = FakeBotApi::start();
        let sink = configured.then(|| fake.telegram());
        let running = Running::untold(&database, &door, &secret, sink, pace());
        running.until("it is retired", "alert.resolve", 1).await;
        if configured {
            running
                .until("a read of the chat fails", "store.read", 1)
                .await;
        }
        let lines = running.stop().await;
        let said = |operation: &str| -> Vec<Value> {
            lines
                .parsed()
                .into_iter()
                .filter(|line| line["operation"] == operation)
                .map(|line| json!([line["door"], line["what"], line["cause"], line["reason"]]))
                .collect()
        };
        retired.push((
            configured,
            said("alert.resolve"),
            said("store.read").first().cloned(),
            said("store.record"),
        ));
        database.finish().await;
    }

    assert_eq!(
        retired,
        [
            (
                true,
                vec![json!(["clock", null, null, "retired"])],
                Some(json!(["clock", "told", "42P01", null])),
                vec![]
            ),
            (
                false,
                vec![json!(["clock", null, null, "retired"])],
                None,
                vec![]
            ),
        ]
    );
}
