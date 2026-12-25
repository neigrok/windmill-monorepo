use std::net;
use std::thread;
use std::time::Duration;

use sync_core::limits::{ByteCount, PUSH_MAX_BYTES, REQUEST_TIMEOUT};
use sync_http::connections::ConnectionLimits;
use sync_server::live::hub::LiveLimits;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use crate::{Client, Server, elapse, hello, post, pull, push};

#[tokio::test]
async fn an_address_of_two_thousand_slow_refused_bodies_keeps_sixteen_and_no_one_else_waits() {
    let server = Server::start(ConnectionLimits::new()).await;
    let slow = post("push", "nobody", 1_000, "[");

    let mut attacks = JoinSet::new();
    let mut refused = 0;
    for attack in 1..=2_000 {
        let mut client = server.connect().await;
        let slow = slow.clone();
        attacks.spawn(async move {
            client.send(&slow).await;
            client.read_answer().await
        });

        while attack - refused > 100 {
            attacks.join_next().await.unwrap().unwrap();
            refused += 1;
        }
    }
    while timeout(Duration::from_millis(500), attacks.join_next()).await.is_ok() {
        refused += 1;
    }

    let other = hello("").replace("192.0.2.10", "192.0.2.20");
    let greeted = timeout(Duration::from_secs(1), server.ask(&other)).await;
    let served = server.ask(&push("John-Doe", "[]")).await;
    let neighbour = server.ask(&hello("")).await;

    assert_eq!((refused, attacks.len()), (1_984, 16));
    assert_eq!(greeted.as_deref(), Ok(r#"200 {"hello":1}"#));
    assert_eq!(served, r#"200 {"received":2}"#);
    assert_eq!(
        neighbour,
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#
    );
}

#[tokio::test]
async fn an_answer_past_the_clients_bound_is_served_to_a_client_that_holds_nothing_else() {
    let server = Server::start(ConnectionLimits::new()).await;

    let mut lengths = Vec::new();
    for length in ["71303157", "71303158"] {
        let mut client = server.connect().await;
        client.send(&pull("John-Doe", length)).await;
        lengths.push(client.read_length().await);
    }

    assert_eq!(lengths, [(200, 71_303_168), (200, 71_303_169)]);
}

// Doors of 72 MiB, the smallest deployed: the longest answer takes 68 of them.
#[tokio::test]
async fn a_second_phone_beside_the_longest_answer_is_told_to_ask_again_and_then_has_its_own_whole()
{
    let held = ByteCount::new(72 * 1024 * 1024);
    let limits = ConnectionLimits::new();
    let server = Server::start_holding(1, limits, LiveLimits::new(), held).await;
    let mut john = server.connect().await;
    john.send(&pull("John-Doe", "71303157")).await;
    john.stream.readable().await.unwrap();

    let mut one_page = server.connect().await;
    one_page.send(&pull("Jane-Doe", "1000000")).await;
    let one_page = one_page.read_length().await;
    let whole_log = pull("Jane-Doe", "6000000");
    let told = server.ask(&whole_log).await;

    let longest = john.read_length().await;
    let mut again = server.connect().await;
    again.send(&whole_log).await;
    let again = again.read_length().await;

    assert_eq!(
        told,
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#
    );
    assert_eq!(
        [one_page, longest, again],
        [(200, 1_000_011), (200, 71_303_168), (200, 6_000_011)]
    );
}

#[tokio::test]
async fn one_client_whose_answers_are_made_side_by_side_leaves_the_others_their_pulls_and_pushes() {
    let refused =
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#;

    for long in [
        pull("John-Doe", "wait, 50000000"),
        push("John-Doe", "wait, long"),
    ] {
        let mut server = Server::start_on(8, ConnectionLimits::new()).await;
        let mut unread = Vec::new();
        for _ in 0..4 {
            let mut client = server.connect().await;
            client.send(&long).await;
            server.began.recv().await.unwrap();
            unread.push(client);
        }
        server.let_go.add_permits(4);
        for client in &unread {
            client.stream.readable().await.unwrap();
        }

        let others = [
            server.ask(&pull("Jane-Doe", "5")).await,
            server.ask(&push("Jane-Doe", "[]")).await,
        ];
        assert_eq!(others, [r#"200 {"page":[11111]}"#, r#"200 {"received":2}"#]);

        let mut johns = Vec::new();
        for mut client in unread {
            johns.push(client.read_answer().await);
        }
        johns.sort_by_key(String::len);
        assert_eq!(&johns[..3], [refused; 3]);
        assert!(johns[3].starts_with(r#"200 {"page":[1"#));
    }
}

#[tokio::test]
async fn one_client_has_half_the_engines_turns_and_waits_for_them_in_its_order_without_a_place() {
    let mut server = Server::start_on(4, ConnectionLimits::new()).await;

    // Its two turns run side by side, so each is seen to begin before the next is sent.
    let mut johns = Vec::new();
    let mut began = Vec::new();
    for length in ["10", "20"] {
        let mut client = server.connect().await;
        client.send(&pull("John-Doe", &format!("wait, {length}"))).await;
        johns.push(client);
        began.push(server.began.recv().await.unwrap());
    }

    for length in ["30", "40", "50"] {
        let mut client = server.connect().await;
        client.send(&pull("John-Doe", &format!("wait, {length}"))).await;
        johns.push(client);
        sleep(Duration::from_millis(50)).await;
    }

    let jane = timeout(Duration::from_secs(5), server.ask(&push("Jane-Doe", "[]"))).await;
    assert_eq!(jane.as_deref(), Ok(r#"200 {"received":2}"#));

    // The request whose client left ends, and with it its wait, before any turn is given back.
    drop(johns.remove(2));
    let ended = server.logged(2).await;

    // Each turn given back goes to the next that still waits, so the one whose client left is passed over.
    for _ in 0..2 {
        server.let_go.add_permits(1);
        began.push(server.began.recv().await.unwrap());
    }

    assert_eq!(
        ended,
        [
            "INFO a sync request ended operation=push outcome=ok status=200 addressed=true received=2 sent=14",
            "INFO a sync request ended operation=pull outcome=unanswered addressed=true received=8 sent=0",
        ]
    );
    assert_eq!(
        began,
        [
            "Bearer John-Doe: wait, 10",
            "Bearer John-Doe: wait, 20",
            "Bearer John-Doe: wait, 40",
            "Bearer John-Doe: wait, 50",
        ]
    );
}

#[tokio::test]
async fn an_answer_no_one_takes_is_held_until_its_deadline_and_then_given_back() {
    let server = Server::start(ConnectionLimits::new()).await;
    let short = pull("John-Doe", "5");

    let mut unread = server.connect().await;
    unread.send(&pull("John-Doe", "71000000")).await;
    unread.stream.peek(&mut [0; 1]).await.unwrap();
    let meanwhile = server.ask(&short).await;
    let others = server.ask(&pull("Jane-Doe", "5")).await;

    elapse(REQUEST_TIMEOUT).await;
    let afterwards = server.ask(&short).await;

    assert_eq!(
        [&*meanwhile, &*others, &*afterwards],
        [
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"200 {"page":[11111]}"#,
            r#"200 {"page":[11111]}"#,
        ]
    );

    let (_, taken) = unread.read_length().await;
    let untaken = format!(
        "INFO a sync request ended operation=pull outcome=untaken status=200 addressed=true received=8 sent={taken}"
    );
    assert!(taken < 71_000_000);
    assert_eq!(
        server.log.lines(),
        [
            "WARN a client has no room for one more request operation=pull refusal=its client would hold 72048595 bytes of the 71303168 it may",
            "INFO a sync request ended operation=pull outcome=client-held status=503 addressed=true received=1 sent=81",
            "INFO a sync request ended operation=pull outcome=ok status=200 addressed=true received=1 sent=16",
            &untaken,
            "INFO a sync request ended operation=pull outcome=ok status=200 addressed=true received=1 sent=16",
        ]
    );
}

#[tokio::test]
async fn a_client_with_no_room_has_nothing_begun_and_no_body_kept() {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut unread = server.connect().await;
    unread.send(&pull("John-Doe", "71000000")).await;
    unread.stream.readable().await.unwrap();

    let push_that_waits = push("John-Doe", "wait");
    let pushed = timeout(Duration::from_secs(5), server.ask(&push_that_waits)).await.unwrap();
    let pull_that_waits = pull("John-Doe", "wait, 5");
    let pulled = timeout(Duration::from_secs(5), server.ask(&pull_that_waits)).await.unwrap();

    let mut running = server.connect().await;
    running.send(&push("Jane-Doe", "wait")).await;
    server.began.recv().await.unwrap();
    let john = push("John-Doe", &"x".repeat(400_000));
    let at_once = timeout(Duration::from_secs(5), server.ask(&john)).await.unwrap();

    let refused =
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#;
    assert_eq!([&*pushed, &*pulled, &*at_once], [refused; 3]);
    assert_eq!(
        server.log.lines(),
        [
            "WARN a client has no room for one more request operation=push refusal=its client would hold 72048595 bytes of the 71303168 it may",
            "INFO a sync request ended operation=push outcome=client-held status=503 addressed=true received=4 sent=81",
            "INFO a sync request ended operation=pull outcome=client-held status=503 addressed=true received=7 sent=81",
            "INFO a sync request ended operation=push outcome=client-held status=503 addressed=true received=400000 sent=81",
        ]
    );
}

#[tokio::test]
async fn bodies_that_wait_fill_the_doors_and_each_one_past_them_is_taken_in_and_answered() {
    let mut server = Server::start(ConnectionLimits::new()).await;
    let mut running = server.connect().await;
    running.send(&push("Jane-Doe", "wait")).await;
    server.began.recv().await.unwrap();

    // Each account sends from an address of its own, under whose share every refused body of it is taken in.
    let longest = "x".repeat(PUSH_MAX_BYTES.get());
    let mut answers = JoinSet::new();
    for client in 0..64 {
        let account = client / 16;
        let request = push(&format!("Account-{account}"), &longest);
        let address = format!("192.0.2.{}", 20 + account);
        let mut connection = server.connect().await;
        connection.send(&request.replacen("192.0.2.10", &address, 1)).await;
        answers.spawn(async move { connection.read_answer().await });
    }

    // Which bodies the server takes in first is its own choice, and those it holds wait on the engine for good.
    let mut refused = Vec::new();
    while let Ok(Some(answer)) = timeout(Duration::from_millis(500), answers.join_next()).await {
        refused.push(answer.unwrap());
    }
    refused.dedup();

    let mut lines = server.log.lines();
    lines.dedup();
    let told = lines.remove(0);
    let greeted = server.ask(&hello("")).await;

    let unavailable =
        r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#;
    assert_eq!(refused, [unavailable]);
    let (told, bound) = told.split_once("would hold").unwrap();
    let (_asked, bound) = bound.split_once(" of the ").unwrap();
    assert_eq!(
        (told, bound),
        (
            "ERROR the service has no room for one more request operation=push refusal=the doors ",
            "100000000 they may"
        )
    );
    assert_eq!(
        lines,
        [
            "INFO a sync request ended operation=push outcome=doors-held status=503 addressed=true received=2097152 sent=81",
        ]
    );
    assert_eq!(greeted, r#"200 {"hello":1}"#);
}

#[tokio::test]
async fn a_client_the_edge_names_no_address_for_takes_its_peers_share() {
    let server = Server::start(ConnectionLimits::new()).await;
    let slow = post("push", "nobody", 1_000, "[");
    let unnamed = slow.replace("CF-Connecting-IP: 192.0.2.10\r\n", "");
    let mut clients = Vec::new();
    for _ in 0..16 {
        let mut client = server.connect().await;
        client.send(&unnamed).await;
        clients.push(client);
    }
    sleep(Duration::from_millis(200)).await;

    let peer = server.ask(&hello("").replace("192.0.2.10", "127.0.0.1")).await;
    let named = server.ask(&hello("")).await;

    assert_eq!(
        [&*peer, &*named],
        [
            r#"503 {"epoch":"Epoch one","error":"unavailable","retryAfterMs":1000,"serverTime":1000}"#,
            r#"200 {"hello":1}"#,
        ]
    );
}

// A chunked hello body is drained once the answer is buffered, so the next request begins before that answer leaves.
#[tokio::test]
async fn a_second_exchange_begins_before_the_first_answer_has_left_and_puts_nothing_off() {
    let server = Server::start(ConnectionLimits::new()).await;
    let first = "GET /v1/sync/hello HTTP/1.1\r\nHost: localhost\r\nSync-Schema: 6\r\nX-Length: 30000000\r\n\
                 CF-Connecting-IP: 192.0.2.10\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n";

    let mut unread = server.connect().await;
    unread.send(first).await;
    unread.stream.peek(&mut [0; 1]).await.unwrap();

    // The second begins forty seconds into the first, whose own deadline, a minute in, still ends the connection.
    elapse(Duration::from_secs(40)).await;
    unread.send(&hello("")).await;
    elapse(Duration::from_secs(30)).await;

    // How much had left is not asked: a connection cut at its deadline may lose what was still on its way.
    let lines = server.log.lines();
    let ended: Vec<&str> = lines.iter().map(|line| line.split_once(" sent=").unwrap().0).collect();
    assert_eq!(
        ended,
        [
            "INFO a sync request ended operation=hello outcome=untaken status=200 addressed=true received=0"
        ]
    );
}

#[tokio::test]
async fn a_connection_past_the_bound_is_closed_at_once_and_an_idle_one_in_its_time() {
    let limits = ConnectionLimits::new().with_open(2).with_idle(Duration::from_millis(500));
    let server = Server::start(limits).await;

    let mut idle = server.connect().await;
    let mut headless = server.connect().await;
    headless.send("GET /v1/sync/hello HTTP/1.1\r\nHost: ").await;
    let mut past = server.connect().await;
    let closed = timeout(Duration::from_millis(250), past.read_answer()).await;
    let ended = [idle.read_answer().await, headless.read_answer().await];

    assert_eq!(closed.as_deref(), Ok(""));
    assert_eq!(ended, ["", ""]);
    assert_eq!(server.ask(&hello("")).await, r#"200 {"hello":1}"#);
}

#[tokio::test]
async fn a_connection_that_has_ended_is_never_counted_among_the_open_ones() {
    let server = Server::start(ConnectionLimits::new().with_open(1)).await;
    let request = hello("").replace("Connection: close\r\n", "");

    let mut client = server.connect().await;
    let mut answered = Vec::new();
    for _ in 0..30 {
        client.send(&request).await;
        answered.push(client.stream.read_u8().await.ok());

        // The server's thread is kept until one has ended and the next has come, so it learns of both at once.
        drop(client);
        let next = net::TcpStream::connect(server.address).unwrap();
        thread::sleep(Duration::from_millis(5));
        next.set_nonblocking(true).unwrap();
        client = Client {
            stream: TcpStream::from_std(next).unwrap(),
        };
    }

    assert_eq!(answered, [Some(b'H'); 30]);
}
