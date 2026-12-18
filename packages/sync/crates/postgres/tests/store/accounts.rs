use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use sync_core::digest::AccountMark;
use sync_core::id::{AccountId, AccountName};
use sync_postgres::store::PgStore;
use sync_server::errors::OpenError;
use sync_server::ports::store::{
    Account, AccountRepository, Batch, Epoch, ReadTransaction, Store, WriteTransaction,
};

use crate::database::{probe_registry, wait_for_lock_waiters, with_store};

// What a write of the account opens to, in a word.
fn opened<T>(outcome: Result<T, OpenError>) -> String {
    match outcome {
        Ok(_) => "opens".to_string(),
        Err(OpenError::Erased) => "refused as erased".to_string(),
        Err(OpenError::Store(fault)) => fault.to_string(),
    }
}

// The account's key as a session of this database holds it, if one does: whole, by a write as by an erasure.
async fn held(pool: &PgPool, account: &AccountId) -> Vec<String> {
    let key = AccountMark::new(account).lock_key();
    sqlx::query_scalar(
        "select mode from pg_locks
         where locktype = 'advisory' and objsubid = 1 and granted
           and database = (select oid from pg_database where datname = current_database())
           and ((classid::bigint << 32) | objid::bigint) = $1
         order by mode",
    )
    .bind(key)
    .fetch_all(pool)
    .await
    .unwrap()
}

// A write of John's waits for his erasure behind its lock, and is refused by the mark the erasure committed
// meanwhile: the mark is read by a statement after the lock's, whose snapshot is taken once it is held. A
// write of Jane's passes by, and a write that came first holds the erasure off until it ends.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_write_that_waited_for_the_accounts_erasure_is_refused_by_the_mark_the_erasure_kept() {
    with_store("erased_waiter", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();

        let first = store.write(&john, &Epoch::new("ep-1").unwrap()).await.unwrap();
        let mut erasure = store.maintain().await.unwrap();
        let ending_first = async {
            wait_for_lock_waiters(&pool, 1).await;
            let held_first = held(&pool, &john).await;
            first.commit(Batch::new()).await.unwrap();
            held_first
        };
        let (locked, held_first) = {
            let mut accounts = erasure.accounts();
            tokio::join!(accounts.lock(&john), ending_first)
        };
        locked.unwrap();

        let epoch = Epoch::new("ep-1").unwrap();
        let waiting = store.write(&john, &epoch);
        let erasing = async {
            wait_for_lock_waiters(&pool, 1).await;
            let held_by_erasure = held(&pool, &john).await;
            let mut batch = Batch::new();
            batch.erase_account(john.clone());
            erasure.commit(batch).await.unwrap();
            held_by_erasure
        };
        let (waited, held_by_erasure) = tokio::join!(waiting, erasing);
        let after = store.write(&john, &Epoch::new("ep-1").unwrap()).await;
        let janes = store.write(&jane, &Epoch::new("ep-1").unwrap()).await;
        let is_erased = store.read().await.unwrap().is_erased(&john).await.unwrap();

        assert_eq!(held_first, ["ExclusiveLock"]);
        assert_eq!(held_by_erasure, ["ExclusiveLock"]);
        assert_eq!(
            [opened(waited), opened(after), opened(janes)],
            ["refused as erased", "refused as erased", "opens"]
        );
        assert!(is_erased);
    })
    .await;
}

// sqlx counts a transaction begun as its BEGIN query is sent, and queues a ROLLBACK when that query fails: the
// one connection a refusal used goes back to the pool holding nothing, and the next write on it commits.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_refusal_inside_the_begin_leaves_its_connection_holding_nothing_for_the_next_write() {
    with_store("erased_refusal", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let options = (*pool.connect_options()).clone();
        let one = PgStore::new(
            options,
            PgPoolOptions::new().max_connections(1),
            probe_registry(),
        );

        let mut erasure = store.maintain().await.unwrap();
        erasure.accounts().lock(&john).await.unwrap();
        let mut batch = Batch::new();
        batch.erase_account(john.clone());
        erasure.commit(batch).await.unwrap();

        let refused = one.write(&john, &Epoch::new("ep-1").unwrap()).await;
        let held_after_refusal = held(&pool, &john).await;
        let next = one.write(&jane, &Epoch::new("ep-1").unwrap()).await.unwrap();
        let held_by_next = held(&pool, &jane).await;
        let mut batch = Batch::new();
        batch.put_account(Account::new(
            jane.clone(),
            AccountName::new("Jane Doe").unwrap(),
        ));
        next.commit(batch).await.unwrap();
        let named =
            one.read().await.unwrap().find_accounts(std::slice::from_ref(&jane)).await.unwrap();

        assert_eq!(opened(refused), "refused as erased");
        assert_eq!(held_after_refusal, Vec::<String>::new());
        assert_eq!(held_by_next, ["ExclusiveLock"]);
        assert_eq!(
            named,
            [Account::new(jane, AccountName::new("Jane Doe").unwrap())]
        );
        one.pool().close().await;
    })
    .await;
}

// A write's BEGIN reads the account's mark as the same 32 bytes whatever a session's
// `standard_conforming_strings`, which a database or a role may turn off.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_write_of_an_erased_account_is_refused_whatever_strings_conform_to() {
    with_store("erased_strings", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let options = (*pool.connect_options()).clone();
        let nonconforming = PgStore::new(
            options.options([("standard_conforming_strings", "off")]),
            PgPoolOptions::new().max_connections(1),
            probe_registry(),
        );

        let mut erasure = store.maintain().await.unwrap();
        erasure.accounts().lock(&john).await.unwrap();
        let mut batch = Batch::new();
        batch.erase_account(john.clone());
        erasure.commit(batch).await.unwrap();

        let refused = nonconforming.write(&john, &Epoch::new("ep-1").unwrap()).await;
        let setting: String = sqlx::query_scalar("show standard_conforming_strings")
            .fetch_one(nonconforming.pool())
            .await
            .unwrap();

        assert_eq!([opened(refused), setting], ["refused as erased", "off"]);
        nonconforming.pool().close().await;
    })
    .await;
}
