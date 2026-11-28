use ai_domain::{CallState, CallerId, Principal, Stop};
use ai_providers::{LiveClient, LiveConfig, Secret};
use ai_server::{
    Service,
    config::Config,
    guards::{Rates, Refusals},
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
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpStream},
    sync::{Notify, Semaphore},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, client::IntoClientRequest, http::header},
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

type Caller = WebSocketStream<MaybeTlsStream<TcpStream>>;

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
        let provider = tokio::spawn(async move {
            let (socket, _) = provider_listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            while let Some(Ok(message)) = socket.next().await {
                if message.is_close() {
                    break;
                }
                if !message.is_text() {
                    continue;
                }
                let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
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
                }
                let events = match value["type"].as_str().unwrap() {
                    "session.update" => {
                        vec![json!({"type":"session.updated","session":value["session"]})]
                    }
                    "input_audio_buffer.commit" => vec![
                        json!({"type":"input_audio_buffer.committed","item_id":"item-1","previous_item_id":null}),
                        json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"item-1","delta":"Hello"}),
                    ],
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
                            json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"item-1","transcript":"Hello"})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .unwrap();
                }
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

    async fn open(&self) -> Caller {
        let mut request = format!(
            "ws://{}/v1/calls/a_session_that_pings_0/transcription?label=talk",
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
        tokio_tungstenite::connect_async(request).await.unwrap().0
    }

    async fn stored_result(&self) -> Value {
        loop {
            let response = public_router(self.service.clone())
                .oneshot(
                    axum::http::Request::get("/v1/calls/a_session_that_pings_0/result")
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
    tokio::time::timeout(Duration::from_secs(10), caller.next())
        .await
        .expect("the service sent nothing within ten seconds")
        .unwrap()
        .unwrap()
}

fn text(message: Message) -> Value {
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn a_callers_ping_is_answered_and_the_session_goes_on_to_settle() {
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open().await;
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
        let mut caller = live.open().await;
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
            live.stored_result().await,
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
    let scenario = async {
        let live = Live::start(Arc::new(Notify::new()), false).await;
        let fixture = fixtures();
        let mut caller = live.open().await;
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
            live.stored_result().await,
            fixture["liveTerminals"]["went_away"]
        );
        live.finish().await;

        let live = Live::start(Arc::new(Notify::new()), false).await;
        let mut caller = live.open().await;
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
                        let mut caller = live.open().await;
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
        let mut caller = live.open().await;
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
        let mut caller = live.open().await;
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
