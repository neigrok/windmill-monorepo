use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::time::Duration;

use domain::{
    BillingInterval, Environment, Instant, Lineage, Money, Observation, ObservedPeriod, Ownership,
    Plan, ProductId, Renewal, Span, State, Status, Store, StoreSubscriptionId, StoreTransactionId,
};
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::{
    AccountClaim, Applied, EarlierPurchase, HeldPurchase, Ledger, Notification, Observed,
    PlayStorePurchase, Receipt, Transfer,
};
use url::Url;
use uuid::Uuid;

// An empty database of its own beside the one SUBSCRIPTIONS_TEST_DATABASE_URL names in its path, dropped
// after the test whether or not it passed. The role there must be allowed to create databases.
async fn with_empty_database(test: impl AsyncFnOnce(String)) {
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
    if let Err(panic) = outcome {
        resume_unwind(panic);
    }
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn every_purchase_of_a_lineage_leads_to_the_one_in_force() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let account = Uuid::new_v4();
        apply(&ledger, "first", 0, Some(account), &purchase("first", 0)).await;
        apply(&ledger, "first", 1, None, &purchase("second", 1)).await;
        apply(&ledger, "first", 2, None, &purchase("third", 2)).await;
        // A lineage first heard of by a purchase that had taken the place of two.
        let heard = PlayStorePurchase {
            earlier: vec![earlier("unheard", 0), earlier("between", 2)],
            ..purchase("heard", 3)
        };
        apply(&ledger, "unheard", 3, None, &heard).await;

        let held_by_each = |token: &'static str| {
            let ledger = ledger.clone();
            async move { ledger.play_store_purchase(token).await.unwrap() }
        };

        let first_lineage = Some(HeldPurchase {
            first: StoreSubscriptionId::new("first"),
            started_at: day(0),
            newest: StoreSubscriptionId::new("third"),
            account_id: Some(account),
        });
        for token in ["first", "second", "third"] {
            assert_eq!(held_by_each(token).await, first_lineage, "{token}");
        }
        for token in ["unheard", "between", "heard"] {
            assert_eq!(
                held_by_each(token).await,
                Some(HeldPurchase {
                    first: StoreSubscriptionId::new("unheard"),
                    started_at: day(0),
                    newest: StoreSubscriptionId::new("heard"),
                    account_id: None,
                }),
                "{token}"
            );
        }
        assert_eq!(held_by_each("never sold").await, None);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn a_purchase_that_was_replaced_never_comes_back_into_force() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        apply(&ledger, "first", 0, None, &purchase("first", 0)).await;
        apply(&ledger, "first", 2, None, &purchase("second", 2)).await;

        // Read before the second was bought, and applied after it.
        apply(&ledger, "first", 1, None, &purchase("first", 0)).await;

        for token in ["first", "second"] {
            let held = ledger.play_store_purchase(token).await.unwrap().unwrap();
            assert_eq!(held.newest.as_str(), "second", "{token}");
        }
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn a_word_to_google_is_owed_while_the_purchase_is_somebodys_and_google_waits_for_it() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let account = Uuid::new_v4();
        let waiting = PlayStorePurchase {
            unacknowledged: true,
            ..purchase("first", 0)
        };
        let owed = async || -> Vec<(String, String, bool)> {
            ledger
                .owed_acknowledgements(10)
                .await
                .unwrap()
                .iter()
                .map(|owed| {
                    (
                        owed.token.as_str().to_owned(),
                        owed.account_id.as_str().to_owned(),
                        owed.bought_again,
                    )
                })
                .collect()
        };

        apply(&ledger, "first", 0, None, &waiting).await;
        assert_eq!(owed().await, [], "nobody's");

        claim(&ledger, "first", 1, account, &waiting).await;
        let owed_to_somebody = [("first".to_owned(), account.to_string(), false)];
        assert_eq!(owed().await, owed_to_somebody);

        let first = ledger.owed_acknowledgements(10).await.unwrap().remove(0);
        ledger
            .postpone_acknowledgement(&first, 60_000)
            .await
            .unwrap();
        assert_eq!(owed().await, [], "postponed");
        ledger.postpone_acknowledgement(&first, 0).await.unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        let still_owed = ledger.owed_acknowledgements(10).await.unwrap().remove(0);
        assert!(still_owed.owed_for_ms >= first.owed_for_ms);

        // A later reading that says the same keeps since when, and one that says it is taken ends it.
        apply(&ledger, "first", 2, None, &waiting).await;
        let read_again = ledger.owed_acknowledgements(10).await.unwrap().remove(0);
        assert!(read_again.owed_for_ms >= still_owed.owed_for_ms);
        apply(&ledger, "first", 3, None, &purchase("first", 0)).await;
        assert_eq!(owed().await, [], "acknowledged elsewhere");

        // What a purchase was bought again after is said once, and stays known.
        let bought_again = PlayStorePurchase {
            token: StoreSubscriptionId::new("again"),
            bought_again_after: Some(StoreSubscriptionId::new("first")),
            ..waiting.clone()
        };
        apply(&ledger, "again", 4, Some(account), &bought_again).await;
        let said_no_more = PlayStorePurchase {
            bought_again_after: None,
            ..bought_again
        };
        apply(&ledger, "again", 5, None, &said_no_more).await;
        assert_eq!(
            owed().await,
            [("again".to_owned(), account.to_string(), true)]
        );

        let again = ledger.owed_acknowledgements(10).await.unwrap().remove(0);
        ledger.record_acknowledgement(&again).await.unwrap();
        assert_eq!(owed().await, [], "taken");
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn an_erasure_and_a_transfer_move_the_binding_and_leave_the_purchases() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let [jane, john] = [Uuid::new_v4(), Uuid::new_v4()];
        let waiting = |token| PlayStorePurchase {
            unacknowledged: true,
            ..purchase(token, 0)
        };
        let janes = apply(&ledger, "janes", 0, Some(jane), &waiting("janes")).await;
        apply(&ledger, "other", 0, Some(jane), &waiting("other")).await;

        let transferred = ledger.transfer_binding(janes, john).await.unwrap();
        ledger.erase_account(jane).await.unwrap();

        assert!(matches!(transferred, Transfer::Transferred { .. }));
        let holder = async |token| {
            let held = ledger.play_store_purchase(token).await.unwrap().unwrap();
            (held.newest.as_str().to_owned(), held.account_id)
        };
        assert_eq!(holder("janes").await, ("janes".to_owned(), Some(john)));
        assert_eq!(holder("other").await, ("other".to_owned(), None));
        // Google is told of John's alone: the erased account's is given back.
        let owed: Vec<_> = ledger
            .owed_acknowledgements(10)
            .await
            .unwrap()
            .into_iter()
            .map(|owed| owed.account_id.as_str().to_owned())
            .collect();
        assert_eq!(owed, [john.to_string()]);
        // Google takes an account's name with a purchase alone, so no transfer and no claim owes it one.
        let hints = ledger
            .store_hints(Environment::Production, 10)
            .await
            .unwrap();
        assert_eq!(hints, []);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn only_a_message_of_google_plays_is_kept_without_its_environment() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let message = |store| Notification {
            store,
            id: "1000".to_owned(),
            environment: None,
            signed_payload: "{}".to_owned(),
        };

        let kept = ledger.receive(message(Store::PlayStore)).await.unwrap();
        let refused = ledger.receive(message(Store::AppStore)).await.unwrap_err();

        let Receipt::Kept(kept) = kept else {
            panic!("the inbox kept it before");
        };
        assert_eq!(kept.notification().environment, None);
        assert_eq!(ledger.unsettled(10).await.unwrap(), [kept]);
        assert_eq!(refused.sqlstate(), Some("23514"));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn a_paused_plan_is_due_once_its_day_to_go_on_has_come() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        for (token, resumes_at) in [
            ("soon", Some(day(40))),
            ("later", Some(day(90))),
            ("unsaid", None),
        ] {
            let mut paused = reading(token, 30);
            paused.status.state = State::Paused {
                paused_at: day(30),
                resumes_at,
            };
            ledger
                .apply_purchase(observed(paused, None, None), &purchase(token, 0))
                .await
                .unwrap();
        }

        let due = ledger
            .due_subscriptions(Store::PlayStore, day(40), day(100), None, 10)
            .await
            .unwrap();

        let due: Vec<&str> = due
            .iter()
            .map(|candidate| candidate.lineage.store_subscription_id.as_str())
            .collect();
        assert_eq!(due, ["soon"]);
    })
    .await;
}

fn day(day: i64) -> Instant {
    Instant::from_epoch_millis(1_798_761_600_000 + day * 86_400_000)
}

fn purchase(token: &str, started: i64) -> PlayStorePurchase {
    PlayStorePurchase {
        token: StoreSubscriptionId::new(token),
        started_at: day(started),
        bought_again_after: None,
        unacknowledged: false,
        earlier: vec![],
    }
}

fn earlier(token: &str, started: i64) -> EarlierPurchase {
    EarlierPurchase {
        token: StoreSubscriptionId::new(token),
        started_at: day(started),
    }
}

// Applies a reading of the lineage's plan, and answers the subscription it was applied to.
async fn apply(
    ledger: &Ledger,
    lineage: &str,
    read_on: i64,
    hint: Option<Uuid>,
    purchase: &PlayStorePurchase,
) -> Uuid {
    let observed = observed(reading(lineage, read_on), hint, None);
    match ledger.apply_purchase(observed, purchase).await.unwrap() {
        Applied::Recorded { change, .. } => change.subscription.id.as_str().parse().unwrap(),
        other => panic!("the apply answered {other:?}"),
    }
}

async fn claim(
    ledger: &Ledger,
    lineage: &str,
    read_on: i64,
    account_id: Uuid,
    purchase: &PlayStorePurchase,
) {
    let claim = AccountClaim {
        account_id,
        at: day(read_on),
    };
    let observed = observed(reading(lineage, read_on), None, Some(claim));
    let applied = ledger.apply_purchase(observed, purchase).await.unwrap();
    assert!(matches!(applied, Applied::Recorded { .. }));
}

fn observed(observation: Observation, hint: Option<Uuid>, claim: Option<AccountClaim>) -> Observed {
    Observed {
        observation,
        hint,
        claim,
        pulled_at: None,
    }
}

// A month of Windmill One that renews, as read on a day of it.
fn reading(lineage: &str, read_on: i64) -> Observation {
    let month = Span {
        start: day(0),
        end: day(30),
    };
    let price = Money::new("12.00", "USD").unwrap();
    Observation {
        lineage: Lineage {
            store: Store::PlayStore,
            environment: Environment::Production,
            store_subscription_id: StoreSubscriptionId::new(lineage),
        },
        observed_at: day(read_on),
        ownership: Ownership::Purchased,
        status: Status {
            plan: Plan::WindmillOne,
            product_id: ProductId::new("works.windmill.app.one.monthly"),
            billing_interval: BillingInterval::new("P1M"),
            started_at: day(0),
            state: State::Active {
                pause_scheduled_for: None,
            },
            current_period: month,
            renewal: Renewal {
                auto_renew: true,
                next_charge: None,
                next_product_id: None,
                cancel_requested_at: None,
            },
            offer: None,
            price: price.clone(),
            storefront: None,
        },
        periods: vec![ObservedPeriod {
            transaction: StoreTransactionId::new(format!("{lineage}..0")),
            span: month,
            price,
            offer_kind: None,
            refunded_at: None,
        }],
    }
}
