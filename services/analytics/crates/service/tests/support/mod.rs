// Each test binary uses its own part of this support.
#![allow(dead_code)]

use serde_json::Value;
use sqlx::{Connection, PgConnection};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::MutexGuard;

// Unique across runs by the process id and the time, and across a run's parallel tests by a counter.
pub fn unique(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{}_{nanos}_{next}", std::process::id())
}

// A database of its own for one test, dropped by `finish`.
pub struct Database {
    pub name: String,
    pub url: String,
    pub source: String,
}

impl Database {
    pub async fn new() -> Self {
        let source = std::env::var("ANALYTICS_TEST_DATABASE_URL")
            .expect("service tests need a disposable PostgreSQL in ANALYTICS_TEST_DATABASE_URL");
        let name = unique("analytics_service");
        let mut admin = PgConnection::connect(&source).await.unwrap();
        execute(&mut admin, format!("CREATE DATABASE {name}")).await;
        let (base, _) = source.rsplit_once('/').unwrap();
        Self {
            url: format!("{base}/{name}"),
            name,
            source,
        }
    }

    pub async fn admin(&self) -> PgConnection {
        PgConnection::connect(&self.source).await.unwrap()
    }

    pub async fn finish(self) {
        let mut admin = self.admin().await;
        execute(
            &mut admin,
            format!("DROP DATABASE {} WITH (FORCE)", self.name),
        )
        .await;
    }
}

// The reader's role, its password and its two sessions belong to the whole server, so one test at a time holds a backend.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// The accounts service's database for one test, built by its migrations, with windmill_analytics_reader
// provisioned on it as analytics-db's provision.sh provisions it, counting days in New York; dropped by `finish`.
pub struct Backend {
    pub name: String,
    pub url: String,
    pub source: String,
    pub reader: String,
    _turn: MutexGuard<'static, ()>,
}

impl Backend {
    pub async fn new() -> Self {
        let turn = TURN.lock().await;
        let source = std::env::var("ANALYTICS_TEST_DATABASE_URL")
            .expect("service tests need a disposable PostgreSQL in ANALYTICS_TEST_DATABASE_URL");
        let name = unique("windmill");
        let password = unique("reader").replace('_', "");
        let mut admin = PgConnection::connect(&source).await.unwrap();
        execute(&mut admin, format!("CREATE DATABASE {name}")).await;
        // The role as provision.sh signs it in.
        execute(
            &mut admin,
            format!(
                "DO $$ BEGIN IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'windmill_analytics_reader') \
                 THEN CREATE ROLE windmill_analytics_reader; END IF; END $$; \
                 ALTER ROLE windmill_analytics_reader WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE \
                 NOREPLICATION NOBYPASSRLS PASSWORD '{password}'"
            ),
        )
        .await;
        admin.close().await.unwrap();
        let (base, _) = source.rsplit_once('/').unwrap();
        let (_, host) = base.split_once('@').unwrap();
        let backend = Self {
            reader: format!("postgresql://windmill_analytics_reader:{password}@{host}/{name}"),
            url: format!("{base}/{name}"),
            name,
            source,
            _turn: turn,
        };
        let psql = |arguments: &[&str]| {
            let output = Command::new("psql")
                .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../.."))
                .args(["-XAq", "-v", "ON_ERROR_STOP=1"])
                .args(arguments)
                .arg(&backend.url)
                .output()
                .expect("service tests provision the reader with psql");
            assert!(
                output.status.success(),
                "psql failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        let migrations = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../accounts/migrations");
        let mut migrations: Vec<_> = std::fs::read_dir(migrations)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        migrations.sort();
        for migration in &migrations {
            psql(&["-f", migration.to_str().unwrap()]);
        }
        psql(&[
            "-1",
            "-v",
            "VERBOSITY=terse",
            "-v",
            "zone=America/New_York",
            "-c",
            "set client_min_messages = warning",
            "-f",
            "backend/deploy/analytics-db/reader.sql",
        ]);
        backend
    }

    pub async fn admin(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    pub async fn run(&self, sql: &str) {
        let mut admin = self.admin().await;
        execute(&mut admin, sql.to_owned()).await;
        admin.close().await.unwrap();
    }

    pub async fn finish(self) {
        let mut admin = PgConnection::connect(&self.source).await.unwrap();
        execute(
            &mut admin,
            format!("DROP DATABASE {} WITH (FORCE)", self.name),
        )
        .await;
    }
}

// The advisory lock sqlx's Postgres migrator takes on a database: 0x3d32ad9e times the CRC-32 of the database's name.
pub fn sqlx_migration_lock(database: &str) -> i64 {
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

pub async fn execute(connection: &mut PgConnection, sql: String) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(connection)
        .await
        .unwrap();
}

// The JSON lines the service writes, captured where a test hands it a writer.
#[derive(Clone, Default)]
pub struct Lines {
    written: Arc<Mutex<Vec<u8>>>,
}

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.written
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Lines {
    pub fn text(&self) -> String {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8(written.clone()).unwrap()
    }

    pub fn parsed(&self) -> Vec<Value> {
        parse_lines(&self.text())
    }
}

pub fn parse_lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(|line| {
            serde_json::from_str(line).unwrap_or_else(|_| panic!("not a JSON line: {line}"))
        })
        .collect()
}

// Each line's operation and cause, with a run of identical pairs kept once: retries repeat at a pace tests do not fix.
// The service's steps in order, a repeated step once; retention runs on a clock of its own, so its line is left out.
pub fn steps(lines: &[Value]) -> Vec<(String, Option<String>)> {
    let mut steps: Vec<(String, Option<String>)> = Vec::new();
    for line in lines
        .iter()
        .filter(|line| line["operation"] != "samples.retain")
    {
        let step = (
            line["operation"].as_str().unwrap().to_owned(),
            line["cause"].as_str().map(str::to_owned),
        );
        if steps.last() != Some(&step) {
            steps.push(step);
        }
    }
    steps
}

pub fn without_timestamp(mut line: Value) -> Value {
    line.as_object_mut().unwrap().remove("timestamp");
    line
}

pub async fn until(what: &str, bound: Duration, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(
            started.elapsed() < bound,
            "{what} did not happen within {bound:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// A Sentry ingest on loopback that keeps every envelope it is sent and answers 200.
pub struct Collector {
    pub port: u16,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Collector {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::new()));
        let keeping = received.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let keeping = keeping.clone();
                std::thread::spawn(move || Self::serve(stream, &keeping));
            }
        });
        Self { port, received }
    }

    fn serve(stream: TcpStream, keeping: &Mutex<Vec<Vec<u8>>>) {
        let mut answer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        loop {
            let mut length = 0;
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            keeping
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(body);
            answer
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
                .unwrap();
        }
    }

    pub fn dsn(&self) -> String {
        format!("http://public@127.0.0.1:{}/1", self.port)
    }

    pub fn text(&self) -> String {
        let received = self.received.lock().unwrap_or_else(PoisonError::into_inner);
        received
            .iter()
            .map(|body| String::from_utf8_lossy(body).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    // Every item of every envelope as (type, payload), in the order they arrived.
    pub fn items(&self) -> Vec<(String, Value)> {
        let received = self.received.lock().unwrap_or_else(PoisonError::into_inner);
        received
            .iter()
            .flat_map(|body| {
                let text = String::from_utf8_lossy(body).into_owned();
                let lines: Vec<Value> = text
                    .lines()
                    .skip(1)
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                lines
                    .chunks(2)
                    .map(|item| {
                        (
                            item[0]["type"].as_str().unwrap().to_owned(),
                            item[1].clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub fn events(&self) -> Vec<Value> {
        self.items()
            .into_iter()
            .filter(|(kind, _)| kind == "event")
            .map(|(_, event)| event)
            .collect()
    }
}

// The AI service's budgets door on loopback: it answers `body` to a GET of /internal/v1/budgets that presents the
// secret it accepts, and 401 to anything else, as the AI service does. It counts every request.
pub struct FakeDoor {
    pub url: String,
    state: Arc<Mutex<DoorState>>,
}

struct DoorState {
    accepted: String,
    body: String,
    delay: Duration,
    requests: usize,
}

impl FakeDoor {
    pub fn start(accepted: &str, body: &Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(DoorState {
            accepted: accepted.to_owned(),
            body: body.to_string(),
            delay: Duration::ZERO,
            requests: 0,
        }));
        let serving = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let serving = serving.clone();
                std::thread::spawn(move || Self::serve(stream, &serving));
            }
        });
        Self { url, state }
    }

    fn serve(stream: TcpStream, state: &Mutex<DoorState>) {
        let mut answer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        loop {
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                if line == "\r\n" {
                    break;
                }
                head.push(line.trim_end().to_owned());
            }
            let authorization = head.iter().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("authorization")
                    .then(|| value.trim().to_owned())
            });
            let (status, body, delay) = {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                state.requests += 1;
                let door = head[0] == "GET /internal/v1/budgets HTTP/1.1";
                if door && authorization == Some(format!("Bearer {}", state.accepted)) {
                    ("200 OK", state.body.clone(), state.delay)
                } else {
                    (
                        "401 Unauthorized",
                        r#"{"code":"pass_signature"}"#.to_owned(),
                        state.delay,
                    )
                }
            };
            std::thread::sleep(delay);
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            if answer.write_all(response.as_bytes()).is_err() {
                return;
            }
        }
    }

    // What the door answers from now on to a read that presents its secret.
    pub fn answer(&self, body: &Value) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.body = body.to_string();
    }

    // How long the door takes from now on to answer a read.
    pub fn delay(&self, by: Duration) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.delay = by;
    }

    // The secret the door accepts from now on, as a rotation the reader has not followed.
    pub fn accept(&self, secret: &str) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.accepted = secret.to_owned();
    }

    pub fn requests(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .requests
    }
}
