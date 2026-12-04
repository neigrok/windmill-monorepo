use ai_domain::{
    Admission, AdmissionOutcome, CallState, CallerId, Client, Identity, ModelClass, ModelRoute,
    Plan, Principal, Provider, Reservation, Stop,
};
use ai_providers::{LiveClient, LiveConfig, Secret};
use ai_server::{
    Service,
    config::{Config, HEARTBEAT, LIVE_BURST, LIVE_EXTEND, LIVE_IDLE, LIVE_PONG, LIVE_QUIET},
    guards::{Arrivals, Rates, Refusals},
    policy::Policy,
    public_router,
    results::Results,
};
use ai_storage::Ledger;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpSocket, TcpStream},
    sync::{Notify, Semaphore},
    time::Instant,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, client::IntoClientRequest, http::header},
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use tracing_subscriber::prelude::*;

type Caller = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
    type Writer = Self;
    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

impl Captured {
    fn calls(&self) -> Vec<Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["operation"] == "call.transcription")
            .map(|mut line| {
                let fields = line.as_object_mut().unwrap();
                fields.remove("timestamp");
                assert!(fields.remove("duration_ms").unwrap().is_u64());
                line
            })
            .collect()
    }
}

struct Live {
    service: Arc<Service>,
    url: String,
    received_audio: Arc<AtomicUsize>,
    received_commits: Arc<AtomicUsize>,
    address: SocketAddr,
    server: tokio::task::JoinHandle<()>,
    provider: tokio::task::JoinHandle<()>,
    admin: sqlx::PgPool,
    database: String,
}

impl Live {
    async fn start(release_final: Arc<Notify>, hold_final: bool) -> Self {
        Self::speaking(release_final, hold_final, vec!["Hello".to_owned()]).await
    }

    async fn speaking(release_final: Arc<Notify>, hold_final: bool, words: Vec<String>) -> Self {
        let source = std::env::var("AI_TEST_DATABASE_URL")
            .expect("AI_TEST_DATABASE_URL is required for live session tests");
        let admin = sqlx::PgPool::connect(&source).await.unwrap();
        let database = format!("ai_live_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
            .execute(&admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&source).unwrap();
        url.set_path(&database);
        let provider_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider_address = provider_listener.local_addr().unwrap();
        let received_audio = Arc::new(AtomicUsize::new(0));
        let received_commits = Arc::new(AtomicUsize::new(0));
        let provider_audio = received_audio.clone();
        let provider_commits = received_commits.clone();
        let words = Arc::new(words);
        let provider = tokio::spawn(async move {
            loop {
                let (socket, _) = provider_listener.accept().await.unwrap();
                let provider_audio = provider_audio.clone();
                let provider_commits = provider_commits.clone();
                let release_final = release_final.clone();
                let words = words.clone();
                tokio::spawn(async move {
                    let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
                    let mut items = 0;
                    while let Some(Ok(message)) = socket.next().await {
                        if message.is_close() {
                            break;
                        }
                        if !message.is_text() {
                            continue;
                        }
                        let value: Value =
                            serde_json::from_str(message.to_text().unwrap()).unwrap();
                        if value["type"] == "input_audio_buffer.append" {
                            provider_audio.fetch_add(
                                base64::engine::general_purpose::STANDARD
                                    .decode(value["audio"].as_str().unwrap())
                                    .unwrap()
                                    .len(),
                                Ordering::SeqCst,
                            );
                        }
                        if value["type"] == "input_audio_buffer.commit" {
                            provider_commits.fetch_add(1, Ordering::SeqCst);
                            items += 1;
                        }
                        let item = format!("item-{items}");
                        let events = match value["type"].as_str().unwrap() {
                            "session.update" => {
                                vec![json!({"type":"session.updated","session":value["session"]})]
                            }
                            "input_audio_buffer.commit" => std::iter::once(json!({"type":"input_audio_buffer.committed","item_id":item,"previous_item_id":null}))
                                .chain(words.iter().map(|word| json!({"type":"conversation.item.input_audio_transcription.delta","item_id":item,"delta":word})))
                                .collect(),
                            _ => vec![],
                        };
                        for event in events {
                            socket
                                .send(Message::Text(event.to_string().into()))
                                .await
                                .unwrap();
                        }
                        if value["type"] == "input_audio_buffer.commit" {
                            if hold_final {
                                release_final.notified().await;
                            }
                            socket
                                .send(Message::Text(
                                    json!({"type":"conversation.item.input_audio_transcription.completed","item_id":item,"transcript":"Hello"})
                                        .to_string()
                                        .into(),
                                ))
                                .await
                                .unwrap();
                        }
                    }
                });
            }
        });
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
            text: None,
            live: Some(Arc::new(
                LiveClient::new(LiveConfig {
                    url: format!("ws://{provider_address}/v1/realtime?intent=transcription"),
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
            provider_health: Default::default(),
            calls: Arc::new(Semaphore::new(256)),
            sessions: Arc::new(Semaphore::new(64)),
            active: Mutex::new(HashSet::new()),
            drain: CancellationToken::new(),
            lifecycle: tokio::sync::Mutex::new(()),
            clock: Arc::new(|| 1800000000000),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = public_router(service.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Self {
            service,
            url: url.to_string(),
            received_audio,
            received_commits,
            address,
            server,
            provider,
            admin,
            database,
        }
    }

    async fn open(&self, caller: &str) -> Caller {
        self.open_through(caller, TcpSocket::new_v4().unwrap())
            .await
    }

    async fn open_through(&self, caller: &str, socket: TcpSocket) -> Caller {
        let connection = socket.connect(self.address).await.unwrap();
        let mut request = format!(
            "ws://{}/v1/calls/{caller}/transcription?label=talk",
            self.address
        )
        .into_client_request()
        .unwrap();
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {}", pass()).parse().unwrap(),
        );
        request.headers_mut().insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            "wm-live.v1".parse().unwrap(),
        );
        tokio_tungstenite::client_async(request, MaybeTlsStream::Plain(connection))
            .await
            .unwrap()
            .0
    }

    async fn stored_result(&self, caller: &str) -> Value {
        loop {
            let response = public_router(self.service.clone())
                .oneshot(
                    axum::http::Request::get(format!("/v1/calls/{caller}/result"))
                        .header(header::AUTHORIZATION, format!("Bearer {}", pass()))
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status().as_u16();
            let body = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            if status == 200 {
                return serde_json::from_slice(&body).unwrap();
            }
            assert_eq!(
                status, 409,
                "the result answered neither stored nor still open"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn finish(self) {
        self.server.abort();
        self.provider.abort();
        self.service.drain.cancel();
        drop(self.service);
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname=$1 AND backend_type='client backend'")
            .bind(&self.database)
            .execute(&self.admin)
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {}",
            self.database
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        self.admin.close().await;
    }
}

fn pass() -> String {
    let key = SigningKey::from_bytes(
        &URL_SAFE_NO_PAD
            .decode("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A")
            .unwrap()
            .try_into()
            .unwrap(),
    );
    let payload = json!({"aud":"ai","env":"development","iat":1800000000000i64,"exp":1800000600000i64,"sub":{"account":"pinging"},"plan":"one","ownerGrant":true,"client":"ios"});
    let signed = format!(
        "wm-pass.v1.test-rfc8032.{}",
        URL_SAFE_NO_PAD.encode(payload.to_string())
    );
    format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes())
    )
}

fn fixtures() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../packages/api-contract/ai/wire/fixtures.json"
    ))
    .unwrap()
}

async fn next(caller: &mut Caller) -> Message {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let message = caller.next().await.unwrap().unwrap();
            if !message.is_ping() {
                break message;
            }
        }
    })
    .await
    .expect("the service sent nothing but its heartbeat within ten seconds")
}

fn text(message: Message) -> Value {
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn a_callers_ping_is_answered_and_the_session_goes_on_to_settle() {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_session_that_pings_0").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_session_that_pings_0","remainingSeconds":24705})
        );
        caller
            .send(Message::Ping(b"liveness".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(
            next(&mut caller).await,
            Message::Pong(b"liveness".to_vec().into())
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        caller
            .send(Message::Ping(b"between frames".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(
            next(&mut caller).await,
            Message::Pong(b"between frames".to_vec().into())
        );
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["completed"]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_closes_before_ended_finds_its_last_message_in_the_result_and_the_socket_closes_cleanly()
 {
    let scenario = async {
        let release_final = Arc::new(Notify::new());
        let live = Live::start(release_final.clone(), true).await;
        let fixture = fixtures();
        let mut caller = live.open("a_session_that_pings_0").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_session_that_pings_0","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        caller
            .send(Message::Ping(b"after end".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(
            next(&mut caller).await,
            Message::Pong(b"after end".to_vec().into())
        );
        caller.close(None).await.unwrap();
        release_final.notify_one();
        assert_eq!(
            live.stored_result("a_session_that_pings_0").await,
            fixture["liveTerminals"]["completed"]
        );
        let call = live
            .service
            .ledger
            .lookup(
                &Principal::Account("pinging".to_owned()),
                &CallerId::new("a_session_that_pings_0".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (call.state, call.stop, call.audio_bytes, call.audio_seconds),
            (CallState::Settled, Some(Stop::Completed), 48000, 1)
        );
        let MaybeTlsStream::Plain(connection) = caller.get_mut() else {
            panic!("the test connection is plain TCP");
        };
        let mut rest = [0; 256];
        loop {
            match tokio::time::timeout(Duration::from_secs(10), connection.read(&mut rest))
                .await
                .expect("the service kept the socket open after the session ended")
            {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) => panic!("the service did not close cleanly: {:?}", error.kind()),
            }
        }
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_whose_connection_drops_without_closing_is_cut_as_gone_and_a_broken_frame_fails() {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_session_that_pings_0").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_session_that_pings_0","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        drop(caller);
        assert_eq!(
            live.stored_result("a_session_that_pings_0").await,
            fixture["liveTerminals"]["went_away"]
        );
        let call = live
            .service
            .ledger
            .lookup(
                &Principal::Account("pinging".to_owned()),
                &CallerId::new("a_session_that_pings_0".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            logs.calls(),
            vec![
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"closed","stop":"cut","state":"settled","reservation":17000000,"charged":283334,"http_status":101,"failure_kind":"None","seconds":1,"turns":1})
            ]
        );
        live.finish().await;

        let live = Live::start(Arc::new(Notify::new()), false).await;
        let mut caller = live.open("a_session_that_pings_0").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_session_that_pings_0","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 64 * 1024 + 2].into()))
            .await
            .unwrap();
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"failed","code":"invalid_request","text":"","seconds":0,"charged":"0","allowance":fixture["allowances"]["one_owner"]})
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(45), scenario)
        .await
        .unwrap();
}

#[test]
fn an_open_transcription_fuse_is_reported_once_from_the_live_door() {
    let events = sentry::test::with_captured_events(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(30), async {
                    let live = Live::start(Arc::new(Notify::new()), false).await;
                    let fixture = fixtures();
                    let pool = sqlx::PgPool::connect(&live.url).await.unwrap();
                    sqlx::query("INSERT INTO ai_spend_events(provider,at,delta) VALUES('openai',$1,20000000001)")
                        .bind(1800000000000i64)
                        .execute(&pool)
                        .await
                        .unwrap();
                    pool.close().await;
                    for _ in 0..2 {
                        let mut caller = live.open("a_session_that_pings_0").await;
                        assert_eq!(
                            text(next(&mut caller).await),
                            fixture["liveFirstFailures"]["paused"]
                        );
                    }
                    live.finish().await;
                })
                .await
                .unwrap();
            });
    });
    assert_eq!(
        events
            .iter()
            .filter(|event| event.message.as_deref() == Some("provider.fuse"))
            .map(|event| (event.level, event.tags.get("provider").cloned()))
            .collect::<Vec<_>>(),
        vec![(sentry::Level::Warning, Some("openai".to_owned()))]
    );
}

#[tokio::test]
async fn pings_are_answered_through_the_tail_of_a_session_the_service_cut_and_what_else_arrives_counts_for_nothing()
 {
    let scenario = async {
        let release_final = Arc::new(Notify::new());
        let live = Live::start(release_final.clone(), true).await;
        let fixture = fixtures();
        let mut caller = live.open("a_session_that_pings_0").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_session_that_pings_0","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        while live.received_audio.load(Ordering::SeqCst) < 48000 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        live.service.drain.cancel();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        caller
            .send(Message::Ping(b"in the tail".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(
            next(&mut caller).await,
            Message::Pong(b"in the tail".to_vec().into())
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        caller
            .send(Message::Ping(b"after audio in the tail".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(
            next(&mut caller).await,
            Message::Pong(b"after audio in the tail".to_vec().into())
        );
        release_final.notify_one();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["restarting"]
        );
        assert_eq!(
            (
                live.received_audio.load(Ordering::SeqCst),
                live.received_commits.load(Ordering::SeqCst)
            ),
            (48000, 1)
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(45), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_cut_sessions_connection_closes_with_the_session_though_the_caller_never_answers_its_close()
 {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_session_that_pings_0").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_session_that_pings_0","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        live.service.drain.cancel();
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["restarting"]
        );
        assert!(matches!(next(&mut caller).await, Message::Close(_)));
        let MaybeTlsStream::Plain(connection) = caller.get_mut() else {
            panic!("the test connection is plain TCP");
        };
        let mut rest = [0; 64];
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(10), connection.read(&mut rest))
                .await
                .expect("the service kept the socket open after the session ended")
                .unwrap(),
            0
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(45), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_goes_quiet_is_cut_as_gone_after_live_quiet_and_its_place_opens_to_the_next_session()
 {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let identity = Identity {
            principal: Principal::Account("pinging".to_owned()),
            plan: Plan::One,
            owner_grant: true,
            installation: None,
            client: Client::Ios,
        };
        live.service
            .ledger
            .prepare(&identity, 1800000000000)
            .await
            .unwrap();
        assert!(matches!(
            live.service
                .ledger
                .admit(
                    Admission {
                        expected_route: ModelRoute {
                            provider: Provider::OpenAi,
                            model: "gpt-live-transcribe".to_owned(),
                            served: ModelClass::Small,
                        },
                        identity: identity.clone(),
                        caller_id: CallerId::new("the_other_place_is_held".to_owned()).unwrap(),
                        label: "talk".to_owned(),
                        requested: ModelClass::Small,
                        reservation: Reservation::Transcription,
                    },
                    1800000000000,
                )
                .await
                .unwrap(),
            AdmissionOutcome::Admitted(_)
        ));
        let mut quiet = live.open("a_caller_that_goes_quiet").await;
        assert_eq!(
            text(next(&mut quiet).await),
            json!({"type":"started","callId":"a_caller_that_goes_quiet","remainingSeconds":24645})
        );
        let last_frame = Instant::now();
        quiet
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let mut bridge = live.open("the_session_that_bridges").await;
        assert_eq!(
            text(next(&mut bridge).await),
            fixture["liveFirstFailures"]["concurrency_exhausted"]
        );
        assert_eq!(text(next(&mut quiet).await), fixture["liveEvents"][1]);
        let cut = last_frame.elapsed();
        assert!(
            cut >= LIVE_QUIET,
            "a quiet caller was cut {cut:?} after its last frame"
        );
        assert!(
            cut <= LIVE_QUIET + Duration::from_millis(100 + 400),
            "a quiet caller was cut {cut:?} after its last frame"
        );
        assert_eq!(text(next(&mut quiet).await), fixture["liveEvents"][2]);
        let mut gone = fixture["liveTerminals"]["went_away"].clone();
        gone["allowance"]["reserved"] = json!("0.017");
        gone["allowance"]["remaining"] = json!("6.982716666");
        assert_eq!(text(next(&mut quiet).await), gone);
        assert_eq!(live.stored_result("a_caller_that_goes_quiet").await, gone);
        let mut bridge = live.open("the_session_that_bridges").await;
        assert_eq!(
            text(next(&mut bridge).await),
            json!({"type":"started","callId":"the_session_that_bridges","remainingSeconds":24644})
        );
        bridge
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(
            text(next(&mut bridge).await),
            json!({"type":"ended","stop":"completed","code":null,"text":"","seconds":0,"charged":"0","allowance":gone["allowance"]})
        );
        quiet.close(None).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while logs.calls().len() < 3 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the quiet session's end line was not written once its caller closed");
        let mut lines = logs.calls();
        lines.sort_by_key(|line| line["id"].as_i64().unwrap_or(0));
        let principal = Principal::Account("pinging".to_owned());
        let quiet_call = live
            .service
            .ledger
            .lookup(
                &principal,
                &CallerId::new("a_caller_that_goes_quiet".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        let bridge_call = live
            .service
            .ledger
            .lookup(
                &principal,
                &CallerId::new("the_session_that_bridges".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            lines,
            vec![
                json!({"level":"INFO","message":"refused","operation":"call.transcription","product":"ai","door":"public","code":"concurrency_exhausted","client":"ios","tier":"one","label":"talk","environment":"development"}),
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":quiet_call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"quiet","late_frames":0,"stop":"cut","state":"settled","reservation":17000000,"charged":283334,"http_status":101,"failure_kind":"None","seconds":1,"turns":1}),
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":bridge_call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","stop":"completed","state":"settled","reservation":17000000,"charged":0,"http_status":101,"failure_kind":"None","seconds":0,"turns":0}),
            ]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn pings_alone_never_start_the_quiet_clock_and_after_a_first_audio_frame_they_do_not_hold_it()
{
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_that_only_pings").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_only_pings","remainingSeconds":24705})
        );
        let started = Instant::now();
        for ping in 0..9 {
            tokio::time::sleep_until(started + LIVE_QUIET / 4 * ping).await;
            caller
                .send(Message::Ping(format!("ping {ping}").into_bytes().into()))
                .await
                .unwrap();
            assert_eq!(
                next(&mut caller).await,
                Message::Pong(format!("ping {ping}").into_bytes().into())
            );
        }
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"ended","stop":"completed","code":null,"text":"","seconds":0,"charged":"0","allowance":fixture["allowances"]["one_owner"]})
        );
        let mut caller = live.open("a_caller_that_pings_after_it").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_pings_after_it","remainingSeconds":24705})
        );
        let first_frame = Instant::now();
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        for ping in 0..8 {
            tokio::time::sleep_until(first_frame + LIVE_QUIET / 8 * ping).await;
            caller
                .send(Message::Ping(format!("ping {ping}").into_bytes().into()))
                .await
                .unwrap();
            assert_eq!(
                next(&mut caller).await,
                Message::Pong(format!("ping {ping}").into_bytes().into())
            );
        }
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        let cut = first_frame.elapsed();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["went_away"]
        );
        assert!(
            cut >= LIVE_QUIET,
            "a caller sending only pings after its first frame was cut {cut:?} after it"
        );
        assert!(
            cut <= LIVE_QUIET + Duration::from_millis(100 + 400),
            "a caller sending only pings after its first frame was cut {cut:?} after it"
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_whose_first_audio_frame_comes_after_a_context_and_live_quiet_is_not_cut_and_ends_completed()
 {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_with_a_slow_microphone").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_with_a_slow_microphone","remainingSeconds":24705})
        );
        caller
            .send(Message::Text(fixture["liveFrames"][0].to_string().into()))
            .await
            .unwrap();
        tokio::time::sleep(LIVE_QUIET + Duration::from_secs(2)).await;
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["completed"]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_the_service_paces_for_longer_than_live_quiet_is_not_cut_and_has_live_quiet_again_after_the_last_wait()
 {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_ahead_of_its_time").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_ahead_of_its_time","remainingSeconds":24705})
        );
        let seconds = LIVE_BURST + LIVE_QUIET.as_secs() + 1;
        let sent = Instant::now();
        for _ in 0..seconds {
            caller
                .send(Message::Binary(vec![0; 48000].into()))
                .await
                .unwrap();
        }
        tokio::time::timeout(Duration::from_secs(LIVE_BURST), async {
            while live.received_audio.load(Ordering::SeqCst) < seconds as usize * 48000 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the service did not forward the paced audio");
        let paced = Instant::now();
        assert!(
            paced - sent >= LIVE_QUIET,
            "the service paced the caller for {:?}",
            paced - sent
        );
        tokio::time::sleep_until(paced + LIVE_QUIET - Duration::from_millis(500)).await;
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        let mut allowance = fixture["liveTerminals"]["completed"]["allowance"].clone();
        allowance["used"] = json!("0.004533334");
        allowance["remaining"] = json!("6.995466666");
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"ended","stop":"completed","code":null,"text":"Hello","seconds":16,"charged":"0.004533334","allowance":allowance})
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_whose_frame_waits_on_a_slow_slice_is_not_cut_and_has_live_quiet_again_after_the_wait()
 {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let pool = sqlx::PgPool::connect(&live.url).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE FUNCTION slow_slice() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.slices > OLD.slices THEN PERFORM pg_sleep({}); END IF; RETURN NEW; END $$",
            (LIVE_EXTEND - Duration::from_secs(1)).as_secs_f64()
        )))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("CREATE TRIGGER slow_slice BEFORE UPDATE ON ai_calls FOR EACH ROW EXECUTE FUNCTION slow_slice()")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let mut caller = live.open("a_caller_behind_a_slow_slice").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_behind_a_slow_slice","remainingSeconds":24705})
        );
        let mut heard = Vec::new();
        for _ in 0..30 {
            caller
                .send(Message::Binary(vec![0; 48002].into()))
                .await
                .unwrap();
            caller
                .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
                .await
                .unwrap();
            heard.push(text(next(&mut caller).await));
            heard.push(text(next(&mut caller).await));
        }
        caller
            .send(Message::Binary(vec![0; 4800].into()))
            .await
            .unwrap();
        tokio::time::timeout(LIVE_EXTEND + Duration::from_secs(1), async {
            while live.received_audio.load(Ordering::SeqCst) < 30 * 48002 + 4800 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the service did not forward the frame past its slice");
        let extended = Instant::now();
        tokio::time::sleep_until(extended + LIVE_QUIET - Duration::from_millis(500)).await;
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        for _ in 0..3 {
            heard.push(text(next(&mut caller).await));
        }
        let mut expected = (1..=31)
            .flat_map(|turn| {
                [
                    json!({"type":"text","turn":turn,"delta":"Hello"}),
                    json!({"type":"turn","turn":turn,"text":"Hello"}),
                ]
            })
            .collect::<Vec<_>>();
        let mut allowance = fixture["liveTerminals"]["completed"]["allowance"].clone();
        allowance["used"] = json!("0.017283334");
        allowance["remaining"] = json!("6.982716666");
        expected.push(json!({"type":"ended","stop":"completed","code":null,"text":vec!["Hello"; 31].join(" "),"seconds":61,"charged":"0.017283334","allowance":allowance}));
        assert_eq!(heard, expected);
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(60), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_sending_a_frame_every_tenth_of_a_second_for_three_times_live_quiet_is_not_cut() {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_keeping_its_duty").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_keeping_its_duty","remainingSeconds":24705})
        );
        let every = Duration::from_millis(100);
        let first = Instant::now();
        for frame in 0..(3 * LIVE_QUIET).as_millis() / every.as_millis() {
            tokio::time::sleep_until(first + every * frame as u32).await;
            caller
                .send(Message::Binary(vec![0; 4800].into()))
                .await
                .unwrap();
        }
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        let mut allowance = fixture["liveTerminals"]["completed"]["allowance"].clone();
        allowance["used"] = json!("0.00425");
        allowance["remaining"] = json!("6.99575");
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"ended","stop":"completed","code":null,"text":"Hello","seconds":15,"charged":"0.00425","allowance":allowance})
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_sends_controls_and_no_audio_still_ends_idle_at_live_idle() {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let opened = Instant::now();
        let mut caller = live.open("a_caller_that_never_speaks").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_never_speaks","remainingSeconds":24705})
        );
        let started = Instant::now();
        let mut commits = tokio::time::interval(LIVE_QUIET / 3);
        let ended = loop {
            tokio::select! {
                message = caller.next() => match message.unwrap().unwrap() {
                    message @ Message::Text(_) => break text(message),
                    Message::Ping(_) => {}
                    _ => panic!("the service sent a frame other than a message or a ping"),
                },
                _ = commits.tick() => caller
                    .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
                    .await
                    .unwrap(),
            }
        };
        assert_eq!(
            ended,
            json!({"type":"ended","stop":"cut","code":"idle","text":"","seconds":0,"charged":"0","allowance":fixture["allowances"]["one_owner"]})
        );
        assert!(
            opened.elapsed() >= LIVE_IDLE,
            "a caller sending only controls was cut {:?} after it opened",
            opened.elapsed()
        );
        assert!(
            started.elapsed() <= LIVE_IDLE + Duration::from_millis(100 + 1000),
            "a caller sending only controls was cut {:?} after started",
            started.elapsed()
        );
        live.finish().await;
    };
    tokio::time::timeout(LIVE_IDLE + Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn forty_words_that_pile_up_behind_a_burst_wait_all_reach_a_reading_caller_in_order() {
    let scenario = async {
        let live =
            Live::speaking(Arc::new(Notify::new()), false, vec!["Hello".to_owned(); 40]).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_hearing_many_words").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_hearing_many_words","remainingSeconds":24705})
        );
        for _ in 0..LIVE_BURST {
            caller
                .send(Message::Binary(vec![0; 48000].into()))
                .await
                .unwrap();
        }
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let mut heard = Vec::new();
        for _ in 0..41 {
            heard.push(text(next(&mut caller).await));
        }
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        for _ in 0..42 {
            heard.push(text(next(&mut caller).await));
        }
        let mut expected = (1..=2)
            .flat_map(|turn| {
                std::iter::repeat_n(json!({"type":"text","turn":turn,"delta":"Hello"}), 40)
                    .chain([json!({"type":"turn","turn":turn,"text":"Hello"})])
            })
            .collect::<Vec<_>>();
        let mut allowance = fixture["liveTerminals"]["completed"]["allowance"].clone();
        allowance["used"] = json!("0.003116667");
        allowance["remaining"] = json!("6.996883333");
        expected.push(json!({"type":"ended","stop":"completed","code":null,"text":"Hello Hello","seconds":11,"charged":"0.003116667","allowance":allowance}));
        assert_eq!(heard, expected);
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_stops_reading_is_cut_as_gone_unread_once_one_write_passes_the_writers_deadline_and_its_place_opens()
 {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let live = Live::speaking(
            Arc::new(Notify::new()),
            false,
            vec!["word ".repeat(64 * 1024 / 5); 50],
        )
        .await;
        let fixture = fixtures();
        let identity = Identity {
            principal: Principal::Account("pinging".to_owned()),
            plan: Plan::One,
            owner_grant: true,
            installation: None,
            client: Client::Ios,
        };
        live.service
            .ledger
            .prepare(&identity, 1800000000000)
            .await
            .unwrap();
        assert!(matches!(
            live.service
                .ledger
                .admit(
                    Admission {
                        expected_route: ModelRoute {
                            provider: Provider::OpenAi,
                            model: "gpt-live-transcribe".to_owned(),
                            served: ModelClass::Small,
                        },
                        identity: identity.clone(),
                        caller_id: CallerId::new("the_other_place_is_held".to_owned()).unwrap(),
                        label: "talk".to_owned(),
                        requested: ModelClass::Small,
                        reservation: Reservation::Transcription,
                    },
                    1800000000000,
                )
                .await
                .unwrap(),
            AdmissionOutcome::Admitted(_)
        ));
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(8 * 1024).unwrap();
        let mut silent = live
            .open_through("a_caller_that_stops_reading", socket)
            .await;
        assert_eq!(
            text(next(&mut silent).await),
            json!({"type":"started","callId":"a_caller_that_stops_reading","remainingSeconds":24645})
        );
        silent
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let committed = Instant::now();
        silent
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        let writer_deadline = Duration::from_secs(2);
        let principal = Principal::Account("pinging".to_owned());
        let silent_id = CallerId::new("a_caller_that_stops_reading".to_owned()).unwrap();
        let mut duty = tokio::time::interval(LIVE_QUIET / 6);
        let mut look = tokio::time::interval(Duration::from_millis(20));
        tokio::time::timeout_at(
            committed + writer_deadline + Duration::from_millis(1500),
            async {
                loop {
                    tokio::select! {
                        _ = look.tick() => if live
                            .service
                            .ledger
                            .lookup(&principal, &silent_id)
                            .await
                            .unwrap()
                            .is_some_and(|call| call.state == CallState::Settled)
                        {
                            break;
                        },
                        _ = duty.tick() => silent
                            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
                            .await
                            .unwrap(),
                    }
                }
            },
        )
        .await
        .expect("a caller that stopped reading was not cut within the writer's deadline and 1.5 s");
        let cut = committed.elapsed();
        assert!(
            cut >= writer_deadline,
            "a caller that stopped reading was cut {cut:?} after its commit"
        );
        let stored = live.stored_result("a_caller_that_stops_reading").await;
        let mut gone = fixture["liveTerminals"]["went_away"].clone();
        gone["allowance"]["reserved"] = json!("0.017");
        gone["allowance"]["remaining"] = json!("6.982716666");
        assert_eq!(stored, gone);
        let mut next_session = live.open("the_session_after_it_0").await;
        assert_eq!(
            text(next(&mut next_session).await),
            json!({"type":"started","callId":"the_session_after_it_0","remainingSeconds":24644})
        );
        next_session
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        assert_eq!(
            text(next(&mut next_session).await),
            json!({"type":"ended","stop":"completed","code":null,"text":"","seconds":0,"charged":"0","allowance":gone["allowance"]})
        );
        let silent_call = live
            .service
            .ledger
            .lookup(&principal, &silent_id)
            .await
            .unwrap()
            .unwrap();
        let next_call = live
            .service
            .ledger
            .lookup(
                &principal,
                &CallerId::new("the_session_after_it_0".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            logs.calls(),
            vec![
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":silent_call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"unread","stop":"cut","state":"settled","reservation":17000000,"charged":283334,"http_status":101,"failure_kind":"None","seconds":1,"turns":1}),
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":next_call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","stop":"completed","state":"settled","reservation":17000000,"charged":0,"http_status":101,"failure_kind":"None","seconds":0,"turns":0}),
            ]
        );
        drop(silent);
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_pauses_its_reading_within_the_writers_deadline_hears_every_word_and_is_not_cut_for_the_wait()
 {
    let scenario = async {
        let words = vec!["word ".repeat(64 * 1024 / 5); 150];
        let live = Live::speaking(Arc::new(Notify::new()), false, words.clone()).await;
        let fixture = fixtures();
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(8 * 1024).unwrap();
        let mut caller = live.open_through("a_caller_that_reads_late", socket).await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_reads_late","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let committed = Instant::now();
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        tokio::time::sleep_until(committed + Duration::from_secs(2) - Duration::from_millis(500))
            .await;
        let mut heard = Vec::new();
        for _ in 0..=words.len() {
            heard.push(text(next(&mut caller).await));
        }
        tokio::time::sleep_until(committed + LIVE_QUIET + Duration::from_millis(500)).await;
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        heard.push(text(next(&mut caller).await));
        let mut expected = words
            .iter()
            .map(|word| json!({"type":"text","turn":1,"delta":word}))
            .collect::<Vec<_>>();
        expected.push(fixture["liveEvents"][2].clone());
        expected.push(fixture["liveTerminals"]["completed"].clone());
        assert_eq!(heard, expected);
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_whose_uplink_stalls_for_what_the_phone_rides_out_is_not_cut_and_a_longer_stall_is_cut_quiet()
 {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let fixture = fixtures();
        for hold in [2900, 3300, 3900, 5500] {
            let earlier = logs.calls().len();
            let live = Live::start(Arc::new(Notify::new()), false).await;
            let id = format!("an_uplink_that_stalls_{hold}");
            let mut caller = live.open(&id).await;
            assert_eq!(
                text(next(&mut caller).await),
                json!({"type":"started","callId":id,"remainingSeconds":24705})
            );
            let (mut sink, mut stream) = caller.split();
            let reader = tokio::spawn(async move {
                let mut heard = Vec::new();
                while let Some(Ok(message)) = stream.next().await {
                    let last = message.is_text()
                        && matches!(
                            text(message.clone())["type"].as_str(),
                            Some("ended" | "failed")
                        );
                    heard.push(message);
                    if last {
                        break;
                    }
                }
                heard
            });
            let origin = Instant::now();
            let held_from = Duration::from_secs(2);
            let release = held_from + Duration::from_millis(hold);
            let mut held = Vec::new();
            let mut pings = Vec::new();
            let mut after_release = 0;
            for k in 0..=90u32 {
                let at = Duration::from_millis(100) * k;
                tokio::time::sleep_until(origin + at).await;
                let mut out = vec![Message::Binary(vec![0; 4800].into())];
                if k % 20 == 0 {
                    pings.push(Message::Pong(format!("ping {k}").into_bytes().into()));
                    out.push(Message::Ping(format!("ping {k}").into_bytes().into()));
                }
                if at > held_from && at < release {
                    held.extend(out);
                    continue;
                }
                for message in held.drain(..).chain(out) {
                    if at >= release && !message.is_ping() {
                        after_release += 1;
                    }
                    sink.send(message).await.unwrap();
                }
                if reader.is_finished() {
                    break;
                }
            }
            sink.send(Message::Text(fixture["liveFrames"][2].to_string().into()))
                .await
                .unwrap();
            after_release += 1;
            let heard = tokio::time::timeout(Duration::from_secs(15), reader)
                .await
                .expect("the stalled session sent no last message")
                .unwrap();
            let texts = heard
                .iter()
                .filter(|message| message.is_text())
                .map(|message| text(message.clone()))
                .collect::<Vec<_>>();
            let mut allowance = fixture["liveTerminals"]["completed"]["allowance"].clone();
            if hold < 5000 {
                allowance["used"] = json!("0.002833334");
                allowance["remaining"] = json!("6.997166666");
                assert_eq!(
                    texts,
                    vec![
                        fixture["liveEvents"][1].clone(),
                        fixture["liveEvents"][2].clone(),
                        json!({"type":"ended","stop":"completed","code":null,"text":"Hello","seconds":10,"charged":"0.002833334","allowance":allowance}),
                    ],
                    "a stall of {hold} ms"
                );
                assert_eq!(
                    live.received_audio.load(Ordering::SeqCst),
                    91 * 4800,
                    "a stall of {hold} ms"
                );
                assert!(
                    pings.iter().all(|pong| heard.contains(pong)),
                    "a stall of {hold} ms left a ping unanswered"
                );
                drop(sink);
                live.finish().await;
                continue;
            }
            allowance["used"] = json!("0.00085");
            allowance["remaining"] = json!("6.99915");
            assert_eq!(
                texts,
                vec![
                    fixture["liveEvents"][1].clone(),
                    fixture["liveEvents"][2].clone(),
                    json!({"type":"ended","stop":"cut","code":"went_away","text":"Hello","seconds":3,"charged":"0.00085","allowance":allowance}),
                ]
            );
            assert_eq!(live.received_audio.load(Ordering::SeqCst), 21 * 4800);
            let call = live
                .service
                .ledger
                .lookup(
                    &Principal::Account("pinging".to_owned()),
                    &CallerId::new(id.clone()).unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            drop(sink);
            tokio::time::timeout(Duration::from_secs(10), async {
                while logs.calls().len() == earlier {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("the quiet session's end line was not written once its caller closed");
            assert_eq!(
                logs.calls().split_off(earlier),
                vec![
                    json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"quiet","late_frames":after_release,"stop":"cut","state":"settled","reservation":17000000,"charged":850000,"http_status":101,"failure_kind":"None","seconds":3,"turns":1})
                ]
            );
            live.finish().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(90), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn pongs_a_caller_sends_unasked_after_its_first_audio_frame_do_not_hold_the_session() {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_that_sends_pongs").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_sends_pongs","remainingSeconds":24705})
        );
        let first_frame = Instant::now();
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let mut beat = tokio::time::interval(Duration::from_millis(500));
        let first = tokio::time::timeout(LIVE_QUIET + Duration::from_millis(100 + 400), async {
            loop {
                tokio::select! {
                    message = next(&mut caller) => break message,
                    _ = beat.tick() => caller
                        .send(Message::Pong(b"beat".to_vec().into()))
                        .await
                        .unwrap(),
                }
            }
        })
        .await
        .expect("a caller sending only pongs after its first audio frame was not cut");
        let cut = first_frame.elapsed();
        assert_eq!(text(first), fixture["liveEvents"][1]);
        assert!(
            cut >= LIVE_QUIET,
            "a caller sending only pongs was cut {cut:?} after its first audio frame"
        );
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["went_away"]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_answers_no_ping_before_its_first_frame_is_cut_as_gone_unanswered() {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let opened = Instant::now();
        let mut caller = live.open("a_caller_that_answers_no_ping").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_answers_no_ping","remainingSeconds":24705})
        );
        let started = Instant::now();
        let principal = Principal::Account("pinging".to_owned());
        let id = CallerId::new("a_caller_that_answers_no_ping".to_owned()).unwrap();
        tokio::time::timeout_at(
            started + HEARTBEAT + LIVE_PONG + Duration::from_millis(1500),
            async {
                while !live
                    .service
                    .ledger
                    .lookup(&principal, &id)
                    .await
                    .unwrap()
                    .is_some_and(|call| call.state == CallState::Settled)
                {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
        )
        .await
        .expect("a caller that answered no ping was not cut within HEARTBEAT, LIVE_PONG and 1.5 s");
        assert!(
            opened.elapsed() >= HEARTBEAT + LIVE_PONG,
            "a caller that answered no ping was cut {:?} after it opened",
            opened.elapsed()
        );
        assert_eq!(
            live.stored_result("a_caller_that_answers_no_ping").await,
            json!({"type":"ended","stop":"cut","code":"went_away","text":"","seconds":0,"charged":"0","allowance":fixture["allowances"]["one_owner"]})
        );
        let call = live
            .service
            .ledger
            .lookup(&principal, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            logs.calls(),
            vec![
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"unanswered","stop":"cut","state":"settled","reservation":17000000,"charged":0,"http_status":101,"failure_kind":"None","seconds":0,"turns":0})
            ]
        );
        drop(caller);
        live.finish().await;
    };
    tokio::time::timeout(HEARTBEAT + LIVE_PONG + Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn after_its_first_audio_frame_a_caller_keeps_its_session_with_control_messages_alone() {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open("a_caller_that_commits_alone").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_commits_alone","remainingSeconds":24705})
        );
        let first_frame = Instant::now();
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let every = LIVE_QUIET - Duration::from_secs(1);
        let mut heard = Vec::new();
        for commit in 1..=3 {
            tokio::time::sleep_until(first_frame + every * commit).await;
            caller
                .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
                .await
                .unwrap();
            if commit == 1 {
                heard.push(text(next(&mut caller).await));
                heard.push(text(next(&mut caller).await));
            }
        }
        caller
            .send(Message::Text(fixture["liveFrames"][2].to_string().into()))
            .await
            .unwrap();
        heard.push(text(next(&mut caller).await));
        assert_eq!(
            heard,
            vec![
                fixture["liveEvents"][1].clone(),
                fixture["liveEvents"][2].clone(),
                fixture["liveTerminals"]["completed"].clone(),
            ]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_that_resets_its_connection_while_the_service_waits_to_hand_it_a_message_is_cut_closed_not_unread()
 {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let live = Live::speaking(
            Arc::new(Notify::new()),
            false,
            vec!["word ".repeat(64 * 1024 / 5); 150],
        )
        .await;
        let fixture = fixtures();
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(8 * 1024).unwrap();
        let mut caller = live
            .open_through("a_caller_that_resets_its_link", socket)
            .await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_resets_its_link","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        let committed = Instant::now();
        caller
            .send(Message::Text(fixture["liveFrames"][1].to_string().into()))
            .await
            .unwrap();
        let writer_deadline = Duration::from_secs(2);
        tokio::time::sleep_until(committed + writer_deadline / 2).await;
        let MaybeTlsStream::Plain(connection) = caller.get_mut() else {
            panic!("the test connection is plain TCP");
        };
        #[allow(deprecated)]
        connection.set_linger(Some(Duration::ZERO)).unwrap();
        drop(caller);
        let principal = Principal::Account("pinging".to_owned());
        let id = CallerId::new("a_caller_that_resets_its_link".to_owned()).unwrap();
        tokio::time::timeout_at(
            committed + writer_deadline + Duration::from_millis(1500),
            async {
                while !live
                    .service
                    .ledger
                    .lookup(&principal, &id)
                    .await
                    .unwrap()
                    .is_some_and(|call| call.state == CallState::Settled)
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            },
        )
        .await
        .expect(
            "a caller that reset its connection was not cut within the writer's deadline and 1.5 s",
        );
        assert_eq!(
            live.stored_result("a_caller_that_resets_its_link").await,
            fixture["liveTerminals"]["went_away"]
        );
        let call = live
            .service
            .ledger
            .lookup(&principal, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            logs.calls(),
            vec![
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"closed","stop":"cut","state":"settled","reservation":17000000,"charged":283334,"http_status":101,"failure_kind":"None","seconds":1,"turns":1})
            ]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn frames_a_caller_sends_while_its_quiet_cut_settles_are_counted_as_late() {
    let logs = Captured::default();
    let _scope = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(ai_server::telemetry::json_lines(logs.clone())),
    );
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let settling = Duration::from_secs(2);
        let pool = sqlx::PgPool::connect(&live.url).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE FUNCTION slow_settle() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.state = 'settled' AND OLD.state <> 'settled' THEN PERFORM pg_sleep({}); END IF; RETURN NEW; END $$",
            settling.as_secs_f64()
        )))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("CREATE TRIGGER slow_settle BEFORE UPDATE ON ai_calls FOR EACH ROW EXECUTE FUNCTION slow_settle()")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let mut caller = live.open("a_caller_that_resumes_in_the_tail").await;
        assert_eq!(
            text(next(&mut caller).await),
            json!({"type":"started","callId":"a_caller_that_resumes_in_the_tail","remainingSeconds":24705})
        );
        caller
            .send(Message::Binary(vec![0; 48000].into()))
            .await
            .unwrap();
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][1]);
        let cut = Instant::now();
        let resumed = 10;
        for frame in 0..resumed {
            tokio::time::sleep_until(cut + Duration::from_millis(100) * frame).await;
            caller
                .send(Message::Binary(vec![0; 4800].into()))
                .await
                .unwrap();
        }
        assert!(
            cut.elapsed() < settling,
            "the caller's late frames took {:?}, past the slowed settlement",
            cut.elapsed()
        );
        assert_eq!(text(next(&mut caller).await), fixture["liveEvents"][2]);
        assert_eq!(
            text(next(&mut caller).await),
            fixture["liveTerminals"]["went_away"]
        );
        caller.close(None).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while logs.calls().is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the quiet session's end line was not written once its caller closed");
        let call = live
            .service
            .ledger
            .lookup(
                &Principal::Account("pinging".to_owned()),
                &CallerId::new("a_caller_that_resumes_in_the_tail".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            logs.calls(),
            vec![
                json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"settled","id":call.id,"label":"talk","client":"ios","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"went_away","went_away":"quiet","late_frames":resumed,"stop":"cut","state":"settled","reservation":17000000,"charged":283334,"http_status":101,"failure_kind":"None","seconds":1,"turns":1})
            ]
        );
        live.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}
