use std::collections::BTreeMap;
use std::env;
use std::net::SocketAddr;

use axum::routing::post;
use axum::{Json, Router};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use service_process::environment::Variables;
use service_shell::errors::RunError;
use service_shell::product::Product;
use service_shell::running::Running;
use sync_conformance::scratch_database::ScratchDatabase;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

// A database beside SERVICE_TEST_DATABASE_URL's for one test, by its URL, dropped even if the test fails.
pub async fn with_database(test_name: &str, test: impl AsyncFnOnce(&str)) {
    let variable = "SERVICE_TEST_DATABASE_URL";
    let name = format!("service_pg_test_{test_name}");
    let database = ScratchDatabase::new(variable, &name).await.unwrap();

    database
        .lend(async |options| {
            let mut database_url = Url::parse(&env::var(variable).unwrap()).unwrap();
            database_url.set_path(&format!("/{}", options.get_database().unwrap()));
            test(database_url.as_str()).await;
        })
        .await
        .unwrap();
}

// A platform that knows two of John Doe's credentials: `johns-session`, and `johns-key` with one product's read grant.
pub async fn serve_platform() -> String {
    let resolve = post(async |Json(asked): Json<Value>| {
        let resolved = match asked["token"].as_str() {
            Some("johns-session") => json!({
                "kind": "session",
                "id": "s-john",
                "account": "john-doe",
                "expiresAt": 4_102_444_800_000_u64,
            }),
            Some("johns-key") => json!({
                "kind": "mcpKey",
                "id": "k-john",
                "account": "john-doe",
                "name": "Big laptop",
                "grants": ["garden:read", "orchard:write"],
            }),
            Some(_) | None => json!({"kind": "unknown"}),
        };
        Json(resolved)
    });
    let doors = Router::new().route("/internal/credentials/resolve", resolve);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, doors).await });
    url
}

// The least a product is deployed with, on ports of its own.
pub fn deployment(product: Product, database_url: &str, platform_url: &str) -> Variables {
    let own = [
        ("DATABASE_URL", database_url),
        ("PUBLIC_ADDRESS", "127.0.0.1:0"),
        ("INTERNAL_ADDRESS", "127.0.0.1:0"),
        ("PLATFORM_URL", platform_url),
        ("PLATFORM_SECRET", "Big secret"),
        ("INTERNAL_SECRET", "Big internal secret"),
    ];
    let own = own.map(|(named, value)| (product.variable(named).into(), value.into()));
    let shared = [
        ("WINDMILL_APP_URL", "https://windmill.works"),
        ("WINDMILL_API_URL", "https://api.windmill.works"),
    ];
    let shared = shared.map(|(name, value)| (name.into(), value.into()));

    Variables::new(BTreeMap::from_iter(own.into_iter().chain(shared)))
}

// A product's service as its binary runs it.
pub struct Served {
    public: SocketAddr,
    internal: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<Result<(), RunError>>,
}

impl Served {
    pub fn new(running: Running) -> Self {
        let public = running.public_address().unwrap();
        let internal = running.internal_address().unwrap();
        let stop = CancellationToken::new();
        let task = tokio::spawn(running.serve(stop.clone()));

        Self {
            public,
            internal,
            stop,
            task,
        }
    }

    pub fn public(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("http://{}{path}", self.public);
        reqwest::Client::new().request(method, url)
    }

    pub fn internal(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("http://{}{path}", self.internal);
        reqwest::Client::new().request(method, url)
    }

    pub async fn stop(self) -> Result<(), RunError> {
        self.stop.cancel();
        self.task.await.unwrap()
    }
}

// A request's answer: its status, and its JSON body, null where it has none.
pub async fn answered(request: RequestBuilder) -> (u16, Value) {
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let body = response.bytes().await.unwrap();

    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}
