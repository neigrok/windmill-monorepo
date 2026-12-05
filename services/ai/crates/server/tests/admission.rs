mod capture;

use ai_domain::{
    Admission, Attempt, CallerId, Fund, ModelClass, Period, Plan, Reservation, TextBudget, Tier,
};
use ai_providers::{AnswerBound, Anthropic, CarryKey, LiveClient, LiveConfig, Secret};
use ai_server::{
    Service,
    config::Config,
    guards::{Arrivals, Rates},
    policy::Policy,
    public_router,
    refusals::Refusals,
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
use capture::{Captured, Keep};
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, Semaphore};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const NOW: i64 = 1_800_000_000_000;

fn sign(payload: Value) -> String {
    let seed = URL_SAFE_NO_PAD
        .decode("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A")
        .unwrap();
    let key = SigningKey::from_bytes(&seed.try_into().unwrap());
    let signed = format!(
        "wm-pass.v1.test-rfc8032.{}",
        URL_SAFE_NO_PAD.encode(payload.to_string())
    );
    format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes())
    )
}

fn pass(subject: Value, plan: Option<&str>) -> String {
    let mut payload = json!({"aud":"ai","env":"development","iat":NOW,"exp":NOW+600000,"sub":subject,"client":"ios"});
    if let Some(plan) = plan {
        payload["plan"] = json!(plan);
    }
    sign(payload)
}

fn account_pass(account: &str, installation: &str) -> String {
    sign(
        json!({"aud":"ai","env":"development","iat":NOW,"exp":NOW+600000,"sub":{"account":account},"plan":"none","installation":installation,"client":"ios"}),
    )
}

impl Captured {
    fn lines(&self, operation: &str) -> Vec<Value> {
        self.text()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["operation"] == operation)
            .collect()
    }
}

fn counted_refusals(service: &Service) -> Vec<Value> {
    let logs = Captured::new(Keep::EveryLine);
    logs.during(|| service.refusals.flush());
    logs.lines("request.refused")
        .into_iter()
        .map(|line| json!({"code":line["code"],"reason":line["reason"],"count":line["count"]}))
        .collect()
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

async fn wait_for_state(pool: &sqlx::PgPool, state: &str) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let found: Option<String> = sqlx::query_scalar("SELECT state FROM ai_calls LIMIT 1")
                .fetch_optional(pool)
                .await
                .unwrap();
            if found.as_deref() == Some(state) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the call did not reach {state} within 10 s"));
}

async fn wait_for_reading(reading: &AtomicUsize, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while reading.load(Ordering::SeqCst) < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{count} bodies were not being read within 10 s"));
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
            live: Some(Arc::new(
                LiveClient::new(LiveConfig {
                    url: "ws://127.0.0.1:9/v1/realtime?intent=transcription".to_owned(),
                    key: Secret::new("fixture".to_owned()),
                    model: "gpt-live-transcribe".to_owned(),
                    delay: "low".to_owned(),
                })
                .unwrap(),
            )),
            results: Results::default(),
            pictures: ai_server::pictures::Pictures::default(),
            rates: Rates::default(),
            arrivals: Arrivals::default(),
            refusals: Refusals::default(),
            provider_health: ai_server::telemetry::ProviderHealth::default(),
            calls: Arc::new(Semaphore::new(calls_in_flight)),
            answers: Arc::new(Semaphore::new(ai_server::config::ANSWERS_TOTAL)),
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

    async fn disable(&self) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER DATABASE {} ALLOW_CONNECTIONS false",
            self.name
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname=$1 AND backend_type='client backend'")
            .bind(&self.name)
            .execute(&self.admin)
            .await
            .unwrap();
    }

    async fn finish(self) {
        self.service.drain.cancel();
        self.pool.close().await;
        drop(self.service);
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER DATABASE {} ALLOW_CONNECTIONS true",
            self.name
        )))
        .execute(&self.admin)
        .await
        .unwrap();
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
        answer,
        Some((503, json!({"code":"busy","allowance":null}))),
        "a body still arriving held the request past drain"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_admitted_as_drain_starts_is_refused_busy_before_dispatch_and_counted_draining_on_both_doors()
 {
    let mut doors = vec![];
    for door in ["text", "transcription"] {
        let provider = Provider::start(false).await;
        let ledgered = Ledgered::start(&provider, 256).await;
        ledgered
            .service
            .ledger
            .fund(
                Fund {
                    reference: "drain-at-admission-grant".to_owned(),
                    account_id: "drain-at-admission-account".to_owned(),
                    plan: Plan::One,
                    period: Period::new(NOW - 1, NOW + 86_400_000).unwrap(),
                },
                NOW,
            )
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = public_router(ledgered.service.clone());
        let server = tokio::spawn({
            let router = router.clone();
            async move { axum::serve(listener, router).await.unwrap() }
        });
        sqlx::raw_sql("CREATE FUNCTION held_insert() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(4242); RETURN NEW; END $$; CREATE TRIGGER held_insert BEFORE INSERT ON ai_calls FOR EACH ROW EXECUTE FUNCTION held_insert();")
            .execute(&ledgered.pool)
            .await
            .unwrap();
        let mut holder = ledgered.pool.acquire().await.unwrap();
        sqlx::query("SELECT pg_advisory_lock(4242)")
            .execute(&mut *holder)
            .await
            .unwrap();
        let bearer = pass(json!({"account":"drain-at-admission-account"}), Some("one"));
        let answer = tokio::spawn(async move {
            if door == "text" {
                let body = text_request().to_string();
                let (status, body) = code(
                    router
                        .oneshot(put(
                            "drain_at_admission_fixture",
                            &bearer,
                            Body::from(body.clone()),
                            body.len(),
                        ))
                        .await
                        .unwrap(),
                )
                .await;
                return json!({"status":status,"body":body});
            }
            let mut request =
                format!("ws://{address}/v1/calls/drain_at_admission_fixture/transcription")
                    .into_client_request()
                    .unwrap();
            request.headers_mut().insert(
                header::AUTHORIZATION,
                format!("Bearer {bearer}").parse().unwrap(),
            );
            request.headers_mut().insert(
                header::SEC_WEBSOCKET_PROTOCOL,
                "wm-live.v1".parse().unwrap(),
            );
            let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap()
        });
        tokio::time::timeout(Duration::from_secs(10), async {
            while sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM pg_locks WHERE locktype='advisory' AND NOT granted",
            )
            .fetch_one(&ledgered.pool)
            .await
            .unwrap()
                == 0
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the {door} admission was not writing its call within 10 s"));
        ledgered.service.drain.cancel();
        sqlx::query("SELECT pg_advisory_unlock(4242)")
            .execute(&mut *holder)
            .await
            .unwrap();
        drop(holder);
        let answer = tokio::time::timeout(Duration::from_secs(10), answer)
            .await
            .unwrap_or_else(|_| panic!("the {door} door answered nothing within 10 s"))
            .unwrap();
        let calls: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT capability, state, code FROM ai_calls")
                .fetch_all(&ledgered.pool)
                .await
                .unwrap();
        let refusals = counted_refusals(&ledgered.service);
        let dispatches = provider.dispatches.load(Ordering::SeqCst);
        server.abort();
        provider.task.abort();
        ledgered.finish().await;
        doors.push((answer, calls, refusals, dispatches));
    }
    let refused = |capability: &str| {
        vec![(
            capability.to_owned(),
            "unconsumed".to_owned(),
            Some("busy".to_owned()),
        )]
    };
    let counted = vec![json!({"code":"busy","reason":"draining","count":1})];
    assert_eq!(
        doors,
        vec![
            (
                json!({"status":503,"body":{"code":"busy","allowance":null}}),
                refused("text"),
                counted.clone(),
                0
            ),
            (
                json!({"type":"failed","code":"busy","text":"","seconds":0,"charged":"0","allowance":null}),
                refused("transcription"),
                counted,
                0
            ),
        ]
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_asking_again_for_its_installations_running_call_attaches() {
    let provider = Provider::start(true).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let device = pass(json!({"installation":"signing-in-installation"}), None);
    let body = text_request().to_string();
    let first = tokio::spawn({
        let router = router.clone();
        let body = body.clone();
        async move {
            router
                .oneshot(put(
                    "signed_in_mid_call_fixture",
                    &device,
                    Body::from(body.clone()),
                    body.len(),
                ))
                .await
                .unwrap()
                .status()
                .as_u16()
        }
    });
    wait_for_state(&ledgered.pool, "dispatched").await;
    let account = account_pass("signed-in-account", "signing-in-installation");
    let again = tokio::time::timeout(
        Duration::from_secs(5),
        router.clone().oneshot(put(
            "signed_in_mid_call_fixture",
            &account,
            Body::from(body.clone()),
            body.len(),
        )),
    )
    .await
    .expect("the account's ask again was not answered within 5 s")
    .unwrap()
    .status()
    .as_u16();
    let calls: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_calls")
        .fetch_one(&ledgered.pool)
        .await
        .unwrap();
    while !first.is_finished() {
        provider.release.notify_waiters();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let first = first.await.unwrap();
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!((first, again, calls), (200, 200, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_id_an_installation_and_its_account_bring_at_once_waits_behind_the_first_and_is_admitted_once()
 {
    let device = pass(json!({"installation":"claiming-installation"}), None);
    let account = account_pass("claiming-account", "claiming-installation");
    let body = text_request().to_string();
    for (first, second, answers) in [
        (&device, &account, [403, 200]),
        (&account, &device, [200, 403]),
    ] {
        let provider = Provider::start(false).await;
        let ledgered = Ledgered::start(&provider, 256).await;
        let router = public_router(ledgered.service.clone());
        let reading = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let held_body = {
            let (head, tail) = body.split_at(body.len() - 1);
            let (head, tail) = (Bytes::from(head.to_owned()), Bytes::from(tail.to_owned()));
            let (reading, release) = (reading.clone(), release.clone());
            Body::from_stream(stream::once(async move { Ok::<_, io::Error>(head) }).chain(
                stream::once(async move {
                    reading.fetch_add(1, Ordering::SeqCst);
                    release.notified().await;
                    Ok(tail)
                }),
            ))
        };
        let holder = tokio::spawn(router.clone().oneshot(put(
            "one_call_two_principals",
            first,
            held_body,
            body.len(),
        )));
        wait_for_reading(&reading, 1).await;
        let mut behind = tokio::spawn(router.clone().oneshot(put(
            "one_call_two_principals",
            second,
            Body::from(body.clone()),
            body.len(),
        )));
        let beside = tokio::time::timeout(
            Duration::from_secs(10),
            router.clone().oneshot(put(
                "another_call_beside_it",
                &account,
                Body::from(body.clone()),
                body.len(),
            )),
        )
        .await
        .expect("another call ID waited on the held one")
        .unwrap();
        let beside = (
            beside.status().as_u16(),
            String::from_utf8_lossy(&to_bytes(beside.into_body(), 1 << 20).await.unwrap())
                .contains("event: ended"),
        );
        let early = tokio::time::timeout(Duration::from_millis(500), &mut behind)
            .await
            .ok();
        let waited = early.is_none();
        release.notify_one();
        let answer = async |request: tokio::task::JoinHandle<Result<Response, Infallible>>| {
            tokio::time::timeout(Duration::from_secs(10), request)
                .await
                .expect("a request was not answered within 10 s of the claim clearing")
                .unwrap()
        };
        let statuses = [
            answer(holder).await,
            match early {
                Some(answered) => answered.unwrap(),
                None => answer(behind).await,
            },
        ]
        .map(|response| response.unwrap().status().as_u16());
        let calls: Vec<(String, String)> =
            sqlx::query_as("SELECT caller_id,principal_kind FROM ai_calls ORDER BY caller_id")
                .fetch_all(&ledgered.pool)
                .await
                .unwrap();
        let dispatches = provider.dispatches.load(Ordering::SeqCst);
        provider.task.abort();
        ledgered.finish().await;
        assert_eq!(
            (beside, waited, statuses, calls, dispatches),
            (
                (200, true),
                true,
                answers,
                vec![
                    ("another_call_beside_it".to_owned(), "account".to_owned()),
                    ("one_call_two_principals".to_owned(), "account".to_owned()),
                ],
                2
            ),
            "{}",
            if first == &device {
                "installation first"
            } else {
                "account first"
            }
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_asking_again_for_its_installations_ended_call_reads_no_body() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let device = pass(json!({"installation":"ended-installation"}), None);
    let body = text_request().to_string();
    let first = router
        .clone()
        .oneshot(put(
            "signed_in_after_call_fixture",
            &device,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    to_bytes(first.into_body(), 1 << 20).await.unwrap();
    let account = account_pass("ended-account", "ended-installation");
    let again = tokio::time::timeout(
        Duration::from_secs(3),
        router.clone().oneshot(put(
            "signed_in_after_call_fixture",
            &account,
            stalled_body(Arc::new(AtomicUsize::new(0))),
            1000,
        )),
    )
    .await
    .map(|response| response.unwrap().status().as_u16());
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(again, Ok(200), "the account's ask again waited on its body");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn asking_again_while_four_new_bodies_arrive_attaches() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"four-bodies-installation"}), None);
    let body = text_request().to_string();
    let first = router
        .clone()
        .oneshot(put(
            "answer_to_ask_again_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    to_bytes(first.into_body(), 1 << 20).await.unwrap();
    let reading = Arc::new(AtomicUsize::new(0));
    let stalled = (0..4)
        .map(|n| {
            tokio::spawn(router.clone().oneshot(put(
                &format!("slow_upload_body_{n}_fixture"),
                &bearer,
                stalled_body(reading.clone()),
                1000,
            )))
        })
        .collect::<Vec<_>>();
    wait_for_reading(&reading, 4).await;
    let again = router
        .clone()
        .oneshot(put(
            "answer_to_ask_again_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap()
        .status()
        .as_u16();
    for request in &stalled {
        request.abort();
    }
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(again, 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_malformed_call_id_is_refused_without_the_ledger() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = account_pass("malformed-account", "malformed-installation");
    ledgered.disable().await;
    let answer = code(
        router
            .oneshot(put("short", &bearer, Body::from("{}"), 2))
            .await
            .unwrap(),
    )
    .await;
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        answer,
        (400, json!({"code":"invalid_request","allowance":null}))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_calls_past_the_put_gate_are_rate_limited_without_the_ledger() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"flooding-installation"}), None);
    let gate = ledgered
        .service
        .policy
        .tiers
        .rows
        .iter()
        .map(|row| row.calls_per_minute as usize)
        .max()
        .unwrap()
        + ai_server::config::READS_PER_MINUTE;
    ledgered.disable().await;
    let mut answers = vec![];
    for n in 0..=gate {
        let response = router
            .clone()
            .oneshot(put(
                &format!("flooding_new_call_{n:04}_fixture"),
                &bearer,
                Body::from("{}"),
                2,
            ))
            .await
            .unwrap();
        answers.push(code(response).await);
    }
    provider.task.abort();
    ledgered.finish().await;
    let mut expected = vec![
        (
            503,
            json!({"code":"accounting_unavailable","allowance":null})
        );
        gate
    ];
    expected.push((429, json!({"code":"rate_limited","allowance":null})));
    assert_eq!(answers, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_waiting_on_one_call_id_past_their_cap_are_busy() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"waiting-installation"}), None);
    let reading = Arc::new(AtomicUsize::new(0));
    let mut held = vec![tokio::spawn(router.clone().oneshot(put(
        "call_id_waited_on_fixture",
        &bearer,
        stalled_body(reading.clone()),
        1000,
    )))];
    wait_for_reading(&reading, 1).await;
    for _ in 0..8 {
        held.push(tokio::spawn(router.clone().oneshot(put(
            "call_id_waited_on_fixture",
            &bearer,
            stalled_body(reading.clone()),
            1000,
        ))));
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let answer = tokio::time::timeout(
        Duration::from_secs(5),
        router.clone().oneshot(put(
            "call_id_waited_on_fixture",
            &bearer,
            stalled_body(reading.clone()),
            1000,
        )),
    )
    .await;
    let answer = match answer {
        Ok(response) => Some(code(response.unwrap()).await),
        Err(_) => None,
    };
    let refusals = counted_refusals(&ledgered.service);
    let waiting = held.iter().filter(|request| !request.is_finished()).count();
    for request in &held {
        request.abort();
    }
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (answer, refusals, waiting),
        (
            Some((503, json!({"code":"busy","allowance":null}))),
            vec![json!({"code":"busy","reason":"waiting","count":1})],
            9
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_passes_declaring_the_largest_bodies_and_sending_a_byte_leave_a_fresh_call_answered() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let reading = Arc::new(AtomicUsize::new(0));
    let mut held = vec![];
    for holder in 0..4 {
        let bearer = pass(
            json!({"installation":format!("largest-body-holder-{holder}")}),
            None,
        );
        for n in 0..4 {
            held.push(tokio::spawn(router.clone().oneshot(put(
                &format!("largest_body_{holder}_{n}_fixture"),
                &bearer,
                stalled_body(reading.clone()),
                ai_providers::MAX_TEXT_BODY,
            ))));
        }
    }
    wait_for_reading(&reading, 16).await;
    let fresh = pass(json!({"installation":"fresh-installation"}), None);
    let body = text_request().to_string();
    let response = tokio::time::timeout(
        Duration::from_secs(5),
        router.clone().oneshot(put(
            "fresh_call_beside_declared_bodies",
            &fresh,
            Body::from(body.clone()),
            body.len(),
        )),
    )
    .await
    .expect("the fresh principal was not answered within 5 s")
    .unwrap();
    let status = response.status().as_u16();
    let events = tokio::time::timeout(
        Duration::from_secs(10),
        to_bytes(response.into_body(), 1 << 20),
    )
    .await
    .expect("the fresh call's answer did not end within 10 s")
    .unwrap();
    let events = String::from_utf8(events.to_vec()).unwrap();
    let refusals = counted_refusals(&ledgered.service);
    for request in &held {
        request.abort();
    }
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (status, events.contains("event: ended"), refusals),
        (200, true, vec![]),
        "{events}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_principal_holds_at_most_its_share_of_arriving_bytes_and_gets_them_back_however_a_body_ends()
 {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"share-installation"}), None);
    let almost = ai_providers::MAX_TEXT_BODY - 1;
    let chunk = move || Bytes::from(vec![b'x'; almost]);
    let reading = Arc::new(AtomicUsize::new(0));
    let holding = |id: &str| {
        let reading = reading.clone();
        put(
            id,
            &bearer,
            Body::from_stream(
                stream::once(async move { Ok::<_, io::Error>(chunk()) }).chain(stream::once(
                    async move {
                        reading.fetch_add(1, Ordering::SeqCst);
                        std::future::pending::<Result<Bytes, io::Error>>().await
                    },
                )),
            ),
            ai_providers::MAX_TEXT_BODY,
        )
    };
    let completed = code(
        router
            .clone()
            .oneshot(put(
                "completed_body_share_fixture",
                &bearer,
                Body::from(chunk()),
                almost,
            ))
            .await
            .unwrap(),
    )
    .await;
    let broken = code(
        router
            .clone()
            .oneshot(put(
                "broken_body_share_fixture",
                &bearer,
                Body::from_stream(stream::iter([
                    Ok(chunk()),
                    Err(io::Error::other("the caller went away")),
                ])),
                ai_providers::MAX_TEXT_BODY,
            ))
            .await
            .unwrap(),
    )
    .await;
    let dropped = tokio::spawn(
        router
            .clone()
            .oneshot(holding("dropped_body_share_fixture")),
    );
    wait_for_reading(&reading, 1).await;
    dropped.abort();
    let dropped = dropped.await.unwrap_err().is_cancelled();
    let held = ["held_body_one_share_fixture", "held_body_two_share_fixture"]
        .map(|id| tokio::spawn(router.clone().oneshot(holding(id))));
    wait_for_reading(&reading, 3).await;
    let body = text_request().to_string();
    let over = tokio::time::timeout(
        Duration::from_secs(5),
        router.clone().oneshot(put(
            "over_the_share_body_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        )),
    )
    .await
    .expect("the body over the principal's share was not answered within 5 s")
    .unwrap();
    let over = code(over).await;
    let refusals = counted_refusals(&ledgered.service);
    for request in &held {
        request.abort();
    }
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (
            (completed.0, completed.1["code"].clone()),
            (broken.0, broken.1["code"].clone()),
            dropped,
            over,
            refusals
        ),
        (
            (400, json!("invalid_request")),
            (400, json!("invalid_request")),
            true,
            (503, json!({"code":"busy","allowance":null})),
            vec![json!({"code":"busy","reason":"share","count":1})]
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_principal_bringing_more_pictures_than_its_arrivals_cap_is_answered_busy() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"picture-installation"}), None);
    let upload = |id: String, body: Body, length: usize| {
        Request::put(format!("/v1/pictures/{id}"))
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CONTENT_LENGTH, length)
            .body(body)
            .unwrap()
    };
    let reading = Arc::new(AtomicUsize::new(0));
    let held = (0..4)
        .map(|n| {
            tokio::spawn(router.clone().oneshot(upload(
                format!("arriving_picture_{n}_fixture"),
                stalled_body(reading.clone()),
                ai_server::config::MAX_PICTURE,
            )))
        })
        .collect::<Vec<_>>();
    wait_for_reading(&reading, 4).await;
    let answer = tokio::time::timeout(
        Duration::from_secs(5),
        router.clone().oneshot(upload(
            "fifth_arriving_picture_fixture".to_owned(),
            Body::from(&b"\x89PNG\r\n\x1a\n"[..]),
            8,
        )),
    )
    .await
    .expect("the fifth picture was not answered within 5 s")
    .unwrap();
    let answer = code(answer).await;
    let refusals = counted_refusals(&ledgered.service);
    for request in &held {
        request.abort();
    }
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (answer, refusals),
        (
            (503, json!({"code":"busy","allowance":null})),
            vec![json!({"code":"busy","reason":"arrivals","count":1})]
        )
    );
}

#[test]
fn a_call_whose_answer_the_answers_in_flight_cannot_hold_is_refused_busy_before_admission_and_writes_no_call()
 {
    let logs = Captured::new(Keep::ServiceLines);
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(60), async {
                        let provider = Provider::start(true).await;
                        let ledgered = Ledgered::start(&provider, 256).await;
                        let service = ledgered.service.clone();
                        let router = public_router(service.clone());
                        let call = |id: &str, bearer: &str, parts: Value, max_tokens: u32| {
                            let body = json!({"model":"small","messages":[{"role":"user","parts":parts}],"output":{"maxTokens":max_tokens},"cache":false}).to_string();
                            let length = body.len();
                            router
                                .clone()
                                .oneshot(put(id, bearer, Body::from(body), length))
                        };
                        let dispatched = async |count: usize| {
                            tokio::time::timeout(Duration::from_secs(10), async {
                                while provider.dispatches.load(Ordering::SeqCst) < count {
                                    tokio::time::sleep(Duration::from_millis(10)).await;
                                }
                            })
                            .await
                            .unwrap_or_else(|_| panic!("{count} calls were not dispatched within 10 s"));
                        };
                        let text = json!([{"text":"fixture"}]);
                        let held = tokio::spawn(call(
                            "answer_held_call_fixture",
                            &pass(json!({"installation":"answer-held-installation"}), None),
                            text.clone(),
                            2_000,
                        ));
                        dispatched(1).await;
                        let bound = AnswerBound::new(2_000).content;
                        let others = service
                            .answers
                            .try_acquire_many(
                                u32::try_from(service.answers.available_permits() - (bound - 1))
                                    .unwrap(),
                            )
                            .unwrap();
                        let picture_bearer =
                            pass(json!({"installation":"answer-picture-installation"}), None);
                        let uploaded = router
                            .clone()
                            .oneshot(
                                Request::put("/v1/pictures/answer_picture_fixture_0001")
                                    .header(header::AUTHORIZATION, format!("Bearer {picture_bearer}"))
                                    .header(header::CONTENT_TYPE, "image/png")
                                    .header(header::CONTENT_LENGTH, 8)
                                    .body(Body::from(&b"\x89PNG\r\n\x1a\n"[..]))
                                    .unwrap(),
                            )
                            .await
                            .unwrap()
                            .status()
                            .as_u16();
                        let mut refused = vec![];
                        for (id, bearer, parts) in [
                            (
                                "answer_person_call_fixture",
                                pass(json!({"installation":"answer-person-installation"}), None),
                                text.clone(),
                            ),
                            (
                                "answer_background_call_fixture",
                                sign(json!({"aud":"ai","env":"development","iat":NOW,"exp":NOW+600000,"sub":{"account":"answer-background-account"},"plan":"none","client":"server"})),
                                text.clone(),
                            ),
                            (
                                "answer_picture_call_fixture",
                                picture_bearer.clone(),
                                json!([{"image":{"picture":"answer_picture_fixture_0001"}}]),
                            ),
                        ] {
                            refused.push(
                                tokio::time::timeout(Duration::from_secs(5), async {
                                    code(call(id, &bearer, parts, 2_000).await.unwrap()).await
                                })
                                .await
                                .ok(),
                            );
                        }
                        let beside = tokio::spawn(call(
                            "answer_beside_call_fixture",
                            &pass(json!({"installation":"answer-beside-installation"}), None),
                            text.clone(),
                            1_999,
                        ));
                        dispatched(2).await;
                        let refusals = counted_refusals(&service);
                        let in_flight: Vec<(String, String, Option<i64>, Option<String>)> =
                            sqlx::query_as(
                                "SELECT caller_id, state, charged, code FROM ai_calls ORDER BY caller_id",
                            )
                            .fetch_all(&ledgered.pool)
                            .await
                            .unwrap();
                        drop(others);
                        provider.release.notify_waiters();
                        let mut ended = vec![];
                        for answer in [held, beside] {
                            let response = answer.await.unwrap().unwrap();
                            let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
                            ended.push(String::from_utf8_lossy(&body).contains("event: ended"));
                        }
                        let all_free = tokio::time::timeout(Duration::from_secs(5), async {
                            while service.answers.available_permits()
                                < ai_server::config::ANSWERS_TOTAL
                            {
                                tokio::time::sleep(Duration::from_millis(10)).await;
                            }
                        })
                        .await
                        .is_ok();
                        let dispatches = provider.dispatches.load(Ordering::SeqCst);
                        provider.task.abort();
                        drop(service);
                        ledgered.finish().await;
                        let busy = Some((503, json!({"code":"busy","allowance":null})));
                        let dispatched = |id: &str| (id.to_owned(), "dispatched".to_owned(), None, None);
                        assert_eq!(
                            (uploaded, refused, refusals, in_flight, ended, all_free, dispatches),
                            (
                                204,
                                vec![busy.clone(), busy.clone(), busy],
                                vec![json!({"code":"busy","reason":"answers","count":3})],
                                vec![
                                    dispatched("answer_beside_call_fixture"),
                                    dispatched("answer_held_call_fixture"),
                                ],
                                vec![true, true],
                                true,
                                2,
                            )
                        );
                    })
                    .await
                    .expect("the answers story exceeded 60 seconds");
                });
        });
    });
    let ended = logs
        .lines("call.text")
        .into_iter()
        .map(|line| line["outcome"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        (events.len(), ended),
        (0, vec![json!("settled"), json!("settled")])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_settlement_the_ledger_keeps_refusing_ends_the_call_assumed() {
    let provider = Provider::start(true).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"refused-settle-installation"}), None);
    let body = text_request().to_string();
    let first = tokio::spawn({
        let router = router.clone();
        async move {
            let response = router
                .oneshot(put(
                    "refused_settlement_fixture",
                    &bearer,
                    Body::from(body.clone()),
                    body.len(),
                ))
                .await
                .unwrap();
            let events = to_bytes(response.into_body(), 1 << 20).await.unwrap();
            String::from_utf8(events.to_vec()).unwrap()
        }
    });
    wait_for_state(&ledgered.pool, "dispatched").await;
    sqlx::query("UPDATE ai_calls SET capability='transcription'")
        .execute(&ledgered.pool)
        .await
        .unwrap();
    let events = tokio::time::timeout(Duration::from_secs(20), async {
        while !first.is_finished() {
            provider.release.notify_waiters();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        first.await.unwrap()
    })
    .await
    .expect("the refused settlement did not end the call within 20 s");
    let row: (String, i64, i64, i64) =
        sqlx::query_as("SELECT state, held, charged, reservation FROM ai_calls")
            .fetch_one(&ledgered.pool)
            .await
            .unwrap();
    let permits = ledgered.service.calls.available_permits();
    provider.task.abort();
    ledgered.finish().await;
    assert!(events.contains("event: ended"), "{events}");
    assert_eq!(
        (row.0.as_str(), row.1, row.2, permits),
        ("assumed", 0, row.3, 256)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_body_that_breaks_off_is_an_invalid_request_not_one_too_large() {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"broken-body-installation"}), None);
    let broken = Body::from_stream(stream::iter([
        Ok(Bytes::from_static(b"{")),
        Err(io::Error::other("the caller went away")),
    ]));
    let answer = code(
        router
            .oneshot(put("broken_off_body_fixture", &bearer, broken, 1000))
            .await
            .unwrap(),
    )
    .await;
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (answer.0, answer.1["code"].clone()),
        (400, json!("invalid_request"))
    );
}

async fn slow_admission_commit(pool: &sqlx::PgPool) {
    sqlx::raw_sql("CREATE FUNCTION slow_insert() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(1.5); RETURN NEW; END $$; CREATE FUNCTION slow_commit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(4); RETURN NULL; END $$; CREATE TRIGGER slow_insert BEFORE INSERT ON ai_calls FOR EACH ROW EXECUTE FUNCTION slow_insert(); CREATE CONSTRAINT TRIGGER slow_commit AFTER INSERT ON ai_calls DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION slow_commit();")
        .execute(pool)
        .await
        .unwrap();
}

async fn after_the_late_commit(pool: &sqlx::PgPool) -> (i64, i64) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND state<>'idle' AND pid<>pg_backend_pid()")
            .fetch_one(pool)
            .await
            .unwrap()
            > 0
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the admission's transaction did not finish within 10 s");
    let standing = sqlx::query_as("SELECT (SELECT count(*) FROM ai_calls), (SELECT COALESCE(sum(held),0) FROM ai_budgets)::bigint + (SELECT COALESCE(sum(held),0) FROM ai_installation_months)::bigint")
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::raw_sql("DROP TRIGGER slow_insert ON ai_calls; DROP TRIGGER slow_commit ON ai_calls;")
        .execute(pool)
        .await
        .unwrap();
    standing
}

#[tokio::test]
async fn an_admission_that_commits_after_its_deadline_is_withdrawn_before_the_answer_and_its_text_call_id_admits_again()
 {
    let logs = Captured::new(Keep::ServiceLines);
    let _capturing = logs.start();
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"late-commit-installation"}), None);
    let body = text_request().to_string();
    slow_admission_commit(&ledgered.pool).await;
    let late = code(
        router
            .clone()
            .oneshot(put(
                "late_commit_text_fixture",
                &bearer,
                Body::from(body.clone()),
                body.len(),
            ))
            .await
            .unwrap(),
    )
    .await;
    let standing = after_the_late_commit(&ledgered.pool).await;
    let again = router
        .oneshot(put(
            "late_commit_text_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap();
    let status = again.status().as_u16();
    let events =
        String::from_utf8(to_bytes(again.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
    let ended: Vec<(String, i64)> = sqlx::query_as("SELECT state, held FROM ai_calls")
        .fetch_all(&ledgered.pool)
        .await
        .unwrap();
    let dispatches = provider.dispatches.load(Ordering::SeqCst);
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (
            late,
            standing,
            status,
            events.contains("event: ended"),
            ended,
            dispatches
        ),
        (
            (
                503,
                json!({"code":"accounting_unavailable","allowance":null})
            ),
            (0, 0),
            200,
            true,
            vec![("settled".to_owned(), 0)],
            1
        )
    );
    assert_eq!(
        (
            logs.lines("ledger.admit")
                .into_iter()
                .map(|line| json!({"code":line["code"],"cause":line["cause"]}))
                .collect::<Vec<_>>(),
            logs.lines("call.withdraw")
                .into_iter()
                .map(|line| json!({"level":line["level"],"message":line["message"],"product":line["product"],"door":line["door"],"id":line["id"],"outcome":line["outcome"]}))
                .collect::<Vec<_>>()
        ),
        (
            vec![json!({"code":"accounting_unavailable","cause":"deadline"})],
            vec![
                json!({"level":"INFO","message":"write","product":"ai","door":"public","id":1,"outcome":"withdrawn"})
            ]
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admission_that_commits_after_its_deadline_is_withdrawn_before_the_first_message_and_its_live_call_id_admits_again()
 {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    ledgered
        .service
        .ledger
        .fund(
            Fund {
                reference: "late-commit-live-grant".to_owned(),
                account_id: "late-commit-live-account".to_owned(),
                plan: Plan::One,
                period: Period::new(NOW - 1, NOW + 86_400_000).unwrap(),
            },
            NOW,
        )
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = public_router(ledgered.service.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let bearer = pass(json!({"account":"late-commit-live-account"}), Some("one"));
    let first_message = || async {
        let mut request = format!("ws://{address}/v1/calls/late_commit_live_fixture/transcription")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {bearer}").parse().unwrap(),
        );
        request.headers_mut().insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            "wm-live.v1".parse().unwrap(),
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let message: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        json!({"type":message["type"],"code":message["code"],"charged":message["charged"]})
    };
    slow_admission_commit(&ledgered.pool).await;
    let late = tokio::time::timeout(Duration::from_secs(20), first_message())
        .await
        .expect("the late admission answered nothing within 20 s");
    let standing = after_the_late_commit(&ledgered.pool).await;
    let again = tokio::time::timeout(Duration::from_secs(20), first_message())
        .await
        .expect("the second opening answered nothing within 20 s");
    let ended: Vec<(String, i64)> = sqlx::query_as("SELECT state, held FROM ai_calls")
        .fetch_all(&ledgered.pool)
        .await
        .unwrap();
    server.abort();
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (late, standing, again, ended),
        (
            json!({"type":"failed","code":"accounting_unavailable","charged":null}),
            (0, 0),
            json!({"type":"failed","code":"provider_unavailable","charged":"0"}),
            vec![("unconsumed".to_owned(), 0)]
        )
    );
}

#[tokio::test]
async fn a_call_whose_row_is_gone_at_settlement_ends_at_once_and_gives_back_its_place() {
    let logs = Captured::new(Keep::ServiceLines);
    let _capturing = logs.start();
    let provider = Provider::start(true).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let router = public_router(ledgered.service.clone());
    let bearer = pass(json!({"installation":"gone-row-installation"}), None);
    let body = text_request().to_string();
    let first = tokio::spawn(async move {
        let response = router
            .oneshot(put(
                "gone_row_settlement_fixture",
                &bearer,
                Body::from(body.clone()),
                body.len(),
            ))
            .await
            .unwrap();
        let events = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        String::from_utf8(events.to_vec()).unwrap()
    });
    wait_for_state(&ledgered.pool, "dispatched").await;
    sqlx::query("DELETE FROM ai_calls")
        .execute(&ledgered.pool)
        .await
        .unwrap();
    let events = tokio::time::timeout(Duration::from_secs(10), async {
        while !first.is_finished() {
            provider.release.notify_waiters();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        first.await.unwrap()
    })
    .await
    .expect("a call whose row is gone did not end within 10 s");
    let permits = ledgered.service.calls.available_permits();
    provider.task.abort();
    ledgered.finish().await;
    assert!(events.contains("\"charged\":null"), "{events}");
    assert_eq!(
        (
            permits,
            logs.lines("ledger.settle")
                .into_iter()
                .map(|line| json!({"level":line["level"],"door":line["door"],"id":line["id"],"code":line["code"]}))
                .collect::<Vec<_>>()
        ),
        (
            256,
            vec![json!({"level":"ERROR","door":"public","id":1,"code":"call_unknown"})]
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn asking_again_for_a_call_whose_admission_is_being_withdrawn_is_answered_accounting_unavailable()
 {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let service = ledgered.service.clone();
    let router = public_router(service.clone());
    let device = pass(json!({"installation":"withdrawing-installation"}), None);
    let account = account_pass("withdrawing-account", "withdrawing-installation");
    let admission = Admission {
        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
        expected_route: service
            .policy
            .tiers
            .route(Tier::Anonymous, ModelClass::Small)
            .unwrap()
            .clone(),
        identity: ai_server::wire::identity(
            service.config.verifier.verify(Some(&device), NOW).unwrap(),
        ),
        caller_id: CallerId::new("withdrawing_call_fixture".to_owned()).unwrap(),
        label: "other".to_owned(),
        requested: ModelClass::Small,
        reservation: Reservation::Text(TextBudget {
            input_tokens: 10,
            max_tokens: 20,
            min_tokens: Some(20),
            cache: false,
        }),
    };
    service.ledger.admit(admission.clone(), NOW).await.unwrap();
    let body = text_request().to_string();
    let mut during = vec![];
    for bearer in [&device, &account] {
        during.push(
            code(
                router
                    .clone()
                    .oneshot(put(
                        "withdrawing_call_fixture",
                        bearer,
                        Body::from(body.clone()),
                        body.len(),
                    ))
                    .await
                    .unwrap(),
            )
            .await,
        );
    }
    let withdrawn = service.ledger.withdraw(&admission, NOW).await.unwrap();
    let again = router
        .oneshot(put(
            "withdrawing_call_fixture",
            &account,
            Body::from(body.clone()),
            body.len(),
        ))
        .await
        .unwrap();
    let status = again.status().as_u16();
    let events =
        String::from_utf8(to_bytes(again.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
    let dispatches = provider.dispatches.load(Ordering::SeqCst);
    provider.task.abort();
    ledgered.finish().await;
    assert_eq!(
        (
            during,
            withdrawn,
            status,
            events.contains("event: ended"),
            dispatches
        ),
        (
            vec![
                (
                    503,
                    json!({"code":"accounting_unavailable","allowance":null})
                ),
                (
                    503,
                    json!({"code":"accounting_unavailable","allowance":null})
                )
            ],
            Some(1),
            200,
            true,
            1
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_id_refused_for_the_answers_in_flight_writes_no_call_and_is_admitted_once_room_frees()
 {
    let provider = Provider::start(false).await;
    let ledgered = Ledgered::start(&provider, 256).await;
    let service = ledgered.service.clone();
    let router = public_router(service.clone());
    let bearer = pass(json!({"installation":"answers-retry-installation"}), None);
    let body = text_request().to_string();
    let send = || {
        router.clone().oneshot(put(
            "answers_retry_call_fixture",
            &bearer,
            Body::from(body.clone()),
            body.len(),
        ))
    };
    let calls = async || -> Vec<(String, String, Option<i64>, Option<String>)> {
        sqlx::query_as("SELECT caller_id, state, charged, code FROM ai_calls ORDER BY caller_id")
            .fetch_all(&ledgered.pool)
            .await
            .unwrap()
    };
    let everything = service
        .answers
        .try_acquire_many(u32::try_from(ai_server::config::ANSWERS_TOTAL).unwrap())
        .unwrap();
    let refused = code(send().await.unwrap()).await;
    let while_full = calls().await;
    drop(everything);
    let response = send().await.unwrap();
    let status = response.status().as_u16();
    let stream = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let events = String::from_utf8_lossy(&stream)
        .lines()
        .filter_map(|line| line.strip_prefix("event: "))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let after = calls().await;
    let refusals = counted_refusals(&service);
    let dispatches = provider.dispatches.load(Ordering::SeqCst);
    let free = service.answers.available_permits();
    provider.task.abort();
    drop(service);
    ledgered.finish().await;
    assert_eq!(
        (
            refused, while_full, status, events, after, refusals, dispatches, free
        ),
        (
            (503, json!({"code":"busy","allowance":null})),
            vec![],
            200,
            vec!["started".to_owned(), "text".to_owned(), "ended".to_owned()],
            vec![(
                "answers_retry_call_fixture".to_owned(),
                "settled".to_owned(),
                Some(15_000),
                None
            )],
            vec![json!({"code":"busy","reason":"answers","count":1})],
            1,
            ai_server::config::ANSWERS_TOTAL
        )
    );
}
