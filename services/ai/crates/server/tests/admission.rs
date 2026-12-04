use ai_providers::{Anthropic, CarryKey, Secret};
use ai_server::{
    Service,
    config::Config,
    guards::{Arrivals, Rates, Refusals},
    policy::Policy,
    public_router,
    results::Results,
};
use ai_storage::Ledger;
use axum::{
    Json, Router,
    body::{Body, Bytes, to_bytes},
    http::{Request, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const NOW: i64 = 1_800_000_000_000;

fn pass(subject: Value, plan: Option<&str>) -> String {
    let seed = URL_SAFE_NO_PAD
        .decode("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A")
        .unwrap();
    let key = SigningKey::from_bytes(&seed.try_into().unwrap());
    let mut payload = json!({"aud":"ai","env":"development","iat":NOW,"exp":NOW+600000,"sub":subject,"client":"ios"});
    if let Some(plan) = plan {
        payload["plan"] = json!(plan);
    }
    let signed = format!(
        "wm-pass.v1.test-rfc8032.{}",
        URL_SAFE_NO_PAD.encode(payload.to_string())
    );
    format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes())
    )
}

fn text_request() -> Value {
    json!({"model":"small","messages":[{"role":"user","parts":[{"text":"fixture"}]}],"output":{"maxTokens":20},"cache":false})
}

fn put(id: &str, bearer: &str, body: Body, length: usize) -> Request<Body> {
    Request::put(format!("/v1/calls/{id}/text"))
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
        .header(header::CONTENT_LENGTH, length)
        .body(body)
        .unwrap()
}

fn stalled_body(reading: Arc<AtomicUsize>) -> Body {
    Body::from_stream(
        stream::once(async { Ok::<_, std::io::Error>(Bytes::from_static(b"{")) }).chain(
            stream::once(async move {
                reading.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<Result<Bytes, std::io::Error>>().await
            }),
        ),
    )
}

async fn code(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

struct Provider {
    address: std::net::SocketAddr,
    dispatches: Arc<AtomicUsize>,
    release: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Provider {
    async fn start(hold: bool) -> Self {
        let dispatches = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let answer = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_admission\",\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10,\"output_tokens\":0,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        );
        let router = Router::new()
            .route(
                "/v1/messages/count_tokens",
                post(|| async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Json(json!({"input_tokens":10}))
                }),
            )
            .route(
                "/v1/messages",
                post({
                    let dispatches = dispatches.clone();
                    let release = release.clone();
                    move || {
                        let dispatches = dispatches.clone();
                        let release = release.clone();
                        async move {
                            dispatches.fetch_add(1, Ordering::SeqCst);
                            if hold {
                                release.notified().await;
                            }
                            ([(header::CONTENT_TYPE, "text/event-stream")], answer).into_response()
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            address,
            dispatches,
            release,
            task,
        }
    }
}

struct Ledgered {
    service: Arc<Service>,
    admin: sqlx::PgPool,
    pool: sqlx::PgPool,
    name: String,
}

impl Ledgered {
    async fn start(provider: &Provider, calls_in_flight: usize) -> Self {
        let source = std::env::var("AI_TEST_DATABASE_URL")
            .expect("admission tests require a disposable PostgreSQL");
        let admin = sqlx::PgPool::connect(&source).await.unwrap();
        let name = format!("ai_admission_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&source).unwrap();
        url.set_path(&name);
        let variables = HashMap::from([
            ("AI_ENVIRONMENT", "development".to_owned()),
            ("AI_DATABASE_URL", url.to_string()),
            (
                "AI_PASS_KEYS",
                r#"{"test-rfc8032":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}"#.to_owned(),
            ),
            ("AI_CARRY_KEY", URL_SAFE_NO_PAD.encode([42; 32])),
            ("AI_FUNDING_SECRET", "f".repeat(32)),
            ("AI_OPERATOR_SECRET", "o".repeat(32)),
        ]);
        let policy = Arc::new(
            Policy::parse(
                include_str!("../../../config/tiers.toml"),
                include_str!("../../../config/prices.toml"),
            )
            .unwrap(),
        );
        let ledger = Ledger::connect(url.as_ref(), policy.tiers.clone(), policy.prices.clone())
            .await
            .unwrap();
        assert!(ledger.acquire_lock().await.unwrap());
        let service = Arc::new(Service {
            config: Arc::new(Config::from_environment(|key| variables.get(key).cloned()).unwrap()),
            ledger,
            policy,
            text: Some(Arc::new(
                Anthropic::new(
                    &format!("http://{}", provider.address),
                    Secret::new("fixture".to_owned()),
                    CarryKey::new([42; 32]),
                )
                .unwrap(),
            )),
            live: None,
            results: Results::default(),
            pictures: ai_server::pictures::Pictures::default(),
            rates: Rates::default(),
            arrivals: Arrivals::default(),
            refusals: Refusals::default(),
            provider_health: ai_server::telemetry::ProviderHealth::default(),
            calls: Arc::new(Semaphore::new(calls_in_flight)),
            sessions: Arc::new(Semaphore::new(64)),
            active: Mutex::new(HashSet::new()),
            drain: CancellationToken::new(),
            lifecycle: tokio::sync::Mutex::new(()),
            clock: Arc::new(|| NOW),
        });
        let pool = sqlx::PgPool::connect(url.as_ref()).await.unwrap();
        Self {
            service,
            admin,
            pool,
            name,
        }
    }

    async fn finish(self) {
        self.service.drain.cancel();
        self.pool.close().await;
        drop(self.service);
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname=$1 AND backend_type='client backend'")
            .bind(&self.name)
            .execute(&self.admin)
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP DATABASE {}", self.name)))
            .execute(&self.admin)
            .await
            .unwrap();
        self.admin.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_passes_holding_thirty_slow_bodies_each_leave_an_honest_call_answered() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let reading = Arc::new(AtomicUsize::new(0));
    let answered = Arc::new(AtomicUsize::new(0));
    let mut stalled = vec![];
    for holder in 0..10 {
        let bearer = pass(
            json!({"installation":format!("stalling-installation-{holder}")}),
            None,
        );
        for request in 0..30 {
            let router = router.clone();
            let reading = reading.clone();
            let answered = answered.clone();
            let bearer = bearer.clone();
            stalled.push(tokio::spawn(async move {
                let id = format!("stalled_body_{holder:02}_{request:02}_fixture");
                let response = router
                    .oneshot(put(&id, &bearer, stalled_body(reading), 1000))
                    .await
                    .unwrap();
                answered.fetch_add(1, Ordering::SeqCst);
                code(response).await
            }));
        }
    }
    tokio::time::timeout(Duration::from_secs(30), async {
        while reading.load(Ordering::SeqCst) + answered.load(Ordering::SeqCst) < 300 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the stalled requests neither read their bodies nor were answered within 30 s");
    let held = (
        reading.load(Ordering::SeqCst),
        ledgered.service.calls.available_permits(),
    );
    let honest = pass(json!({"account":"honest-account"}), Some("none"));
    let response = tokio::time::timeout(
        Duration::from_secs(10),
        router.clone().oneshot(put(
            "honest_call_beside_stalled_bodies",
            &honest,
            Body::from(text_request().to_string()),
            text_request().to_string().len(),
        )),
    )
    .await
    .expect("the honest call was not answered within 10 s")
    .unwrap();
    let status = response.status().as_u16();
    let events = tokio::time::timeout(
        Duration::from_secs(10),
        to_bytes(response.into_body(), 1 << 20),
    )
    .await
    .expect("the honest call's answer did not end within 10 s")
    .unwrap();
    let events = String::from_utf8(events.to_vec()).unwrap();
    for request in &stalled {
        request.abort();
    }
    provider.task.abort();
    ledgered.finish().await;
    println!(
        "slow bodies reading {} of 300, process permits left {}, honest call {status}",
        held.0, held.1
    );
    assert_eq!(status, 200, "honest call refused: {events}");
    assert!(events.contains("event: ended"), "{events}");
}

async fn simultaneous_first_puts(
    calls_in_flight: usize,
) -> (Vec<(u16, Value)>, Vec<(String, String)>, usize) {
    let provider = Provider::start(true).await;
    let ledgered = Ledgered::start(&provider, calls_in_flight).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"simultaneous-installation"}), None);
    let body = text_request().to_string();
    let puts = (0..8)
        .map(|_| {
            let router = router.clone();
            let bearer = bearer.clone();
            let body = body.clone();
            tokio::spawn(async move {
                let response = router
                    .oneshot(put(
                        "simultaneous_first_puts_fixture",
                        &bearer,
                        Body::from(body.clone()),
                        body.len(),
                    ))
                    .await
                    .unwrap();
                let status = response.status().as_u16();
                if status == 200 {
                    return (status, Value::Null);
                }
                code(response).await
            })
        })
        .collect::<Vec<_>>();
    let mut answers = vec![];
    for put in puts {
        answers.push(
            tokio::time::timeout(Duration::from_secs(20), put)
                .await
                .expect("a simultaneous PUT was not answered within 20 s")
                .unwrap(),
        );
    }
    let calls = sqlx::query_as("SELECT caller_id,principal_id FROM ai_calls ORDER BY id")
        .fetch_all(&ledgered.pool)
        .await
        .unwrap();
    let dispatches = provider.dispatches.load(Ordering::SeqCst);
    provider.release.notify_waiters();
    provider.task.abort();
    ledgered.finish().await;
    (answers, calls, dispatches)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eight_simultaneous_first_puts_of_one_call_id_all_attach_to_one_call() {
    for calls_in_flight in [256, 1] {
        let (answers, calls, dispatches) = simultaneous_first_puts(calls_in_flight).await;
        println!(
            "process limit {calls_in_flight}: simultaneous answers {:?}",
            answers
                .iter()
                .map(|(status, body)| (status, body["code"].clone()))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            answers,
            vec![(200, Value::Null); 8],
            "process limit {calls_in_flight}"
        );
        assert_eq!(
            (calls, dispatches),
            (
                vec![(
                    "simultaneous_first_puts_fixture".to_owned(),
                    "simultaneous-installation".to_owned()
                )],
                1
            ),
            "process limit {calls_in_flight}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_body_still_arriving_when_drain_starts_is_answered_busy_at_once() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let reading = Arc::new(AtomicUsize::new(0));
    let bearer = pass(json!({"installation":"draining-installation"}), None);
    let pending = tokio::spawn({
        let reading = reading.clone();
        async move {
            router
                .oneshot(put(
                    "body_arriving_at_drain_fixture",
                    &bearer,
                    stalled_body(reading),
                    1000,
                ))
                .await
                .unwrap()
        }
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        while reading.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the body was not read within 10 s");
    ledgered.service.drain.cancel();
    let answer = tokio::time::timeout(Duration::from_secs(3), pending).await;
    let answer = match answer {
        Ok(response) => Some(code(response.unwrap()).await),
        Err(_) => None,
    };
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        answer.map(|(status, body)| (status, body["code"].clone())),
        Some((503, json!("busy"))),
        "a body still arriving held the request past drain"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_declared_body_above_the_text_limit_is_refused_before_a_byte_arrives() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"oversized-installation"}), None);
    let answer = tokio::time::timeout(
        Duration::from_secs(3),
        router.oneshot(put(
            "declared_oversized_body_fixture",
            &bearer,
            stalled_body(Arc::new(AtomicUsize::new(0))),
            ai_providers::MAX_TEXT_BODY + 1,
        )),
    )
    .await;
    let answer = match answer {
        Ok(response) => Some(code(response.unwrap()).await),
        Err(_) => None,
    };
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        answer.map(|(status, body)| (status, body["code"].clone())),
        Some((413, json!("too_large")))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repeat_attaches_without_its_body_and_spends_no_call_start() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"repeating-installation"}), None);
    let body = text_request().to_string();
    let first = router
        .clone()
        .oneshot(put(
            "repeated_call_id_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    let events = to_bytes(first.into_body(), 1 << 20).await.unwrap();
    assert!(String::from_utf8_lossy(&events).contains("event: ended"));
    let mut repeats = vec![];
    for _ in 0..40 {
        let response = tokio::time::timeout(
            Duration::from_secs(3),
            router.clone().oneshot(put(
                "repeated_call_id_fixture",
                &bearer,
                stalled_body(Arc::new(AtomicUsize::new(0))),
                1000,
            )),
        )
        .await
        .expect("a repeat waited on its body")
        .unwrap();
        repeats.push(response.status().as_u16());
    }
    let fresh = router
        .oneshot(put(
            "fresh_call_after_repeats_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap();
    let fresh = fresh.status().as_u16();
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!((repeats, fresh), (vec![200; 40], 200));
}
