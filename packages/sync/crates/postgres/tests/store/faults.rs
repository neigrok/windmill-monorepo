use std::time::Duration;

use sqlx::Executor;
use sqlx::postgres::PgPoolOptions;
use sync_core::id::{RecordId, RecordKey};
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgStore;
use sync_server::errors::{AdapterReport, FaultCause, StoreFault, TransientCause};
use sync_server::ports::store::{
    Batch, LockMode, RowRepository, ScopeLocks, ScopeRepository, Store, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, wait_for_lock_waiters, with_store};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_lock_held_past_the_lock_timeout_is_transient() {
    with_store("lock_timeout", async |store, _pool| {
        let mut locks = ScopeLocks::new();
        locks.create(probe_scope("John Doe"), LockMode::Update);

        let mut holder = store.write().await.unwrap();
        holder.scopes().lock(&locks).await.unwrap();
        let mut waiter = store.write().await.unwrap();
        let timed_out = waiter.scopes().lock(&locks).await;

        let report =
            AdapterReport::new("postgres", "55P03 canceling statement due to lock timeout");
        assert_eq!(
            timed_out,
            Err(StoreFault::Transient(TransientCause::LockTimeout(report)))
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_statement_past_the_statement_timeout_is_a_fault() {
    with_store("statement_timeout", async |store, _pool| {
        let mut locks = ScopeLocks::new();
        locks.create(probe_scope("John Doe"), LockMode::Update);

        let mut holder = store.write().await.unwrap();
        holder.scopes().lock(&locks).await.unwrap();
        let mut waiter = store.write().await.unwrap();
        waiter.connection().execute("set local statement_timeout = 100").await.unwrap();
        let timed_out = waiter.scopes().lock(&locks).await;

        let report = AdapterReport::new(
            "postgres",
            "57014 canceling statement due to statement timeout",
        );
        assert_eq!(
            timed_out,
            Err(StoreFault::Fault(FaultCause::StatementTimeout(report)))
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn id_locks_waiting_past_the_statement_timeout_are_transient() {
    with_store("id_locks_timeout", async |store, _pool| {
        let card = probe_registry().type_id("card").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let keys = [RecordKey::new(card, id)];

        let mut holder = store.write().await.unwrap();
        holder.rows().lock_ids(&keys).await.unwrap();
        let mut waiter = store.write().await.unwrap();
        waiter.connection().execute("set local statement_timeout = 100").await.unwrap();
        let timed_out = waiter.rows().lock_ids(&keys).await;

        let report = AdapterReport::new(
            "postgres",
            "57014 canceling statement due to statement timeout",
        );
        assert_eq!(
            timed_out,
            Err(StoreFault::Transient(TransientCause::LockTimeout(report)))
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_lock_passes_waiting_on_each_other_end_in_one_transient_deadlock() {
    with_store("deadlock", async |store, pool| {
        let mut john = ScopeLocks::new();
        john.create(probe_scope("John Doe"), LockMode::Update);
        let mut jane = ScopeLocks::new();
        jane.create(probe_scope("Jane Doe"), LockMode::Update);

        let mut first = store.write().await.unwrap();
        first.scopes().lock(&john).await.unwrap();
        let mut second = store.write().await.unwrap();
        second.scopes().lock(&jane).await.unwrap();

        let first_pass = async move {
            let locked = first.scopes().lock(&jane).await;
            locked.map(|_| first)
        };
        let second_pass = async {
            wait_for_lock_waiters(&pool, 1).await;
            let locked = second.scopes().lock(&john).await;
            locked.map(|_| second)
        };
        let (first_outcome, second_outcome) = tokio::join!(first_pass, second_pass);

        let mut outcomes: Vec<Result<&str, String>> = [first_outcome, second_outcome]
            .into_iter()
            .map(|outcome| outcome.map(|_| "locked").map_err(|fault| fault.to_string()))
            .collect();
        outcomes.sort();
        assert_eq!(
            outcomes,
            [
                Ok("locked"),
                Err("transient deadlock (postgres: 40P01 deadlock detected)".to_string())
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_snapshot_writing_a_row_committed_after_it_is_a_transient_serialization_failure() {
    with_store("serialization", async |store, pool| {
        let head = probe_scope("John Doe");
        let mut batch = Batch::new();
        batch.put_scope(head.clone());
        store.write().await.unwrap().commit(batch).await.unwrap();

        let mut snapshot = pool.begin_with("begin isolation level repeatable read").await.unwrap();
        snapshot.execute("select seq from sync.scopes").await.unwrap();

        let mut batch = Batch::new();
        batch.put_scope(head.with_seq(Seq::new(1).unwrap()));
        store.write().await.unwrap().commit(batch).await.unwrap();

        let failed = snapshot.execute("update sync.scopes set seq = 2").await.unwrap_err();

        let report = AdapterReport::new(
            "postgres",
            "40001 could not serialize access due to concurrent update",
        );
        assert_eq!(
            store_fault(failed),
            StoreFault::Transient(TransientCause::Serialization(report))
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_exhausted_pool_and_a_closed_one_are_transient() {
    with_store("pool", async |_store, pool| {
        // The timeout also bounds opening the lazy pool's connection, so it allows a loaded host.
        let one_connection =
            PgPoolOptions::new().max_connections(1).acquire_timeout(Duration::from_secs(1));
        let options = (*pool.connect_options()).clone();
        let store = PgStore::new(options, one_connection, probe_registry());

        let holder = store.write().await.unwrap();
        let exhausted = store.write().await.err();
        drop(holder);
        store.pool().close().await;
        let closed = store.write().await.err();

        let exhausted_report = AdapterReport::new(
            "postgres",
            "pool timed out while waiting for an open connection",
        );
        let closed_report = AdapterReport::new(
            "postgres",
            "attempted to acquire a connection on a closed pool",
        );
        assert_eq!(
            exhausted,
            Some(StoreFault::Transient(TransientCause::Pool(
                exhausted_report
            )))
        );
        assert_eq!(
            closed,
            Some(StoreFault::Transient(TransientCause::Shutdown(
                closed_report
            )))
        );
    })
    .await;
}
