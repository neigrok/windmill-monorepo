mod support;

use ai_domain::{
    BudgetKind, Client, Identity, LedgerEvent, NanoUsd, Plan, Principal, Provider, StaticCode,
};
use ai_server::{
    doors::internal::{GRANT_CLOSE, GRANT_FUND, GRANT_REOPEN},
    ledger::database,
    now, public_router,
    telemetry::{self, Failure, LedgerOperation, ProviderHealth, Warning, report_events},
};
use ai_storage::{Ledger, LockClaim};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use support::{
    Database,
    capture::{Captured, Keep},
};
use tokio::{net::TcpListener, sync::oneshot, task::JoinSet};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::header};

#[test]
fn a_provider_failing_three_calls_in_four_among_successes_warns_once_each_window_it_lasts() {
    let health = ProviderHealth::default();
    let mut warned = Vec::new();
    let events = sentry::test::with_captured_events(|| {
        for call in 0..40i64 {
            let code = match call % 4 {
                0 => Some(StaticCode::ProviderUnavailable),
                1 => Some(StaticCode::ProviderFailed),
                2 => Some(StaticCode::ProviderUnavailable),
                _ => None,
            };
            if health.observe(Provider::Anthropic, code, call * 10_000) {
                warned.push(call);
            }
        }
    });
    assert_eq!(warned, [4, 34]);
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.message.as_deref(),
                event.level,
                event.fingerprint.to_vec(),
                event.tags.get("provider").map(String::as_str),
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("provider.failing"),
                sentry::Level::Warning,
                vec!["provider.failing".into(), "anthropic".into()],
                Some("anthropic"),
            );
            2
        ]
    );
}

#[test]
fn a_call_stamped_a_millisecond_before_the_last_counts_in_the_window_instead_of_wiping_it() {
    let health = ProviderHealth::default();
    let warned: Vec<bool> = [1_000, 2_000, 3_000, 4_000, 3_999, 5_000, 6_000]
        .into_iter()
        .map(|now| health.observe(Provider::Anthropic, Some(StaticCode::ProviderFailed), now))
        .collect();
    assert_eq!(warned, [false, false, false, false, true, false, false]);
}

#[test]
fn a_late_stamp_after_a_warning_keeps_the_rest_of_the_window_quiet() {
    let health = ProviderHealth::default();
    let warned: Vec<i64> = [
        1_000, 2_000, 3_000, 4_000, 5_000, 6_000, 5_999, 7_000, 8_000, 9_000, 10_000,
    ]
    .into_iter()
    .filter(|now| health.observe(Provider::Anthropic, Some(StaticCode::ProviderFailed), *now))
    .collect();
    assert_eq!(warned, [5_000]);
}

#[test]
fn endings_stamped_before_the_lock_on_eight_threads_warn_once() {
    let health = ProviderHealth::default();
    let warned = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let started = std::time::Instant::now();
                while started.elapsed() < Duration::from_secs(1) {
                    if health.observe(Provider::Anthropic, Some(StaticCode::ProviderFailed), now())
                    {
                        warned.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            });
        }
    });
    assert_eq!(warned.into_inner(), 1);
}

#[test]
fn too_few_calls_a_refused_request_and_failures_older_than_the_window_raise_nothing() {
    let health = ProviderHealth::default();
    let mut warned = Vec::new();
    let events = sentry::test::with_captured_events(|| {
        let mut observe = |provider, code, now| {
            if health.observe(provider, code, now) {
                warned.push((provider, now));
            }
        };
        for second in 0..4 {
            observe(
                Provider::OpenAi,
                Some(StaticCode::ProviderFailed),
                second * 1_000,
            );
        }
        observe(Provider::OpenAi, Some(StaticCode::ProviderFailed), 304_000);
        for second in 0..10 {
            observe(
                Provider::Anthropic,
                Some(StaticCode::ProviderRejected),
                second * 1_000,
            );
        }
        for second in 10..20 {
            observe(
                Provider::Anthropic,
                Some(StaticCode::ProviderUnavailable),
                second * 1_000,
            );
        }
    });
    assert_eq!(warned, [(Provider::Anthropic, 19_000)]);
    assert_eq!(events.len(), 1);
}

#[test]
fn each_shared_budget_kind_crosses_into_its_own_issue_and_an_unreadable_crossing_is_an_error() {
    let logs = Captured::new(Keep::ServiceLines);
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            report_events(
                vec![
                    LedgerEvent::Threshold {
                        budget_id: 4,
                        kind: BudgetKind::BackgroundDay,
                        limit: NanoUsd::new(3_000_000_000).unwrap(),
                        percent: 80,
                    },
                    LedgerEvent::Threshold {
                        budget_id: 2,
                        kind: BudgetKind::FreeDay,
                        limit: NanoUsd::new(5_000_000_000).unwrap(),
                        percent: 95,
                    },
                    LedgerEvent::ThresholdUnreadable,
                ],
                Duration::ZERO,
            );
        });
    });
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.message.clone(),
                event.level,
                event.fingerprint.to_vec(),
                event.tags.get("kind").cloned(),
                event.tags.get("limit_nanos").cloned(),
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("budget.threshold".to_owned()),
                sentry::Level::Warning,
                vec!["budget.threshold".into(), "background_day".into()],
                Some("background_day".to_owned()),
                Some("3000000000".to_owned()),
            ),
            (
                Some("budget.threshold".to_owned()),
                sentry::Level::Warning,
                vec!["budget.threshold".into(), "free_day".into()],
                Some("free_day".to_owned()),
                Some("5000000000".to_owned()),
            ),
            (
                Some("ledger.drain_events".to_owned()),
                sentry::Level::Error,
                vec!["ledger.drain_events".into(), "threshold_unreadable".into()],
                None,
                None,
            ),
        ]
    );
    let logs = logs.text();
    assert_eq!(
        logs.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|line| (
                line["operation"].clone(),
                line["kind"].clone(),
                line["limit_nanos"].clone(),
                line["percent"].clone(),
                line["code"].clone(),
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                json!("budget.threshold"),
                json!("background_day"),
                json!(3_000_000_000_i64),
                json!(80),
                Value::Null
            ),
            (
                json!("budget.threshold"),
                json!("free_day"),
                json!(5_000_000_000_i64),
                json!(95),
                Value::Null
            ),
            (
                json!("ledger.drain_events"),
                Value::Null,
                Value::Null,
                Value::Null,
                json!("threshold_unreadable")
            ),
        ]
    );
}

#[test]
fn a_call_the_sweep_cannot_end_is_one_line_with_its_id_and_one_issue_under_its_cause() {
    let logs = Captured::new(Keep::ServiceLines);
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            report_events(
                vec![LedgerEvent::SweepFailed {
                    call_id: 7,
                    code: StaticCode::AccountingUnavailable,
                    cause: Some("decode".to_owned()),
                }],
                Duration::ZERO,
            );
        });
    });
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.message.clone(),
                event.level,
                event
                    .fingerprint
                    .iter()
                    .map(|part| part.to_string())
                    .collect::<Vec<_>>(),
                event
                    .tags
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect::<std::collections::BTreeMap<_, _>>()
            ))
            .collect::<Vec<_>>(),
        vec![(
            Some("sweep.end".to_owned()),
            sentry::Level::Error,
            vec![
                "sweep.end".to_owned(),
                "accounting_unavailable".to_owned(),
                "decode".to_owned()
            ],
            std::collections::BTreeMap::from([
                ("cause".to_owned(), "decode".to_owned()),
                ("code".to_owned(), "accounting_unavailable".to_owned()),
                ("operation".to_owned(), "sweep.end".to_owned()),
            ]),
        )]
    );
    assert_eq!(
        logs.text()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|line| json!({
                "level": line["level"],
                "message": line["message"],
                "operation": line["operation"],
                "door": line["door"],
                "id": line["id"],
                "outcome": line["outcome"],
                "code": line["code"],
                "cause": line["cause"],
            }))
            .collect::<Vec<_>>(),
        vec![
            json!({"level":"ERROR","message":"write","operation":"sweep.end","door":"background","id":7,"outcome":"accounting_unavailable","code":null,"cause":"decode"}),
            json!({"level":"ERROR","message":"sweep.end failed","operation":"sweep.end","door":null,"id":null,"outcome":null,"code":"accounting_unavailable","cause":"decode"}),
        ]
    );
}

#[test]
fn calls_the_sweep_cannot_end_for_one_refusal_are_a_line_each_and_one_issue_a_minute() {
    let logs = Captured::new(Keep::ServiceLines);
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            report_events(
                [8, 9]
                    .into_iter()
                    .map(|call_id| LedgerEvent::SweepFailed {
                        call_id,
                        code: StaticCode::Conflict,
                        cause: None,
                    })
                    .collect(),
                Duration::ZERO,
            );
        });
    });
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.message.clone(),
                event
                    .fingerprint
                    .iter()
                    .map(|part| part.to_string())
                    .collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>(),
        vec![(
            Some("sweep.end".to_owned()),
            vec!["sweep.end".to_owned(), "conflict".to_owned()]
        )]
    );
    assert_eq!(
        logs.text()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|line| json!({
                "message": line["message"],
                "id": line["id"],
                "outcome": line["outcome"],
                "code": line["code"],
                "reported": line["sentry_event_id"].is_string(),
            }))
            .collect::<Vec<_>>(),
        vec![
            json!({"message":"write","id":8,"outcome":"conflict","code":null,"reported":false}),
            json!({"message":"sweep.end failed","id":null,"outcome":null,"code":"conflict","reported":true}),
            json!({"message":"write","id":9,"outcome":"conflict","code":null,"reported":false}),
            json!({"message":"sweep.end failed","id":null,"outcome":null,"code":"conflict","reported":false}),
        ]
    );
}

#[test]
fn a_missing_table_and_a_lost_database_report_their_own_causes_and_no_statement_value_or_url() {
    let logs = Captured::new(Keep::ServiceLines);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _context = runtime.enter();
    let disposable = runtime.block_on(Database::new());
    let name = disposable.name.clone();
    let direct = url::Url::parse(&disposable.url).unwrap();
    let upstream = format!(
        "{}:{}",
        direct.host_str().unwrap(),
        direct.port().unwrap_or(5432)
    );
    let (listener, mut proxied) = runtime.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut proxied = direct.clone();
        proxied
            .set_port(Some(listener.local_addr().unwrap().port()))
            .unwrap();
        (listener, proxied)
    });
    proxied.set_host(Some("127.0.0.1")).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let proxy = runtime.spawn(async move {
        let mut links = JoinSet::new();
        let mut stopped = stopped;
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                accepted = listener.accept() => {
                    let (mut inbound, _) = accepted.unwrap();
                    let upstream = upstream.clone();
                    links.spawn(async move {
                        let mut outbound = tokio::net::TcpStream::connect(upstream).await.unwrap();
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                    });
                }
            }
        }
        links.shutdown().await;
    });
    let policy = support::policy();
    let ledger = runtime.block_on(async {
        let ledger = Ledger::connect(proxied.as_str(), policy.tiers, policy.prices)
            .await
            .unwrap();
        assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
        ledger
    });
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            runtime.block_on(async {
                let control = sqlx::PgPool::connect(direct.as_str()).await.unwrap();
                sqlx::query("ALTER TABLE ai_calls RENAME TO ai_calls_moved")
                    .execute(&control)
                    .await
                    .unwrap();
                control.close().await;
                assert!(
                    database(LedgerOperation::Sweep, ledger.sweep(&[], now()))
                        .await
                        .is_err()
                );
                stop.send(()).unwrap();
                proxy.await.unwrap();
                assert!(
                    database(LedgerOperation::Sweep, ledger.sweep(&[], now()))
                        .await
                        .is_err()
                );
            });
        });
    });
    runtime.block_on(disposable.finish());
    let report = |cause: &str| {
        (
            Some("ledger.sweep".to_owned()),
            sentry::Level::Error,
            vec![
                "ledger.sweep".to_owned(),
                "accounting_unavailable".to_owned(),
                cause.to_owned(),
            ],
            std::collections::BTreeMap::from([
                ("cause".to_owned(), cause.to_owned()),
                ("code".to_owned(), "accounting_unavailable".to_owned()),
                ("operation".to_owned(), "ledger.sweep".to_owned()),
            ]),
        )
    };
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.message.clone(),
                event.level,
                event
                    .fingerprint
                    .iter()
                    .map(|part| part.to_string())
                    .collect::<Vec<_>>(),
                event
                    .tags
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect::<std::collections::BTreeMap<_, _>>()
            ))
            .collect::<Vec<_>>(),
        vec![report("42P01"), report("connection")]
    );
    let logs = logs.text();
    assert_eq!(
        logs.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|line| (
                line["operation"].clone(),
                line["code"].clone(),
                line["cause"].clone()
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                json!("ledger.sweep"),
                json!("accounting_unavailable"),
                json!("42P01")
            ),
            (
                json!("ledger.sweep"),
                json!("accounting_unavailable"),
                json!("connection")
            ),
        ]
    );
    let reported = events
        .iter()
        .map(|event| serde_json::to_string(event).unwrap())
        .chain([logs])
        .collect::<String>();
    for secret in [
        name.as_str(),
        "ai_calls",
        "SELECT",
        "does not exist",
        "postgres",
        "127.0.0.1",
        &proxied.port().unwrap().to_string(),
    ] {
        assert!(!reported.contains(secret), "a report carried {secret}");
    }
}

#[test]
fn a_ledger_report_repeated_within_a_minute_reaches_sentry_once_for_each_cause() {
    let logs = Captured::new(Keep::ServiceLines);
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            for _ in 0..3 {
                telemetry::report_failure(LedgerOperation::Settle, "owner_grant_cap", None);
            }
            telemetry::report_failure(
                LedgerOperation::Settle,
                "owner_grant_cap",
                Some("restarting"),
            );
        });
    });
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.message.clone(),
                event.tags.get("code").cloned(),
                event.tags.get("cause").cloned()
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                Some("ledger.settle".to_owned()),
                Some("owner_grant_cap".to_owned()),
                None
            ),
            (
                Some("ledger.settle".to_owned()),
                Some("owner_grant_cap".to_owned()),
                Some("restarting".to_owned())
            ),
        ]
    );
}

#[test]
fn a_slow_statement_is_reported_by_its_own_operation_and_leaves_the_next_one_clean() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _context = runtime.enter();
    let disposable = runtime.block_on(Database::new());
    let ledger = runtime.block_on(disposable.ledger(&support::policy()));
    let bound = |name: &str| Identity {
        principal: Principal::Account(format!("slow-account-{name}")),
        plan: Plan::None,
        owner_grant: false,
        installation: Some(format!("slow-installation-{name}")),
        client: Client::Ios,
    };
    let logs = Captured::new(Keep::ServiceLines);
    let _capturing = logs.start();
    let mut answers = None;
    let events = sentry::test::with_captured_events(|| {
        answers = Some(runtime.block_on(async {
            let control = sqlx::PgPool::connect(&disposable.url).await.unwrap();
            sqlx::raw_sql("CREATE FUNCTION slow_binding() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(8); RETURN NEW; END $$; CREATE TRIGGER slow_binding BEFORE INSERT ON ai_bindings FOR EACH ROW EXECUTE FUNCTION slow_binding()")
                .execute(&control)
                .await
                .unwrap();
            let slow = database(LedgerOperation::Prepare, ledger.prepare(&bound("slow"), now()))
                .await
                .map(|_| ());
            let abandoned = tokio::time::timeout(
                Duration::from_secs(1),
                ledger.prepare(&bound("abandoned"), now()),
            )
            .await
            .is_err();
            sqlx::raw_sql("DROP TRIGGER slow_binding ON ai_bindings")
                .execute(&control)
                .await
                .unwrap();
            let alive = ledger.lock_alive().await;
            let next = database(LedgerOperation::Prepare, ledger.prepare(&bound("next"), now()))
                .await
                .map(|_| ());
            control.close().await;
            (slow, abandoned, alive, next)
        }));
    });
    drop(ledger);
    runtime.block_on(disposable.finish());
    assert_eq!(
        (
            answers,
            events
                .iter()
                .map(|event| (event.message.clone(), event.tags.get("cause").cloned()))
                .collect::<Vec<_>>()
        ),
        (
            Some((Err(StaticCode::AccountingUnavailable), true, true, Ok(()))),
            vec![(
                Some("ledger.prepare".to_owned()),
                Some("statement_timeout".to_owned())
            )]
        )
    );
}

#[test]
fn a_live_provider_refusing_the_key_or_the_account_reports_provider_credentials_and_its_other_errors_do_not()
 {
    let errors = [
        json!({"type":"invalid_request_error","code":"invalid_api_key"}),
        json!({"type":"insufficient_quota","code":"credit_balance_exhausted"}),
        json!({"type":"insufficient_quota","code":"insufficient_quota"}),
        json!({"type":"server_error","code":null}),
        json!({"type":"invalid_request_error","code":"invalid_value"}),
    ];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _context = runtime.enter();
    let disposable = runtime.block_on(Database::new());
    let provider_listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let provider_address = provider_listener.local_addr().unwrap();
    let played = errors.clone();
    let provider = runtime.spawn(async move {
        for error in played {
            let (socket, _) = provider_listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            socket.next().await.unwrap().unwrap();
            socket
                .send(Message::Text(
                    json!({"type":"error","event_id":"event_1","error":error})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            let _ = socket.close(None).await;
        }
    });
    let service = Arc::new(runtime.block_on(disposable.service(
        support::policy(),
        None,
        Some(support::live_client(
            format!("ws://{provider_address}/v1/realtime?intent=transcription"),
            "fixture",
        )),
    )));
    let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let address = listener.local_addr().unwrap();
    let router = public_router(service.clone());
    let server = runtime.spawn(async move { axum::serve(listener, router).await.unwrap() });
    let pass = support::sign(
        json!({"aud":"ai","env":"development","iat":support::NOW,"exp":support::NOW+600_000,"sub":{"account":"refused"},"plan":"one","ownerGrant":true,"client":"ios"}),
    );
    let sessions = errors
        .iter()
        .enumerate()
        .map(|(index, error)| {
            let mut failed = Value::Null;
            let events = sentry::test::with_captured_events(|| {
                failed = runtime.block_on(tokio::time::timeout(Duration::from_secs(10), async {
                    let mut request = format!(
                        "ws://{address}/v1/calls/a_session_the_provider_refused_{index}/transcription?label=talk"
                    )
                    .into_client_request()
                    .unwrap();
                    request.headers_mut().insert(
                        header::AUTHORIZATION,
                        format!("Bearer {pass}").parse().unwrap(),
                    );
                    request.headers_mut().insert(
                        header::SEC_WEBSOCKET_PROTOCOL,
                        "wm-live.v1".parse().unwrap(),
                    );
                    let (mut caller, _) = tokio_tungstenite::connect_async(request).await.unwrap();
                    async {
                        loop {
                            let message = caller.next().await.unwrap().unwrap();
                            if message.is_text() {
                                break serde_json::from_str::<Value>(message.to_text().unwrap())
                                    .unwrap();
                            }
                        }
                    }
                    .await
                }))
                .expect("the session sent no message within ten seconds");
            });
            (
                error["code"].clone(),
                failed["code"].clone(),
                events
                    .iter()
                    .filter(|event| event.message.as_deref() == Some("provider.transcription"))
                    .map(|event| {
                        (
                            event.level,
                            event
                                .fingerprint
                                .iter()
                                .map(|part| part.to_string())
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    server.abort();
    runtime
        .block_on(tokio::time::timeout(Duration::from_secs(10), provider))
        .expect("the provider was not reached by every session within ten seconds")
        .unwrap();
    service.drain.cancel();
    drop(service);
    runtime.block_on(disposable.finish());
    let credentials = vec![(
        sentry::Level::Error,
        vec![
            "provider.transcription".to_owned(),
            "provider_credentials".to_owned(),
        ],
    )];
    assert_eq!(
        sessions,
        vec![
            (
                json!("invalid_api_key"),
                json!("provider_unavailable"),
                credentials.clone()
            ),
            (
                json!("credit_balance_exhausted"),
                json!("provider_unavailable"),
                credentials.clone()
            ),
            (
                json!("insufficient_quota"),
                json!("provider_unavailable"),
                credentials
            ),
            (Value::Null, json!("provider_unavailable"), vec![]),
            (
                json!("invalid_value"),
                json!("provider_unavailable"),
                vec![]
            ),
        ]
    );
}

#[test]
fn a_live_provider_refusing_the_key_after_the_session_opens_reports_provider_credentials_and_its_other_errors_do_not()
 {
    let errors = [
        json!({"type":"invalid_request_error","code":"invalid_api_key"}),
        json!({"type":"server_error","code":null}),
    ];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _context = runtime.enter();
    let disposable = runtime.block_on(Database::new());
    let provider_listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let provider_address = provider_listener.local_addr().unwrap();
    let played = errors.clone();
    let provider = runtime.spawn(async move {
        for error in played {
            let (socket, _) = provider_listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            loop {
                let message = socket.next().await.unwrap().unwrap();
                if !message.is_text() {
                    continue;
                }
                let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                if value["type"] == "session.update" {
                    socket
                        .send(Message::Text(
                            json!({"type":"session.updated","session":value["session"]})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .unwrap();
                }
                if value["type"] == "input_audio_buffer.append" {
                    socket
                        .send(Message::Text(
                            json!({"type":"error","event_id":"event_1","error":error})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .unwrap();
                    break;
                }
            }
            // Dropped with no close frame, so the session's next read fails after the refusal.
            drop(socket);
        }
    });
    let service = Arc::new(runtime.block_on(disposable.service(
        support::policy(),
        None,
        Some(support::live_client(
            format!("ws://{provider_address}/v1/realtime?intent=transcription"),
            "fixture",
        )),
    )));
    let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let address = listener.local_addr().unwrap();
    let router = public_router(service.clone());
    let server = runtime.spawn(async move { axum::serve(listener, router).await.unwrap() });
    let pass = support::sign(
        json!({"aud":"ai","env":"development","iat":support::NOW,"exp":support::NOW+600_000,"sub":{"account":"refused"},"plan":"one","ownerGrant":true,"client":"ios"}),
    );
    let sessions = errors
        .iter()
        .enumerate()
        .map(|(index, error)| {
            let mut failed = Value::Null;
            let events = sentry::test::with_captured_events(|| {
                failed = runtime.block_on(tokio::time::timeout(Duration::from_secs(10), async {
                    let mut request = format!(
                        "ws://{address}/v1/calls/a_session_refused_after_it_opened_{index}/transcription?label=talk"
                    )
                    .into_client_request()
                    .unwrap();
                    request.headers_mut().insert(
                        header::AUTHORIZATION,
                        format!("Bearer {pass}").parse().unwrap(),
                    );
                    request.headers_mut().insert(
                        header::SEC_WEBSOCKET_PROTOCOL,
                        "wm-live.v1".parse().unwrap(),
                    );
                    let (mut caller, _) = tokio_tungstenite::connect_async(request).await.unwrap();
                    async {
                        loop {
                            let message = caller.next().await.unwrap().unwrap();
                            if !message.is_text() {
                                continue;
                            }
                            let value: Value =
                                serde_json::from_str(message.to_text().unwrap()).unwrap();
                            if value["type"] != "started" {
                                break value;
                            }
                            caller
                                .send(Message::Binary(vec![0; 48000].into()))
                                .await
                                .unwrap();
                        }
                    }
                    .await
                }))
                .expect("the session sent no terminal within ten seconds");
            });
            (
                error["code"].clone(),
                failed["code"].clone(),
                events
                    .iter()
                    .filter(|event| event.message.as_deref() == Some("provider.transcription"))
                    .map(|event| {
                        (
                            event.level,
                            event
                                .fingerprint
                                .iter()
                                .map(|part| part.to_string())
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    server.abort();
    runtime
        .block_on(tokio::time::timeout(Duration::from_secs(10), provider))
        .expect("the provider was not reached by every session within ten seconds")
        .unwrap();
    service.drain.cancel();
    drop(service);
    runtime.block_on(disposable.finish());
    assert_eq!(
        sessions,
        vec![
            (
                json!("invalid_api_key"),
                json!("provider_failed"),
                vec![(
                    sentry::Level::Error,
                    vec![
                        "provider.transcription".to_owned(),
                        "provider_credentials".to_owned(),
                    ],
                )]
            ),
            (Value::Null, json!("provider_failed"), vec![]),
        ]
    );
}

#[test]
fn every_operation_the_server_reports_keeps_the_name_its_alerts_watch() {
    fn ledger(operation: LedgerOperation) -> &'static str {
        match operation {
            LedgerOperation::AcquireLock => "ledger.acquire_lock",
            LedgerOperation::Admit => "ledger.admit",
            LedgerOperation::Allowance => "ledger.allowance",
            LedgerOperation::Call => "ledger.call",
            LedgerOperation::Calls => "ledger.calls",
            LedgerOperation::Close => "ledger.close",
            LedgerOperation::Connect => "ledger.connect",
            LedgerOperation::Correct => "ledger.correct",
            LedgerOperation::Dispatch => "ledger.dispatch",
            LedgerOperation::DrainEvents => "ledger.drain_events",
            LedgerOperation::ExtendLive => "ledger.extend_live",
            LedgerOperation::Fund => "ledger.fund",
            LedgerOperation::Fuse => "ledger.fuse",
            LedgerOperation::Lifecycle => "ledger.lifecycle",
            LedgerOperation::Lock => "ledger.lock",
            LedgerOperation::Lookup => "ledger.lookup",
            LedgerOperation::Prepare => "ledger.prepare",
            LedgerOperation::Principal => "ledger.principal",
            LedgerOperation::Reopen => "ledger.reopen",
            LedgerOperation::Settle => "ledger.settle",
            LedgerOperation::Shared => "ledger.shared",
            LedgerOperation::Sweep => "ledger.sweep",
            LedgerOperation::Withdraw => "ledger.withdraw",
        }
    }
    fn failure(failure: Failure) -> &'static str {
        match failure {
            Failure::Ledger(operation) => ledger(operation),
            Failure::SweepEnd => "sweep.end",
            Failure::ProviderCount => "provider.count",
            Failure::ProviderText => "provider.text",
            Failure::ProviderTranscription => "provider.transcription",
            Failure::GrantOwner => "grant.owner",
            Failure::InstallationBind => "installation.bind",
            Failure::PolicyLoad => "policy.load",
            Failure::ListenerPublicBind => "listener.public_bind",
            Failure::ListenerInternalBind => "listener.internal_bind",
        }
    }
    fn warning(warning: Warning) -> &'static str {
        match warning {
            Warning::ProviderFuse => "provider.fuse",
            Warning::ProviderFailing => "provider.failing",
            Warning::BudgetThreshold => "budget.threshold",
            Warning::BackgroundHour => "background.hour",
        }
    }
    let failures: Vec<_> = [
        LedgerOperation::AcquireLock,
        LedgerOperation::Admit,
        LedgerOperation::Allowance,
        LedgerOperation::Call,
        LedgerOperation::Calls,
        LedgerOperation::Close,
        LedgerOperation::Connect,
        LedgerOperation::Correct,
        LedgerOperation::Dispatch,
        LedgerOperation::DrainEvents,
        LedgerOperation::ExtendLive,
        LedgerOperation::Fund,
        LedgerOperation::Fuse,
        LedgerOperation::Lifecycle,
        LedgerOperation::Lock,
        LedgerOperation::Lookup,
        LedgerOperation::Prepare,
        LedgerOperation::Principal,
        LedgerOperation::Reopen,
        LedgerOperation::Settle,
        LedgerOperation::Shared,
        LedgerOperation::Sweep,
        LedgerOperation::Withdraw,
    ]
    .map(Failure::Ledger)
    .into_iter()
    .chain([
        Failure::SweepEnd,
        Failure::ProviderCount,
        Failure::ProviderText,
        Failure::ProviderTranscription,
        Failure::GrantOwner,
        Failure::InstallationBind,
        Failure::PolicyLoad,
        Failure::ListenerPublicBind,
        Failure::ListenerInternalBind,
    ])
    .collect();
    let warnings = [
        Warning::ProviderFuse,
        Warning::ProviderFailing,
        Warning::BudgetThreshold,
        Warning::BackgroundHour,
    ];
    assert_eq!(
        failures
            .iter()
            .copied()
            .map(Failure::as_str)
            .collect::<Vec<_>>(),
        failures.iter().copied().map(failure).collect::<Vec<_>>()
    );
    assert_eq!(warnings.map(Warning::as_str), warnings.map(warning));
    assert_eq!(
        [GRANT_FUND, GRANT_CLOSE, GRANT_REOPEN],
        ["grant.fund", "grant.close", "grant.reopen"],
        "a grant that conflicts warns under its write's name"
    );
}
