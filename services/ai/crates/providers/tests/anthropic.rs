use std::{
    collections::BTreeMap,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    task::Poll,
    time::{Duration, Instant},
};

use ai_providers::{
    AnswerBound, Anthropic, AssistantMessage, CarryKey, Certainty, CountFallback, CountSource,
    Effort, FailureCode, FailureKind, InputCount, ModelProfile, Part, PreparedText, Reasoning,
    RefusalReason, Secret, Stop, StreamFault, TextEvent, TextOutcome, TextRequest, ToolFault,
    Usage, ValidationError,
};
use futures_util::FutureExt;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

struct HttpFixture {
    url: String,
    requests: mpsc::UnboundedReceiver<(String, Value)>,
    task: tokio::task::JoinHandle<()>,
}

impl HttpFixture {
    async fn new(replies: Vec<(u16, String, Duration)>) -> Self {
        Self::with_headers(
            replies
                .into_iter()
                .map(|(status, body, delay)| (status, "", body, delay))
                .collect(),
        )
        .await
    }

    async fn with_headers(replies: Vec<(u16, &'static str, String, Duration)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, requests) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            for (status, headers, body, delay) in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = Vec::new();
                let mut buffer = [0u8; 4096];
                let header_end = loop {
                    let length = socket.read(&mut buffer).await.unwrap();
                    if length == 0 {
                        return;
                    }
                    data.extend_from_slice(&buffer[..length]);
                    if let Some(index) = data.windows(4).position(|part| part == b"\r\n\r\n") {
                        break index + 4;
                    }
                };
                let header = std::str::from_utf8(&data[..header_end]).unwrap().to_owned();
                let length = header
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length: ")
                            .map(|value| value.parse::<usize>().unwrap())
                    })
                    .unwrap();
                while data.len() < header_end + length {
                    let length = socket.read(&mut buffer).await.unwrap();
                    if length == 0 {
                        return;
                    }
                    data.extend_from_slice(&buffer[..length]);
                }
                tx.send((
                    header,
                    serde_json::from_slice(&data[header_end..header_end + length]).unwrap(),
                ))
                .unwrap();
                tokio::time::sleep(delay).await;
                if status == 0 {
                    continue;
                }
                let response = format!(
                    "HTTP/1.1 {status} Fixture\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nRequest-Id: req_fixture_1\r\nLocation: /must-not-follow\r\n{headers}Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        Self {
            url,
            requests,
            task,
        }
    }
}

impl Drop for HttpFixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn owned(event: TextEvent<'_>) -> (&'static str, Value) {
    match event {
        TextEvent::Text { delta } => ("text", json!(delta)),
        TextEvent::ToolCall { id, name, input } => {
            ("toolCall", json!({"id":id,"name":name,"input":input}))
        }
    }
}

fn profile() -> ModelProfile {
    ModelProfile {
        model: "claude-opus-5".into(),
        reasoning: Reasoning::Adaptive,
        max_effort: Effort::Max,
        image_token_ceiling: 4784,
        tool_overhead_tokens: 286,
    }
}

fn request() -> TextRequest {
    TextRequest::parse(br#"{"model":"large","system":["system marker"],"tools":[{"name":"lookup","description":"tool marker","input":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false}}],"messages":[{"role":"user","parts":[{"text":"content marker"}]}],"output":{"maxTokens":2048,"minTokens":1024},"effort":"max"}"#).unwrap()
}

#[test]
fn content_has_no_debug_or_display() {
    static_assertions::assert_not_impl_any!(TextRequest: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(PreparedText: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(AssistantMessage: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(TextOutcome: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(TextEvent<'static>: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(Part: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(Secret: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(CarryKey: std::fmt::Debug, std::fmt::Display);
}

#[test]
fn request_rejects_unknown_fields_illegal_parts_and_incomplete_tool_results() {
    let base = serde_json::to_value(request()).unwrap();
    let mut cases = Vec::new();
    let mut unknown = base.clone();
    unknown["temperature"] = json!(0.4);
    cases.push(unknown);
    let mut hosted = base.clone();
    hosted["tools"][0]["type"] = json!("web_search_20250305");
    cases.push(hosted);
    let mut forced = base.clone();
    forced["toolChoice"] = json!("lookup");
    cases.push(forced);
    let mut url = base.clone();
    url["messages"][0]["parts"] = json!([{"image":{"url":"https://example.com/p.png"}}]);
    cases.push(url);
    let mut mixed = base.clone();
    mixed["messages"][0]["parts"] =
        json!([{"text":"x","image":{"mediaType":"image/png","data":"AA=="}}]);
    cases.push(mixed);
    let mut nested = base.clone();
    nested["messages"][0]["extra"] = json!(true);
    cases.push(nested);
    let mut results = base.clone();
    results["messages"] = json!([{"role":"assistant","parts":[{"toolCall":{"id":"a","name":"lookup","input":{}}},{"toolCall":{"id":"b","name":"lookup","input":{}}}]},{"role":"tool","results":[{"id":"a","content":"value","isError":false}]}]);
    cases.push(results);
    let mut duplicate = base.clone();
    duplicate["messages"] = json!([{"role":"assistant","parts":[{"toolCall":{"id":"a","name":"lookup","input":{}}}]},{"role":"tool","results":[{"id":"a","content":"one","isError":false},{"id":"a","content":"two","isError":false}]}]);
    cases.push(duplicate);
    for value in cases {
        assert!(matches!(
            TextRequest::parse(&serde_json::to_vec(&value).unwrap()),
            Err(ValidationError::InvalidRequest)
        ));
    }
    let deep = format!("{}0{}", "[".repeat(65), "]".repeat(65));
    assert!(matches!(
        TextRequest::parse(deep.as_bytes()),
        Err(ValidationError::InvalidRequest)
    ));
    assert!(matches!(
        TextRequest::parse(&vec![b' '; 8 * 1024 * 1024 + 1]),
        Err(ValidationError::TooLarge)
    ));
}

// A tool is strict unless the caller says it is not, so a caller that never names `strict` keeps every tool strict.
#[tokio::test]
async fn each_tool_reaches_the_provider_strict_unless_the_caller_says_otherwise() {
    let mut fixture =
        HttpFixture::new(vec![(200, "{\"input_tokens\":1}".into(), Duration::ZERO)]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test-key".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let mut body = serde_json::to_value(request()).unwrap();
    let input = body["tools"][0]["input"].clone();
    body["tools"] = json!([
        {"name":"unsaid","description":"tool marker","input":input},
        {"name":"loose","description":"tool marker","input":input,"strict":false},
        {"name":"held","description":"tool marker","input":input,"strict":true},
    ]);
    let parsed = TextRequest::parse(body.to_string().as_bytes()).unwrap();
    let prepared = client.prepare(parsed, &profile()).unwrap();
    client.count(&prepared, "account:fixture").await.unwrap();
    let (_, count) = fixture.requests.recv().await.unwrap();
    let sent: Vec<(&str, &Value)> = count["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| (tool["name"].as_str().unwrap(), &tool["strict"]))
        .collect();
    assert_eq!(
        sent,
        vec![
            ("unsaid", &json!(true)),
            ("loose", &json!(false)),
            ("held", &json!(true))
        ]
    );
    let mut wrong = serde_json::to_value(request()).unwrap();
    wrong["tools"][0]["strict"] = json!("yes");
    assert!(TextRequest::parse(wrong.to_string().as_bytes()).is_err());
}

#[tokio::test]
async fn count_has_same_input_as_dispatch_strict_tools_and_exact_cache_breakpoints() {
    let mut fixture = HttpFixture::new(vec![
        (200, "{\"input_tokens\":123}".into(), Duration::ZERO),
        (
            200,
            include_str!("../../../tests/provider-fixtures/anthropic-tools.sse").into(),
            Duration::ZERO,
        ),
    ])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test-key".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let prepared = client.prepare(request(), &profile()).unwrap();
    assert_eq!(
        client
            .count(&prepared, "account:fixture")
            .await
            .unwrap()
            .input_tokens,
        123
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let outcome = client
        .run(prepared, 1024, move |event| {
            let _ = sender.send(owned(event));
        })
        .await;
    assert_eq!(outcome.stop, Some(Stop::ToolCalls));
    assert_eq!(
        outcome.usage,
        Some(Usage {
            input_tokens: 101,
            cache_creation_input_tokens: 210,
            cache_read_input_tokens: 303,
            cache_creation_5m_input_tokens: 200,
            cache_creation_1h_input_tokens: 10,
            output_tokens: 44
        })
    );
    assert!(outcome.failure.is_none());
    let (headers, count) = fixture.requests.recv().await.unwrap();
    assert!(headers.starts_with("POST /v1/messages/count_tokens HTTP/1.1\r\n"));
    assert!(headers.contains("anthropic-version: 2023-06-01\r\n"));
    let (_, mut dispatch) = fixture.requests.recv().await.unwrap();
    assert_eq!(dispatch["max_tokens"], 1024);
    dispatch.as_object_mut().unwrap().remove("max_tokens");
    dispatch.as_object_mut().unwrap().remove("stream");
    assert_eq!(count, dispatch);
    assert_eq!(
        count,
        json!({"model":"claude-opus-5","system":[{"type":"text","text":"system marker","cache_control":{"type":"ephemeral","ttl":"5m"}}],"tools":[{"name":"lookup","description":"tool marker","input_schema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false},"strict":true}],"messages":[{"role":"user","content":[{"type":"text","text":"content marker","cache_control":{"type":"ephemeral","ttl":"5m"}}]}],"thinking":{"type":"adaptive"},"output_config":{"effort":"max"}})
    );
    assert_eq!(
        [
            events.recv().await,
            events.recv().await,
            events.recv().await
        ],
        [
            Some(("text", json!("I can help. "))),
            Some((
                "toolCall",
                json!({"id":"tool_1","name":"lookup","input":{"query":"one"}})
            )),
            None
        ]
    );
    let message = serde_json::to_value(outcome.message.unwrap()).unwrap();
    assert_eq!(
        message["parts"],
        json!([{"text":"I can help. "},{"toolCall":{"id":"tool_1","name":"lookup","input":{"query":"one"}}}])
    );
    assert!(!message.to_string().contains("HIDDEN_REASONING_MARKER"));
}

#[tokio::test]
async fn count_deadline_covers_response_body_and_falls_back_to_conservative_raw_count() {
    let mut fixture = HttpFixture::new(vec![(
        200,
        "{\"input_tokens\":1}".into(),
        Duration::from_secs(3600),
    )])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let prepared = client.prepare(request(), &profile()).unwrap();
    let count = client.count(&prepared, "account:fixture").await.unwrap();
    assert_eq!(
        count.source,
        CountSource::Fallback(CountFallback::Deadline),
        "the count fell back while the provider still held its answer"
    );
    let (_, mut body) = fixture.requests.recv().await.unwrap();
    body["max_tokens"] = json!(2048);
    body["stream"] = json!(true);
    assert_eq!(
        count.input_tokens,
        serde_json::to_vec(&body).unwrap().len() as u64 + 286
    );
}

#[tokio::test]
async fn status_refusals_are_unconsumed_and_redirects_are_never_followed() {
    for (status, code, refusal) in [
        (
            400,
            FailureCode::ProviderRejected,
            Some(RefusalReason::Unparsed),
        ),
        (
            413,
            FailureCode::ProviderRejected,
            Some(RefusalReason::RequestTooLarge),
        ),
        (
            422,
            FailureCode::ProviderRejected,
            Some(RefusalReason::Unparsed),
        ),
        (401, FailureCode::ProviderUnavailable, None),
        (402, FailureCode::ProviderUnavailable, None),
        (403, FailureCode::ProviderUnavailable, None),
        (429, FailureCode::ProviderUnavailable, None),
        (302, FailureCode::ProviderUnavailable, None),
    ] {
        let fixture = HttpFixture::new(vec![(
            status,
            "PRIVATE_PROVIDER_ERROR_TEXT".into(),
            Duration::ZERO,
        )])
        .await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let (sender, _) = mpsc::unbounded_channel();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                1024,
                move |event| {
                    let _ = sender.send(owned(event));
                },
            )
            .await;
        let failure = outcome.failure.unwrap();
        assert_eq!(
            (
                failure.code,
                failure.certainty,
                failure.http_status,
                failure.key_account_fault,
                failure.refusal
            ),
            (
                code,
                Certainty::Unconsumed,
                Some(status),
                matches!(status, 401..=403),
                refusal
            )
        );
        assert!(!format!("{failure:?}").contains("PRIVATE_PROVIDER_ERROR_TEXT"));
    }
}

#[tokio::test]
async fn dropped_reader_does_not_interrupt_and_incomplete_tool_json_is_omitted() {
    let transcript = include_str!("../../../tests/provider-fixtures/anthropic-tools.sse")
        .replace("\\\"one\\\"}", "\\\"one")
        .replace(
            "\"stop_reason\":\"tool_use\"",
            "\"stop_reason\":\"max_tokens\"",
        );
    let fixture = HttpFixture::new(vec![(200, transcript, Duration::ZERO)]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    drop(receiver);
    let outcome = client
        .run(
            client.prepare(request(), &profile()).unwrap(),
            1024,
            move |event| {
                let _ = sender.send(owned(event));
            },
        )
        .await;
    assert_eq!(outcome.stop, Some(Stop::Truncated));
    assert!(outcome.failure.is_none());
    assert_eq!(
        serde_json::to_value(outcome.message.unwrap()).unwrap()["parts"],
        json!([{"text":"I can help. "}])
    );
}

#[tokio::test]
async fn a_tool_call_the_provider_left_open_is_dropped_from_an_answer_stopped_early_and_fails_any_other_from_its_usage()
 {
    let left_open = include_str!("../../../tests/provider-fixtures/anthropic-tools.sse").replace(
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
        "",
    );
    let stops = ["max_tokens", "refusal", "tool_use", "unknown_stop"];
    let fixture = HttpFixture::new(
        stops
            .map(|stop| {
                let answer = left_open.replace(
                    "\"stop_reason\":\"tool_use\"",
                    &format!("\"stop_reason\":\"{stop}\""),
                );
                (200, answer, Duration::ZERO)
            })
            .to_vec(),
    )
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();

    let mut ends = Vec::new();
    for stop in stops {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                1024,
                move |event| {
                    let _ = sender.send(owned(event));
                },
            )
            .await;
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        ends.push((
            stop,
            events,
            outcome.usage.map(|usage| usage.output_tokens),
            outcome.stop,
            serde_json::to_value(outcome.message.unwrap()).unwrap()["parts"].clone(),
            outcome.failure.map(|failure| failure.stream),
        ));
    }

    let end = |stop, read, fault: Option<StreamFault>| {
        (
            stop,
            vec![("text", json!("I can help. "))],
            Some(44),
            read,
            json!([{"text":"I can help. "}]),
            fault.map(Some),
        )
    };
    assert_eq!(
        ends,
        [
            end("max_tokens", Some(Stop::Truncated), None),
            end("refusal", Some(Stop::Declined), None),
            end(
                "tool_use",
                Some(Stop::ToolCalls),
                Some(StreamFault::UnfinishedCall)
            ),
            end("unknown_stop", None, Some(StreamFault::StopReason)),
        ]
    );
}

#[tokio::test]
async fn broken_stream_is_assumed_even_after_usage_and_disconnect_before_headers_is_uncertain() {
    let answer = include_str!("../../../tests/provider-fixtures/anthropic-tools.sse");
    for (status, body, fault) in [
        (
            200,
            answer.replace(
                "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
                "",
            ),
            Some(StreamFault::CutOff),
        ),
        (0, String::new(), None),
        (
            200,
            "event: message_start\ndata: not json\n\n".into(),
            Some(StreamFault::Frame),
        ),
        (
            200,
            answer.replace("\"type\":\"text_delta\"", "\"type\":\"unknown_delta\""),
            Some(StreamFault::BlockDelta),
        ),
    ] {
        let fixture = HttpFixture::new(vec![(status, body, Duration::ZERO)]).await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let (sender, _) = mpsc::unbounded_channel();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                1024,
                move |event| {
                    let _ = sender.send(owned(event));
                },
            )
            .await;
        let failure = outcome.failure.unwrap();
        assert_eq!(
            (failure.code, failure.certainty, failure.stream),
            (FailureCode::ProviderFailed, Certainty::Assumed, fault)
        );
        assert_eq!(outcome.usage, None);
    }
}

#[tokio::test]
async fn unknown_stop_retains_complete_usage_but_fails_with_static_code() {
    let fixture = HttpFixture::new(vec![(
        200,
        include_str!("../../../tests/provider-fixtures/anthropic-tools.sse").replace(
            "\"stop_reason\":\"tool_use\"",
            "\"stop_reason\":\"PRIVATE_UNKNOWN_STOP\"",
        ),
        Duration::ZERO,
    )])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let (sender, _) = mpsc::unbounded_channel();
    let outcome = client
        .run(
            client.prepare(request(), &profile()).unwrap(),
            1024,
            move |event| {
                let _ = sender.send(owned(event));
            },
        )
        .await;
    assert!(outcome.usage.is_some());
    let failure = outcome.failure.unwrap();
    assert_eq!(
        (failure.code, failure.kind),
        (FailureCode::ProviderFailed, FailureKind::Protocol)
    );
    assert!(!format!("{failure:?}").contains("PRIVATE_UNKNOWN_STOP"));
}

#[tokio::test]
async fn sealed_carry_restores_reasoning_across_models_and_tamper_rebuilds_visible_parts() {
    let mut fixture = HttpFixture::new(vec![
        (
            200,
            include_str!("../../../tests/provider-fixtures/anthropic-tools.sse").into(),
            Duration::ZERO,
        ),
        (200, "{\"input_tokens\":123}".into(), Duration::ZERO),
        (200, "{\"input_tokens\":123}".into(), Duration::ZERO),
    ])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let (sender, _) = mpsc::unbounded_channel();
    let outcome = client
        .run(
            client.prepare(request(), &profile()).unwrap(),
            1024,
            move |event| {
                let _ = sender.send(owned(event));
            },
        )
        .await;
    fixture.requests.recv().await.unwrap();
    let message = serde_json::to_value(outcome.message.unwrap()).unwrap();
    for tamper in [false, true] {
        let mut body = serde_json::to_value(request()).unwrap();
        let mut assistant = message.clone();
        if tamper {
            let carry = assistant["carry"].as_str().unwrap();
            let mut bytes = carry.as_bytes().to_vec();
            bytes[20] = if bytes[20] == b'A' { b'B' } else { b'A' };
            assistant["carry"] = json!(String::from_utf8(bytes).unwrap());
        }
        body["messages"].as_array_mut().unwrap().push(assistant);
        body["messages"].as_array_mut().unwrap().push(
            json!({"role":"tool","results":[{"id":"tool_1","content":"one","isError":false}]}),
        );
        let mut profile = profile();
        profile.model = "claude-sonnet-5".into();
        let prepared = client
            .prepare(
                TextRequest::parse(&serde_json::to_vec(&body).unwrap()).unwrap(),
                &profile,
            )
            .unwrap();
        client.count(&prepared, "account:fixture").await.unwrap();
        let (_, actual) = fixture.requests.recv().await.unwrap();
        assert_eq!(actual["model"], "claude-sonnet-5");
        assert_eq!(
            actual.to_string().contains("HIDDEN_REASONING_MARKER"),
            !tamper
        );
        assert_eq!(
            actual["messages"][1]["content"].as_array().unwrap().len(),
            if tamper { 2 } else { 3 }
        );
    }
}

#[tokio::test]
async fn malformed_stream_is_drained_before_the_call_ends() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let tail_sent = Arc::new(AtomicBool::new(false));
    let sending = tail_sent.clone();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = [0u8; 8192];
        assert!(socket.read(&mut buffer).await.unwrap() > 0);
        let prefix = "event: message_start\ndata: malformed\n\n";
        let tail = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{prefix}",
                    prefix.len() + tail.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(250)).await;
        sending.store(true, Ordering::SeqCst);
        socket.write_all(tail.as_bytes()).await.unwrap();
    });
    let client = Anthropic::new(&url, Secret::new("test".into()), CarryKey::new([7; 32])).unwrap();
    let (sender, _) = mpsc::unbounded_channel();
    let outcome = client
        .run(
            client.prepare(request(), &profile()).unwrap(),
            1024,
            move |event| {
                let _ = sender.send(owned(event));
            },
        )
        .await;
    assert!(
        tail_sent.load(Ordering::SeqCst),
        "the call ended before the provider sent the rest of its stream"
    );
    assert_eq!(outcome.failure.unwrap().certainty, Certainty::Assumed);
    task.await.unwrap();
}

#[tokio::test]
async fn an_answer_sent_a_token_a_delta_fits_the_stream_bound_its_max_tokens_sets_and_a_byte_past_it_fails_as_limit()
 {
    assert_eq!(
        [0, 1, 2_000, 16_000, 65_280, 65_281, u32::MAX].map(|tokens| {
            let bound = AnswerBound::new(tokens);
            (bound.stream, bound.content)
        }),
        [
            (65_536, 16_384),
            (65_792, 16_416),
            (577_536, 80_384),
            (4_161_536, 528_384),
            (16_777_216, 2_105_344),
            (16_777_216, 2_105_376),
            (16_777_216, 16_777_216),
        ]
    );
    let delta = |index: usize, kind: &str, field: &str, text: &str| {
        format!(
            "event: content_block_delta\ndata: {{\"type\": \"content_block_delta\", \"index\": {index}, \"delta\": {{\"type\": \"{kind}\", \"{field}\": {}}}}}\n\n",
            serde_json::to_string(text).unwrap()
        )
    };
    let per_token = AnswerBound::new(1).stream - AnswerBound::new(0).stream;
    let frames = [
        ("text_delta", "text"),
        ("thinking_delta", "thinking"),
        ("signature_delta", "signature"),
        ("input_json_delta", "partial_json"),
    ]
    .map(|(kind, field)| delta(999, kind, field, "").len());
    assert_eq!((per_token, frames), (256, [125, 133, 135, 139]));
    let token = format!("{}x", "\u{1}".repeat(22));
    assert_eq!(delta(0, "text_delta", "text", &token).len(), per_token);
    let head = concat!(
        "event: message_start\ndata: {\"type\": \"message_start\", \"message\": {\"id\": \"msg_bound\", \"type\": \"message\", \"role\": \"assistant\", \"content\": [], \"model\": \"claude-opus-5\", \"stop_reason\": null, \"stop_sequence\": null, \"usage\": {\"input_tokens\": 10, \"cache_creation_input_tokens\": 0, \"cache_read_input_tokens\": 0, \"output_tokens\": 1}}}\n\n",
        "event: content_block_start\ndata: {\"type\": \"content_block_start\", \"index\": 0, \"content_block\": {\"type\": \"text\", \"text\": \"\"}}\n\n",
    );
    let tail = concat!(
        "event: content_block_stop\ndata: {\"type\": \"content_block_stop\", \"index\": 0}\n\n",
        "event: message_delta\ndata: {\"type\": \"message_delta\", \"delta\": {\"stop_reason\": \"end_turn\", \"stop_sequence\": null}, \"usage\": {\"output_tokens\": 2000}}\n\n",
        "event: message_stop\ndata: {\"type\": \"message_stop\"}\n\n",
    );
    let bound = AnswerBound::new(2_000);
    let padding = bound.stream - head.len() - 2_000 * per_token - tail.len();
    for (extra, expected) in [
        (0, (None, Some(Stop::Completed), Some(2_000))),
        (
            1,
            (
                Some((FailureKind::Limit, Certainty::Assumed)),
                Some(Stop::Completed),
                Some(2_000),
            ),
        ),
    ] {
        let first = format!(
            "{token}{}{}",
            "\u{1}".repeat(padding / 6),
            "x".repeat(padding % 6 + extra)
        );
        assert!(first.len() + 1_999 * token.len() < bound.content);
        let answer = [head.to_owned(), delta(0, "text_delta", "text", &first)]
            .into_iter()
            .chain((1..2_000).map(|_| delta(0, "text_delta", "text", &token)))
            .chain([tail.to_owned()])
            .collect::<String>();
        assert_eq!(answer.len(), bound.stream + extra);
        let fixture = HttpFixture::new(vec![(200, answer, Duration::ZERO)]).await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let mut text = String::new();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                2_000,
                |event| {
                    if let TextEvent::Text { delta } = event {
                        text.push_str(&delta);
                    }
                },
            )
            .await;
        assert_eq!(
            (
                outcome
                    .failure
                    .map(|failure| (failure.kind, failure.certainty)),
                outcome.stop,
                outcome.usage.map(|usage| usage.output_tokens),
            ),
            expected
        );
        if extra == 0 {
            assert_eq!(text, format!("{first}{}", token.repeat(1_999)));
        }
    }
}

#[tokio::test]
async fn an_answer_keeps_up_to_the_content_bound_its_max_tokens_sets_and_a_byte_more_of_any_kind_fails_as_limit()
 {
    // Spec §8.1 says why 32 bytes a token and a 16 KiB base hold an answer.
    let bound = AnswerBound::new(2_000);
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let block = |index: usize, start: Value, kinds: &[(&str, &str, &str)]| {
        let mut events = vec![event(
            json!({"type":"content_block_start","index":index,"content_block":start}),
        )];
        for (kind, field, kept) in kinds {
            for piece in kept.as_bytes().chunks(64) {
                let piece = std::str::from_utf8(piece).unwrap();
                events.push(event(json!({"type":"content_block_delta","index":index,"delta":{"type":kind,(*field):piece}})));
            }
        }
        events.push(event(json!({"type":"content_block_stop","index":index})));
        events.concat()
    };
    let starts = [
        json!({"type":"thinking","thinking":""}),
        json!({"type":"text","text":""}),
        json!({"type":"tool_use","id":"toolu_kept","name":"lookup","input":{}}),
    ];
    let started: usize = starts.iter().map(|start| start.to_string().len()).sum();
    let query = "q".repeat(20_000);
    let tool_json = format!("{{\"query\":\"{query}\"}}");
    let (thinking, signature) = ("t".repeat(20_000), "s".repeat(400));
    let parsed = tool_json
        .bytes()
        .filter(|byte| b"[{,:".contains(byte))
        .count()
        * 2
        * size_of::<Value>();
    let text = "x".repeat(
        bound.content - started - thinking.len() - signature.len() - tool_json.len() - parsed,
    );
    for more in ["", "thinking", "signature", "text", "tool"] {
        let one = |kind: &str, kept: &str| format!("{kept}{}", if more == kind { "z" } else { "" });
        let answer = [
            event(json!({"type":"message_start","message":{"id":"msg_kept","type":"message","role":"assistant","content":[],"model":"claude-opus-5","stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":10,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":1}}})),
            block(
                0,
                starts[0].clone(),
                &[
                    ("thinking_delta", "thinking", &one("thinking", &thinking)),
                    ("signature_delta", "signature", &one("signature", &signature)),
                ],
            ),
            block(1, starts[1].clone(), &[("text_delta", "text", &one("text", &text))]),
            block(
                2,
                starts[2].clone(),
                &[(
                    "input_json_delta",
                    "partial_json",
                    &format!("{{\"query\":\"{}\"}}", one("tool", &query)),
                )],
            ),
            event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":2000}})),
            event(json!({"type":"message_stop"})),
        ]
        .concat();
        assert!(answer.len() < bound.stream);
        let fixture = HttpFixture::new(vec![(200, answer, Duration::ZERO)]).await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                2_000,
                |_| {},
            )
            .await;
        let failure = outcome
            .failure
            .map(|failure| (failure.kind, failure.certainty));
        let parts = outcome
            .message
            .map(|message| serde_json::to_value(message).unwrap()["parts"].take());
        let output = outcome.usage.map(|usage| usage.output_tokens);
        if more.is_empty() {
            assert_eq!(
                (failure, outcome.stop, output, parts),
                (
                    None,
                    Some(Stop::ToolCalls),
                    Some(2_000),
                    Some(json!([
                        {"text":text},
                        {"toolCall":{"id":"toolu_kept","name":"lookup","input":{"query":query}}}
                    ]))
                )
            );
        } else {
            assert_eq!(
                (failure, outcome.stop, output, parts),
                (
                    Some((FailureKind::Limit, Certainty::Assumed)),
                    Some(Stop::ToolCalls),
                    Some(2_000),
                    None
                ),
                "{more}"
            );
        }
    }
}

#[tokio::test]
async fn every_stop_maps_and_missing_usage_never_becomes_zero_cost() {
    for (reason, expected) in [("end_turn", Stop::Completed), ("refusal", Stop::Declined)] {
        let transcript = include_str!("../../../tests/provider-fixtures/anthropic-tools.sse")
            .replace(
                "\"stop_reason\":\"tool_use\"",
                &format!("\"stop_reason\":\"{reason}\""),
            );
        let fixture = HttpFixture::new(vec![(200, transcript, Duration::ZERO)]).await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let outcome = client
            .run(client.prepare(request(), &profile()).unwrap(), 1024, |_| {})
            .await;
        assert_eq!(outcome.stop, Some(expected));
        assert!(outcome.failure.is_none());
        assert!(outcome.usage.is_some());
    }
    let transcript = include_str!("../../../tests/provider-fixtures/anthropic-tools.sse")
        .replace("\"input_tokens\":101,", "");
    let fixture = HttpFixture::new(vec![(200, transcript, Duration::ZERO)]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let outcome = client
        .run(client.prepare(request(), &profile()).unwrap(), 1024, |_| {})
        .await;
    assert_eq!(outcome.stop, Some(Stop::ToolCalls));
    assert!(outcome.failure.is_none());
    assert_eq!(outcome.usage, None);
}

#[tokio::test]
async fn fallback_covers_images_and_count_rejection_never_dispatches() {
    let mut fixture = HttpFixture::new(vec![
        (503, "unavailable".into(), Duration::ZERO),
        (400, "PRIVATE_REJECTION".into(), Duration::ZERO),
    ])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a6FAAAAAASUVORK5CYII=";
    let mut body = serde_json::to_value(request()).unwrap();
    body["messages"][0]["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"image":{"mediaType":"image/png","data":data}}));
    let prepared = client
        .prepare(
            TextRequest::parse(&serde_json::to_vec(&body).unwrap()).unwrap(),
            &profile(),
        )
        .unwrap();
    let count = client.count(&prepared, "account:fixture").await.unwrap();
    let (_, mut wire) = fixture.requests.recv().await.unwrap();
    wire["max_tokens"] = json!(2048);
    wire["stream"] = json!(true);
    assert_eq!(
        count.input_tokens,
        serde_json::to_vec(&wire).unwrap().len() as u64 - data.len() as u64 + 4784 + 286
    );
    assert_eq!(
        count.source,
        CountSource::Fallback(CountFallback::Unavailable)
    );
    let refusal = client
        .count(&prepared, "account:fixture")
        .await
        .unwrap_err();
    assert_eq!(refusal.code, FailureCode::ProviderRejected);
    assert_eq!(refusal.certainty, Certainty::Unconsumed);
    assert!(!format!("{refusal:?}").contains("PRIVATE_REJECTION"));
}

#[tokio::test]
async fn budget_reasoning_keeps_the_counted_configuration_under_admission_cap_changes() {
    let mut fixture =
        HttpFixture::new(vec![(200, "{\"input_tokens\":50}".into(), Duration::ZERO)]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let mut request = request();
    request.output.min_tokens = Some(1025);
    request.output.schema =
        Some(json!({"type":"object","properties":{},"additionalProperties":false}));
    request.cache = false;
    let mut profile = profile();
    profile.reasoning = Reasoning::Budget;
    profile.model = "claude-haiku-4-5".into();
    client
        .count(
            &client.prepare(request, &profile).unwrap(),
            "account:fixture",
        )
        .await
        .unwrap();
    let (_, body) = fixture.requests.recv().await.unwrap();
    assert_eq!(
        body["thinking"],
        json!({"type":"enabled","budget_tokens":1024})
    );
    assert_eq!(
        body["output_config"],
        json!({"format":{"type":"json_schema","schema":{"type":"object","properties":{},"additionalProperties":false}}})
    );
    assert!(!body.to_string().contains("cache_control"));
}

#[tokio::test]
async fn provider_request_limit_counts_exact_serialized_bytes_including_escapes() {
    use ai_providers::{MAX_TEXT_BODY, Message};
    let mut fixture = HttpFixture::new(vec![(503, "unavailable".into(), Duration::ZERO)]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let mut input = request();
    let Message::User { parts } = &mut input.messages[0] else {
        panic!("user expected")
    };
    parts.push(Part::Text {
        text: "\"\\\n".repeat(100),
    });
    let prepared = client.prepare(input, &profile()).unwrap();
    let count = client.count(&prepared, "account:fixture").await.unwrap();
    let (_, mut body) = fixture.requests.recv().await.unwrap();
    body["max_tokens"] = json!(2048);
    body["stream"] = json!(true);
    let base_size = serde_json::to_vec(&body).unwrap().len();
    assert_eq!(
        count.source,
        CountSource::Fallback(CountFallback::Unavailable)
    );
    assert_eq!(count.input_tokens, base_size as u64 + 286);
    for extra in [0, 1] {
        let mut input = request();
        let Message::User { parts } = &mut input.messages[0] else {
            panic!("user expected")
        };
        parts.push(Part::Text {
            text: "\"\\\n".repeat(100) + &"x".repeat(MAX_TEXT_BODY - base_size + extra),
        });
        let result = client.prepare(input, &profile());
        if extra == 0 {
            assert!(result.is_ok());
        } else {
            assert!(matches!(result, Err(ValidationError::TooLarge)));
        }
    }
}

#[tokio::test]
async fn refusals_carry_the_classified_reason_on_the_messages_and_count_paths() {
    let error = |kind: &str, message: &str| {
        json!({"type":"error","error":{"type":kind,"message":format!("{message} PRIVATE_PROVIDER_ERROR_TEXT")}})
            .to_string()
    };
    for (status, body, reason) in [
        (
            400,
            error(
                "invalid_request_error",
                "Schema is too complex for compilation.",
            ),
            RefusalReason::SchemaTooComplex,
        ),
        (
            400,
            error(
                "invalid_request_error",
                "Too many strict tools: at most 20 tools with strict: true are allowed.",
            ),
            RefusalReason::TooManyStrictTools,
        ),
        (
            400,
            error(
                "invalid_request_error",
                "Too many optional parameters in strict tool schemas.",
            ),
            RefusalReason::TooManyOptionalParameters,
        ),
        (
            400,
            error(
                "invalid_request_error",
                "Too many parameters with union types.",
            ),
            RefusalReason::TooManyUnionParameters,
        ),
        (
            400,
            error(
                "invalid_request_error",
                "tools.0.custom.input_schema: the 'pattern' keyword is not supported.",
            ),
            RefusalReason::SchemaUnsupported,
        ),
        (
            400,
            error(
                "invalid_request_error",
                "prompt is too long: 214213 tokens > 200000 maximum",
            ),
            RefusalReason::PromptTooLong,
        ),
        (
            400,
            error(
                "invalid_request_error",
                "max_tokens: 100000 > 64000, which is the maximum allowed number of output tokens",
            ),
            RefusalReason::MaxTokens,
        ),
        (
            422,
            error("invalid_request_error", "messages.0: unexpected role"),
            RefusalReason::InvalidRequestOther,
        ),
        (
            413,
            error(
                "request_too_large",
                "Request exceeds the maximum allowed number of bytes.",
            ),
            RefusalReason::RequestTooLarge,
        ),
        (
            400,
            "PRIVATE_PROVIDER_ERROR_TEXT".to_owned(),
            RefusalReason::Unparsed,
        ),
        (
            400,
            format!("{{\"padding\":\"{}\"}}", "x".repeat(64 * 1024)),
            RefusalReason::Unparsed,
        ),
    ] {
        let fixture = HttpFixture::new(vec![
            (status, body.clone(), Duration::ZERO),
            (status, body, Duration::ZERO),
        ])
        .await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let prepared = client.prepare(request(), &profile()).unwrap();
        let counted = client
            .count(&prepared, "account:fixture")
            .await
            .unwrap_err();
        let outcome = client.run(prepared, 1024, |_| {}).await;
        let ran = outcome.failure.unwrap();
        for failure in [counted, ran] {
            assert_eq!(
                (
                    failure.code,
                    failure.refusal,
                    failure.http_status,
                    failure.request_id.as_deref()
                ),
                (
                    FailureCode::ProviderRejected,
                    Some(reason),
                    Some(status),
                    Some("req_fixture_1")
                )
            );
            assert!(!format!("{failure:?}").contains("PRIVATE_PROVIDER_ERROR_TEXT"));
        }
    }
}

#[tokio::test]
async fn a_rate_limited_count_is_asked_once_more_when_its_retry_after_fits_the_deadline() {
    let mut fixture = HttpFixture::with_headers(vec![
        (
            429,
            "Retry-After: 1\r\n",
            "{\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\"}}".into(),
            Duration::ZERO,
        ),
        (200, "", "{\"input_tokens\":50}".into(), Duration::ZERO),
    ])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let prepared = client.prepare(request(), &profile()).unwrap();
    let count = client.count(&prepared, "account:fixture").await.unwrap();
    assert_eq!(
        count,
        InputCount {
            input_tokens: 50,
            source: CountSource::Retried,
        }
    );
    let (_, first) = fixture.requests.recv().await.unwrap();
    let (_, second) = fixture.requests.recv().await.unwrap();
    assert_eq!(first, second);
}

#[tokio::test]
async fn a_retry_after_past_the_deadline_falls_back_at_once_and_keeps_later_counts_off_the_door() {
    let mut fixture = HttpFixture::with_headers(vec![
        (429, "Retry-After: 30\r\n", "{}".into(), Duration::ZERO),
        (200, "", "{\"input_tokens\":50}".into(), Duration::ZERO),
    ])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let prepared = client.prepare(request(), &profile()).unwrap();
    let first = client.count(&prepared, "account:fixture").await.unwrap();
    let second = client
        .count(&prepared, "account:fixture")
        .now_or_never()
        .expect("a count behind a hold past its deadline is answered at once")
        .unwrap();
    let ceiling = first.input_tokens;
    assert_eq!(
        [first, second],
        [InputCount {
            input_tokens: ceiling,
            source: CountSource::Fallback(CountFallback::RateLimited),
        }; 2]
    );
    assert!(fixture.requests.recv().await.is_some());
    assert!(fixture.requests.try_recv().is_err());
}

#[tokio::test]
async fn a_429_without_retry_after_and_a_second_429_both_fall_back_rate_limited() {
    let mut fixture = HttpFixture::with_headers(vec![
        (429, "", "{}".into(), Duration::ZERO),
        (429, "Retry-After: 0\r\n", "{}".into(), Duration::ZERO),
        (429, "Retry-After: 0\r\n", "{}".into(), Duration::ZERO),
        (200, "", "{\"input_tokens\":50}".into(), Duration::ZERO),
    ])
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let prepared = client.prepare(request(), &profile()).unwrap();
    let without = client.count(&prepared, "account:fixture").await.unwrap();
    let twice = client.count(&prepared, "account:fixture").await.unwrap();
    let after = client.count(&prepared, "account:fixture").await.unwrap();
    assert_eq!(
        [without.source, twice.source, after.source],
        [
            CountSource::Fallback(CountFallback::RateLimited),
            CountSource::Fallback(CountFallback::RateLimited),
            CountSource::Provider,
        ]
    );
    for _ in 0..4 {
        assert!(fixture.requests.recv().await.is_some());
    }
}

struct CountingDoor {
    url: String,
    asked: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl CountingDoor {
    async fn new(answer: fn(usize) -> (u16, &'static str, Duration)) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = asked.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let counter = counter.clone();
                tokio::spawn(async move {
                    let mut data = Vec::new();
                    let mut buffer = [0u8; 4096];
                    let header_end = loop {
                        let read = socket.read(&mut buffer).await.unwrap_or(0);
                        if read == 0 {
                            return;
                        }
                        data.extend_from_slice(&buffer[..read]);
                        if let Some(end) = data.windows(4).position(|part| part == b"\r\n\r\n") {
                            break end + 4;
                        }
                    };
                    let length: usize = String::from_utf8_lossy(&data[..header_end])
                        .to_lowercase()
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .map_or(0, |value| value.trim().parse().unwrap());
                    while data.len() < header_end + length {
                        let read = socket.read(&mut buffer).await.unwrap_or(0);
                        if read == 0 {
                            return;
                        }
                        data.extend_from_slice(&buffer[..read]);
                    }
                    let (status, headers, delay) = answer(counter.fetch_add(1, Ordering::SeqCst));
                    tokio::time::sleep(delay).await;
                    if status == 0 {
                        return;
                    }
                    let body = if status == 200 {
                        "{\"input_tokens\":50}"
                    } else {
                        "{}"
                    };
                    let response = format!(
                        "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        Self { url, asked, task }
    }

    fn client(&self) -> Arc<Anthropic> {
        Arc::new(
            Anthropic::new(
                &self.url,
                Secret::new("test".into()),
                CarryKey::new([7; 32]),
            )
            .unwrap(),
        )
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Drop for CountingDoor {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn answered(
    client: Arc<Anthropic>,
    prepared: Arc<PreparedText>,
    principal: String,
) -> (CountSource, bool) {
    let mut count = pin!(client.count(&prepared, &principal));
    if let Poll::Ready(count) = futures_util::poll!(count.as_mut()) {
        return (count.unwrap().source, true);
    }
    (count.await.unwrap().source, false)
}

async fn burst(client: &Arc<Anthropic>, principals: Vec<String>) -> Vec<(CountSource, bool)> {
    let prepared = Arc::new(client.prepare(request(), &profile()).unwrap());
    let counts: Vec<_> = principals
        .into_iter()
        .map(|principal| tokio::spawn(answered(client.clone(), prepared.clone(), principal)))
        .collect();
    let mut sources = Vec::new();
    for count in counts {
        sources.push(count.await.unwrap());
    }
    sources
}

fn tally(counts: &[(CountSource, bool)]) -> BTreeMap<&'static str, usize> {
    let mut tally = BTreeMap::new();
    for (source, _) in counts {
        *tally
            .entry(source.label().unwrap_or("provider"))
            .or_default() += 1;
    }
    tally
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn counts_arriving_faster_than_the_pace_are_answered_by_the_provider_in_time_or_fall_back_paced()
 {
    let door = CountingDoor::new(|_| (200, "", Duration::from_millis(50))).await;
    let client = door.client();
    let prepared = Arc::new(client.prepare(request(), &profile()).unwrap());
    let start = Instant::now();
    let mut counts = Vec::new();
    for index in 0..1_000u32 {
        tokio::time::sleep_until((start + Duration::from_millis(10) * index).into()).await;
        counts.push(tokio::spawn(answered(
            client.clone(),
            prepared.clone(),
            format!("installation:{index}"),
        )));
    }
    let mut sources = Vec::new();
    for count in counts {
        sources.push(count.await.unwrap());
    }
    let counted = tally(&sources);
    println!("sources {counted:?}");
    assert_eq!(
        counted.keys().copied().collect::<Vec<_>>(),
        ["paced", "provider"]
    );
    assert_eq!(
        counted["provider"],
        door.asked(),
        "every count the provider was asked is answered in time"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_asks_the_provider_no_more_counts_than_the_line_holds_and_the_rest_fall_back_paced()
{
    let door = CountingDoor::new(|_| (200, "", Duration::ZERO)).await;
    let sources = burst(
        &door.client(),
        (0..400)
            .map(|index| format!("installation:{index}"))
            .collect(),
    )
    .await;
    let asked = door.asked();
    let counted = tally(&sources);
    println!("sources {counted:?}, asked {asked}");
    assert_eq!(counted["provider"], asked);
    assert_eq!(counted["paced"], 400 - asked);
    assert!(
        asked <= 121,
        "the provider is asked no more than the line holds"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn counts_asked_again_after_a_429_wait_their_turn_in_the_same_line() {
    let door = CountingDoor::new(|index| {
        if index < 120 {
            return (429, "Retry-After: 0\r\n", Duration::ZERO);
        }
        (200, "", Duration::ZERO)
    })
    .await;
    let sources = burst(
        &door.client(),
        (0..200)
            .map(|index| format!("installation:{index}"))
            .collect(),
    )
    .await;
    let asked = door.asked();
    println!("sources {:?}, asked {asked}", tally(&sources));
    assert!(
        asked <= 121,
        "a count asked again takes a place in the same line, so the provider is asked no more than the line holds"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hold_stops_the_counts_already_in_line_before_they_are_sent() {
    let door = CountingDoor::new(|_| (429, "Retry-After: 30\r\n", Duration::ZERO)).await;
    let sources = burst(
        &door.client(),
        (0..200)
            .map(|index| format!("installation:{index}"))
            .collect(),
    )
    .await;
    let asked = door.asked();
    println!("sources {:?}, asked {asked}", tally(&sources));
    assert!(asked <= 3, "only counts sent before the first 429 arrived");
    // Those that find the line full before the 429 fall back paced: none do where the door answers first.
    assert!(
        tally(&sources)
            .into_keys()
            .all(|source| ["paced", "rate_limited"].contains(&source)),
        "every count falls back"
    );
    assert!(tally(&sources)["rate_limited"] >= 100, "the counts in line");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_count_dropped_before_its_turn_gives_its_place_back() {
    let door = CountingDoor::new(|_| (200, "", Duration::ZERO)).await;
    let client = door.client();
    let prepared = Arc::new(client.prepare(request(), &profile()).unwrap());
    let abandoned: Vec<_> = (0..120)
        .map(|index| {
            let client = client.clone();
            let prepared = prepared.clone();
            tokio::spawn(async move {
                let _ = client
                    .count(&prepared, &format!("installation:{index}"))
                    .await;
            })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(20)).await;
    for count in &abandoned {
        count.abort();
    }
    for count in abandoned {
        let _ = count.await;
    }
    let honest = client.count(&prepared, "account:honest").await.unwrap();
    println!(
        "asked {} before the honest count, which was {:?}",
        door.asked() - 1,
        honest.source
    );
    assert_eq!(honest.source, CountSource::Provider);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_principal_holds_one_place_in_line_so_its_flood_leaves_room_for_another() {
    let door = CountingDoor::new(|_| (200, "", Duration::from_millis(50))).await;
    let client = door.client();
    let flood = burst(&client, vec!["installation:flood".to_owned(); 200]);
    let honest = async {
        tokio::time::sleep(Duration::from_millis(5)).await;
        burst(&client, vec!["account:honest".to_owned()]).await
    };
    let (flood, honest) = tokio::join!(flood, honest);
    println!("flood {:?}, honest {:?}", tally(&flood), honest);
    assert_eq!(honest[0].0, CountSource::Provider);
    assert!(tally(&flood)["provider"] <= 4);
    assert!(
        flood
            .iter()
            .filter(|(source, _)| *source != CountSource::Provider)
            .all(
                |(source, at_once)| *source == CountSource::Fallback(CountFallback::Paced)
                    && *at_once
            ),
        "every count of the flood that finds its principal in line falls back at once"
    );
}

#[tokio::test]
async fn a_photo_under_a_fallback_reserves_its_models_largest_image_count_whatever_its_encoded_size()
 {
    let fixture = HttpFixture::new(vec![(503, "{}".into(), Duration::ZERO); 3]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    use base64::Engine;
    let photo = |size: usize| {
        let mut jpeg = b"\xff\xd8\xff".to_vec();
        jpeg.resize(size, 0x5a);
        let data = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        json!({"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":data}})
    };
    let mut fallbacks = Vec::new();
    for parts in [
        json!([{"text":"what is in this photo?"},{"image":{"mediaType":"image/jpeg","data":photo(200 * 1024)["source"]["data"]}}]),
        json!([{"text":"what is in this photo?"},{"image":{"mediaType":"image/jpeg","data":photo(3)["source"]["data"]}}]),
        json!([{"text":"what is in this photo?"}]),
    ] {
        let request = TextRequest::parse(
            json!({"model":"large","messages":[{"role":"user","parts":parts}],"output":{"maxTokens":2048}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        let prepared = client.prepare(request, &profile()).unwrap();
        let count = client.count(&prepared, "account:fixture").await.unwrap();
        assert_eq!(
            count.source,
            CountSource::Fallback(CountFallback::Unavailable)
        );
        fallbacks.push(count.input_tokens);
    }
    println!("fallback input: 200 KiB photo, 3-byte photo, no photo: {fallbacks:?}");
    let block = serde_json::to_string(&photo(0)).unwrap().len() as u64 + ",".len() as u64;
    assert_eq!(fallbacks[0], fallbacks[1]);
    assert_eq!(fallbacks[0], fallbacks[2] + 4784 + block);
}

#[tokio::test]
async fn a_dispatched_request_is_never_sent_again_whatever_its_failure() {
    let mut sent = Vec::new();
    for answer in [
        |_| (0, "", Duration::ZERO),
        |_| (500, "", Duration::ZERO),
        |_| (503, "retry-after: 1\r\n", Duration::ZERO),
        |_| (529, "retry-after: 1\r\n", Duration::ZERO),
    ] {
        let door = CountingDoor::new(answer).await;
        let client = door.client();
        let outcome = client
            .run(client.prepare(request(), &profile()).unwrap(), 1024, |_| {})
            .await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let failure = outcome.failure.expect("the request failed");
        sent.push((failure.code, failure.certainty, door.asked()));
    }
    assert_eq!(
        sent,
        [
            (FailureCode::ProviderFailed, Certainty::Assumed, 1),
            (FailureCode::ProviderUnavailable, Certainty::Unconsumed, 1),
            (FailureCode::ProviderUnavailable, Certainty::Unconsumed, 1),
            (FailureCode::ProviderUnavailable, Certainty::Unconsumed, 1),
        ]
    );
}

#[test]
fn parts_and_fields_a_caller_might_smuggle_to_the_provider_are_refused() {
    for body in [
        json!({"model":"large","messages":[{"role":"user","parts":[{"document":{"mediaType":"application/pdf","data":"JVBERi0="}}]}],"output":{"maxTokens":10}}),
        json!({"model":"large","messages":[{"role":"user","parts":[{"text":"x","cache_control":{"type":"ephemeral","ttl":"1h"}}]}],"output":{"maxTokens":10}}),
        json!({"model":"large","tools":[{"name":"t","description":"d","input":{"type":"object"},"cache_control":{"type":"ephemeral","ttl":"1h"}}],"messages":[{"role":"user","parts":[{"text":"x"}]}],"output":{"maxTokens":10}}),
        json!({"model":"large","messages":[{"role":"user","parts":[{"text":"x"}]}],"output":{"maxTokens":10},"metadata":{"user_id":"x"}}),
        json!({"model":"large","messages":[{"role":"assistant","parts":[{"text":"x"}],"carry":null},{"role":"tool","results":[{"id":"a","content":[{"type":"text","text":"x","cache_control":{"type":"ephemeral","ttl":"1h"}}],"isError":false}]}],"output":{"maxTokens":10}}),
    ] {
        assert!(TextRequest::parse(body.to_string().as_bytes()).is_err());
    }
}

#[tokio::test]
async fn a_byte_ceiling_covers_every_byte_of_dense_text_in_any_script() {
    let texts = [
        "The quick brown fox jumps over the lazy dog. ".repeat(140),
        "€".repeat(2000),
        "😀".repeat(1500),
        "👨‍👩‍👧‍👦".repeat(240),
        "龍鷹鳳麟".repeat(500),
        "∑∫√∂∇≈≠≤≥".repeat(200),
        "e\u{301}\u{302}\u{303}".repeat(800),
        "\u{1}\u{2}\u{3}".repeat(700),
        "𝔄𝔅ℭ𝔇𝔈".repeat(300),
    ];
    let mut fixture = HttpFixture::new(vec![(503, "{}".into(), Duration::ZERO); texts.len()]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    for text in texts {
        let request = TextRequest::parse(
            json!({"model":"large","messages":[{"role":"user","parts":[{"text":text}]}],"output":{"maxTokens":2048}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        let count = client
            .count(
                &client.prepare(request, &profile()).unwrap(),
                "account:fixture",
            )
            .await
            .unwrap();
        let (_, mut wire) = fixture.requests.recv().await.unwrap();
        wire["max_tokens"] = json!(2048);
        wire["stream"] = json!(true);
        assert_eq!(
            count.source,
            CountSource::Fallback(CountFallback::Unavailable)
        );
        assert_eq!(
            count.input_tokens,
            serde_json::to_vec(&wire).unwrap().len() as u64
        );
        assert!(count.input_tokens > text.len() as u64);
    }
}

fn held(value: &Value) -> usize {
    match value {
        Value::Array(items) => {
            items.capacity() * size_of::<Value>() + items.iter().map(held).sum::<usize>()
        }
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| {
                key.capacity() + size_of::<String>() + size_of::<Value>() + held(value)
            })
            .sum(),
        Value::String(text) => text.capacity(),
        _ => 0,
    }
}

#[tokio::test]
async fn a_tool_inputs_parsed_form_fits_the_bytes_its_answer_reserves_and_one_element_more_fails_as_limit()
 {
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let run = async |tokens: u32, input: &str| {
        let mut answer = [
            event(json!({"type":"message_start","message":{"id":"msg_input","type":"message","role":"assistant","content":[],"model":"claude-opus-5","stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":10,"output_tokens":1}}})),
            event(json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_input","name":"lookup","input":{}}})),
        ]
        .concat();
        for piece in input.as_bytes().chunks(4096) {
            answer.push_str(&event(json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":std::str::from_utf8(piece).unwrap()}})));
        }
        answer.push_str(&event(json!({"type":"content_block_stop","index":0})));
        answer.push_str(&event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":tokens}})));
        answer.push_str(&event(json!({"type":"message_stop"})));
        let fixture = HttpFixture::new(vec![(200, answer, Duration::ZERO)]).await;
        let client = Anthropic::new(
            &fixture.url,
            Secret::new("test".into()),
            CarryKey::new([7; 32]),
        )
        .unwrap();
        let mut asked = serde_json::to_value(request()).unwrap();
        asked["output"] = json!({"maxTokens":tokens});
        let asked = TextRequest::parse(asked.to_string().as_bytes()).unwrap();
        client
            .run(client.prepare(asked, &profile()).unwrap(), tokens, |_| {})
            .await
    };
    type Shape = (&'static str, fn(usize) -> String);
    let shapes: [Shape; 2] = [
        ("zeros", |count| {
            format!("{{\"a\":[{}0]}}", "0,".repeat(count))
        }),
        ("fields", |count| {
            format!(
                "{{{}\"z\":0}}",
                (0..count)
                    .map(|n| format!("\"{n:x}\":0,"))
                    .collect::<String>()
            )
        }),
    ];
    let mut fits = vec![];
    for tokens in [2_000, 16_000] {
        let reserved = AnswerBound::new(tokens).content;
        for (name, shape) in shapes {
            let (mut kept, mut refused) = (0, reserved / 2);
            while refused - kept > 1 {
                let middle = (kept + refused) / 2;
                if run(tokens, &shape(middle)).await.failure.is_none() {
                    kept = middle;
                } else {
                    refused = middle;
                }
            }
            let outcome = run(tokens, &shape(kept)).await;
            let input = outcome
                .message
                .and_then(|message| message.parts.into_iter().next())
                .map(|part| {
                    let Part::ToolCall { tool_call } = part else {
                        return usize::MAX;
                    };
                    held(&tool_call.input)
                });
            let more = run(tokens, &shape(kept + 1))
                .await
                .failure
                .map(|failure| failure.kind);
            fits.push((
                tokens,
                name,
                input.is_some_and(|held| held <= reserved),
                more,
            ));
        }
    }
    assert_eq!(
        fits,
        [
            (2_000, "zeros", true, Some(FailureKind::Limit)),
            (2_000, "fields", true, Some(FailureKind::Limit)),
            (16_000, "zeros", true, Some(FailureKind::Limit)),
            (16_000, "fields", true, Some(FailureKind::Limit)),
        ]
    );
}

#[tokio::test]
async fn a_tool_call_the_next_request_would_refuse_never_reaches_the_caller_and_its_answer_fails_from_its_usage()
 {
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let nested = |levels: usize| (1..levels).fold(json!({}), |inner, _| json!({"a": inner}));
    let answer = |id: &str, name: &str, started: Value, partial: String| {
        [
            event(json!({"type":"message_start","message":{"role":"assistant","content":[],"usage":{"input_tokens":101,"output_tokens":1}}})),
            event(json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_kept","name":"lookup","input":{}}})),
            event(json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"one\"}"}})),
            event(json!({"type":"content_block_stop","index":0})),
            event(json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":id,"name":name,"input":started}})),
            event(json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":partial}})),
            event(json!({"type":"content_block_stop","index":1})),
            event(json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}})),
            event(json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"after"}})),
            event(json!({"type":"content_block_stop","index":2})),
            event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":44}})),
            event(json!({"type":"message_stop"})),
        ]
        .concat()
    };
    let cases = [
        (
            "tool_depth",
            answer("toolu_bad", "lookup", json!({}), nested(59).to_string()),
        ),
        (
            "tool_depth",
            answer("toolu_bad", "lookup", json!({}), nested(100).to_string()),
        ),
        (
            "tool_depth",
            answer("toolu_bad", "lookup", json!({}), nested(200).to_string()),
        ),
        (
            "tool_depth",
            answer("toolu_bad", "lookup", nested(59), String::new()),
        ),
        (
            "tool_depth",
            answer("toolu_bad", "lookup", nested(200), String::new()),
        ),
        (
            "tool_id_length",
            answer(&"a".repeat(129), "lookup", json!({}), "{}".into()),
        ),
        (
            "tool_id_length",
            answer(&"a".repeat(200), "lookup", json!({}), "{}".into()),
        ),
        (
            "tool_id_length",
            answer("", "lookup", json!({}), "{}".into()),
        ),
        (
            "tool_name",
            answer("toolu_bad", "list_notes ", json!({}), "{}".into()),
        ),
        (
            "tool_name",
            answer("toolu_bad", "gym.list_notes", json!({}), "{}".into()),
        ),
        ("tool_name", answer("toolu_bad", "", json!({}), "{}".into())),
        (
            "tool_name",
            answer("toolu_bad", &"n".repeat(65), json!({}), "{}".into()),
        ),
    ];
    let fixture = HttpFixture::new(
        cases
            .iter()
            .map(|(_, answer)| (200, answer.clone(), Duration::ZERO))
            .collect(),
    )
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let mut ends = vec![];
    for (label, _) in &cases {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                1024,
                move |event| {
                    let _ = sender.send(owned(event));
                },
            )
            .await;
        let mut events = Vec::new();
        while let Ok((kind, data)) = receiver.try_recv() {
            events.push((kind, data.get("id").cloned().unwrap_or(data)));
        }
        ends.push((
            *label,
            events,
            outcome.usage,
            outcome.stop,
            outcome.message.is_some(),
            outcome.failure.map(|failure| {
                (
                    failure.code,
                    failure.certainty,
                    failure.kind,
                    failure.tool.map(ToolFault::as_str),
                )
            }),
        ));
    }
    assert_eq!(
        ends,
        cases
            .map(|(label, _)| (
                label,
                vec![("toolCall", json!("toolu_kept"))],
                Some(Usage {
                    input_tokens: 101,
                    output_tokens: 44,
                    ..Usage::default()
                }),
                Some(Stop::ToolCalls),
                false,
                Some((
                    FailureCode::ProviderFailed,
                    Certainty::Assumed,
                    FailureKind::Protocol,
                    Some(label)
                )),
            ))
            .to_vec()
    );
}

#[tokio::test]
async fn a_frame_too_deep_to_read_that_starts_no_tool_call_fails_its_answer_against_the_provider_from_its_usage()
 {
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let nested = |levels: usize| (0..levels).fold(json!(0), |inner, _| json!([inner]));
    let started = event(
        json!({"type":"message_start","message":{"role":"assistant","content":[],"usage":{"input_tokens":101,"output_tokens":1}}}),
    );
    let answer = |inserted: Value| {
        [
            started.clone(),
            event(inserted),
            event(
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            ),
            event(
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hello"}}),
            ),
            event(json!({"type":"content_block_stop","index":0})),
            event(
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":44}}),
            ),
            event(json!({"type":"message_stop"})),
        ]
        .concat()
    };
    let usage = Some(Usage {
        input_tokens: 101,
        output_tokens: 44,
        ..Usage::default()
    });
    let protocol = Some((
        FailureCode::ProviderFailed,
        Certainty::Assumed,
        FailureKind::Protocol,
        None,
        None,
    ));
    let cases = [
        (
            "a ping at the bound",
            answer(json!({"type":"ping","pad":nested(59)})),
            vec![("text", json!("hello"))],
            usage,
            Some(Stop::Completed),
            true,
            None,
        ),
        (
            "a ping a level past it",
            answer(json!({"type":"ping","pad":nested(60)})),
            vec![],
            usage,
            Some(Stop::Completed),
            false,
            protocol,
        ),
        (
            "a ping past serde's recursion limit",
            answer(json!({"type":"ping","pad":nested(200)})),
            vec![],
            usage,
            Some(Stop::Completed),
            false,
            protocol,
        ),
        (
            "an event the adapter does not know",
            answer(json!({"type":"future_event","pad":nested(60)})),
            vec![],
            usage,
            Some(Stop::Completed),
            false,
            protocol,
        ),
        (
            "a text block's start",
            answer(
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"","pad":nested(59)}}),
            ),
            vec![],
            usage,
            Some(Stop::Completed),
            false,
            protocol,
        ),
        (
            "a tool's input delta",
            answer(
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{}","pad":nested(59)}}),
            ),
            vec![],
            usage,
            Some(Stop::Completed),
            false,
            protocol,
        ),
        (
            "an error that ends the stream",
            [
                started.clone(),
                event(
                    json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded","details":nested(59)}}),
                ),
            ]
            .concat(),
            vec![],
            None,
            None,
            false,
            protocol,
        ),
    ];
    let fixture = HttpFixture::new(
        cases
            .iter()
            .map(|(_, answer, ..)| (200, answer.clone(), Duration::ZERO))
            .collect(),
    )
    .await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let mut ends = vec![];
    for (case, ..) in &cases {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let outcome = client
            .run(
                client.prepare(request(), &profile()).unwrap(),
                1024,
                move |event| {
                    let _ = sender.send(owned(event));
                },
            )
            .await;
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        ends.push((
            *case,
            events,
            outcome.usage,
            outcome.stop,
            outcome.message.is_some(),
            outcome.failure.map(|failure| {
                (
                    failure.code,
                    failure.certainty,
                    failure.kind,
                    failure.tool.map(ToolFault::as_str),
                    failure.service_bound(),
                )
            }),
        ));
    }
    assert_eq!(
        ends,
        cases
            .map(|(case, _, events, usage, stop, message, failure)| (
                case, events, usage, stop, message, failure
            ))
            .to_vec()
    );
}

#[tokio::test]
async fn a_tool_call_at_every_bound_reaches_the_caller_and_its_echo_is_a_request_the_service_takes()
{
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let nested = |levels: usize| (1..levels).fold(json!({}), |inner, _| json!({"a": inner}));
    let (id, name, input) = ("a".repeat(128), "n".repeat(64), nested(58));
    let answer = [
        event(json!({"type":"message_start","message":{"role":"assistant","content":[],"usage":{"input_tokens":101,"output_tokens":1}}})),
        event(json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}})),
        event(json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":input.to_string()}})),
        event(json!({"type":"content_block_stop","index":0})),
        event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":44}})),
        event(json!({"type":"message_stop"})),
    ]
    .concat();
    let fixture = HttpFixture::new(vec![(200, answer, Duration::ZERO)]).await;
    let client = Anthropic::new(
        &fixture.url,
        Secret::new("test".into()),
        CarryKey::new([7; 32]),
    )
    .unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let outcome = client
        .run(
            client.prepare(request(), &profile()).unwrap(),
            1024,
            move |event| {
                let _ = sender.send(owned(event));
            },
        )
        .await;
    assert_eq!(
        receiver.try_recv().ok(),
        Some(("toolCall", json!({"id":id,"name":name,"input":input})))
    );
    assert!(receiver.try_recv().is_err());
    assert_eq!(
        (outcome.stop, outcome.failure.is_none()),
        (Some(Stop::ToolCalls), true)
    );
    let message = serde_json::to_value(outcome.message.unwrap()).unwrap();
    let echo = |message: Value| {
        let mut body = serde_json::to_value(request()).unwrap();
        let id = message["parts"][0]["toolCall"]["id"].clone();
        let messages = body["messages"].as_array_mut().unwrap();
        messages.push(message);
        messages.push(json!({"role":"tool","results":[{"id":id,"content":"one","isError":false}]}));
        TextRequest::parse(&serde_json::to_vec(&body).unwrap())
    };
    assert!(echo(message.clone()).is_ok());
    for (field, past) in [
        ("input", nested(59)),
        ("id", json!("a".repeat(129))),
        ("name", json!("n".repeat(65))),
        ("name", json!("gym.list_notes")),
    ] {
        let mut beyond = message.clone();
        beyond["parts"][0]["toolCall"][field] = past;
        assert!(
            matches!(echo(beyond), Err(ValidationError::InvalidRequest)),
            "{field}"
        );
    }
}
