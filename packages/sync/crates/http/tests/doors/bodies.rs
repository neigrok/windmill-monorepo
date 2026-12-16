use std::time::Duration;

use sync_core::limits::PUSH_MAX_BYTES;
use sync_http::connections::ConnectionLimits;
use tokio::io::AsyncWriteExt;

use crate::{Server, hello, post, push};

#[tokio::test]
async fn a_body_is_measured_as_it_comes_and_cut_a_byte_past_its_bound() {
    let server = Server::start(ConnectionLimits::new()).await;
    let longest = "x".repeat(PUSH_MAX_BYTES.get());
    let past = "x".repeat(2 * PUSH_MAX_BYTES.get());
    let chunked = "POST /v1/sync/push HTTP/1.1\r\nAuthorization: Bearer John-Doe\r\nSync-Schema: 6\r\n\
                   Host: localhost\r\nConnection: close\r\nCF-Connecting-IP: 192.0.2.10\r\n\
                   Transfer-Encoding: chunked\r\n\r\n";

    let answers = [
        server.ask(&push("John-Doe", &longest)).await,
        server.ask(&push("John-Doe", &past)).await,
        server
            .ask(&format!(
                "{chunked}4\r\nten \r\n6\r\nbytes!\r\n0\r\nSum: 10\r\n\r\n"
            ))
            .await,
        server.ask(&push("nobody", &longest)).await,
    ];

    let mut endless = server.connect().await;
    endless.send(chunked).await;
    let chunk = format!("10000\r\n{}\r\n", "x".repeat(65_536));
    let mut sent = 0;
    while endless.stream.write_all(chunk.as_bytes()).await.is_ok() {
        sent += 65_536;
    }

    assert_eq!(
        answers,
        [
            r#"200 {"received":2097152}"#,
            r#"200 {"received":2097153}"#,
            r#"200 {"received":10}"#,
            r#"401 {"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000}"#,
        ]
    );
    assert!(sent < 40_000_000, "{sent} bytes of one body were taken");
}

#[tokio::test]
async fn a_body_that_stalls_or_breaks_off_ends_its_connection_and_no_one_elses() {
    let limits = ConnectionLimits::new().with_exchange(Duration::from_millis(300));
    let server = Server::start(limits).await;

    let mut stalled = server.connect().await;
    stalled.send(&post("push", "John-Doe", 1_000, "[1, ")).await;
    let mut broken = server.connect().await;
    broken.send(&post("push", "Jane-Doe", 1_000, "[1, ")).await;
    broken.stream.shutdown().await.unwrap();

    let greeted = server.ask(&hello("")).await;
    let cut = stalled.read_answer().await;
    broken.read_answer().await;

    assert_eq!([&*greeted, &*cut], [r#"200 {"hello":1}"#, ""]);
    let mut lines = server.log.lines();
    lines.sort();
    assert_eq!(
        lines,
        [
            "INFO a sync request ended operation=hello outcome=ok status=200 addressed=true received=0 sent=11",
            "INFO a sync request ended operation=push outcome=broken-body status=503 addressed=true received=4 sent=81",
            "INFO a sync request ended operation=push outcome=unanswered addressed=true received=4 sent=0",
        ]
    );
}

#[tokio::test]
async fn a_head_is_read_to_its_bounds_and_past_either_answered_a_bare_431() {
    let server = Server::start(ConnectionLimits::new()).await;
    let cookies = |count: usize| "Cookie: theme=dark\r\n".repeat(count);
    let longest = |length: usize| {
        let shortest = hello("Cookie: \r\n").len();
        hello(&format!("Cookie: {}\r\n", "d".repeat(length - shortest)))
    };

    let answers = [
        server.ask(&hello(&cookies(1_020))).await,
        server.ask(&hello(&cookies(1_021))).await,
        server.ask(&longest(65_536)).await,
        server.ask(&longest(65_537)[..65_536]).await,
    ];

    assert_eq!(
        answers,
        [r#"200 {"hello":1}"#, "431 ", r#"200 {"hello":1}"#, "431 "]
    );
}
