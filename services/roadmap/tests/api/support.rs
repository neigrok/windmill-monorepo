use std::collections::BTreeMap;
use std::env;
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
use server::config::{Config, Variables};
use server::errors::RunError;
use server::service::Service;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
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
        let variables = [
            ("ROADMAP_DATABASE_URL", database_url),
            ("ROADMAP_PUBLIC_ADDRESS", "127.0.0.1:0"),
            ("ROADMAP_INTERNAL_ADDRESS", "127.0.0.1:0"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("WINDMILL_API_URL", "https://api.windmill.works"),
            ("WINDMILL_ALLOWED_ORIGINS", "http://localhost:5173"),
            ("ROADMAP_PLATFORM_URL", platform_url),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));

        Config::new(&Variables::new(BTreeMap::from(variables))).unwrap()
    }

    pub async fn new(database_url: &str) -> Self {
        Self::serve(&Self::config(database_url)).await
    }

    pub async fn serve(config: &Config) -> Self {
        let service = Service::start(config).await.unwrap();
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

    // A roadmap, its tree record and one step, pushed through the sync door as the account's replica; again from
    // where the door asks for a retry, until every intent is answered. Each intent's result, in order.
    pub async fn push_roadmap(
        &self,
        token: &str,
        account: &str,
        replica: &str,
        tree: &str,
    ) -> Vec<Value> {
        let roadmap = json!({"n": 1, "scope": "self/roadmap", "d": [{"t": "tree", "id": tree,
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}]});
        let step = json!({"n": 2, "scope": format!("tree/{tree}"), "d": [{"t": "node", "id": "big-task",
            "born": "1000:1:r_aaaaaaaaaaaa", "life": ["alive", "1000:1:r_aaaaaaaaaaaa"],
            "f": {"label": ["Big task", "1000:1:r_aaaaaaaaaaaa"]}}]});
        let client = reqwest::Client::new();

        let mut pending = vec![roadmap, step];
        let mut results = Vec::new();
        while !pending.is_empty() {
            let push = json!({
                "replica": replica,
                "account": account,
                "ackThrough": 0,
                "intents": pending,
            });
            let pushed: Value = client
                .post(self.public_url("/roadmap/v1/sync/push"))
                .bearer_auth(token)
                .header("sync-schema", "17")
                .json(&push)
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
            tokio::time::sleep(Duration::from_millis(
                retry["retryAfterMs"].as_u64().unwrap(),
            ))
            .await;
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

// The next thing a live socket hears: a text as it came, a close by its code, or none once it ended or was silent
// for 5 s.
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

// Every row of every table the service owns, the library's `sync` schema and roadmap's own, as text by table: the
// tables are read from the database's catalog, so a table added later is read too.
pub async fn service_rows(connection: &mut PgConnection) -> BTreeMap<String, Vec<String>> {
    let tables: Vec<String> = sqlx::query_scalar(
        "select table_schema || '.' || table_name from information_schema.tables
         where table_schema in ('sync', 'roadmap') and table_type = 'BASE TABLE'
         order by 1",
    )
    .fetch_all(&mut *connection)
    .await
    .unwrap();

    let mut rows = BTreeMap::new();
    for table in tables {
        let select = format!("select row_to_json(t)::text from {table} t order by 1");
        let held: Vec<String> =
            sqlx::query_scalar(AssertSqlSafe(select)).fetch_all(&mut *connection).await.unwrap();
        rows.insert(table, held);
    }
    rows
}

// The C++ backend's internal doors as the tests play them: each token given resolves, for the account given, to a
// session whose id is the token, until the test marks it unusable as the platform does before it calls the revoke
// door. Every resolution asked is counted by its token, and every replica reported is taken.
pub struct Platform {
    url: String,
    sessions: Arc<Mutex<BTreeMap<String, String>>>,
    asked: Arc<Mutex<BTreeMap<String, usize>>>,
}

impl Platform {
    pub async fn serve(sessions: &[(&str, &str)]) -> Self {
        let sessions: BTreeMap<String, String> = sessions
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
