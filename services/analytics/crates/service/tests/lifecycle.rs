#[path = "../../telegram/tests/support/fake_bot_api.rs"]
mod fake_bot_api;
mod support;

use analytics_telegram::{BotToken, ChatId, Telegram, UserId};
use fake_bot_api::FakeBotApi;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, ChildStderr, Command, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};
use support::{
    Collector, Database, FakeDoor, Lines, parse_lines, sqlx_migration_lock, steps, unique, until,
    without_timestamp,
};

// The binary on its own environment, in a folder of its own holding its rules file; a failed assertion still stops it.
struct Service {
    child: Child,
    lines: Lines,
    reading: Option<JoinHandle<()>>,
    stderr: ChildStderr,
    folder: PathBuf,
}

// How a stopped service ended: its exit code, its stderr and every line it wrote.
#[derive(Debug, PartialEq)]
struct Stopped {
    code: Option<i32>,
    stderr: String,
    lines: Vec<Value>,
}

impl Service {
    fn start(environment: &[(&str, &str)]) -> Self {
        Self::with_rules(environment, include_str!("../../../config/rules.toml"))
    }

    fn with_rules(environment: &[(&str, &str)], rules: &str) -> Self {
        let folder = std::env::temp_dir().join(unique("analytics_service"));
        std::fs::create_dir_all(folder.join("config")).unwrap();
        std::fs::write(folder.join("config/rules.toml"), rules).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_analytics"))
            .current_dir(&folder)
            .env_clear()
            .envs(environment.iter().copied())
            .env("TMPDIR", &folder)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = Lines::default();
        let mut writer = lines.clone();
        let stdout = child.stdout.take().unwrap();
        let reading = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                std::io::Write::write_all(&mut writer, format!("{line}\n").as_bytes()).unwrap();
            }
        });
        let stderr = child.stderr.take().unwrap();
        Self {
            child,
            lines,
            reading: Some(reading),
            stderr,
            folder,
        }
    }

    async fn logged(&self, operation: &str, count: usize) {
        let quoted = format!("\"operation\":\"{operation}\"");
        until(operation, Duration::from_secs(30), || {
            self.lines.text().matches(&quoted).count() == count
        })
        .await;
    }

    fn health(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_analytics"))
            .arg("health")
            .env_clear()
            .env("TMPDIR", &self.folder)
            .output()
            .unwrap()
    }

    // Sends SIGTERM and waits, bounded, for the exit.
    fn stop(mut self) -> Stopped {
        let sent = Command::new("kill")
            .arg("-TERM")
            .arg(self.child.id().to_string())
            .status()
            .unwrap();
        assert!(sent.success());
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(15),
                "the service did not stop within 15 s"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut stderr = String::new();
        self.stderr.read_to_string(&mut stderr).unwrap();
        self.reading.take().unwrap().join().unwrap();
        let lines = parse_lines(&self.lines.text())
            .into_iter()
            .map(without_timestamp)
            .map(|mut line| {
                line.as_object_mut().unwrap().remove("duration_ms");
                line
            })
            .collect();
        Stopped {
            code: status.code(),
            stderr,
            lines,
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn reported(output: &Output) -> (Option<i32>, String) {
    (
        output.status.code(),
        String::from_utf8(output.stdout.clone()).unwrap(),
    )
}

#[tokio::test]
async fn the_service_migrates_takes_the_lock_reports_ready_and_stops_cleanly_on_sigterm() {
    let database = Database::new().await;
    let service = Service::start(&[
        ("ANALYTICS_DATABASE_URL", &database.url),
        ("SENTRY_RELEASE", "0123abcd"),
    ]);
    service.logged("samples.retain", 1).await;
    until("the service reports ready", Duration::from_secs(10), || {
        service.health().status.success()
    })
    .await;
    let ready = service.health();
    let stopped = service.stop();

    assert_eq!(reported(&ready), (Some(0), "ready\n".to_owned()));
    assert_eq!(
        stopped,
        Stopped {
            code: Some(0),
            stderr: String::new(),
            lines: vec![
                json!({"level": "INFO", "message": "started", "operation": "service.start",
                       "product": "analytics", "release": "0123abcd", "sentry": false, "ai": false, "backend": false,
                       "telegram": false, "report": false, "rules": 6}),
                json!({"level": "INFO", "message": "migrated", "operation": "store.migrate",
                       "product": "analytics", "outcome": "ok"}),
                json!({"level": "INFO", "message": "holds the lock", "operation": "lock.held",
                       "product": "analytics"}),
                json!({"level": "INFO", "message": "retained", "operation": "samples.retain",
                       "product": "analytics", "door": "clock", "outcome": "ok", "days": 0, "daily": 0, "deleted": 0}),
                json!({"level": "INFO", "message": "stopped", "operation": "service.stop",
                       "product": "analytics", "signal": "SIGTERM"}),
            ],
        }
    );
    database.finish().await;
}

#[tokio::test]
async fn a_second_service_waits_for_the_lock_and_takes_it_when_the_first_stops() {
    let database = Database::new().await;
    let environment = [("ANALYTICS_DATABASE_URL", database.url.as_str())];
    let first = Service::start(&environment);
    first.logged("lock.held", 1).await;
    let second = Service::start(&environment);
    second.logged("lock.wait", 1).await;
    until(
        "the waiting service reports ready",
        Duration::from_secs(10),
        || second.health().status.success(),
    )
    .await;
    let waiting = second.health();
    let first = first.stop();
    second.logged("lock.held", 1).await;
    let second = second.stop();

    assert_eq!(reported(&waiting), (Some(0), "ready\n".to_owned()));
    assert_eq!((first.code, first.stderr), (Some(0), String::new()));
    assert_eq!((second.code, second.stderr), (Some(0), String::new()));
    assert_eq!(
        steps(&second.lines),
        [
            ("service.start".to_owned(), None),
            ("store.migrate".to_owned(), None),
            ("lock.wait".to_owned(), None),
            ("lock.held".to_owned(), None),
            ("service.stop".to_owned(), None),
        ]
    );
    database.finish().await;
}

#[tokio::test]
async fn a_sigterm_while_the_migration_waits_on_its_lock_stops_the_service_within_five_seconds() {
    let database = Database::new().await;
    let mut migrating = PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(sqlx_migration_lock(&database.name))
        .execute(&mut migrating)
        .await
        .unwrap();
    let service = Service::start(&[("ANALYTICS_DATABASE_URL", &database.url)]);
    let asked = Instant::now();
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
             AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
        )
        .fetch_one(&mut migrating)
        .await
        .unwrap();
        if waiting == 1 {
            break;
        }
        assert!(
            asked.elapsed() < Duration::from_secs(10),
            "the migration did not wait on its lock within 10 s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let unready = service.health();
    let stopping = Instant::now();
    let stopped = service.stop();
    let took = stopping.elapsed();

    assert_eq!(reported(&unready), (Some(1), "not ready\n".to_owned()));
    assert!(
        took < Duration::from_secs(5),
        "the service took {took:?} to stop"
    );
    assert_eq!(
        stopped,
        Stopped {
            code: Some(0),
            stderr: String::new(),
            lines: vec![
                json!({"level": "INFO", "message": "started", "operation": "service.start",
                       "product": "analytics", "sentry": false, "ai": false, "backend": false,
                       "telegram": false, "report": false, "rules": 6}),
                json!({"level": "INFO", "message": "stopped", "operation": "service.stop",
                       "product": "analytics", "signal": "SIGTERM"}),
            ],
        }
    );
    migrating.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_database_that_refuses_the_password_is_reported_without_the_url_or_the_password() {
    let database = Database::new().await;
    let collector = Collector::start();
    let password = unique("wrong-password");
    let (scheme_and_user, rest) = database.url.split_once('@').unwrap();
    let (scheme, user) = scheme_and_user.rsplit_once("//").unwrap();
    let user = user.split(':').next().unwrap();
    let url = format!("{scheme}//{user}:{password}@{rest}");
    let authority = rest.split('/').next().unwrap();
    let service = Service::start(&[
        ("ANALYTICS_DATABASE_URL", &url),
        ("SENTRY_DSN", &collector.dsn()),
        ("SENTRY_ENVIRONMENT", "test"),
    ]);
    until(
        "the refusal reaches Sentry",
        Duration::from_secs(30),
        || !collector.events().is_empty(),
    )
    .await;
    let unready = service.health();
    let text = service.lines.text();
    let stopped = service.stop();

    let events = collector.events();
    let refusal = &stopped.lines[1];
    assert_eq!(reported(&unready), (Some(1), "not ready\n".to_owned()));
    assert_eq!((stopped.code, stopped.stderr.as_str()), (Some(0), ""));
    assert_eq!(
        steps(&stopped.lines),
        [
            ("service.start".to_owned(), None),
            ("store.connect".to_owned(), Some("28P01".to_owned())),
            ("service.stop".to_owned(), None),
        ]
    );
    assert_eq!(
        refusal,
        &json!({"level": "ERROR", "message": "store.connect failed", "operation": "store.connect",
                "product": "analytics", "door": "clock", "cause": "28P01",
                "sentry_event_id": events[0]["event_id"].as_str().unwrap().replace('-', "")})
    );
    assert_eq!(
        events
            .iter()
            .map(|event| (&event["message"], &event["tags"], &event["fingerprint"]))
            .collect::<Vec<_>>(),
        [(
            &json!("store.connect"),
            &json!({"operation": "store.connect", "door": "clock", "cause": "28P01"}),
            &json!(["store.connect", "clock", "28P01"]),
        )]
    );
    for leak in [&password, &url, authority, "password authentication"] {
        assert!(!text.contains(leak), "a log line carries {leak}");
        assert!(!stopped.stderr.contains(leak), "stderr carries {leak}");
        assert!(!collector.text().contains(leak), "Sentry receives {leak}");
    }
    database.finish().await;
}

#[tokio::test]
async fn the_backend_is_read_only_while_both_the_readers_address_and_the_time_zone_are_set_and_neither_is_logged()
 {
    let database = Database::new().await;
    // Nothing listens on this port, so a reading that is made fails to connect.
    let reader = "postgresql://windmill_analytics_reader:0123abcdef@127.0.0.1:18539/windmill";
    let zone = "Pacific/Chatham";
    let started = |backend: bool, report: bool| {
        json!({"level": "INFO", "message": "started", "operation": "service.start",
               "product": "analytics", "sentry": false, "ai": false, "backend": backend,
               "telegram": false, "report": report, "rules": 6})
    };
    let migrated = json!({"level": "INFO", "message": "migrated", "operation": "store.migrate",
                          "product": "analytics", "outcome": "ok"});
    let held = json!({"level": "INFO", "message": "holds the lock", "operation": "lock.held",
                      "product": "analytics"});
    let stopped = json!({"level": "INFO", "message": "stopped", "operation": "service.stop",
                         "product": "analytics", "signal": "SIGTERM"});
    let unreachable = json!({"level": "ERROR", "message": "failed", "operation": "source.read",
                             "product": "analytics", "door": "poll", "source": "backend",
                             "outcome": "failed", "cause": "connect", "stale": true});
    // The shipped rules judge even a failed reading: the backend's two rules, of a stale source, answer unknown.
    let judged = json!({"level": "INFO", "message": "evaluated", "operation": "rules.evaluate",
                        "product": "analytics", "door": "poll", "source": "backend", "outcome": "ok",
                        "judged": 2, "unknown": 2});
    let cases = [
        (
            reader,
            "",
            vec![
                started(false, false),
                migrated.clone(),
                held.clone(),
                stopped.clone(),
            ],
            None,
        ),
        (
            reader,
            "malformed",
            vec![
                started(false, false),
                migrated.clone(),
                held.clone(),
                stopped.clone(),
            ],
            None,
        ),
        (
            "",
            zone,
            vec![
                started(false, true),
                migrated.clone(),
                held.clone(),
                stopped.clone(),
            ],
            Some("made"),
        ),
        (
            reader,
            zone,
            vec![
                started(true, true),
                migrated,
                held,
                unreachable,
                judged,
                stopped,
            ],
            Some("exists"),
        ),
    ];

    // The report each case's clock makes, the first a zone is set, and finds kept the next; with no sink it is spared.
    for (address, time_zone, lines, made) in cases {
        let service = Service::start(&[
            ("ANALYTICS_DATABASE_URL", &database.url),
            ("ANALYTICS_READER_DATABASE_URL", address),
            ("ANALYTICS_TIME_ZONE", time_zone),
        ]);
        service.logged("lock.held", 1).await;
        // A backend that is read is read as the lock is taken.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let evaluated = lines
            .iter()
            .filter(|line| line["operation"] == "rules.evaluate")
            .count();
        service.logged("rules.evaluate", evaluated).await;
        service
            .logged("report.make", usize::from(made.is_some()))
            .await;
        service
            .logged("sink.send", usize::from(made == Some("made")))
            .await;
        let text = service.lines.text();
        let mut stopped = service.stop();
        // Retention and the report's clock run on clocks of their own, so their lines fall anywhere after the lock's.
        let (report, others): (Vec<Value>, Vec<Value>) =
            stopped.lines.into_iter().partition(|line| {
                ["report.make", "sink.send"].contains(&line["operation"].as_str().unwrap())
            });
        stopped.lines = others
            .into_iter()
            .filter(|line| line["operation"] != "samples.retain")
            .collect();
        let period = report.first().map(|made| made["period"].clone());
        let make = |outcome: &str| {
            json!({"level": "INFO", "message": outcome, "operation": "report.make", "product": "analytics",
                   "door": "clock", "kind": "daily", "period": period, "outcome": outcome})
        };
        let spared = json!({"level": "INFO", "message": "spared", "operation": "sink.send",
                            "product": "analytics", "door": "clock", "kind": "report", "period": period,
                            "loud": false, "outcome": "spared"});
        assert_eq!(
            report,
            match made {
                Some("made") => {
                    let mut made = make("made");
                    made["parts"] = json!(1);
                    vec![made, spared]
                }
                Some(outcome) => vec![make(outcome)],
                None => Vec::new(),
            }
        );
        assert!(period.is_none_or(|period| {
            let period = period.as_str().unwrap().as_bytes();
            period.len() == 10
                && period.iter().enumerate().all(|(index, byte)| match index {
                    4 | 7 => *byte == b'-',
                    _ => byte.is_ascii_digit(),
                })
        }));

        assert_eq!(
            stopped,
            Stopped {
                code: Some(0),
                stderr: String::new(),
                lines,
            }
        );
        for leak in [zone, "0123abcdef", "18539"] {
            assert!(!text.contains(leak), "a log line carries {leak}");
        }
    }
    database.finish().await;
}

#[test]
fn a_configuration_the_service_cannot_use_stops_it_naming_only_the_variable() {
    let url = "postgresql://analytics:s3cret@db:5432/analytics";
    let reader = "s3cret-reader_0123456789abcdefghijk";
    let token = "123456:s3cret-token_0123456789";
    let cases: [(&[(&str, &str)], &str); 22] = [
        (&[], "ANALYTICS_DATABASE_URL"),
        (
            &[("ANALYTICS_DATABASE_URL", "s3cret is not a URL")],
            "ANALYTICS_DATABASE_URL",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("SENTRY_DSN", "s3cret is not a DSN"),
            ],
            "SENTRY_DSN",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("SENTRY_DSN", "https://public@sentry.invalid/1"),
            ],
            "SENTRY_ENVIRONMENT",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("AI_INTERNAL_URL", "http://ai:8085"),
            ],
            "AI_READER_SECRET",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("AI_READER_SECRET", reader),
            ],
            "AI_INTERNAL_URL",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("AI_INTERNAL_URL", "http://ai:8085/internal/v1/budgets"),
                ("AI_READER_SECRET", reader),
            ],
            "AI_INTERNAL_URL",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("AI_INTERNAL_URL", "http://ai:8085"),
                ("AI_READER_SECRET", "s3cret too short"),
            ],
            "AI_READER_SECRET",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_READER_DATABASE_URL", "s3cret is not a URL"),
                ("ANALYTICS_TIME_ZONE", "Pacific/Chatham"),
            ],
            "ANALYTICS_READER_DATABASE_URL",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
            ],
            "ANALYTICS_TELEGRAM_CHAT_ID",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
            ],
            "ANALYTICS_TELEGRAM_TOKEN",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "s3cret-chat"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
            ],
            "ANALYTICS_TELEGRAM_CHAT_ID",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", "s3cret token/with a path"),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
            ],
            "ANALYTICS_TELEGRAM_TOKEN",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
                ("ANALYTICS_TELEGRAM_API_URL", "http://s3cret.example.com"),
            ],
            "ANALYTICS_TELEGRAM_API_URL",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
                ("ANALYTICS_TELEGRAM_API_URL", "http://8.8.8.8:8081"),
            ],
            "ANALYTICS_TELEGRAM_API_URL",
        ),
        // A chat of 0 and an owner of 0 or below are no Telegram ids; neither is one past what 64 bits hold.
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "0"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
            ],
            "ANALYTICS_TELEGRAM_CHAT_ID",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-9223372036854775809"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
            ],
            "ANALYTICS_TELEGRAM_CHAT_ID",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "0"),
            ],
            "ANALYTICS_TELEGRAM_OWNER_ID",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "-987654321"),
            ],
            "ANALYTICS_TELEGRAM_OWNER_ID",
        ),
        // Telegram's values are refused in the order they are listed: the token, the chat, the owner, then the API.
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", "s3cret token/with a path"),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "s3cret-chat"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
            ],
            "ANALYTICS_TELEGRAM_TOKEN",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", "s3cret token/with a path"),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "987654321"),
                ("ANALYTICS_TELEGRAM_API_URL", "http://8.8.8.8:8081"),
            ],
            "ANALYTICS_TELEGRAM_TOKEN",
        ),
        (
            &[
                ("ANALYTICS_DATABASE_URL", url),
                ("ANALYTICS_TELEGRAM_TOKEN", token),
                ("ANALYTICS_TELEGRAM_CHAT_ID", "-100123456789"),
                ("ANALYTICS_TELEGRAM_OWNER_ID", "s3cret-owner"),
                ("ANALYTICS_TELEGRAM_API_URL", "ftp://s3cret.example.com"),
            ],
            "ANALYTICS_TELEGRAM_OWNER_ID",
        ),
    ];

    for (environment, variable) in cases {
        let output = Command::new(env!("CARGO_BIN_EXE_analytics"))
            .env_clear()
            .envs(environment.iter().copied())
            .output()
            .unwrap();
        assert_eq!(
            (
                output.status.code(),
                String::from_utf8(output.stderr).unwrap(),
                output.stdout
            ),
            (Some(1), format!("analytics: {variable}\n"), Vec::new())
        );
    }
}

#[tokio::test]
async fn a_rules_file_the_service_cannot_take_stops_it_with_one_line_and_one_report_naming_the_problem_and_never_a_value()
 {
    let level = |warning: &str| {
        format!(
            "[[rules]]\nid = \"ai.free_day.level\"\nkind = \"level\"\nmetric = \"ai.pool.spent\"\nsubject = \"free_day\"\n\
             warning = {warning}\ncritical = 95\n"
        )
    };
    let cases = [
        (
            None,
            json!({"cause": "unreadable"}),
            json!({"cause": "unreadable"}),
        ),
        (
            Some("[rules]\ns3cret = 1\n".to_owned()),
            json!({"cause": "layout", "line": 1}),
            json!({"cause": "layout", "line": "1"}),
        ),
        (
            Some(level("\"s3cret\"")),
            json!({"cause": "invalid", "rule": 0, "id": "ai.free_day.level", "field": "warning"}),
            json!({"cause": "invalid", "rule": "0", "id": "ai.free_day.level", "field": "warning"}),
        ),
        (
            Some(level("80").replace("ai.free_day.level", "Not A Rule")),
            json!({"cause": "invalid", "rule": 0, "field": "id"}),
            json!({"cause": "invalid", "rule": "0", "field": "id"}),
        ),
        (
            Some(format!("{}{}", level("80"), level("80"))),
            json!({"cause": "duplicate_id", "rule": 1, "id": "ai.free_day.level"}),
            json!({"cause": "duplicate_id", "rule": "1", "id": "ai.free_day.level"}),
        ),
    ];

    for (rules, told, tagged) in cases {
        let collector = Collector::start();
        let folder = std::env::temp_dir().join(unique("analytics_rules"));
        std::fs::create_dir_all(folder.join("config")).unwrap();
        if let Some(rules) = &rules {
            std::fs::write(folder.join("config/rules.toml"), rules).unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_analytics"))
            .current_dir(&folder)
            .env_clear()
            .env(
                "ANALYTICS_DATABASE_URL",
                "postgresql://analytics:s3cret@db:5432/analytics",
            )
            .env("SENTRY_DSN", collector.dsn())
            .env("SENTRY_ENVIRONMENT", "test")
            .env("TMPDIR", &folder)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        until(
            "the report reaches the collector",
            Duration::from_secs(10),
            || !collector.events().is_empty(),
        )
        .await;

        let events = collector.events();
        let event_id = events[0]["event_id"].as_str().unwrap().replace('-', "");
        let mut line = json!({"level": "ERROR", "message": "config.load failed", "operation": "config.load",
                              "product": "analytics", "sentry_event_id": event_id});
        line.as_object_mut()
            .unwrap()
            .extend(told.as_object().unwrap().clone());
        let mut tags = json!({"operation": "config.load"});
        tags.as_object_mut()
            .unwrap()
            .extend(tagged.as_object().unwrap().clone());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            (
                output.status.code(),
                String::from_utf8(output.stderr).unwrap(),
                parse_lines(&stdout)
                    .into_iter()
                    .map(without_timestamp)
                    .collect::<Vec<_>>()
            ),
            (Some(1), "analytics: config.load\n".to_owned(), vec![line])
        );
        assert_eq!(
            events
                .iter()
                .map(|event| event["tags"].clone())
                .collect::<Vec<_>>(),
            [tags]
        );
        assert!(!stdout.contains("s3cret"), "{stdout}");
        assert!(
            !collector.text().contains("s3cret"),
            "Sentry receives a value"
        );
    }
}

// The AI's budgets with the free day's pool at `used` percent of its $5 limit, all of it spent.
fn ledger(used: u32) -> Value {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let hour = 3_600_000;
    json!({
        "budgets": [{"id": 1, "kind": "free_day", "period": {"start": now - hour, "end": now + 10 * hour},
                     "limit": "5", "spent": format!("{}", f64::from(5 * used) / 100.0), "held": "0"}],
        "fuses": [
            {"provider": "anthropic", "spent": "0", "limit": "20", "paused": false},
            {"provider": "openai", "spent": "0", "limit": "20", "paused": false},
        ],
        "backgroundHour": {"spent": "0", "held": "0", "limit": "1"},
    })
}

#[tokio::test]
async fn an_alert_whose_message_telegram_took_before_the_service_was_killed_is_sent_again_by_the_next_and_never_opened_twice()
 {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96));
    let fake = FakeBotApi::start();
    let taken = r#"{"ok":true,"result":{"message_id":900,"date":1,"chat":{"id":-1001234,"type":"group"},"text":"x"}}"#;
    fake.reply_after("sendMessage", 200, taken, Duration::from_secs(60));
    let chat = FakeBotApi::CHAT.to_string();
    let owner = FakeBotApi::OWNER.to_string();
    let environment = [
        ("ANALYTICS_DATABASE_URL", database.url.as_str()),
        ("AI_INTERNAL_URL", door.url.as_str()),
        ("AI_READER_SECRET", secret.as_str()),
        ("ANALYTICS_TELEGRAM_TOKEN", FakeBotApi::TOKEN),
        ("ANALYTICS_TELEGRAM_CHAT_ID", chat.as_str()),
        ("ANALYTICS_TELEGRAM_OWNER_ID", owner.as_str()),
        ("ANALYTICS_TELEGRAM_API_URL", fake.url.as_str()),
    ];
    let rules = "[[rules]]\nid = \"ai.free_day.level\"\nkind = \"level\"\nmetric = \"ai.pool.spent\"\n\
                 subject = \"free_day\"\nwarning = 80\ncritical = 95\n";
    let sends = || {
        fake.requests()
            .into_iter()
            .filter(|(method, _)| method == "sendMessage")
            .map(|(_, body)| {
                let head = body["text"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned();
                (
                    head,
                    body["reply_markup"]["inline_keyboard"][0][0]["callback_data"].clone(),
                )
            })
            .collect::<Vec<_>>()
    };

    // The schema is migrated with no sink, and the chat already told, so the first message Telegram is given is the alert's.
    let migrating = Service::with_rules(&environment[..3], "");
    migrating.logged("lock.held", 1).await;
    migrating.stop();
    let mut admin = PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("INSERT INTO telegram_connected (chat_digest, told_at_ms) VALUES ($1, 0)")
        .bind(&fake.telegram().chat_digest().0[..])
        .execute(&mut admin)
        .await
        .unwrap();
    let killed = Service::with_rules(&environment, rules);
    until(
        "Telegram is given the message",
        Duration::from_secs(30),
        || !sends().is_empty(),
    )
    .await;
    let killed_text = killed.lines.text();
    drop(killed);
    let unrecorded: Vec<(i64, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT id, sent_state, message_id FROM alerts")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    let next = Service::with_rules(&environment, rules);
    next.logged("sink.send", 1).await;
    // A send's line is written before its record.
    let started = Instant::now();
    let recorded = loop {
        let recorded: Vec<(i64, Option<String>, Option<i64>)> =
            sqlx::query_as("SELECT id, sent_state, message_id FROM alerts")
                .fetch_all(&mut admin)
                .await
                .unwrap();
        if recorded.iter().all(|(_, state, _)| state.is_some())
            || started.elapsed() > Duration::from_secs(10)
        {
            break recorded;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let next = next.stop();
    admin.close().await.unwrap();

    let critical = (
        "<b>Critical</b> · <code>ai.free_day.level</code>".to_owned(),
        json!("1"),
    );
    assert_eq!(sends(), [critical.clone(), critical]);
    assert_eq!(unrecorded, [(1, None, None)]);
    assert_eq!(recorded, [(1, Some("open".to_owned()), Some(501))]);
    assert_eq!((next.code, next.stderr.as_str()), (Some(0), ""));
    let operations: Vec<&str> = next
        .lines
        .iter()
        .map(|line| line["operation"].as_str().unwrap())
        .filter(|operation| operation.starts_with("alert.") || operation.starts_with("sink."))
        .collect();
    assert_eq!(operations, ["sink.send"]);
    let text = format!(
        "{killed_text}{}",
        serde_json::to_string(&next.lines).unwrap()
    );
    for private in [FakeBotApi::TOKEN, &chat[1..], &owner, &secret, "Used:"] {
        assert!(!text.contains(private), "the lines hold {private}");
    }
    database.finish().await;
}

// Rows earlier builds left: an open alert, already sent, on an event since dropped from the allowlist, which this build
// loads as a subject no rule watches; and one whose rule id this build refuses, which it cannot read at all. Neither
// stops the rule beside them: its critical opens and is sent, the first is retired and its resolution sent, and the
// second is left out and reported.
#[tokio::test]
async fn alerts_this_build_cannot_judge_or_read_never_stop_the_alerts_of_every_other_rule() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(96));
    let fake = FakeBotApi::start();
    let chat = FakeBotApi::CHAT.to_string();
    let owner = FakeBotApi::OWNER.to_string();
    let environment = [
        ("ANALYTICS_DATABASE_URL", database.url.as_str()),
        ("AI_INTERNAL_URL", door.url.as_str()),
        ("AI_READER_SECRET", secret.as_str()),
        ("ANALYTICS_TELEGRAM_TOKEN", FakeBotApi::TOKEN),
        ("ANALYTICS_TELEGRAM_CHAT_ID", chat.as_str()),
        ("ANALYTICS_TELEGRAM_OWNER_ID", owner.as_str()),
        ("ANALYTICS_TELEGRAM_API_URL", fake.url.as_str()),
    ];
    let rules = "[[rules]]\nid = \"ai.free_day.level\"\nkind = \"level\"\nmetric = \"ai.pool.spent\"\n\
                 subject = \"free_day\"\nwarning = 80\ncritical = 95\n";
    let migrating = Service::with_rules(&environment[..3], "");
    migrating.logged("lock.held", 1).await;
    migrating.stop();
    let mut admin = PgConnection::connect(&database.url).await.unwrap();
    sqlx::query("INSERT INTO telegram_connected (chat_digest, told_at_ms) VALUES ($1, 0)")
        .bind(&fake.telegram().chat_digest().0[..])
        .execute(&mut admin)
        .await
        .unwrap();
    support::execute(
        &mut admin,
        "INSERT INTO alerts (rule, metric, subject, opened_at_ms, changed_at_ms, severity, read_at_ms, lower_readings, \
         clear_readings, facts, counted, peak, sent_state, sent_severity, sent_highest, message_id) VALUES \
         ('events.spike', 'events.counted', 'gym_dropped_event', 1, 1, 'warning', 1, 0, 0, 'count', 9, 'warning', \
          'open', 'warning', 'warning', 77), \
         ('Not A Rule', 'one.paying', NULL, 2, 2, 'warning', 2, 0, 0, 'count', 1, 'warning', NULL, NULL, NULL, NULL)"
            .to_owned(),
    )
    .await;
    let service = Service::with_rules(&environment, rules);
    let messages = || {
        fake.requests()
            .into_iter()
            .filter(|(method, _)| method == "sendMessage" || method == "editMessageText")
            .count()
    };
    until("three messages are given", Duration::from_secs(30), || {
        messages() == 3
    })
    .await;
    let recorded = async |admin: &mut PgConnection| -> Vec<(i64, String, bool, Option<String>)> {
        sqlx::query_as(
            "SELECT id, rule, resolved_at_ms IS NOT NULL, sent_state FROM alerts ORDER BY id",
        )
        .fetch_all(admin)
        .await
        .unwrap()
    };
    let expected = vec![
        (
            1,
            "events.spike".to_owned(),
            true,
            Some("resolved".to_owned()),
        ),
        (2, "Not A Rule".to_owned(), false, None),
        (
            3,
            "ai.free_day.level".to_owned(),
            false,
            Some("open".to_owned()),
        ),
    ];
    let started = Instant::now();
    let mut rows = recorded(&mut admin).await;
    while rows != expected && started.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        rows = recorded(&mut admin).await;
    }
    admin.close().await.unwrap();
    let stopped = service.stop();
    let mut given: Vec<(String, Option<i64>, String)> = fake
        .requests()
        .into_iter()
        .map(|(method, body)| {
            let text = body["text"].as_str().unwrap_or_default();
            let head: Vec<&str> = text.lines().take(2).collect();
            (method, body["message_id"].as_i64(), head.join("\n"))
        })
        .filter(|(method, _, _)| method == "sendMessage" || method == "editMessageText")
        .collect();
    given.sort();
    let partial: Vec<Value> = stopped
        .lines
        .iter()
        .filter(|line| line["operation"] == "store.read")
        .map(|line| {
            json!([
                line["what"],
                line["outcome"],
                line["cause"],
                line["undecodable"]
            ])
        })
        .collect();

    assert_eq!(rows, expected);
    assert_eq!(
        given,
        [
            (
                "editMessageText".to_owned(),
                Some(77),
                "<b>Resolved</b> · <code>events.spike</code>\nunknown".to_owned()
            ),
            (
                "sendMessage".to_owned(),
                None,
                "<b>Critical</b> · <code>ai.free_day.level</code>\nai.pool.spent · free_day"
                    .to_owned()
            ),
            (
                "sendMessage".to_owned(),
                None,
                "<b>Resolved</b> · <code>events.spike</code>\nunknown".to_owned()
            ),
        ]
    );
    assert!(!partial.is_empty());
    assert!(
        partial
            .iter()
            .all(|line| *line == json!(["alerts", "partial", "decode", 1])),
        "{partial:?}"
    );
    database.finish().await;
}

// The binary tells its chat once that it writes to it and records that by the chat's digest alone: a restart tells it
// nothing, a new chat or a new token is told once more, and a send Telegram refuses backs off and is sent later. No line
// holds the token, a chat's id, the owner's or the message's text.
#[tokio::test]
async fn a_chat_is_told_once_that_the_service_writes_to_it_and_once_more_for_a_new_chat_or_token() {
    let database = Database::new().await;
    let secret = unique("reader_secret_0123456789abcdefghij");
    let door = FakeDoor::start(&secret, &ledger(10));
    let fake = FakeBotApi::start();
    let other_token = "654321:other-token_XYZ";
    let other = FakeBotApi::for_bot(other_token);
    other.reply(
        "sendMessage",
        502,
        r#"{"ok":false,"error_code":502,"description":"Bad Gateway"}"#,
    );
    let (chat, new_chat) = (FakeBotApi::CHAT, FakeBotApi::CHAT - 1);
    let (chat_id, new_chat_id) = (chat.to_string(), new_chat.to_string());
    let owner = FakeBotApi::OWNER.to_string();
    let reading = [
        ("ANALYTICS_DATABASE_URL", database.url.as_str()),
        ("AI_INTERNAL_URL", door.url.as_str()),
        ("AI_READER_SECRET", secret.as_str()),
        ("ANALYTICS_TELEGRAM_OWNER_ID", owner.as_str()),
    ];
    let first = [
        &reading[..],
        &[
            ("ANALYTICS_TELEGRAM_TOKEN", FakeBotApi::TOKEN),
            ("ANALYTICS_TELEGRAM_CHAT_ID", chat_id.as_str()),
            ("ANALYTICS_TELEGRAM_API_URL", fake.url.as_str()),
        ][..],
    ]
    .concat();
    let moved = [
        &reading[..],
        &[
            ("ANALYTICS_TELEGRAM_TOKEN", FakeBotApi::TOKEN),
            ("ANALYTICS_TELEGRAM_CHAT_ID", new_chat_id.as_str()),
            ("ANALYTICS_TELEGRAM_API_URL", fake.url.as_str()),
        ][..],
    ]
    .concat();
    let rotated = [
        &reading[..],
        &[
            ("ANALYTICS_TELEGRAM_TOKEN", other_token),
            ("ANALYTICS_TELEGRAM_CHAT_ID", chat_id.as_str()),
            ("ANALYTICS_TELEGRAM_API_URL", other.url.as_str()),
        ][..],
    ]
    .concat();
    let rules = "[[rules]]\nid = \"ai.free_day.level\"\nkind = \"level\"\nmetric = \"ai.pool.spent\"\n\
                 subject = \"free_day\"\nwarning = 80\ncritical = 95\n";
    // Each message given: its chat, its first line, whether it rings, and whether it carries a button.
    let given = |bot: &FakeBotApi| {
        bot.requests()
            .into_iter()
            .filter(|(method, _)| method == "sendMessage")
            .map(|(_, body)| {
                let head = body["text"].as_str().unwrap().lines().next().unwrap();
                json!([
                    body["chat_id"],
                    head,
                    body["disable_notification"] == false,
                    !body["reply_markup"].is_null()
                ])
            })
            .collect::<Vec<_>>()
    };
    // A record follows its line: waits, bounded, until `sql` counts `rows`.
    let counted = async |admin: &mut PgConnection, sql: &'static str, rows: i64| -> i64 {
        let started = Instant::now();
        loop {
            let counted: i64 = sqlx::query_scalar(sql)
                .fetch_one(&mut *admin)
                .await
                .unwrap();
            if counted >= rows || started.elapsed() > Duration::from_secs(10) {
                return counted;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let told = "SELECT count(*) FROM telegram_connected";

    let service = Service::with_rules(&first, rules);
    until("the chat is told", Duration::from_secs(30), || {
        given(&fake).len() == 1
    })
    .await;
    let mut admin = PgConnection::connect(&database.url).await.unwrap();
    let told_first = counted(&mut admin, told, 1).await;
    let started = service.stop();
    // A restart tells the chat nothing: the first message of its first pass is the critical's.
    door.answer(&ledger(96));
    let service = Service::with_rules(&first, rules);
    until("the critical is sent", Duration::from_secs(30), || {
        given(&fake).len() == 2
    })
    .await;
    let sent = "SELECT count(*) FROM alerts WHERE sent_state = 'open'";
    let alert_recorded = counted(&mut admin, sent, 1).await;
    let restarted = service.stop();
    let service = Service::with_rules(&moved, rules);
    until("the new chat is told", Duration::from_secs(30), || {
        given(&fake).len() == 3
    })
    .await;
    let told_moved = counted(&mut admin, told, 2).await;
    let moved = service.stop();
    let service = Service::with_rules(&rotated, rules);
    until("the refused send is sent", Duration::from_secs(30), || {
        given(&other).len() == 2
    })
    .await;
    let told_rotated = counted(&mut admin, told, 3).await;
    let rotated = service.stop();
    let kept: Vec<(Vec<u8>, i64)> = sqlx::query_as(
        "SELECT chat_digest, told_at_ms FROM telegram_connected ORDER BY told_at_ms",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let digest = |api: &str, token: &str, chat: i64| {
        let telegram = Telegram::new(
            api,
            BotToken::new(token.into()),
            ChatId(chat),
            UserId(FakeBotApi::OWNER),
        )
        .unwrap();
        telegram.chat_digest().0.to_vec()
    };
    let arrivals: Vec<Instant> = other
        .arrivals()
        .into_iter()
        .filter(|(method, _)| method == "sendMessage")
        .map(|(_, at)| at)
        .collect();
    let said = |stopped: &Stopped| {
        stopped
            .lines
            .iter()
            .filter(|line| line["operation"].as_str().unwrap().starts_with("sink."))
            .map(|line| {
                json!([
                    line["operation"],
                    line["alert"],
                    line["kind"],
                    line["severity"],
                    line["loud"],
                    line["outcome"],
                    line["scope"],
                    line["cause"],
                    line["backoff_ms"]
                ])
            })
            .collect::<Vec<_>>()
    };
    let connected = |outcome: &str, cause: Value| {
        json!([
            "sink.send",
            null,
            "connected",
            null,
            false,
            outcome,
            null,
            cause,
            null
        ])
    };

    let head = "<b>Connected</b>";
    let critical = "<b>Critical</b> · <code>ai.free_day.level</code>";
    assert_eq!(
        given(&fake),
        [
            json!([chat, head, false, false]),
            json!([chat, critical, true, true]),
            json!([new_chat, head, false, false]),
        ]
    );
    assert_eq!(
        given(&other),
        [
            json!([chat, head, false, false]),
            json!([chat, head, false, false])
        ]
    );
    assert_eq!(
        [told_first, alert_recorded, told_moved, told_rotated],
        [1, 1, 2, 3]
    );
    assert_eq!(
        kept.into_iter()
            .map(|(digest, _)| digest)
            .collect::<Vec<_>>(),
        [
            digest(&fake.url, FakeBotApi::TOKEN, chat),
            digest(&fake.url, FakeBotApi::TOKEN, new_chat),
            digest(&other.url, other_token, chat),
        ]
    );
    // The first refusal backs off five seconds (spec §6.2).
    assert!(
        arrivals[1] - arrivals[0] >= Duration::from_millis(4_900),
        "{:?} apart",
        arrivals[1] - arrivals[0]
    );
    assert_eq!(said(&started), [connected("sent", Value::Null)]);
    assert_eq!(
        said(&restarted),
        [json!([
            "sink.send",
            1,
            "new",
            "critical",
            true,
            "sent",
            null,
            null,
            null
        ])]
    );
    assert_eq!(said(&moved), [connected("sent", Value::Null)]);
    assert_eq!(
        said(&rotated),
        [
            connected("failed", json!("status_502")),
            json!([
                "sink.telegram",
                null,
                "connected",
                null,
                null,
                null,
                "sink",
                "status_502",
                5_000
            ]),
            connected("sent", Value::Null),
        ]
    );
    for stopped in [&started, &restarted, &moved, &rotated] {
        assert_eq!((stopped.code, stopped.stderr.as_str()), (Some(0), ""));
    }
    let text = [&started, &restarted, &moved, &rotated]
        .map(|stopped| serde_json::to_string(&stopped.lines).unwrap())
        .concat();
    for private in [
        FakeBotApi::TOKEN,
        other_token,
        &chat_id[1..],
        &new_chat_id[1..],
        &owner,
        "Connected",
        "Windmill analytics",
    ] {
        assert!(!text.contains(private), "the lines hold {private}");
    }
    database.finish().await;
}
