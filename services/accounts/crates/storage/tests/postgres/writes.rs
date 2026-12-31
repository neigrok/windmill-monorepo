use std::time::Duration;

use domain::account::Close;
use domain::batch::Batch;
use domain::caller::SignedIn;
use domain::clock::EpochMillis;
use domain::owed::Owing;
use domain::restore_key::{MadeKey, PublicHalf, RestoreKey, RestoreKeyId};
use domain::secrets::Digest;
use domain::sign_in::CodeTry;

use crate::support::{arrival, john, mailed, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_sign_in_is_read_back_whole_and_each_service_is_owed_what_it_must_hear() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_123);
        let (account, batch) = signed_in(arrival("john-phone", Some("learn-to-sail")), None, now);
        database.commit(&batch, now).await.unwrap();

        let found = database.accounts().find_by_email(&john()).await.unwrap().unwrap();
        let session = database.sessions().find_by_digest(&Digest::new("john-phone")).await;
        let session = session.unwrap().unwrap();
        let owed: Vec<(String, String, String, i64)> = sqlx::query_as(
            "select service, kind, replace(body, $1, 'john'), next_at_ms from owed_service_calls order by kind, id",
        )
        .bind(account.id().uuid().to_string())
        .fetch_all(&mut connection)
        .await
        .unwrap();

        assert_eq!(
            (found.id(), found.name().as_str(), found.version().get()),
            (account.id(), "john.doe", 1)
        );
        assert_eq!(
            (session.account(), session.user_agent().as_str(), session.created_at(), session.expires_at()),
            (account.id(), "Phone", now, now.after(Duration::from_secs(90 * 24 * 60 * 60)))
        );
        let owed: Vec<_> = owed
            .iter()
            .map(|(service, kind, body, at)| (service.as_str(), kind.as_str(), body.as_str(), *at))
            .collect();
        let plant = r#"{"source": "learn-to-sail", "account": "john"}"#;
        let name = r#"{"name": "john.doe", "order": 1}"#;
        assert_eq!(
            owed,
            [
                ("roadmap", "plant-signup-fork", plant, 1_800_000_015_123),
                ("roadmap", "put-account", name, 0),
                ("gym", "put-account", name, 0),
                ("journal", "put-account", name, 0),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn of_two_writes_from_one_reading_the_second_is_refused_whole() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);

        // Two first sign-ins at one address.
        let (_, first) = signed_in(arrival("john-phone", None), None, now);
        let (_, second) = signed_in(arrival("john-laptop", None), None, now);
        database.commit(&first, now).await.unwrap();
        assert_eq!(database.commit(&second, now).await, moved("users"));

        // Two mails that each counted the ones before them.
        let mut first = Batch::new();
        first.save_mail(mailed(&database, "first link", "111111", now).await);
        let mut second = Batch::new();
        second.save_mail(mailed(&database, "second link", "222222", now).await);
        database.commit(&first, now).await.unwrap();
        assert_eq!(database.commit(&second, now).await, moved("magic_links"));

        // Two wrong codes judged at the same count of tries.
        let mailbox = database.sign_in_mails().find_mailbox(&john()).await.unwrap();
        let CodeTry::Wrong(tried) = mailbox.try_code("999999", now) else {
            panic!("a wrong code costs a try");
        };
        let mut wrong = Batch::new();
        wrong.save_mail(tried);
        database.commit(&wrong, now).await.unwrap();
        assert_eq!(database.commit(&wrong, now).await, moved("magic_links"));

        // A sign-in and a close of the account it found standing.
        let standing = database.accounts().find_by_email(&john()).await.unwrap().unwrap();
        let mut close = Batch::new();
        close.save_account(standing.clone().closed(Close::new(now)));
        let (_, crossing) = signed_in(arrival("john-tablet", None), Some(standing), now);
        database.commit(&close, now).await.unwrap();
        assert_eq!(database.commit(&crossing, now).await, moved("users"));

        let counts: (i64, i64, i64, i32) = sqlx::query_as(
            "select (select count(*) from users), (select count(*) from sessions), (select count(*) from magic_links),
                    (select attempts from magic_links)",
        )
        .fetch_one(&mut connection)
        .await
        .unwrap();
        assert_eq!(counts, (1, 1, 1, 1));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_ended_session_is_found_no_more_and_an_ended_account_is_owed_its_erasure_alone() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (account, batch) = signed_in(arrival("john-phone", Some("learn-to-sail")), None, now);
        database.commit(&batch, now).await.unwrap();
        let session = database.sessions().find_by_account(account.id()).await.unwrap().remove(0);

        let mut ending = Batch::new();
        ending.end_session(session.clone());
        ending.owe(Owing::AccountEnded {
            account: account.id(),
        });
        database.commit(&ending, now).await.unwrap();

        let owed: Vec<(String, i64)> = sqlx::query_as(
            "select kind, count(*) from owed_service_calls group by kind order by kind",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(database.sessions().find(session.id()).await.unwrap(), None);
        assert_eq!(
            database.sessions().find_by_account(account.id()).await.unwrap(),
            []
        );
        assert_eq!(database.commit(&ending, now).await, moved("sessions"));
        assert_eq!(
            owed,
            [
                ("erase-account".to_owned(), 3),
                ("revoke-credential".to_owned(), 3)
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_session_keeps_the_key_its_phone_made_last_and_takes_it_along_as_it_goes() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let phone = arrival("john-phone", None);
        let (_, batch) = signed_in(phone.clone(), None, now);
        database.commit(&batch, now).await.unwrap();

        let key_made = |name: u8| MadeKey {
            id: RestoreKeyId::parse(&[name; 32]).unwrap(),
            public_half: PublicHalf::new(&[name; 32], &[name; 32]),
        };
        let first = RestoreKey::new(key_made(1), phone.session);
        let mut kept = Batch::new();
        kept.save_restore_key(first.clone());
        database.commit(&kept, now).await.unwrap();
        assert_eq!(database.commit(&kept, now).await, moved("restore_keys"));

        // Two keys that each took the place of the first.
        let standing =
            database.restore_keys().find_by_session(phone.session).await.unwrap().unwrap();
        let mut second = Batch::new();
        second.save_restore_key(standing.clone().replaced(key_made(2)));
        let mut third = Batch::new();
        third.save_restore_key(standing.replaced(key_made(3)));
        database.commit(&second, now).await.unwrap();
        assert_eq!(database.commit(&third, now).await, moved("restore_keys"));

        let found = database.restore_keys().find(&key_made(2).id).await.unwrap().unwrap();
        assert_eq!(database.restore_keys().find(first.id()).await, Ok(None));
        assert_eq!(
            (found.public_half(), found.session()),
            (&key_made(2).public_half, phone.session)
        );

        sqlx::query("delete from sessions").execute(&mut connection).await.unwrap();
        assert_eq!(
            database.restore_keys().find(&key_made(2).id).await,
            Ok(None)
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_session_beside_another_is_not_written_once_that_one_or_its_account_has_ended() {
    with_accounts(async |database, _| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (_, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();
        let account = database.accounts().find_by_email(&john()).await.unwrap().unwrap();
        let session = database.sessions().find_by_digest(&Digest::new("john-phone")).await;
        let session = session.unwrap().unwrap();
        let standing = SignedIn::new(session.clone(), account.clone(), now).unwrap();
        let next_phone = arrival("next-phone", None).enter_beside(&standing, now);

        let mut sign_out = Batch::new();
        sign_out.end_session(session);
        database.commit(&sign_out, now).await.unwrap();
        assert_eq!(database.commit(&next_phone, now).await, moved("sessions"));

        let mut close = Batch::new();
        close.save_account(account.closed(Close::new(now)));
        database.commit(&close, now).await.unwrap();
        assert_eq!(database.commit(&next_phone, now).await, moved("users"));
        assert_eq!(
            database.sessions().find_by_digest(&Digest::new("next-phone")).await,
            Ok(None)
        );
    })
    .await;
}
