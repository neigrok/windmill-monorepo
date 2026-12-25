use std::collections::BTreeMap;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};
use server::config::Config;
use server::service::Service;
use service_process::environment::Variables;
use service_shell::errors::RunError;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use url::Url;

// A database beside JOURNAL_TEST_DATABASE_URL's for one test, by its URL, dropped even if the test fails.
pub async fn with_database(test_name: &str, test: impl AsyncFnOnce(&str)) {
    let variable = "JOURNAL_TEST_DATABASE_URL";
    let name = format!("journals_api_{test_name}");
    let database = ScratchDatabase::new(variable, &name).await.unwrap();

    database
        .lend(async |options| {
            let mut database_url = Url::parse(&env::var(variable).unwrap()).unwrap();
            database_url.set_path(&format!("/{}", options.get_database().unwrap()));
            timeout(Duration::from_secs(120), test(database_url.as_str())).await.unwrap();
        })
        .await
        .unwrap();
}

// Wall time as a test tells it, from the first moment of 2026-10-01.
pub fn clock() -> Arc<MemoryClock> {
    Arc::new(MemoryClock::new(EpochMs::new(1_790_812_800_000).unwrap()))
}

// The service as its binary runs it, on ports of its own, over the database given.
pub struct Served {
    public: SocketAddr,
    internal: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<Result<(), RunError>>,
}

impl Served {
    // The deployment the tests serve, whose platform, AI service and embedder are played at one address.
    pub async fn new(database_url: &str, played: &str, clock: &Arc<MemoryClock>) -> Self {
        let variables = [
            ("JOURNAL_DATABASE_URL", database_url),
            ("JOURNAL_PUBLIC_ADDRESS", "127.0.0.1:0"),
            ("JOURNAL_INTERNAL_ADDRESS", "127.0.0.1:0"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("JOURNAL_PLATFORM_URL", played),
            ("JOURNAL_PLATFORM_SECRET", "Big platform secret"),
            ("JOURNAL_INTERNAL_SECRET", "Big internal secret"),
            ("JOURNAL_AI_SERVICE_URL", played),
            ("JOURNAL_EMBEDDER_URL", played),
            ("JOURNAL_ADMIN_TOKEN", "Big admin token"),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));
        let config = Config::new(&Variables::new(BTreeMap::from(variables))).unwrap();

        let clock = Arc::clone(clock);
        let running = Service::start(&config, clock).await.unwrap();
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

    // A request of the account's own session.
    pub fn signed_in(&self, account: &str, method: Method, path: &str) -> RequestBuilder {
        self.public(method, path).bearer_auth(format!("session-of-{account}"))
    }

    pub fn public(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("http://{}{path}", self.public);
        reqwest::Client::new().request(method, url)
    }

    pub fn internal(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("http://{}{path}", self.internal);
        reqwest::Client::new().request(method, url)
    }

    // The person's answer about Echoes, as the platform tells it.
    pub async fn answer_echoes(&self, account: &str, is_on: bool, answered_at: u64) {
        let door = format!("/internal/accounts/{account}/echoes");
        let told = self
            .internal(Method::PUT, &door)
            .bearer_auth("Big internal secret")
            .json(&json!({"on": is_on, "answeredAt": answered_at}));

        assert_eq!(told.send().await.unwrap().status(), StatusCode::NO_CONTENT);
    }

    // What one device of the account changes of a page since it saw the text that stood: its first push, and its answer.
    pub async fn save(&self, account: &str, device: u32, page: &str, stood: &str, words: &str) {
        let delta = json!({"t": "page", "id": page,
            "f": {"mood": [7, "1790812800000:0:r_aaaaaaaaaaaa"]},
            "x": {"body": {"text": words, "base": {"text": stood}}}});
        let sent = json!({
            "replica": format!("rp_{device:032x}"),
            "account": account,
            "ackThrough": 0,
            "intents": [{"n": 1, "scope": "self/journal", "d": [delta]}],
        });
        let pushed = self
            .signed_in(account, Method::POST, "/journal/v1/sync/push")
            .header("sync-schema", "17")
            .json(&sent);

        let (status, body) = answered(pushed).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["results"][0]["s"], "ok", "{body}");
    }

    // The owner's page as Echoes explains it, once it is in this state. The worker looks for work every five seconds.
    pub async fn explained(&self, day: &str, state: &str) -> Value {
        let path = format!("/journal/v1/admin/echoes/explain/{day}");
        for _ in 0..100 {
            let asked = self.signed_in("John", Method::GET, &path);
            let (_, body) = answered(asked.header("x-admin-token", "Big admin token")).await;
            if body["page"]["state"] == state {
                return body;
            }
            sleep(Duration::from_millis(200)).await;
        }
        panic!("the page of {day} was not {state} in 20 s");
    }

    // Stops the service as its process is told to.
    pub async fn stop(self) {
        self.stop.cancel();
        self.task.await.unwrap().unwrap();
    }
}

// The status and the body an answer came with, none of a body as `null`.
pub async fn answered(request: RequestBuilder) -> (u16, Value) {
    let answer: Response = request.send().await.unwrap();
    let status = answer.status().as_u16();

    let body = answer.bytes().await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or_default())
}
