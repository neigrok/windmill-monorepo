mod support;

use ai_domain::*;
use ai_server::{
    Service,
    config::{CALL_TIMEOUT, DATABASE_DEADLINE},
    guards::Arrival,
    public_router,
};
use ai_storage::{Cause, Ledger, LedgerError};
use axum::{Json, Router, body::Body, http::header, response::IntoResponse, routing::post};
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use support::{
    Database, NOW,
    capture::{Captured, Keep},
    sign,
};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use tokio_util::sync::CancellationToken;

async fn ledger(db: &Database) -> Ledger {
    db.ledger(&support::policy()).await
}
fn identity(name: &str) -> Identity {
    Identity {
        principal: Principal::Account(name.into()),
        plan: Plan::One,
        owner_grant: true,
        installation: None,
        client: Client::Web,
    }
}
fn admission(who: &Identity, id: &str, live: bool) -> Admission {
    Admission {
        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
        identity: who.clone(),
        caller_id: CallerId::new(id.into()).unwrap(),
        label: "other".into(),
        requested: ModelClass::Small,
        expected_route: ModelRoute {
            provider: if live {
                Provider::OpenAi
            } else {
                Provider::Anthropic
            },
            model: if live {
                "gpt-live-transcribe"
            } else {
                "claude-haiku-4-5"
            }
            .into(),
            served: ModelClass::Small,
        },
        reservation: if live {
            Reservation::Transcription
        } else {
            Reservation::Text(TextBudget {
                input_tokens: 10,
                max_tokens: 10,
                min_tokens: None,
                cache: false,
            })
        },
    }
}
fn admitted(value: AdmissionOutcome) -> Call {
    match value {
        AdmissionOutcome::Admitted(c) => c,
        _ => panic!("expected admission"),
    }
}
fn settlement(charge: Charge) -> Settlement {
    Settlement {
        charge,
        stop: Some(Stop::Completed),
        code: None,
        provider_request_id: None,
    }
}
fn pass(name: &str) -> String {
    sign(
        json!({"aud":"ai","env":"development","iat":NOW,"exp":NOW+600000,"sub":{"account":name},"plan":"one","ownerGrant":true,"client":"web"}),
    )
}
async fn service(
    db: &Database,
    live_url: Option<String>,
    text_url: Option<String>,
) -> Arc<Service> {
    Arc::new(
        db.service(
            support::policy(),
            text_url.map(|url| support::anthropic(&url, "fake")),
            live_url.map(|url| support::live_client(url, "fake")),
        )
        .await,
    )
}

#[tokio::test]
async fn stalled_provider_context_does_not_block_session_drain() {
    let db = Database::new().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let release = CancellationToken::new();
    let provider_release = release.clone();
    let provider = tokio::spawn(async move {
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
        provider_release.cancelled().await;
        drop(socket);
    });
    let service = service(
        &db,
        Some(format!("ws://{address}/realtime?intent=transcription")),
        None,
    )
    .await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let stop = CancellationToken::new();
    let server = tokio::spawn(ai_server::listeners::serve(
        listener,
        public_router(service.clone()),
        stop.clone(),
    ));
    let mut request = format!("ws://{address}/v1/calls/context_backpressure_review/transcription")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        header::AUTHORIZATION,
        format!("Bearer {}", pass("context-review"))
            .parse()
            .unwrap(),
    );
    request.headers_mut().insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        "wm-live.v1".parse().unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let started: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(started["type"], "started");
    let sender = tokio::spawn(async move {
        let context = json!({"type":"context","keywords":vec!["a".repeat(256);128]}).to_string();
        for _ in 0..2048 {
            if socket
                .send(Message::Text(context.clone().into()))
                .await
                .is_err()
            {
                break;
            }
        }
        socket
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    service.drain.cancel();
    let drained = tokio::time::timeout(Duration::from_secs(6), async {
        while !service.active.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .is_ok();
    release.cancel();
    provider.await.unwrap();
    sender.abort();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !service.active.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    stop.cancel();
    server.await.unwrap();
    drop(service);
    db.finish().await;
    assert!(
        drained,
        "provider socket backpressure kept an audio-free call dispatched and held after drain; releasing provider socket was required"
    );
}

#[tokio::test]
async fn grant_close_extension_and_settlement_remain_pinned() {
    let db = Database::new().await;
    let ledger = ledger(&db).await;
    let mut who = identity("grant-pins");
    who.owner_grant = false;
    ledger
        .fund(
            Fund {
                reference: "first".into(),
                account_id: "grant-pins".into(),
                plan: Plan::One,
                period: Period::new(NOW - 1, NOW + 1000).unwrap(),
            },
            NOW,
        )
        .await
        .unwrap();
    let call = admitted(
        ledger
            .admit(admission(&who, "grant_pin_live_identifier", true), NOW)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, NOW).await.unwrap();
    ledger.close("first", NOW + 1).await.unwrap();
    let refused = ledger
        .extend_live(
            call.id,
            LiveProgress {
                slice: 2,
                audio_bytes: 48000,
                audio_seconds: 1,
                turns: 1,
            },
            NOW + 2,
        )
        .await
        .err();
    ledger
        .fund(
            Fund {
                reference: "second".into(),
                account_id: "grant-pins".into(),
                plan: Plan::One,
                period: Period::new(NOW + 1, NOW + 1001).unwrap(),
            },
            NOW + 2,
        )
        .await
        .unwrap();
    let outcome = ledger
        .settle(
            call.id,
            settlement(Charge::Audio {
                bytes: 48000,
                seconds: 1,
                turns: 1,
            }),
            NOW + 3,
        )
        .await
        .unwrap();
    let grants = ledger
        .principal(&who.principal, NOW + 3, None)
        .await
        .unwrap()
        .grants;
    let actual = grants
        .iter()
        .map(|g| (g.reference.clone(), g.spent.nanos(), g.held.nanos()))
        .collect::<Vec<_>>();
    drop(ledger);
    db.finish().await;
    assert_eq!(
        refused,
        Some(LedgerError::Refused(StaticCode::FundingRequired))
    );
    assert_eq!(outcome.charged.nanos(), 283334);
    assert_eq!(
        actual,
        vec![("first".into(), 283334, 0), ("second".into(), 0, 0)]
    );
}

#[tokio::test]
async fn rounded_turns_extend_before_sixty_one_billed_seconds_and_settle_once() {
    let db = Database::new().await;
    let ledger = ledger(&db).await;
    let who = identity("rounding");
    ledger.prepare(&who, NOW).await.unwrap();
    let call = admitted(
        ledger
            .admit(admission(&who, "rounded_turns_live_identifier", true), NOW)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, NOW).await.unwrap();
    let progress = || LiveProgress {
        slice: 2,
        audio_bytes: 30 * 48002,
        audio_seconds: 60,
        turns: 30,
    };
    let extended = ledger
        .extend_live(call.id, progress(), NOW + 1)
        .await
        .unwrap();
    let replay = ledger
        .extend_live(call.id, progress(), NOW + 2)
        .await
        .unwrap();
    let charge = Charge::Audio {
        bytes: 30 * 48002 + 48000,
        seconds: 61,
        turns: 31,
    };
    let first = ledger
        .settle(call.id, settlement(charge), NOW + 3)
        .await
        .unwrap();
    let second = ledger
        .settle(call.id, settlement(charge), NOW + 4)
        .await
        .unwrap();
    let allowance = ledger.allowance(&who, NOW + 5).await.unwrap();
    drop(ledger);
    db.finish().await;
    assert_eq!(
        (extended.reservation.nanos(), replay.reservation.nanos()),
        (34000000, 34000000)
    );
    assert_eq!(
        (first.charged.nanos(), second.charged.nanos(), second.replay),
        (17283334, 17283334, true)
    );
    assert_eq!(
        (allowance.used.nanos(), allowance.reserved.nanos()),
        (17283334, 0)
    );
}

#[tokio::test]
async fn many_owner_requests_share_one_cap_and_a_subscription_beside_an_owner_grant_adds_to_it() {
    let db = Database::new().await;
    let ledger = ledger(&db).await;
    let mut tasks = Vec::new();
    for i in 0..40 {
        let ledger = ledger.clone();
        tasks.push(tokio::spawn(async move {
            let who = identity(&format!("owner-{i}"));
            ledger.prepare(&who, NOW).await.unwrap();
            ledger.allowance(&who, NOW).await.unwrap().tier
        }));
    }
    let mut tiers = Vec::new();
    for task in tasks {
        tiers.push(task.await.unwrap());
    }
    let funded = tiers.iter().filter(|tier| **tier == Tier::One).count();
    let owner = format!(
        "owner-{}",
        tiers.iter().position(|tier| *tier == Tier::One).unwrap()
    );
    ledger
        .fund(
            Fund {
                reference: "subscription-beside-an-owner-grant".into(),
                account_id: owner.clone(),
                plan: Plan::One,
                period: Period::new(NOW - 1, NOW + 1).unwrap(),
            },
            NOW,
        )
        .await
        .unwrap();
    let allowance = ledger.allowance(&identity(&owner), NOW).await.unwrap();
    drop(ledger);
    db.finish().await;
    assert_eq!(funded, 25);
    assert_eq!(
        (
            allowance.limit.nanos(),
            allowance.period,
            allowance.resets_at
        ),
        (14000000000, AllowancePeriod::BillingPeriod, Some(NOW + 1))
    );
}

#[tokio::test]
async fn bound_installation_correction_counts_once_and_not_into_grant() {
    let db = Database::new().await;
    let ledger = ledger(&db).await;
    let installation = Identity {
        principal: Principal::Installation("bound-review".into()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Web,
    };
    let call = admitted(
        ledger
            .admit(
                admission(&installation, "bound_installation_call_id", false),
                NOW,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, NOW).await.unwrap();
    ledger
        .settle(call.id, settlement(Charge::Assumed), NOW)
        .await
        .unwrap();
    let mut who = identity("binding-account");
    who.plan = Plan::None;
    who.owner_grant = false;
    who.installation = Some("bound-review".into());
    ledger.prepare(&who, NOW).await.unwrap();
    ledger.prepare(&who, NOW).await.unwrap();
    let cost = NanoUsd::new(12345).unwrap();
    ledger.correct(call.id, cost, NOW).await.unwrap();
    let replay = ledger.correct(call.id, cost, NOW).await.unwrap();
    let allowance = ledger.allowance(&who, NOW).await.unwrap();
    who.plan = Plan::One;
    who.owner_grant = true;
    ledger.prepare(&who, NOW).await.unwrap();
    let paid = ledger.allowance(&who, NOW).await.unwrap();
    drop(ledger);
    db.finish().await;
    assert!(replay.replay);
    assert_eq!(
        (allowance.used.nanos(), allowance.reserved.nanos()),
        (12345, 0)
    );
    assert_eq!((paid.used.nanos(), paid.reserved.nanos()), (0, 0));
}

#[tokio::test]
async fn unpriceable_usage_is_assumed_and_does_not_retry_forever() {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let response = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10}}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":18446744073709551615}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
    );
    let router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(|| async { Json(json!({"input_tokens":10})) }),
        )
        .route(
            "/v1/messages",
            post(move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], response) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let id = "overflow_provider_usage_review";
    let who = identity("overflow");
    let request=axum::http::Request::put(format!("/v1/calls/{id}/text")).header(header::AUTHORIZATION,format!("Bearer {}",pass("overflow"))).body(Body::from(json!({"model":"small","messages":[{"role":"user","parts":[{"text":"hello"}]}],"output":{"maxTokens":10},"cache":false}).to_string())).unwrap();
    let response = tower::ServiceExt::oneshot(public_router(service.clone()), request)
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let events = tokio::time::timeout(
        Duration::from_secs(5),
        axum::body::to_bytes(response.into_body(), 65536),
    )
    .await
    .unwrap()
    .unwrap();
    let call = service
        .ledger
        .lookup(&who.principal, &CallerId::new(id.into()).unwrap())
        .await
        .unwrap()
        .unwrap();
    let result = (
        call.state,
        call.charged,
        call.reservation,
        service.active.lock().unwrap().len(),
    );
    assert_eq!(
        logs.calls("call.text"),
        vec![json!({
            "level":"INFO", "message":"call ended", "operation":"call.text",
        "product":"ai", "door":"public", "outcome":"assumed",
            "id":call.id, "label":"other", "client":"web", "environment":"development",
            "tier":"one", "provider":"anthropic", "requested":"small", "served":"small",
            "stop":"completed", "state":"assumed", "reservation":call.reservation.nanos(),
            "charged":call.reservation.nanos(), "http_status":200, "failure_kind":"None",
            "input":10, "output":u64::MAX, "cache_write":0, "cache_write_1h":0, "cache_read":0,
            "legs":1
        })]
    );
    provider.abort();
    drop(service);
    db.finish().await;
    assert_eq!(
        (result.0, result.1, result.3),
        (CallState::Assumed, Some(result.2), 0)
    );
    assert!(
        String::from_utf8(events.to_vec())
            .unwrap()
            .contains("event: ended")
    );
}

#[tokio::test]
async fn a_rate_limited_count_is_named_on_the_call_line_and_on_the_refusal_its_byte_ceiling_caused()
{
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let answer = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10}}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
    );
    let router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(|body: Body| async {
                axum::body::to_bytes(body, usize::MAX).await.unwrap();
                (
                    axum::http::StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({"type":"error","error":{"type":"rate_limit_error"}})),
                )
            }),
        )
        .route(
            "/v1/messages",
            post(move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], answer) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let ask = |id: &str, model: &str, text: String| {
        axum::http::Request::put(format!("/v1/calls/{id}/text"))
            .header(header::AUTHORIZATION, format!("Bearer {}", pass("ceiling")))
            .body(Body::from(
                json!({"model":model,"messages":[{"role":"user","parts":[{"text":text}]}],"output":{"maxTokens":10},"cache":false})
                    .to_string(),
            ))
            .unwrap()
    };
    let small = tower::ServiceExt::oneshot(
        public_router(service.clone()),
        ask("ceiling_small_count_review", "small", "hello".into()),
    )
    .await
    .unwrap();
    assert_eq!(small.status(), 200);
    tokio::time::timeout(
        Duration::from_secs(5),
        axum::body::to_bytes(small.into_body(), 65536),
    )
    .await
    .unwrap()
    .unwrap();
    let large = tower::ServiceExt::oneshot(
        public_router(service.clone()),
        ask("ceiling_large_count_review", "large", "a".repeat(2_000_000)),
    )
    .await
    .unwrap();
    let large_status = large.status();
    let call = service
        .ledger
        .lookup(
            &identity("ceiling").principal,
            &CallerId::new("ceiling_small_count_review".into()).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    let lines = logs.calls("call.text");
    provider.abort();
    drop(service);
    db.finish().await;
    assert_eq!(large_status, 503);
    assert_eq!(
        lines
            .iter()
            .filter(|line| line["message"] == "call ended")
            .collect::<Vec<_>>(),
        [&json!({
            "level":"INFO", "message":"call ended", "operation":"call.text",
            "product":"ai", "door":"public", "outcome":"settled",
            "id":call.id, "label":"other", "client":"web", "environment":"development",
            "tier":"one", "provider":"anthropic", "requested":"small", "served":"small",
            "stop":"completed", "state":"settled", "reservation":call.reservation.nanos(),
            "charged":call.charged.unwrap().nanos(), "http_status":200, "failure_kind":"None",
            "count_door":"rate_limited",
            "input":10, "output":1, "cache_write":0, "cache_write_1h":0, "cache_read":0,
            "legs":1
        })]
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line["message"] == "refused")
            .collect::<Vec<_>>(),
        [&json!({
            "level":"INFO", "message":"refused", "operation":"call.text", "product":"ai",
            "door":"public", "code":"provider_unavailable", "client":"web", "tier":"one",
            "count_door":"rate_limited", "label":"other", "environment":"development"
        })]
    );
}

#[tokio::test]
async fn a_text_call_drawn_across_two_grants_names_both_legs_on_its_line() {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let answer = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10}}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":55}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
    );
    let router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(|| async { Json(json!({"input_tokens":10})) }),
        )
        .route(
            "/v1/messages",
            post(move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], answer) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let who = identity("split");
    service.ledger.prepare(&who, NOW).await.unwrap();
    service
        .ledger
        .fund(
            Fund {
                reference: "subscription-split".into(),
                account_id: "split".into(),
                plan: Plan::One,
                period: Period::new(NOW - 86_400_000, NOW + 60 * 86_400_000).unwrap(),
            },
            NOW,
        )
        .await
        .unwrap();
    let pool = sqlx::PgPool::connect(&db.url).await.unwrap();
    sqlx::query("UPDATE ai_budgets SET limit_nanos=CASE WHEN g.source='owner' THEN 50000 ELSE 300000 END FROM ai_grants g WHERE g.budget_id=ai_budgets.id AND g.account_id='split'")
        .execute(&pool)
        .await
        .unwrap();
    let id = "split_text_call_review";
    let response = tower::ServiceExt::oneshot(
        public_router(service.clone()),
        axum::http::Request::put(format!("/v1/calls/{id}/text"))
            .header(header::AUTHORIZATION, format!("Bearer {}", pass("split")))
            .body(Body::from(
                json!({"model":"small","messages":[{"role":"user","parts":[{"text":"hello"}]}],"output":{"maxTokens":100,"minTokens":1},"cache":false})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await
    .unwrap();
    let status = response.status();
    tokio::time::timeout(
        Duration::from_secs(5),
        axum::body::to_bytes(response.into_body(), 65536),
    )
    .await
    .unwrap()
    .unwrap();
    let call = service
        .ledger
        .lookup(&who.principal, &CallerId::new(id.into()).unwrap())
        .await
        .unwrap()
        .unwrap();
    let pins: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.source FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    let grants: Vec<(String, i64, i64, i64)> = sqlx::query_as("SELECT g.source,b.limit_nanos,b.spent,b.held FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE g.account_id='split' ORDER BY g.period_end")
        .fetch_all(&pool)
        .await
        .unwrap();
    let lines = logs.calls("call.text");
    provider.abort();
    pool.close().await;
    drop(service);
    db.finish().await;
    assert_eq!(
        (status.as_u16(), call.state, call.max_tokens, pins, grants),
        (
            200,
            CallState::Settled,
            Some(55),
            vec![(0, "owner".to_owned()), (50_000, "subscription".to_owned())],
            vec![
                ("owner".to_owned(), 50_000, 50_000, 0),
                ("subscription".to_owned(), 300_000, 235_000, 0),
            ],
        )
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line["message"] == "call ended")
            .collect::<Vec<_>>(),
        [&json!({
            "level":"INFO", "message":"call ended", "operation":"call.text",
            "product":"ai", "door":"public", "outcome":"settled",
            "id":call.id, "label":"other", "client":"web", "environment":"development",
            "tier":"one", "provider":"anthropic", "requested":"small", "served":"small",
            "stop":"completed", "state":"settled", "reservation":350_000,
            "charged":285_000, "http_status":200, "failure_kind":"None",
            "input":10, "output":55, "cache_write":0, "cache_write_1h":0, "cache_read":0,
            "legs":2
        })]
    );
}

#[tokio::test]
async fn an_anonymous_photo_counted_by_its_byte_ceiling_is_admitted_with_its_image_at_the_models_largest_count()
 {
    let db = Database::new().await;
    let answer = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":1700}}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
    );
    let router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(|body: Body| async {
                axum::body::to_bytes(body, usize::MAX).await.unwrap();
                (
                    axum::http::StatusCode::TOO_MANY_REQUESTS,
                    [("retry-after", "60")],
                    Json(json!({"type":"error","error":{"type":"rate_limit_error"}})),
                )
            }),
        )
        .route(
            "/v1/messages",
            post(move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], answer) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let bearer = sign(
        json!({"aud":"ai","env":"development","iat":NOW,"exp":NOW+600000,"sub":{"installation":"photo-fallback"},"client":"web"}),
    );
    let mut jpeg = b"\xff\xd8\xff".to_vec();
    jpeg.resize(200 * 1024, 0x5a);
    let status = text_call(
        &public_router(service.clone()),
        &bearer,
        "anonymous_photo_under_a_count_hold",
        &json!({"model":"medium","messages":[{"role":"user","parts":[{"text":"what is in this photo?"},{"image":{"mediaType":"image/jpeg","data":base64::engine::general_purpose::STANDARD.encode(&jpeg)}}]}],"output":{"maxTokens":2000},"cache":false}),
    )
    .await;
    let call = service
        .ledger
        .lookup(
            &Principal::Installation("photo-fallback".into()),
            &CallerId::new("anonymous_photo_under_a_count_hold".into()).unwrap(),
        )
        .await
        .unwrap();
    provider.abort();
    drop(service);
    db.finish().await;
    let call = call.expect("the photo call was admitted");
    println!(
        "status {status}, reservation ${}, charged ${:?}",
        call.reservation.usd(),
        call.charged.map(NanoUsd::usd)
    );
    assert_eq!(status, 200);
    assert!(call.reservation < NanoUsd::from_usd("0.05").unwrap());
}

async fn counting_provider() -> (String, tokio::task::JoinHandle<()>) {
    let answer = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10}}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
    );
    let router =
        Router::new()
            .route(
                "/v1/messages/count_tokens",
                post(|body: axum::body::Bytes| async move {
                    Json(json!({"input_tokens": body.len() / 4}))
                }),
            )
            .route(
                "/v1/messages",
                post(
                    move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], answer) },
                ),
            );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{address}"), provider)
}

async fn text_call(router: &Router, bearer: &str, id: &str, body: &Value) -> u16 {
    let response = tower::ServiceExt::oneshot(
        router.clone(),
        axum::http::Request::put(format!("/v1/calls/{id}/text"))
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
    .unwrap();
    let status = response.status().as_u16();
    tokio::time::timeout(
        Duration::from_secs(30),
        axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024),
    )
    .await
    .unwrap()
    .unwrap();
    status
}

#[tokio::test]
async fn many_principals_flooding_the_count_door_hold_one_place_each_and_an_honest_call_is_still_counted()
 {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let (url, provider) = counting_provider().await;
    let service = service(&db, None, Some(url)).await;
    let router = public_router(service.clone());
    let flood_start = std::time::Instant::now();
    let flood: Vec<_> = (0..60)
        .flat_map(|principal| (0..4).map(move |lane| (principal, lane)))
        .map(|(principal, lane)| {
            let router = router.clone();
            let bearer = pass(&format!("flood_{principal}"));
            tokio::spawn(async move {
                for call in 0..30 {
                    if flood_start.elapsed() > Duration::from_secs(3) {
                        break;
                    }
                    text_call(
                        &router,
                        &bearer,
                        &format!("flood_{principal:03}_{lane}_{call:03}_count_review"),
                        &json!({"model":"small","messages":[{"role":"user","parts":[{"text":"flood"}]}],"output":{"maxTokens":10},"cache":false}),
                    )
                    .await;
                }
            })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let honest = text_call(
        &router,
        &pass("honest"),
        "honest_call_under_a_count_flood",
        &json!({"model":"large","system":["You are a calm coach. ".repeat(500)],"messages":[{"role":"user","parts":[{"text":"How do I keep going?"}]}],"output":{"maxTokens":2000},"cache":true}),
    )
    .await;
    for lane in flood {
        lane.await.unwrap();
    }
    let call = service
        .ledger
        .lookup(
            &identity("honest").principal,
            &CallerId::new("honest_call_under_a_count_flood".into()).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    let door: Vec<_> = logs
        .calls("call.text")
        .into_iter()
        .filter(|line| line["message"] == "call ended" && line["id"] == json!(call.id))
        .map(|line| line.get("count_door").cloned())
        .collect();
    provider.abort();
    drop(service);
    db.finish().await;
    assert_eq!(honest, 200);
    assert_eq!(door, [None], "the honest call was counted by the provider");
}

#[tokio::test]
async fn callers_who_hang_up_while_their_count_waits_give_their_places_back() {
    use tokio::io::AsyncWriteExt;
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let answer = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10}}}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
    );
    let held = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let holding = held.clone();
    let router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(move |body: axum::body::Bytes| {
                let holding = holding.clone();
                async move {
                    if String::from_utf8_lossy(&body).contains("a caller who hangs up") {
                        holding.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::future::pending::<()>().await;
                    }
                    Json(json!({"input_tokens": body.len() / 4}))
                }
            }),
        )
        .route(
            "/v1/messages",
            post(move || async move { ([(header::CONTENT_TYPE, "text/event-stream")], answer) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let served = public_router(service.clone());
    let server = tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    // The principals the count line can hold: 2 s count deadline, less 500 ms of room, at 12.5 ms apart.
    let line_holds = 120;
    let counted_before: Vec<_> = futures_util::stream::iter(0..line_holds)
        .map(|principal| {
            let router = public_router(service.clone());
            async move {
                text_call(
                    &router,
                    &pass(&format!("counted_{principal}")),
                    &format!("counted_{principal:03}_count_review"),
                    &json!({"model":"small","messages":[{"role":"user","parts":[{"text":"a caller who stays"}]}],"output":{"maxTokens":10},"cache":false}),
                )
                .await
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    assert_eq!(counted_before, vec![200; line_holds]);
    let hanging_up: Vec<_> = (0..50)
        .map(|principal| {
            (
                principal,
                identity(&format!("hangup_{principal}")),
                CallerId::new(format!("hangup_{principal:03}_count_review")).unwrap(),
            )
        })
        .collect();
    let body = json!({"model":"small","messages":[{"role":"user","parts":[{"text":"a caller who hangs up"}]}],"output":{"maxTokens":10},"cache":false}).to_string();
    let mut callers = Vec::new();
    for (principal, _, caller) in &hanging_up {
        let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
        let head = format!(
            "PUT /v1/calls/{}/text HTTP/1.1\r\nHost: fixture\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            caller.as_str(),
            pass(&format!("hangup_{principal}")),
            body.len()
        );
        socket.write_all(head.as_bytes()).await.unwrap();
        callers.push(socket);
    }
    let seated = || {
        hanging_up.iter().all(|(_, who, caller)| {
            matches!(service.arrivals.enter(who, caller), Arrival::Behind(_))
        })
    };
    tokio::time::timeout(DATABASE_DEADLINE * 2 + Duration::from_secs(2), async {
        while !seated() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("every caller who hangs up was seated in the lobby before it sent its body");
    for socket in &mut callers {
        socket.write_all(body.as_bytes()).await.unwrap();
    }
    tokio::time::timeout(DATABASE_DEADLINE * 2 + Duration::from_secs(2), async {
        while held.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect(
        "a caller who hangs up had its count asked once the 120 callers before it were counted",
    );
    drop(callers);
    tokio::time::timeout(Duration::from_secs(1), async {
        for (_, who, caller) in &hanging_up {
            while matches!(service.arrivals.enter(who, caller), Arrival::Behind(_)) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    })
    .await
    .expect("every caller who hung up gave its place back within a second, while the 2 s count it asked was still held");
    let came_back: Vec<_> = futures_util::stream::iter(0..50)
        .map(|principal| {
            let router = public_router(service.clone());
            async move {
                text_call(
                    &router,
                    &pass(&format!("hangup_{principal}")),
                    &format!("hangup_{principal:03}_came_back_review"),
                    &json!({"model":"small","messages":[{"role":"user","parts":[{"text":"a caller who comes back"}]}],"output":{"maxTokens":10},"cache":false}),
                )
                .await
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    let honest = text_call(
        &public_router(service.clone()),
        &pass("honest"),
        "honest_call_after_hang_ups",
        &json!({"model":"large","system":["You are a calm coach. ".repeat(500)],"messages":[{"role":"user","parts":[{"text":"How do I keep going?"}]}],"output":{"maxTokens":2000},"cache":true}),
    )
    .await;
    let calls = (0..50)
        .map(|principal| {
            (
                format!("hangup_{principal}"),
                format!("hangup_{principal:03}_came_back_review"),
            )
        })
        .chain([("honest".to_owned(), "honest_call_after_hang_ups".to_owned())]);
    let mut counted_by = Vec::new();
    for (name, caller) in calls {
        let call = service
            .ledger
            .lookup(&identity(&name).principal, &CallerId::new(caller).unwrap())
            .await
            .unwrap();
        counted_by.push(call.map(|call| {
            logs.calls("call.text")
                .into_iter()
                .filter(|line| line["message"] == "call ended" && line["id"] == json!(call.id))
                .map(|line| line.get("count_door").cloned())
                .collect::<Vec<_>>()
        }));
    }
    server.abort();
    provider.abort();
    drop(service);
    db.finish().await;

    assert_eq!((came_back, honest), (vec![200; 50], 200));
    assert_eq!(counted_by, vec![Some(vec![None]); 51]);
}

#[tokio::test]
async fn unsupported_provider_content_drains_to_eof_and_charges_reservation() {
    let db = Database::new().await;
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let provider_done = done.clone();
    let router=Router::new().route("/v1/messages/count_tokens",post(||async{Json(json!({"input_tokens":10}))})).route("/v1/messages",post(move||{let done=provider_done.clone();async move{
  let stream=futures_util::stream::unfold((0,done),|(index,done)|async move{match index{
   0=>Some((Ok::<_,std::io::Error>("event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":10}}}\n\nevent: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"server_tool_use\"}}\n\n"),(1,done))),
   1=>{tokio::time::sleep(Duration::from_millis(300)).await;done.store(true,std::sync::atomic::Ordering::SeqCst);Some((Ok("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"),(2,done)))},_=>None
  }});([(header::CONTENT_TYPE,"text/event-stream")],Body::from_stream(stream)).into_response()
 }}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let id = "unsupported_provider_review";
    let who = identity("unsupported");
    let request=axum::http::Request::put(format!("/v1/calls/{id}/text")).header(header::AUTHORIZATION,format!("Bearer {}",pass("unsupported"))).body(Body::from(json!({"model":"small","messages":[{"role":"user","parts":[{"text":"hello"}]}],"output":{"maxTokens":10},"cache":false}).to_string())).unwrap();
    let response = tower::ServiceExt::oneshot(public_router(service.clone()), request)
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let events = tokio::time::timeout(
        Duration::from_secs(5),
        axum::body::to_bytes(response.into_body(), 65536),
    )
    .await
    .unwrap()
    .unwrap();
    let call = service
        .ledger
        .lookup(&who.principal, &CallerId::new(id.into()).unwrap())
        .await
        .unwrap()
        .unwrap();
    let finished = done.load(std::sync::atomic::Ordering::SeqCst);
    provider.abort();
    drop(service);
    db.finish().await;
    assert!(
        finished,
        "caller ended before provider's final delayed bytes were drained"
    );
    assert_eq!(
        (call.state, call.charged),
        (CallState::Assumed, Some(call.reservation))
    );
    assert!(
        String::from_utf8(events.to_vec())
            .unwrap()
            .contains("event: failed")
    );
}

#[tokio::test]
async fn counted_route_mismatch_never_creates_a_call_or_hold() {
    let db = Database::new().await;
    let ledger = ledger(&db).await;
    let who = identity("route-change");
    ledger.prepare(&who, NOW).await.unwrap();
    let mut request = admission(&who, "expected_route_review_call", false);
    request.expected_route.model = "claude-opus-5".into();
    let refused = ledger.admit(request, NOW).await.err();
    let allowance = ledger.allowance(&who, NOW).await.unwrap();
    let missing = ledger
        .lookup(
            &who.principal,
            &CallerId::new("expected_route_review_call".into()).unwrap(),
        )
        .await
        .unwrap()
        .is_none();
    let call = admitted(
        ledger
            .admit(admission(&who, "expected_route_review_call", false), NOW)
            .await
            .unwrap(),
    );
    ledger
        .settle(call.id, settlement(Charge::Unconsumed), NOW)
        .await
        .unwrap();
    drop(ledger);
    db.finish().await;
    assert_eq!(refused, Some(LedgerError::Unavailable(Cause::StaleRoute)));
    assert!(missing);
    assert_eq!((allowance.used.nanos(), allowance.reserved.nanos()), (0, 0));
}

#[tokio::test]
async fn live_open_failure_and_initial_refusals_each_emit_one_static_signal() {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let provider_socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let provider_address = provider_socket.local_addr().unwrap();
    let provider = tokio::spawn(async move {
        let router =
            Router::new().fallback(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE });
        axum::serve(provider_socket, router).await.unwrap();
    });
    let service = service(
        &db,
        Some(format!(
            "ws://{provider_address}/realtime?intent=transcription"
        )),
        None,
    )
    .await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let stop = CancellationToken::new();
    let server = tokio::spawn(ai_server::listeners::serve(
        listener,
        public_router(service.clone()),
        stop.clone(),
    ));
    for (id, code) in [
        ("short", "invalid_request"),
        ("live_open_failure_signal", "provider_unavailable"),
        ("live_open_failure_signal", "conflict"),
    ] {
        let mut request = format!("ws://{address}/v1/calls/{id}/transcription")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {}", pass("signals")).parse().unwrap(),
        );
        request.headers_mut().insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            "wm-live.v1".parse().unwrap(),
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(
            (&message["type"], &message["code"]),
            (&json!("failed"), &json!(code))
        );
    }
    let call = service
        .ledger
        .lookup(
            &identity("signals").principal,
            &CallerId::new("live_open_failure_signal".into()).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(call.state, CallState::Unconsumed);
    let lines = logs.calls("call.transcription");
    assert_eq!(
        lines,
        vec![
            json!({"level":"INFO","message":"refused","operation":"call.transcription","product":"ai","door":"public","code":"invalid_request","reason":"call_id","client":"web","label":"other","environment":"development"}),
            json!({"level":"INFO","message":"call ended","operation":"call.transcription","product":"ai","door":"public","outcome":"unconsumed","id":call.id,"label":"other","client":"web","environment":"development","tier":"one","provider":"openai","requested":"small","served":"small","code":"provider_unavailable","state":"unconsumed","reservation":call.reservation.nanos(),"charged":0,"http_status":503,"failure_kind":"Some(HttpStatus)","legs":1}),
            json!({"level":"INFO","message":"refused","operation":"call.transcription","product":"ai","door":"public","code":"conflict","client":"web","tier":"one","label":"other","environment":"development"}),
        ]
    );
    stop.cancel();
    server.await.unwrap();
    provider.abort();
    drop(service);
    db.finish().await;
}

#[tokio::test]
async fn each_failed_text_call_and_live_open_counts_once_toward_provider_failing() {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let text_router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(|body: Body| async {
                axum::body::to_bytes(body, usize::MAX).await.unwrap();
                Json(json!({"input_tokens":10}))
            }),
        )
        .route(
            "/v1/messages",
            post(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }),
        );
    let text_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let text_address = text_listener.local_addr().unwrap();
    let text_provider =
        tokio::spawn(async move { axum::serve(text_listener, text_router).await.unwrap() });
    let live_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let live_address = live_listener.local_addr().unwrap();
    let live_provider = tokio::spawn(async move {
        let router =
            Router::new().fallback(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE });
        axum::serve(live_listener, router).await.unwrap();
    });
    let service = service(
        &db,
        Some(format!("ws://{live_address}/realtime?intent=transcription")),
        Some(format!("http://{text_address}")),
    )
    .await;
    for index in 0..6 {
        let response = tower::ServiceExt::oneshot(
            public_router(service.clone()),
            axum::http::Request::put(format!("/v1/calls/review_failing_text_call_{index}/text"))
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", pass(&format!("failing_text_{index}"))),
                )
                .body(Body::from(
                    json!({"model":"small","messages":[{"role":"user","parts":[{"text":"hello"}]}],"output":{"maxTokens":10},"cache":false})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
        let status = response.status();
        let body = tokio::time::timeout(
            Duration::from_secs(10),
            axum::body::to_bytes(response.into_body(), 65536),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        assert!(String::from_utf8_lossy(&body).contains("provider_unavailable"));
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let stop = CancellationToken::new();
    let server = tokio::spawn(ai_server::listeners::serve(
        listener,
        public_router(service.clone()),
        stop.clone(),
    ));
    for index in 0..6 {
        let mut request =
            format!("ws://{address}/v1/calls/review_failing_live_call_{index}/transcription")
                .into_client_request()
                .unwrap();
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {}", pass(&format!("failing_live_{index}")))
                .parse()
                .unwrap(),
        );
        request.headers_mut().insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            "wm-live.v1".parse().unwrap(),
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(message["code"], "provider_unavailable");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let failing: Vec<Value> = logs
        .text()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["operation"] == "provider.failing")
        .map(|mut line| {
            line.as_object_mut().unwrap().remove("timestamp");
            line
        })
        .collect();
    stop.cancel();
    server.await.unwrap();
    text_provider.abort();
    live_provider.abort();
    drop(service);
    db.finish().await;
    assert_eq!(
        failing,
        [
            json!({"level":"WARN","message":"the provider failed at least half its calls in the window","operation":"provider.failing","provider":"anthropic","failed":5,"calls":5}),
            json!({"level":"WARN","message":"the provider failed at least half its calls in the window","operation":"provider.failing","provider":"openai","failed":5,"calls":5}),
        ]
    );
}

#[tokio::test]
async fn an_answer_past_its_kept_bound_settles_from_its_usage_and_is_reported_but_never_counted_against_the_provider()
 {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let mut answer = [
        event(
            json!({"type":"message_start","message":{"id":"msg_bound","type":"message","role":"assistant","content":[],"model":"claude-haiku-4-5","stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":10,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":1}}}),
        ),
        event(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        ),
    ]
    .concat();
    let indentation = " ".repeat(64);
    for _ in 0..1_300 {
        answer.push_str(&event(
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":indentation}}),
        ));
    }
    answer.push_str(&event(json!({"type":"content_block_stop","index":0})));
    answer.push_str(&event(
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":{"output_tokens":1_300}}),
    ));
    answer.push_str(&event(json!({"type":"message_stop"})));
    assert!(64 * 1_300 > ai_providers::AnswerBound::new(2_000).content);
    let answer: &'static str = Box::leak(answer.into_boxed_str());
    let router = Router::new()
        .route(
            "/v1/messages/count_tokens",
            post(|| async { Json(json!({"input_tokens":10})) }),
        )
        .route(
            "/v1/messages",
            post(move || async move {
                ([(header::CONTENT_TYPE, "text/event-stream")], answer).into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let mut ends = vec![];
    for index in 0..5 {
        let response = tower::ServiceExt::oneshot(
            public_router(service.clone()),
            axum::http::Request::put(format!("/v1/calls/review_bound_text_call_{index}/text"))
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", pass(&format!("bound_text_{index}"))),
                )
                .body(Body::from(
                    json!({"model":"small","messages":[{"role":"user","parts":[{"text":"hello"}]}],"output":{"maxTokens":2_000},"cache":false})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
        let body = tokio::time::timeout(
            CALL_TIMEOUT,
            axum::body::to_bytes(response.into_body(), 1 << 24),
        )
        .await
        .expect("the answer did not end by its call's deadline")
        .unwrap();
        let body = String::from_utf8_lossy(&body).into_owned();
        let last = body
            .split("\n\n")
            .filter_map(|frame| {
                let name = frame
                    .lines()
                    .find_map(|line| line.strip_prefix("event: "))?;
                let data = frame.lines().find_map(|line| line.strip_prefix("data: "))?;
                ["failed", "ended"].contains(&name).then(|| {
                    (
                        name.to_owned(),
                        serde_json::from_str::<Value>(data).unwrap()["code"].clone(),
                    )
                })
            })
            .collect::<Vec<_>>();
        ends.push(last);
    }
    let pool = sqlx::PgPool::connect(&db.url).await.unwrap();
    type Ended = (
        String,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<String>,
    );
    let calls: Vec<Ended> = sqlx::query_as(
        "SELECT state, charged, input_tokens, output_tokens, code FROM ai_calls ORDER BY caller_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    pool.close().await;
    let lines = |operation: &str| {
        logs.text()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["operation"] == operation)
            .map(|mut line| {
                let fields = line.as_object_mut().unwrap();
                fields.remove("timestamp");
                fields.remove("sentry_event_id");
                line
            })
            .collect::<Vec<_>>()
    };
    let reported = lines("provider.text");
    let failing = lines("provider.failing").len();
    provider.abort();
    drop(service);
    db.finish().await;
    assert_eq!(
        (ends, calls, reported, failing),
        (
            vec![vec![("failed".to_owned(), json!("provider_failed"))]; 5],
            vec![
                (
                    "settled".to_owned(),
                    Some(6_510_000),
                    Some(10),
                    Some(1_300),
                    Some("provider_failed".to_owned())
                );
                5
            ],
            vec![
                json!({"level":"ERROR","message":"provider.text failed","operation":"provider.text","code":"answer_bound"});
                5
            ],
            0
        )
    );
}

#[tokio::test]
async fn a_tool_call_the_next_request_would_refuse_reaches_no_caller_settles_from_its_usage_and_is_reported_but_never_counted_against_the_provider()
 {
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let db = Database::new().await;
    let event = |data: Value| {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    };
    let nested = |levels: usize| (1..levels).fold(json!({}), |inner, _| json!({"a": inner}));
    let answer = |id: &str, name: &str, started: Value, partial: String| {
        [
            event(json!({"type":"message_start","message":{"role":"assistant","content":[],"usage":{"input_tokens":10,"output_tokens":1}}})),
            event(json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":id,"name":name,"input":started}})),
            event(json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":partial}})),
            event(json!({"type":"content_block_stop","index":0})),
            event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":20}})),
            event(json!({"type":"message_stop"})),
        ]
        .concat()
    };
    let cases = [
        (
            "tool_depth",
            answer(
                "toolu_deep",
                "list_notes",
                json!({}),
                nested(200).to_string(),
            ),
        ),
        (
            "tool_depth",
            answer("toolu_deep", "list_notes", nested(200), String::new()),
        ),
        (
            "tool_id_length",
            answer(&"L".repeat(200), "list_notes", json!({}), "{}".into()),
        ),
        (
            "tool_name",
            answer("toolu_name", "gym.list_notes", json!({}), "{}".into()),
        ),
        (
            "tool_name",
            answer("toolu_name", "list_notes ", json!({}), "{}".into()),
        ),
    ];
    let answers = Arc::new(std::sync::Mutex::new(
        cases
            .iter()
            .map(|(_, answer)| answer.clone())
            .collect::<std::collections::VecDeque<_>>(),
    ));
    let router =
        Router::new()
            .route(
                "/v1/messages/count_tokens",
                post(|| async { Json(json!({"input_tokens":10})) }),
            )
            .route(
                "/v1/messages",
                post(move || {
                    let answer = answers.lock().unwrap().pop_front().unwrap();
                    async move {
                        ([(header::CONTENT_TYPE, "text/event-stream")], answer).into_response()
                    }
                }),
            );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let service = service(&db, None, Some(format!("http://{address}"))).await;
    let mut streams = vec![];
    for index in 0..cases.len() {
        let response = tower::ServiceExt::oneshot(
            public_router(service.clone()),
            axum::http::Request::put(format!("/v1/calls/review_undeliverable_tool_call_{index}/text"))
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", pass(&format!("tool_call_{index}"))),
                )
                .body(Body::from(
                    json!({"model":"small","messages":[{"role":"user","parts":[{"text":"hello"}]}],"output":{"maxTokens":2_000},"cache":false})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
        let body = tokio::time::timeout(
            CALL_TIMEOUT,
            axum::body::to_bytes(response.into_body(), 1 << 24),
        )
        .await
        .expect("the answer did not end by its call's deadline")
        .unwrap();
        let body = String::from_utf8_lossy(&body).into_owned();
        streams.push(
            body.split("\n\n")
                .filter_map(|frame| {
                    let name = frame
                        .lines()
                        .find_map(|line| line.strip_prefix("event: "))?;
                    let data = frame.lines().find_map(|line| line.strip_prefix("data: "))?;
                    Some((
                        name.to_owned(),
                        serde_json::from_str::<Value>(data).unwrap()["code"].clone(),
                    ))
                })
                .collect::<Vec<_>>(),
        );
    }
    let pool = sqlx::PgPool::connect(&db.url).await.unwrap();
    type Ended = (
        i64,
        String,
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<String>,
    );
    let calls: Vec<Ended> = sqlx::query_as(
        "SELECT id, state, reservation, charged, input_tokens, output_tokens, stop, code FROM ai_calls ORDER BY caller_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    pool.close().await;
    let ended = logs.calls("call.text");
    let reported = logs
        .lines("provider.text")
        .into_iter()
        .map(|mut line| {
            let fields = line.as_object_mut().unwrap();
            fields.remove("timestamp");
            fields.remove("sentry_event_id");
            line
        })
        .collect::<Vec<_>>();
    let failing = logs.lines("provider.failing").len();
    provider.abort();
    drop(service);
    db.finish().await;
    let labels = cases.map(|(label, _)| label);
    let settled = calls
        .iter()
        .map(|(_, state, _, charged, input, output, stop, code)| {
            (
                state.clone(),
                *charged,
                *input,
                *output,
                stop.clone(),
                code.clone(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        (streams, settled, ended, reported, failing),
        (
            vec![
                vec![
                    ("started".to_owned(), Value::Null),
                    ("failed".to_owned(), json!("provider_failed"))
                ];
                5
            ],
            vec![
                (
                    "settled".to_owned(),
                    Some(110_000),
                    Some(10),
                    Some(20),
                    Some("tool_calls".to_owned()),
                    Some("provider_failed".to_owned())
                );
                5
            ],
            calls
                .iter()
                .zip(labels)
                .map(|((id, _, reservation, ..), label)| json!({
                    "level":"INFO", "message":"call ended", "operation":"call.text",
                    "product":"ai", "door":"public", "outcome":"settled", "id":id, "label":"other",
                    "client":"web", "environment":"development", "tier":"one", "provider":"anthropic",
                    "requested":"small", "served":"small", "code":"provider_failed", "stop":"tool_calls",
                    "state":"settled", "reservation":reservation, "charged":110_000, "http_status":200,
                    "failure_kind":"Some(Protocol)", "tool_fault":label, "input":10, "output":20,
                    "cache_write":0, "cache_write_1h":0, "cache_read":0, "legs":1
                }))
                .collect::<Vec<_>>(),
            labels
                .map(|label| json!({"level":"ERROR","message":"provider.text failed","operation":"provider.text","code":label}))
                .to_vec(),
            0
        )
    );
}
