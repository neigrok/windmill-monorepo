use std::collections::BTreeMap;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::routing::{post, put};
use futures_util::StreamExt;
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use server::config::Config;
use server::service::Service;
use service_process::environment::Variables;
use service_process::telemetry::CapturedLines;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use sync_server::ports::clock::Clock;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use url::Url;

// John's gym served over a database of the test's own, dropped even if the test fails, from noon of 2026-10-05.
pub async fn with_gym(test_name: &str, test: impl AsyncFnOnce(&Served)) {
    let variable = "GYM_TEST_DATABASE_URL";
    let name = format!("gyms_api_{test_name}");
    let database = ScratchDatabase::new(variable, &name).await.unwrap();

    database
        .lend(async |options| {
            let mut database_url = Url::parse(&env::var(variable).unwrap()).unwrap();
            database_url.set_path(&format!("/{}", options.get_database().unwrap()));

            let captured = CapturedLines::new();
            let _installed = captured.install();
            let clock = Arc::new(MemoryClock::new(EpochMs::new(Served::NOON).unwrap()));
            let config = Served::config(database_url.as_str(), &Served::platform().await);
            let service = Service::start(&config, Arc::clone(&clock) as Arc<dyn Clock>);
            let service = service.await.unwrap();

            let stop = CancellationToken::new();
            let served = Served {
                public: service.public_address().unwrap(),
                internal: service.internal_address().unwrap(),
                database_url: database_url.to_string(),
                clock,
                captured,
            };
            let serving = tokio::spawn(service.serve(stop.clone()));

            test(&served).await;

            stop.cancel();
            serving.await.unwrap().unwrap();
        })
        .await
        .unwrap();
}

// The service as its binary runs it, on ports of its own.
pub struct Served {
    public: SocketAddr,
    internal: SocketAddr,
    database_url: String,
    clock: Arc<MemoryClock>,
    captured: CapturedLines,
}

impl Served {
    pub const NOON: u64 = 1_791_201_600_000;

    // An instant so many minutes after noon.
    pub fn at(minutes: u64) -> u64 {
        Self::NOON + minutes * 60_000
    }

    pub fn config(database_url: &str, platform_url: &str) -> Config {
        let variables = [
            ("GYM_DATABASE_URL", database_url),
            ("GYM_PUBLIC_ADDRESS", "127.0.0.1:0"),
            ("GYM_INTERNAL_ADDRESS", "127.0.0.1:0"),
            ("GYM_ENGINE_CONNECTIONS", "4"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("WINDMILL_API_URL", "https://api.windmill.works"),
            ("GYM_PLATFORM_URL", platform_url),
            ("GYM_PLATFORM_SECRET", "Big secret"),
            ("GYM_INTERNAL_SECRET", "Big internal secret"),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));

        Config::new(&Variables::new(BTreeMap::from(variables))).unwrap()
    }

    // The backend's doors as a test plays them: `john-session` is John's phone, `john-key` his agent's, no other is anyone's.
    pub async fn platform() -> String {
        let resolve = post(
            async |Json(body): Json<Value>| match body["token"].as_str() {
                Some("john-session") => Json(json!({
                    "kind": "session", "id": "s-john", "account": "john-doe", "expiresAt": 4_102_444_800_000_u64,
                })),
                Some("john-key") => Json(json!({
                    "kind": "mcpKey", "id": "k-john", "account": "john-doe", "name": "Big laptop",
                    "grants": ["gym:read", "gym:write", "gym:delete"],
                })),
                Some(_) | None => Json(json!({"kind": "unknown"})),
            },
        );
        let doors = axum::Router::new().route("/internal/credentials/resolve", resolve).route(
            "/internal/sessions/{sid}/replicas/gym",
            put(async || StatusCode::NO_CONTENT),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, doors).await });
        url
    }

    pub fn database_url(&self) -> &str {
        &self.database_url
    }

    pub fn set_clock(&self, minutes: u64) {
        self.clock.set(EpochMs::new(Self::at(minutes)).unwrap());
    }

    // Every line the service kept so far, from INFO up as it runs.
    pub fn lines(&self) -> Vec<Value> {
        let lines = self.captured.lines();
        let lines = lines.lines().map(|line| serde_json::from_str(line).unwrap());
        lines
            .filter(|line: &Value| {
                ["INFO", "WARN", "ERROR"].contains(&line["level"].as_str().unwrap())
            })
            .collect()
    }

    // A request to an internal door, as the backend sends one.
    pub async fn ask_internal(&self, method: Method, path: &str) -> (u16, Value) {
        let url = format!("http://{}{path}", self.internal);
        let sent = reqwest::Client::new().request(method, url).bearer_auth("Big internal secret");
        let answered = sent.send().await.unwrap();

        let status = answered.status().as_u16();
        (status, answered.json().await.unwrap_or_default())
    }

    // A request to a REST route, on a connection of its own.
    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("http://{}/gym/v1{path}", self.public);
        reqwest::Client::new().request(method, url)
    }

    // A request to a REST route by whoever holds `token`, and what it is answered; no body is null.
    pub async fn ask(&self, method: Method, path: &str, token: &str, body: Value) -> (u16, Value) {
        let mut sent = self.request(method, path);
        if !token.is_empty() {
            sent = sent.bearer_auth(token);
        }
        if !body.is_null() {
            sent = sent.json(&body);
        }
        let answered = sent.send().await.unwrap();

        let status = answered.status().as_u16();
        (status, answered.json().await.unwrap_or_default())
    }

    // What John's agent is answered to a call of a tool, in a session it opens for it.
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Value {
        let url = format!("http://{}/gym/mcp", self.public);
        let send = |body: Value| {
            let sent = reqwest::Client::new().post(&url).bearer_auth("john-key");
            sent.json(&body)
        };

        let opened = send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
        let opened = opened.send().await.unwrap();
        let session = opened.headers()["mcp-session-id"].clone();

        let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let answered = send(call).header("mcp-session-id", session).send().await.unwrap();
        let answered: Value = answered.json().await.unwrap();

        match answered["result"].get("structuredContent") {
            Some(answer) => answer.clone(),
            None => answered,
        }
    }

    // John's phone pushes its writes, numbered as they come, and each one's answer.
    pub async fn push(&self, intents: Value) -> Value {
        let pushed = json!({"replica": "rp_00000000000000000000000000000001", "account": "john-doe",
            "ackThrough": 0, "intents": intents});

        self.sync("push", pushed).await["results"].clone()
    }

    // Every row of John's gym as his phone pulls it: its type, its id, and what its registers hold.
    pub async fn pull(&self) -> Vec<(String, String, Value)> {
        let asked = json!({"scopes": [{"scope": "self/gym", "cursor": null}]});
        let pulled = self.sync("pull", asked).await;

        let rows = pulled["pages"][0]["rows"].as_array().unwrap().iter();
        rows.map(|row| {
            let named = |member: &str| row[member].as_str().unwrap().to_owned();
            let held = row["f"].as_object().into_iter().flatten();
            let held = held.map(|(register, written)| (register.clone(), written[0].clone()));
            (named("t"), named("id"), held.collect())
        })
        .collect()
    }

    async fn sync(&self, door: &str, body: Value) -> Value {
        let url = format!("http://{}/gym/v1/sync/{door}", self.public);
        let sent = reqwest::Client::new().post(url).bearer_auth("john-session");
        let answered = sent.header("sync-schema", "17").json(&body).send().await.unwrap();

        answered.json().await.unwrap()
    }

    // A live socket as John's phone opens one: no origin, its bearer in the head.
    pub async fn open_live(&self) -> WebSocketStream<TcpStream> {
        let url = format!("ws://{}/gym/v1/sync/live?schema=17", self.public);
        let mut request = url.into_client_request().unwrap();
        request.headers_mut().insert("authorization", "Bearer john-session".parse().unwrap());

        let stream = TcpStream::connect(self.public).await.unwrap();
        let (socket, _switched) = tokio_tungstenite::client_async(request, stream).await.unwrap();
        socket
    }
}

// The next text a live socket hears, or why it hears none within 5 s.
pub async fn hear(socket: &mut WebSocketStream<TcpStream>) -> String {
    match tokio::time::timeout(Duration::from_secs(5), socket.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => text.as_str().to_owned(),
        heard => format!("{heard:?}"),
    }
}
