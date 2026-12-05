mod capture;

use ai_domain::*;
use ai_providers::{Anthropic, CarryKey, LiveClient, LiveConfig, Secret, TextRequest};
use ai_server::{
    Service,
    config::Config,
    guards::{Arrivals, Rates, Window},
    internal_router,
    policy::Policy,
    public_router,
    refusals::{Refusal, Refusals},
    results::Results,
    wire::{
        self, AllowanceResponse, CallResponse, PrincipalLedgerResponse, SharedLedgerResponse,
        StatusResponse,
    },
};
use ai_storage::Ledger;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use capture::{Captured, Keep};
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Semaphore;
use tokio_tungstenite::tungstenite::{Message as SocketMessage, client::IntoClientRequest};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

fn fixtures() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../packages/api-contract/ai/wire/fixtures.json"
    ))
    .unwrap()
}

fn body(response: impl serde::Serialize) -> Value {
    serde_json::to_value(response).unwrap()
}

fn usd(value: &str) -> NanoUsd {
    NanoUsd::from_usd(value).unwrap()
}

fn free_allowance() -> Allowance {
    Allowance {
        tier: Tier::Free,
        period: AllowancePeriod::CalendarMonthUtc,
        limit: usd("0.5"),
        used: usd("0.01"),
        reserved: usd("0.02"),
        remaining: usd("0.47"),
        resets_at: Some(1801440000000),
        budget_resets_at: None,
        code: StaticCode::Ok,
        text: [ModelClass::Large, ModelClass::Medium, ModelClass::Small],
        transcription: false,
    }
}

fn sample_call() -> Call {
    Call {
        id: 41,
        principal: Principal::Account("account-vector".to_owned()),
        caller_id: CallerId::new("abcdefghijklmnopqrstuv".to_owned()).unwrap(),
        capability: Capability::Text,
        tier: Tier::Free,
        requested: ModelClass::Small,
        route: ModelRoute {
            provider: Provider::Anthropic,
            model: "claude-haiku-4-5".to_owned(),
            served: ModelClass::Small,
        },
        price_version: "2026-11-15".to_owned(),
        label: "other".to_owned(),
        client: Client::Web,
        state: CallState::Settled,
        reservation: usd("0.002"),
        charged: Some(usd("0.0002325")),
        original_charge: None,
        max_tokens: Some(100),
        usage: Some(TokenUsage {
            input: 10,
            output: 20,
            cache_write: 30,
            cache_write_1h: 40,
            cache_read: 50,
        }),
        audio_bytes: 0,
        audio_seconds: 0,
        turns: 0,
        slices: 0,
        provider_request_id: Some("req_vector".to_owned()),
        stop: Some(Stop::Completed),
        code: None,
        created_at: 1800000000000,
        ended_at: Some(1800000001000),
    }
}

fn sample_budgets() -> Vec<Budget> {
    vec![
        Budget {
            id: Some(1),
            kind: BudgetKind::AccountMonth,
            pool: None,
            period: Some(Period::new(1798761600000, 1801440000000).unwrap()),
            limit: usd("0.5"),
            spent: usd("0.01"),
            held: usd("0.02"),
        },
        Budget {
            id: Some(2),
            kind: BudgetKind::Grant,
            pool: None,
            period: Some(Period::new(1800000000000, 1802592000000).unwrap()),
            limit: usd("7"),
            spent: usd("0.1"),
            held: usd("0.2"),
        },
    ]
}

fn sample_grants() -> Vec<Grant> {
    vec![Grant {
        id: 2,
        reference: "period-vector".to_owned(),
        account_id: "account-vector".to_owned(),
        source: GrantSource::Subscription,
        requested_start: Some(1800000000000),
        period: Period::new(1800000000000, 1802592000000).unwrap(),
        closed_at: None,
        budget_id: 2,
        amount: usd("7"),
        spent: usd("0.1"),
        held: usd("0.2"),
    }]
}

#[tokio::test]
async fn every_refusal_status_and_whole_body_matches_shared_contract() {
    let fixture = fixtures();
    for case in fixture["refusals"].as_array().unwrap() {
        let response = Refusal::parse(case["body"]["code"].as_str().unwrap())
            .unwrap()
            .answer(
                (!case["body"]["allowance"].is_null())
                    .then(|| AllowanceResponse::new(&free_allowance()))
                    .flatten(),
            );
        assert_eq!(
            response.status().as_u16(),
            case["status"].as_u64().unwrap() as u16
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&to_bytes(response.into_body(), 65536).await.unwrap())
                .unwrap(),
            case["body"]
        );
    }
}

#[test]

fn every_tier_grace_period_and_exhaustion_serializes_the_whole_allowance() {
    let fixture = fixtures();
    let free = free_allowance();
    let empty = Allowance {
        used: usd("0"),
        reserved: usd("0"),
        remaining: usd("0.5"),
        ..free.clone()
    };
    let one = Allowance {
        tier: Tier::One,
        period: AllowancePeriod::BillingPeriod,
        limit: usd("7"),
        used: usd("0.1"),
        reserved: usd("0.2"),
        remaining: usd("6.7"),
        resets_at: Some(1802592000000),
        transcription: true,
        ..free.clone()
    };
    let cases = [
        (
            "anonymous",
            Allowance {
                tier: Tier::Anonymous,
                period: AllowancePeriod::Lifetime,
                limit: usd("0.25"),
                remaining: usd("0.25"),
                resets_at: None,
                text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
                ..empty.clone()
            },
        ),
        ("free", free),
        ("one_subscription", one.clone()),
        (
            "one_owner",
            Allowance {
                period: AllowancePeriod::CalendarMonthUtc,
                used: usd("0"),
                reserved: usd("0"),
                remaining: usd("7"),
                resets_at: Some(1801440000000),
                ..one
            },
        ),
        ("one_without_grant", empty.clone()),
        (
            "subject_exhausted",
            Allowance {
                used: usd("0.5"),
                remaining: usd("0"),
                code: StaticCode::SubjectExhausted,
                budget_resets_at: Some(1801440000000),
                ..empty.clone()
            },
        ),
        (
            "free_month_exhausted",
            Allowance {
                code: StaticCode::FreeMonthExhausted,
                budget_resets_at: Some(1801440000000),
                ..empty.clone()
            },
        ),
        (
            "free_day_exhausted",
            Allowance {
                code: StaticCode::FreeDayExhausted,
                budget_resets_at: Some(1800057600000),
                ..empty.clone()
            },
        ),
        (
            "concurrency_exhausted",
            Allowance {
                reserved: usd("0.002"),
                remaining: usd("0.498"),
                code: StaticCode::ConcurrencyExhausted,
                ..empty
            },
        ),
    ];
    for (name, value) in cases {
        assert_eq!(
            AllowanceResponse::new(&value).map(body),
            Some(fixture["allowances"][name].clone()),
            "{name}"
        );
    }
    assert_eq!(
        AllowanceResponse::new(&Allowance {
            tier: Tier::Background,
            ..free_allowance()
        })
        .map(body),
        None
    );
}

#[test]

fn request_parsers_accept_complete_contract_and_reject_unknown_fields() {
    let fixture = fixtures();
    let parsed = TextRequest::parse(&serde_json::to_vec(&fixture["textRequest"]).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(parsed).unwrap(),
        fixture["textRequest"]
    );
    for key in ["temperature", "modelId", "toolChoice"] {
        let mut invalid = fixture["textRequest"].clone();
        invalid[key] = json!("forbidden");
        assert!(TextRequest::parse(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
    for (said, strict) in [(None, true), (Some(false), false), (Some(true), true)] {
        let mut request = fixture["textRequest"].clone();
        let tool = request["tools"][0].as_object_mut().unwrap();
        tool.remove("strict");
        if let Some(said) = said {
            tool.insert("strict".into(), json!(said));
        }
        let parsed = TextRequest::parse(&serde_json::to_vec(&request).unwrap()).unwrap();
        assert_eq!(parsed.tools[0].strict, strict);
    }
    let request: wire::FundRequest =
        serde_json::from_value(fixture["internalRequests"]["fund"].clone()).unwrap();
    assert_eq!(
        json!({ "accountId":request.account_id,"plan":request.plan,"period":{ "start":request.period.start,"end":request.period.end } } ),
        fixture["internalRequests"]["fund"]
    );
    let close: wire::CloseRequest =
        serde_json::from_value(fixture["internalRequests"]["close"].clone()).unwrap();
    assert_eq!(
        json!({ "closedAt":close.closed_at } ),
        fixture["internalRequests"]["close"]
    );
    let correct: wire::CorrectRequest =
        serde_json::from_value(fixture["internalRequests"]["correct"].clone()).unwrap();
    assert_eq!(
        json!({ "charged":correct.charged } ),
        fixture["internalRequests"]["correct"]
    );
    assert!(serde_json::from_value::<wire::CorrectRequest>(json!({ "charged":0.001 } )).is_err());
    assert!(
        serde_json::from_value::<wire::CloseRequest>(json!({ "closedAt":1,"unknown":true } ))
            .is_err()
    );
}

#[test]

fn every_call_state_and_operator_metadata_matches_the_complete_contract() {
    let fixture = fixtures();
    for (index, state, charge, end) in [
        (0, CallState::Reserved, None, None),
        (1, CallState::Dispatched, None, None),
        (
            2,
            CallState::Settled,
            Some(usd("0.001")),
            Some(1800000001000),
        ),
        (
            3,
            CallState::Unconsumed,
            Some(usd("0")),
            Some(1800000001000),
        ),
        (
            4,
            CallState::Assumed,
            Some(usd("0.002")),
            Some(1800000001000),
        ),
    ] {
        let call = Call {
            state,
            charged: charge,
            ended_at: end,
            stop: None,
            code: None,
            ..sample_call()
        };
        assert_eq!(body(StatusResponse::new(&call)), fixture["calls"][index]);
    }
    assert_eq!(
        body(CallResponse::new(&sample_call())),
        fixture["internalCalls"]["settled"]
    );
    let corrected = Call {
        state: CallState::Assumed,
        charged: Some(usd("0.001")),
        original_charge: Some(usd("0.002")),
        usage: None,
        stop: None,
        code: Some(StaticCode::ProviderFailed),
        ..sample_call()
    };
    assert_eq!(
        body(CallResponse::new(&corrected)),
        fixture["internalCalls"]["corrected"]
    );
    let live = Call {
        id: 42,
        capability: Capability::Transcription,
        tier: Tier::One,
        route: ModelRoute {
            provider: Provider::OpenAi,
            model: "gpt-live-transcribe".to_owned(),
            served: ModelClass::Small,
        },
        reservation: usd("0.017"),
        charged: Some(usd("0.000283334")),
        max_tokens: None,
        usage: None,
        audio_bytes: 48000,
        audio_seconds: 1,
        turns: 1,
        slices: 1,
        ..sample_call()
    };
    assert_eq!(
        body(CallResponse::new(&live)),
        fixture["internalCalls"]["transcription"]
    );
    let background = Call {
        id: 43,
        caller_id: CallerId::new("backgroundcallvector00".to_owned()).unwrap(),
        tier: Tier::Background,
        requested: ModelClass::Medium,
        route: ModelRoute {
            provider: Provider::Anthropic,
            model: "claude-sonnet-5".to_owned(),
            served: ModelClass::Medium,
        },
        label: "echoes".to_owned(),
        client: Client::Server,
        ..sample_call()
    };
    assert_eq!(
        body(CallResponse::new(&background)),
        fixture["internalCalls"]["background"]
    );
    let principal = PrincipalLedger {
        budgets: sample_budgets(),
        grants: sample_grants(),
        installations: vec!["installation-vector".to_owned()],
        calls: vec![sample_call()],
    };
    assert_eq!(
        body(PrincipalLedgerResponse::new(principal)),
        fixture["internalPrincipal"]
    );
    let shared = SharedLedger {
        budgets: vec![
            Budget {
                id: Some(3),
                kind: BudgetKind::FreeMonth,
                limit: usd("100"),
                spent: usd("50"),
                held: usd("1"),
                ..sample_budgets().remove(0)
            },
            Budget {
                id: Some(4),
                kind: BudgetKind::BackgroundMonth,
                limit: usd("30"),
                spent: usd("1.5"),
                held: usd("0.25"),
                ..sample_budgets().remove(0)
            },
            Budget {
                id: Some(5),
                kind: BudgetKind::BackgroundDay,
                pool: Some("background".to_owned()),
                period: Some(Period::new(1799971200000, 1800057600000).unwrap()),
                limit: usd("3"),
                spent: usd("0.5"),
                held: usd("0.25"),
            },
        ],
        fuses: vec![
            ProviderFuse {
                provider: Provider::Anthropic,
                spent: usd("20.000000001"),
                limit: usd("20"),
                paused: true,
            },
            ProviderFuse {
                provider: Provider::OpenAi,
                spent: usd("0"),
                limit: usd("20"),
                paused: false,
            },
        ],
        background_hour: BackgroundCeiling {
            spent: usd("0.4"),
            held: usd("0.16015"),
            limit: usd("1"),
        },
    };
    assert_eq!(body(SharedLedgerResponse::new(shared)), fixture["shared"]);
}

fn signed_pass(principal: &str, plan: &str, owner: bool) -> String {
    let key = SigningKey::from_bytes(
        &URL_SAFE_NO_PAD
            .decode("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A")
            .unwrap()
            .try_into()
            .unwrap(),
    );
    let mut payload = json!({ "aud":"ai","env":"development","iat":1800000000000i64,"exp":1800000600000i64,"sub":{ "account":principal } ,"plan":plan,"client":"web" } );
    if owner {
        payload["ownerGrant"] = json!(true);
    }
    let signed = format!(
        "wm-pass.v1.test-rfc8032.{}",
        URL_SAFE_NO_PAD.encode(payload.to_string())
    );
    format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes())
    )
}

struct TestService {
    service: Arc<Service>,
    admin: sqlx::PgPool,
    database: String,
    pool: sqlx::PgPool,
}

impl TestService {
    async fn new(provider_url: Option<&str>, live_url: Option<&str>) -> Option<Self> {
        let Ok(source) = std::env::var("AI_TEST_DATABASE_URL") else {
            assert!(
                std::env::var("CI").is_err(),
                "AI_TEST_DATABASE_URL required in CI"
            );
            return None;
        };
        let admin = sqlx::PgPool::connect(&source).await.unwrap();
        let database = format!("ai_wire_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
            .execute(&admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&source).unwrap();
        url.set_path(&database);
        let variables = HashMap::from([
            ("AI_ENVIRONMENT", "development".to_owned()),
            ("AI_DATABASE_URL", url.to_string()),
            (
                "AI_PASS_KEYS",
                r#"{"test-rfc8032":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}"#.to_owned(),
            ),
            ("AI_CARRY_KEY", URL_SAFE_NO_PAD.encode([42; 32])),
            ("AI_FUNDING_SECRET", "f".repeat(32)),
            ("AI_OPERATOR_SECRET", "o".repeat(32)),
        ]);
        let config = Arc::new(Config::from_environment(|key| variables.get(key).cloned()).unwrap());
        let policy = Arc::new(
            Policy::parse(
                include_str!("../../../config/tiers.toml"),
                include_str!("../../../config/prices.toml"),
            )
            .unwrap(),
        );
        let ledger = Ledger::connect(url.as_ref(), policy.tiers.clone(), policy.prices.clone())
            .await
            .unwrap();
        assert!(ledger.acquire_lock().await.unwrap());
        let service = Arc::new(Service {
            config,
            ledger,
            policy,
            text: provider_url.map(|url| {
                Arc::new(
                    Anthropic::new(url, Secret::new("mock".to_owned()), CarryKey::new([42; 32]))
                        .unwrap(),
                )
            }),
            live: live_url.map(|url| {
                Arc::new(
                    LiveClient::new(LiveConfig {
                        url: url.to_owned(),
                        key: Secret::new("mock".to_owned()),
                        model: "gpt-live-transcribe".to_owned(),
                        delay: "low".to_owned(),
                    })
                    .unwrap(),
                )
            }),
            results: Results::default(),
            pictures: ai_server::pictures::Pictures::default(),
            rates: Rates::default(),
            arrivals: Arrivals::default(),
            refusals: Refusals::default(),
            provider_health: Default::default(),
            calls: Arc::new(Semaphore::new(256)),
            answers: Arc::new(Semaphore::new(ai_server::config::ANSWERS_TOTAL)),
            sessions: Arc::new(Semaphore::new(64)),
            active: Mutex::new(HashSet::new()),
            drain: CancellationToken::new(),
            lifecycle: tokio::sync::Mutex::new(()),
            clock: Arc::new(|| 1800000000000),
        });
        let pool = sqlx::PgPool::connect(url.as_ref()).await.unwrap();
        Some(Self {
            service,
            admin,
            database,
            pool,
        })
    }
    async fn internal(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        funding: bool,
    ) -> (u16, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(
                header::AUTHORIZATION,
                format!(
                    "Bearer {}",
                    if funding {
                        "f".repeat(32)
                    } else {
                        "o".repeat(32)
                    }
                ),
            )
            .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
            .unwrap();
        let response = internal_router(self.service.clone())
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "no-store, no-transform"
        );
        let status = response.status().as_u16();
        let value = serde_json::from_slice(
            &to_bytes(response.into_body(), 2 * 1024 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        (status, value)
    }
    async fn finish(self) {
        self.service.drain.cancel();
        self.pool.close().await;
        drop(self.service);
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname=$1 AND backend_type='client backend'")
            .bind(&self.database)
            .execute(&self.admin)
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {}",
            self.database
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        self.admin.close().await;
    }
}

#[tokio::test]
async fn funding_and_correction_http_responses_match_shared_contract() {
    let Some(test) = TestService::new(None, None).await else {
        return;
    };
    let fixture = fixtures();
    let fund = &fixture["internalRequests"]["fund"];
    let mut elsewhere = fund.clone();
    elsewhere["accountId"] = json!("account-other");
    for (path, body, index) in [
        ("/internal/v1/grants/period-vector", fund, 0),
        ("/internal/v1/grants/period-vector", fund, 1),
        ("/internal/v1/grants/period-vector", &elsewhere, 2),
    ] {
        assert_eq!(
            test.internal("PUT", path, Some(body), true).await,
            (200, fixture["grantOutcomes"][index].clone())
        );
    }
    for suffix in ["close", "reopen"] {
        assert_eq!(
            test.internal(
                "POST",
                &format!("/internal/v1/grants/unknown/{suffix}"),
                (suffix == "close").then_some(&fixture["internalRequests"]["close"]),
                true
            )
            .await,
            (200, fixture["grantOutcomes"][3].clone())
        );
    }
    for path in [
        "/internal/v1/grants/period-vector/close",
        "/internal/v1/grants/period-vector/reopen",
    ] {
        assert_eq!(
            test.internal(
                "POST",
                path,
                path.ends_with("close")
                    .then_some(&fixture["internalRequests"]["close"]),
                true
            )
            .await,
            (200, fixture["grantOutcomes"][0].clone())
        );
    }
    let identity = Identity {
        principal: Principal::Account("account-vector".to_owned()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Web,
    };
    let outcome = test
        .service
        .ledger
        .admit(
            Admission {
                attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                identity,
                caller_id: CallerId::new("abcdefghijklmnopqrstuv".to_owned()).unwrap(),
                label: "other".to_owned(),
                requested: ModelClass::Small,
                expected_route: test
                    .service
                    .policy
                    .tiers
                    .route(Tier::Free, ModelClass::Small)
                    .unwrap(),
                reservation: Reservation::Text(TextBudget {
                    input_tokens: 10,
                    max_tokens: 100,
                    min_tokens: None,
                    cache: false,
                }),
            },
            1800000000000,
        )
        .await
        .unwrap();
    let call = match outcome {
        AdmissionOutcome::Admitted(call) => call,
        AdmissionOutcome::Existing(_) => panic!("new call required"),
    };
    test.service
        .ledger
        .dispatch(call.id, 1800000000000)
        .await
        .unwrap();
    test.service
        .ledger
        .settle(
            call.id,
            Settlement {
                charge: Charge::Assumed,
                stop: None,
                code: Some(StaticCode::ProviderFailed),
                provider_request_id: None,
            },
            1800000001000,
        )
        .await
        .unwrap();
    for name in ["corrected", "replayed"] {
        assert_eq!(
            test.internal(
                "POST",
                &format!("/internal/v1/calls/{}/correct", call.id),
                Some(&fixture["internalRequests"]["correct"]),
                false
            )
            .await,
            (200, fixture["corrections"][name].clone())
        );
    }
    let mut expected = fixture["internalCalls"]["corrected"].clone();
    expected["id"] = json!(call.id);
    expected["reservation"] = json!("0.000575");
    expected["originalCharge"] = json!("0.000575");
    expected["providerRequestId"] = Value::Null;
    assert_eq!(
        test.internal(
            "GET",
            &format!("/internal/v1/calls/{}", call.id),
            None,
            false
        )
        .await,
        (200, expected)
    );
    test.finish().await;
}

#[tokio::test]
async fn the_grants_door_stores_each_period_as_sent_and_a_close_until_its_reopen() {
    let Some(test) = TestService::new(None, None).await else {
        return;
    };
    let fixture = fixtures();
    let (november, november_15, charged, refunded, december, december_15) = (
        1_793_491_200_000_i64,
        1_794_700_800_000_i64,
        1_796_068_800_000_i64,
        1_796_076_000_000_i64,
        1_796_083_200_000_i64,
        1_797_292_800_000_i64,
    );
    let outcome = |index: usize| (200, fixture["grantOutcomes"][index].clone());
    let fund = |start: i64, end: i64| {
        let mut body = fixture["internalRequests"]["fund"].clone();
        body["period"] = json!({ "start": start, "end": end });
        body
    };
    let grant = |id: i64, reference: &str, period: (i64, i64), closed_at: Option<i64>| {
        json!({
            "id": id,
            "reference": reference,
            "accountId": "account-vector",
            "source": "subscription",
            "period": { "start": period.0, "end": period.1 },
            "closedAt": closed_at,
            "amount": "7",
            "spent": "0",
            "held": "0"
        })
    };
    let grants = async || {
        let (status, principal) = test
            .internal(
                "GET",
                "/internal/v1/principals/account/account-vector",
                None,
                false,
            )
            .await;
        (status, principal["grants"].clone())
    };
    let funded = json!([
        grant(1, "november", (november, december), None),
        grant(2, "second", (november_15, december_15), None),
        grant(3, "inside", (charged, december), None)
    ]);
    for (path, body, answer) in [
        ("/internal/v1/grants/november", fund(november, december), 0),
        (
            "/internal/v1/grants/second",
            fund(november_15, december_15),
            0,
        ),
        (
            "/internal/v1/grants/second",
            fund(november_15, december_15),
            1,
        ),
        ("/internal/v1/grants/second", fund(november, december_15), 2),
        (
            "/internal/v1/grants/second",
            fund(november_15 + 1, december_15),
            2,
        ),
        ("/internal/v1/grants/inside", fund(charged, december), 0),
    ] {
        assert_eq!(
            test.internal("PUT", path, Some(&body), true).await,
            outcome(answer),
            "{path} {}",
            body["period"]
        );
    }
    assert_eq!(grants().await, (200, funded.clone()));
    let close = |closed_at: i64| {
        let mut body = fixture["internalRequests"]["close"].clone();
        body["closedAt"] = json!(closed_at);
        body
    };
    for closed_at in [refunded, december_15, charged] {
        assert_eq!(
            test.internal(
                "POST",
                "/internal/v1/grants/second/close",
                Some(&close(closed_at)),
                true
            )
            .await,
            outcome(0)
        );
    }
    assert_eq!(
        grants().await,
        (
            200,
            json!([
                grant(1, "november", (november, december), None),
                grant(2, "second", (november_15, december_15), Some(charged)),
                grant(3, "inside", (charged, december), None)
            ])
        )
    );
    assert_eq!(
        test.internal("POST", "/internal/v1/grants/second/reopen", None, true)
            .await,
        outcome(0)
    );
    assert_eq!(grants().await, (200, funded));
    test.finish().await;
}

#[tokio::test]
async fn the_grants_door_line_names_the_operation_and_its_answer_in_fixed_words() {
    let Some(test) = TestService::new(None, None).await else {
        return;
    };
    let logs = Captured::new(Keep::EveryLine);
    let _capturing = logs.start();
    let fixture = fixtures();
    let (november, november_10, november_15, december, december_15) = (
        1_793_491_200_000_i64,
        1_794_268_800_000_i64,
        1_794_700_800_000_i64,
        1_796_083_200_000_i64,
        1_797_292_800_000_i64,
    );
    let fund = |account: &str, start: i64, end: i64| {
        let mut body = fixture["internalRequests"]["fund"].clone();
        body["accountId"] = json!(account);
        body["period"] = json!({ "start": start, "end": end });
        body
    };
    let mut close = fixture["internalRequests"]["close"].clone();
    close["closedAt"] = json!(november_10);
    let budget: i64 = sqlx::query_scalar("INSERT INTO ai_budgets(budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos) VALUES($1,'grant','account',$2,$3,$4,7000000000) RETURNING id")
        .bind("pre-migration")
        .bind("account-vector")
        .bind(november_10)
        .bind(december)
        .fetch_one(&test.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_grants(reference,account_id,source,plan,period_start,period_end,budget_id) VALUES($1,$2,'subscription','one',$3,$4,$5)")
        .bind("pre-migration")
        .bind("account-vector")
        .bind(november_10)
        .bind(december)
        .bind(budget)
        .execute(&test.pool)
        .await
        .unwrap();
    let mut answers = Vec::new();
    for (method, path, body) in [
        (
            "PUT",
            "november",
            Some(fund("account-vector", november, december)),
        ),
        (
            "PUT",
            "second",
            Some(fund("account-vector", november_15, december_15)),
        ),
        (
            "PUT",
            "second",
            Some(fund("account-vector", november_15, december_15)),
        ),
        (
            "PUT",
            "second",
            Some(fund("account-other", november_15, december_15)),
        ),
        ("POST", "november/close", Some(close.clone())),
        ("POST", "november/reopen", None),
        ("POST", "unknown/close", Some(close.clone())),
        ("POST", "unknown/reopen", None),
        (
            "PUT",
            "pre-migration",
            Some(fund("account-vector", november, december)),
        ),
        (
            "PUT",
            "pre-migration",
            Some(fund("account-vector", november, december)),
        ),
    ] {
        let (_, answer) = test
            .internal(
                method,
                &format!("/internal/v1/grants/{path}"),
                body.as_ref(),
                true,
            )
            .await;
        answers.push(answer["outcome"].as_str().unwrap_or_default().to_owned());
    }
    let written = logs.text();
    let lines = written
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["message"] == "write")
        .map(|line| {
            let mut fields = line
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            fields.sort();
            (
                line["operation"].as_str().unwrap().to_owned(),
                line["outcome"].as_str().unwrap().to_owned(),
                fields,
            )
        })
        .collect::<Vec<_>>();
    let fields = lines.first().map(|line| line.2.clone()).unwrap_or_default();
    let line =
        |operation: &str, outcome: &str| (operation.to_owned(), outcome.to_owned(), fields.clone());
    assert_eq!(
        lines,
        [
            line("grant.fund", "ok"),
            line("grant.fund", "ok"),
            line("grant.fund", "replay"),
            line("grant.fund", "conflict"),
            line("grant.close", "ok"),
            line("grant.reopen", "ok"),
            line("grant.close", "not_found"),
            line("grant.reopen", "not_found"),
            line("grant.fund", "recorded_start"),
            line("grant.fund", "replay"),
        ]
    );
    assert_eq!(
        answers,
        [
            "ok",
            "ok",
            "replay",
            "conflict",
            "ok",
            "ok",
            "not_found",
            "not_found",
            "replay",
            "replay"
        ]
    );
    assert_eq!(
        fields,
        [
            "door",
            "duration_ms",
            "level",
            "message",
            "operation",
            "outcome",
            "product",
            "timestamp"
        ]
    );
    for private in [
        "account-vector",
        "account-other",
        "november",
        "second",
        "pre-migration",
    ] {
        assert!(!written.contains(private), "{private}");
    }
    test.finish().await;
}

#[tokio::test]
async fn a_correction_above_the_reservation_reports_its_excess_once_as_a_settlement_does() {
    let Some(test) = TestService::new(None, None).await else {
        return;
    };
    let fixture = fixtures();
    let identity = Identity {
        principal: Principal::Account("account-vector".to_owned()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Web,
    };
    let outcome = test
        .service
        .ledger
        .admit(
            Admission {
                attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                identity,
                caller_id: CallerId::new("abcdefghijklmnopqrstuv".to_owned()).unwrap(),
                label: "other".to_owned(),
                requested: ModelClass::Small,
                expected_route: test
                    .service
                    .policy
                    .tiers
                    .route(Tier::Free, ModelClass::Small)
                    .unwrap(),
                reservation: Reservation::Text(TextBudget {
                    input_tokens: 10,
                    max_tokens: 100,
                    min_tokens: None,
                    cache: false,
                }),
            },
            1800000000000,
        )
        .await
        .unwrap();
    let call = match outcome {
        AdmissionOutcome::Admitted(call) => call,
        AdmissionOutcome::Existing(_) => panic!("new call required"),
    };
    test.service
        .ledger
        .dispatch(call.id, 1800000000000)
        .await
        .unwrap();
    test.service
        .ledger
        .settle(
            call.id,
            Settlement {
                charge: Charge::Assumed,
                stop: None,
                code: Some(StaticCode::ProviderFailed),
                provider_request_id: None,
            },
            1800000001000,
        )
        .await
        .unwrap();
    let logs = Captured::new(Keep::ServiceLines);
    let capturing = logs.start();
    for charged in ["0.0005", "0.000575", "0.001", "0.001"] {
        let mut body = fixture["internalRequests"]["correct"].clone();
        body["charged"] = json!(charged);
        assert_eq!(
            test.internal(
                "POST",
                &format!("/internal/v1/calls/{}/correct", call.id),
                Some(&body),
                false
            )
            .await
            .0,
            200
        );
    }
    drop(capturing);
    let reported = logs
        .text()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["level"] == "ERROR")
        .map(|line| (line["operation"].clone(), line["code"].clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        reported,
        [(json!("ledger.correct"), json!("reservation_excess"))]
    );
    test.finish().await;
}

#[tokio::test]
async fn internal_metadata_and_thousand_row_cursors_match_complete_http_contract() {
    let Some(test) = TestService::new(None, None).await else {
        return;
    };
    let fixture = fixtures();
    sqlx::query("INSERT INTO ai_budgets(id,budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos,spent,held) VALUES(1,'account','account_month','account','account-vector',1798761600000,1801440000000,500000000,10000000,20000000),(2,'grant','grant','account','account-vector',1800000000000,1802592000000,7000000000,100000000,200000000),(3,'free_month:4:free:1798761600000','free_month',NULL,NULL,1798761600000,1801440000000,100000000000,50000000000,1000000000),(4,'background_month:10:background:1798761600000','background_month',NULL,NULL,1798761600000,1801440000000,30000000000,1500000000,250000000),(5,'background_day:10:background:1799971200000','background_day',NULL,NULL,1799971200000,1800057600000,3000000000,500000000,250000000)").execute(&test.pool).await.unwrap();
    sqlx::query("INSERT INTO ai_grants(id,reference,account_id,source,plan,period_start,period_end,budget_id) VALUES(2,'period-vector','account-vector','subscription','one',1800000000000,1802592000000,2)").execute(&test.pool).await.unwrap();
    sqlx::query("INSERT INTO ai_bindings(installation_id,account_id,bound_at) VALUES('installation-vector','account-vector',1800000000000)").execute(&test.pool).await.unwrap();
    sqlx::query("INSERT INTO ai_calls(id,principal_kind,principal_id,caller_id,capability,tier,requested,provider,model,served,price_version,label,client,state,reservation,applied,held,charged,max_tokens,input_tokens,output_tokens,cache_write_tokens,cache_write_1h_tokens,cache_read_tokens,provider_request_id,stop,month_start,instance,created_at,ended_at) SELECT id,'account','account-vector',CASE WHEN id=41 THEN 'abcdefghijklmnopqrstuv' ELSE lpad(id::text,22,'0') END,'text','free','small','anthropic','claude-haiku-4-5','small','2026-11-15','other','web','settled',2000000,232500,0,232500,100,10,20,30,40,50,'req_vector','completed',1798761600000,'fixture',1800000000000,1800000001000 FROM generate_series(1,1001) id").execute(&test.pool).await.unwrap();
    sqlx::query("INSERT INTO ai_spend_events(provider,at,delta) VALUES('anthropic',1800000000000,20000000001)").execute(&test.pool).await.unwrap();
    assert_eq!(
        test.internal("GET", "/internal/v1/calls/41", None, false)
            .await,
        (200, fixture["internalCalls"]["settled"].clone())
    );
    let mut shared = fixture["shared"].clone();
    shared["backgroundHour"] = json!({ "spent":"0","held":"0","limit":"1" } );
    assert_eq!(
        test.internal("GET", "/internal/v1/budgets", None, false)
            .await,
        (200, shared)
    );
    let expected_calls = (2..=1001)
        .rev()
        .map(|id| {
            let mut value = fixture["internalCalls"]["settled"].clone();
            value["id"] = json!(id);
            if id != 41 {
                value["callId"] = json!(format!("{id:022}"));
            }
            value
        })
        .collect::<Vec<_>>();
    let page = json!({ "calls":expected_calls,"nextBeforeId":2 } );
    assert_eq!(
        test.internal(
            "GET",
            "/internal/v1/calls?state=settled&since=1800000001000",
            None,
            false
        )
        .await,
        (200, page.clone())
    );
    let mut principal = fixture["internalPrincipal"].clone();
    principal["calls"] = page["calls"].clone();
    principal["nextBeforeId"] = json!(2);
    assert_eq!(
        test.internal(
            "GET",
            "/internal/v1/principals/account/account-vector",
            None,
            false
        )
        .await,
        (200, principal.clone())
    );
    let mut last = fixture["internalCalls"]["settled"].clone();
    last["id"] = json!(1);
    last["callId"] = json!("0000000000000000000001");
    assert_eq!(
        test.internal("GET", "/internal/v1/calls?before=2", None, false)
            .await,
        (200, json!({ "calls":[last.clone()],"nextBeforeId":null } ))
    );
    principal["calls"] = json!([last]);
    principal["nextBeforeId"] = Value::Null;
    assert_eq!(
        test.internal(
            "GET",
            "/internal/v1/principals/account/account-vector?before=2",
            None,
            false
        )
        .await,
        (200, principal)
    );
    assert_eq!(
        test.internal("GET", "/internal/v1/calls?before=1", None, false)
            .await,
        (200, fixture["internalPages"]["empty"].clone())
    );
    for endpoint in [
        "/internal/v1/calls",
        "/internal/v1/principals/account/account-vector",
    ] {
        for cursor in ["0", "-1", "not-a-number"] {
            assert_eq!(
                test.internal("GET", &format!("{endpoint}?before={cursor}"), None, false)
                    .await,
                (400, json!({ "code":"invalid_request","allowance":null } ))
            );
        }
    }
    test.finish().await;
}

fn provider_stream(mode: &str) -> String {
    let mut stream = String::new();
    let mut event = |name: &str, data: Value| {
        stream.push_str(&format!("event: {name}\ndata: {data}\n\n"));
    };
    event(
        "message_start",
        json!({ "type":"message_start","message":{ "id":"msg_wire","role":"assistant","content":[],"usage":{ "input_tokens":10,"output_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0 } } } ),
    );
    if mode == "tool_calls" {
        event(
            "content_block_start",
            json!({ "type":"content_block_start","index":0,"content_block":{ "type":"tool_use","id":"tool-1","name":"read","input":{ } } } ),
        );
        event(
            "content_block_delta",
            json!({ "type":"content_block_delta","index":0,"delta":{ "type":"input_json_delta","partial_json":"{}" } } ),
        );
    } else {
        event(
            "content_block_start",
            json!({ "type":"content_block_start","index":0,"content_block":{ "type":"text","text":"" } } ),
        );
        event(
            "content_block_delta",
            json!({ "type":"content_block_delta","index":0,"delta":{ "type":"text_delta","text":"Hello" } } ),
        );
    }
    if mode == "provider_failed" {
        return stream;
    }
    event(
        "content_block_stop",
        json!({ "type":"content_block_stop","index":0 } ),
    );
    let stop = match mode {
        "tool_calls" => "tool_use",
        "truncated" => "max_tokens",
        "declined" => "refusal",
        _ => "end_turn",
    };
    event(
        "message_delta",
        json!({ "type":"message_delta","delta":{ "stop_reason":stop } ,"usage":{ "output_tokens":1 } } ),
    );
    event("message_stop", json!({ "type":"message_stop" } ));
    stream
}

fn text_events(bytes: &[u8]) -> Vec<Value> {
    let text = std::str::from_utf8(bytes).unwrap();
    let mut result = Vec::new();
    for block in text.split("\n\n") {
        let name = block.lines().find_map(|line| line.strip_prefix("event: "));
        let data = block.lines().find_map(|line| line.strip_prefix("data: "));
        if let (Some(name), Some(data)) = (name, data) {
            let id = block
                .lines()
                .find_map(|line| line.strip_prefix("id: "))
                .unwrap()
                .parse::<usize>()
                .unwrap();
            assert_eq!(id, result.len() + 1);
            result
                .push(json!({ "event":name,"data":serde_json::from_str::<Value>(data).unwrap() } ));
        }
    }
    result
}

fn normalize_carry(event: &mut Value) {
    if let Some(carry) = event["data"]["message"]["carry"].as_str() {
        let bytes = URL_SAFE_NO_PAD
            .decode(carry.strip_prefix("wm-carry.v1.").unwrap())
            .unwrap();
        assert!(bytes.len() > 40);
        event["data"]["message"]["carry"] = json!("wm-carry.v1.<opaque>");
    }
}

#[tokio::test]
async fn complete_text_streams_match_every_stop_and_provider_failure_fixture() {
    let scenario = async {
        let mode = Arc::new(Mutex::new("completed".to_owned()));
        let provider = Router::new()
            .route(
                "/v1/messages/count_tokens",
                post(|| async { Json(json!({ "input_tokens":10 } )) }),
            )
            .route(
                "/v1/messages",
                post({
                    let mode = mode.clone();
                    move || {
                        let mode = mode.lock().unwrap().clone();
                        async move {
                            match mode.as_str() {
                                "provider_rejected" => (
                                    StatusCode::BAD_REQUEST,
                                    Json(json!({ "error":{ "type":"invalid_request_error" } } )),
                                )
                                    .into_response(),
                                "provider_unavailable" => (
                                    StatusCode::SERVICE_UNAVAILABLE,
                                    Json(json!({ "error":{ "type":"overloaded_error" } } )),
                                )
                                    .into_response(),
                                _ => (
                                    [(header::CONTENT_TYPE, "text/event-stream")],
                                    provider_stream(&mode),
                                )
                                    .into_response(),
                            }
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let provider_task = tokio::spawn(async move {
            axum::serve(listener, provider).await.unwrap();
        });
        let Some(test) = TestService::new(Some(&format!("http://{address}")), None).await else {
            provider_task.abort();
            return;
        };
        let fixture = fixtures();
        for mode_name in [
            "completed",
            "tool_calls",
            "truncated",
            "declined",
            "provider_rejected",
            "provider_unavailable",
            "provider_failed",
            "null_charged",
        ] {
            *mode.lock().unwrap() = mode_name.to_owned();
            if mode_name == "null_charged" {
                sqlx::query("CREATE FUNCTION reject_wire_settlement() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RAISE EXCEPTION ''fixture settlement failure''; END'").execute(&test.pool).await.unwrap();
                sqlx::query("CREATE TRIGGER reject_wire_settlement BEFORE UPDATE ON ai_calls FOR EACH ROW WHEN (NEW.state = 'settled') EXECUTE FUNCTION reject_wire_settlement()").execute(&test.pool).await.unwrap();
            }
            let body = json!({ "model":"small","tools":[{ "name":"read","description":"Read the current item.","input":{ "type":"object","properties":{ } } } ],"messages":[{ "role":"user","parts":[{ "text":"Hello" } ] } ],"output":{ "maxTokens":100 } ,"cache":false } );
            let request = Request::put("/v1/calls/abcdefghijklmnopqrstuv/text")
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", signed_pass(mode_name, "one", true)),
                )
                .body(Body::from(body.to_string()))
                .unwrap();
            let response = public_router(test.service.clone())
                .oneshot(request)
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "no-store, no-transform"
            );
            let mut actual = text_events(&to_bytes(response.into_body(), 65536).await.unwrap());
            for event in &mut actual {
                normalize_carry(event);
            }
            let mut expected = vec![fixture["textEvents"][0].clone()];
            if mode_name == "tool_calls" {
                expected.push(fixture["textEvents"][2].clone());
            } else if !["provider_rejected", "provider_unavailable"].contains(&mode_name) {
                expected.push(fixture["textEvents"][1].clone());
            }
            expected.push(fixture["textTerminals"][mode_name].clone());
            assert_eq!(actual, expected, "{mode_name}");
            if mode_name == "null_charged" {
                sqlx::query("DROP TRIGGER reject_wire_settlement ON ai_calls")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                sqlx::query("DROP FUNCTION reject_wire_settlement()")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        if test.service.active.lock().unwrap().is_empty() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                })
                .await
                .unwrap();
            }
        }
        test.finish().await;
        provider_task.abort();
    };
    tokio::time::timeout(Duration::from_secs(90), scenario)
        .await
        .unwrap();
}

fn live_admission(identity: &Identity, caller: &str) -> Admission {
    Admission {
        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
        expected_route: ModelRoute {
            provider: Provider::OpenAi,
            model: "gpt-live-transcribe".to_owned(),
            served: ModelClass::Small,
        },
        identity: identity.clone(),
        caller_id: CallerId::new(caller.to_owned()).unwrap(),
        label: "talk".to_owned(),
        requested: ModelClass::Small,
        reservation: Reservation::Transcription,
    }
}

fn admitted(outcome: AdmissionOutcome) -> Call {
    match outcome {
        AdmissionOutcome::Admitted(call) => call,
        AdmissionOutcome::Existing(_) => panic!("a fresh callId attached to a call"),
    }
}

fn unconsumed() -> Settlement {
    Settlement {
        charge: Charge::Unconsumed,
        stop: None,
        code: Some(StaticCode::ProviderUnavailable),
        provider_request_id: None,
    }
}

async fn open_live(address: std::net::SocketAddr, caller: &str, pass: &str) -> LiveSocket {
    let mut request = format!("ws://{address}/v1/calls/{caller}/transcription")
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
    let (socket, response) = tokio_tungstenite::connect_async(request).await.unwrap();
    assert_eq!(
        response.headers()[header::SEC_WEBSOCKET_PROTOCOL],
        "wm-live.v1"
    );
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "no-store, no-transform"
    );
    socket
}

type LiveSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn next_live_message(socket: &mut LiveSocket) -> Value {
    serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn every_live_first_refusal_matches_its_uncharged_websocket_fixture() {
    let scenario = async {
        let Some(test) = TestService::new(None, None).await else {
            return;
        };
        let fixture = fixtures();
        let now = 1800000000000;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = public_router(test.service.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let codes = [
            "invalid_request",
            "conflict",
            "rate_limited",
            "busy",
            "concurrency_exhausted",
            "subject_exhausted",
            "funding_required",
            "provider_unavailable",
            "paused",
            "accounting_unavailable",
        ];
        assert_eq!(
            fixture["liveFirstFailures"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<HashSet<_>>(),
            HashSet::from(codes)
        );
        let ledger = &test.service.ledger;
        for code in codes {
            let owner = !matches!(code, "funding_required" | "accounting_unavailable");
            let identity = Identity {
                principal: Principal::Account(code.to_owned()),
                plan: Plan::One,
                owner_grant: owner,
                installation: None,
                client: Client::Web,
            };
            let mut caller = "abcdefghijklmnopqrstuv";
            let mut held_sessions = None;
            match code {
                "invalid_request" => caller = "short",
                "conflict" => {
                    ledger.prepare(&identity, now).await.unwrap();
                    let earlier = admitted(
                        ledger
                            .admit(
                                Admission {
                                    attempt: Attempt::new(
                                        uuid::Uuid::new_v4().simple().to_string(),
                                    ),
                                    expected_route: ModelRoute {
                                        provider: Provider::Anthropic,
                                        model: "claude-haiku-4-5".to_owned(),
                                        served: ModelClass::Small,
                                    },
                                    identity: identity.clone(),
                                    caller_id: CallerId::new(caller.to_owned()).unwrap(),
                                    label: "coach".to_owned(),
                                    requested: ModelClass::Small,
                                    reservation: Reservation::Text(TextBudget {
                                        input_tokens: 10,
                                        max_tokens: 100,
                                        min_tokens: None,
                                        cache: false,
                                    }),
                                },
                                now,
                            )
                            .await
                            .unwrap(),
                    );
                    ledger.dispatch(earlier.id, now).await.unwrap();
                    ledger.settle(earlier.id, unconsumed(), now).await.unwrap();
                }
                "rate_limited" => {
                    for _ in 0..60 {
                        assert!(test.service.rates.allow(
                            format!("account:{code}"),
                            Window::CallStart,
                            60
                        ));
                    }
                }
                "busy" => {
                    held_sessions = Some(
                        test.service
                            .sessions
                            .clone()
                            .try_acquire_many_owned(64)
                            .unwrap(),
                    );
                }
                "concurrency_exhausted" => {
                    ledger.prepare(&identity, now).await.unwrap();
                    for held in ["the_first_held_session", "the_second_held_sessio"] {
                        admitted(
                            ledger
                                .admit(live_admission(&identity, held), now)
                                .await
                                .unwrap(),
                        );
                    }
                }
                "subject_exhausted" => {
                    ledger.prepare(&identity, now).await.unwrap();
                    sqlx::query("UPDATE ai_budgets SET spent=limit_nanos WHERE id=(SELECT budget_id FROM ai_grants WHERE account_id=$1)")
                        .bind(code)
                        .execute(&test.pool)
                        .await
                        .unwrap();
                }
                "paused" => {
                    sqlx::query("INSERT INTO ai_spend_events(provider,at,delta) VALUES('openai',$1,20000000001)")
                        .bind(now)
                        .execute(&test.pool)
                        .await
                        .unwrap();
                }
                "accounting_unavailable" => {
                    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&test.pool).await.unwrap();
                    assert!(!ledger.lock_alive().await);
                }
                _ => {}
            }
            let mut socket = open_live(address, caller, &signed_pass(code, "one", owner)).await;
            assert_eq!(
                next_live_message(&mut socket).await,
                fixture["liveFirstFailures"][code],
                "{code}"
            );
            drop(held_sessions);
        }
        server.abort();
        test.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(60), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_call_id_refused_before_admission_opens_a_session_once_the_refusal_clears() {
    let scenario = async {
        let provider = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider_address = provider.local_addr().unwrap();
        let provider_task = tokio::spawn(async move {
            let (socket, _) = provider.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            while let Some(Ok(message)) = socket.next().await {
                if message.is_close() {
                    break;
                }
                let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                if value["type"] == "session.update" {
                    socket
                        .send(SocketMessage::Text(
                            json!({"type":"session.updated","session":value["session"]})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .unwrap();
                }
            }
        });
        let Some(test) = TestService::new(
            None,
            Some(&format!(
                "ws://{provider_address}/v1/realtime?intent=transcription"
            )),
        )
        .await
        else {
            provider_task.abort();
            return;
        };
        let fixture = fixtures();
        let now = 1800000000000;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = public_router(test.service.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let identity = Identity {
            principal: Principal::Account("bridging".to_owned()),
            plan: Plan::One,
            owner_grant: true,
            installation: None,
            client: Client::Web,
        };
        let pass = signed_pass("bridging", "one", true);
        let ledger = &test.service.ledger;
        ledger.prepare(&identity, now).await.unwrap();
        let mut held = Vec::new();
        for caller in ["the_first_held_session", "the_second_held_sessio"] {
            held.push(admitted(
                ledger
                    .admit(live_admission(&identity, caller), now)
                    .await
                    .unwrap(),
            ));
        }
        let mut refused = open_live(address, "the_bridging_session_0", &pass).await;
        assert_eq!(
            next_live_message(&mut refused).await,
            fixture["liveFirstFailures"]["concurrency_exhausted"]
        );
        ledger.dispatch(held[0].id, now).await.unwrap();
        ledger.settle(held[0].id, unconsumed(), now).await.unwrap();
        let mut admitted_again = open_live(address, "the_bridging_session_0", &pass).await;
        assert_eq!(
            next_live_message(&mut admitted_again).await,
            json!({"type":"started","callId":"the_bridging_session_0","remainingSeconds":24645})
        );
        admitted_again
            .send(SocketMessage::Text(
                fixture["liveFrames"][2].to_string().into(),
            ))
            .await
            .unwrap();
        let mut allowance = fixture["allowances"]["one_owner"].clone();
        allowance["reserved"] = json!("0.017");
        allowance["remaining"] = json!("6.983");
        assert_eq!(
            next_live_message(&mut admitted_again).await,
            json!({"type":"ended","stop":"completed","code":null,"text":"","seconds":0,"charged":"0","allowance":allowance})
        );
        server.abort();
        provider_task.abort();
        test.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(45), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_provider_session_that_does_not_open_ends_the_admitted_call_unconsumed_and_spends_its_call_id()
 {
    let scenario = async {
        let refusing = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let refusing_address = refusing.local_addr().unwrap();
        let refusing_task = tokio::spawn(async move {
            loop {
                let (socket, _) = refusing.accept().await.unwrap();
                drop(socket);
            }
        });
        let Some(test) = TestService::new(
            None,
            Some(&format!(
                "ws://{refusing_address}/v1/realtime?intent=transcription"
            )),
        )
        .await
        else {
            refusing_task.abort();
            return;
        };
        let fixture = fixtures();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = public_router(test.service.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let pass = signed_pass("unopened", "one", true);
        let mut socket = open_live(address, "abcdefghijklmnopqrstuv", &pass).await;
        assert_eq!(
            next_live_message(&mut socket).await,
            fixture["liveTerminals"]["provider_unavailable"]
        );
        let call = test
            .service
            .ledger
            .lookup(
                &Principal::Account("unopened".to_owned()),
                &CallerId::new("abcdefghijklmnopqrstuv".to_owned()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (call.state, call.charged, call.code),
            (
                CallState::Unconsumed,
                Some(NanoUsd::ZERO),
                Some(StaticCode::ProviderUnavailable)
            )
        );
        let mut again = open_live(address, "abcdefghijklmnopqrstuv", &pass).await;
        assert_eq!(
            next_live_message(&mut again).await,
            fixture["liveFirstFailures"]["conflict"]
        );
        server.abort();
        refusing_task.abort();
        test.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(45), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_admitted_call_that_is_not_dispatched_ends_unconsumed_and_spends_its_call_id() {
    let scenario = async {
        let fixture = fixtures();
        for code in ["accounting_unavailable", "busy"] {
            let Some(test) = TestService::new(
                None,
                Some("ws://127.0.0.1:9/v1/realtime?intent=transcription"),
            )
            .await
            else {
                return;
            };
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let router = public_router(test.service.clone());
            let server = tokio::spawn(async move {
                axum::serve(listener, router).await.unwrap();
            });
            let pass = signed_pass(code, "one", true);
            let first = if code == "accounting_unavailable" {
                sqlx::query("CREATE FUNCTION refuse_dispatch() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.state='dispatched' THEN RAISE EXCEPTION 'refused'; END IF; RETURN NEW; END $$")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                sqlx::query("CREATE TRIGGER refuse_dispatch BEFORE UPDATE ON ai_calls FOR EACH ROW EXECUTE FUNCTION refuse_dispatch()")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                next_live_message(&mut open_live(address, "abcdefghijklmnopqrstuv", &pass).await)
                    .await
            } else {
                sqlx::query("CREATE TABLE admission_released (released boolean)")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                sqlx::query("CREATE FUNCTION hold_admission() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN WHILE NOT EXISTS(SELECT 1 FROM admission_released) LOOP PERFORM pg_sleep(0.01); END LOOP; RETURN NEW; END $$")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                sqlx::query("CREATE TRIGGER hold_admission BEFORE INSERT ON ai_calls FOR EACH ROW EXECUTE FUNCTION hold_admission()")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                let opening = tokio::spawn({
                    let pass = pass.clone();
                    async move {
                        next_live_message(
                            &mut open_live(address, "abcdefghijklmnopqrstuv", &pass).await,
                        )
                        .await
                    }
                });
                while sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event='PgSleep'")
                    .fetch_one(&test.pool)
                    .await
                    .unwrap()
                    == 0
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                test.service.drain.cancel();
                sqlx::query("INSERT INTO admission_released VALUES (true)")
                    .execute(&test.pool)
                    .await
                    .unwrap();
                opening.await.unwrap()
            };
            assert_eq!(first, fixture["liveDispatchFailures"][code], "{code}");
            let call = test
                .service
                .ledger
                .lookup(
                    &Principal::Account(code.to_owned()),
                    &CallerId::new("abcdefghijklmnopqrstuv".to_owned()).unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (call.state, call.charged, call.code.map(StaticCode::as_str)),
                (CallState::Unconsumed, Some(NanoUsd::ZERO), Some(code)),
                "{code}"
            );
            let mut again = open_live(address, "abcdefghijklmnopqrstuv", &pass).await;
            assert_eq!(
                next_live_message(&mut again).await,
                fixture["liveFirstFailures"]["conflict"],
                "{code}"
            );
            server.abort();
            test.finish().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn live_context_commit_end_disconnect_and_restart_match_complete_contract() {
    let scenario = async {
        let provider = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider_address = provider.local_addr().unwrap();
        let provider_task = tokio::spawn(async move {
            loop {
                let (socket, _) = provider.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
                    while let Some(Ok(message)) = socket.next().await {
                        if message.is_close() {
                            break;
                        }
                        if !message.is_text() {
                            continue;
                        }
                        let value: Value =
                            serde_json::from_str(message.to_text().unwrap()).unwrap();
                        let events = match value["type"].as_str().unwrap() {
                            "session.update" => vec![
                                json!({ "type":"session.updated","session":value["session"] } ),
                            ],
                            "input_audio_buffer.commit" => vec![
                                json!({ "type":"input_audio_buffer.committed","item_id":"item-1","previous_item_id":null } ),
                                json!({ "type":"conversation.item.input_audio_transcription.delta","item_id":"item-1","delta":"Hello" } ),
                                json!({ "type":"conversation.item.input_audio_transcription.completed","item_id":"item-1","transcript":"Hello" } ),
                            ],
                            _ => vec![],
                        };
                        for event in events {
                            if socket
                                .send(SocketMessage::Text(event.to_string().into()))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                });
            }
        });
        let Some(test) = TestService::new(
            None,
            Some(&format!(
                "ws://{provider_address}/v1/realtime?intent=transcription"
            )),
        )
        .await
        else {
            provider_task.abort();
            return;
        };
        let fixture = fixtures();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = public_router(test.service.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        for mode in ["completed", "went_away", "restarting"] {
            let authorization = format!(
                "Bearer {}",
                signed_pass(&format!("live-{mode}"), "one", true)
            );
            let mut request =
                format!("ws://{address}/v1/calls/abcdefghijklmnopqrstuv/transcription")
                    .into_client_request()
                    .unwrap();
            request
                .headers_mut()
                .insert(header::AUTHORIZATION, authorization.parse().unwrap());
            request.headers_mut().insert(
                header::SEC_WEBSOCKET_PROTOCOL,
                "wm-live.v1".parse().unwrap(),
            );
            let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
            let message = socket.next().await.unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap(),
                fixture["liveEvents"][0]
            );
            socket
                .send(SocketMessage::Text(
                    fixture["liveFrames"][0].to_string().into(),
                ))
                .await
                .unwrap();
            socket
                .send(SocketMessage::Binary(vec![0; 48000].into()))
                .await
                .unwrap();
            socket
                .send(SocketMessage::Text(
                    fixture["liveFrames"][1].to_string().into(),
                ))
                .await
                .unwrap();
            for expected in [&fixture["liveEvents"][1], &fixture["liveEvents"][2]] {
                let message = socket.next().await.unwrap().unwrap();
                assert_eq!(
                    &serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap(),
                    expected
                );
            }
            if mode == "completed" {
                socket
                    .send(SocketMessage::Text(
                        fixture["liveFrames"][2].to_string().into(),
                    ))
                    .await
                    .unwrap();
            } else if mode == "went_away" {
                socket.close(None).await.unwrap();
            } else {
                test.service.drain.cancel();
            }
            if mode != "went_away" {
                let message = socket.next().await.unwrap().unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap(),
                    fixture["liveTerminals"][mode]
                );
            }
            let response = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let request = Request::get("/v1/calls/abcdefghijklmnopqrstuv/result")
                        .header(header::AUTHORIZATION, &authorization)
                        .body(Body::empty())
                        .unwrap();
                    let response = public_router(test.service.clone())
                        .oneshot(request)
                        .await
                        .unwrap();
                    if response.status() == StatusCode::OK {
                        break response;
                    }
                    assert_eq!(response.status(), StatusCode::CONFLICT);
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(
                    &to_bytes(response.into_body(), 65536).await.unwrap()
                )
                .unwrap(),
                fixture["liveTerminals"][mode]
            );
        }
        server.abort();
        provider_task.abort();
        test.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(45), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_result_read_after_settlement_waits_for_the_last_message_and_is_never_gone() {
    let scenario = async {
        let Some(test) = TestService::new(None, None).await else {
            return;
        };
        let fixture = fixtures();
        let now = 1800000000000;
        let authorization = format!("Bearer {}", signed_pass("settling", "one", true));
        let identity = Identity {
            principal: Principal::Account("settling".to_owned()),
            plan: Plan::One,
            owner_grant: true,
            installation: None,
            client: Client::Web,
        };
        let ledger = &test.service.ledger;
        let results = &test.service.results;
        let read = |caller: &str| {
            public_router(test.service.clone()).oneshot(
                Request::get(format!("/v1/calls/{caller}/result"))
                    .header(header::AUTHORIZATION, &authorization)
                    .body(Body::empty())
                    .unwrap(),
            )
        };
        ledger.prepare(&identity, now).await.unwrap();

        let live = match ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    identity: identity.clone(),
                    caller_id: CallerId::new("a_settled_live_session".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    reservation: Reservation::Transcription,
                },
                now,
            )
            .await
            .unwrap()
        {
            AdmissionOutcome::Admitted(call) => call,
            AdmissionOutcome::Existing(_) => panic!("a fresh callId attached to a call"),
        };
        ledger.dispatch(live.id, now).await.unwrap();
        let session = results.create(
            live.id.to_string(),
            ai_server::principal_key(&live.principal),
            true,
        );
        let session_producer = session.producer();
        ledger
            .settle(
                live.id,
                Settlement {
                    charge: Charge::Audio {
                        bytes: 48000,
                        seconds: 1,
                        turns: 1,
                    },
                    stop: Some(Stop::Completed),
                    code: None,
                    provider_request_id: None,
                },
                now,
            )
            .await
            .unwrap();
        let settling = read("a_settled_live_session").await.unwrap();
        assert_eq!(
            (
                settling.status(),
                serde_json::from_slice::<Value>(
                    &to_bytes(settling.into_body(), 65536).await.unwrap()
                )
                .unwrap()
            ),
            (
                StatusCode::CONFLICT,
                json!({"code":"conflict","allowance":fixture["liveTerminals"]["completed"]["allowance"]})
            )
        );
        results.push(
            &session,
            "ended",
            fixture["liveTerminals"]["completed"].clone(),
            true,
        );
        let stored = read("a_settled_live_session").await.unwrap();
        assert_eq!(
            (
                stored.status(),
                serde_json::from_slice::<Value>(
                    &to_bytes(stored.into_body(), 65536).await.unwrap()
                )
                .unwrap()
            ),
            (
                StatusCode::OK,
                fixture["liveTerminals"]["completed"].clone()
            )
        );
        drop(session_producer);

        let text = match ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    expected_route: ModelRoute {
                        provider: Provider::Anthropic,
                        model: "claude-haiku-4-5".to_owned(),
                        served: ModelClass::Small,
                    },
                    identity: identity.clone(),
                    caller_id: CallerId::new("a_settled_text_call_00".to_owned()).unwrap(),
                    label: "coach".to_owned(),
                    requested: ModelClass::Small,
                    reservation: Reservation::Text(TextBudget {
                        input_tokens: 10,
                        max_tokens: 100,
                        min_tokens: None,
                        cache: false,
                    }),
                },
                now,
            )
            .await
            .unwrap()
        {
            AdmissionOutcome::Admitted(call) => call,
            AdmissionOutcome::Existing(_) => panic!("a fresh callId attached to a call"),
        };
        ledger.dispatch(text.id, now).await.unwrap();
        let answer = results.create(
            text.id.to_string(),
            ai_server::principal_key(&text.principal),
            false,
        );
        let answer_producer = answer.producer();
        results.push(
            &answer,
            "started",
            fixture["textEvents"][0]["data"].clone(),
            false,
        );
        ledger
            .settle(
                text.id,
                Settlement {
                    charge: Charge::Usage(TokenUsage {
                        input: 10,
                        output: 1,
                        cache_write: 0,
                        cache_write_1h: 0,
                        cache_read: 0,
                    }),
                    stop: Some(Stop::Completed),
                    code: None,
                    provider_request_id: None,
                },
                now,
            )
            .await
            .unwrap();
        let streaming = read("a_settled_text_call_00").await.unwrap();
        assert_eq!(streaming.status(), StatusCode::OK);
        results.push(
            &answer,
            "ended",
            fixture["textTerminals"]["completed"]["data"].clone(),
            true,
        );
        assert_eq!(
            text_events(&to_bytes(streaming.into_body(), 65536).await.unwrap()),
            vec![
                fixture["textEvents"][0].clone(),
                fixture["textTerminals"]["completed"].clone()
            ]
        );
        drop(answer_producer);
        test.finish().await;
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}

#[tokio::test]
async fn rejected_count_is_a_complete_prestream_http_refusal_without_a_call() {
    let scenario = async {
        let status = Arc::new(Mutex::new(StatusCode::BAD_REQUEST));
        let provider = Router::new().route(
            "/v1/messages/count_tokens",
            post({
                let status = status.clone();
                move || {
                    let status = *status.lock().unwrap();
                    async move {
                        (
                            status,
                            Json(json!({ "error":{ "type":"invalid_request_error" } } )),
                        )
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            axum::serve(listener, provider).await.unwrap();
        });
        let Some(test) = TestService::new(Some(&format!("http://{address}")), None).await else {
            task.abort();
            return;
        };
        let fixture = fixtures();
        for (code, http_status) in [
            ("provider_rejected", StatusCode::BAD_REQUEST),
            ("provider_unavailable", StatusCode::UNAUTHORIZED),
        ] {
            *status.lock().unwrap() = http_status;
            let request = Request::put("/v1/calls/abcdefghijklmnopqrstuv/text")
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", signed_pass(code, "one", true)),
                )
                .body(Body::from(
                    json!({ "model":"small","messages":[{ "role":"user","parts":[{ "text":"Hello" } ] } ],"output":{ "maxTokens":100 } ,"cache":false } )
                    .to_string(),
                ))
                .unwrap();
            let response = public_router(test.service.clone())
                .oneshot(request)
                .await
                .unwrap();
            assert_eq!(
                response.status().as_u16(),
                fixture["prestreamRefusals"][code]["status"]
                    .as_u64()
                    .unwrap() as u16
            );
            assert_eq!(
                serde_json::from_slice::<Value>(
                    &to_bytes(response.into_body(), 65536).await.unwrap()
                )
                .unwrap(),
                fixture["prestreamRefusals"][code]["body"]
            );
            assert!(
                test.service
                    .ledger
                    .lookup(
                        &Principal::Account(code.to_owned()),
                        &CallerId::new("abcdefghijklmnopqrstuv".to_owned()).unwrap()
                    )
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        test.finish().await;
        task.abort();
    };
    tokio::time::timeout(Duration::from_secs(30), scenario)
        .await
        .unwrap();
}
