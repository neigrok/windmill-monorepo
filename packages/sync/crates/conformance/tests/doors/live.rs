use std::io;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use axum::Extension;
use futures_util::{SinkExt, StreamExt};
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use sync_conformance::families::cut_store::Cuts;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_http::head::Peer;
use sync_http::live::sockets::LiveSockets;
use sync_http::places::ConnectionPlaces;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::threads::EngineThreads;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::task;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::error::{Error, ProtocolError};

use crate::transcripts::{LineActions, ScriptEngine, seeded};
use crate::{Sent, Served};

// What a connection's server side has written, and how many bytes more it may write before its writes wait.
struct Valve {
    written: Vec<u8>,
    allowed: usize,
    waiting: Option<Waker>,
}

// The server side of a connection under hyper, every byte it writes recorded and held back past the valve.
struct ValvedStream {
    stream: DuplexStream,
    valve: Arc<Mutex<Valve>>,
}

impl AsyncRead for ValvedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for ValvedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let valve = Arc::clone(&self.valve);
        let mut valve = valve.lock().unwrap();
        if valve.allowed == 0 {
            valve.waiting = Some(context.waker().clone());
            return Poll::Pending;
        }

        let let_through = bytes.len().min(valve.allowed);
        let written = Pin::new(&mut self.stream).poll_write(context, &bytes[..let_through]);
        if let Poll::Ready(Ok(count)) = written {
            valve.written.extend(&bytes[..count]);
            valve.allowed -= count;
        }
        written
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

// John Doe signed in on a phone and a tablet for as long as the test runs.
fn john_doe() -> MemoryCredentials {
    let never = EpochMs::new(Number::MAX_SAFE_COUNT).unwrap();
    let john = AccountId::new("A").unwrap();
    let phone = Session::new(SessionId::new("s_phone"), john.clone(), never);
    let tablet = Session::new(SessionId::new("s_tablet"), john, never);
    let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(EpochMs::ZERO)));
    let credentials = credentials.with_session("John-Phone", phone);
    credentials.with_session("John-Tablet", tablet)
}

// A card of John Doe's, pushed from the phone, which every socket following his scope is sent.
async fn push_card(server: &Arc<ScriptEngine>, n: u64) {
    let now = EpochMs::new(1_000_000).unwrap();
    let actions = LineActions::new(server, now, john_doe(), Cuts::new());
    let body = format!(
        r#"{{"replica": "rp_00000000000000000000000000000001", "account": "A", "ackThrough": {}, "intents": [{{"n": {n},
            "scope": "self/probe", "gestureId": "gesture-{n}", "d": [{{"t": "card", "id": "card{n:04}",
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
            "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}}}]}}]}}"#,
        n - 1
    );
    let lines: Vec<(&str, &[u8])> = vec![
        ("Authorization", b"Bearer John-Phone"),
        ("Sync-Schema", b"6"),
    ];
    let push = Sent::post("/v1/sync/push", lines, body.as_bytes());
    let pushed = Served::http1(actions, "Epoch one").await.ask_http1(&push).await;
    assert_eq!(pushed.status, 200);
}

// John's phone on a hyper socket through the valve, following his scope, then the marker whose `not-found` is unread.
async fn open_valved_phone(
    server: &Arc<ScriptEngine>,
    sockets: &Arc<LiveSockets>,
) -> (WebSocketStream<DuplexStream>, Arc<Mutex<Valve>>) {
    let valve = Arc::new(Mutex::new(Valve {
        written: Vec::new(),
        allowed: usize::MAX,
        waiting: None,
    }));
    let (near, far) = tokio::io::duplex(1_048_576);
    let stream = ValvedStream {
        stream: far,
        valve: Arc::clone(&valve),
    };

    let actions = LineActions::new(server, EpochMs::ZERO, john_doe(), Cuts::new());
    let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
    let router = Served::doors(actions, "Epoch one", &engine);
    let router = router.layer(Extension(Peer::new([192, 0, 2, 10].into())));
    let router = router.layer(Extension(Arc::clone(sockets)));
    let router = router.layer(Extension(ConnectionPlaces::new(1).take().unwrap()));
    let connection = hyper::server::conn::http1::Builder::new();
    let connection =
        connection.serve_connection(TokioIo::new(stream), TowerToHyperService::new(router));
    task::spawn(connection.with_upgrades());

    let mut request = "ws://localhost/v1/sync/live?schema=6".into_client_request().unwrap();
    request.headers_mut().insert("authorization", "Bearer John-Phone".parse().unwrap());
    let (mut phone, _switched) = tokio_tungstenite::client_async(request, near).await.unwrap();

    phone.send(Message::text(r#"{"op":"sub","scopes":["self/probe"]}"#)).await.unwrap();
    phone
        .send(Message::text(
            r#"{"op":"sub","scopes":["tree/b_ffffffff"]}"#,
        ))
        .await
        .unwrap();
    (phone, valve)
}

#[tokio::test]
async fn after_a_revocation_no_byte_of_a_text_begins_and_an_idle_socket_is_sent_its_close_behind_its_texts()
 {
    let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
        "accounts": {"A": {"name": "John Doe"}}}"#;
    let server = seeded(&Json::parse(state).unwrap()).await;

    let (mut phone, valve) = open_valved_phone(&server, &Arc::new(LiveSockets::new())).await;
    let followed = phone.next().await.unwrap().unwrap();

    let lines: &[(&str, &[u8])] = &[("Authorization", b"Bearer John-Tablet")];
    let tablet_actions = LineActions::new(&server, EpochMs::ZERO, john_doe(), Cuts::new());
    let mut tablet = Served::http1(tablet_actions, "Epoch one").await.open_live(lines).await;
    tablet.send(Message::text(r#"{"op":"sub","scopes":["self/probe"]}"#)).await.unwrap();
    tablet
        .send(Message::text(
            r#"{"op":"sub","scopes":["tree/b_ffffffff"]}"#,
        ))
        .await
        .unwrap();
    tablet.next().await.unwrap().unwrap();

    let before_the_text = {
        let mut valve = valve.lock().unwrap();
        valve.allowed = 10;
        valve.written.len()
    };
    push_card(&server, 1).await;
    while valve.lock().unwrap().written.len() < before_the_text + 10 {
        sleep(Duration::from_millis(10)).await;
    }

    for _ in 0..3 {
        phone.send(Message::Ping("John Doe".into())).await.unwrap();
    }
    sleep(Duration::from_millis(100)).await;

    server.hub().revoke(&SessionId::new("s_phone"));
    let revoked = valve.lock().unwrap().written.len();
    let waiting = {
        let mut valve = valve.lock().unwrap();
        valve.allowed = usize::MAX;
        valve.waiting.take()
    };
    waiting.into_iter().for_each(Waker::wake);

    let phone_ended = timeout(Duration::from_secs(1), phone.next()).await.unwrap();

    push_card(&server, 2).await;
    sleep(Duration::from_millis(100)).await;
    server.hub().revoke(&SessionId::new("s_tablet"));

    let mut heard = Vec::new();
    while let Some(Ok(message)) = timeout(Duration::from_secs(1), tablet.next()).await.unwrap() {
        heard.push(message);
    }

    assert_eq!(
        followed,
        Message::text(r#"{"as":"A","op":"not-found","scope":"tree/b_ffffffff"}"#)
    );

    let written = valve.lock().unwrap().written.clone();
    assert_eq!(written.len(), revoked);
    assert_eq!(revoked - before_the_text, 10);
    assert_eq!(written[before_the_text], 0x81);

    let reset = Error::Protocol(ProtocolError::ResetWithoutClosingHandshake);
    assert_eq!(
        phone_ended.unwrap().unwrap_err().to_string(),
        reset.to_string()
    );

    let heard: Vec<String> = heard
        .iter()
        .map(|message| match message {
            Message::Text(text) => {
                let frame = Json::parse(text.as_bytes()).unwrap();
                let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count);
                format!(
                    "{} {}",
                    frame.get("op").and_then(Json::as_str).unwrap(),
                    seq.unwrap()
                )
            }
            Message::Close(frame) => format!(
                "close {}",
                frame.as_ref().map(|frame| u16::from(frame.code)).unwrap()
            ),
            Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {
                unreachable!("a socket sends texts and its close")
            }
        })
        .collect();
    assert_eq!(heard, ["change 1", "change 2", "close 1008"]);
}

// The hub is held by each subscriber, which holds what its socket follows, and by nothing else that ends here.
#[tokio::test]
async fn a_closed_socket_follows_nothing_more_though_its_client_has_yet_to_answer_its_close() {
    let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
        "accounts": {"A": {"name": "John Doe"}}}"#;
    let server = seeded(&Json::parse(state).unwrap()).await;

    let lines: &[(&str, &[u8])] = &[("Authorization", b"Bearer John-Phone")];
    let actions = LineActions::new(&server, EpochMs::ZERO, john_doe(), Cuts::new());
    let mut phone = Served::http1(actions, "Epoch one").await.open_live(lines).await;
    let following = r#"{"op":"sub","scopes":["self/probe","tree/b_ffffffff"]}"#;
    phone.send(Message::text(following)).await.unwrap();
    phone.next().await.unwrap().unwrap();
    let held_open = Arc::strong_count(server.hub());

    server.hub().revoke(&SessionId::new("s_phone"));
    let closed = timeout(Duration::from_secs(1), phone.next()).await.unwrap().unwrap().unwrap();
    let held_closed = Arc::strong_count(server.hub());

    assert!(closed.is_close());
    assert_eq!(held_open - held_closed, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_byte_follows_a_revocation_from_another_thread_with_a_close_owed_or_a_stop_under_way() {
    let mut followed = Vec::new();
    for owed in [
        "pongs",
        "a close reply",
        "the stop's close",
        "pongs, a close reply and the stop's close",
    ] {
        for _ in 0..25 {
            let state = br#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
                "accounts": {"A": {"name": "John Doe"}}}"#;
            let server = seeded(&Json::parse(state).unwrap()).await;

            let sockets = Arc::new(LiveSockets::new());
            let (mut phone, valve) = open_valved_phone(&server, &sockets).await;
            phone.next().await.unwrap().unwrap();

            let before_the_text = {
                let mut valve = valve.lock().unwrap();
                valve.allowed = 10;
                valve.written.len()
            };
            push_card(&server, 1).await;
            while valve.lock().unwrap().written.len() < before_the_text + 10 {
                sleep(Duration::from_millis(1)).await;
            }

            if owed.contains("pongs") {
                for _ in 0..3 {
                    phone.send(Message::Ping("John Doe".into())).await.unwrap();
                }
            }
            if owed.contains("close reply") {
                phone.send(Message::Close(None)).await.unwrap();
            }
            if owed.contains("stop") {
                sockets.stop();
            }
            sleep(Duration::from_millis(20)).await;

            let hub = Arc::clone(server.hub());
            let revoked_valve = Arc::clone(&valve);
            let revoker = thread::spawn(move || {
                hub.revoke(&SessionId::new("s_phone"));
                revoked_valve.lock().unwrap().written.len()
            });
            let waiting = {
                let mut valve = valve.lock().unwrap();
                valve.allowed = usize::MAX;
                valve.waiting.take()
            };
            waiting.into_iter().for_each(Waker::wake);
            let revoked = revoker.join().unwrap();

            let drained = async { while let Some(Ok(_)) = phone.next().await {} };
            let _drained = timeout(Duration::from_secs(2), drained).await;
            sleep(Duration::from_millis(20)).await;

            // Only a socket whose text had left before the revocation is still sent its close.
            let written = valve.lock().unwrap().written.clone();
            let after_the_revocation = &written[revoked..];
            let its_text_had_left = revoked > before_the_text + 10;
            let its_idle_close =
                its_text_had_left && after_the_revocation == [0x88, 0x02, 0x03, 0xf0];
            if !after_the_revocation.is_empty() && !its_idle_close {
                followed.push((owed, after_the_revocation.to_vec()));
            }
        }
    }

    assert_eq!(followed, Vec::<(&str, Vec<u8>)>::new());
}
