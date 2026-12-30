use domain::account::AccountId;
use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::ledger::{Period, PeriodChange};
use domain::membership::Entitlement;
use domain::period_grant::{GrantAnswer, GrantStep, PeriodGrant, PeriodStatement, ToldPeriod};
use domain::server_event::{EventAuthor, ServerEvent};
use uuid::Uuid;

use crate::support::{arrival, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_page_is_copied_once_whoever_else_reads_it_and_never_for_an_account_erased_meanwhile() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (john, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();

        let cursor = database.ledger_cursor().find().await.unwrap();
        let entitlement = Entitlement::new(john.id(), Some(now), None, "{\"a\": 1}".to_owned(), 7);
        let started = ServerEvent {
            key: "subscription 7".to_owned(),
            name: "subscription_started",
            occurred_at: now,
            author: EventAuthor::Account(john.id()),
            properties: vec![("store", "app_store")],
        };
        let mut page = Batch::new();
        page.hold_accounts(vec![john.id()]);
        page.move_ledger_cursor(cursor.clone());
        page.save_entitlement(entitlement.clone());
        page.record_event(started.clone());

        assert_eq!(database.commit(&page, now).await, Ok(()));
        assert_eq!(
            database.commit(&page, now).await,
            moved("subscription_feed_cursor")
        );

        // A ledger that was restored tells of the same event again.
        let mut again = Batch::new();
        again.replace_entitlements();
        again.save_entitlement(entitlement.clone());
        again.record_event(started);
        database.commit(&again, now).await.unwrap();
        let events: Vec<(Option<Uuid>, String)> =
            sqlx::query_as("select user_id, props::text from events")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        assert_eq!(
            events,
            [(
                Some(john.id().uuid()),
                "{\"store\": \"app_store\"}".to_owned()
            )]
        );
        assert_eq!(
            database.entitlements().find(john.id()).await,
            Ok(Some(entitlement))
        );

        let erased = AccountId::new(Uuid::from_u128(9));
        let mut late = Batch::new();
        late.hold_accounts(vec![john.id(), erased]);
        assert_eq!(database.commit(&late, now).await, moved("users"));
        assert_eq!(
            database.accounts().find_standing(&[erased, john.id()]).await,
            Ok(vec![john.id()])
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_erasure_moves_a_grant_under_way_and_its_close_comes_before_any_fund() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (john, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();
        let paid = |id: u128, start: i64| {
            let period = Period {
                id: Uuid::from_u128(id),
                start: EpochMillis::new(start),
                end: EpochMillis::new(start + 1_000_000_000_000),
                has_price: true,
                refunded_at: None,
            };
            let told = ToldPeriod {
                change: PeriodChange::Recorded,
                period: &period,
                occurred_at: now,
                account: Some(john.id()),
                statement: PeriodStatement {
                    epoch: "first".to_owned(),
                    seq: 1,
                },
            };
            PeriodGrant::new(john.id(), &told, now).unwrap()
        };

        let mut copying = Batch::new();
        copying.save_grant(paid(1, 1_700_000_000_000));
        copying.save_grant(paid(2, 1_600_000_000_000));
        database.commit(&copying, now).await.unwrap();
        let grants = database.period_grants();
        let due = async |at: EpochMillis| {
            let due = grants.find_due(at, 10).await.unwrap();
            due.iter().map(|grant| grant.period().as_u128()).collect::<Vec<_>>()
        };
        assert_eq!(due(now).await, [2, 1]);

        let john_paid = grants.find(Uuid::from_u128(1)).await.unwrap().unwrap();
        let mut claiming = Batch::new();
        claiming.save_grant(john_paid.claimed(now));
        database.commit(&claiming, now).await.unwrap();
        let claimed = grants.find(Uuid::from_u128(1)).await.unwrap().unwrap();
        assert_eq!(due(now).await, [2]);

        // The account's row goes while the first grant is on its way to be funded.
        sqlx::query("delete from users").execute(&mut connection).await.unwrap();
        let funded = claimed.clone().answered(GrantStep::Fund, &GrantAnswer::Done, now);
        let mut settling = Batch::new();
        settling.save_grant(funded);
        assert_eq!(
            database.commit(&settling, now).await,
            moved("period_grants")
        );

        let erased = grants.find(Uuid::from_u128(1)).await.unwrap().unwrap();
        let far = EpochMillis::new(4_000_000_000_000);
        assert_eq!(
            (erased.account(), erased.erased_at().is_some()),
            (None, true)
        );
        assert_eq!(due(far).await, [2, 1]);

        let GrantStep::Close { at } = erased.first_step() else {
            panic!("an erased account's grant is closed");
        };
        let closed = erased.answered(GrantStep::Close { at }, &GrantAnswer::Done, now);
        assert!(closed.is_over());
        let mut forgetting = Batch::new();
        forgetting.remove_grant(closed);
        database.commit(&forgetting, now).await.unwrap();
        assert_eq!(due(far).await, [2]);

        let owed = database.owed_unbinds().find_due(far, 10).await.unwrap();
        assert_eq!(
            owed.iter().map(|unbind| unbind.account()).collect::<Vec<_>>(),
            [john.id()]
        );
        let mut refusing = Batch::new();
        refusing.save_unbind(owed[0].clone().refused(far));
        database.commit(&refusing, far).await.unwrap();
        let mut stale = Batch::new();
        stale.remove_unbind(owed[0].clone());
        assert_eq!(
            database.commit(&stale, far).await,
            moved("owed_subscription_unbinds")
        );
        assert_eq!(database.owed_unbinds().find_due(far, 10).await, Ok(vec![]));
    })
    .await;
}
