// Google Play's door through both listeners' own routers, and what the sweep does for it, over a ledger of its own and a
// played Google on a local port. Every test captures the lines it writes, none of which may name a purchase or an account,
// and the Sentry events it reports.

use std::env;
use std::io;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use app_store::verification::SignedDataVerifier;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use futures_util::FutureExt;
use play_store::developer_api::{DeveloperApi, Hosts};
use play_store::push::{PushIdentity, PushVerifier};
use play_store_test_google::{
    AUDIENCE, Google, PUSH_ACCOUNT, PUSH_SUBSCRIPTION, changed, claims, given_back, message, order,
    purchase,
};
use sentry::protocol::Event;
use serde_json::{Value, json};
use server::config::Config;
use server::internal;
use server::listeners::{Bounds, Listener};
use server::store_doors::{self, Acknowledged, AppStoreDoor, PlayStoreDoor};
use server::sweep::{AcknowledgementSweep, HourlySweep, InboxSweep, Pass};
use server::telemetry::json_lines;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::{Ledger, Transfer};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use tracing_subscriber::prelude::*;
use url::Url;
use uuid::Uuid;

// An empty database of its own beside the one SUBSCRIPTIONS_TEST_DATABASE_URL names in its path, dropped
// after the test whether or not it passed. The role there must be allowed to create databases.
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

#[derive(Clone)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Captured {
    // Every line written so far of the operations named, without what differs from run to run.
    fn take(&self, operations: &[&str]) -> Vec<Value> {
        let text = String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap();
        for secret in ["token-", "0b7f2c1e", "GPA.", "reader@", "Bearer"] {
            assert!(!text.contains(secret), "a line names {secret}: {text}");
        }
        text.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| {
                operations
                    .iter()
                    .any(|operation| line["operation"] == *operation)
            })
            .map(|mut line| {
                let fields = line.as_object_mut().unwrap();
                for varying in ["timestamp", "span", "duration_ms", "message", "owed_for_s"] {
                    fields.remove(varying);
                }
                line
            })
            .collect()
    }
}

// Runs a test over the service on one thread, answering what Sentry was told: each event's operation, code and level.
fn reported(test: impl AsyncFnOnce(Service)) -> Vec<(String, String, String)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let captured = Captured(Arc::new(Mutex::new(Vec::new())));
    let writer = captured.clone();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(json_lines(move || writer.clone())),
    );
    let events: Vec<Event<'static>> = sentry::test::with_captured_events(|| {
        runtime.block_on(with_empty_database(async |url| {
            test(Service::open(&url, captured.clone()).await).await;
        }));
    });
    captured.take(&[]);
    events
        .iter()
        .map(|event| {
            let tag = |name| event.tags.get(name).cloned().unwrap_or_default();
            (tag("operation"), tag("code"), event.level.to_string())
        })
        .collect()
}

struct Service {
    jane: &'static str,
    john: &'static str,
    ledger: Ledger,
    url: String,
    google: Google,
    door: PlayStoreDoor,
    app_store: AppStoreDoor,
    public: Router,
    internal: Router,
    clock: Arc<AtomicI64>,
    lines: Captured,
}

impl Service {
    async fn open(url: &str, lines: Captured) -> Service {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let google = Google::start().await;
        let clock = Arc::new(AtomicI64::new(day(0)));
        let hosts = Hosts::at(&google.address().parse().unwrap());
        let identity = PushIdentity {
            audience: AUDIENCE.to_owned(),
            service_account: PUSH_ACCOUNT.to_owned(),
            subscription: PUSH_SUBSCRIPTION.to_owned(),
        };
        let verifier = PushVerifier::new(identity, hosts.keys.clone());
        let api = DeveloperApi::new(google.key_file().parse().unwrap(), hosts, ticking(&clock));
        let door = PlayStoreDoor::new(ledger.clone(), verifier, Arc::new(api), ticking(&clock));
        let app_store = AppStoreDoor::new(
            ledger.clone(),
            SignedDataVerifier::windmill(SystemTime::now),
            None,
            ticking(&clock),
        );
        let (public, internal) = routers(&ledger, &app_store, Some(&door));
        Service {
            jane: "0b7f2c1e-1111-4a5b-8c6d-000000000001",
            john: "0b7f2c1e-2222-4a5b-8c6d-000000000002",
            ledger,
            url: url.to_owned(),
            google,
            door,
            app_store,
            public,
            internal,
            clock,
            lines,
        }
    }

    fn on_day(&self, number: i64) {
        self.clock.store(day(number), Ordering::SeqCst);
    }

    // A message as Google brings it; it is applied, and what it owes Google is said, before this returns.
    async fn told(&self, id: &str, notification: Value) -> StatusCode {
        let seconds = self.clock.load(Ordering::SeqCst) as u64 / 1000;
        let token = self.google.identity_token(&claims(seconds));
        let bearer = format!("Bearer {token}");
        self.posted(&message(id, notification), Some(&bearer)).await
    }

    async fn posted(&self, body: &str, authorization: Option<&str>) -> StatusCode {
        let mut request = Request::post("/v1/stores/play-store/notifications");
        if let Some(authorization) = authorization {
            request = request.header("authorization", authorization);
        }
        let response = self
            .public
            .clone()
            .oneshot(request.body(Body::from(body.to_owned())).unwrap())
            .await
            .unwrap();
        self.settle().await;
        response.status()
    }

    async fn settle(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.door.deliveries_under_way() > 0 {
            assert!(Instant::now() < deadline, "the door is still at work");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn claimed(&self, account: &str, token: &str) -> (StatusCode, Value) {
        let body = json!({ "accountId": account, "purchaseToken": token });
        let answer = self
            .asked("POST", "/internal/v1/play-store/claims", &body)
            .await;
        self.settle().await;
        answer
    }

    async fn asked(&self, method: &str, path: &str, body: &Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", "Bearer 5d0c3a9e8f7b6a5d4c3b2a1f0e9d8c7b")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = self.internal.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    // Each subscription the ledger holds: the purchase that names it, whose it is, how it stands and until when it opens
    // the door, and how it ended.
    async fn standing(&self) -> Vec<String> {
        let mut connection = PgConnection::connect(&self.url).await.unwrap();
        let rows: Vec<(String, Option<String>, Uuid)> = sqlx::query_as(
            "select store_subscription_id, account_id::text, id from subscriptions order by store_subscription_id collate \"C\"",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let mut standing = Vec::new();
        for (token, account, id) in rows {
            let subscription = self.ledger.subscription(id).await.unwrap().unwrap();
            let whose = match account.as_deref() {
                Some(account) if account == self.jane => "Jane's",
                Some(account) if account == self.john => "John's",
                Some(account) => panic!("nobody here is {account}"),
                None => "nobody's",
            };
            let state = &subscription.status.state;
            let how = state
                .ending()
                .map(|ending| format!(" ({})", ending.reason.name()))
                .unwrap_or_default();
            let until = subscription
                .access_until()
                .map(|until| {
                    format!(
                        " until day {}",
                        (until.epoch_millis() - day(0)) / 86_400_000
                    )
                })
                .unwrap_or_default();
            let renews = match subscription.status.renewal.auto_renew {
                true => ", renews",
                false => "",
            };
            standing.push(format!(
                "{token}: {whose}, {}{how}{until}{renews}",
                state.name()
            ));
        }
        standing
    }

    async fn events(&self) -> Vec<&'static str> {
        let feed = self.ledger.feed(0, 500).await.unwrap();
        feed.entries
            .iter()
            .map(|entry| entry.event.kind.name())
            .collect()
    }

    // How each message the inbox holds came out, unsettled where it did not.
    async fn inbox(&self) -> Vec<(String, String)> {
        let mut connection = PgConnection::connect(&self.url).await.unwrap();
        sqlx::query_as(
            "select notification_id, coalesce(outcome, 'unsettled') from inbox order by notification_id",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap()
    }

    async fn sql(&self, statement: &'static str) {
        let mut connection = PgConnection::connect(&self.url).await.unwrap();
        connection.execute(statement).await.unwrap();
    }

    async fn inbox_swept(&self) -> Pass {
        let sweep = InboxSweep::new(self.ledger.clone(), self.app_store.clone())
            .with_play_store(Some(self.door.clone()));
        let stop = CancellationToken::new();
        let pass = tokio::time::timeout(Duration::from_secs(20), sweep.pass(&stop))
            .await
            .expect("a pass over a few messages ends");
        self.settle().await;
        pass
    }

    fn hourly(&self) -> HourlySweep {
        HourlySweep::new(self.ledger.clone(), self.app_store.clone())
            .with_play_store(Some(self.door.clone()))
    }

    // The purchases Google was told of, and whom each was told to be.
    fn acknowledged(&self) -> Vec<(String, Value)> {
        self.google
            .acknowledged()
            .into_iter()
            .map(|taken| {
                let token = taken["token"].as_str().unwrap().to_owned();
                (token, taken["named"].clone())
            })
            .collect()
    }

    // A month of Windmill One bought on a day and paid by an order of its own.
    fn sold(&self, token: &str, from: i64) -> Value {
        let order_id = format!("GPA.{token}");
        let end = from + 30;
        self.google
            .holds_order(order(&order_id, token, &date(from), &date(end)));
        let sold = purchase(&date(from), &date(end), &order_id);
        self.google.holds(token, sold.clone());
        sold
    }

    fn paid_on(&self, token: &str, purchase: &Value, from: i64) -> Value {
        let order_id = format!("GPA.{token}..{from}");
        let end = from + 30;
        self.google
            .holds_order(order(&order_id, token, &date(from), &date(end)));
        let mut renewed = purchase.clone();
        renewed["lineItems"][0]["expiryTime"] = json!(date(end));
        renewed["lineItems"][0]["latestSuccessfulOrderId"] = json!(order_id);
        self.google.holds(token, renewed.clone());
        renewed
    }
}

fn routers(
    ledger: &Ledger,
    app_store: &AppStoreDoor,
    play_store: Option<&PlayStoreDoor>,
) -> (Router, Router) {
    let config = Config::from_environment(|variable| match variable {
        "SUBSCRIPTIONS_PUBLIC_ADDRESS" => Some("127.0.0.1:8082".to_owned()),
        "SUBSCRIPTIONS_INTERNAL_ADDRESS" => Some("127.0.0.1:8083".to_owned()),
        "SUBSCRIPTIONS_DATABASE_URL" => Some("postgresql://ledger@127.0.0.1:1/ledger".to_owned()),
        "SENTRY_ENVIRONMENT" => Some("test".to_owned()),
        "SUBSCRIPTIONS_INTERNAL_TOKEN" => Some("5d0c3a9e8f7b6a5d4c3b2a1f0e9d8c7b".to_owned()),
        _ => None,
    })
    .unwrap();
    let public = Listener::Public.router(
        &config,
        ledger.clone(),
        store_doors::router(app_store.clone(), play_store.cloned()),
        Bounds::default(),
    );
    let internal = Listener::Internal.router(
        &config,
        ledger.clone(),
        internal::doors(
            config.internal_token.clone(),
            ledger.clone(),
            store_doors::internal_router(app_store.clone(), play_store.cloned()),
        ),
        Listener::Internal.bounds(),
    );
    (public, internal)
}

// A clock that goes on by a millisecond each time it is read, as no two readings are at one moment.
fn ticking(clock: &Arc<AtomicI64>) -> impl Fn() -> SystemTime + Send + Sync + 'static {
    let clock = clock.clone();
    move || UNIX_EPOCH + Duration::from_millis(clock.fetch_add(1, Ordering::SeqCst) as u64)
}

fn day(number: i64) -> i64 {
    1_794_614_400_000 + number * 86_400_000
}

fn date(number: i64) -> String {
    let days_in_november = 30 - 14;
    let days_in_december = days_in_november + 31;
    let days_in_january = days_in_december + 31;
    let days_in_february = days_in_january + 28;
    let (month, date) = match number {
        _ if number <= days_in_november => ("2026-11", 14 + number),
        _ if number <= days_in_december => ("2026-12", number - days_in_november),
        _ if number <= days_in_january => ("2027-01", number - days_in_december),
        _ if number <= days_in_february => ("2027-02", number - days_in_january),
        _ => ("2027-03", number - days_in_february),
    };
    format!("{month}-{date:02}T00:00:00Z")
}

fn with(purchase: &Value, fields: Value) -> Value {
    let mut changed = purchase.clone();
    for (name, value) in fields.as_object().unwrap() {
        changed[name] = value.clone();
    }
    changed
}

fn in_state(purchase: &Value, state: &str) -> Value {
    let state = format!("SUBSCRIPTION_STATE_{state}");
    with(purchase, json!({ "subscriptionState": state }))
}

fn until(mut purchase: Value, number: i64) -> Value {
    purchase["lineItems"][0]["expiryTime"] = json!(date(number));
    purchase
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_purchase_is_claimed_acknowledged_and_renewed_by_its_messages() {
    let events = reported(async |service| {
        let sold = service.sold("token-1", 0);

        assert_eq!(service.told("1", changed("token-1")).await, StatusCode::OK);
        assert_eq!(
            service.standing().await,
            ["token-1: nobody's, active until day 31, renews"]
        );
        assert_eq!(service.acknowledged(), [], "nobody's yet");

        let (status, first_claim) = service.claimed(service.jane, "token-1").await;
        let subscription_id =
            first_claim["entitlement"]["production"]["governing"]["subscriptionId"].clone();
        assert!(Uuid::parse_str(subscription_id.as_str().unwrap()).is_ok());
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            first_claim,
            json!({
                "seq": 4,
                "entitlement": {
                    "accountId": service.jane,
                    "production": {
                        "plan": "windmill_one",
                        "accessUntil": day(31),
                        "governing": {
                            "subscriptionId": subscription_id,
                            "store": "play_store",
                            "state": "active",
                            "startedAt": day(0),
                            "currentPeriod": { "start": day(0), "end": day(30) },
                            "accessUntil": day(31),
                            "autoRenew": true,
                            "nextChargeAt": day(30),
                            "nextCharge": { "amount": "12.00", "currency": "USD" },
                            "nextProductId": null,
                            "cancelRequestedAt": null,
                            "paymentFailedAt": null,
                            "graceEndsAt": null,
                            "pauseScheduledFor": null,
                            "pausedAt": null,
                            "resumesAt": null,
                            "offerKind": null,
                            "offerEndsAt": null,
                            "endedAt": null,
                            "endReason": null,
                        },
                        "others": [],
                    },
                    "sandbox": { "plan": null, "accessUntil": null, "governing": null, "others": [] },
                },
            })
        );
        assert_eq!(service.acknowledged(), [("token-1".to_owned(), json!({}))]);
        assert_eq!(
            service.claimed(service.jane, "token-1").await,
            (StatusCode::OK, first_claim)
        );

        service.on_day(30);
        let acknowledged = with(
            &sold,
            json!({ "acknowledgementState": "ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED" }),
        );
        service.paid_on("token-1", &acknowledged, 30);
        service.told("2", changed("token-1")).await;
        service.told("2", changed("token-1")).await;

        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 61, renews"]
        );
        assert_eq!(
            service.events().await,
            [
                "started",
                "period_recorded",
                "bound",
                "period_recorded",
                "renewed",
                "period_recorded"
            ]
        );
        assert_eq!(service.acknowledged().len(), 1);
        assert_eq!(
            service
                .lines
                .take(&["store.notification", "store.claim", "store.acknowledgement"]),
            [
                json!({
                    "level": "INFO", "operation": "store.notification", "store": "play_store",
                    "outcome": "applied", "answered": 200, "redelivered": false, "events": 2,
                }),
                json!({
                    "level": "INFO", "operation": "store.claim", "store": "play_store",
                    "store_environment": "production", "outcome": "applied", "answered": 200, "events": 2,
                }),
                json!({
                    "level": "INFO", "operation": "store.acknowledgement", "store": "play_store",
                    "store_environment": "production", "outcome": "acknowledged",
                }),
                json!({
                    "level": "INFO", "operation": "store.claim", "store": "play_store",
                    "store_environment": "production", "outcome": "applied", "answered": 200, "events": 0,
                }),
                json!({
                    "level": "INFO", "operation": "store.notification", "store": "play_store",
                    "outcome": "applied", "answered": 200, "redelivered": false, "events": 2,
                }),
                json!({
                    "level": "INFO", "operation": "store.notification", "store": "play_store",
                    "outcome": "duplicate", "answered": 200, "redelivered": true,
                }),
            ]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_plan_stands_as_google_says_through_trouble_pauses_and_second_thoughts() {
    let events = reported(async |service| {
        let sold = service.sold("token-1", 0);
        service.claimed(service.jane, "token-1").await;
        let mut stood = Vec::new();
        let mut number = 0;
        let mut at = async |on_day: i64, purchase: Value| {
            number += 1;
            service.on_day(on_day);
            service.google.holds("token-1", purchase);
            service.told(&number.to_string(), changed("token-1")).await;
            stood.push(service.standing().await.remove(0));
        };
        let auto_resume = json!({ "pausedStateContext": { "autoResumeTime": date(90) } });
        let cancelled = json!({
            "canceledStateContext": { "userInitiatedCancellation": { "cancelTime": date(65) } }
        });

        at(31, until(in_state(&sold, "IN_GRACE_PERIOD"), 37)).await;
        at(37, until(in_state(&sold, "ON_HOLD"), 37)).await;
        let recovered = service.paid_on("token-1", &sold, 40);
        at(40, recovered.clone()).await;
        at(
            70,
            with(
                &in_state(&until(recovered.clone(), 90), "PAUSED"),
                auto_resume,
            ),
        )
        .await;
        let resumed = service.paid_on("token-1", &sold, 72);
        at(72, resumed.clone()).await;
        at(73, with(&in_state(&resumed, "CANCELED"), cancelled.clone())).await;
        at(74, resumed.clone()).await;
        at(75, with(&in_state(&resumed, "CANCELED"), cancelled.clone())).await;
        at(103, with(&in_state(&resumed, "EXPIRED"), cancelled)).await;

        assert_eq!(
            stood,
            [
                "token-1: Jane's, grace until day 37, renews",
                "token-1: Jane's, on_hold, renews",
                "token-1: Jane's, active until day 71, renews",
                "token-1: Jane's, paused, renews",
                "token-1: Jane's, active until day 103, renews",
                "token-1: Jane's, active until day 102",
                "token-1: Jane's, active until day 103, renews",
                "token-1: Jane's, active until day 102",
                "token-1: Jane's, expired (cancelled)",
            ]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn money_given_back_ends_the_plan_and_an_older_month_s_refund_marks_that_month_alone() {
    let events = reported(async |service| {
        let refunded = |token: &str, from: i64, reason: &str| {
            let mut refunded = order(
                &format!("GPA.{token}"),
                token,
                &date(from),
                &date(from + 30),
            );
            refunded["state"] = json!("REFUNDED");
            refunded["orderHistory"]["refundEvent"] =
                json!({ "eventTime": date(35), "refundReason": reason });
            refunded
        };
        for token in ["token-1", "token-2"] {
            let sold = service.sold(token, 0);
            service.claimed(service.jane, token).await;
            service.paid_on(token, &sold, 30);
        }

        // The first month's money, once the second is paid: the plan goes on.
        service.on_day(35);
        service.google.holds_order(refunded("token-1", 0, "OTHER"));
        service
            .told("1", given_back("token-1", "GPA.token-1"))
            .await;
        let after_the_older_month = service.standing().await.remove(0);

        // The running month's, by the person's bank, with the plan taken away.
        service.on_day(36);
        let mut charged_back = refunded("token-2", 30, "CHARGEBACK");
        charged_back["orderId"] = json!("GPA.token-2..30");
        service.google.holds_order(charged_back);
        let taken_away = until(
            in_state(&purchase(&date(0), &date(60), "GPA.token-2..30"), "EXPIRED"),
            35,
        );
        service.google.holds("token-2", taken_away);
        service
            .told("2", given_back("token-2", "GPA.token-2..30"))
            .await;

        assert_eq!(
            after_the_older_month,
            "token-1: Jane's, active until day 61, renews"
        );
        assert_eq!(
            service.standing().await,
            [
                "token-1: Jane's, active until day 61, renews",
                "token-2: Jane's, revoked (chargeback)",
            ]
        );
        assert_eq!(
            service.events().await.split_off(6),
            [
                "renewed",
                "period_refunded",
                "period_recorded",
                "renewed",
                "renewal_turned_off",
                "period_recorded",
                "revoked"
            ]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_plan_bought_again_before_its_end_goes_on_and_after_it_begins_anew() {
    let events = reported(async |service| {
        let sold = service.sold("token-1", 0);
        service.claimed(service.jane, "token-1").await;

        // Bought again while the first one runs out: Google links the two and ends the first for it.
        service.on_day(10);
        let again = service.sold("token-2", 10);
        service.google.holds(
            "token-2",
            with(&again, json!({ "linkedPurchaseToken": "token-1" })),
        );
        service.google.holds(
            "token-1",
            with(
                &in_state(&until(sold, 10), "EXPIRED"),
                json!({ "canceledStateContext": { "replacementCancellation": {} } }),
            ),
        );
        service.told("1", changed("token-2")).await;
        // The first one's own message comes after, and changes nothing.
        service.told("2", changed("token-1")).await;
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 41, renews"]
        );

        // Bought by John after its end, on the same phone: another plan, of whoever the app names at it.
        service.on_day(50);
        service.google.holds(
            "token-2",
            in_state(&purchase(&date(10), &date(40), "GPA.token-2"), "EXPIRED"),
        );
        service.told("3", changed("token-2")).await;
        let anew = service.sold("token-3", 50);
        let named = json!({ "externalAccountIdentifiers": { "obfuscatedExternalAccountId": service.john } });
        service.google.holds("token-3", with(&anew, named));
        service.told("4", changed("token-3")).await;

        assert_eq!(
            service.standing().await,
            [
                "token-1: Jane's, expired (unknown)",
                "token-3: John's, active until day 81, renews",
            ]
        );
        assert_eq!(
            service.acknowledged(),
            ["token-1", "token-2", "token-3"].map(|token| (token.to_owned(), json!({})))
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_plan_taken_up_again_in_google_play_itself_is_its_buyer_s_though_no_app_was_open() {
    let events = reported(async |service| {
        let ended = |token: &str| {
            in_state(
                &purchase(&date(0), &date(30), &format!("GPA.{token}")),
                "EXPIRED",
            )
        };
        let bought_again = |token: &str, after: &str, account: Option<&str>| {
            let mut context = json!({ "expiredPurchaseToken": after });
            if let Some(account) = account {
                context["expiredExternalAccountIdentifiers"] =
                    json!({ "obfuscatedExternalAccountId": account });
            }
            let sold = service.sold(token, 40);
            service.google.holds(
                token,
                with(&sold, json!({ "outOfAppPurchaseContext": context })),
            );
        };
        // Jane claimed hers, and the app had named nobody at it.
        service.sold("token-janes", 0);
        service.claimed(service.jane, "token-janes").await;
        service.on_day(40);
        service.google.holds("token-janes", ended("token-janes"));
        service.told("1", changed("token-janes")).await;

        bought_again("token-janes-again", "token-janes", None);
        service.told("2", changed("token-janes-again")).await;
        // John's ended before the ledger heard of it: only Google tells whom the app had named.
        bought_again("token-johns-again", "token-johns", Some(service.john));
        service.told("3", changed("token-johns-again")).await;

        let standing = [
            "token-janes: Jane's, expired (unknown)",
            "token-janes-again: Jane's, active until day 71, renews",
            "token-johns-again: John's, active until day 71, renews",
        ];
        assert_eq!(service.standing().await, standing);
        let named =
            |account: &str| json!({ "externalAccountIds": { "obfuscatedAccountId": account } });
        assert_eq!(
            service.acknowledged(),
            [
                ("token-janes".to_owned(), json!({})),
                ("token-janes-again".to_owned(), named(service.jane)),
                ("token-johns-again".to_owned(), named(service.john)),
            ]
        );

        // Google says it no longer once the purchase is acknowledged, and a second reading takes nothing away.
        service.told("4", changed("token-janes-again")).await;
        service.told("5", changed("token-johns-again")).await;
        assert_eq!(service.standing().await, standing);
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn an_erased_account_gets_nothing_back_by_a_renewal_a_claim_or_a_plan_bought_again() {
    let events = reported(async |service| {
        let named = json!({ "externalAccountIdentifiers": { "obfuscatedExternalAccountId": service.jane } });
        let sold = with(&service.sold("token-1", 0), named);
        service.google.holds("token-1", sold.clone());
        service.told("1", changed("token-1")).await;
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 31, renews"]
        );

        let erased = service
            .asked(
                "DELETE",
                &format!("/internal/v1/accounts/{}", service.jane),
                &Value::Null,
            )
            .await;
        assert_eq!(erased.0, StatusCode::NO_CONTENT);
        service.on_day(30);
        service.paid_on("token-1", &sold, 30);
        service.told("2", changed("token-1")).await;

        service.on_day(65);
        service.google.holds("token-1", in_state(&sold, "EXPIRED"));
        service.told("3", changed("token-1")).await;
        let again = service.sold("token-2", 65);
        let context = json!({
            "expiredPurchaseToken": "token-1",
            "expiredExternalAccountIdentifiers": { "obfuscatedExternalAccountId": service.jane },
        });
        service.google.holds(
            "token-2",
            with(&again, json!({ "outOfAppPurchaseContext": context })),
        );
        service.told("4", changed("token-2")).await;

        assert_eq!(
            service.claimed(service.jane, "token-2").await,
            (StatusCode::CONFLICT, json!({ "code": "account_erased" }))
        );
        assert_eq!(
            service.standing().await,
            [
                "token-1: nobody's, expired (unknown)",
                "token-2: nobody's, active until day 96, renews",
            ]
        );
        assert_eq!(service.acknowledged(), [("token-1".to_owned(), json!({}))]);
        assert_eq!(
            service.events().await,
            [
                "started",
                "bound",
                "period_recorded",
                "unbound",
                "renewed",
                "period_recorded",
                "renewal_turned_off",
                "expired",
                "started",
                "period_recorded",
            ]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn an_operator_s_transfer_holds_through_the_next_readings_and_a_plan_bought_again() {
    let events = reported(async |service| {
        let named = json!({ "externalAccountIdentifiers": { "obfuscatedExternalAccountId": service.jane } });
        let sold = with(&service.sold("token-1", 0), named);
        service.google.holds("token-1", sold.clone());
        service.told("1", changed("token-1")).await;
        let governing = service
            .asked(
                "GET",
                &format!("/internal/v1/accounts/{}", service.jane),
                &Value::Null,
            )
            .await
            .1["entitlement"]["production"]["governing"]["subscriptionId"]
            .clone();
        let subscription_id = Uuid::parse_str(governing.as_str().unwrap()).unwrap();

        let john = Uuid::parse_str(service.john).unwrap();
        let transferred = service
            .ledger
            .transfer_binding(subscription_id, john)
            .await
            .unwrap();
        assert!(matches!(transferred, Transfer::Transferred { .. }));
        service.told("2", changed("token-1")).await;
        service.on_day(40);
        service.google.holds("token-1", in_state(&sold, "EXPIRED"));
        let again = service.sold("token-2", 40);
        let context = json!({
            "expiredPurchaseToken": "token-1",
            "expiredExternalAccountIdentifiers": { "obfuscatedExternalAccountId": service.jane },
        });
        service.google.holds(
            "token-2",
            with(&again, json!({ "outOfAppPurchaseContext": context })),
        );
        service.told("3", changed("token-2")).await;
        service.told("4", changed("token-1")).await;

        assert_eq!(
            service.standing().await,
            [
                "token-1: John's, expired (unknown)",
                "token-2: John's, active until day 71, renews",
            ]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_claim_is_refused_for_what_the_person_does_not_hold_and_waits_for_a_payment() {
    let events = reported(async |service| {
        service.sold("token-1", 0);
        service.claimed(service.jane, "token-1").await;
        let sold = service.sold("token-2", 0);
        service.google.holds("token-2", in_state(&sold, "PENDING"));
        let given_up = in_state(&sold, "PENDING_PURCHASE_CANCELED");
        service.google.holds("token-3", given_up);
        service.told("1", changed("token-2")).await;

        let refusals = [
            service.claimed(service.john, "token-1").await,
            service.claimed(service.john, "token-2").await,
            service.claimed(service.john, "token-3").await,
            service.claimed(service.john, "token-nobody-has").await,
            service.claimed(service.john, "").await,
            service.claimed("John", "token-1").await,
            service
                .asked(
                    "POST",
                    "/internal/v1/play-store/claims",
                    &json!({ "accountId": service.john }),
                )
                .await,
        ];
        assert_eq!(
            refusals
                .map(|(status, body)| (status.as_u16(), body["code"].as_str().unwrap().to_owned())),
            [
                (409, "bound_to_another_account"),
                (409, "purchase_pending"),
                (400, "invalid_transaction"),
                (400, "invalid_transaction"),
                (400, "invalid_transaction"),
                (400, "invalid_account_id"),
                (400, "invalid_request"),
            ]
            .map(|(status, code)| (status, code.to_owned()))
        );
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 31, renews"]
        );

        service.google.holds("token-2", sold);
        assert_eq!(
            service.claimed(service.john, "token-2").await.0,
            StatusCode::OK
        );
        assert_eq!(
            service.standing().await,
            [
                "token-1: Jane's, active until day 31, renews",
                "token-2: John's, active until day 31, renews",
            ]
        );
        assert_eq!(
            service.inbox().await,
            [("1".to_owned(), "play_unpaid".to_owned())]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn while_google_lets_us_in_no_more_nothing_is_lost_and_nothing_is_asked_twice_in_a_pass() {
    let events = reported(async |service| {
        for token in ["token-1", "token-2", "token-3"] {
            service.sold(token, 0);
        }
        service.claimed(service.jane, "token-1").await;

        // The app moved to an account that has not let our service account in.
        service.google.refuses("/purchases", StatusCode::FORBIDDEN);
        service.google.asked();
        assert_eq!(service.told("1", changed("token-2")).await, StatusCode::OK);
        assert_eq!(service.told("2", changed("token-3")).await, StatusCode::OK);
        assert_eq!(
            service.claimed(service.john, "token-2").await,
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({ "code": "store_unavailable" })
            )
        );
        service.google.asked();
        service.sql("update inbox set next_attempt_at = 0").await;
        let refused = service.inbox_swept().await;
        assert_eq!((refused.store_unavailable, refused.applied), (2, 0));
        assert_eq!(service.google.asked(), ["/purchases/token-2"]);

        service.on_day(31);
        let hourly = service.hourly().pass(&CancellationToken::new()).await;
        assert_eq!(
            (hourly.play_store_due.failed, hourly.play_store_due.checked),
            (1, 0)
        );
        assert!(!hourly.ok());
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 31, renews"]
        );

        service.google.refuses_nothing();
        service.on_day(1);
        service.sql("update inbox set next_attempt_at = 0").await;
        assert_eq!(service.inbox_swept().await.applied, 2);
        assert_eq!(
            service.claimed(service.john, "token-2").await.0,
            StatusCode::OK
        );
        assert_eq!(
            service.standing().await,
            [
                "token-1: Jane's, active until day 31, renews",
                "token-2: John's, active until day 31, renews",
                "token-3: nobody's, active until day 31, renews",
            ]
        );
    });
    let forbidden = |operation: &str| {
        (
            operation.to_owned(),
            "play_api_forbidden".to_owned(),
            "error".to_owned(),
        )
    };
    assert_eq!(
        events,
        [
            forbidden("store.notification"),
            forbidden("store.claim"),
            forbidden("sweep.inbox"),
            forbidden("sweep.due"),
            forbidden("sweep.drift"),
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn the_hourly_pass_asks_a_google_that_is_down_once_and_is_not_well() {
    let events = reported(async |service| {
        for token in ["token-1", "token-2"] {
            service.sold(token, 0);
        }
        service.on_day(28);
        service.claimed(service.jane, "token-1").await;
        service.claimed(service.john, "token-2").await;

        // Both are due, and nobody has to look for what was missed yet.
        service.on_day(31);
        service.google.refuses("/purchases", StatusCode::FORBIDDEN);
        service.google.asked();
        let hourly = service.hourly().pass(&CancellationToken::new()).await;

        assert_eq!(service.google.asked(), ["/token", "/purchases/token-1"]);
        assert_eq!(
            (hourly.play_store_due.failed, hourly.play_store_drift.failed),
            (1, 0)
        );
        assert!(!hourly.ok());
    });
    assert_eq!(
        events,
        [(
            "sweep.due".to_owned(),
            "play_api_forbidden".to_owned(),
            "error".to_owned()
        )]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_reading_is_as_old_as_its_question() {
    let events = reported(async |service| {
        service.sold("token-1", 0);
        service.on_day(1);
        service.google.answers_at(&service.clock, day(2));
        service.claimed(service.jane, "token-1").await;

        let mut connection = PgConnection::connect(&service.url).await.unwrap();
        let read_at: i64 = sqlx::query_scalar("select verified_at from subscriptions")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!((read_at - day(0)) / 86_400_000, 1);
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn an_acknowledgement_that_did_not_reach_google_is_owed_until_it_does() {
    let events = reported(async |service| {
        service.sold("token-1", 0);
        service
            .google
            .refuses("/acknowledge", StatusCode::BAD_GATEWAY);
        assert_eq!(
            service.claimed(service.jane, "token-1").await.0,
            StatusCode::OK
        );
        assert_eq!(service.acknowledged(), []);

        let sweep = AcknowledgementSweep::new(service.door.clone());
        let cut_short = Acknowledged {
            cut_short: true,
            ..Acknowledged::default()
        };
        assert_eq!(sweep.pass().await, cut_short);

        // Google says no to this one: it waits an hour, and one that waited a day is an Issue of its own.
        service.google.refuses_nothing();
        service
            .google
            .refuses("/acknowledge", StatusCode::BAD_REQUEST);
        service
            .sql("update play_store_purchases set unacknowledged_since = unacknowledged_since - 86400000")
            .await;
        assert_eq!(
            sweep.pass().await,
            Acknowledged {
                refused: 1,
                ..Acknowledged::default()
            }
        );
        assert_eq!(sweep.pass().await, Acknowledged::default());

        service.google.refuses_nothing();
        service
            .sql("update play_store_purchases set next_attempt_at = 0")
            .await;
        assert_eq!(
            sweep.pass().await,
            Acknowledged {
                taken: 1,
                ..Acknowledged::default()
            }
        );
        assert_eq!(sweep.pass().await, Acknowledged::default());
        assert_eq!(service.acknowledged(), [("token-1".to_owned(), json!({}))]);
    });
    let owed = |code: &str| {
        (
            "store.acknowledgement".to_owned(),
            code.to_owned(),
            "error".to_owned(),
        )
    };
    assert_eq!(
        events,
        [
            owed("play_api_server_error"),
            owed("play_acknowledgement_overdue")
        ]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_replaced_purchase_waits_a_day_for_the_one_that_replaced_it() {
    let events = reported(async |service| {
        let sold = service.sold("token-1", 0);
        service.claimed(service.jane, "token-1").await;
        service.on_day(10);
        let replaced = with(
            &in_state(&until(sold, 10), "EXPIRED"),
            json!({ "canceledStateContext": { "replacementCancellation": {} } }),
        );
        service.google.holds("token-1", replaced);

        service.told("1", changed("token-1")).await;
        assert_eq!(
            service.inbox().await,
            [("1".to_owned(), "unsettled".to_owned())]
        );
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 31, renews"]
        );

        service
            .sql("update inbox set received_at = received_at - 86400000, next_attempt_at = 0")
            .await;
        assert_eq!(service.inbox_swept().await.applied, 1);
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, expired (replaced)"]
        );

        // It came after all: the plan is the one it was.
        let successor = service.sold("token-2", 10);
        service.google.holds(
            "token-2",
            with(&successor, json!({ "linkedPurchaseToken": "token-1" })),
        );
        service.told("2", changed("token-2")).await;
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 41, renews"]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_lineage_first_heard_of_by_its_last_purchase_is_named_by_its_first() {
    let events = reported(async |service| {
        let replaced = json!({ "canceledStateContext": { "replacementCancellation": {} } });
        let first = service.sold("token-1", 0);
        service.google.holds(
            "token-1",
            with(&in_state(&until(first, 10), "EXPIRED"), replaced.clone()),
        );
        let second = service.sold("token-2", 10);
        let second = with(&in_state(&until(second, 20), "EXPIRED"), replaced);
        service.google.holds(
            "token-2",
            with(&second, json!({ "linkedPurchaseToken": "token-1" })),
        );
        let third = service.sold("token-3", 20);
        service.google.holds(
            "token-3",
            with(&third, json!({ "linkedPurchaseToken": "token-2" })),
        );

        service.on_day(20);
        let (_, claimed) = service.claimed(service.jane, "token-3").await;
        assert_eq!(
            claimed["entitlement"]["production"]["governing"]["startedAt"],
            json!(day(0))
        );

        // The older ones' messages come late, and are no news: Google is asked for the one in force.
        service.google.asked();
        service.told("1", changed("token-2")).await;
        service.told("2", changed("token-1")).await;
        assert_eq!(
            service.google.asked(),
            [
                "/oauth2/v3/certs",
                "/purchases/token-3",
                "/orders/GPA.token-3",
                "/purchases/token-3",
                "/orders/GPA.token-3",
            ]
        );
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 51, renews"]
        );
        assert_eq!(
            service.events().await,
            [
                "started",
                "bound",
                "period_recorded",
                "period_recorded",
                "period_recorded"
            ]
        );
    });
    assert_eq!(events, []);
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn only_our_own_subscription_s_messages_are_kept_and_the_console_s_test_changes_nothing() {
    let events = reported(async |service| {
        service.sold("token-1", 0);
        let seconds = day(0) as u64 / 1000;
        let ours = service.google.identity_token(&claims(seconds));
        let forged = service.google.forged_token(&claims(seconds));
        let mut strangers = claims(seconds);
        strangers["email"] = json!("stranger@project.example");
        let strangers = service.google.identity_token(&strangers);
        let body = message("1", changed("token-1"));

        for authorization in [
            None,
            Some(format!("Basic {ours}")),
            Some(format!("Bearer {forged}")),
            Some(format!("Bearer {strangers}")),
        ] {
            assert_eq!(
                service.posted(&body, authorization.as_deref()).await,
                StatusCode::BAD_REQUEST
            );
        }
        assert_eq!(service.inbox().await, []);
        assert_eq!(service.google.asked(), ["/oauth2/v3/certs"]);

        let test = json!({ "testNotification": { "version": "1.0" } });
        assert_eq!(service.told("2", test).await, StatusCode::OK);
        let one_time = json!({ "oneTimeProductNotification": { "purchaseToken": "token-9" } });
        assert_eq!(service.told("3", one_time).await, StatusCode::OK);
        assert_eq!(
            service.told("4", changed("token-nobody-has")).await,
            StatusCode::OK
        );

        assert_eq!(
            service.inbox().await,
            [
                ("2", "play_test"),
                ("3", "play_one_time_product"),
                ("4", "play_api_not_found"),
            ]
            .map(|(id, outcome)| (id.to_owned(), outcome.to_owned()))
        );
        assert_eq!(service.standing().await, [""; 0]);
    });
    assert_eq!(
        events,
        [
            ("store.notification", "play_service_account", "warning"),
            ("store.notification", "play_one_time_product", "error"),
        ]
        .map(|(operation, code, level)| (
            operation.to_owned(),
            code.to_owned(),
            level.to_owned()
        ))
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn a_message_whose_proof_cannot_be_read_has_to_come_again() {
    let events = reported(async |service| {
        service.sold("token-1", 0);
        service.google.refuses("/oauth2", StatusCode::BAD_GATEWAY);
        assert_eq!(
            service.told("1", changed("token-1")).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(service.inbox().await, []);

        service.google.refuses_nothing();
        service.on_day(1);
        assert_eq!(service.told("1", changed("token-1")).await, StatusCode::OK);
        assert_eq!(
            service.inbox().await,
            [("1".to_owned(), "applied".to_owned())]
        );
    });
    assert_eq!(
        events,
        [(
            "store.notification".to_owned(),
            "play_keys_unreachable".to_owned(),
            "error".to_owned()
        )]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn an_answer_nobody_can_read_is_asked_for_again_for_a_day() {
    let events = reported(async |service| {
        let sold = service.sold("token-1", 0);
        service
            .google
            .holds("token-1", in_state(&sold, "SOMETHING_NEW"));
        service
            .google
            .refuses("/orders/GPA.token-2", StatusCode::NOT_FOUND);
        service.sold("token-2", 0);
        service.told("1", changed("token-1")).await;
        service.told("2", changed("token-2")).await;
        assert_eq!(
            service.inbox().await,
            ["1", "2"].map(|id| (id.to_owned(), "unsettled".to_owned()))
        );

        service.google.refuses_nothing();
        service
            .sql("update inbox set received_at = received_at - 86400000, next_attempt_at = 0")
            .await;
        let pass = service.inbox_swept().await;

        assert_eq!((pass.applied, pass.refused), (1, 1));
        assert_eq!(
            service.inbox().await,
            [("1", "play_unknown_state"), ("2", "applied")]
                .map(|(id, outcome)| (id.to_owned(), outcome.to_owned()))
        );
    });
    assert_eq!(
        events,
        [
            ("store.notification", "play_unknown_state", "error"),
            ("store.notification", "play_order_untold", "error"),
            ("sweep.inbox", "play_unknown_state", "error"),
        ]
        .map(|(operation, code, level)| (
            operation.to_owned(),
            code.to_owned(),
            level.to_owned()
        ))
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn what_no_message_told_of_the_hourly_pass_and_a_refresh_find() {
    let events = reported(async |service| {
        let sold = service.sold("token-1", 0);
        let (_, claimed) = service.claimed(service.jane, "token-1").await;
        let governing = &claimed["entitlement"]["production"]["governing"]["subscriptionId"];
        let refresh = format!(
            "/internal/v1/subscriptions/{}/refresh",
            governing.as_str().unwrap()
        );

        // Its renewal's message was lost: due by the end of what was paid for.
        service.on_day(31);
        service.paid_on("token-1", &sold, 30);
        let hourly = service.hourly().pass(&CancellationToken::new()).await;
        assert!(hourly.ok());
        assert_eq!(
            (hourly.play_store_due.checked, hourly.play_store_due.updated),
            (1, 1)
        );
        assert_eq!(hourly.history.environments, []);
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 61, renews"]
        );

        // A message lost in the middle of a month: found once nobody has looked for a week.
        let paid = purchase(&date(0), &date(60), "GPA.token-1..30");
        service.google.holds("token-1", in_state(&paid, "CANCELED"));
        service.on_day(37);
        let quiet = service.hourly().pass(&CancellationToken::new()).await;
        assert_eq!(
            (quiet.play_store_due.checked, quiet.play_store_drift.checked),
            (0, 0)
        );
        service.on_day(39);
        let hourly = service.hourly().pass(&CancellationToken::new()).await;
        assert_eq!(
            (
                hourly.play_store_drift.checked,
                hourly.play_store_drift.drifted
            ),
            (1, 1)
        );
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 60"]
        );

        service.google.holds("token-1", paid);
        let refreshed = service.asked("POST", &refresh, &Value::Null).await;
        assert_eq!(refreshed, (StatusCode::OK, json!({ "seq": 7 })));
        assert_eq!(
            service.standing().await,
            ["token-1: Jane's, active until day 61, renews"]
        );
    });
    assert_eq!(
        events,
        [(
            "sweep.drift".to_owned(),
            "drift".to_owned(),
            "warning".to_owned()
        )]
    );
}

#[test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
fn without_its_settings_google_play_has_no_public_door_and_every_claim_waits() {
    let events = reported(async |mut service| {
        service.sold("token-1", 0);
        service.claimed(service.jane, "token-1").await;
        let account = service
            .asked(
                "GET",
                &format!("/internal/v1/accounts/{}", service.jane),
                &Value::Null,
            )
            .await
            .1;
        let governing = &account["entitlement"]["production"]["governing"]["subscriptionId"];
        let refresh = format!(
            "/internal/v1/subscriptions/{}/refresh",
            governing.as_str().unwrap()
        );
        (service.public, service.internal) = routers(&service.ledger, &service.app_store, None);

        let closed = (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "code": "store_api_unavailable" }),
        );
        assert_eq!(
            service.told("1", changed("token-1")).await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(service.claimed(service.jane, "token-1").await, closed);
        assert_eq!(service.asked("POST", &refresh, &Value::Null).await, closed);
        let skipped = HourlySweep::new(service.ledger.clone(), service.app_store.clone())
            .pass(&CancellationToken::new())
            .await;
        assert!(skipped.skipped);
    });
    assert_eq!(events, []);
}
