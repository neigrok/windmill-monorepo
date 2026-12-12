use std::time::Duration;

use ai_providers::{
    Certainty, FailureCode, FailureKind, LiveClient, LiveConfig, LiveEvent, LiveSession, Secret,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::mpsc};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};

#[test]
fn live_content_has_no_debug_or_display() {
    static_assertions::assert_not_impl_any!(LiveConfig: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(LiveEvent: std::fmt::Debug, std::fmt::Display);
    static_assertions::assert_not_impl_any!(LiveSession: std::fmt::Debug, std::fmt::Display);
}

#[tokio::test]
#[allow(clippy::result_large_err)]
async fn openai_sends_pcm_without_language_hints_and_preserves_item_order() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/v1/realtime?intent=transcription",
        listener.local_addr().unwrap()
    );
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = accept_hdr_async(socket, |request: &Request, response: Response| {
            assert_eq!(
                request.uri().to_string(),
                "/v1/realtime?intent=transcription"
            );
            assert_eq!(request.headers()["authorization"], "Bearer test-key");
            Ok(response)
        })
        .await
        .unwrap();
        let config: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        tx.send(config.clone()).unwrap();
        socket
            .send(Message::Text(
                json!({"type":"session.updated","session":config["session"]})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        for _ in 0..3 {
            let message = socket.next().await.unwrap().unwrap();
            tx.send(serde_json::from_str(message.to_text().unwrap()).unwrap())
                .unwrap();
        }
        for event in [
            json!({"type":"input_audio_buffer.committed","item_id":"one","previous_item_id":null}),
            json!({"type":"input_audio_buffer.committed","item_id":"two","previous_item_id":"one"}),
            json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"two","content_index":0,"delta":"Sec"}),
            json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"two","content_index":0,"transcript":"Second"}),
            json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"one","content_index":0,"transcript":"First"}),
        ] {
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .unwrap();
        }
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    });
    let client = LiveClient::new(LiveConfig {
        url,
        key: Secret::new("test-key".into()),
        model: "gpt-live-transcribe".into(),
        delay: "low".into(),
    })
    .unwrap();
    let mut session = client.open().await.unwrap();
    let settings = json!({"type":"session.update","session":{"type":"transcription","audio":{"input":{"format":{"type":"audio/pcm","rate":24000},"transcription":{"model":"gpt-live-transcribe","delay":"low"},"turn_detection":null}}}});
    assert_eq!(rx.recv().await.unwrap(), settings);
    session.context(&["Windmill".into()]).await.unwrap();
    session.send_audio(&[0, 1, 2, 3]).await.unwrap();
    session.commit().await.unwrap();
    let mut context = settings;
    context["session"]["audio"]["input"]["transcription"]["keywords"] = json!(["Windmill"]);
    assert_eq!(rx.recv().await.unwrap(), context);
    assert_eq!(
        rx.recv().await.unwrap(),
        json!({"type":"input_audio_buffer.append","audio":"AAECAw=="})
    );
    assert_eq!(
        rx.recv().await.unwrap(),
        json!({"type":"input_audio_buffer.commit"})
    );
    assert!(
        matches!(session.next_event().await.unwrap(),LiveEvent::Committed{item_id,previous_item_id} if item_id=="one" && previous_item_id.is_none())
    );
    assert!(
        matches!(session.next_event().await.unwrap(),LiveEvent::Committed{item_id,previous_item_id} if item_id=="two" && previous_item_id.as_deref()==Some("one"))
    );
    assert!(
        matches!(session.next_event().await.unwrap(),LiveEvent::Text{item_id,delta} if item_id=="two" && delta=="Sec")
    );
    assert!(
        matches!(session.next_event().await.unwrap(),LiveEvent::Completed{item_id,text} if item_id=="two" && text=="Second")
    );
    assert!(
        matches!(session.next_event().await.unwrap(),LiveEvent::Completed{item_id,text} if item_id=="one" && text=="First")
    );
    assert!(session.context(&["late".into()]).await.is_err());
    assert!(session.send_audio(&[0]).await.is_err());
    assert!(session.send_audio(&[]).await.is_err());
    assert!(session.send_audio(&vec![0; 65538]).await.is_err());
    session.close().await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn malformed_provider_event_fails_without_exposing_error_text() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/realtime?intent=transcription",
        listener.local_addr().unwrap()
    );
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
        let config: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        socket
            .send(Message::Text(
                json!({"type":"session.updated","session":config["session"]})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        socket.send(Message::Text(json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"one","transcript":3,"message":"PRIVATE_EVENT_CONTENT"}).to_string().into())).await.unwrap();
    });
    let client = LiveClient::new(LiveConfig {
        url,
        key: Secret::new("test".into()),
        model: "gpt-live-transcribe".into(),
        delay: "low".into(),
    })
    .unwrap();
    let mut session = client.open().await.unwrap();
    let failure = match session.next_event().await {
        Err(failure) => failure,
        Ok(_) => panic!("accepted malformed transcript"),
    };
    assert_eq!(
        (failure.code, failure.certainty),
        (FailureCode::ProviderFailed, Certainty::Assumed)
    );
    assert!(!format!("{failure:?}").contains("PRIVATE_EVENT_CONTENT"));
    task.await.unwrap();
}

#[test]
fn session_configuration_cannot_smuggle_a_model_or_identity_into_query() {
    for url in [
        "wss://example.test/v1/realtime?model=gpt-live-transcribe",
        "wss://example.test/v1/realtime?intent=transcription&user=private",
        "wss://key@example.test/v1/realtime?intent=transcription",
        "wss://example.test/v1/realtime?intent=transcription&intent=transcription",
    ] {
        assert!(
            LiveClient::new(LiveConfig {
                url: url.into(),
                key: Secret::new("test".into()),
                model: "gpt-live-transcribe".into(),
                delay: "low".into()
            })
            .is_err()
        );
    }
}

async fn provider_after_its_session_update(
    listener: TcpListener,
) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
    let (socket, _) = listener.accept().await.unwrap();
    let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
    let config: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    socket
        .send(Message::Text(
            json!({"type":"session.updated","session":config["session"]})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    socket
}

fn live_client(listener: &TcpListener) -> LiveClient {
    LiveClient::new(LiveConfig {
        url: format!(
            "ws://{}/v1/realtime?intent=transcription",
            listener.local_addr().unwrap()
        ),
        key: Secret::new("test".into()),
        model: "gpt-live-transcribe".into(),
        delay: "low".into(),
    })
    .unwrap()
}

fn delta(text: &str) -> Message {
    Message::Text(
        json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"one","delta":text})
            .to_string()
            .into(),
    )
}

#[tokio::test]
async fn pings_the_provider_is_slow_to_read_the_answers_to_leave_one_pong_for_the_newest_and_the_session_lives()
 {
    const PINGS: u64 = 300_000;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = live_client(&listener);
    let provider = tokio::spawn(async move {
        let mut socket = provider_after_its_session_update(listener).await;
        for index in 0..PINGS {
            let mut payload = index.to_be_bytes().to_vec();
            payload.resize(125, 7);
            socket.send(Message::Ping(payload.into())).await.unwrap();
        }
        socket.send(delta("after the pings")).await.unwrap();
        let mut answered = Vec::new();
        while answered.last() != Some(&(PINGS - 1)) {
            match tokio::time::timeout(Duration::from_secs(30), socket.next()).await {
                Ok(Some(Ok(Message::Pong(payload)))) => {
                    assert_eq!(payload[8..], [7; 117]);
                    answered.push(u64::from_be_bytes(payload[..8].try_into().unwrap()));
                }
                Ok(Some(Ok(_))) => {}
                _ => return answered,
            }
        }
        socket.send(delta("after the pongs")).await.unwrap();
        answered
    });
    let mut session = client.open().await.unwrap();
    let mut events = Vec::new();
    while events.len() < 2 {
        let event = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                tokio::select! {
                    event = session.next_event() => break event,
                    () = tokio::time::sleep(Duration::from_millis(20)) => {}
                }
            }
        })
        .await
        .expect("the provider's event did not arrive");
        match event {
            Ok(LiveEvent::Text { item_id, delta }) if item_id == "one" => events.push(delta),
            Ok(LiveEvent::Closed) => panic!("the session lost its provider: closed"),
            Ok(_) => panic!("the session lost its provider: another event"),
            Err(_) => panic!("the session lost its provider: failed"),
        }
    }
    let answered = provider.await.unwrap();
    println!(
        "{PINGS} pings the provider read only after it sent them: {} pongs, the last for ping {:?}",
        answered.len(),
        answered.last()
    );
    assert_eq!(events, ["after the pings", "after the pongs"]);
    assert!(!session.is_closed());
    assert!(answered.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(answered.last(), Some(&(PINGS - 1)));
    assert!(
        (answered.len() as u64) < PINGS / 2,
        "every pong was queued, so a provider that does not read grows the session without bound"
    );
}

#[tokio::test]
async fn audio_the_provider_does_not_read_fails_the_session_within_its_write_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = live_client(&listener);
    let (done, finished) = tokio::sync::oneshot::channel::<()>();
    let provider = tokio::spawn(async move {
        let socket = provider_after_its_session_update(listener).await;
        let _ = finished.await;
        drop(socket);
    });
    let mut session = client.open().await.unwrap();
    let started = std::time::Instant::now();
    let mut sent = 0;
    let failure = loop {
        match session.send_audio(&[1; 64 * 1024]).await {
            Ok(()) => sent += 1,
            Err(failure) => break failure,
        }
        assert!(
            sent < 1_000,
            "the session kept taking audio the provider never read"
        );
    };
    println!(
        "audio frames sent before the session failed: {sent}, after {:?}",
        started.elapsed()
    );
    let _ = done.send(());
    provider.await.unwrap();
    assert_eq!(
        (failure.code, failure.certainty, failure.kind),
        (
            FailureCode::ProviderFailed,
            Certainty::Assumed,
            FailureKind::Timeout
        ),
        "the write deadline ended the session"
    );
    assert!(session.is_closed());
}

#[tokio::test]
async fn a_secure_provider_url_opens_tls_in_a_build_that_carries_both_crypto_backends() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = LiveClient::new(LiveConfig {
        url: format!(
            "wss://{}/v1/realtime?intent=transcription",
            listener.local_addr().unwrap()
        ),
        key: Secret::new("test".into()),
        model: "gpt-live-transcribe".into(),
        delay: "low".into(),
    })
    .unwrap();
    let provider = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        drop(socket);
    });

    let failure = client.open().await.err().unwrap();

    assert_eq!(
        (
            failure.code,
            failure.certainty,
            failure.kind,
            failure.http_status,
            failure.request_id,
            failure.key_account_fault,
            failure.refusal,
        ),
        (
            FailureCode::ProviderUnavailable,
            Certainty::Unconsumed,
            FailureKind::Connect,
            None,
            None,
            false,
            None,
        )
    );
    provider.await.unwrap();
}

fn openai_error(kind: &str, code: Option<&str>) -> Message {
    Message::Text(
        json!({"type":"error","event_id":"event_1","error":{"type":kind,"code":code,"message":"PRIVATE_PROVIDER_ERROR_TEXT","param":null,"event_id":null}})
            .to_string()
            .into(),
    )
}

#[tokio::test]
async fn an_error_event_at_the_open_blames_the_key_or_the_account_only_when_its_code_or_type_names_them()
 {
    let errors = [
        ("invalid_request_error", Some("invalid_api_key"), true),
        ("invalid_request_error", Some("insufficient_quota"), true),
        (
            "invalid_request_error",
            Some("credit_balance_exhausted"),
            true,
        ),
        (
            "invalid_request_error",
            Some("api_key_spend_limit_exceeded"),
            true,
        ),
        (
            "invalid_request_error",
            Some("project_spend_limit_exceeded"),
            true,
        ),
        (
            "invalid_request_error",
            Some("organization_spend_limit_exceeded"),
            true,
        ),
        (
            "invalid_request_error",
            Some("organization_usage_limit_exceeded"),
            true,
        ),
        (
            "insufficient_quota",
            Some("a_billing_code_added_later"),
            true,
        ),
        ("invalid_request_error", Some("invalid_value"), false),
        ("rate_limit_error", Some("rate_limit_exceeded"), false),
        ("server_error", None, false),
    ];
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = live_client(&listener);
    let provider = tokio::spawn(async move {
        for (kind, code, _) in errors {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            socket.next().await.unwrap().unwrap();
            socket.send(openai_error(kind, code)).await.unwrap();
            let _ = socket.close(None).await;
        }
    });
    let mut failures = Vec::new();
    for _ in errors {
        let Err(failure) = client.open().await else {
            panic!("a session opened on an error event");
        };
        assert!(!format!("{failure:?}").contains("PRIVATE_PROVIDER_ERROR_TEXT"));
        failures.push((
            failure.code,
            failure.certainty,
            failure.kind,
            failure.key_account_fault,
        ));
    }
    provider.await.unwrap();
    assert_eq!(
        failures,
        errors
            .iter()
            .map(|(_, _, fault)| (
                FailureCode::ProviderUnavailable,
                Certainty::Unconsumed,
                if *fault {
                    FailureKind::KeyOrAccount
                } else {
                    FailureKind::ProviderError
                },
                *fault,
            ))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn an_error_event_in_an_open_session_blames_the_key_or_the_account_only_when_its_code_names_them()
 {
    let errors = [
        ("invalid_request_error", Some("invalid_api_key"), true),
        ("insufficient_quota", Some("credit_balance_exhausted"), true),
        ("server_error", None, false),
    ];
    let mut failures = Vec::new();
    for (kind, code, _) in errors {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = live_client(&listener);
        let provider = tokio::spawn(async move {
            let mut socket = provider_after_its_session_update(listener).await;
            socket.send(openai_error(kind, code)).await.unwrap();
            let _ = socket.close(None).await;
        });
        let mut session = client.open().await.unwrap();
        let Ok(LiveEvent::Failed {
            item_id: None,
            failure,
        }) = session.next_event().await
        else {
            panic!("an error event did not fail the session");
        };
        assert!(!format!("{failure:?}").contains("PRIVATE_PROVIDER_ERROR_TEXT"));
        failures.push((
            failure.code,
            failure.certainty,
            failure.kind,
            failure.key_account_fault,
        ));
        provider.await.unwrap();
    }
    assert_eq!(
        failures,
        errors
            .iter()
            .map(|(_, _, fault)| (
                FailureCode::ProviderFailed,
                Certainty::Assumed,
                if *fault {
                    FailureKind::KeyOrAccount
                } else {
                    FailureKind::ProviderError
                },
                *fault,
            ))
            .collect::<Vec<_>>()
    );
}
