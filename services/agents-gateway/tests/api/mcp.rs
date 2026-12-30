use std::convert::Infallible;
use std::time::Duration;

use agents_gateway::waits::Waits;
use axum::body::{Body, Bytes};
use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, LOCATION, RETRY_AFTER};
use axum::http::{HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use http_body_util::StreamBody;
use hyper::body::Frame;
use serde_json::{Value, json};
use service_process::telemetry::CapturedLines;
use tokio::net::TcpListener;
use tokio::time::{Instant, sleep, timeout};

use crate::support::{BreakingService, ProductService, ServedGateway, garden, orchard, told};

#[tokio::test]
async fn an_agent_connects_once_and_is_told_of_every_product() {
    let garden = ProductService::start(garden).await;
    let orchard = ProductService::start(orchard).await;
    let gateway = ServedGateway::start(garden.address(), orchard.address(), Waits::new()).await;

    let initialize = json!({
        "jsonrpc": "2.0", "id": "first", "method": "initialize",
        "params": {"protocolVersion": "2025-03-26", "capabilities": {}},
    });
    let introduced = gateway.answer(&initialize).await;
    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let taken = gateway.message(&initialized).send().await.unwrap();
    let tools = gateway.answer(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await;
    let documents =
        gateway.answer(&json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"})).await;
    let templates = json!({"jsonrpc": "2.0", "id": 4, "method": "resources/templates/list"});
    let templates = gateway.answer(&templates).await;
    let alive = gateway.answer(&json!({"jsonrpc": "2.0", "id": 5, "method": "ping"})).await;

    assert_eq!(
        introduced,
        json!({"jsonrpc": "2.0", "id": "first", "result": {
            "capabilities": {
                "resources": {"listChanged": false, "subscribe": false},
                "tools": {"listChanged": false},
            },
            "instructions": "Windmill is one account for self-growth products, and each tool's name opens with the \
                             product it belongs to.\n\nGarden: water at dusk.\n\nOrchard: pick in the morning.",
            "protocolVersion": "2025-03-26",
            "serverInfo": {"name": "windmill", "version": "1.0.0"},
        }})
    );
    assert_eq!(taken.status(), StatusCode::ACCEPTED);
    assert_eq!(
        tools,
        json!({"jsonrpc": "2.0", "id": 2, "result": {
            "tools": [{"name": "garden_dig"}, {"name": "orchard_pick"}],
        }})
    );
    assert_eq!(
        documents,
        json!({"jsonrpc": "2.0", "id": 3, "result": {
            "resources": [{"uri": "windmill://garden/almanac"}],
        }})
    );
    assert_eq!(
        templates,
        json!({"jsonrpc": "2.0", "id": 4, "result": {"resourceTemplates": []}})
    );
    assert_eq!(alive, json!({"jsonrpc": "2.0", "id": 5, "result": {}}));

    let asked = ["initialize", "tools/list", "resources/list"].map(|method| {
        let question = json!({"id": 1, "jsonrpc": "2.0", "method": method});
        ("Bearer john-doe-key".to_owned(), question.to_string())
    });
    assert_eq!([garden.heard(), orchard.heard()], [asked.clone(), asked]);
}

#[tokio::test]
async fn a_call_goes_to_its_product_as_it_came_and_the_answer_comes_back_as_it_was() {
    fn busy(message: &Value) -> Response {
        if message["params"]["name"] == "garden_move" {
            return (StatusCode::TEMPORARY_REDIRECT, [(LOCATION, "/mcp")]).into_response();
        }

        let told = "Garden is full.\u{a0}Wait.";
        let headers = [(CONTENT_TYPE, "text/plain"), (RETRY_AFTER, "7")];
        (StatusCode::SERVICE_UNAVAILABLE, headers, told).into_response()
    }
    let garden = ProductService::start(busy).await;
    let orchard = ProductService::start(orchard).await;
    let gateway = ServedGateway::start(garden.address(), orchard.address(), Waits::new()).await;

    let call = r#" {"id": 1.0, "method": "tools/call", "params": {"name": "garden_dig", "arguments": {"bed": "Ros\u00e9s"}}}"#;
    let dug = gateway.message(&Value::Null).body(call).send().await.unwrap();
    let status = dug.status();
    let headers =
        [CONTENT_TYPE, RETRY_AFTER, CONTENT_LENGTH].map(|name| dug.headers()[name].clone());
    let told = dug.text().await.unwrap();
    let read =
        json!({"id": 2, "method": "resources/read", "params": {"uri": "windmill://orchard/map"}});
    let read_back = gateway.answer(&read).await;
    let moved = json!({"id": 5, "method": "tools/call", "params": {"name": "garden_move"}});
    let sent_elsewhere = gateway.message(&moved).send().await.unwrap().status();

    let strange_tool = json!({"id": 3, "method": "tools/call", "params": {"name": "field_sow"}});
    let strange_document =
        json!({"id": 4, "method": "resources/read", "params": {"uri": "windmill://field"}});
    let strange = [
        gateway.answer(&strange_tool).await,
        gateway.answer(&strange_document).await,
    ];

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(headers, ["text/plain", "7", "22"]);
    assert_eq!(told, "Garden is full.\u{a0}Wait.");
    assert_eq!(
        read_back,
        json!({"id": 2, "jsonrpc": "2.0", "result": {"orchard": "resources/read"}})
    );
    assert_eq!(
        strange,
        [
            json!({"id": 3, "jsonrpc": "2.0", "result": {
                "content": [{
                    "type": "text",
                    "text": "field_sow: no such tool on this server \u{2014} call tools/list for the whole surface.",
                }],
                "isError": true,
            }}),
            json!({"id": 4, "jsonrpc": "2.0", "error": {
                "code": -32002,
                "message": "no such resource: \"windmill://field\" \u{2014} call resources/list",
            }}),
        ]
    );

    let bearer = "Bearer john-doe-key".to_owned();
    assert_eq!(sent_elsewhere, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(
        garden.heard(),
        [
            (bearer.clone(), call.to_owned()),
            (bearer.clone(), moved.to_string()),
        ]
    );
    assert_eq!(orchard.heard(), [(bearer, read.to_string())]);
}

#[tokio::test]
async fn a_service_that_restarts_or_is_busy_is_waited_for_and_its_call_is_sent_once() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let garden = ProductService::start_on(listener, 2, garden);
    let restarting = ProductService::no_one();
    let restarts_at = restarting.local_addr().unwrap();
    let gateway = ServedGateway::start(garden.address(), restarts_at, Waits::new()).await;

    let list = json!({"id": 1, "method": "tools/list"});
    let call = json!({"id": 2, "method": "tools/call", "params": {"name": "orchard_pick"}});
    let (tools, picked, orchard) =
        tokio::join!(gateway.answer(&list), gateway.answer(&call), async {
            sleep(Duration::from_millis(600)).await;
            ProductService::start_on(restarting.listen(1_024).unwrap(), 0, orchard)
        });

    assert_eq!(
        tools,
        json!({"id": 1, "jsonrpc": "2.0", "result": {
            "tools": [{"name": "garden_dig"}, {"name": "orchard_pick"}],
        }})
    );
    assert_eq!(
        picked,
        json!({"id": 2, "jsonrpc": "2.0", "result": {"orchard": "tools/call"}})
    );
    let calls: Vec<String> = orchard
        .heard()
        .into_iter()
        .map(|(_, body)| body)
        .filter(|body| body.contains("tools/call"))
        .collect();
    assert_eq!(calls, [call.to_string()]);
    assert_eq!(garden.heard().len(), 3);
}

#[tokio::test]
async fn a_service_that_stays_down_leaves_the_other_and_a_lost_answer_is_not_asked_for_again() {
    let garden_service = ProductService::start(garden).await;
    let kept = ProductService::no_one();
    let nobody = kept.local_addr().unwrap();
    let reach = Duration::from_secs(1);
    let waits = Waits::new().with_introduction(Duration::from_millis(100)).with_reach(reach);
    let gateway = ServedGateway::start(garden_service.address(), nobody, waits).await;

    let began = Instant::now();
    let introduced = gateway.answer(&json!({"id": 1, "method": "initialize"})).await;
    let introduced_in = began.elapsed();
    let began = Instant::now();
    let tools = gateway.answer(&json!({"id": 2, "method": "tools/list"})).await;
    let listed_in = began.elapsed();
    let call = json!({"id": 3, "method": "tools/call", "params": {"name": "orchard_pick"}});
    let not_reached = gateway.answer(&call).await;
    let read =
        json!({"id": 5, "method": "resources/read", "params": {"uri": "windmill://orchard/map"}});
    let unread = gateway.answer(&read).await;

    let breaking = BreakingService::start("", Duration::ZERO).await;
    let gateway = ServedGateway::start(nobody, breaking.address(), waits).await;
    let lost = gateway.answer(&call).await;
    let calls_sent = breaking.taken();
    let none = gateway.message(&json!({"id": 4, "method": "tools/list"})).send().await.unwrap();
    let none_status = none.status();
    let again = none.headers()[RETRY_AFTER].clone();
    let none: Value = none.json().await.unwrap();

    assert_eq!(
        introduced["result"]["instructions"],
        "Windmill is one account for self-growth products, and each tool's name opens with the product it belongs \
         to.\n\nGarden: water at dusk.\n\nOrchard did not answer as you connected, so its tools may be missing. To \
         have them, ask the person to reconnect Windmill."
    );
    assert_eq!(tools["result"], json!({"tools": [{"name": "garden_dig"}]}));
    assert!(
        introduced_in < reach && listed_in >= reach,
        "a client is introduced in {introduced_in:?} and told of the tools in {listed_in:?}"
    );
    let refused = [not_reached, lost].map(|answer| answer["result"]["content"][0]["text"].clone());
    assert_eq!(
        refused,
        [
            "orchard_pick: Orchard could not be reached, so this call did not begin and wrote nothing. Send the \
             same call again.",
            "orchard_pick: Orchard's answer was lost, so this call may have run. Read the affected records before \
             you send it again.",
        ]
    );
    assert_eq!(calls_sent, 1);
    assert_eq!(
        unread["error"],
        json!({"code": -32001, "message": "Orchard gave no answer. Send the same request again."})
    );
    assert_eq!(none_status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(again, "1");
    assert_eq!(
        none,
        json!({"id": null, "jsonrpc": "2.0", "error": {
            "code": -32001,
            "message": "none of Windmill's products answers just now; retry shortly",
        }})
    );
}

#[tokio::test]
async fn a_list_too_long_to_read_is_asked_for_once_left_out_and_reported() {
    fn long_garden(message: &Value) -> Response {
        let garden_dig = json!({"name": "garden_dig", "description": "x".repeat(300_000)});
        json!({"id": message["id"], "result": {"tools": [garden_dig]}}).to_string().into_response()
    }
    let captured = CapturedLines::new();
    let _installed = captured.install();
    let garden = ProductService::start(long_garden).await;
    let orchard = ProductService::start(orchard).await;
    let gateway = ServedGateway::start(garden.address(), orchard.address(), Waits::new()).await;

    let list = json!({"id": 1, "method": "tools/list"});
    let listed = gateway.message(&list).header("cf-connecting-ip", "192.0.2.10").send().await;
    let listed: Value = listed.unwrap().json().await.unwrap();

    assert_eq!(
        listed["result"],
        json!({"tools": [{"name": "orchard_pick"}]})
    );
    assert_eq!(garden.heard().len(), 1);
    assert_eq!(
        told(&captured),
        [
            json!({
                "level": "ERROR",
                "message": "a service has no answer for the gateway",
                "operation": "gateway.mcp.relay",
                "method": "tools/list",
                "product": "garden",
                "outcome": "unreadable",
            }),
            json!({
                "level": "INFO",
                "message": "a message is answered at the gateway",
                "operation": "gateway.mcp",
                "method": "tools/list",
                "outcome": "ok",
            }),
        ]
    );
}

#[tokio::test]
async fn a_message_the_protocol_does_not_let_through_reaches_no_service() {
    let garden = ProductService::start(garden).await;
    let orchard = ProductService::start(orchard).await;
    let gateway = ServedGateway::start(garden.address(), orchard.address(), Waits::new()).await;
    let version = HeaderName::from_static("mcp-protocol-version");
    let list = json!({"id": 1, "method": "tools/list"});

    let sent = [
        gateway.message(&list).header(version, "2023-01-01"),
        gateway.message(&json!([list])),
        gateway.message(&json!({"id": 1, "method": "x".repeat(1_048_576)})),
        gateway.message(&json!({"id": 1, "method": "garden/dig"})),
        gateway.message(&list).header(AUTHORIZATION, "Bearer john-doe-key"),
        gateway.message(&json!({"id": null, "method": "tools/list"})),
        gateway.message(&json!({"id": "7".repeat(1_023), "method": "ping"})),
    ];
    let mut refused = Vec::new();
    for request in sent {
        let answer = request.send().await.unwrap();
        let status = answer.status().as_u16();
        let body: Value = answer.json().await.unwrap();
        refused.push((
            status,
            body["error"]["message"].as_str().unwrap().to_owned(),
        ));
    }

    let expected = [
        (
            400,
            "MCP-Protocol-Version \"2023-01-01\" is not one this server speaks: 2025-06-18, 2025-03-26, 2024-11-05",
        ),
        (400, "batches are not supported: send one message a request"),
        (
            413,
            "a message is at most 1048576 bytes, and this one is longer: send the work in several calls, a long \
             import a part at a time",
        ),
        (200, "unknown method: garden/dig"),
        (
            401,
            "the Authorization header must be sent once, as \"Bearer <token>\"",
        ),
        (
            200,
            "invalid request: \"id\" must be a string or a number, at most 1024 bytes long; only a notification has none",
        ),
        (
            200,
            "invalid request: \"id\" must be a string or a number, at most 1024 bytes long; only a notification has none",
        ),
    ]
    .map(|(status, message)| (status, message.to_owned()));
    assert_eq!(refused, expected);

    let long_head = gateway.message(&list).header("x-plan", "x".repeat(40_000)).send().await;
    assert_eq!(
        long_head.unwrap().status(),
        StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE
    );
    assert_eq!([garden.heard(), orchard.heard()], [vec![], vec![]]);
}

#[tokio::test]
async fn an_address_has_fifty_small_calls_at_once_and_a_quarter_of_the_room_until_its_answers_are_read()
 {
    fn endless(_message: &Value) -> Response {
        let seeds = Bytes::from("seed ".repeat(2_000));
        Body::from_stream(stream::repeat(Ok::<_, Infallible>(seeds))).into_response()
    }
    let garden = ProductService::start(endless).await;
    let kept = ProductService::no_one();
    let nobody = kept.local_addr().unwrap();
    let gateway = ServedGateway::start(garden.address(), nobody, Waits::new()).await;
    let call = |address: &str, note: &str| {
        let params = json!({"name": "garden_dig", "arguments": {"note": note}});
        let call = json!({"id": 1, "method": "tools/call", "params": params});
        gateway.message(&call).header("cf-connecting-ip", address).send()
    };

    let small = futures_util::future::join_all((0..50).map(|_| call("192.0.2.10", "Roses"))).await;
    let small = small.iter().map(|answer| answer.as_ref().unwrap().status().as_u16());
    let small: Vec<u16> = small.collect();

    let long_note = "x".repeat(1_000_000);
    let mut unread = Vec::new();
    for _ in 0..28 {
        unread.push(call("192.0.2.20", &long_note).await.unwrap());
    }
    let past = call("192.0.2.20", &long_note).await.unwrap();
    let anothers = call("192.0.2.30", &long_note).await.unwrap().status();
    let taken: Vec<u16> = unread.iter().map(|answer| answer.status().as_u16()).collect();
    let past_status = past.status();
    let again = past.headers()[RETRY_AFTER].clone();
    let past: Value = past.json().await.unwrap();

    drop(unread);
    let served_again = async {
        while call("192.0.2.20", &long_note).await.unwrap().status() != StatusCode::OK {
            sleep(Duration::from_millis(100)).await;
        }
    };
    timeout(Duration::from_secs(10), served_again).await.unwrap();

    assert_eq!(small, [200; 50]);
    assert_eq!(taken, [200; 28]);
    assert_eq!(
        (past_status, again.to_str().unwrap()),
        (StatusCode::SERVICE_UNAVAILABLE, "1")
    );
    assert_eq!(
        past["error"]["message"],
        "the server has no room for this request just now; retry shortly"
    );
    assert_eq!(anothers, StatusCode::OK);
}

#[tokio::test]
async fn an_answer_lost_before_its_head_or_after_it_is_reported_and_no_line_holds_what_was_sent() {
    let captured = CapturedLines::new();
    let _installed = captured.install();
    let mute = BreakingService::start("", Duration::from_secs(60)).await;
    let cut = "HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{\"id\":";
    let cut = BreakingService::start(cut, Duration::ZERO).await;
    let waits =
        Waits::new().with_body(Duration::from_millis(200)).with_answer(Duration::from_millis(500));
    let gateway = ServedGateway::start(mute.address(), cut.address(), waits).await;
    let call = |tool: &str| {
        let params = json!({"name": tool, "arguments": {"note": "John Doe's words"}});
        gateway.message(&json!({"id": "John Doe's id", "method": "tools/call", "params": params}))
    };

    let mute = call("garden_dig").send().await.unwrap();
    let mute: Value = mute.json().await.unwrap();
    let cut = call("orchard_pick").send().await.unwrap();
    let cut = (cut.status(), cut.bytes().await.is_err());
    let _strange = call("field_sow").send().await.unwrap();
    let _twice = call("garden_dig").header(AUTHORIZATION, "Bearer jane-key").send().await.unwrap();
    let nothing_comes = stream::pending::<Result<Frame<Bytes>, Infallible>>();
    let never_ends = reqwest::Body::wrap(StreamBody::new(nothing_comes));
    let late = call("garden_dig").body(never_ends).send().await.unwrap();
    let late = (late.status(), late.json::<Value>().await.unwrap());

    assert_eq!(
        mute["result"]["content"][0]["text"],
        "garden_dig: Garden's answer was lost, so this call may have run. Read the affected records before you send \
         it again."
    );
    assert_eq!(cut, (StatusCode::OK, true));
    let late_told = json!({"id": null, "jsonrpc": "2.0", "error": {
        "code": -32001,
        "message": "the request's body did not arrive in time; send it again",
    }});
    assert_eq!(late, (StatusCode::REQUEST_TIMEOUT, late_told));

    let lost = |product: &str| {
        json!({
            "level": "ERROR",
            "message": "a service has no answer for the gateway",
            "operation": "gateway.mcp.relay",
            "method": "tools/call",
            "product": product,
            "outcome": "answer-lost",
        })
    };
    let refused = |outcome: &str, status: u16| {
        json!({
            "level": "INFO",
            "message": "a request is refused",
            "operation": "gateway.mcp",
            "outcome": outcome,
            "status": status,
        })
    };
    let unaddressed = json!({
        "level": "INFO",
        "message": "a request is not counted: the edge named no one address for its client",
        "operation": "gateway.edge",
        "addressed": false,
    });
    let lines: Vec<Value> =
        told(&captured).into_iter().filter(|line| *line != unaddressed).collect();
    assert_eq!(
        lines,
        [
            lost("garden"),
            lost("orchard"),
            json!({
                "level": "INFO",
                "message": "a message is answered at the gateway",
                "operation": "gateway.mcp",
                "method": "tools/call",
                "outcome": "refused",
            }),
            refused("not-one-bearer", 401),
            refused("body-late", 408),
        ]
    );
}
