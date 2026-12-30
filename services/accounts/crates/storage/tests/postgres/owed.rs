use std::time::Duration;

use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::owed::ProductService;
use domain::owed_call::{CallKind, DoorAnswer, Lane, OwedCall, Settlement};
use domain::sign_in::ForkSource;

use crate::support::{arrival, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_claimed_call_is_nobody_elses_until_its_claim_runs_out() {
    with_accounts(async |database, _| {
        let now = EpochMillis::new(1_800_000_000_000);
        let source = ForkSource::parse("learn-to-sail").unwrap();
        let (account, batch) = signed_in(arrival("john-phone", Some("learn-to-sail")), None, now);
        database.commit(&batch, now).await.unwrap();

        let calls = database.owed_calls();
        let owed = calls.find_plant(account.id(), &source).await.unwrap().unwrap();
        let claimed = owed.clone().claimed(now);
        let mut claiming = Batch::new();
        claiming.save_call(claimed.clone());
        let first = database.commit(&claiming, now).await;
        let second = database.commit(&claiming, now).await;

        assert!(owed.is_untouched());
        assert_eq!((first, second), (Ok(()), moved("owed_service_calls")));
        let kept = calls.find_plant(account.id(), &source).await.unwrap();
        assert_eq!(kept, Some(claimed.as_saved()));

        let due = async |at: EpochMillis| {
            let due = calls.find_due(ProductService::Roadmap, Lane::Plants, at, 20).await;
            due.unwrap().len()
        };
        assert_eq!(due(now.after(Duration::from_secs(14))).await, 0);
        assert_eq!(due(now.after(Duration::from_secs(15))).await, 1);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_answer_about_echoes_waits_for_its_name_and_an_end_for_every_service() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        sqlx::raw_sql(
            "insert into owed_service_calls (service, kind, target, body, next_at_ms) values
                 ('journal', 'put-echoes', 'john', '{}', 0),
                 ('journal', 'put-account', 'john', '{}', 5),
                 ('journal', 'put-echoes', 'jane', '{}', 3),
                 ('roadmap', 'revoke-credential', 'phone', '', 0),
                 ('gym', 'revoke-credential', 'phone', '', 0)",
        )
        .execute(&mut connection)
        .await
        .unwrap();

        let calls = database.owed_calls();
        let due = async |service: ProductService| {
            calls.find_due(service, Lane::Prompt, now, 20).await.unwrap()
        };
        let named = |calls: Vec<OwedCall>| -> Vec<(CallKind, String)> {
            calls.iter().map(|call| (call.kind(), call.target().to_owned())).collect()
        };
        assert_eq!(
            named(due(ProductService::Journal).await),
            [
                (CallKind::PutEchoes, "jane".to_owned()),
                (CallKind::PutAccount, "john".to_owned()),
            ]
        );

        let heard = DoorAnswer::Answered {
            status: 204,
            code: None,
            tree: None,
        };
        let mut ended = Vec::new();
        for service in [ProductService::Roadmap, ProductService::Gym] {
            let call = due(service).await.remove(0);
            let Settlement::Kept(acknowledged) = call.settle(&heard, now) else {
                panic!("an end stands until every service has heard of it");
            };
            let mut batch = Batch::new();
            batch.save_call(acknowledged);
            database.commit(&batch, now).await.unwrap();
            ended.push(calls.find_heard(CallKind::RevokeCredential, 20).await.unwrap().len());
        }
        assert_eq!(ended, [0, 2]);
    })
    .await;
}
