use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agents_gateway::config::Config;
use agents_gateway::service::Service;
use agents_gateway::waits::Waits;
use axum::Router;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use service_process::environment::Variables;
use service_process::telemetry::CapturedLines;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tokio_util::sync::{CancellationToken, DropGuard};

// The gateway in front of the services at these addresses, on a port of its own, until it is dropped.
pub struct ServedGateway {
    address: SocketAddr,
    client: Client,
    _stop: DropGuard,
}

impl ServedGateway {
    pub async fn start(garden: SocketAddr, orchard: SocketAddr, waits: Waits) -> Self {
        let variables = BTreeMap::from([
            ("AGENTS_GATEWAY_ADDRESS".into(), "127.0.0.1:0".into()),
            (
                "AGENTS_GATEWAY_SERVICES".into(),
                format!("garden=http://{garden},orchard=http://{orchard}").into(),
            ),
            ("WINDMILL_API_URL".into(), "https://windmill.example".into()),
            (
                "WINDMILL_MCP_ALLOWED_ORIGINS".into(),
                "https://inspector.example".into(),
            ),
        ]);
        let config = Config::new(&Variables::new(variables)).unwrap().with_waits(waits);

        let service = Service::start(&config).await.unwrap();
        let address = service.address().unwrap();
        let stop = CancellationToken::new();
        tokio::spawn(service.serve(stop.clone()));

        Self {
            address,
            client: Client::builder().timeout(Duration::from_secs(20)).build().unwrap(),
            _stop: stop.drop_guard(),
        }
    }

    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client.request(method, format!("http://{}{path}", self.address))
    }

    // One message of John Doe's, as his client sends it.
    pub fn message(&self, message: &Value) -> RequestBuilder {
        self.request(Method::POST, "/mcp")
            .header(AUTHORIZATION, "Bearer john-doe-key")
            .body(message.to_string())
    }

    pub async fn answer(&self, message: &Value) -> Value {
        self.message(message).send().await.unwrap().json().await.unwrap()
    }
}

// A made-up product's service, which answers MCP by `answer` and keeps what it was sent: whose bearer, and the body as it came.
pub struct ProductService {
    address: SocketAddr,
    heard: Arc<Mutex<Vec<(String, String)>>>,
    serving: JoinHandle<()>,
}

impl ProductService {
    pub async fn start(answer: fn(&Value) -> Response) -> Self {
        Self::start_at("127.0.0.1:0".parse().unwrap(), 0, answer).await
    }

    // One that is busy for the first requests it is sent.
    pub async fn start_at(
        address: SocketAddr,
        busy_for: usize,
        answer: fn(&Value) -> Response,
    ) -> Self {
        let listener = TcpListener::bind(address).await.unwrap();
        let address = listener.local_addr().unwrap();

        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = Arc::clone(&heard);
        let routes = Router::new().route(
            "/mcp",
            axum::routing::post(async move |headers: HeaderMap, body: String| {
                let bearer = headers[AUTHORIZATION].to_str().unwrap().to_owned();
                let message = serde_json::from_str(&body).unwrap();
                let mut heard = hears.lock().unwrap();
                heard.push((bearer, body));
                match heard.len() > busy_for {
                    true => answer(&message),
                    false => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                }
            }),
        );
        let serving = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });

        Self {
            address,
            heard,
            serving,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn heard(&self) -> Vec<(String, String)> {
        self.heard.lock().unwrap().clone()
    }

    // Where nobody listens: no system hands port 1 out, so no other test can come to stand there.
    pub fn no_one() -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 1))
    }

    // A port of its own for a service that starts later.
    pub async fn free_port() -> SocketAddr {
        TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap()
    }
}

impl Drop for ProductService {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

// A service that breaks: it takes a request, writes `told` for an answer, stays so long and hangs up.
pub struct BreakingService {
    address: SocketAddr,
    taken: Arc<AtomicUsize>,
    serving: JoinHandle<()>,
}

impl BreakingService {
    pub async fn start(told: &'static str, stays: Duration) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();

        let taken = Arc::new(AtomicUsize::new(0));
        let takes = Arc::clone(&taken);
        let serving = tokio::spawn(async move {
            loop {
                let (mut connection, _) = listener.accept().await.unwrap();
                let _read = connection.read(&mut [0; 4_096]).await;
                takes.fetch_add(1, Ordering::SeqCst);
                let _written = connection.write_all(told.as_bytes()).await;
                sleep(stays).await;
            }
        });

        Self {
            address,
            taken,
            serving,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn taken(&self) -> usize {
        self.taken.load(Ordering::SeqCst)
    }
}

impl Drop for BreakingService {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

// Every line whole but for when it was written and how long its work took.
pub fn told(captured: &CapturedLines) -> Vec<Value> {
    let lines = captured.lines();
    let lines = lines.lines().map(|line| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        let fields = line.as_object_mut().unwrap();
        fields.remove("timestamp").unwrap();
        fields.remove("duration_ms");
        line
    });
    lines.collect()
}

// What garden and orchard answer to the three questions every service is asked, and to a call.
pub fn garden(message: &Value) -> Response {
    let result = match message["method"].as_str().unwrap() {
        "initialize" => json!({"instructions": "Garden: water at dusk."}),
        "tools/list" => json!({"tools": [{"name": "garden_dig"}]}),
        "resources/list" => json!({"resources": [{"uri": "windmill://garden/almanac"}]}),
        method => json!({"garden": method}),
    };
    json!({"id": message["id"], "jsonrpc": "2.0", "result": result}).to_string().into_response()
}

pub fn orchard(message: &Value) -> Response {
    let result = match message["method"].as_str().unwrap() {
        "initialize" => json!({"instructions": "Orchard: pick in the morning."}),
        "tools/list" => json!({"tools": [{"name": "orchard_pick"}]}),
        "resources/list" => json!({"resources": []}),
        method => json!({"orchard": method}),
    };
    json!({"id": message["id"], "jsonrpc": "2.0", "result": result}).to_string().into_response()
}
