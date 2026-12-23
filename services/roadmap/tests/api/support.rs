use std::collections::BTreeMap;
use std::env;
use std::io;
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::routing::{post, put};
use futures_util::{FutureExt, StreamExt};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use server::clock::WallClock;
use server::config::{Config, Variables};
use server::errors::RunError;
use server::service::Service;
use server::telemetry::Telemetry;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use sync_server::ports::clock::Clock;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use tracing::Dispatch;
use tracing::subscriber::{DefaultGuard, NoSubscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use url::Url;

// A database beside ROADMAP_TEST_DATABASE_URL's for one test, by its URL, dropped even if the test fails.
pub async fn with_database(test_name: &str, test: impl AsyncFnOnce(&str)) {
    let maintenance = env::var("ROADMAP_TEST_DATABASE_URL")
        .expect("ROADMAP_TEST_DATABASE_URL names the database to create test databases beside");
    let name = format!("roadmap_pg_test_{test_name}_{}", process::id());
    let mut database_url = Url::parse(&maintenance).unwrap();
    database_url.set_path(&format!("/{name}"));
    let admin_options: PgConnectOptions = maintenance.parse().unwrap();
    let mut admin = PgConnection::connect_with(&admin_options).await.unwrap();

    let outcome = AssertUnwindSafe(async {
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();
        test(database_url.as_str()).await;
    })
    .catch_unwind()
    .await;

    let drop = format!("drop database if exists {name} with (force)");
    admin.execute(AssertSqlSafe(drop)).await.unwrap();
    if let Err(panic) = outcome {
        resume_unwind(panic);
    }
}

// What a replica of the account pushes, through the token it resolves by: its intents, numbered from 1.
pub struct Push<'a> {
    pub token: &'a str,
    pub account: &'a str,
    pub replica: &'a str,
    pub intents: Vec<Value>,
}

// A roadmap's first two intents: its tree record in the account's roadmap, then one step in the tree.
pub fn roadmap(tree: &str) -> Vec<Value> {
    let listed = json!({"n": 1, "scope": "self/roadmap", "d": [{"t": "tree", "id": tree,
        "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}]});
    let step = json!({"n": 2, "scope": format!("tree/{tree}"), "d": [{"t": "node", "id": "big-task",
        "born": "1000:1:r_aaaaaaaaaaaa", "life": ["alive", "1000:1:r_aaaaaaaaaaaa"],
        "f": {"label": ["Big task", "1000:1:r_aaaaaaaaaaaa"]}}]});

    vec![listed, step]
}

// Ann's public "Learn to sail" t_…1 of three steps, her mark completing "Rig the boat" in her overlay of it.
pub fn sailing() -> Vec<Value> {
    let stamp = |counter: u32| format!("1000:{counter}:r_aaaaaaaaaaaa");
    let step = |id: &str, label: &str, counter: u32| {
        json!({"t": "node", "id": id, "born": stamp(counter), "life": ["alive", stamp(counter)],
            "f": {"label": [label, stamp(counter)], "color": ["sky", stamp(counter)]}})
    };
    let listed = json!({"n": 1, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000001",
        "born": stamp(0), "life": ["alive", stamp(0)]}]});
    let content = json!({"n": 2, "scope": "tree/t_0000000000000001", "d": [
        {"t": "meta", "id": "meta", "f": {"title": ["Learn to sail", stamp(1)], "visibility": ["public", stamp(1)]}},
        step("rig-the-boat", "Rig the boat", 2),
        step("hoist-the-sail", "Hoist the sail", 3),
        step("dock", "Dock", 4),
    ]});
    let marked = json!({"n": 3, "scope": "self/overlay/t_0000000000000001", "d": [{"t": "progress",
        "id": "rig-the-boat", "f": {"mark": [{"status": "complete", "outOfOrder": false}, stamp(5)]}}]});

    vec![listed, content, marked]
}

// The service as its binary runs it, on ports of its own, over the database given.
pub struct Served {
    public: SocketAddr,
    internal: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<Result<(), RunError>>,
}

impl Served {
    // The deployment the tests serve: ports of its own, over the database given, with a platform nobody serves.
    pub fn config(database_url: &str) -> Config {
        Self::config_with_platform(database_url, "http://127.0.0.1:9")
    }

    // The deployment the tests serve, its credentials resolved by the platform at `platform_url`.
    pub fn config_with_platform(database_url: &str, platform_url: &str) -> Config {
        Self::config_on_engine(database_url, platform_url, "8")
    }

    // The deployment the tests serve, its credentials resolved at `platform_url` and its engine on `connections` workers.
    pub fn config_on_engine(database_url: &str, platform_url: &str, connections: &str) -> Config {
        let web_root = Self::web_root();
        let variables = [
            ("ROADMAP_DATABASE_URL", database_url),
            ("ROADMAP_PUBLIC_ADDRESS", "127.0.0.1:0"),
            ("ROADMAP_INTERNAL_ADDRESS", "127.0.0.1:0"),
            ("ROADMAP_ENGINE_CONNECTIONS", connections),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("WINDMILL_API_URL", "https://api.windmill.works"),
            ("WINDMILL_ALLOWED_ORIGINS", "http://localhost:5173"),
            ("ROADMAP_PLATFORM_URL", platform_url),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
            ("WINDMILL_WEB_ROOT", &web_root),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));

        Config::new(&Variables::new(BTreeMap::from(variables))).unwrap()
    }

    // The web root the pages read: the fixture shells beside these tests.
    pub fn web_root() -> String {
        format!("{}/../../tests/api/web", env!("CARGO_MANIFEST_DIR"))
    }

    pub async fn new(database_url: &str) -> Self {
        Self::serve(&Self::config(database_url), Arc::new(WallClock)).await
    }

    // The service on the clock given: the wall's, or one the test sets so what the service stamps is known ahead.
    pub async fn serve(config: &Config, clock: Arc<dyn Clock>) -> Self {
        let service = Service::start(config, clock).await.unwrap();
        let public = service.public_address().unwrap();
        let internal = service.internal_address().unwrap();
        let stop = CancellationToken::new();
        let task = tokio::spawn(service.serve(stop.clone()));

        Self {
            public,
            internal,
            stop,
            task,
        }
    }

    pub fn public_address(&self) -> SocketAddr {
        self.public
    }

    pub fn public_url(&self, path: &str) -> String {
        format!("http://{}{path}", self.public)
    }

    pub fn internal_url(&self, path: &str) -> String {
        format!("http://{}{path}", self.internal)
    }

    // A request to an internal door, carrying the internal secret as the C++ backend does.
    pub fn internal(&self, method: Method, path: &str) -> RequestBuilder {
        let client = reqwest::Client::new();
        client.request(method, self.internal_url(path)).bearer_auth("Big internal secret")
    }

    // The push's intents through the sync door, again from where it asks for a retry; each intent's result, in order.
    pub async fn push(&self, push: Push<'_>) -> Vec<Value> {
        let client = reqwest::Client::new();

        let mut pending = push.intents;
        let mut results = Vec::new();
        while !pending.is_empty() {
            let sent = json!({
                "replica": push.replica,
                "account": push.account,
                "ackThrough": 0,
                "intents": pending,
            });
            let pushed: Value = client
                .post(self.public_url("/roadmap/v1/sync/push"))
                .bearer_auth(push.token)
                .header("sync-schema", "17")
                .json(&sent)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            results.extend(pushed["results"].as_array().unwrap().iter().cloned());

            let Some(retry) = pushed.get("retry").filter(|retry| !retry.is_null()) else {
                break;
            };
            let after = Duration::from_millis(retry["retryAfterMs"].as_u64().unwrap());
            tokio::time::sleep(after).await;
            let from = retry["n"].as_u64().unwrap();
            pending.retain(|intent| intent["n"].as_u64().unwrap() >= from);
        }
        results
    }

    // A live socket opened on the token, as a phone opens one: no origin, its bearer in the head.
    pub async fn open_live(&self, token: &str) -> WebSocketStream<TcpStream> {
        let url = format!("ws://{}/roadmap/v1/sync/live?schema=17", self.public);
        let mut request = url.into_client_request().unwrap();
        let bearer = format!("Bearer {token}").parse().unwrap();
        request.headers_mut().insert("authorization", bearer);

        let stream = TcpStream::connect(self.public).await.unwrap();
        let (socket, _switched) = tokio_tungstenite::client_async(request, stream).await.unwrap();
        socket
    }

    pub async fn stop(self) -> Result<(), RunError> {
        self.stop.cancel();
        self.ended().await
    }

    pub async fn ended(self) -> Result<(), RunError> {
        self.task.await.unwrap()
    }
}

// Every line the service writes on this test's thread, kept as production keeps them: its crates' from INFO, as JSON.
#[derive(Clone, Default)]
pub struct CapturedLines(Arc<Mutex<Vec<u8>>>);

impl CapturedLines {
    // The lines go here while both stay: the service's tasks run on the test's thread, its engine's carry it along.
    pub fn install(&self) -> (DefaultGuard, Dispatch) {
        let kept =
            Targets::new().with_targets(Telemetry::CRATES.map(|name| (name, LevelFilter::INFO)));
        let lines = Telemetry::json_lines(self.clone()).with_filter(kept);
        let capturing =
            tracing::subscriber::set_default(tracing_subscriber::registry().with(lines));

        // With one dispatcher alone, tracing caches a callsite another test's thread meets first as `never` for all.
        let idle = Dispatch::new(NoSubscriber::default());

        (capturing, idle)
    }

    pub fn lines(&self) -> Vec<Value> {
        let written = self.0.lock().unwrap().clone();
        let written = String::from_utf8(written).unwrap();
        written.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

impl io::Write for CapturedLines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'writer> MakeWriter<'writer> for CapturedLines {
    type Writer = Self;

    fn make_writer(&'writer self) -> Self::Writer {
        self.clone()
    }
}

// The next thing a live socket hears: a text as it came, a close by its code, or none once ended or silent for 5 s.
pub async fn hear(socket: &mut WebSocketStream<TcpStream>) -> Option<String> {
    let heard = tokio::time::timeout(Duration::from_secs(5), socket.next()).await.ok()?;

    match heard? {
        Ok(Message::Text(text)) => Some(text.as_str().to_owned()),
        Ok(Message::Close(frame)) => Some(format!("close {}", u16::from(frame.unwrap().code))),
        Ok(Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {
            unreachable!("a live socket sends texts and its close")
        }
        Err(error) => Some(format!("ended: {error}")),
    }
}

// Every row of the `sync` and `roadmap` tables the catalog lists, by its primary key: scope ids by key, bytes as text.
pub async fn service_keys(connection: &mut PgConnection) -> BTreeMap<String, Vec<String>> {
    let tables: Vec<String> = sqlx::query_scalar(
        "select table_schema || '.' || table_name from information_schema.tables
         where table_schema in ('sync', 'roadmap') and table_type = 'BASE TABLE'
         order by 1",
    )
    .fetch_all(&mut *connection)
    .await
    .unwrap();
    let scopes: BTreeMap<i64, String> = sqlx::query_as("select id, key from sync.scopes")
        .fetch_all(&mut *connection)
        .await
        .unwrap()
        .into_iter()
        .collect();

    let mut keys = BTreeMap::new();
    for table in tables {
        let columns: Vec<String> = sqlx::query_scalar(
            "select a.attname::text from pg_index i
             join pg_attribute a on a.attrelid = i.indrelid and a.attnum = any(i.indkey)
             where i.indrelid = $1::regclass and i.indisprimary
             order by array_position(i.indkey::smallint[], a.attnum)",
        )
        .bind(&table)
        .fetch_all(&mut *connection)
        .await
        .unwrap();

        let listed = columns.join(", ");
        let select =
            format!("select json_build_array({listed})::text from {table} order by {listed}");
        let rows: Vec<String> =
            sqlx::query_scalar(AssertSqlSafe(select)).fetch_all(&mut *connection).await.unwrap();

        let mut named = Vec::new();
        for row in rows {
            let values: Vec<Value> = serde_json::from_str(&row).unwrap();
            let mut parts = Vec::new();
            for (column, value) in columns.iter().zip(values) {
                let scope_id = column == "scope_id" || (table == "sync.scopes" && column == "id");
                let part = match value {
                    Value::Number(id) if scope_id => {
                        let id = id.as_i64().unwrap();
                        scopes.get(&id).cloned().unwrap_or_else(|| format!("scope #{id}"))
                    }
                    Value::String(text) => match text.strip_prefix("\\x") {
                        Some(hex) => {
                            let bytes: Vec<u8> = (0..hex.len())
                                .step_by(2)
                                .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                                .collect();
                            String::from_utf8(bytes).unwrap_or(text)
                        }
                        None => text,
                    },
                    Value::Null
                    | Value::Bool(_)
                    | Value::Number(_)
                    | Value::Array(_)
                    | Value::Object(_) => value.to_string(),
                };
                parts.push(part);
            }
            named.push(parts.join(" "));
        }
        keys.insert(table, named);
    }
    keys
}

// Waits until the listing worker has refreshed every stale listing, as it does within its rest of 2 s.
pub async fn wait_for_listings(connection: &mut PgConnection) {
    for _ in 0..100 {
        let stale: i64 =
            sqlx::query_scalar("select count(*) from roadmap.refreshes where state <> 'fresh'")
                .fetch_one(&mut *connection)
                .await
                .unwrap();
        if stale == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the listing worker left stale listings for 10 s");
}

// The C++ backend's doors as tests play them: each token a session of its account until marked unusable, asks counted.
pub struct Platform {
    url: String,
    sessions: Arc<Mutex<BTreeMap<String, String>>>,
    asked: Arc<Mutex<BTreeMap<String, usize>>>,
}

impl Platform {
    pub async fn serve(accounts_by_token: &BTreeMap<&str, &str>) -> Self {
        let sessions: BTreeMap<String, String> = accounts_by_token
            .iter()
            .map(|(token, account)| (token.to_string(), account.to_string()))
            .collect();
        let sessions = Arc::new(Mutex::new(sessions));
        let asked = Arc::new(Mutex::new(BTreeMap::new()));

        let resolving = Arc::clone(&sessions);
        let counting = Arc::clone(&asked);
        let resolve = post(async move |Json(body): Json<Value>| {
            let token = body["token"].as_str().unwrap_or_default().to_owned();
            *counting.lock().unwrap().entry(token.clone()).or_default() += 1;

            let account = resolving.lock().unwrap().get(&token).cloned();
            match account {
                Some(account) => Json(json!({
                    "kind": "session",
                    "id": token,
                    "account": account,
                    "expiresAt": 4_102_444_800_000_u64,
                })),
                None => Json(json!({"kind": "unknown"})),
            }
        });
        let doors = axum::Router::new().route("/internal/credentials/resolve", resolve).route(
            "/internal/sessions/{sid}/replicas/roadmap",
            put(async || StatusCode::NO_CONTENT),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, doors).await });

        Self {
            url,
            sessions,
            asked,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn mark_unusable(&self, token: &str) {
        self.sessions.lock().unwrap().remove(token);
    }

    pub fn asked(&self, token: &str) -> usize {
        self.asked.lock().unwrap().get(token).copied().unwrap_or_default()
    }
}
