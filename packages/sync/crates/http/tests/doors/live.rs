use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use sync_core::id::{AccountId, ProductName};
use sync_core::json::Json;
use sync_core::limits::{ENGINE_QUEUE, LIVE_FRAME_BYTES, LIVE_PING, LIVE_SILENCE};
use sync_core::number::Number;
use sync_core::seq::Seq;
use sync_http::connections::ConnectionLimits;
use sync_server::live::hub::LiveLimits;
use sync_server::ports::principal::SessionId;
use sync_server::ports::publisher::{Frame, Publisher};
use sync_server::ports::store::{Epoch, ScopeHead};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::{Server, elapse, hello, push, upgrade};

// The close code a socket ends with, past every text before it, or none when its connection ends without one.
async fn close_code(mut socket: WebSocketStream<TcpStream>) -> Option<u16> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Close(frame))) => return frame.map(|frame| u16::from(frame.code)),
            Some(Ok(_)) => {}
            Some(Err(_)) | None => return None,
        }
    }
}

fn normal() -> Option<CloseFrame> {
    Some(CloseFrame {
        code: CloseCode::Normal,
        reason: "".into(),
    })
}

#[tokio::test]
async fn an_upgrade_is_refused_by_an_answer_before_any_socket_opens_and_each_fault_is_logged_once()
{
    let server = Server::start(ConnectionLimits::new()).await;

    let refused = [
        server
            .ask(&upgrade(
                "Origin: https://elsewhere.example\r\nAuthorization: Bearer John-Doe\r\n",
            ))
            .await,
        server
            .ask(
                &upgrade("Authorization: Bearer John-Doe\r\n")
                    .replace("Upgrade: websocket\r\n", ""),
            )
            .await,
        server.ask(&upgrade("Authorization: Bearer nobody\r\n")).await,
        server.ask(&upgrade("Authorization: Bearer outage-at-open\r\n")).await,
        server.ask(&upgrade("Authorization: Bearer misread-at-open\r\n")).await,
    ];

    let lines = [
        ("Origin", "https://windmill.works"),
        ("Authorization", "Bearer John-Doe"),
    ];
    let mut opened = server.open_live("192.0.2.10", &lines).await;
    opened.send(Message::text(r#"{"op":"ping"}"#)).await.unwrap();
    let pong = opened.next().await.unwrap().unwrap();
    opened.close(None).await.unwrap();
    let ended = opened.next().await;

    assert_eq!(
        refused,
        [
            "403 ",
            "400 ",
            r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000}"#,
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
        ]
    );
    assert_eq!(pong, Message::text(r#"{"op":"pong"}"#));
    assert_eq!(ended.unwrap().unwrap(), Message::Close(None));
    assert_eq!(
        server.logged(9).await,
        [
            "INFO a sync request ended operation=live outcome=untrusted-origin status=403 addressed=true received=0 sent=0",
            "INFO a sync request ended operation=live outcome=not-an-upgrade status=400 addressed=true received=0 sent=0",
            "INFO a sync request ended operation=live outcome=unauthenticated status=401 addressed=true received=0 sent=75",
            "WARN a request has no answer operation=live fault=transient: the sessions did not resolve a token (sessions: John Doe's token went unread)",
            "INFO a sync request ended operation=live outcome=faulted status=503 addressed=true received=0 sent=81",
            "ERROR a request has no answer operation=live fault=fault: the sessions did not resolve a token (sessions: John Doe's token went unread)",
            "INFO a sync request ended operation=live outcome=faulted status=503 addressed=true received=0 sent=81",
            "INFO a sync request ended operation=live outcome=upgraded status=101 addressed=true received=0 sent=0",
            "INFO a live socket ended reason=departed sent=1 sent_bytes=13 received=1 ignored=0",
        ]
    );
}

#[tokio::test]
async fn a_client_past_its_8_sockets_and_anonymous_ones_past_their_share_are_refused_while_others_open()
 {
    let live = LiveLimits::new().with_sockets(40).with_client_sockets(8, 4);
    let server = Server::start_live(1, ConnectionLimits::new(), live).await;
    let john = [("Authorization", "Bearer John-Doe")];
    let jane = [("Authorization", "Bearer Jane-Doe")];

    let mut open = Vec::new();
    for _ in 0..8 {
        open.push(server.open_live("192.0.2.10", &john).await);
    }
    let ninth = server.ask(&upgrade("Authorization: Bearer John-Doe\r\n")).await;
    open.push(server.open_live("192.0.2.10", &jane).await);

    for network in 1..=4 {
        open.push(server.open_live(&format!("2001:db8:{network}::1"), &[]).await);
    }
    let fifth_anonymous = server.ask(&upgrade("").replace("192.0.2.10", "2001:db8:5::1")).await;
    open.push(server.open_live("2001:db8:5::1", &jane).await);

    assert_eq!(
        [ninth, fifth_anonymous],
        [
            r#"503 {"as":"John Doe","epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"503 {"as":null,"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
        ]
    );
    assert_eq!(server.hub.metrics().sockets(), 14);
}

#[tokio::test]
async fn a_connection_and_its_socket_have_one_place_which_is_free_again_once_both_are_gone() {
    let mut server = Server::start(ConnectionLimits::new().with_open(3)).await;
    let at_start = server.running();
    let john = [("Authorization", "Bearer John-Doe")];
    let mut free = vec![("at the start", server.free_places().await)];

    let socket = server.open_live("192.0.2.10", &john).await;
    free.push(("beside an open socket", server.free_places().await));

    let others = [
        server.open_live("192.0.2.10", &john).await,
        server.open_live("192.0.2.10", &john).await,
    ];
    let past_them = [
        server.ask(&hello("")).await,
        server.ask(&upgrade("Authorization: Bearer Jane-Doe\r\n")).await,
    ];
    drop((socket, others));
    server.settled(at_start).await;
    free.push(("after three sockets", server.free_places().await));

    let panicked = server.open_live("192.0.2.10", &[("Authorization", "Bearer Panic-Doe")]).await;
    close_code(panicked).await;
    server.settled(at_start).await;
    free.push(("after a socket that panicked", server.free_places().await));

    server.ask(&upgrade("Authorization: Bearer nobody\r\n")).await;
    server.settled(at_start).await;
    free.push(("after a refused upgrade", server.free_places().await));

    // Reset between its upgrade and the 101, which the server therefore cannot write, though the socket's task has begun.
    let mut late = server.connect().await;
    late.send(&upgrade("Authorization: Bearer Late-Doe\r\n")).await;
    server.began.recv().await.unwrap();
    late.stream.set_zero_linger().unwrap();
    drop(late);
    server.let_go.add_permits(1);
    server.settled(at_start).await;
    free.push(("after a switch that failed", server.free_places().await));

    assert_eq!(past_them, ["", ""]);
    assert_eq!(
        free,
        [
            ("at the start", 3),
            ("beside an open socket", 2),
            ("after three sockets", 3),
            ("after a socket that panicked", 3),
            ("after a refused upgrade", 3),
            ("after a switch that failed", 3),
        ]
    );
    let lines = server.log.lines();
    let ends = lines.iter().filter(|line| line.contains("a live socket ended reason="));
    let ends: Vec<&str> = ends.map(|line| line.split(" sent=").next().unwrap()).collect();
    assert_eq!(
        ends,
        [
            "INFO a live socket ended reason=departed",
            "INFO a live socket ended reason=departed",
            "INFO a live socket ended reason=departed",
            "INFO a live socket ended reason=panicked",
            "INFO a live socket ended reason=departed",
        ]
    );
}

#[tokio::test]
async fn a_full_engine_queue_leaves_upgrades_and_pongs_answered_at_once() {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut socket = server.open_live("192.0.2.10", &[("Authorization", "Bearer John-Doe")]).await;

    let mut running = server.connect().await;
    running.send(&push("Account-0", "wait")).await;
    server.began.recv().await.unwrap();
    let mut waiting = Vec::new();
    for client in 0..ENGINE_QUEUE {
        let mut connection = server.connect().await;
        connection.send(&push(&format!("Account-{}", 1 + client), "wait")).await;
        waiting.push(connection);
    }
    let full = loop {
        let asked = push("John-Doe", "[]");
        if let Ok(answer) = timeout(Duration::from_millis(100), server.ask(&asked)).await {
            break answer;
        }
    };

    let at_once = Duration::from_secs(1);
    let refused = timeout(
        at_once,
        server.ask(&upgrade("Authorization: Bearer nobody\r\n")),
    )
    .await;
    let jane = [("Authorization", "Bearer Jane-Doe")];
    let opened = timeout(at_once, server.open_live("192.0.2.20", &jane)).await;
    socket.send(Message::text(r#"{"op":"ping"}"#)).await.unwrap();
    let pong = timeout(at_once, socket.next()).await;
    server.let_go.add_permits(1 + ENGINE_QUEUE);

    assert_eq!(
        full,
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#
    );
    assert_eq!(
        refused.unwrap(),
        r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000}"#
    );
    assert!(opened.is_ok());
    assert_eq!(
        pong.unwrap().unwrap().unwrap(),
        Message::text(r#"{"op":"pong"}"#)
    );
}

#[tokio::test]
async fn a_stop_closes_a_socket_held_in_its_sub_with_1001_inside_the_stop() {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut held = server.open_live("192.0.2.10", &[("Authorization", "Bearer Held-Doe")]).await;
    server.began.recv().await.unwrap();
    held.send(Message::text(r#"{"op":"sub","scopes":["self/probe"]}"#)).await.unwrap();
    sleep(Duration::from_millis(100)).await;

    server.stop.cancel();
    let closed = timeout(Duration::from_secs(1), held.next()).await.unwrap();
    let unreplied = timeout(Duration::from_millis(200), held.get_mut().read(&mut [0; 1])).await;
    let replied = held.next().await;
    timeout(Duration::from_secs(1), server.served).await.unwrap().unwrap();

    let away = CloseFrame {
        code: CloseCode::Away,
        reason: "".into(),
    };
    assert_eq!(closed.unwrap().unwrap(), Message::Close(Some(away)));
    assert!(unreplied.is_err());
    assert!(replied.is_none());
    assert_eq!(*server.hub.metrics().closes(), [("stopping", 1)].into());
    assert_eq!(
        server.log.lines(),
        [
            "INFO a sync request ended operation=live outcome=upgraded status=101 addressed=true received=0 sent=0",
            "INFO a live socket ended reason=stopping code=1001 sent=0 sent_bytes=0 received=1 ignored=0",
            "INFO the doors stopped: what was under way has ended unanswered=0",
        ]
    );
}

#[tokio::test]
async fn hostile_clients_leave_no_socket_or_task_behind_and_each_is_closed_as_its_fault_says() {
    let server = Server::start(ConnectionLimits::new()).await;
    let at_start = server.running();
    let john = [("Authorization", "Bearer John-Doe")];
    let mut ended = Vec::new();

    let mut cut = server.connect().await;
    cut.send(&upgrade("Authorization: Bearer John-Doe\r\n")[..40]).await;
    drop(cut);
    ended.push(("cut in its upgrade", None, server.settled(at_start).await));

    drop(server.open_live("192.0.2.10", &john).await);
    ended.push(("gone once open", None, server.settled(at_start).await));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    socket.send(Message::text(r#"{"op":"sub","scopes":["self/probe"]}"#)).await.unwrap();
    drop(socket);
    ended.push(("gone in its sub", None, server.settled(at_start).await));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    socket.get_mut().write_all(&[0x81, 0xfe, 0x01]).await.unwrap();
    elapse(LIVE_SILENCE).await;
    let code = close_code(socket).await;
    ended.push((
        "half a frame, then nothing",
        code,
        server.settled(at_start).await,
    ));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    for _ in 0..10_000 {
        socket.feed(Message::Ping("John Doe".into())).await.unwrap();
    }
    socket.close(normal()).await.unwrap();
    let code = close_code(socket).await;
    ended.push(("pings without end", code, server.settled(at_start).await));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    socket.send(Message::text(r#"{"op":"sub","scopes":["self/probe"]}"#)).await.unwrap();
    socket
        .send(Message::text(
            r#"{"op":"sub","scopes":["tree/b_ffffffff"]}"#,
        ))
        .await
        .unwrap();
    socket.next().await.unwrap().unwrap();
    let john_doe = AccountId::new("John Doe").unwrap();
    let probe = ScopeHead::product(john_doe, ProductName::new("probe").unwrap());
    let mut seq = 1;
    while seq < 1_000_000 && server.hub.metrics().sockets() > 0 {
        let change = Frame::Change {
            head: probe.clone().with_seq(Seq::new(seq).unwrap()),
            epoch: Epoch::new("Epoch one").unwrap(),
            rows: None,
        };
        server.hub.publish(&[change]);
        seq += 1;
        task::yield_now().await;
    }
    drop(socket);
    ended.push((
        "never reads while its scope changes",
        None,
        server.settled(at_start).await,
    ));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    let trees: Vec<String> = (0..200).map(|tree| format!(r#""tree/b_{tree:08}""#)).collect();
    let sub = format!(r#"{{"op":"sub","scopes":[{}]}}"#, trees.join(","));
    let mut sent = 0;
    while sent < 100_000 && socket.feed(Message::text(sub.clone())).await.is_ok() {
        sent += 1;
    }
    drop(socket);
    ended.push((
        "subs again and again, never reading",
        None,
        server.settled(at_start).await,
    ));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    for _ in 0..10_000 {
        socket.feed(Message::text("John Doe's note")).await.unwrap();
    }
    socket.send(Message::binary(b"John Doe's note".to_vec())).await.unwrap();
    socket.close(normal()).await.unwrap();
    let code = close_code(socket).await;
    ended.push((
        "texts and a binary that are no frames",
        code,
        server.settled(at_start).await,
    ));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    let oversized = "1".repeat(LIVE_FRAME_BYTES.get() + 1);
    socket.send(Message::text(oversized)).await.unwrap();
    let code = close_code(socket).await;
    ended.push((
        "a text past the frame's bound",
        code,
        server.settled(at_start).await,
    ));

    let mut socket = server.open_live("192.0.2.10", &john).await;
    socket.get_mut().write_all(&[0x81, 0x81, 0, 0, 0, 0, 0xff]).await.unwrap();
    let code = close_code(socket).await;
    ended.push((
        "a text that is not UTF-8",
        code,
        server.settled(at_start).await,
    ));

    assert_eq!(
        ended,
        [
            ("cut in its upgrade", None, at_start),
            ("gone once open", None, at_start),
            ("gone in its sub", None, at_start),
            ("half a frame, then nothing", Some(1001), at_start),
            ("pings without end", Some(1000), at_start),
            ("never reads while its scope changes", None, at_start),
            ("subs again and again, never reading", None, at_start),
            (
                "texts and a binary that are no frames",
                Some(1000),
                at_start
            ),
            ("a text past the frame's bound", Some(1009), at_start),
            ("a text that is not UTF-8", Some(1007), at_start),
        ]
    );
    assert_eq!(
        *server.hub.metrics().closes(),
        [
            ("departed", 4),
            ("not-utf8", 1),
            ("silent", 1),
            ("slow-reader", 1),
            ("too-long", 1),
            ("too-many-requests", 1),
        ]
        .into()
    );
    let lines = server.log.lines();
    let ends = lines.iter().map(|line| line.split(" sent=").next().unwrap()).collect::<Vec<&str>>();
    let upgraded = "INFO a sync request ended operation=live outcome=upgraded status=101 addressed=true received=0";
    assert_eq!(
        ends,
        [
            upgraded,
            "INFO a live socket ended reason=departed",
            upgraded,
            "INFO a live socket ended reason=departed",
            upgraded,
            "INFO a live socket ended reason=silent code=1001",
            upgraded,
            "INFO a live socket ended reason=departed",
            upgraded,
            "INFO a live socket ended reason=slow-reader",
            upgraded,
            "INFO a live socket ended reason=too-many-requests",
            upgraded,
            "INFO a live socket's first message that is no frame is ignored error=the frame is not JSON: expected a value at byte 0",
            "INFO a live socket ended reason=departed",
            upgraded,
            "INFO a live socket ended reason=too-long code=1009",
            upgraded,
            "INFO a live socket ended reason=not-utf8 code=1007",
        ]
    );
}

#[tokio::test]
async fn a_socket_kept_alive_by_protocol_pings_alone_outlives_its_silence_and_goes_silent_once_they_stop()
 {
    let server = Server::start(ConnectionLimits::new()).await;
    let mut socket = server.open_live("192.0.2.10", &[("Authorization", "Bearer John-Doe")]).await;

    // A ping's pong comes back once the ping is read, so none is on its way while time passes.
    let mut ponged = Vec::new();
    for _ in 0..8 {
        elapse(LIVE_PING).await;
        socket.send(Message::Ping("John Doe".into())).await.unwrap();
        ponged.push(socket.next().await.unwrap().unwrap());
    }
    let pinged = server.running().0;
    elapse(LIVE_SILENCE).await;
    let code = close_code(socket).await;

    assert_eq!(ponged, vec![Message::Pong("John Doe".into()); 8]);
    assert_eq!(pinged, 1);
    assert_eq!(code, Some(1001));
    assert_eq!(*server.hub.metrics().closes(), [("silent", 1)].into());
}

#[tokio::test]
async fn a_panic_in_a_socket_ends_it_alone_and_gives_back_its_place_its_clients_count_and_its_task()
{
    let live = LiveLimits::new().with_client_sockets(1, 1);
    let server = Server::start_live(1, ConnectionLimits::new(), live).await;
    let mut john = server.open_live("192.0.2.10", &[("Authorization", "Bearer John-Doe")]).await;
    let at_start = server.running();

    let mut ended = Vec::new();
    for _ in 0..3 {
        let panic_doe = [("Authorization", "Bearer Panic-Doe")];
        let socket = server.open_live("192.0.2.10", &panic_doe).await;
        let code = close_code(socket).await;
        ended.push((code, server.settled(at_start).await));
    }

    john.send(Message::text(r#"{"op":"ping"}"#)).await.unwrap();
    let pong = john.next().await.unwrap().unwrap();

    assert_eq!(
        ended,
        [(None, at_start), (None, at_start), (None, at_start)]
    );
    assert_eq!(pong, Message::text(r#"{"op":"pong"}"#));
    assert_eq!(*server.hub.metrics().closes(), [("departed", 3)].into());

    let upgraded = "INFO a sync request ended operation=live outcome=upgraded status=101 addressed=true received=0 sent=0";
    let caught = "ERROR a live socket ended in a panic";
    let socket_ended =
        "INFO a live socket ended reason=panicked sent=0 sent_bytes=0 received=0 ignored=0";
    assert_eq!(
        server.log.lines(),
        [
            upgraded,
            upgraded,
            caught,
            socket_ended,
            upgraded,
            caught,
            socket_ended,
            upgraded,
            caught,
            socket_ended,
        ]
    );
}

#[tokio::test]
async fn a_revoked_socket_holds_its_connection_until_its_client_reads_its_texts_and_replies_to_its_1008()
 {
    let server = Server::start(ConnectionLimits::new()).await;
    let mut socket = server.open_live("192.0.2.10", &[("Authorization", "Bearer John-Doe")]).await;
    socket.send(Message::text(r#"{"op":"sub","scopes":["self/probe"]}"#)).await.unwrap();
    socket
        .send(Message::text(
            r#"{"op":"sub","scopes":["tree/b_ffffffff"]}"#,
        ))
        .await
        .unwrap();
    socket.next().await.unwrap().unwrap();

    let john_doe = AccountId::new("John Doe").unwrap();
    let probe = ScopeHead::product(john_doe, ProductName::new("probe").unwrap());
    let changes: Vec<Frame> = (1..=2)
        .map(|seq| Frame::Change {
            head: probe.clone().with_seq(Seq::new(seq).unwrap()),
            epoch: Epoch::new("Epoch one").unwrap(),
            rows: None,
        })
        .collect();
    server.hub.publish(&changes);
    sleep(Duration::from_millis(100)).await;

    server.hub.revoke(&SessionId::new("John-Doe"));
    for _ in 0..3 {
        socket.send(Message::text(r#"{"op":"ping"}"#)).await.unwrap();
    }

    let mut heard = Vec::new();
    for _ in 0..3 {
        let message = timeout(Duration::from_secs(1), socket.next()).await.unwrap();
        heard.push(match message.unwrap().unwrap() {
            Message::Text(text) => {
                let frame = Json::parse(text.as_bytes()).unwrap();
                let seq = frame.get("seq").and_then(Json::as_number).and_then(Number::safe_count);
                format!(
                    "{} {}",
                    frame.get("op").and_then(Json::as_str).unwrap(),
                    seq.unwrap()
                )
            }
            Message::Close(frame) => format!("close {}", u16::from(frame.unwrap().code)),
            Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {
                unreachable!("a socket sends texts and its close")
            }
        });
    }
    let unreplied = timeout(
        Duration::from_millis(200),
        socket.get_mut().read(&mut [0; 1]),
    )
    .await;
    let replied = timeout(Duration::from_secs(1), socket.next()).await.unwrap();

    assert_eq!(heard, ["change 1", "change 2", "close 1008"]);
    assert!(unreplied.is_err());
    assert!(replied.is_none());
    assert_eq!(
        *server.hub.metrics().closes(),
        [("session-revoked", 1)].into()
    );
}
