use std::time::Duration;

use domain::account::Close;
use domain::batch::Batch;
use domain::challenge::Signer;
use domain::clock::EpochMillis;
use domain::secrets::Digest;

use crate::support::{arrival, john, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_erased_account_takes_all_that_was_kept_of_it_and_nothing_of_another() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (_, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();
        let account = database.accounts().find_by_email(&john()).await.unwrap().unwrap();
        let mut closing = Batch::new();
        closing.save_account(account.clone().closed(Close::new(now)));
        database.commit(&closing, now).await.unwrap();

        sqlx::raw_sql(
            "insert into events (user_id, name) select id, 'john' from users;
             insert into events (name) values ('nobody');
             insert into server_errors (actor, message) select id, 'john' from users;
             insert into feedback (user_id, message, email) select id, 'john', null from users;
             insert into feedback (message, email) values ('signed out', 'John.Doe@example.com');
             insert into feedback (user_id, message, email)
             values (gen_random_uuid(), 'another', 'john.doe@example.com')",
        )
        .execute(&mut connection)
        .await
        .unwrap();

        let accounts = database.accounts();
        let final_at = now.after(Close::GRACE);
        let found = async |at: EpochMillis| accounts.find_final(at, &[], 10).await.unwrap().len();
        assert_eq!((found(now).await, found(final_at).await), (0, 1));
        assert_eq!(accounts.find_final(final_at, &[account.id()], 10).await.unwrap(), []);

        let closed = accounts.find(account.id()).await.unwrap().unwrap();
        let mut stale = Batch::new();
        stale.erase_account(account);
        let mut erasing = Batch::new();
        erasing.erase_account(closed);
        let refused = database.commit(&stale, final_at).await;
        let erased = database.commit(&erasing, final_at).await;

        assert_eq!((refused, erased), (moved("users"), Ok(())));
        let left: Vec<String> = sqlx::query_scalar(
            "select 'event ' || name from events union all select 'feedback ' || message from feedback
             union all select 'error ' || message from server_errors union all select 'session' from sessions
             union all select 'account' from users order by 1",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(left, ["event nobody", "feedback another"]);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_row_goes_once_its_time_is_over_and_a_few_at_a_time() {
    with_accounts(async |database, mut connection| {
        let day = Duration::from_secs(24 * 60 * 60);
        let now = EpochMillis::new(1_800_000_000_000);
        let (_, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();

        sqlx::query(
            "with john as (select id from users), at as (select $1::bigint as now, 86400000::bigint as day)
             , clients as (
                 insert into oauth_clients (client_id, redirect_uris, client_name, created_at)
                 select id, '{}', id, to_timestamp((now - days * day) / 1000.0)
                 from at, (values ('new', 29), ('forgotten', 31), ('approved', 31)) as client (id, days) returning client_id)
             , grants as (
                 insert into oauth_grants (user_id, client_id, scope, granted_ms, last_used_ms)
                 select john.id, 'approved', 'gym:read', now, now from john, at where exists (select from clients))
             insert into oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, scope, expires_ms,
                                       refresh_expires_ms, rotated_ms)
             select name, name, 'approved', john.id, '', 'gym:read', now, now + lives * day, now - spent * day
             from john, at, (values ('over', 0, null), ('spent', 9, 2), ('just spent', 9, 1), ('good', 9, null))
                 as pair (name, lives, spent)",
        )
        .bind(now.get())
        .execute(&mut connection)
        .await
        .unwrap();
        sqlx::query(
            "insert into challenges (challenge_hash, signer, expires_ms)
             values ('old', 'google', $1 - 1), ('older', 'restore-key', $1 - 2), ('new', 'restore-key', $1 + 1)",
        )
        .bind(now.get())
        .execute(&mut connection)
        .await
        .unwrap();

        let pairs = database.token_pairs().drop_expired(now, now.before(2 * day), 10).await;
        let clients = database.agent_clients().drop_unapproved(now.before(30 * day), 10).await;
        let challenges = [
            database.challenges().drop_expired(now, 1).await,
            database.challenges().drop_expired(now, 1).await,
            database.challenges().drop_expired(now, 1).await,
        ];

        assert_eq!((pairs, clients), (Ok(2), Ok(1)));
        assert_eq!(challenges, [Ok(1), Ok(1), Ok(0)]);
        let left: Vec<String> = sqlx::query_scalar(
            "select token_hash from oauth_tokens union all select client_id from oauth_clients order by 1",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(left, ["approved", "good", "just spent", "new"]);
        let new = Digest::stored("new".to_owned());
        let to_its_signer = database.challenges().find(&new, Signer::RestoreKey).await.unwrap();
        let to_another = database.challenges().find(&new, Signer::Google).await.unwrap();
        assert_eq!((to_its_signer.is_some(), to_another), (true, None));
    })
    .await;
}
