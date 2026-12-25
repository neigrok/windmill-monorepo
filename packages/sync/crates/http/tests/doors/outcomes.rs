use std::time::Duration;

use sync_core::limits::ENGINE_QUEUE;
use sync_http::connections::ConnectionLimits;
use tokio::time::{sleep, timeout};

use crate::{Server, hello, post, pull, push};

#[tokio::test]
async fn each_request_is_answered_and_leaves_one_line_that_names_no_one() {
    let server = Server::start(ConnectionLimits::new()).await;

    let answers = [
        server.ask(&hello("")).await,
        server.ask(&push("John-Doe", "[1, 2, 3]")).await,
        server.ask(&pull("John-Doe", "5")).await,
        server.ask(&push("nobody", "John Doe's draft")).await,
        server.ask(&push("John-Doe", "fault")).await,
        server.ask(&push("John-Doe", "panic")).await,
        server.ask(&push("outage", "")).await,
        server.ask(&push("misread", "")).await,
        server.ask(&hello("").replace("CF-Connecting-IP: 192.0.2.10\r\n", "")).await,
    ];

    let unavailable =
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#;
    assert_eq!(
        answers,
        [
            r#"200 {"hello":1}"#,
            r#"200 {"received":9}"#,
            r#"200 {"page":[11111]}"#,
            r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000}"#,
            unavailable,
            unavailable,
            unavailable,
            unavailable,
            r#"200 {"hello":1}"#,
        ]
    );
    assert_eq!(
        server.log.lines(),
        [
            "INFO a sync request ended operation=hello outcome=ok status=200 addressed=true received=0 sent=11",
            "INFO a sync request ended operation=push outcome=ok status=200 addressed=true received=9 sent=14",
            "INFO a sync request ended operation=pull outcome=ok status=200 addressed=true received=1 sent=16",
            "INFO a sync request ended operation=push outcome=unauthenticated status=401 addressed=true received=16 sent=75",
            "WARN a request has no answer operation=push fault=the store failed the request: transient lock timeout (memory: John Doe's row is locked)",
            "INFO a sync request ended operation=push outcome=faulted status=503 addressed=true received=5 sent=81",
            "ERROR a request has no answer operation=push fault=the request ended in a panic",
            "INFO a sync request ended operation=push outcome=panicked status=503 addressed=true received=5 sent=81",
            "WARN a request has no answer operation=push fault=transient: the sessions did not resolve a token (sessions: John Doe's token went unread)",
            "INFO a sync request ended operation=push outcome=faulted status=503 addressed=true received=0 sent=81",
            "ERROR a request has no answer operation=push fault=fault: the sessions did not resolve a token (sessions: John Doe's token went unread)",
            "INFO a sync request ended operation=push outcome=faulted status=503 addressed=true received=0 sent=81",
            "INFO a sync request ended operation=hello outcome=ok status=200 addressed=false received=0 sent=11",
        ]
    );
}

#[tokio::test]
async fn a_full_queue_refuses_at_once_while_hello_is_answered_and_a_client_that_leaves_frees_its_place()
 {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut running = server.connect().await;
    running.send(&push("Account-0", "wait")).await;
    assert_eq!(
        server.began.recv().await.as_deref(),
        Some("Bearer Account-0: wait")
    );

    let mut waiting = Vec::new();
    for client in 0..ENGINE_QUEUE {
        let mut connection = server.connect().await;
        let token = format!("Account-{}", 1 + client);
        connection.send(&push(&token, "wait")).await;
        waiting.push(connection);
    }
    let full = loop {
        let asked = push("John-Doe", "[]");
        if let Ok(answer) = timeout(Duration::from_millis(100), server.ask(&asked)).await {
            break answer;
        }
    };
    let greeted = server.ask(&hello("")).await;
    let lines = server.log.lines();

    waiting.pop();
    sleep(Duration::from_millis(100)).await;
    let mut next = server.connect().await;
    next.send(&push("John-Doe", "[]")).await;
    sleep(Duration::from_millis(100)).await;
    server.let_go.add_permits(1 + ENGINE_QUEUE);

    assert_eq!(
        [&*full, &*greeted],
        [
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"200 {"hello":1}"#,
        ]
    );
    let told: Vec<&String> = lines.iter().filter(|line| line.starts_with("ERROR")).collect();
    assert_eq!(
        told,
        [
            "ERROR the service has no room for one more request operation=push refusal=256 already wait for the engine's threads"
        ]
    );
    assert_eq!(running.read_answer().await, r#"200 {"waited":1}"#);
    assert_eq!(next.read_answer().await, r#"200 {"received":2}"#);
}

#[tokio::test]
async fn a_fault_is_logged_once_where_it_happens_whoever_still_waits() {
    let limits = ConnectionLimits::new().with_exchange(Duration::from_secs(2));
    let mut server = Server::start(limits).await;

    let mut left = server.connect().await;
    left.send(&push("John-Doe", "wait, panic")).await;
    server.began.recv().await.unwrap();
    drop(left);
    server.logged(1).await;
    server.let_go.add_permits(1);
    server.logged(2).await;

    let mut stalled = server.connect().await;
    stalled.send(&post("push", "misread", 1_000, "[1, ")).await;
    server.logged(3).await;
    assert_eq!(stalled.read_answer().await, "");

    assert_eq!(
        server.log.lines(),
        [
            "INFO a sync request ended operation=push outcome=unanswered addressed=true received=11 sent=0",
            "ERROR a request has no answer operation=push fault=the request ended in a panic",
            "ERROR a request has no answer operation=push fault=fault: the sessions did not resolve a token (sessions: John Doe's token went unread)",
            "INFO a sync request ended operation=push outcome=faulted addressed=true received=4 sent=0",
        ]
    );
}

#[tokio::test]
async fn a_request_for_no_door_is_refused_bare_and_leaves_no_line() {
    let server = Server::start(ConnectionLimits::new()).await;

    let mut refused = Vec::new();
    for method in ["HEAD", "PUT", "POST"] {
        let mut client = server.connect().await;
        client.send(&hello("").replace("GET", method)).await;
        refused.push(client.read_allowed().await);
    }

    let answers = [
        server.ask(&hello("").replace("/hello", "/goodbye")).await,
        server.ask(&hello("Bad Name: x\r\n")).await,
    ];

    assert_eq!(refused, ["405 GET", "405 GET", "405 GET"]);
    assert_eq!(answers, ["404 ", "400 "]);
    assert_eq!(server.log.lines(), [""; 0]);
}
