// End-to-end tests for the hourly sweep (spec §7 steps 2, 3 and 4) and Sentry Cron Monitor check-ins,
// running against Postgres with `AppStoreDoor`, a fake `AppStoreApi`, and `app_store_test_signer`.

use std::collections::HashMap;
use std::env;
use std::io;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app_store::server_api::{
    ApiFailure, ApiFuture, AppStoreApi, NotificationHistoryEntry, NotificationHistoryPage,
    NotificationHistoryRequest, SignedStatus, TestNotificationStatus, TestNotificationToken,
    TransactionHistoryPage,
};
use app_store::verification::SignedDataVerifier;
use app_store_test_signer::TEST_ROOT;
use domain::{Environment, Lineage, State, Store, StoreSubscriptionId};
use futures_util::FutureExt;
use sentry::protocol::{
    EnvelopeItem, Event, MonitorCheckIn, MonitorCheckInStatus, MonitorIntervalUnit, MonitorSchedule,
};
use serde_json::{Value, json};
use server::store_doors::AppStoreDoor;
use server::sweep::{
    DriftPass, DuePass, EnvironmentHistoryPass, HOURLY_MONITOR_SLUG, HintPass, HistoryPass,
    HourlyPass, HourlySweep, Reported, StoreHintSweep,
};
use server::telemetry::{SERVICE_CRATES, json_lines};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::{Ledger, Notification};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::prelude::*;
use url::Url;
use uuid::Uuid;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
const ACCOUNT_ID: &str = "6f9d0c2e-4b1a-4c8e-9f3d-2a7b5e1c0d84";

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

    fn lines(&self, operation: &str) -> Vec<Value> {
        self.raw()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line.get("operation").and_then(Value::as_str) == Some(operation))
            .collect()
    }
}

#[derive(Clone)]
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn at(millis: i64) -> Clock {
        Clock(Arc::new(AtomicI64::new(millis)))
    }

    fn set(&self, millis: i64) {
        self.0.store(millis, Ordering::SeqCst);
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

#[allow(clippy::too_many_arguments)]
fn signed_status(
    environment: Environment,
    original_transaction_id: &str,
    transaction_id: &str,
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
    let mut renewal_info = json!({
        "environment": env_name,
        "originalTransactionId": original_transaction_id,
        "productId": "works.windmill.app.one.monthly",
        "autoRenewProductId": "works.windmill.app.one.monthly",
        "autoRenewStatus": auto_renew,
        "isInBillingRetryPeriod": status == 3 || status == 4,
        "renewalDate": expires_ms,
        "renewalPrice": 12000,
        "currency": "USD",
        "recentSubscriptionStartDate": purchase_ms,
        "appAccountToken": ACCOUNT_ID,
        "signedDate": signed_ms,
    });
    if status == 2 {
        renewal_info["expirationIntent"] = json!(1);
    }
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
                        "appAccountToken": ACCOUNT_ID,
                        "inAppOwnershipType": "PURCHASED",
                        "transactionReason": "PURCHASE",
                        "signedDate": signed_ms
                    },
                    "signedRenewalInfo": renewal_info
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

#[allow(clippy::too_many_arguments)]
fn signed_notification(
    environment: Environment,
    notification_uuid: &str,
    notification_type: &str,
    subtype: Option<&str>,
    original_transaction_id: &str,
    transaction_id: &str,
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
                "appAccountToken": ACCOUNT_ID,
                "inAppOwnershipType": "PURCHASED",
                "transactionReason": "RENEWAL",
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
                "appAccountToken": ACCOUNT_ID,
                "signedDate": signed_ms
            }
        }
    });
    if let Some(subtype) = subtype {
        notification["subtype"] = json!(subtype);
    }
    signed(json!({ "notification": notification }), signed_ms)
}

fn signed_test_notification(
    environment: Environment,
    notification_uuid: &str,
    signed_ms: i64,
) -> String {
    let env_name = match environment {
        Environment::Production => "Production",
        Environment::Sandbox => "Sandbox",
    };
    signed(
        json!({
            "notification": {
                "notificationType": "TEST",
                "notificationUUID": notification_uuid,
                "signedDate": signed_ms,
                "data": {
                    "environment": env_name,
                    "bundleId": "works.windmill.app"
                }
            }
        }),
        signed_ms,
    )
}

type HistoryHandler = Box<
    dyn Fn(
            Environment,
            &NotificationHistoryRequest,
            Option<&str>,
        ) -> Result<NotificationHistoryPage, ApiFailure>
        + Send
        + Sync,
>;

#[derive(Default)]
struct FakeApiState {
    statuses: HashMap<(Environment, String), Result<SignedStatus, ApiFailure>>,
    default_status_error: Option<ApiFailure>,
    token_failures: HashMap<Environment, ApiFailure>,
    history_handler: Option<HistoryHandler>,
    calls: Vec<String>,
    history_requests: Vec<(Environment, NotificationHistoryRequest, Option<String>)>,
}

#[derive(Clone, Default)]
struct FakeApi(Arc<Mutex<FakeApiState>>);

impl FakeApi {
    fn new() -> FakeApi {
        FakeApi::default()
    }

    fn set_status(
        &self,
        environment: Environment,
        original_transaction_id: &str,
        result: Result<SignedStatus, ApiFailure>,
    ) {
        self.0
            .lock()
            .unwrap()
            .statuses
            .insert((environment, original_transaction_id.to_owned()), result);
    }

    fn fail_all_statuses(&self, failure: ApiFailure) {
        self.0.lock().unwrap().default_status_error = Some(failure);
    }

    fn fail_tokens(&self, environment: Environment, failure: ApiFailure) {
        self.0
            .lock()
            .unwrap()
            .token_failures
            .insert(environment, failure);
    }

    fn on_history(
        &self,
        handler: impl Fn(
            Environment,
            &NotificationHistoryRequest,
            Option<&str>,
        ) -> Result<NotificationHistoryPage, ApiFailure>
        + Send
        + Sync
        + 'static,
    ) {
        self.0.lock().unwrap().history_handler = Some(Box::new(handler));
    }

    fn take_calls(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().calls)
    }

    fn take_history_requests(
        &self,
    ) -> Vec<(Environment, NotificationHistoryRequest, Option<String>)> {
        std::mem::take(&mut self.0.lock().unwrap().history_requests)
    }
}

impl AppStoreApi for FakeApi {
    fn subscription_status<'a>(
        &'a self,
        environment: Environment,
        original_transaction_id: &'a str,
    ) -> ApiFuture<'a, SignedStatus> {
        let mut state = self.0.lock().unwrap();
        state.calls.push(format!(
            "status:{}:{original_transaction_id}",
            environment.name()
        ));
        let result = state
            .statuses
            .get(&(environment, original_transaction_id.to_owned()))
            .cloned()
            .unwrap_or_else(|| Err(state.default_status_error.unwrap_or(ApiFailure::NotFound)));
        Box::pin(async move { result })
    }

    fn set_app_account_token<'a>(
        &'a self,
        environment: Environment,
        original_transaction_id: &'a str,
        _app_account_token: &'a str,
    ) -> ApiFuture<'a, ()> {
        let mut state = self.0.lock().unwrap();
        state.calls.push(format!(
            "token:{}:{original_transaction_id}",
            environment.name()
        ));
        let result = match state.token_failures.get(&environment) {
            Some(failure) => Err(*failure),
            None => Ok(()),
        };
        Box::pin(async move { result })
    }

    fn transaction_history<'a>(
        &'a self,
        _environment: Environment,
        _transaction_id: &'a str,
        _revision: Option<&'a str>,
    ) -> ApiFuture<'a, TransactionHistoryPage> {
        Box::pin(async { Err(ApiFailure::NotFound) })
    }

    fn notification_history<'a>(
        &'a self,
        environment: Environment,
        request: &'a NotificationHistoryRequest,
        pagination_token: Option<&'a str>,
    ) -> ApiFuture<'a, NotificationHistoryPage> {
        let mut state = self.0.lock().unwrap();
        state.calls.push(format!("history:{}", environment.name()));
        state.history_requests.push((
            environment,
            request.clone(),
            pagination_token.map(str::to_owned),
        ));
        let result = match &state.history_handler {
            Some(handler) => handler(environment, request, pagination_token),
            None => Ok(NotificationHistoryPage {
                entries: Vec::new(),
                pagination_token: None,
                has_more: false,
            }),
        };
        Box::pin(async move { result })
    }

    fn request_test_notification<'a>(
        &'a self,
        _environment: Environment,
    ) -> ApiFuture<'a, TestNotificationToken> {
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

fn door(ledger: &Ledger, clock: &Clock, api: Option<Arc<dyn AppStoreApi>>) -> AppStoreDoor {
    let verifier = SignedDataVerifier::windmill_also_trusting(TEST_ROOT, clock.reading()).unwrap();
    AppStoreDoor::new(ledger.clone(), verifier, api, clock.reading())
}

fn lineage(environment: Environment, id: &str) -> Lineage {
    Lineage {
        store: Store::AppStore,
        environment,
        store_subscription_id: StoreSubscriptionId::new(id),
    }
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_history_recovers_missed_sandbox_renewal_and_is_idempotent() {
    let t0 = 1_793_491_200_000_i64;
    let t_renewal = t0 + 30 * DAY_MS;
    // Run the sweep 12 days after the renewal (past the public door's 8-day cap, within Apple's 30-day sandbox window).
    let t_sweep = t_renewal + 12 * DAY_MS;

    let (logs, _guard) = CapturedLogs::start();
    let ((first_pass, second_pass, event_types, inbox_rows, history_requests), events, _) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();

            // Seed initial purchase via pull (door never called -> inbox is empty for Sandbox!).
            api.set_status(
                Environment::Sandbox,
                "9000000000000001",
                Ok(signed_status(
                    Environment::Sandbox,
                    "9000000000000001",
                    "9000000000000001",
                    1,
                    1,
                    t0,
                    t_renewal,
                    t0,
                )),
            );
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));
            app_store
                .pull_for_sweep(&lineage(Environment::Sandbox, "9000000000000001"))
                .await;

            // Advance clock across the missed sandbox renewal (door was NEVER called).
            clock.set(t_sweep);
            let renewal_payload = signed_notification(
                Environment::Sandbox,
                "11111111-1111-4111-8111-111111111111",
                "DID_RENEW",
                None,
                "9000000000000001",
                "9000000000000002",
                1,
                1,
                t_renewal,
                t_renewal + 30 * DAY_MS,
                t_renewal,
            );
            let test_payload = signed_test_notification(
                Environment::Sandbox,
                "22222222-2222-4222-8222-222222222222",
                t_renewal + HOUR_MS,
            );

            // Serve two pages in Sandbox, empty in Production.
            api.on_history(move |env, _req, cursor| {
                if env == Environment::Production {
                    return Ok(NotificationHistoryPage {
                        entries: Vec::new(),
                        pagination_token: None,
                        has_more: false,
                    });
                }
                match cursor {
                    None => Ok(NotificationHistoryPage {
                        entries: vec![NotificationHistoryEntry {
                            signed_payload: renewal_payload.clone(),
                            send_attempts: Vec::new(),
                        }],
                        pagination_token: Some("page-2".to_owned()),
                        has_more: true,
                    }),
                    Some("page-2") => Ok(NotificationHistoryPage {
                        entries: vec![NotificationHistoryEntry {
                            signed_payload: test_payload.clone(),
                            send_attempts: Vec::new(),
                        }],
                        pagination_token: None,
                        has_more: false,
                    }),
                    _ => Err(ApiFailure::BadRequest),
                }
            });

            let sweep = HourlySweep::new(ledger.clone(), app_store);
            let stop = CancellationToken::new();
            let first = sweep.pass_history(&stop).await;
            let second = sweep.pass_history(&stop).await;

            let mut conn = PgConnection::connect(&url).await.unwrap();
            let feed = ledger.feed(0, 500).await.unwrap();
            let event_types: Vec<&str> = feed
                .entries
                .iter()
                .map(|entry| entry.event.kind.name())
                .collect();
            let inbox_rows: Vec<(String, Option<String>)> = sqlx::query_as(
                "select notification_id, outcome from inbox order by notification_id",
            )
            .fetch_all(&mut conn)
            .await
            .unwrap();
            let history_requests = api.take_history_requests();
            ledger.close().await;
            (first, second, event_types, inbox_rows, history_requests)
        }));

    let sb_first = first_pass.environment(Environment::Sandbox).unwrap();
    assert_eq!(
        (
            sb_first.pages,
            sb_first.fetched,
            sb_first.applied,
            sb_first.settled,
            sb_first.duplicates,
            sb_first.refused,
            sb_first.failed,
        ),
        (2, 2, 1, 1, 0, 0, 0)
    );
    let sb_second = second_pass.environment(Environment::Sandbox).unwrap();
    assert_eq!(
        (
            sb_second.pages,
            sb_second.fetched,
            sb_second.applied,
            sb_second.settled,
            sb_second.duplicates,
            sb_second.refused,
            sb_second.failed,
        ),
        (2, 2, 0, 0, 2, 0, 0)
    );
    assert_eq!(
        event_types,
        [
            "started",
            "bound",
            "period_recorded",
            "renewed",
            "period_recorded"
        ]
    );
    assert_eq!(
        inbox_rows,
        [
            (
                "11111111-1111-4111-8111-111111111111".to_owned(),
                Some("applied".to_owned()),
            ),
            (
                "22222222-2222-4222-8222-222222222222".to_owned(),
                Some("test".to_owned()),
            ),
        ]
    );
    // Second run's Sandbox start_date uses persisted history watermark (`t_sweep`) minus 5 minutes overlap.
    let second_sb_req = history_requests
        .iter()
        .filter(|(env, _, cursor)| *env == Environment::Sandbox && cursor.is_none())
        .nth(1)
        .unwrap();
    assert_eq!(second_sb_req.1.start_date, t_sweep - 5 * 60_000);
    assert_eq!(second_sb_req.1.end_date, t_sweep);
    assert_eq!(events.len(), 0, "{events:#?}");
    assert!(!logs.raw().contains("9000000000000001"));
    assert!(!logs.raw().contains("9000000000000002"));
    assert!(!logs.raw().contains(ACCOUNT_ID));
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_due_pulls_due_subscriptions_and_updates_verified_at() {
    let t0 = 1_793_491_200_000_i64;
    let t_now = t0 + 30 * DAY_MS;

    let (logs, _guard) = CapturedLogs::start();
    let ((first_pass, second_pass, pulled_calls, states, verified), events, _) = captured_sentry(
        with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

            // Seed 5 subscriptions at t0:
            // 1. past-access: expires at t_now - 2h (past accessUntil)
            api.set_status(
                Environment::Sandbox,
                "due-past",
                Ok(signed_status(
                    Environment::Sandbox,
                    "due-past",
                    "tx-past-1",
                    1,
                    0,
                    t0,
                    t_now - 2 * HOUR_MS,
                    t0,
                )),
            );
            // 2. due-soon: expires at t_now + 30m (within 1 hour)
            api.set_status(
                Environment::Sandbox,
                "due-soon",
                Ok(signed_status(
                    Environment::Sandbox,
                    "due-soon",
                    "tx-soon-1",
                    1,
                    1,
                    t0,
                    t_now + HOUR_MS / 2,
                    t0,
                )),
            );
            // 3. on-hold: status 3 (on_hold, accessUntil is null)
            api.set_status(
                Environment::Sandbox,
                "due-on-hold",
                Ok(signed_status(
                    Environment::Sandbox,
                    "due-on-hold",
                    "tx-hold-1",
                    3,
                    1,
                    t0,
                    t_now - DAY_MS,
                    t0,
                )),
            );
            // 4. far-future: expires at t_now + 10d (not due)
            api.set_status(
                Environment::Sandbox,
                "far-future",
                Ok(signed_status(
                    Environment::Sandbox,
                    "far-future",
                    "tx-far-1",
                    1,
                    1,
                    t0,
                    t_now + 10 * DAY_MS,
                    t0,
                )),
            );
            // 5. already-expired: status 2 (never due)
            api.set_status(
                Environment::Sandbox,
                "already-expired",
                Ok(signed_status(
                    Environment::Sandbox,
                    "already-expired",
                    "tx-exp-1",
                    2,
                    0,
                    t0,
                    t_now - 5 * DAY_MS,
                    t0,
                )),
            );

            for id in [
                "due-past",
                "due-soon",
                "due-on-hold",
                "far-future",
                "already-expired",
            ] {
                app_store
                    .pull_for_sweep(&lineage(Environment::Sandbox, id))
                    .await;
            }
            api.take_calls();

            // Advance clock to t_now and update Apple's answers for the 3 due subscriptions.
            clock.set(t_now);
            api.set_status(
                Environment::Sandbox,
                "due-past",
                Ok(signed_status(
                    Environment::Sandbox,
                    "due-past",
                    "tx-past-1",
                    2,
                    0,
                    t0,
                    t_now - 2 * HOUR_MS,
                    t_now,
                )),
            );
            api.set_status(
                Environment::Sandbox,
                "due-soon",
                Ok(signed_status(
                    Environment::Sandbox,
                    "due-soon",
                    "tx-soon-2",
                    1,
                    1,
                    t_now + HOUR_MS / 2,
                    t_now + HOUR_MS / 2 + 30 * DAY_MS,
                    t_now,
                )),
            );
            api.set_status(
                Environment::Sandbox,
                "due-on-hold",
                Ok(signed_status(
                    Environment::Sandbox,
                    "due-on-hold",
                    "tx-hold-2",
                    1,
                    1,
                    t_now,
                    t_now + 30 * DAY_MS,
                    t_now,
                )),
            );

            let sweep = HourlySweep::new(ledger.clone(), app_store);
            let stop = CancellationToken::new();
            let first = sweep.pass_due(&stop).await;
            let pulled_calls = api.take_calls();

            // Running again at t_now pulls nothing (verified_at already updated & states settled).
            let second = sweep.pass_due(&stop).await;

            let mut states = HashMap::new();
            for id in ["due-past", "due-soon", "due-on-hold", "far-future"] {
                let held = ledger
                    .lineage(&lineage(Environment::Sandbox, id))
                    .await
                    .unwrap();
                states.insert(id.to_owned(), held.subscription.unwrap().status.state);
            }
            let mut conn = PgConnection::connect(&url).await.unwrap();
            let verified: Vec<(String, Option<i64>)> = sqlx::query_as(
                "select store_subscription_id, verified_at from subscriptions order by store_subscription_id",
            )
            .fetch_all(&mut conn)
            .await
            .unwrap();
            ledger.close().await;
            (first, second, pulled_calls, states, verified)
        }),
    );

    assert_eq!(
        (
            first_pass.checked,
            first_pass.updated,
            first_pass.unchanged,
            first_pass.failed
        ),
        (3, 3, 0, 0)
    );
    assert_eq!(
        (
            second_pass.checked,
            second_pass.updated,
            second_pass.unchanged,
            second_pass.failed
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(pulled_calls.len(), 3);
    assert!(pulled_calls.iter().all(|c| !c.contains("far-future")));
    assert!(pulled_calls.iter().all(|c| !c.contains("already-expired")));
    assert!(matches!(states["due-past"], State::Expired(_)));
    assert!(matches!(states["due-soon"], State::Active { .. }));
    assert!(matches!(states["due-on-hold"], State::Active { .. }));
    assert_eq!(
        verified,
        [
            ("already-expired".to_owned(), Some(t0)),
            ("due-on-hold".to_owned(), Some(t_now)),
            ("due-past".to_owned(), Some(t_now)),
            ("due-soon".to_owned(), Some(t_now)),
            ("far-future".to_owned(), Some(t0)),
        ]
    );
    assert_eq!(events.len(), 0, "{events:#?}");
    assert!(!logs.raw().contains("due-past"));
    assert!(!logs.raw().contains("due-soon"));
    assert!(!logs.raw().contains(ACCOUNT_ID));
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_drift_detects_and_reports_drift_and_advances_verified_at_on_unchanged() {
    let t0 = 1_793_491_200_000_i64;
    let t_drift_check = t0 + 8 * DAY_MS;

    let (logs, _guard) = CapturedLogs::start();
    let (
        (first_pass, second_pass, drifted_auto_renew, unchanged_verified_at, calls_second),
        events,
        _,
    ) = captured_sentry(with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let clock = Clock::at(t0);
        let api = FakeApi::new();
        let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

        // Seed 4 subscriptions at t0:
        for (id, status) in [
            ("drifted-sub", 1),
            ("unchanged-stale", 1),
            ("fresh-sub", 1),
            ("expired-stale", 2),
        ] {
            api.set_status(
                Environment::Sandbox,
                id,
                Ok(signed_status(
                    Environment::Sandbox,
                    id,
                    &format!("tx-{id}"),
                    status,
                    if status == 1 { 1 } else { 0 },
                    t0,
                    t0 + 30 * DAY_MS,
                    t0,
                )),
            );
            app_store
                .pull_for_sweep(&lineage(Environment::Sandbox, id))
                .await;
        }

        // Advance clock 8 days; mark `fresh-sub` verified 1 day ago.
        clock.set(t_drift_check);
        let mut conn = PgConnection::connect(&url).await.unwrap();
        sqlx::query(
            "update subscriptions set verified_at = $1 where store_subscription_id = 'fresh-sub'",
        )
        .bind(t_drift_check - DAY_MS)
        .execute(&mut conn)
        .await
        .unwrap();

        // `drifted-sub` missed a cancellation (Apple now reports autoRenewStatus = 0).
        api.set_status(
            Environment::Sandbox,
            "drifted-sub",
            Ok(signed_status(
                Environment::Sandbox,
                "drifted-sub",
                "tx-drifted-sub",
                1,
                0,
                t0,
                t0 + 30 * DAY_MS,
                t_drift_check,
            )),
        );
        // `unchanged-stale` matches ledger (still active renewing, same period).
        api.set_status(
            Environment::Sandbox,
            "unchanged-stale",
            Ok(signed_status(
                Environment::Sandbox,
                "unchanged-stale",
                "tx-unchanged-stale",
                1,
                1,
                t0,
                t0 + 30 * DAY_MS,
                t_drift_check,
            )),
        );
        api.take_calls();

        let sweep = HourlySweep::new(ledger.clone(), app_store);
        let stop = CancellationToken::new();
        let first = sweep.pass_drift(&stop).await;

        // Advance 1 hour and run again: unchanged-stale MUST NOT be re-pulled because verified_at advanced!
        clock.set(t_drift_check + HOUR_MS);
        api.take_calls();
        let second = sweep.pass_drift(&stop).await;
        let calls_second = api.take_calls();

        let drifted_sub = ledger
            .lineage(&lineage(Environment::Sandbox, "drifted-sub"))
            .await
            .unwrap()
            .subscription
            .unwrap();
        let unchanged_verified_at: Option<i64> = sqlx::query_scalar(
            "select verified_at from subscriptions where store_subscription_id = 'unchanged-stale'",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        ledger.close().await;
        (
            first,
            second,
            drifted_sub.status.renewal.auto_renew,
            unchanged_verified_at,
            calls_second,
        )
    }));

    assert_eq!(
        (
            first_pass.checked,
            first_pass.drifted,
            first_pass.unchanged,
            first_pass.failed
        ),
        (2, 1, 1, 0)
    );
    assert_eq!(
        (
            second_pass.checked,
            second_pass.drifted,
            second_pass.unchanged,
            second_pass.failed
        ),
        (0, 0, 0, 0)
    );
    assert!(calls_second.is_empty());
    assert!(!drifted_auto_renew);
    assert_eq!(unchanged_verified_at, Some(t_drift_check));

    // Exactly one Sentry Warning under static operation `sweep.drift` with code `drift`.
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0].level, sentry::Level::Warning);
    assert_eq!(events[0].message.as_deref(), Some("sweep.drift"));
    assert_eq!(
        events[0].tags.get("operation").map(String::as_str),
        Some("sweep.drift")
    );
    assert_eq!(
        events[0].tags.get("code").map(String::as_str),
        Some("drift")
    );
    // Privacy: no subscription IDs or account IDs in logs or Sentry events.
    assert!(!logs.raw().contains("drifted-sub"));
    assert!(!logs.raw().contains("unchanged-stale"));
    assert!(!logs.raw().contains(ACCOUNT_ID));
    let drifted: Vec<(Value, Value)> = logs
        .lines("sweep.drift")
        .into_iter()
        .filter(|line| line["outcome"] == "drift")
        .map(|line| (line["store"].clone(), line["store_environment"].clone()))
        .collect();
    assert_eq!(drifted, [(json!("app_store"), json!("sandbox"))]);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn hourly_sweep_runs_steps_in_order_emits_cron_check_ins_and_skips_without_api() {
    let t0 = 1_793_491_200_000_i64;
    let t_run = t0 + 8 * DAY_MS;

    let ((ok_pass, failed_pass, skipped_pass, order_calls), events, check_ins) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

            // Seed one due subscription and one stale (non-due) subscription so all 3 steps call Apple.
            api.set_status(
                Environment::Sandbox,
                "order-due",
                Ok(signed_status(
                    Environment::Sandbox,
                    "order-due",
                    "tx-order-due",
                    1,
                    1,
                    t0,
                    t_run + HOUR_MS / 2,
                    t0,
                )),
            );
            api.set_status(
                Environment::Sandbox,
                "order-stale",
                Ok(signed_status(
                    Environment::Sandbox,
                    "order-stale",
                    "tx-order-stale",
                    1,
                    1,
                    t0,
                    t_run + 20 * DAY_MS,
                    t0,
                )),
            );
            app_store
                .pull_for_sweep(&lineage(Environment::Sandbox, "order-due"))
                .await;
            app_store
                .pull_for_sweep(&lineage(Environment::Sandbox, "order-stale"))
                .await;
            api.take_calls();

            clock.set(t_run);
            let sweep = HourlySweep::new(ledger.clone(), app_store);
            let stop = CancellationToken::new();

            // 1. Clean hourly pass -> InProgress + Ok check-in, strict order: due -> drift -> history.
            let ok_pass = sweep.pass(&stop).await;
            let order_calls = api.take_calls();

            // 2. Failing hourly pass -> InProgress + Error check-in.
            api.on_history(|_, _, _| Err(ApiFailure::ServerError));
            let failed_pass = sweep.pass(&stop).await;

            // 3. Keyless door -> skipped cleanly, no check-in and no Sentry event.
            let keyless = door(&ledger, &clock, None);
            let skipped_pass = HourlySweep::new(ledger.clone(), keyless).pass(&stop).await;

            ledger.close().await;
            (ok_pass, failed_pass, skipped_pass, order_calls)
        }));

    assert!(!ok_pass.skipped && ok_pass.ok());
    assert!(!failed_pass.skipped && !failed_pass.ok());
    assert!(skipped_pass.skipped);
    assert_eq!(
        order_calls,
        [
            "status:sandbox:order-due",
            "status:sandbox:order-stale",
            "history:production",
            "history:sandbox",
        ]
    );
    // 2 pairs of check-ins (ok pass + failed pass); keyless pass emits none.
    assert_eq!(check_ins.len(), 4, "{check_ins:#?}");
    assert_eq!(check_ins[0].check_in_id, check_ins[1].check_in_id);
    assert_eq!(check_ins[2].check_in_id, check_ins[3].check_in_id);
    assert_eq!(check_ins[0].monitor_slug, HOURLY_MONITOR_SLUG);
    assert_eq!(check_ins[0].status, MonitorCheckInStatus::InProgress);
    assert_eq!(check_ins[1].status, MonitorCheckInStatus::Ok);
    assert_eq!(check_ins[2].status, MonitorCheckInStatus::InProgress);
    assert_eq!(check_ins[3].status, MonitorCheckInStatus::Error);
    assert_eq!(
        check_ins[0]
            .monitor_config
            .as_ref()
            .map(|c| c.schedule.clone()),
        Some(MonitorSchedule::Interval {
            value: 60,
            unit: MonitorIntervalUnit::Minute,
        })
    );
    // Only the failed history pass reported, one Issue for each environment that failed.
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.level,
                event.message.as_deref(),
                event.tags.get("code").map(String::as_str),
                event.tags.get("store_environment").map(String::as_str)
            ))
            .collect::<Vec<_>>(),
        [
            (
                sentry::Level::Error,
                Some("sweep.history"),
                Some("api_server_error"),
                Some("production")
            ),
            (
                sentry::Level::Error,
                Some("sweep.history"),
                Some("api_server_error"),
                Some("sandbox")
            ),
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_guards_pagination_loop_page_cap_api_outage_and_cancellation() {
    let t0 = 1_793_491_200_000_i64;
    let t_run = t0 + 8 * DAY_MS;

    let (
        (loop_pass, cap_pass, outage_due, outage_calls, cancelled_pass, cancelled_calls),
        events,
        _,
    ) = captured_sentry(with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let clock = Clock::at(t0);
        let api = FakeApi::new();
        let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

        // Seed 3 due subscriptions so we can verify `of_the_api()` short-circuits after the 1st.
        for id in ["outage-1", "outage-2", "outage-3"] {
            api.set_status(
                Environment::Sandbox,
                id,
                Ok(signed_status(
                    Environment::Sandbox,
                    id,
                    &format!("tx-{id}"),
                    1,
                    1,
                    t0,
                    t_run + HOUR_MS / 2,
                    t0,
                )),
            );
            app_store
                .pull_for_sweep(&lineage(Environment::Sandbox, id))
                .await;
        }
        clock.set(t_run);

        // 1. Seen-cursor pagination loop guard: tok-1 -> tok-2 -> tok-1.
        api.on_history(|env, _, cursor| {
            if env == Environment::Production {
                return Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                });
            }
            let next = match cursor {
                None => "tok-1",
                Some("tok-1") => "tok-2",
                Some("tok-2") => "tok-1",
                _ => unreachable!(),
            };
            Ok(NotificationHistoryPage {
                entries: Vec::new(),
                pagination_token: Some(next.to_owned()),
                has_more: true,
            })
        });
        let stop = CancellationToken::new();
        let loop_pass = HourlySweep::new(ledger.clone(), app_store.clone())
            .pass_history(&stop)
            .await;

        // 2. Strict page cap: infinite unique tokens stop at max_pages = 2 with truncated = true.
        let counter = Arc::new(AtomicI64::new(0));
        api.on_history(move |env, _, _| {
            if env == Environment::Production {
                return Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                });
            }
            let n = counter.fetch_add(1, Ordering::SeqCst);
            Ok(NotificationHistoryPage {
                entries: Vec::new(),
                pagination_token: Some(format!("unique-{n}")),
                has_more: true,
            })
        });
        let cap_pass = HourlySweep::new(ledger.clone(), app_store.clone())
            .with_max_pages(2)
            .pass_history(&stop)
            .await;

        // 3. `of_the_api()` (RateLimited) short-circuits sweep.due after 1 call instead of all 3.
        api.0.lock().unwrap().statuses.clear();
        api.fail_all_statuses(ApiFailure::RateLimited);
        api.take_calls();
        let outage_due = HourlySweep::new(ledger.clone(), app_store.clone())
            .pass_due(&stop)
            .await;
        let outage_calls = api.take_calls();

        // 4. Shutdown cancellation skips work with zero API calls.
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let cancelled_pass = HourlySweep::new(ledger.clone(), app_store)
            .pass(&cancelled)
            .await;
        let cancelled_calls = api.take_calls();

        ledger.close().await;
        (
            loop_pass,
            cap_pass,
            outage_due,
            outage_calls,
            cancelled_pass,
            cancelled_calls,
        )
    }));

    let loop_sb = loop_pass.environment(Environment::Sandbox).unwrap();
    assert_eq!(loop_sb.pages, 3);
    assert_eq!(loop_sb.failed, 1);
    assert_eq!(
        loop_sb.reported,
        vec![Reported {
            environment: Some(Environment::Sandbox),
            code: "pagination_loop",
            sqlstate: None,
        }]
    );

    let cap_sb = cap_pass.environment(Environment::Sandbox).unwrap();
    assert_eq!(cap_sb.pages, 2);
    assert!(cap_sb.truncated);
    assert_eq!(cap_sb.failed, 0);

    assert_eq!(outage_due.failed, 1);
    assert_eq!(outage_due.checked, 0);
    assert_eq!(outage_calls.len(), 1);

    assert!(cancelled_pass.skipped);
    assert!(cancelled_calls.is_empty());

    assert!(events.iter().any(|e| {
        e.message.as_deref() == Some("sweep.history")
            && e.tags.get("code").map(String::as_str) == Some("pagination_loop")
    }));
    assert!(events.iter().any(|e| {
        e.message.as_deref() == Some("sweep.due")
            && e.tags.get("code").map(String::as_str) == Some("api_rate_limited")
    }));
    assert!(events.iter().any(|e| {
        e.level == sentry::Level::Warning
            && e.message.as_deref() == Some("sweep.history")
            && e.tags.get("code").map(String::as_str) == Some("truncated")
    }));
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_history_watermark_survives_partial_page_failure_and_live_startup_notifications() {
    let t0 = 1_793_491_200_000_i64;
    let t_before_downtime = t0 + DAY_MS;
    let t_missed_1 = t_before_downtime + 2 * HOUR_MS;
    let t_missed_2 = t_before_downtime + 4 * HOUR_MS;
    let t_after_downtime = t_before_downtime + 12 * HOUR_MS;

    let (
        (
            partial_pass,
            watermark_after_partial,
            recovered_pass,
            watermark_after_recovery,
            requests,
            inbox_ids,
        ),
        events,
        _,
    ) = captured_sentry(with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let clock = Clock::at(t_after_downtime);
        let api = FakeApi::new();
        let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

        // Persisted watermark from before downtime.
        ledger
            .advance_history_watermark(
                Store::AppStore,
                Environment::Sandbox,
                domain::Instant::from_epoch_millis(t_before_downtime),
            )
            .await
            .unwrap();

        // A live notification arrives on startup BEFORE `pass_history` runs (high `inbox.received_at`).
        let live_payload = signed_test_notification(
            Environment::Sandbox,
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            t_after_downtime,
        );
        ledger
            .receive(Notification {
                store: Store::AppStore,
                id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".to_owned(),
                environment: Some(Environment::Sandbox),
                signed_payload: live_payload,
            })
            .await
            .unwrap();
        let mut conn = PgConnection::connect(&url).await.unwrap();
        sqlx::query("update inbox set received_at = $1")
            .bind(t_after_downtime)
            .execute(&mut conn)
            .await
            .unwrap();

        let page1_payload = signed_test_notification(
            Environment::Sandbox,
            "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
            t_missed_1,
        );
        let page2_payload = signed_test_notification(
            Environment::Sandbox,
            "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
            t_missed_2,
        );

        // Pass 1: page 1 inserts into `inbox`, then page 2 fails with 500 ServerError.
        let p1 = page1_payload.clone();
        api.on_history(move |env, _, cursor| {
            if env == Environment::Production {
                return Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                });
            }
            match cursor {
                None => Ok(NotificationHistoryPage {
                    entries: vec![NotificationHistoryEntry {
                        signed_payload: p1.clone(),
                        send_attempts: Vec::new(),
                    }],
                    pagination_token: Some("page-2".to_owned()),
                    has_more: true,
                }),
                Some("page-2") => Err(ApiFailure::ServerError),
                _ => unreachable!(),
            }
        });
        let sweep = HourlySweep::new(ledger.clone(), app_store);
        let stop = CancellationToken::new();
        let partial = sweep.pass_history(&stop).await;
        let wm_after_partial = ledger
            .history_synced_through(Store::AppStore, Environment::Sandbox)
            .await
            .unwrap();

        // Pass 2: page 2 now succeeds; watermark must NOT have advanced after pass 1, so pass 2 re-scans
        // from `t_before_downtime - 5m` and recovers page 2's notification, then advances watermark.
        let p1 = page1_payload.clone();
        let p2 = page2_payload.clone();
        api.on_history(move |env, _, cursor| {
            if env == Environment::Production {
                return Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                });
            }
            match cursor {
                None => Ok(NotificationHistoryPage {
                    entries: vec![NotificationHistoryEntry {
                        signed_payload: p1.clone(),
                        send_attempts: Vec::new(),
                    }],
                    pagination_token: Some("page-2".to_owned()),
                    has_more: true,
                }),
                Some("page-2") => Ok(NotificationHistoryPage {
                    entries: vec![NotificationHistoryEntry {
                        signed_payload: p2.clone(),
                        send_attempts: Vec::new(),
                    }],
                    pagination_token: None,
                    has_more: false,
                }),
                _ => unreachable!(),
            }
        });
        let recovered = sweep.pass_history(&stop).await;
        let wm_after_recovery = ledger
            .history_synced_through(Store::AppStore, Environment::Sandbox)
            .await
            .unwrap();
        let requests = api.take_history_requests();
        let inbox_ids: Vec<String> =
            sqlx::query_scalar("select notification_id from inbox order by notification_id")
                .fetch_all(&mut conn)
                .await
                .unwrap();
        ledger.close().await;
        (
            partial,
            wm_after_partial,
            recovered,
            wm_after_recovery,
            requests,
            inbox_ids,
        )
    }));

    assert!(!partial_pass.ok());
    assert_eq!(
        watermark_after_partial,
        Some(domain::Instant::from_epoch_millis(t_before_downtime))
    );
    assert!(recovered_pass.ok());
    assert_eq!(
        watermark_after_recovery,
        Some(domain::Instant::from_epoch_millis(t_after_downtime))
    );
    // Both passes scanned from `t_before_downtime - 5m`, ignoring the startup live notification's `received_at`.
    let sb_first_pages: Vec<i64> = requests
        .iter()
        .filter(|(env, _, cursor)| *env == Environment::Sandbox && cursor.is_none())
        .map(|(_, req, _)| req.start_date)
        .collect();
    assert_eq!(
        sb_first_pages,
        [
            t_before_downtime - 5 * 60_000,
            t_before_downtime - 5 * 60_000,
        ]
    );
    assert_eq!(
        inbox_ids,
        [
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
            "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
        ]
    );
    assert_eq!(events.len(), 1);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_isolates_api_outages_per_environment() {
    let t0 = 1_793_491_200_000_i64;
    let t_now = t0 + 30 * DAY_MS;

    let ((due_pass, due_calls, prod_state, history_pass), _, _) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

            // Seed 2 Sandbox due subscriptions and 1 Production due subscription.
            for id in ["sb-due-1", "sb-due-2"] {
                api.set_status(
                    Environment::Sandbox,
                    id,
                    Ok(signed_status(
                        Environment::Sandbox,
                        id,
                        &format!("tx-{id}"),
                        1,
                        0,
                        t0,
                        t_now - HOUR_MS,
                        t0,
                    )),
                );
                app_store
                    .pull_for_sweep(&lineage(Environment::Sandbox, id))
                    .await;
            }
            api.set_status(
                Environment::Production,
                "prod-due-1",
                Ok(signed_status(
                    Environment::Production,
                    "prod-due-1",
                    "tx-prod-due-1",
                    1,
                    0,
                    t0,
                    t_now - HOUR_MS,
                    t0,
                )),
            );
            app_store
                .pull_for_sweep(&lineage(Environment::Production, "prod-due-1"))
                .await;

            // Clear verified_at on both Sandbox rows so they sort BEFORE `prod-due-1` (NULLS FIRST!).
            let mut conn = PgConnection::connect(&url).await.unwrap();
            sqlx::query(
                "update subscriptions set verified_at = null where environment = 'sandbox'",
            )
            .execute(&mut conn)
            .await
            .unwrap();

            clock.set(t_now);
            // Sandbox returns 500 ServerError; Production returns expired status 2.
            api.set_status(
                Environment::Sandbox,
                "sb-due-1",
                Err(ApiFailure::ServerError),
            );
            api.set_status(
                Environment::Sandbox,
                "sb-due-2",
                Err(ApiFailure::ServerError),
            );
            api.set_status(
                Environment::Production,
                "prod-due-1",
                Ok(signed_status(
                    Environment::Production,
                    "prod-due-1",
                    "tx-prod-due-1",
                    2,
                    0,
                    t0,
                    t_now - HOUR_MS,
                    t_now,
                )),
            );
            api.take_calls();

            let sweep = HourlySweep::new(ledger.clone(), app_store.clone());
            let stop = CancellationToken::new();
            let due_pass = sweep.pass_due(&stop).await;
            let due_calls = api.take_calls();
            let prod_state = ledger
                .lineage(&lineage(Environment::Production, "prod-due-1"))
                .await
                .unwrap()
                .subscription
                .unwrap()
                .status
                .state;

            // In pass_history: Production returns 500 ServerError, Sandbox still runs and succeeds!
            api.on_history(|env, _, _| match env {
                Environment::Production => Err(ApiFailure::ServerError),
                Environment::Sandbox => Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                }),
            });
            let history_pass = sweep.pass_history(&stop).await;

            ledger.close().await;
            (due_pass, due_calls, prod_state, history_pass)
        }));

    // Sandbox failed once (and skipped sb-due-2), while Production still ran and settled prod-due-1!
    assert_eq!(due_pass.failed, 1);
    assert_eq!(due_pass.checked, 1);
    assert_eq!(due_pass.updated, 1);
    assert_eq!(due_calls.len(), 2);
    assert!(
        due_calls
            .iter()
            .any(|c| c == "status:production:prod-due-1")
    );
    assert!(matches!(prod_state, State::Expired(_)));

    // History ran Sandbox even though Production returned 500 ServerError.
    assert_eq!(history_pass.environments.len(), 2);
    assert!(
        !history_pass
            .environment(Environment::Production)
            .unwrap()
            .ok()
    );
    assert!(history_pass.environment(Environment::Sandbox).unwrap().ok());
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_history_truncation_alerts_sentry_fails_cron_monitor_and_holds_watermark() {
    let t0 = 1_793_491_200_000_i64;
    let t_run = t0 + DAY_MS;

    let ((hourly_pass, watermark), events, check_ins) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t_run);
            let api = FakeApi::new();
            let counter = Arc::new(AtomicI64::new(0));
            api.on_history(move |env, _, _| {
                if env == Environment::Production {
                    return Ok(NotificationHistoryPage {
                        entries: Vec::new(),
                        pagination_token: None,
                        has_more: false,
                    });
                }
                let n = counter.fetch_add(1, Ordering::SeqCst);
                Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: Some(format!("tok-{n}")),
                    has_more: true,
                })
            });
            let app_store = door(&ledger, &clock, Some(Arc::new(api)));
            let stop = CancellationToken::new();
            let hourly = HourlySweep::new(ledger.clone(), app_store)
                .with_max_pages(2)
                .pass(&stop)
                .await;
            let watermark = ledger
                .history_synced_through(Store::AppStore, Environment::Sandbox)
                .await
                .unwrap();
            ledger.close().await;
            (hourly, watermark)
        }));

    let sb = hourly_pass
        .history
        .environment(Environment::Sandbox)
        .unwrap();
    assert!(sb.truncated);
    assert!(!sb.ok());
    assert!(!hourly_pass.ok());
    // Seeded at `t_run - 24h`, never advanced to `t_run` because pass was truncated!
    assert_eq!(
        watermark,
        Some(domain::Instant::from_epoch_millis(t_run - DAY_MS))
    );
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0].level, sentry::Level::Warning);
    assert_eq!(events[0].message.as_deref(), Some("sweep.history"));
    assert_eq!(
        events[0].tags.get("code").map(String::as_str),
        Some("truncated")
    );
    assert_eq!(check_ins.len(), 2);
    assert_eq!(check_ins[0].status, MonitorCheckInStatus::InProgress);
    assert_eq!(check_ins[1].status, MonitorCheckInStatus::Error);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_history_refuses_wrong_environment_payload_without_storing() {
    let t0 = 1_793_491_200_000_i64;

    let ((history_pass, inbox_count, sub_count), events, _) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let sandbox_payload = signed_notification(
                Environment::Sandbox,
                "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
                "SUBSCRIBED",
                Some("INITIAL_BUY"),
                "9100000000000001",
                "9100000000000001",
                1,
                1,
                t0,
                t0 + 30 * DAY_MS,
                t0,
            );
            // Serve a Sandbox-signed notification inside Production's notification_history response.
            api.on_history(move |env, _, _| {
                if env == Environment::Production {
                    Ok(NotificationHistoryPage {
                        entries: vec![NotificationHistoryEntry {
                            signed_payload: sandbox_payload.clone(),
                            send_attempts: Vec::new(),
                        }],
                        pagination_token: None,
                        has_more: false,
                    })
                } else {
                    Ok(NotificationHistoryPage {
                        entries: Vec::new(),
                        pagination_token: None,
                        has_more: false,
                    })
                }
            });
            let app_store = door(&ledger, &clock, Some(Arc::new(api)));
            let stop = CancellationToken::new();
            let pass = HourlySweep::new(ledger.clone(), app_store)
                .pass_history(&stop)
                .await;

            let mut conn = PgConnection::connect(&url).await.unwrap();
            let inbox_count: i64 = sqlx::query_scalar("select count(*) from inbox")
                .fetch_one(&mut conn)
                .await
                .unwrap();
            let sub_count: i64 = sqlx::query_scalar("select count(*) from subscriptions")
                .fetch_one(&mut conn)
                .await
                .unwrap();
            ledger.close().await;
            (pass, inbox_count, sub_count)
        }));

    let prod = history_pass.environment(Environment::Production).unwrap();
    assert_eq!(prod.refused, 1);
    assert_eq!(prod.applied, 0);
    assert_eq!(
        prod.reported,
        vec![Reported {
            environment: Some(Environment::Production),
            code: "environment",
            sqlstate: None,
        }]
    );
    assert_eq!(inbox_count, 0);
    assert_eq!(sub_count, 0);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].tags.get("code").map(String::as_str),
        Some("environment")
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_reads_sandbox_history_while_production_refuses_the_key_before_release() {
    let t0 = 1_793_491_200_000_i64;
    let t_sweep = t0 + DAY_MS;

    let (logs, _guard) = CapturedLogs::start();
    let ((hourly_pass, calls, inbox_rows, sandbox_lineages), events, check_ins) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

            // A sandbox tester's subscription: the ledger holds no production one.
            api.set_status(
                Environment::Sandbox,
                "9200000000000001",
                Ok(signed_status(
                    Environment::Sandbox,
                    "9200000000000001",
                    "9200000000000001",
                    1,
                    1,
                    t0,
                    t0 + 30 * DAY_MS,
                    t0,
                )),
            );
            app_store
                .pull_for_sweep(&lineage(Environment::Sandbox, "9200000000000001"))
                .await;
            api.take_calls();

            clock.set(t_sweep);
            let purchase = signed_notification(
                Environment::Sandbox,
                "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee",
                "SUBSCRIBED",
                Some("INITIAL_BUY"),
                "9200000000000002",
                "9200000000000002",
                1,
                1,
                t0 + HOUR_MS,
                t0 + HOUR_MS + 30 * DAY_MS,
                t0 + HOUR_MS,
            );
            // Apple refuses an unreleased app's production API, and answers the same key in sandbox.
            api.on_history(move |env, _, _| match env {
                Environment::Production => Err(ApiFailure::Unauthorized),
                Environment::Sandbox => Ok(NotificationHistoryPage {
                    entries: vec![NotificationHistoryEntry {
                        signed_payload: purchase.clone(),
                        send_attempts: Vec::new(),
                    }],
                    pagination_token: None,
                    has_more: false,
                }),
            });
            let stop = CancellationToken::new();
            let hourly_pass = HourlySweep::new(ledger.clone(), app_store)
                .pass(&stop)
                .await;
            let calls = api.take_calls();

            let mut conn = PgConnection::connect(&url).await.unwrap();
            let inbox_rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
                "select notification_id, environment, outcome from inbox order by notification_id",
            )
            .fetch_all(&mut conn)
            .await
            .unwrap();
            let sandbox_lineages: Vec<(String, String)> = sqlx::query_as(
                "select environment, store_subscription_id from subscriptions \
                 order by store_subscription_id",
            )
            .fetch_all(&mut conn)
            .await
            .unwrap();
            ledger.close().await;
            (hourly_pass, calls, inbox_rows, sandbox_lineages)
        }));

    assert_eq!(calls, ["history:production", "history:sandbox"]);
    assert_eq!(
        inbox_rows,
        [(
            "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee".to_owned(),
            "sandbox".to_owned(),
            Some("applied".to_owned()),
        )]
    );
    assert_eq!(
        sandbox_lineages,
        [
            ("sandbox".to_owned(), "9200000000000001".to_owned()),
            ("sandbox".to_owned(), "9200000000000002".to_owned()),
        ]
    );
    let read = |environment, pages, applied| EnvironmentHistoryPass {
        environment,
        pages,
        fetched: applied,
        applied,
        settled: 0,
        duplicates: 0,
        awaiting: 0,
        refused: 0,
        failed: 0,
        truncated: false,
        reported: Vec::new(),
        unread: None,
        unreleased: false,
    };
    assert_eq!(
        hourly_pass,
        HourlyPass {
            skipped: false,
            due: DuePass::default(),
            drift: DriftPass::default(),
            history: HistoryPass {
                environments: vec![
                    EnvironmentHistoryPass {
                        unreleased: true,
                        ..read(Environment::Production, 0, 0)
                    },
                    read(Environment::Sandbox, 1, 1),
                ],
            },
            ..HourlyPass::default()
        }
    );
    assert!(hourly_pass.ok());
    assert_eq!(events.len(), 0, "{events:#?}");
    assert_eq!(
        check_ins
            .iter()
            .map(|check_in| check_in.status)
            .collect::<Vec<_>>(),
        [MonitorCheckInStatus::InProgress, MonitorCheckInStatus::Ok]
    );
    let history_lines: Vec<Value> = logs
        .lines("sweep.history")
        .into_iter()
        .map(|mut line| {
            let fields = line.as_object_mut().unwrap();
            assert!(fields.remove("timestamp").unwrap().is_string());
            assert!(fields.remove("duration_ms").unwrap().is_f64());
            line
        })
        .collect();
    assert_eq!(
        history_lines,
        [
            json!({
                "level": "INFO",
                "message": "sweep.history",
                "operation": "sweep.history",
                "store": "app_store",
                "store_environment": "production",
                "pages": 0,
                "fetched": 0,
                "code": "api_unauthorized",
            }),
            json!({
                "level": "INFO",
                "message": "sweep.history",
                "operation": "sweep.history",
                "store": "app_store",
                "store_environment": "sandbox",
                "pages": 1,
                "fetched": 1,
                "applied": 1,
            }),
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_reports_a_sandbox_401_and_a_production_401_as_two_issues_once_the_ledger_holds_a_production_subscription()
 {
    let t0 = 1_793_491_200_000_i64;
    let t_sweep = t0 + DAY_MS;

    let ((sandbox_refused, sandbox_calls, production_refused, production_calls), events, check_ins) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t_sweep);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));
            let sweep = HourlySweep::new(ledger.clone(), app_store.clone());
            let stop = CancellationToken::new();

            // Sandbox refuses the key: the key itself is refused, whatever production holds.
            api.on_history(|env, _, _| match env {
                Environment::Production => Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                }),
                Environment::Sandbox => Err(ApiFailure::Unauthorized),
            });
            let sandbox_refused = sweep.pass(&stop).await;
            let sandbox_calls = api.take_calls();

            // A production subscription the ledger holds, ended long since: the app is released, and a production
            // 401 means the key is refused.
            api.set_status(
                Environment::Production,
                "9300000000000001",
                Ok(signed_status(
                    Environment::Production,
                    "9300000000000001",
                    "9300000000000001",
                    2,
                    0,
                    t0 - 60 * DAY_MS,
                    t0 - 30 * DAY_MS,
                    t0,
                )),
            );
            app_store
                .pull_for_sweep(&lineage(Environment::Production, "9300000000000001"))
                .await;
            api.take_calls();
            api.on_history(|env, _, _| match env {
                Environment::Production => Err(ApiFailure::Unauthorized),
                Environment::Sandbox => Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                }),
            });
            // The same sweep again, within the interval its reports wait out: each environment is an Issue of its own,
            // and production's is reported though sandbox's was.
            let production_refused = sweep.pass(&stop).await;
            let production_calls = api.take_calls();

            ledger.close().await;
            (
                sandbox_refused,
                sandbox_calls,
                production_refused,
                production_calls,
            )
        }));

    let read = |environment| EnvironmentHistoryPass {
        environment,
        pages: 1,
        fetched: 0,
        applied: 0,
        settled: 0,
        duplicates: 0,
        awaiting: 0,
        refused: 0,
        failed: 0,
        truncated: false,
        reported: Vec::new(),
        unread: None,
        unreleased: false,
    };
    let refused = |environment| EnvironmentHistoryPass {
        pages: 0,
        failed: 1,
        reported: vec![Reported {
            environment: Some(environment),
            code: "api_unauthorized",
            sqlstate: None,
        }],
        ..read(environment)
    };
    let hourly = |environments| HourlyPass {
        skipped: false,
        due: DuePass::default(),
        drift: DriftPass::default(),
        history: HistoryPass { environments },
        ..HourlyPass::default()
    };
    assert_eq!(sandbox_calls, ["history:production", "history:sandbox"]);
    assert_eq!(
        sandbox_refused,
        hourly(vec![
            read(Environment::Production),
            refused(Environment::Sandbox)
        ])
    );
    assert!(!sandbox_refused.ok());
    assert_eq!(production_calls, ["history:production", "history:sandbox"]);
    assert_eq!(
        production_refused,
        hourly(vec![
            refused(Environment::Production),
            read(Environment::Sandbox)
        ])
    );
    assert!(!production_refused.ok());

    let issue = |environment: &str| {
        (
            sentry::Level::Error,
            Some("sweep.history".to_owned()),
            Some(environment.to_owned()),
            vec![
                "sweep.history".to_owned(),
                "api_unauthorized".to_owned(),
                environment.to_owned(),
            ],
        )
    };
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.level,
                event.message.clone(),
                event.tags.get("store_environment").cloned(),
                event
                    .fingerprint
                    .iter()
                    .map(|part| part.to_string())
                    .collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>(),
        [issue("sandbox"), issue("production")]
    );
    assert_eq!(
        check_ins
            .iter()
            .map(|check_in| check_in.status)
            .collect::<Vec<_>>(),
        [
            MonitorCheckInStatus::InProgress,
            MonitorCheckInStatus::Error,
            MonitorCheckInStatus::InProgress,
            MonitorCheckInStatus::Error,
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_due_pulls_sandbox_subscriptions_after_production_refuses_the_key() {
    let t0 = 1_793_491_200_000_i64;
    let t_now = t0 + 30 * DAY_MS;

    let ((due_pass, calls, sandbox_states), events, _) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

            for (environment, id) in [
                (Environment::Production, "prod-due"),
                (Environment::Sandbox, "sb-due-1"),
                (Environment::Sandbox, "sb-due-2"),
            ] {
                api.set_status(
                    environment,
                    id,
                    Ok(signed_status(
                        environment,
                        id,
                        &format!("tx-{id}"),
                        1,
                        0,
                        t0,
                        t_now - HOUR_MS,
                        t0,
                    )),
                );
                app_store.pull_for_sweep(&lineage(environment, id)).await;
            }
            // The production row is pulled first, so its 401 comes before any sandbox pull.
            let mut conn = PgConnection::connect(&url).await.unwrap();
            sqlx::query(
                "update subscriptions set verified_at = null where environment = 'production'",
            )
            .execute(&mut conn)
            .await
            .unwrap();

            clock.set(t_now);
            api.set_status(
                Environment::Production,
                "prod-due",
                Err(ApiFailure::Unauthorized),
            );
            for id in ["sb-due-1", "sb-due-2"] {
                api.set_status(
                    Environment::Sandbox,
                    id,
                    Ok(signed_status(
                        Environment::Sandbox,
                        id,
                        &format!("tx-{id}"),
                        2,
                        0,
                        t0,
                        t_now - HOUR_MS,
                        t_now,
                    )),
                );
            }
            api.take_calls();

            let stop = CancellationToken::new();
            let due_pass = HourlySweep::new(ledger.clone(), app_store)
                .pass_due(&stop)
                .await;
            let calls = api.take_calls();
            let mut sandbox_states = Vec::new();
            for id in ["sb-due-1", "sb-due-2"] {
                let held = ledger
                    .lineage(&lineage(Environment::Sandbox, id))
                    .await
                    .unwrap();
                sandbox_states.push(held.subscription.unwrap().status.state);
            }
            ledger.close().await;
            (due_pass, calls, sandbox_states)
        }));

    assert_eq!(calls[0], "status:production:prod-due");
    let mut sandbox_calls = calls[1..].to_vec();
    sandbox_calls.sort();
    assert_eq!(
        sandbox_calls,
        ["status:sandbox:sb-due-1", "status:sandbox:sb-due-2"]
    );
    assert_eq!(
        due_pass,
        DuePass {
            checked: 2,
            updated: 2,
            unchanged: 0,
            failed: 1,
            reported: vec![Reported {
                environment: Some(Environment::Production),
                code: "api_unauthorized",
                sqlstate: None,
            }],
            unread: None,
        }
    );
    assert!(
        sandbox_states
            .iter()
            .all(|state| matches!(state, State::Expired(_))),
        "{sandbox_states:?}"
    );
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.level,
                event.message.clone(),
                event.tags.get("code").cloned()
            ))
            .collect::<Vec<_>>(),
        [(
            sentry::Level::Error,
            Some("sweep.due".to_owned()),
            Some("api_unauthorized".to_owned())
        )]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn hint_sweep_writes_sandbox_hints_while_a_page_of_production_hints_meets_a_refused_key() {
    let t0 = 1_793_491_200_000_i64;

    let ((hint_pass, calls, still_owed), events, _) = captured_sentry(with_empty_database(
        async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));

            let mut owed: Vec<(Environment, String)> = (0..100)
                .map(|n| (Environment::Production, format!("prod-hinted-{n:03}")))
                .collect();
            owed.push((Environment::Sandbox, "sb-hinted".to_owned()));
            for (environment, id) in &owed {
                api.set_status(
                    *environment,
                    id,
                    Ok(signed_status(
                        *environment,
                        id,
                        &format!("tx-{id}"),
                        1,
                        1,
                        t0,
                        t0 + 30 * DAY_MS,
                        t0,
                    )),
                );
                app_store.pull_for_sweep(&lineage(*environment, id)).await;
            }
            // Each subscription owes the store its account's hint: a full page of production ones, all owed longer.
            let mut conn = PgConnection::connect(&url).await.unwrap();
            sqlx::query(
                "insert into store_hints (subscription_id, store, environment, store_subscription_id, account_id, \
                 owed_since) select id, store, environment, store_subscription_id, account_id, \
                 case when environment = 'production' then 1 else 2 end from subscriptions",
            )
            .execute(&mut conn)
            .await
            .unwrap();
            api.fail_tokens(Environment::Production, ApiFailure::Unauthorized);
            api.take_calls();

            let stop = CancellationToken::new();
            let hint_pass = StoreHintSweep::new(app_store).pass(&stop).await;
            let calls = api.take_calls();
            let still_owed: Vec<(String, i64)> = sqlx::query_as(
                "select environment, count(*) from store_hints group by environment order by environment",
            )
            .fetch_all(&mut conn)
            .await
            .unwrap();
            ledger.close().await;
            (hint_pass, calls, still_owed)
        },
    ));

    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls[0].starts_with("token:production:prod-hinted-"),
        "{calls:?}"
    );
    assert_eq!(calls[1], "token:sandbox:sb-hinted");
    assert_eq!(
        hint_pass,
        HintPass {
            written: 1,
            failed: 1,
            ..HintPass::default()
        }
    );
    assert_eq!(still_owed, [("production".to_owned(), 100)]);
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.level,
                event.message.clone(),
                event.tags.get("code").cloned()
            ))
            .collect::<Vec<_>>(),
        [(
            sentry::Level::Error,
            Some("store.hint".to_owned()),
            Some("api_unauthorized".to_owned())
        )]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_holds_the_production_watermark_at_its_seed_until_release_then_reads_from_it() {
    let t0 = 1_793_491_200_000_i64;
    let five_minutes = 5 * 60_000;

    // Three hourly passes while production refuses the key, then two once the app is released `released_after_days`
    // on: the production history each pass asked for and the watermark after it, relative to t0.
    let unreleased_then_released = async |released_after_days: i64| {
        with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));
            let sweep = HourlySweep::new(ledger.clone(), app_store);
            let stop = CancellationToken::new();
            let released = Arc::new(AtomicBool::new(false));
            let answers = released.clone();
            api.on_history(move |env, _, _| {
                if env == Environment::Production && !answers.load(Ordering::SeqCst) {
                    return Err(ApiFailure::Unauthorized);
                }
                Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                })
            });
            let release = released_after_days * DAY_MS;
            let mut watermarks = Vec::new();
            let mut oks = Vec::new();
            for at in [0, HOUR_MS, 2 * HOUR_MS, release, release + HOUR_MS] {
                released.store(at >= release, Ordering::SeqCst);
                clock.set(t0 + at);
                oks.push(sweep.pass(&stop).await.ok());
                let watermark = ledger
                    .history_synced_through(Store::AppStore, Environment::Production)
                    .await
                    .unwrap();
                watermarks.push(watermark.map(|through| through.epoch_millis() - t0));
            }
            let requests: Vec<(i64, i64)> = api
                .take_history_requests()
                .into_iter()
                .filter(|(env, _, _)| *env == Environment::Production)
                .map(|(_, request, _)| (request.start_date - t0, request.end_date - t0))
                .collect();
            ledger.close().await;
            (requests, watermarks, oks)
        })
        .await
    };
    let ((soon, late), events, check_ins) = captured_sentry(async {
        (
            unreleased_then_released(10).await,
            unreleased_then_released(200).await,
        )
    });

    // The first pass seeds the watermark a day back, and no unreleased pass moves it.
    let seed = -DAY_MS;
    let unreleased_requests = [
        (seed, 0),
        (seed - five_minutes, HOUR_MS),
        (seed - five_minutes, 2 * HOUR_MS),
    ];
    let release = 10 * DAY_MS;
    assert_eq!(
        soon,
        (
            [
                &unreleased_requests[..],
                &[
                    (seed - five_minutes, release),
                    (release - five_minutes, release + HOUR_MS),
                ],
            ]
            .concat(),
            vec![
                Some(seed),
                Some(seed),
                Some(seed),
                Some(release),
                Some(release + HOUR_MS)
            ],
            vec![true; 5],
        )
    );
    // Released past production's 180-day retention, the first read starts where Apple's history does.
    let release = 200 * DAY_MS;
    assert_eq!(
        late,
        (
            [
                &unreleased_requests[..],
                &[
                    (release - 180 * DAY_MS, release),
                    (release - five_minutes, release + HOUR_MS),
                ],
            ]
            .concat(),
            vec![
                Some(seed),
                Some(seed),
                Some(seed),
                Some(release),
                Some(release + HOUR_MS)
            ],
            vec![true; 5],
        )
    );
    assert_eq!(events.len(), 0, "{events:#?}");
    assert_eq!(
        check_ins
            .iter()
            .map(|check_in| check_in.status)
            .collect::<Vec<_>>(),
        [MonitorCheckInStatus::InProgress, MonitorCheckInStatus::Ok].repeat(10)
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn sweep_reports_a_production_401_met_after_apple_served_a_page() {
    let t0 = 1_793_491_200_000_i64;

    let ((hourly_pass, watermark), events, check_ins) =
        captured_sentry(with_empty_database(async |url| {
            let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
            let clock = Clock::at(t0);
            let api = FakeApi::new();
            let app_store = door(&ledger, &clock, Some(Arc::new(api.clone())));
            // Apple serves production's first page, so production answers this key, then refuses it on the second.
            api.on_history(|env, _, cursor| match (env, cursor) {
                (Environment::Production, None) => Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: Some("page-2".to_owned()),
                    has_more: true,
                }),
                (Environment::Production, Some(_)) => Err(ApiFailure::Unauthorized),
                (Environment::Sandbox, _) => Ok(NotificationHistoryPage {
                    entries: Vec::new(),
                    pagination_token: None,
                    has_more: false,
                }),
            });
            let stop = CancellationToken::new();
            let hourly_pass = HourlySweep::new(ledger.clone(), app_store)
                .pass(&stop)
                .await;
            let watermark = ledger
                .history_synced_through(Store::AppStore, Environment::Production)
                .await
                .unwrap();
            ledger.close().await;
            (hourly_pass, watermark)
        }));

    let read = |environment, pages| EnvironmentHistoryPass {
        environment,
        pages,
        fetched: 0,
        applied: 0,
        settled: 0,
        duplicates: 0,
        awaiting: 0,
        refused: 0,
        failed: 0,
        truncated: false,
        reported: Vec::new(),
        unread: None,
        unreleased: false,
    };
    assert_eq!(
        hourly_pass.history,
        HistoryPass {
            environments: vec![
                EnvironmentHistoryPass {
                    failed: 1,
                    reported: vec![Reported {
                        environment: Some(Environment::Production),
                        code: "api_unauthorized",
                        sqlstate: None,
                    }],
                    ..read(Environment::Production, 1)
                },
                read(Environment::Sandbox, 1),
            ],
        }
    );
    assert_eq!(
        watermark,
        Some(domain::Instant::from_epoch_millis(t0 - DAY_MS))
    );
    assert_eq!(
        events
            .iter()
            .map(|event| (
                event.level,
                event.message.clone(),
                event.tags.get("code").cloned()
            ))
            .collect::<Vec<_>>(),
        [(
            sentry::Level::Error,
            Some("sweep.history".to_owned()),
            Some("api_unauthorized".to_owned())
        )]
    );
    assert_eq!(
        check_ins
            .iter()
            .map(|check_in| check_in.status)
            .collect::<Vec<_>>(),
        [
            MonitorCheckInStatus::InProgress,
            MonitorCheckInStatus::Error
        ]
    );
}
