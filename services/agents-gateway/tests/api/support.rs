use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agents_gateway::config::Config;
use agents_gateway::service::Service;
use axum::Router;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::response::{IntoResponse, Response};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use service_process::environment::Variables;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::{CancellationToken, DropGuard};

// The gateway in front of the services at these addresses, on a port of its own, until it is dropped.
pub struct ServedGateway {
    address: SocketAddr,
    client: Client,
    _stop: DropGuard,
}

impl ServedGateway {
    pub async fn start(garden: SocketAddr, orchard: SocketAddr, reach: Duration) -> Self {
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
        let config = Config::new(&Variables::new(variables)).unwrap().with_reach(reach);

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
        Self::start_at("127.0.0.1:0".parse().unwrap(), answer).await
    }

    pub async fn start_at(address: SocketAddr, answer: fn(&Value) -> Response) -> Self {
        let listener = TcpListener::bind(address).await.unwrap();
        let address = listener.local_addr().unwrap();

        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = Arc::clone(&heard);
        let routes = Router::new().route(
            "/mcp",
            axum::routing::post(async move |headers: HeaderMap, body: String| {
                let bearer = headers[AUTHORIZATION].to_str().unwrap().to_owned();
                let message = serde_json::from_str(&body).unwrap();
                hears.lock().unwrap().push((bearer, body));
                answer(&message)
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

    // A port where nobody listens, until someone starts there.
    pub async fn no_one() -> SocketAddr {
        TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap()
    }
}

impl Drop for ProductService {
    fn drop(&mut self) {
        self.serving.abort();
    }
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
