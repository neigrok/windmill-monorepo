use std::time::Duration;

use sync_http::connections::ConnectionLimits;
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

use crate::{Server, hello, post, push};

#[tokio::test]
async fn a_stop_closes_what_is_idle_refuses_what_waits_and_answers_what_runs() {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut idle = server.connect().await;
    idle.send(&hello("").replace("Connection: close\r\n", "")).await;
    idle.stream.readable().await.unwrap();

    let mut running = server.connect().await;
    running.send(&push("John-Doe", "wait")).await;
    server.began.recv().await.unwrap();
    let mut waiting = server.connect().await;
    waiting.send(&push("Jane-Doe", "wait")).await;
    let mut behind = server.connect().await;
    behind.send(&push("John-Doe", "wait")).await;
    sleep(Duration::from_millis(100)).await;

    server.stop.cancel();
    let closed = timeout(Duration::from_secs(1), idle.read_answer()).await.unwrap();
    let refused = [waiting.read_answer().await, behind.read_answer().await];
    sleep(Duration::from_millis(100)).await;
    server.let_go.add_permits(1);
    let answered = running.read_answer().await;
    timeout(Duration::from_secs(1), server.served).await.unwrap().unwrap();

    assert_eq!(
        [&*closed, &*refused[0], &*refused[1], &*answered],
        [
            r#"200 {"hello":1}"#,
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"200 {"waited":1}"#,
        ]
    );
    assert_eq!(
        server.log.lines(),
        [
            "INFO a sync request ended operation=hello outcome=ok status=200 addressed=true received=0 sent=11",
            "INFO a sync request ended operation=push outcome=stopping status=503 addressed=true received=4 sent=81",
            "INFO a sync request ended operation=push outcome=stopping status=503 addressed=true received=4 sent=81",
            "INFO a sync request ended operation=push outcome=ok status=200 addressed=true received=4 sent=12",
            "INFO the doors stopped: what was under way has ended unanswered=0",
        ]
    );
}

#[tokio::test]
async fn a_stop_cuts_what_outlasts_it_a_socket_whose_client_never_answers_its_close_among_it() {
    let limits = ConnectionLimits::new().with_stop(Duration::from_millis(200));
    let mut server = Server::start(limits).await;
    let mut endless = server.connect().await;
    endless.send(&push("John-Doe", "wait")).await;
    server.began.recv().await.unwrap();
    let deaf = server.open_live("192.0.2.10", &[("Authorization", "Bearer Jane-Doe")]).await;

    server.stop.cancel();
    let served = timeout(Duration::from_secs(2), server.served).await;

    assert!(served.is_ok());
    assert_eq!(endless.read_answer().await, "");
    drop(deaf);
    assert_eq!(
        server.log.lines(),
        [
            "INFO a sync request ended operation=live outcome=upgraded status=101 addressed=true received=0 sent=0",
            "INFO a sync request ended operation=push outcome=unanswered addressed=true received=4 sent=0",
            "INFO a live socket ended reason=cut sent=0 sent_bytes=0 received=0 ignored=0",
            "WARN the doors stopped: what was under way is cut connections=1 sockets=1 running=1",
        ]
    );
}

#[tokio::test]
async fn a_stop_takes_no_connection_and_waits_for_work_whose_client_left_but_for_no_body() {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut left_before = server.connect().await;
    left_before.send(&push("John-Doe", "wait")).await;
    server.began.recv().await.unwrap();
    drop(left_before);
    server.logged(1).await;
    server.let_go.add_permits(1);

    let mut left = server.connect().await;
    left.send(&push("John-Doe", "wait")).await;
    server.began.recv().await.unwrap();
    drop(left);
    server.logged(2).await;

    let mut stalled = server.connect().await;
    stalled.send(&post("push", "Jane-Doe", 1_000, "[1, ")).await;
    let mut refused = server.connect().await;
    refused.send(&post("push", "nobody", 1_000, "[1, ")).await;
    sleep(Duration::from_millis(200)).await;

    server.stop.cancel();
    let answers = [&mut stalled, &mut refused].map(|client| client.read_answer());
    let [stalled, refused] = answers;
    let stalled = timeout(Duration::from_secs(2), stalled).await.unwrap();
    let refused = timeout(Duration::from_secs(2), refused).await.unwrap();
    let connected = TcpStream::connect(server.address).await.is_ok();
    assert_eq!((connected, server.served.is_finished()), (false, false));

    server.let_go.add_permits(1);
    timeout(Duration::from_secs(2), server.served).await.unwrap().unwrap();

    assert_eq!(
        [&*stalled, &*refused],
        [
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000}"#,
        ]
    );
    let lines = server.log.lines();
    assert_eq!(
        lines.last().unwrap(),
        "INFO the doors stopped: what was under way has ended unanswered=1"
    );
}
