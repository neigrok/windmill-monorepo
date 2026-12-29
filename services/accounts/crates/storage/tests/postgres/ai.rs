use domain::ai_answer::{AiAnswer, AiAnswers, AiFeature, GivenAnswer};
use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::installation::{Binding, Installation, NetworkAllowance, NetworkCount};
use domain::secrets::Token;

use crate::support::{arrival, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_pass_begun_beside_a_binding_is_counted_for_nobody() {
    with_accounts(async |database, _| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (john, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();

        let credential = Token::new("john-device".to_owned()).digest();
        let mut issuing = Batch::new();
        issuing.save_installation(Installation::new(credential.clone(), now));
        database.commit(&issuing, now).await.unwrap();
        let installations = database.installations();
        let found = installations.find(&credential).await.unwrap().unwrap();

        let Binding::Bound(bound) = found.clone().bound(john.id()) else {
            panic!("an installation nobody holds is bound");
        };
        let mut binding = Batch::new();
        binding.hold_accounts(vec![john.id()]);
        binding.save_installation(bound);
        database.commit(&binding, now).await.unwrap();

        let allowance = NetworkAllowance {
            network: Token::new("a-network".to_owned()).digest(),
            ends_at: EpochMillis::new(1_800_003_600_000),
            most: 1,
        };
        let mut passing = Batch::new();
        passing.save_installation(found);
        passing
            .save_network_count(NetworkCount::new(&allowance).with_one_more(&allowance).unwrap());
        assert_eq!(
            database.commit(&passing, now).await,
            moved("ai_installations")
        );

        let kept = installations.find(&credential).await.unwrap().unwrap();
        assert_eq!(kept.account(), Some(john.id()));
        let counts = database.network_counts();
        assert_eq!(counts.find(&allowance.network).await, Ok(None));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn of_two_passes_at_once_a_network_is_counted_for_each_and_forgotten_when_its_window_ends() {
    with_accounts(async |database, _| {
        let now = EpochMillis::new(1_800_000_000_000);
        let allowance = NetworkAllowance {
            network: Token::new("a-network".to_owned()).digest(),
            ends_at: EpochMillis::new(1_800_003_600_000),
            most: 2,
        };
        let counts = database.network_counts();

        let first = NetworkCount::new(&allowance).with_one_more(&allowance).unwrap();
        let mut counting = Batch::new();
        counting.save_network_count(first);
        assert_eq!(database.commit(&counting, now).await, Ok(()));
        assert_eq!(
            database.commit(&counting, now).await,
            moved("ai_installation_network_limits")
        );

        let used = counts.find(&allowance.network).await.unwrap().unwrap();
        let second = used.with_one_more(&allowance).unwrap();
        let mut counting = Batch::new();
        counting.save_network_count(second.clone());
        database.commit(&counting, now).await.unwrap();
        assert_eq!((second.used(), second.with_one_more(&allowance)), (2, None));

        assert_eq!(counts.drop_expired(now, 10).await, Ok(0));
        assert_eq!(counts.drop_expired(allowance.ends_at, 10).await, Ok(1));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_answer_is_judged_on_the_one_that_stands_and_journal_is_owed_the_last_about_echoes() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (john, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();
        let answers = database.ai_answers();
        let saving = |answers: &AiAnswers, feature: AiFeature, answer: AiAnswer, at: i64| {
            let at = EpochMillis::new(at);
            let given = GivenAnswer {
                feature,
                answer,
                at,
            };
            let mut batch = Batch::new();
            batch.hold_accounts(vec![john.id()]);
            batch.save_answer(answers.replacement(given, now).unwrap());
            batch
        };

        let unasked = answers.find_by_account(john.id()).await.unwrap();
        let on = saving(&unasked, AiFeature::Echoes, AiAnswer::On, 1_000);
        let off = saving(&unasked, AiFeature::Echoes, AiAnswer::Off, 2_000);
        assert_eq!(database.commit(&on, now).await, Ok(()));
        assert_eq!(database.commit(&off, now).await, moved("ai_consent"));

        let asked = answers.find_by_account(john.id()).await.unwrap();
        let off = saving(&asked, AiFeature::Echoes, AiAnswer::Off, 2_000);
        let coach = saving(&asked, AiFeature::Coach, AiAnswer::On, 3_000);
        database.commit(&off, now).await.unwrap();
        database.commit(&coach, now).await.unwrap();

        let stands = answers.find_by_account(john.id()).await.unwrap();
        let shown =
            AiFeature::ALL.map(|feature| stands.find(feature).map(|answer| answer.answer()));
        assert_eq!(shown, [Some(AiAnswer::On), None, Some(AiAnswer::Off)]);
        let owed: Vec<(String, String)> = sqlx::query_as(
            "select service, body from owed_service_calls where kind = 'put-echoes'",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let told = "{\"on\": false, \"answeredAt\": 2000}";
        assert_eq!(owed, [("journal".to_owned(), told.to_owned())]);
    })
    .await;
}
