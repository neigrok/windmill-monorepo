#[path = "../../telegram/tests/support/fake_bot_api.rs"]
mod fake_bot_api;
mod support;

use analytics_domain::{Backoff, UNSENT_AFTER};
use analytics_service::cycle::Health;
use analytics_service::{Pace, Service, rules_file, telemetry};
use analytics_sources::{AiSource, ReaderSecret};
use analytics_storage::Store;
use analytics_telegram::Telegram;
use fake_bot_api::FakeBotApi;
use serde_json::{Value, json};
use sqlx::Connection;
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
    fn start(
        database: &Database,
        door: &FakeDoor,
        secret: &str,
        sink: Option<Telegram>,
        pace: Pace,
    ) -> Self {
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
        let service = Service {
            store: Store::new(&database.url).unwrap(),
            ai: Some(AiSource::new(&door.url, ReaderSecret::new(secret.to_owned())).unwrap()),
            backend: None,
            rules: rules_file::parse(LEVELS).unwrap(),
            sink,
            pace,
            health: Health::at(std::env::temp_dir().join(unique("analytics_health"))),
        };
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

    // Until `count` messages were sent, not counting the sends the sink refused.
    async fn sent(&self, what: &str, count: usize) {
        self.wait(what, || {
            let sends = self.operations("sink.send");
            sends
                .iter()
                .filter(|line| line["outcome"] == "sent")
                .count()
                >= count
        })
        .await;
    }

    // A wait that ends in 20 s, and then fails with every line the service wrote.
    async fn wait(&self, what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{what} did not happen within 20 s:\n{}",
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

// Until the store records what was last sent for alert 1 as `state`: a send's line is written before its record.
async fn recorded(database: &Database, state: &str) {
    let mut admin = sqlx::PgConnection::connect(&database.url).await.unwrap();
    let started = Instant::now();
    loop {
        let sent: Option<String> = sqlx::query_scalar("SELECT sent_state FROM alerts WHERE id = 1")
            .fetch_optional(&mut admin)
            .await
            .unwrap()
            .flatten();
        if sent.as_deref() == Some(state) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "alert 1 was not recorded {state} within 20 s"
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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace());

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
    let named = |operation: &str| {
        parsed
            .iter()
            .filter(|line| line["operation"] == operation)
            .map(|line| {
                (
                    line["door"].clone(),
                    line["span"]["door"].clone(),
                    line["span"]["kind"].clone(),
                    line["span"]["severity"].clone(),
                    line["outcome"].clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let at = |door: &str, kind: &str, severity: &str, outcome: &str| {
        (
            Value::Null,
            json!(door),
            json!(kind),
            json!(severity),
            json!(outcome),
        )
    };
    assert_eq!(
        named("sink.send"),
        [
            at("poll", "new", "critical", "sent"),
            at("poll", "resolution", "critical", "sent"),
        ]
    );
    assert_eq!(
        named("sink.edit"),
        [
            at("telegram", "edit", "critical", "edited"),
            at("poll", "resolution", "critical", "edited"),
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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace);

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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace());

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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace());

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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace);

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
    // Each wait is its backoff, 1.1 s, 2.2 s, then 3 s twice, and the few milliseconds of a pass.
    let backoffs = [1_100, 2_200, 3_000, 3_000];
    assert!(
        waited.len() == backoffs.len()
            && waited
                .iter()
                .zip(backoffs)
                .all(|(waited, backoff)| (backoff..backoff + 250).contains(waited)),
        "{waited:?}"
    );
    database.finish().await;
}

#[tokio::test]
async fn with_the_sink_unset_alerts_open_and_resolve_and_each_resolution_is_recorded_unsent() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96, 10));
    let running = Running::start(&database, &door, &secret, None, pace());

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
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace());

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
    let running = Running::start(&database, &door, &secret, Some(fake.telegram()), pace());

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
