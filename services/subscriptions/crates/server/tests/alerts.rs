// End-to-end verification of every service-side alert signal and operator CLI command
// (RUNBOOK.md §3, §4, §7), running against Postgres with captured Sentry envelopes and logs.

use std::collections::HashMap;
use std::env;
use std::io;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app_store::server_api::{
    ApiFailure, ApiFuture, AppStoreApi, NotificationHistoryPage, NotificationHistoryRequest,
    SignedStatus, TestNotificationStatus, TestNotificationToken, TransactionHistoryPage,
};
use app_store::verification::SignedDataVerifier;
use app_store_test_signer::TEST_ROOT;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::{Environment, EventKind, Store};
use futures_util::FutureExt;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use sentry::protocol::{
    EnvelopeItem, Event, MonitorCheckIn, MonitorCheckInStatus, MonitorIntervalUnit, MonitorSchedule,
};
use serde_json::{Value, json};
use server::internal::{self, BearerSecret};
use server::store_doors::{self, AppStoreDoor, REFUSAL_RATE_THRESHOLD, REFUSAL_RATE_WINDOW};
use server::sweep::{HOURLY_MONITOR_SLUG, HourlySweep, INBOX_BACKLOG_MAX_ROWS, InboxSweep};
use server::telemetry::{SERVICE_CRATES, json_lines};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::{Ledger, Notification};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::prelude::*;
use url::Url;
use uuid::Uuid;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
const ACCOUNT_A: &str = "6f9d0c2e-4b1a-4c8e-9f3d-2a7b5e1c0d84";
const ACCOUNT_B: &str = "9a1c3e5f-2b4d-4e8a-8c1f-7d3e9b5a1c20";
const INTERNAL_SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

async fn with_empty_database<T>(test: impl AsyncFnOnce(String) -> T) -> T {
    let maintenance = env::var("SUBSCRIPTIONS_TEST_DATABASE_URL").expect(
        "SUBSCRIPTIONS_TEST_DATABASE_URL names the database to create test databases beside",
    );
    let name = format!("subscriptions_test_{}", Uuid::new_v4().simple());
    let mut admin = PgConnection::connect(&maintenance).await.unwrap();
    admin
        .execute(AssertSqlSafe(format!("create database {name}")))
        .await
        .unwrap();
    let mut url = Url::parse(&maintenance).unwrap();
    url.set_path(&name);

    let outcome = AssertUnwindSafe(test(url.into())).catch_unwind().await;

    admin
        .execute(AssertSqlSafe(format!("drop database {name} with (force)")))
        .await
        .unwrap();
    match outcome {
        Ok(value) => value,
        Err(panic) => resume_unwind(panic),
    }
}

fn captured_sentry<T>(
    test: impl Future<Output = T>,
) -> (T, Vec<Event<'static>>, Vec<MonitorCheckIn>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut returned = None;
    let mut options = sentry::ClientOptions::new();
    options.environment = Some("test".into());
    let envelopes = sentry::test::with_captured_envelopes_options(
        || {
            returned = Some(runtime.block_on(test));
        },
        options,
    );
    let mut events = Vec::new();
    let mut check_ins = Vec::new();
    for envelope in envelopes {
        for item in envelope.items() {
            match item {
                EnvelopeItem::Event(event) => events.push(*event.clone()),
                EnvelopeItem::MonitorCheckIn(check_in) => check_ins.push(check_in.clone()),
                _ => {}
            }
        }
    }
    (returned.unwrap(), events, check_ins)
}

#[derive(Clone)]
struct CapturedLogs(Arc<Mutex<Vec<u8>>>);

impl io::Write for CapturedLogs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl CapturedLogs {
    fn start() -> (CapturedLogs, tracing::subscriber::DefaultGuard) {
        let captured = CapturedLogs(Arc::new(Mutex::new(Vec::new())));
        let writer = captured.clone();
        let own_lines =
            Targets::new().with_targets(SERVICE_CRATES.map(|name| (name, LevelFilter::TRACE)));
        let guard = tracing::subscriber::set_default(
            tracing_subscriber::registry()
                .with(own_lines)
                .with(json_lines(move || writer.clone())),
        );
        (captured, guard)
    }

    fn raw(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    fn lines(&self) -> Vec<Value> {
        self.raw()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    }
}

#[derive(Clone)]
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn at(millis: i64) -> Clock {
        Clock(Arc::new(AtomicI64::new(millis)))
    }

    fn advance(&self, delta: Duration) {
        self.0.fetch_add(delta.as_millis() as i64, Ordering::SeqCst);
    }

    fn reading(&self) -> impl Fn() -> SystemTime + Send + Sync + 'static {
        let clock = self.0.clone();
        move || UNIX_EPOCH + Duration::from_millis(clock.load(Ordering::SeqCst) as u64)
    }
}

fn signed(description: Value, at_ms: i64) -> String {
    let at = UNIX_EPOCH + Duration::from_millis(at_ms as u64);
    app_store_test_signer::sign(serde_json::from_value(description).unwrap(), at).unwrap()
}

fn signed_transaction(
    environment: Environment,
    original_transaction_id: &str,
    transaction_id: &str,
    account_id: &str,
    purchase_ms: i64,
    expires_ms: i64,
    signed_ms: i64,
) -> String {
    let env_name = match environment {
        Environment::Production => "Production",
        Environment::Sandbox => "Sandbox",
    };
    signed(
        json!({
            "transaction": {
                "environment": env_name,
                "bundleId": "works.windmill.app",
                "transactionId": transaction_id,
                "originalTransactionId": original_transaction_id,
                "webOrderLineItemId": format!("w-{transaction_id}"),
                "productId": "works.windmill.app.one.monthly",
                "subscriptionGroupIdentifier": "21000001",
                "type": "Auto-Renewable Subscription",
                "purchaseDate": purchase_ms,
                "originalPurchaseDate": purchase_ms,
                "expiresDate": expires_ms,
                "quantity": 1,
                "storefront": "USA",
                "storefrontId": "143441",
                "price": 12000,
                "currency": "USD",
                "appAccountToken": account_id,
                "inAppOwnershipType": "PURCHASED",
                "transactionReason": "PURCHASE",
                "signedDate": signed_ms
            }
        }),
        signed_ms,
    )
}

#[allow(clippy::too_many_arguments)]
fn signed_notification(
    environment: Environment,
    notification_uuid: &str,
    notification_type: &str,
    subtype: Option<&str>,
    original_transaction_id: &str,
    transaction_id: &str,
    account_id: &str,
    status: i32,
    auto_renew: i32,
    purchase_ms: i64,
    expires_ms: i64,
    signed_ms: i64,
) -> String {
    let env_name = match environment {
        Environment::Production => "Production",
        Environment::Sandbox => "Sandbox",
    };
    let mut notification = json!({
        "notificationType": notification_type,
        "notificationUUID": notification_uuid,
        "signedDate": signed_ms,
        "data": {
            "environment": env_name,
            "bundleId": "works.windmill.app",
            "status": status,
            "signedTransactionInfo": {
                "environment": env_name,
                "bundleId": "works.windmill.app",
                "transactionId": transaction_id,
                "originalTransactionId": original_transaction_id,
                "webOrderLineItemId": format!("w-{transaction_id}"),
                "productId": "works.windmill.app.one.monthly",
                "subscriptionGroupIdentifier": "21000001",
                "type": "Auto-Renewable Subscription",
                "purchaseDate": purchase_ms,
                "originalPurchaseDate": purchase_ms,
                "expiresDate": expires_ms,
                "quantity": 1,
                "storefront": "USA",
                "storefrontId": "143441",
                "price": 12000,
                "currency": "USD",
                "appAccountToken": account_id,
                "inAppOwnershipType": "PURCHASED",
                "transactionReason": "PURCHASE",
                "signedDate": signed_ms
            },
            "signedRenewalInfo": {
                "environment": env_name,
                "originalTransactionId": original_transaction_id,
                "productId": "works.windmill.app.one.monthly",
                "autoRenewProductId": "works.windmill.app.one.monthly",
                "autoRenewStatus": auto_renew,
                "isInBillingRetryPeriod": false,
                "renewalDate": expires_ms,
                "renewalPrice": 12000,
                "currency": "USD",
                "recentSubscriptionStartDate": purchase_ms,
                "appAccountToken": account_id,
                "signedDate": signed_ms
            }
        }
    });
    if let Some(subtype) = subtype {
        notification["subtype"] = json!(subtype);
    }
    signed(json!({ "notification": notification }), signed_ms)
}

#[allow(clippy::too_many_arguments)]
fn signed_status(
    environment: Environment,
    original_transaction_id: &str,
    transaction_id: &str,
    account_id: &str,
    status: i32,
    auto_renew: i32,
    purchase_ms: i64,
    expires_ms: i64,
    signed_ms: i64,
) -> SignedStatus {
    let env_name = match environment {
        Environment::Production => "Production",
        Environment::Sandbox => "Sandbox",
    };
    let description = json!({
        "statusResponse": {
            "environment": env_name,
            "bundleId": "works.windmill.app",
            "data": [{
                "subscriptionGroupIdentifier": "21000001",
                "lastTransactions": [{
                    "originalTransactionId": original_transaction_id,
                    "status": status,
                    "signedTransactionInfo": {
                        "environment": env_name,
                        "bundleId": "works.windmill.app",
                        "transactionId": transaction_id,
                        "originalTransactionId": original_transaction_id,
                        "webOrderLineItemId": format!("w-{transaction_id}"),
                        "productId": "works.windmill.app.one.monthly",
                        "subscriptionGroupIdentifier": "21000001",
                        "type": "Auto-Renewable Subscription",
                        "purchaseDate": purchase_ms,
                        "originalPurchaseDate": purchase_ms,
                        "expiresDate": expires_ms,
                        "quantity": 1,
                        "storefront": "USA",
                        "storefrontId": "143441",
                        "price": 12000,
                        "currency": "USD",
                        "appAccountToken": account_id,
                        "inAppOwnershipType": "PURCHASED",
                        "transactionReason": "PURCHASE",
                        "signedDate": signed_ms
                    },
                    "signedRenewalInfo": {
                        "environment": env_name,
                        "originalTransactionId": original_transaction_id,
                        "productId": "works.windmill.app.one.monthly",
                        "autoRenewProductId": "works.windmill.app.one.monthly",
                        "autoRenewStatus": auto_renew,
                        "isInBillingRetryPeriod": false,
                        "renewalDate": expires_ms,
                        "renewalPrice": 12000,
                        "currency": "USD",
                        "recentSubscriptionStartDate": purchase_ms,
                        "appAccountToken": account_id,
                        "signedDate": signed_ms
                    }
                }]
            }]
        }
    });
    let signed_json = signed(description, signed_ms);
    let parsed: Value = serde_json::from_str(&signed_json).unwrap();
    let entry = &parsed["data"][0]["lastTransactions"][0];
    SignedStatus {
        status: Some(status),
        signed_transaction_info: entry["signedTransactionInfo"].as_str().unwrap().to_owned(),
        signed_renewal_info: Some(entry["signedRenewalInfo"].as_str().unwrap().to_owned()),
    }
}

#[derive(Default)]
struct FakeAppStoreApi {
    statuses: Mutex<HashMap<(Environment, String), Result<SignedStatus, ApiFailure>>>,
    history_error: Mutex<Option<ApiFailure>>,
}

impl FakeAppStoreApi {
    fn set_status(
        &self,
        environment: Environment,
        original_tx_id: &str,
        result: Result<SignedStatus, ApiFailure>,
    ) {
        self.statuses
            .lock()
            .unwrap()
            .insert((environment, original_tx_id.to_owned()), result);
    }

    fn set_history_error(&self, failure: Option<ApiFailure>) {
        *self.history_error.lock().unwrap() = failure;
    }
}

impl AppStoreApi for FakeAppStoreApi {
    fn subscription_status<'a>(
        &'a self,
        environment: Environment,
        original_transaction_id: &'a str,
    ) -> ApiFuture<'a, SignedStatus> {
        let answer = self
            .statuses
            .lock()
            .unwrap()
            .get(&(environment, original_transaction_id.to_owned()))
            .cloned()
            .unwrap_or(Err(ApiFailure::NotFound));
        Box::pin(async move { answer })
    }

    fn set_app_account_token<'a>(
        &'a self,
        _environment: Environment,
        _original_transaction_id: &'a str,
        _account_token: &'a str,
    ) -> ApiFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn transaction_history<'a>(
        &'a self,
        _environment: Environment,
        _transaction_id: &'a str,
        _revision: Option<&'a str>,
    ) -> ApiFuture<'a, TransactionHistoryPage> {
        Box::pin(async {
            Ok(TransactionHistoryPage {
                signed_transactions: Vec::new(),
                revision: None,
                has_more: false,
            })
        })
    }

    fn notification_history<'a>(
        &'a self,
        _environment: Environment,
        _request: &'a NotificationHistoryRequest,
        _pagination_token: Option<&'a str>,
    ) -> ApiFuture<'a, NotificationHistoryPage> {
        let error = *self.history_error.lock().unwrap();
        Box::pin(async move {
            match error {
                Some(failure) => Err(failure),
                None => Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                }),
            }
        })
    }

    fn request_test_notification(
        &self,
        _environment: Environment,
    ) -> ApiFuture<'_, TestNotificationToken> {
        Box::pin(async { Err(ApiFailure::NotFound) })
    }

    fn test_notification_status<'a>(
        &'a self,
        _environment: Environment,
        _token: &'a TestNotificationToken,
    ) -> ApiFuture<'a, TestNotificationStatus> {
        Box::pin(async { Err(ApiFailure::NotFound) })
    }
}

async fn post_json(router: &Router, path: &str, body: String, bearer: Option<&str>) -> StatusCode {
    let mut builder = Request::post(path).header("content-type", "application/json");
    if let Some(secret) = bearer {
        builder = builder.header("authorization", format!("Bearer {secret}"));
    }
    let response = router
        .clone()
        .oneshot(builder.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    response.status()
}

fn p8_key() -> String {
    let pkcs8 =
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .unwrap();
    format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(pkcs8.as_ref())
    )
}

#[test]
#[cfg_attr(not(postgres_tests), ignore)]
fn door_failures_fire_sentry_errors() {
    let now_ms = 1_795_000_000_000i64;
    let clock = Clock::at(now_ms);
    let api = Arc::new(FakeAppStoreApi::default());

    let (_, events, _) = captured_sentry(with_empty_database(|url: String| async move {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let verifier =
            SignedDataVerifier::windmill_also_trusting(TEST_ROOT, clock.reading()).unwrap();
        let door = AppStoreDoor::new(ledger.clone(), verifier, Some(api.clone()), clock.reading());
        let public = store_doors::router(door.clone(), None);
        let token: BearerSecret = INTERNAL_SECRET.parse().unwrap();
        let internal_router = internal::doors(
            Some(token),
            ledger.clone(),
            store_doors::internal_router(door.clone(), None),
        );

        // 1. store.notification failure: unsupported notification type (ONE_TIME_CHARGE).
        let unsupported = signed(
            json!({
                "notification": {
                    "notificationType": "ONE_TIME_CHARGE",
                    "notificationUUID": Uuid::new_v4().to_string(),
                    "signedDate": now_ms,
                    "data": {
                        "environment": "Sandbox",
                        "bundleId": "works.windmill.app"
                    }
                }
            }),
            now_ms,
        );
        assert_eq!(
            post_json(
                &public,
                "/v1/stores/app-store/notifications",
                json!({ "signedPayload": unsupported }).to_string(),
                None,
            )
            .await,
            StatusCode::OK
        );

        // Seed one valid subscription so store.refresh has a known subscription UUID to pull.
        let seeded = signed_notification(
            Environment::Sandbox,
            &Uuid::new_v4().to_string(),
            "SUBSCRIBED",
            Some("INITIAL_BUY"),
            "orig-door-fail",
            "tx-door-fail-1",
            ACCOUNT_A,
            1,
            1,
            now_ms - HOUR_MS,
            now_ms + 30 * DAY_MS,
            now_ms,
        );
        assert_eq!(
            post_json(
                &public,
                "/v1/stores/app-store/notifications",
                json!({ "signedPayload": seeded }).to_string(),
                None,
            )
            .await,
            StatusCode::OK
        );
        door.drain().await;

        let sub_id = ledger
            .account(ACCOUNT_A.parse().unwrap())
            .await
            .unwrap()
            .subscriptions[0]
            .subscription
            .id
            .as_str()
            .to_owned();

        // 2. store.claim failure: Apple Server API returns ServerError (500).
        api.set_status(
            Environment::Sandbox,
            "orig-claim-fail",
            Err(ApiFailure::ServerError),
        );
        let claim_tx = signed_transaction(
            Environment::Sandbox,
            "orig-claim-fail",
            "tx-claim-fail",
            ACCOUNT_A,
            now_ms - HOUR_MS,
            now_ms + 30 * DAY_MS,
            now_ms,
        );
        assert_eq!(
            post_json(
                &internal_router,
                "/internal/v1/app-store/claims",
                json!({ "accountId": ACCOUNT_A, "signedTransaction": claim_tx }).to_string(),
                Some(INTERNAL_SECRET),
            )
            .await,
            StatusCode::SERVICE_UNAVAILABLE
        );

        // 3. store.refresh failure: Apple Server API returns Unauthorized (401).
        api.set_status(
            Environment::Sandbox,
            "orig-door-fail",
            Err(ApiFailure::Unauthorized),
        );
        assert_eq!(
            post_json(
                &internal_router,
                &format!("/internal/v1/subscriptions/{sub_id}/refresh"),
                String::new(),
                Some(INTERNAL_SECRET),
            )
            .await,
            StatusCode::SERVICE_UNAVAILABLE
        );

        ledger.close().await;
    }));

    let error_events: Vec<(sentry::Level, &str, &str)> = events
        .iter()
        .map(|event| {
            (
                event.level,
                event.tags["operation"].as_str(),
                event.tags["code"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        error_events,
        vec![
            (
                sentry::Level::Error,
                "store.notification",
                "one_time_charge"
            ),
            (sentry::Level::Error, "store.claim", "api_server_error"),
            (sentry::Level::Error, "store.refresh", "api_unauthorized"),
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore)]
fn refused_delivery_burst_fires_warning_while_single_refusal_does_not() {
    let now_ms = 1_795_000_000_000i64;
    let clock = Clock::at(now_ms);
    let (logs, _log_guard) = CapturedLogs::start();

    let (_, events, _) = captured_sentry(with_empty_database(|url: String| async move {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let verifier =
            SignedDataVerifier::windmill_also_trusting(TEST_ROOT, clock.reading()).unwrap();
        let door = AppStoreDoor::new(ledger.clone(), verifier, None, clock.reading());
        let public = store_doors::router(door.clone(), None);

        let send_forged = |public: Router| async move {
            assert_eq!(
                post_json(
                    &public,
                    "/v1/stores/app-store/notifications",
                    r#"{"signedPayload":"not-a-valid-jws-secret-payload"}"#.to_owned(),
                    None,
                )
                .await,
                StatusCode::BAD_REQUEST
            );
        };

        // 19 refusals (< threshold 20) stay log-only: zero Sentry events.
        for _ in 0..(REFUSAL_RATE_THRESHOLD - 1) {
            send_forged(public.clone()).await;
        }
        door.drain().await;

        // Advance past the 5-minute window so the earlier 19 expire.
        clock.advance(REFUSAL_RATE_WINDOW + Duration::from_secs(60));
        for _ in 0..(REFUSAL_RATE_THRESHOLD - 1) {
            send_forged(public.clone()).await;
        }
        // Still zero Sentry events before the 20th in the new window.
        // Now send 11 more (reaching 20, then 21..30) within the same window: fires ONCE (throttled).
        for _ in 0..11 {
            send_forged(public.clone()).await;
        }
        door.drain().await;
        ledger.close().await;
    }));

    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(event.level, sentry::Level::Warning);
    assert_eq!(event.message.as_deref(), Some("store.notification"));
    assert_eq!(event.tags["operation"], "store.notification");
    assert_eq!(event.tags["code"], "refused_rate");
    assert_eq!(
        event.fingerprint,
        vec!["store.notification".to_owned(), "refused_rate".to_owned()]
    );
    assert_eq!(
        event.extra.get("refusals").and_then(Value::as_u64),
        Some(REFUSAL_RATE_THRESHOLD as u64)
    );
    assert_eq!(
        event.extra.get("window_s").and_then(Value::as_u64),
        Some(REFUSAL_RATE_WINDOW.as_secs())
    );
    let serialized_event = serde_json::to_string(event).unwrap();
    assert!(!serialized_event.contains("not-a-valid-jws-secret-payload"));

    let burst_logs: Vec<Value> = logs
        .lines()
        .into_iter()
        .filter(|line| line.get("outcome").and_then(Value::as_str) == Some("refused_rate"))
        .collect();
    assert_eq!(burst_logs.len(), 1);
    assert_eq!(burst_logs[0]["level"], "WARN");
    assert_eq!(burst_logs[0]["operation"], "store.notification");
    assert_eq!(burst_logs[0]["code"], "refused_rate");
    assert!(!logs.raw().contains("not-a-valid-jws-secret-payload"));
}

#[test]
#[cfg_attr(not(postgres_tests), ignore)]
fn inbox_backlog_fires_warning_for_stale_and_deep_queues() {
    let now_ms = 1_795_000_000_000i64;
    let clock = Clock::at(now_ms);
    let (logs, _log_guard) = CapturedLogs::start();

    let (_, events, _) = captured_sentry(with_empty_database(|url: String| async move {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let verifier =
            SignedDataVerifier::windmill_also_trusting(TEST_ROOT, clock.reading()).unwrap();
        let door = AppStoreDoor::new(ledger.clone(), verifier, None, clock.reading());
        let sweep = InboxSweep::new(ledger.clone(), door.clone());
        let stop = CancellationToken::new();

        // Insert one unsettled row that is postponed (not due right now) and fresh (< 15 min): no backlog alert.
        let secret_notif_id = "notif-backlog-secret-id";
        let secret_payload = "signed-payload-must-never-appear-in-logs";
        ledger
            .receive(Notification {
                store: Store::AppStore,
                id: secret_notif_id.to_owned(),
                environment: Some(Environment::Production),
                signed_payload: secret_payload.to_owned(),
            })
            .await
            .unwrap();
        let mut conn = PgConnection::connect(&url).await.unwrap();
        sqlx::query("update inbox set next_attempt_at = now_millis() + 3600000")
            .execute(&mut conn)
            .await
            .unwrap();

        let fresh_pass = sweep.pass(&stop).await;
        assert_eq!(fresh_pass.backlog, None);

        // Age the unsettled row past 15 minutes (20 minutes old) -> triggers ONE throttled backlog Warning.
        sqlx::query("update inbox set received_at = now_millis() - 1200000")
            .execute(&mut conn)
            .await
            .unwrap();
        let stale_pass = sweep.pass(&stop).await;
        let backlog = stale_pass.backlog.expect("stale backlog detected");
        assert_eq!(backlog.unsettled, 1);
        assert!(backlog.oldest_age_ms.unwrap() >= 1_200_000);

        // Second pass on same sweep is throttled (no duplicate Sentry event).
        let _ = sweep.pass(&stop).await;

        // Settling as `failed` clears the unsettled backlog.
        sqlx::query(
            "update inbox set settled_at = now_millis(), outcome = 'failed' where settled_at is null",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        let settled_sweep = InboxSweep::new(ledger.clone(), door.clone());
        assert_eq!(settled_sweep.pass(&stop).await.backlog, None);

        // 100 fresh unsettled postponed rows also trigger `backlog` on a fresh sweep instance.
        for i in 0..INBOX_BACKLOG_MAX_ROWS {
            ledger
                .receive(Notification {
                    store: Store::AppStore,
                    id: format!("deep-{i}"),
                    environment: Some(Environment::Production),
                    signed_payload: secret_payload.to_owned(),
                })
                .await
                .unwrap();
        }
        sqlx::query(
            "update inbox set next_attempt_at = now_millis() + 3600000 where settled_at is null",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        let deep_sweep = InboxSweep::new(ledger.clone(), door);
        let deep_pass = deep_sweep.pass(&stop).await;
        assert_eq!(deep_pass.backlog.unwrap().unsettled, INBOX_BACKLOG_MAX_ROWS);

        ledger.close().await;
    }));

    assert_eq!(events.len(), 2);
    for event in &events {
        assert_eq!(event.level, sentry::Level::Warning);
        assert_eq!(event.message.as_deref(), Some("sweep.inbox"));
        assert_eq!(event.tags["operation"], "sweep.inbox");
        assert_eq!(event.tags["code"], "backlog");
        assert_eq!(
            event.fingerprint,
            vec!["sweep.inbox".to_owned(), "backlog".to_owned()]
        );
        let serialized = serde_json::to_string(event).unwrap();
        assert!(!serialized.contains("notif-backlog-secret-id"));
        assert!(!serialized.contains("signed-payload-must-never-appear-in-logs"));
    }
    assert_eq!(events[0].extra["unsettled"], json!(1));
    assert!(events[0].extra["oldest_age_s"].as_i64().unwrap() >= 1200);
    assert_eq!(events[1].extra["unsettled"], json!(INBOX_BACKLOG_MAX_ROWS));

    let backlog_logs: Vec<Value> = logs
        .lines()
        .into_iter()
        .filter(|line| line.get("outcome").and_then(Value::as_str) == Some("backlog"))
        .collect();
    assert_eq!(backlog_logs.len(), 2);
    assert!(!logs.raw().contains("notif-backlog-secret-id"));
    assert!(
        !logs
            .raw()
            .contains("signed-payload-must-never-appear-in-logs")
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore)]
fn hourly_sweep_emits_cron_monitor_ok_and_error_check_ins() {
    let now_ms = 1_795_000_000_000i64;
    let clock = Clock::at(now_ms);
    let api = Arc::new(FakeAppStoreApi::default());

    let (_, _, check_ins) = captured_sentry(with_empty_database(|url: String| async move {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let verifier =
            SignedDataVerifier::windmill_also_trusting(TEST_ROOT, clock.reading()).unwrap();
        let door = AppStoreDoor::new(ledger.clone(), verifier, Some(api.clone()), clock.reading());
        let sweep = HourlySweep::new(ledger.clone(), door);
        let stop = CancellationToken::new();

        // 1. Clean hourly pass -> InProgress, then Ok.
        let ok_pass = sweep.pass(&stop).await;
        assert!(ok_pass.ok());

        // 2. Failing hourly pass (API error during history replay) -> InProgress, then Error.
        api.set_history_error(Some(ApiFailure::Unauthorized));
        let failed_pass = sweep.pass(&stop).await;
        assert!(!failed_pass.ok());

        ledger.close().await;
    }));

    assert_eq!(check_ins.len(), 4);
    assert_eq!(check_ins[0].check_in_id, check_ins[1].check_in_id);
    assert_eq!(check_ins[2].check_in_id, check_ins[3].check_in_id);
    assert_eq!(
        check_ins
            .iter()
            .map(|c| (
                c.monitor_slug.as_str(),
                c.status,
                c.monitor_config.as_ref().map(|cfg| cfg.schedule.clone())
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                HOURLY_MONITOR_SLUG,
                MonitorCheckInStatus::InProgress,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                HOURLY_MONITOR_SLUG,
                MonitorCheckInStatus::Ok,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                HOURLY_MONITOR_SLUG,
                MonitorCheckInStatus::InProgress,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
            (
                HOURLY_MONITOR_SLUG,
                MonitorCheckInStatus::Error,
                Some(MonitorSchedule::Interval {
                    value: 60,
                    unit: MonitorIntervalUnit::Minute,
                }),
            ),
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore)]
fn drift_detection_fires_sentry_warning() {
    let start_ms = 1_795_000_000_000i64;
    let clock = Clock::at(start_ms);
    let api = Arc::new(FakeAppStoreApi::default());
    let (logs, _log_guard) = CapturedLogs::start();

    let (_, events, _) = captured_sentry(with_empty_database(|url: String| async move {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let verifier =
            SignedDataVerifier::windmill_also_trusting(TEST_ROOT, clock.reading()).unwrap();
        let door = AppStoreDoor::new(ledger.clone(), verifier, Some(api.clone()), clock.reading());
        let public = store_doors::router(door.clone(), None);

        // Seed an active auto-renewing subscription.
        let seeded = signed_notification(
            Environment::Production,
            &Uuid::new_v4().to_string(),
            "SUBSCRIBED",
            Some("INITIAL_BUY"),
            "orig-drift-secret",
            "tx-drift-1",
            ACCOUNT_A,
            1,
            1,
            start_ms,
            start_ms + 30 * DAY_MS,
            start_ms,
        );
        assert_eq!(
            post_json(
                &public,
                "/v1/stores/app-store/notifications",
                json!({ "signedPayload": seeded }).to_string(),
                None,
            )
            .await,
            StatusCode::OK
        );
        door.drain().await;

        // 8 days later, Apple reports autoRenew turned off without a notification having arrived.
        clock.advance(Duration::from_secs(8 * 24 * 60 * 60));
        let check_ms = start_ms + 8 * DAY_MS;
        api.set_status(
            Environment::Production,
            "orig-drift-secret",
            Ok(signed_status(
                Environment::Production,
                "orig-drift-secret",
                "tx-drift-1",
                ACCOUNT_A,
                1,
                0,
                start_ms,
                start_ms + 30 * DAY_MS,
                check_ms,
            )),
        );

        let drift_pass = HourlySweep::new(ledger.clone(), door)
            .pass_drift(&CancellationToken::new())
            .await;
        assert_eq!(drift_pass.checked, 1);
        assert_eq!(drift_pass.drifted, 1);
        assert!(drift_pass.ok());

        ledger.close().await;
    }));

    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(event.level, sentry::Level::Warning);
    assert_eq!(event.message.as_deref(), Some("sweep.drift"));
    assert_eq!(event.tags["operation"], "sweep.drift");
    assert_eq!(event.tags["code"], "drift");
    assert_eq!(event.tags["store_environment"], "production");
    assert_eq!(
        event.fingerprint,
        vec![
            "sweep.drift".to_owned(),
            "drift".to_owned(),
            "production".to_owned()
        ]
    );
    let serialized = serde_json::to_string(event).unwrap();
    assert!(!serialized.contains("orig-drift-secret"));
    assert!(!serialized.contains(ACCOUNT_A));
    assert!(!logs.raw().contains("orig-drift-secret"));
    assert!(!logs.raw().contains(ACCOUNT_A));
}

#[test]
#[cfg_attr(not(postgres_tests), ignore)]
fn transfer_binding_and_replay_history_cli_preserve_invariants_and_redact_ids() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(with_empty_database(|url: String| async move {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let verifier =
            SignedDataVerifier::windmill_also_trusting(TEST_ROOT, SystemTime::now).unwrap();
        let door = AppStoreDoor::new(ledger.clone(), verifier, None, SystemTime::now);
        let public = store_doors::router(door.clone(), None);

        // Seed a subscription bound to ACCOUNT_A with one paid period.
        let seeded_payload = signed_notification(
            Environment::Sandbox,
            &Uuid::new_v4().to_string(),
            "SUBSCRIBED",
            Some("INITIAL_BUY"),
            "orig-transfer-secret",
            "tx-transfer-1",
            ACCOUNT_A,
            1,
            1,
            now_ms - HOUR_MS,
            now_ms + 30 * DAY_MS,
            now_ms,
        );
        assert_eq!(
            post_json(
                &public,
                "/v1/stores/app-store/notifications",
                json!({ "signedPayload": seeded_payload }).to_string(),
                None,
            )
            .await,
            StatusCode::OK
        );
        door.drain().await;

        let sub_id = ledger
            .account(ACCOUNT_A.parse().unwrap())
            .await
            .unwrap()
            .subscriptions[0]
            .subscription
            .id
            .as_str()
            .to_owned();
        let binary = env!("CARGO_BIN_EXE_subscriptions");

        // 1. Run `subscriptions transfer-binding <sub_id> <ACCOUNT_B>`.
        let output = Command::new(binary)
            .args(["transfer-binding", &sub_id, ACCOUNT_B])
            .env("SUBSCRIPTIONS_DATABASE_URL", &url)
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            output.status.success(),
            "stderr={:?} stdout={stdout}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!stdout.contains(&sub_id));
        assert!(!stdout.contains(ACCOUNT_A));
        assert!(!stdout.contains(ACCOUNT_B));
        assert!(!stdout.contains("orig-transfer-secret"));
        let line: Value = serde_json::from_str(stdout.trim()).unwrap();
        assert_eq!(line["operation"], "operator.transfer_binding");
        assert_eq!(line["outcome"], "transferred");
        assert_eq!(line["had_previous_account"], true);
        assert_eq!(line["events"], 2);

        // Verify internal feed has `unbound(ACCOUNT_A)` + `bound(ACCOUNT_B)` with updated entitlements and no duplicate `period_recorded`.
        let page = ledger.feed(0, 50).await.unwrap();
        let tail: Vec<_> = page.entries.iter().rev().take(2).collect();
        let bound_entry = tail[0];
        let unbound_entry = tail[1];
        assert_eq!(unbound_entry.event.kind, EventKind::Unbound);
        assert_eq!(
            unbound_entry.event.account_id.as_ref().map(|a| a.as_str()),
            Some(ACCOUNT_A)
        );
        assert!(
            unbound_entry
                .entitlement
                .as_ref()
                .unwrap()
                .sandbox
                .governing
                .is_none()
        );
        assert_eq!(bound_entry.event.kind, EventKind::Bound);
        assert_eq!(
            bound_entry.event.account_id.as_ref().map(|a| a.as_str()),
            Some(ACCOUNT_B)
        );
        assert_eq!(
            bound_entry
                .entitlement
                .as_ref()
                .unwrap()
                .sandbox
                .governing
                .as_ref()
                .map(|s| s.id.as_str()),
            Some(sub_id.as_str())
        );

        // Verify internal account endpoint reflects the transfer cleanly.
        let token: BearerSecret = INTERNAL_SECRET.parse().unwrap();
        let internal_router = internal::doors(Some(token), ledger.clone(), Router::new());
        let read_account = |router: Router, account_id: String| async move {
            let response = router
                .oneshot(
                    Request::get(format!("/internal/v1/accounts/{account_id}"))
                        .header("authorization", format!("Bearer {INTERNAL_SECRET}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        };
        let old_account = read_account(internal_router.clone(), ACCOUNT_A.to_owned()).await;
        let new_account = read_account(internal_router, ACCOUNT_B.to_owned()).await;
        assert_eq!(old_account["subscriptions"], json!([]));
        assert_eq!(new_account["subscriptions"].as_array().unwrap().len(), 1);
        assert_eq!(new_account["subscriptions"][0]["boundBy"], "claim");

        // Verify store_hints now owes ACCOUNT_B.
        let hints = ledger.store_hints(Environment::Sandbox, 10).await.unwrap();
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].account_id.as_str(), ACCOUNT_B);

        // Repeating transfer to ACCOUNT_B is idempotent (`already_bound`, exit 0).
        let repeat = Command::new(binary)
            .args(["transfer-binding", &sub_id, ACCOUNT_B])
            .env("SUBSCRIPTIONS_DATABASE_URL", &url)
            .output()
            .unwrap();
        assert!(repeat.status.success());
        let repeat_line: Value =
            serde_json::from_str(String::from_utf8(repeat.stdout).unwrap().trim()).unwrap();
        assert_eq!(repeat_line["outcome"], "already_bound");

        // Transferring to an erased account is refused.
        let erased_id = Uuid::new_v4();
        ledger.erase_account(erased_id).await.unwrap();
        let erased_out = Command::new(binary)
            .args(["transfer-binding", &sub_id, &erased_id.to_string()])
            .env("SUBSCRIPTIONS_DATABASE_URL", &url)
            .output()
            .unwrap();
        assert!(!erased_out.status.success());
        let erased_line: Value =
            serde_json::from_str(String::from_utf8(erased_out.stdout).unwrap().trim()).unwrap();
        assert_eq!(erased_line["code"], "account_erased");

        // 2. Run `subscriptions replay-history sandbox --since-hours 24` against a local mock Apple history endpoint.
        let history_payload = signed_notification(
            Environment::Sandbox,
            &Uuid::new_v4().to_string(),
            "SUBSCRIBED",
            Some("INITIAL_BUY"),
            "orig-replay-secret",
            "tx-replay-1",
            ACCOUNT_A,
            1,
            1,
            now_ms - 2 * HOUR_MS,
            now_ms + 30 * DAY_MS,
            now_ms - HOUR_MS,
        );
        let payload_for_route = history_payload.clone();
        let mock_apple = Router::new().route(
            "/inApps/v1/notifications/history",
            post(move || {
                let payload = payload_for_route.clone();
                async move {
                    axum::Json(json!({
                        "notificationHistory": [{
                            "signedPayload": payload,
                            "sendAttempts": [{
                                "attemptDate": 1795000000000i64,
                                "sendAttemptResult": "SUCCESS"
                            }]
                        }],
                        "hasMore": false
                    }))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, mock_apple).await;
        });

        let test_root_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/app_store/test-chain/root.cer");
        let db_url = url.clone();
        let replay_out = tokio::task::spawn_blocking(move || {
            Command::new(binary)
                .args(["replay-history", "sandbox", "--since-hours", "24"])
                .env("SUBSCRIPTIONS_DATABASE_URL", &db_url)
                .env("SENTRY_ENVIRONMENT", "test")
                .env("SUBSCRIPTIONS_APP_STORE_TEST_ROOT", &test_root_path)
                .env(
                    "SUBSCRIPTIONS_APP_STORE_API_TEST_URL",
                    format!("http://{mock_addr}"),
                )
                .env("SUBSCRIPTIONS_APP_STORE_API_ISSUER_ID", "issuer-test")
                .env("SUBSCRIPTIONS_APP_STORE_API_KEY_ID", "KEY1234567")
                .env("SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY", p8_key())
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        server_task.abort();

        let replay_stdout = String::from_utf8(replay_out.stdout).unwrap();
        assert!(
            replay_out.status.success(),
            "stderr={:?} stdout={replay_stdout}",
            String::from_utf8_lossy(&replay_out.stderr)
        );
        assert!(!replay_stdout.contains(&history_payload));
        assert!(!replay_stdout.contains("orig-replay-secret"));
        assert!(!replay_stdout.contains(ACCOUNT_A));
        let replay_line: Value = serde_json::from_str(replay_stdout.trim()).unwrap();
        assert_eq!(replay_line["operation"], "sweep.history");
        assert_eq!(replay_line["store_environment"], "sandbox");
        assert_eq!(replay_line["fetched"], 1);
        assert_eq!(replay_line["applied"], 1);

        // Manual replay leaves history_watermarks untouched, while applying the missed subscription.
        assert_eq!(
            ledger
                .history_synced_through(Store::AppStore, Environment::Sandbox)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            ledger
                .account(ACCOUNT_A.parse().unwrap())
                .await
                .unwrap()
                .subscriptions
                .len(),
            1
        );

        // 3. Before the app's first release Apple answers production with 401: nothing is replayed, the line says so
        // without reporting it, and the command fails.
        let refusing_apple = Router::new().route(
            "/inApps/v1/notifications/history",
            post(|| async { StatusCode::UNAUTHORIZED }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let refusing_addr = listener.local_addr().unwrap();
        let refusing_task = tokio::spawn(async move {
            let _ = axum::serve(listener, refusing_apple).await;
        });
        let test_root_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/app_store/test-chain/root.cer");
        let db_url = url.clone();
        let refused_out = tokio::task::spawn_blocking(move || {
            Command::new(binary)
                .args(["replay-history", "production", "--since-hours", "24"])
                .env("SUBSCRIPTIONS_DATABASE_URL", &db_url)
                .env("SENTRY_ENVIRONMENT", "test")
                .env("SUBSCRIPTIONS_APP_STORE_TEST_ROOT", &test_root_path)
                .env(
                    "SUBSCRIPTIONS_APP_STORE_API_TEST_URL",
                    format!("http://{refusing_addr}"),
                )
                .env("SUBSCRIPTIONS_APP_STORE_API_ISSUER_ID", "issuer-test")
                .env("SUBSCRIPTIONS_APP_STORE_API_KEY_ID", "KEY1234567")
                .env("SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY", p8_key())
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        refusing_task.abort();

        let refused_stdout = String::from_utf8(refused_out.stdout).unwrap();
        assert_eq!(
            refused_out.status.code(),
            Some(1),
            "stderr={:?} stdout={refused_stdout}",
            String::from_utf8_lossy(&refused_out.stderr)
        );
        let mut refused_line: Value = serde_json::from_str(refused_stdout.trim()).unwrap();
        let fields = refused_line.as_object_mut().unwrap();
        assert!(fields.remove("timestamp").unwrap().is_string());
        assert!(fields.remove("duration_ms").unwrap().is_f64());
        assert_eq!(
            refused_line,
            json!({
                "level": "INFO",
                "message": "sweep.history",
                "operation": "sweep.history",
                "store": "app_store",
                "store_environment": "production",
                "pages": 0,
                "fetched": 0,
                "code": "api_unauthorized",
            })
        );

        ledger.close().await;
    }));
}
