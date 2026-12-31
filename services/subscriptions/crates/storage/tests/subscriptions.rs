use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};

use domain::{
    BillingInterval, EndReason, Ending, Environment, Instant, Lineage, Money, NextCharge,
    Observation, ObservedPeriod, Offer, OfferKind, Ownership, PeriodChange, Plan, ProductId,
    RENEWAL_SLACK, Renewal, Span, State, Status, Store, StoreSubscriptionId, StoreTransactionId,
    Storefront,
};
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::{AccountClaim, Applied, Ledger, Observed, SweepCandidate, SweepCursor};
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
async fn every_state_and_name_the_domain_has_reads_back_as_written_by_lineage_and_by_id() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let at = |day: i64| Instant::from_epoch_millis(1_798_761_600_000 + day * 86_400_000);
        let mut cases: Vec<Observed> = Vec::new();
        for store in Store::ALL {
            for environment in Environment::ALL {
                let mut observation = statement(
                    "bought",
                    State::Active {
                        pause_scheduled_for: None,
                    },
                );
                observation.lineage.store = *store;
                observation.lineage.environment = *environment;
                cases.push(unclaimed(observation, Some(Uuid::new_v4())));
            }
        }
        for reason in EndReason::ALL {
            let ending = Ending {
                at: at(30),
                reason: *reason,
            };
            cases.push(unclaimed(
                statement(
                    &format!("expired {}", reason.name()),
                    State::Expired(ending.clone()),
                ),
                None,
            ));
            cases.push(unclaimed(
                statement(
                    &format!("revoked {}", reason.name()),
                    State::Revoked(ending),
                ),
                None,
            ));
        }
        let states = [
            State::Active {
                pause_scheduled_for: Some(at(20)),
            },
            State::Grace {
                payment_failed_at: at(30),
                grace_ends_at: at(46),
            },
            State::OnHold {
                payment_failed_at: at(30),
            },
            State::Paused {
                paused_at: at(30),
                resumes_at: Some(at(60)),
            },
            State::Paused {
                paused_at: at(30),
                resumes_at: None,
            },
        ];
        for (index, state) in states.into_iter().enumerate() {
            cases.push(unclaimed(
                statement(&format!("{} {index}", state.name()), state),
                None,
            ));
        }
        for (index, kind) in OfferKind::ALL.iter().enumerate() {
            let mut observation = statement(
                kind.name(),
                State::Active {
                    pause_scheduled_for: None,
                },
            );
            observation.status.offer = Some(Offer {
                kind: *kind,
                ends_at: (index % 2 == 0).then(|| at(7)),
            });
            observation.periods[0].offer_kind = Some(*kind);
            cases.push(unclaimed(observation, None));
        }
        let mut cancelled = statement(
            "cancelled and refunded",
            State::Active {
                pause_scheduled_for: None,
            },
        );
        cancelled.status.renewal = Renewal {
            auto_renew: false,
            next_charge: None,
            next_product_id: Some(ProductId::new("works.windmill.app.one.yearly")),
            cancel_requested_at: Some(at(3)),
        };
        cancelled.status.price = Money::new("3.990", "KWD").unwrap();
        cancelled.status.storefront = None;
        cancelled.periods[0].price = Money::new("1800", "JPY").unwrap();
        cancelled.periods[0].refunded_at = Some(at(4));
        cases.push(Observed {
            observation: cancelled,
            hint: None,
            claim: Some(AccountClaim {
                account_id: Uuid::new_v4(),
                at: at(2),
            }),
            pulled_at: Some(at(2)),
        });

        let mut written = Vec::new();
        let mut read = Vec::new();
        let mut read_by_id = Vec::new();
        for observed in cases {
            let lineage = observed.observation.lineage.clone();
            let Applied::Recorded { change, .. } = ledger.apply(observed).await.unwrap() else {
                panic!("an apply recorded nothing")
            };
            let periods = change
                .periods
                .iter()
                .map(|period_change| match period_change {
                    PeriodChange::Written(period) => period.clone(),
                    PeriodChange::Restated(_) => panic!("a new lineage restates nothing"),
                })
                .collect();
            let id = Uuid::parse_str(change.subscription.id.as_str()).unwrap();
            written.push(domain::Ledger {
                subscription: Some(change.subscription),
                periods,
            });
            read.push(ledger.lineage(&lineage).await.unwrap());
            read_by_id.push(ledger.subscription(id).await.unwrap());
        }

        assert_eq!(
            written.len(),
            6 + 2 * EndReason::ALL.len() + 5 + OfferKind::ALL.len() + 1
        );
        assert_eq!(read, written);
        assert_eq!(
            read_by_id,
            written
                .iter()
                .map(|held| held.subscription.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(ledger.subscription(Uuid::new_v4()).await.unwrap(), None);
        ledger.close().await;
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn due_and_stale_subscriptions_filter_order_and_paginate_deterministically() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let hour = 3_600_000_i64;
        let day = 24 * hour;
        let now = Instant::from_epoch_millis(1_801_353_600_000);
        let horizon = Instant::from_epoch_millis(now.epoch_millis() + hour);
        let stale_before = Instant::from_epoch_millis(now.epoch_millis() - 7 * day);
        let slack = RENEWAL_SLACK.as_millis() as i64;

        let make = |id: &str,
                    env: Environment,
                    state: State,
                    end_ms: i64,
                    auto_renew: bool,
                    pulled_at: Option<i64>| {
            let mut obs = statement(id, state);
            obs.lineage.environment = env;
            obs.status.current_period.end = Instant::from_epoch_millis(end_ms);
            obs.status.renewal.auto_renew = auto_renew;
            if !auto_renew {
                obs.status.renewal.next_charge = None;
            }
            Observed {
                observation: obs,
                hint: None,
                claim: None,
                pulled_at: pulled_at.map(Instant::from_epoch_millis),
            }
        };

        // Due cases:
        // 1. Sandbox active renewing within 1h (no renewal slack in sandbox), never verified (NULLS FIRST).
        ledger
            .apply(make(
                "due-sandbox-soon",
                Environment::Sandbox,
                State::Active {
                    pause_scheduled_for: None,
                },
                now.epoch_millis() + hour / 2,
                true,
                None,
            ))
            .await
            .unwrap();
        // 2. Production active renewing whose period ended > 23h ago (period_end + 24h slack <= horizon).
        ledger
            .apply(make(
                "due-prod-slack-soon",
                Environment::Production,
                State::Active {
                    pause_scheduled_for: None,
                },
                now.epoch_millis() - slack + hour / 2,
                true,
                Some(now.epoch_millis() - 10 * day),
            ))
            .await
            .unwrap();
        // 3. Production active non-renewing within 1h (no slack when auto_renew = false).
        ledger
            .apply(make(
                "due-prod-cancelled-soon",
                Environment::Production,
                State::Active {
                    pause_scheduled_for: None,
                },
                now.epoch_millis() + hour / 2,
                false,
                Some(now.epoch_millis() - 8 * day),
            ))
            .await
            .unwrap();
        // 4. Grace whose grace_ends_at has passed.
        ledger
            .apply(make(
                "due-grace-past",
                Environment::Production,
                State::Grace {
                    payment_failed_at: Instant::from_epoch_millis(now.epoch_millis() - 2 * day),
                    grace_ends_at: Instant::from_epoch_millis(now.epoch_millis() - hour),
                },
                now.epoch_millis() - 2 * day,
                true,
                Some(now.epoch_millis() - day),
            ))
            .await
            .unwrap();
        // 5. OnHold is always due even though accessUntil is null.
        ledger
            .apply(make(
                "due-on-hold",
                Environment::Sandbox,
                State::OnHold {
                    payment_failed_at: Instant::from_epoch_millis(now.epoch_millis() - day),
                },
                now.epoch_millis() - day,
                true,
                Some(now.epoch_millis() - 2 * hour),
            ))
            .await
            .unwrap();

        // Not-due cases:
        // Production active renewing whose period just ended (still has 24h slack -> accessUntil > horizon).
        ledger
            .apply(make(
                "not-due-prod-in-slack",
                Environment::Production,
                State::Active {
                    pause_scheduled_for: None,
                },
                now.epoch_millis() - hour,
                true,
                Some(now.epoch_millis() - 9 * day),
            ))
            .await
            .unwrap();
        // Already verified at `now` (excluded from current pass).
        ledger
            .apply(make(
                "not-due-already-verified",
                Environment::Sandbox,
                State::OnHold {
                    payment_failed_at: Instant::from_epoch_millis(now.epoch_millis() - day),
                },
                now.epoch_millis() - day,
                true,
                Some(now.epoch_millis()),
            ))
            .await
            .unwrap();
        // Paused (stale, not due).
        ledger
            .apply(make(
                "paused-stale",
                Environment::Production,
                State::Paused {
                    paused_at: Instant::from_epoch_millis(now.epoch_millis() - 10 * day),
                    resumes_at: Some(Instant::from_epoch_millis(now.epoch_millis() + 10 * day)),
                },
                now.epoch_millis() - 10 * day,
                false,
                Some(now.epoch_millis() - 10 * day),
            ))
            .await
            .unwrap();
        // Expired and revoked (never due, never stale even with null verified_at).
        ledger
            .apply(make(
                "expired-null-verified",
                Environment::Sandbox,
                State::Expired(Ending {
                    at: Instant::from_epoch_millis(now.epoch_millis() - day),
                    reason: EndReason::Cancelled,
                }),
                now.epoch_millis() - day,
                false,
                None,
            ))
            .await
            .unwrap();
        ledger
            .apply(make(
                "revoked-old-verified",
                Environment::Production,
                State::Revoked(Ending {
                    at: Instant::from_epoch_millis(now.epoch_millis() - day),
                    reason: EndReason::Refunded,
                }),
                now.epoch_millis() - day,
                false,
                Some(now.epoch_millis() - 20 * day),
            ))
            .await
            .unwrap();

        // Due and stale, and of the other store.
        let mut of_play_store = make(
            "of-play-store",
            Environment::Production,
            State::OnHold {
                payment_failed_at: Instant::from_epoch_millis(now.epoch_millis() - 10 * day),
            },
            now.epoch_millis() - 10 * day,
            true,
            None,
        );
        of_play_store.observation.lineage.store = Store::PlayStore;
        ledger.apply(of_play_store).await.unwrap();

        // Paginate due_subscriptions 2 rows at a time without modifying rows (simulating failed pulls):
        // keyset cursor must visit every row once in `(verified_at asc nulls first, id asc)` order.
        let mut due_all: Vec<SweepCandidate> = Vec::new();
        let mut cursor: Option<SweepCursor> = None;
        loop {
            let page = ledger
                .due_subscriptions(Store::AppStore, horizon, now, cursor.as_ref(), 2)
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(SweepCandidate::cursor);
            due_all.extend(page);
        }
        let due_ids: Vec<&str> = due_all
            .iter()
            .map(|c| c.lineage.store_subscription_id.as_str())
            .collect();
        assert_eq!(
            due_ids,
            [
                "due-sandbox-soon",
                "due-prod-slack-soon",
                "due-prod-cancelled-soon",
                "due-grace-past",
                "due-on-hold",
            ]
        );

        // Paginate stale_subscriptions 2 rows at a time: includes NULL and < stale_before, excludes terminal & fresh.
        let mut stale_all: Vec<SweepCandidate> = Vec::new();
        let mut cursor: Option<SweepCursor> = None;
        loop {
            let page = ledger
                .stale_subscriptions(Store::AppStore, stale_before, cursor.as_ref(), 2)
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(SweepCandidate::cursor);
            stale_all.extend(page);
        }
        let stale_ids: Vec<&str> = stale_all
            .iter()
            .map(|c| c.lineage.store_subscription_id.as_str())
            .collect();
        assert_eq!(stale_ids[0], "due-sandbox-soon");
        // Both paused-stale and due-prod-slack-soon share verified_at = now - 10d (ordered by id).
        let mut tied_10d = vec![stale_ids[1], stale_ids[2]];
        tied_10d.sort();
        assert_eq!(tied_10d, ["due-prod-slack-soon", "paused-stale"]);
        assert_eq!(stale_ids[3], "not-due-prod-in-slack");
        assert_eq!(stale_ids[4], "due-prod-cancelled-soon");
        assert_eq!(stale_ids.len(), 5);

        ledger.close().await;
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SUBSCRIPTIONS_TEST_DATABASE_URL")]
async fn sweep_keyset_pagination_handles_multiple_null_verified_at_rows_across_page_boundary() {
    with_empty_database(async |url| {
        let ledger = Ledger::open(&url.parse().unwrap()).await.unwrap();
        let hour = 3_600_000_i64;
        let now = Instant::from_epoch_millis(1_801_353_600_000);
        let horizon = Instant::from_epoch_millis(now.epoch_millis() + hour);

        for name in ["null-a", "null-b", "null-c"] {
            let mut obs = statement(
                name,
                State::OnHold {
                    payment_failed_at: Instant::from_epoch_millis(now.epoch_millis() - hour),
                },
            );
            obs.lineage.environment = Environment::Sandbox;
            ledger.apply(unclaimed(obs, None)).await.unwrap();
        }
        // Also one row with a non-null verified_at to verify NULL -> Some transition too.
        let mut verified = statement(
            "verified-d",
            State::OnHold {
                payment_failed_at: Instant::from_epoch_millis(now.epoch_millis() - hour),
            },
        );
        verified.lineage.environment = Environment::Sandbox;
        ledger
            .apply(Observed {
                observation: verified,
                hint: None,
                claim: None,
                pulled_at: Some(Instant::from_epoch_millis(now.epoch_millis() - 10 * hour)),
            })
            .await
            .unwrap();

        // Paginate 2 rows at a time: page 1 has 2 NULL rows (cursor.verified_at == None),
        // page 2 crosses NULL -> NULL and NULL -> Some cleanly with no duplicates or skips.
        let page1 = ledger
            .due_subscriptions(Store::AppStore, horizon, now, None, 2)
            .await
            .unwrap();
        assert_eq!(page1.len(), 2);
        assert!(page1.iter().all(|c| c.verified_at.is_none()));
        assert!(page1[0].id < page1[1].id);

        let page2 = ledger
            .due_subscriptions(Store::AppStore, horizon, now, Some(&page1[1].cursor()), 2)
            .await
            .unwrap();
        assert_eq!(page2.len(), 2);
        assert!(page2[0].verified_at.is_none());
        assert!(page1[1].id < page2[0].id);
        assert_eq!(
            page2[1].lineage.store_subscription_id.as_str(),
            "verified-d"
        );

        let page3 = ledger
            .due_subscriptions(Store::AppStore, horizon, now, Some(&page2[1].cursor()), 2)
            .await
            .unwrap();
        assert!(page3.is_empty());

        let mut seen: Vec<&str> = page1
            .iter()
            .chain(page2.iter())
            .map(|c| c.lineage.store_subscription_id.as_str())
            .collect();
        seen.sort();
        assert_eq!(seen, ["null-a", "null-b", "null-c", "verified-d"]);

        ledger.close().await;
    })
    .await;
}

fn unclaimed(observation: Observation, hint: Option<Uuid>) -> Observed {
    Observed {
        observation,
        hint,
        claim: None,
        pulled_at: None,
    }
}

// A month of Windmill One stated in the given state, on a lineage of its own.
fn statement(lineage: &str, state: State) -> Observation {
    let start = Instant::from_epoch_millis(1_798_761_600_000);
    let end = Instant::from_epoch_millis(1_801_353_600_000);
    let price = Money::new("12.00", "USD").unwrap();
    Observation {
        lineage: Lineage {
            store: Store::AppStore,
            environment: Environment::Production,
            store_subscription_id: StoreSubscriptionId::new(lineage),
        },
        observed_at: Instant::from_epoch_millis(1_798_761_605_000),
        ownership: Ownership::Purchased,
        status: Status {
            plan: Plan::WindmillOne,
            product_id: ProductId::new("works.windmill.app.one.monthly"),
            billing_interval: BillingInterval::new("P1M"),
            started_at: start,
            state,
            current_period: Span { start, end },
            renewal: Renewal {
                auto_renew: true,
                next_charge: Some(NextCharge {
                    at: end,
                    price: price.clone(),
                }),
                next_product_id: None,
                cancel_requested_at: None,
            },
            offer: None,
            price: price.clone(),
            storefront: Some(Storefront::new("USA")),
        },
        periods: vec![ObservedPeriod {
            transaction: StoreTransactionId::new(format!("{lineage} 1")),
            span: Span { start, end },
            price,
            offer_kind: None,
            refunded_at: None,
        }],
    }
}
