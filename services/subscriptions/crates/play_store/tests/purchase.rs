// What one reading of a purchase and its order states, in the domain's words.

use domain::{
    EndReason, Ending, Environment, Instant, Money, NextCharge, Offer, OfferKind, State,
    StoreSubscriptionId,
};
use play_store::purchase::{LineageStart, Order, PurchaseToken, Statement, Unreadable};
use play_store_test_google::{order, purchase};
use serde_json::{Value, json};

fn at(text: &str) -> Instant {
    let days = [
        ("11-01", 0),
        ("11-15", 14),
        ("12-01", 30),
        ("12-08", 37),
        ("12-31", 60),
    ];
    let (_, day) = days.iter().find(|(name, _)| *name == text).unwrap();
    Instant::from_epoch_millis((20_758 + day) * 86_400_000)
}

fn november() -> (Value, Value) {
    (
        purchase("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "GPA.1"),
        order(
            "GPA.1",
            "purchase-1",
            "2026-11-01T00:00:00Z",
            "2026-12-01T00:00:00Z",
        ),
    )
}

fn stated(purchase: &Value, order: &Value, observed_at: Instant) -> Result<Statement, Unreadable> {
    Statement::new(
        &serde_json::from_value(purchase.clone()).unwrap(),
        &serde_json::from_value(order.clone()).unwrap(),
        observed_at,
    )
}

fn state(purchase: &Value, order: &Value, observed_at: Instant) -> State {
    observation(stated(purchase, order, observed_at).unwrap())
        .status
        .state
}

fn observation(statement: Statement) -> domain::Observation {
    let started_at = statement.started_at;
    statement.observation(
        LineageStart {
            first_purchase: StoreSubscriptionId::new("purchase-1"),
            started_at,
        },
        Vec::new(),
    )
}

#[test]
fn a_plan_that_renews_states_its_month_its_price_and_its_next_charge() {
    let (purchase, order) = november();

    let statement = stated(&purchase, &order, at("11-15")).unwrap();

    assert_eq!(statement.environment, Environment::Production);
    assert!(statement.unacknowledged);
    let observation = observation(statement);
    let twelve_dollars = Money::new("12.00", "USD").unwrap();
    assert_eq!(observation.observed_at, at("11-15"));
    assert_eq!(
        observation.status.state,
        State::Active {
            pause_scheduled_for: None
        }
    );
    assert_eq!(
        (
            observation.status.current_period.start,
            observation.status.current_period.end
        ),
        (at("11-01"), at("12-01"))
    );
    assert_eq!(
        observation.status.renewal.next_charge,
        Some(NextCharge {
            at: at("12-01"),
            price: twelve_dollars.clone()
        })
    );
    let periods: Vec<_> = observation
        .periods
        .iter()
        .map(|period| {
            (
                period.transaction.as_str(),
                period.span.start,
                period.span.end,
                &period.price,
                period.refunded_at,
            )
        })
        .collect();
    assert_eq!(
        periods,
        [("GPA.1", at("11-01"), at("12-01"), &twelve_dollars, None)]
    );
}

#[test]
fn each_state_of_googles_reads_as_the_domains_own() {
    let (mut purchase, order) = november();
    let mut states = Vec::new();

    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_IN_GRACE_PERIOD");
    purchase["lineItems"][0]["expiryTime"] = json!("2026-12-08T00:00:00Z");
    states.push(state(&purchase, &order, at("12-01")));

    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_ON_HOLD");
    states.push(state(&purchase, &order, at("12-08")));

    purchase["canceledStateContext"] = json!({ "systemInitiatedCancellation": {} });
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_CANCELED");
    states.push(state(&purchase, &order, at("12-31")));
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_EXPIRED");
    states.push(state(&purchase, &order, at("12-31")));

    let (mut purchase, order) = november();
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_PAUSED");
    purchase["pausedStateContext"] = json!({ "autoResumeTime": "2026-12-31T00:00:00Z" });
    states.push(state(&purchase, &order, at("12-08")));

    let ended = State::Expired(Ending {
        at: at("12-08"),
        reason: EndReason::Billing,
    });
    assert_eq!(
        states,
        [
            State::Grace {
                payment_failed_at: at("12-01"),
                grace_ends_at: at("12-08"),
            },
            State::OnHold {
                payment_failed_at: at("12-01"),
            },
            ended.clone(),
            ended,
            State::Paused {
                paused_at: at("12-01"),
                resumes_at: Some(at("12-31")),
            },
        ]
    );
}

#[test]
fn a_cancelled_plan_runs_to_its_end_and_says_since_when() {
    let (mut purchase, order) = november();
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_CANCELED");
    purchase["canceledStateContext"] =
        json!({ "userInitiatedCancellation": { "cancelTime": "2026-11-15T00:00:00Z" } });

    let running = observation(stated(&purchase, &order, at("11-15")).unwrap()).status;
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_EXPIRED");
    let over = state(&purchase, &order, at("12-08"));

    assert!(running.state.is_active());
    assert_eq!(running.current_period.end, at("12-01"));
    assert!(!running.renewal.auto_renew);
    assert_eq!(running.renewal.next_charge, None);
    assert_eq!(running.renewal.cancel_requested_at, Some(at("11-15")));
    assert_eq!(
        over,
        State::Expired(Ending {
            at: at("12-01"),
            reason: EndReason::Cancelled,
        })
    );
}

#[test]
fn money_given_back_ends_a_plan_only_where_google_ended_it_early() {
    let (mut purchase, mut order) = november();
    order["state"] = json!("REFUNDED");
    order["orderHistory"]["refundEvent"] =
        json!({ "eventTime": "2026-11-15T00:00:00Z", "refundReason": "OTHER" });

    let still_running = observation(stated(&purchase, &order, at("11-15")).unwrap());
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_EXPIRED");
    let ran_out = state(&purchase, &order, at("12-08"));
    purchase["lineItems"][0]["expiryTime"] = json!("2026-11-15T00:00:00Z");
    let withdrawn = state(&purchase, &order, at("11-15"));
    order["orderHistory"]["refundEvent"]["refundReason"] = json!("CHARGEBACK");
    let charged_back = state(&purchase, &order, at("11-15"));
    order["state"] = json!("PARTIALLY_REFUNDED");
    order["orderHistory"] = json!({});
    let a_part_given_back = observation(stated(&purchase, &order, at("11-15")).unwrap());

    assert!(still_running.status.state.is_active());
    assert_eq!(still_running.periods[0].refunded_at, Some(at("11-15")));
    assert_eq!(
        ran_out,
        State::Expired(Ending {
            at: at("12-01"),
            reason: EndReason::Unknown,
        })
    );
    let revoked = |reason| {
        State::Revoked(Ending {
            at: at("11-15"),
            reason,
        })
    };
    assert_eq!(withdrawn, revoked(EndReason::Refunded));
    assert_eq!(charged_back, revoked(EndReason::Chargeback));
    assert_eq!(a_part_given_back.status.state, revoked(EndReason::Refunded));
    assert_eq!(a_part_given_back.periods[0].refunded_at, Some(at("11-15")));
}

#[test]
fn a_part_of_the_money_given_back_leaves_a_running_month_paid() {
    let (purchase, mut order) = november();
    order["state"] = json!("PARTIALLY_REFUNDED");

    let observation = observation(stated(&purchase, &order, at("11-15")).unwrap());

    assert!(observation.status.state.is_active());
    assert_eq!(observation.periods[0].refunded_at, None);
}

#[test]
fn a_purchase_names_its_account_the_one_it_replaced_and_the_one_it_was_bought_again_after() {
    let (mut purchase, order) = november();
    purchase["testPurchase"] = json!({});
    purchase["acknowledgementState"] = json!("ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED");
    purchase["linkedPurchaseToken"] = json!("purchase-0");
    purchase["outOfAppPurchaseContext"] = json!({
        "expiredPurchaseToken": "purchase-9",
        "expiredExternalAccountIdentifiers": { "obfuscatedExternalAccountId": "account-of-the-ended" },
    });

    let bought_again = stated(&purchase, &order, at("11-15")).unwrap();
    purchase["externalAccountIdentifiers"] = json!({ "obfuscatedExternalAccountId": "its-own" });
    let with_its_own = stated(&purchase, &order, at("11-15")).unwrap();

    assert_eq!(bought_again.environment, Environment::Sandbox);
    assert!(!bought_again.unacknowledged);
    assert_eq!(bought_again.linked, PurchaseToken::new("purchase-0"));
    assert_eq!(
        bought_again.bought_again_after,
        PurchaseToken::new("purchase-9")
    );
    assert_eq!(
        bought_again.account.as_deref(),
        Some("account-of-the-ended")
    );
    assert_eq!(with_its_own.account.as_deref(), Some("its-own"));
}

#[test]
fn a_replaced_purchase_says_so() {
    let (mut purchase, order) = november();
    purchase["subscriptionState"] = json!("SUBSCRIPTION_STATE_EXPIRED");
    purchase["lineItems"][0]["expiryTime"] = json!("2026-11-15T00:00:00Z");
    purchase["canceledStateContext"] = json!({ "replacementCancellation": {} });

    let statement = stated(&purchase, &order, at("11-15")).unwrap();

    assert!(statement.replaced);
    assert_eq!(
        observation(statement).status.state,
        State::Expired(Ending {
            at: at("11-15"),
            reason: EndReason::Replaced,
        })
    );
}

#[test]
fn a_free_or_cheaper_beginning_is_an_offer() {
    let (purchase, mut order) = november();
    let phase = "/lineItems/0/subscriptionDetails/offerPhaseDetails";

    *order.pointer_mut(phase).unwrap() = json!({ "freeTrialDetails": {} });
    let free = observation(stated(&purchase, &order, at("11-15")).unwrap()).status;
    *order.pointer_mut(phase).unwrap() = json!({ "introductoryPriceDetails": {} });
    let cheaper = observation(stated(&purchase, &order, at("11-15")).unwrap()).status;

    assert_eq!(
        (free.offer, cheaper.offer),
        (
            Some(Offer {
                kind: OfferKind::FreeTrial,
                ends_at: Some(at("12-01")),
            }),
            Some(Offer {
                kind: OfferKind::Introductory,
                ends_at: None,
            })
        )
    );
}

#[test]
fn prices_are_exact_in_their_own_currency() {
    let (_, mut order) = november();
    let mut prices = Vec::new();

    for price in [
        json!({ "currencyCode": "USD", "units": "12" }),
        json!({ "currencyCode": "EUR", "units": "11", "nanos": 990_000_000 }),
        json!({ "currencyCode": "JPY", "units": "1800" }),
        json!({ "currencyCode": "USD" }),
        json!({ "currencyCode": "USD", "units": "-12" }),
        json!({ "currencyCode": "USD", "units": "1", "nanos": 1_000_000_000 }),
        json!({ "currencyCode": "", "units": "1" }),
    ] {
        order["lineItems"][0]["total"] = price;
        let order: Order = serde_json::from_value(order.clone()).unwrap();
        prices.push(
            order
                .period()
                .map(|period| format!("{} {}", period.price.amount(), period.price.currency())),
        );
    }

    assert_eq!(
        prices,
        [
            Ok("12.00 USD".to_owned()),
            Ok("11.99 EUR".to_owned()),
            Ok("1800 JPY".to_owned()),
            Ok("0.00 USD".to_owned()),
            Err(Unreadable::UnknownValue),
            Err(Unreadable::UnknownValue),
            Err(Unreadable::UnknownValue),
        ]
    );
}

#[test]
fn a_reading_that_lacks_what_decides_access_or_money_states_nothing() {
    let (right_purchase, right_order) = november();
    let purchase_with = |pointer: &str, value| {
        let mut purchase = right_purchase.clone();
        *purchase.pointer_mut(pointer).unwrap() = value;
        stated(&purchase, &right_order, at("11-15")).err()
    };
    let order_with = |pointer: &str, value| {
        let mut order = right_order.clone();
        *order.pointer_mut(pointer).unwrap() = value;
        stated(&right_purchase, &order, at("11-15")).err()
    };
    let details = "/lineItems/0/subscriptionDetails";

    let refusals = [
        purchase_with("/subscriptionState", json!("SUBSCRIPTION_STATE_NEW")),
        purchase_with("/startTime", Value::Null),
        purchase_with("/lineItems", json!([])),
        purchase_with("/lineItems/0/productId", json!("another")),
        purchase_with("/lineItems/0/expiryTime", Value::Null),
        purchase_with("/lineItems/0/expiryTime", json!("soon")),
        order_with("/state", json!("NEW")),
        order_with("/state", json!("REFUNDED")),
        order_with("/lineItems/0/productId", json!("another")),
        order_with("/lineItems/0/total", Value::Null),
        order_with(details, Value::Null),
        order_with(&format!("{details}/servicePeriodStartTime"), Value::Null),
        order_with(&format!("{details}/servicePeriodEndTime"), Value::Null),
    ];

    assert_eq!(
        refusals.map(|refusal| refusal.map(Unreadable::code)),
        [
            Some("play_unknown_state"),
            Some("play_incomplete"),
            Some("play_unknown_product"),
            Some("play_unknown_product"),
            Some("play_incomplete"),
            Some("play_unknown_value"),
            Some("play_unknown_value"),
            Some("play_incomplete"),
            Some("play_unknown_product"),
            Some("play_incomplete"),
            Some("play_incomplete"),
            Some("play_incomplete"),
            Some("play_incomplete"),
        ]
    );
}

#[test]
fn an_observation_carries_the_periods_beside_its_own_once() {
    let (purchase, order) = november();
    let mut october = order.clone();
    october["orderId"] = json!("GPA.0");
    let beside = [&october, &order].map(|order| {
        serde_json::from_value::<Order>(order.clone())
            .unwrap()
            .period()
            .unwrap()
    });

    let observation = stated(&purchase, &order, at("11-15")).unwrap().observation(
        LineageStart {
            first_purchase: StoreSubscriptionId::new("purchase-0"),
            started_at: at("11-01"),
        },
        beside.to_vec(),
    );

    let transactions: Vec<&str> = observation
        .periods
        .iter()
        .map(|period| period.transaction.as_str())
        .collect();
    assert_eq!(transactions, ["GPA.0", "GPA.1"]);
    assert_eq!(
        observation.lineage.store_subscription_id.as_str(),
        "purchase-0"
    );
}
