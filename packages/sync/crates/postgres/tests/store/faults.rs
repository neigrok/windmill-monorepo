use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgConnection};
use sync_core::id::{AccountId, RecordId, RecordKey};
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgStore;
use sync_server::errors::{AdapterReport, FaultCause, OpenError, StoreFault, TransientCause};
use sync_server::ports::store::{
    Batch, Epoch, LockMode, RowAddress, RowRepository, ScopeLocks, ScopeRepository, Store,
    WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, wait_for_lock_waiters, with_store, writable};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_write_to_a_store_that_holds_no_epoch_is_refused_saying_so() {
    with_store("no_epoch", async |store, _pool| {
        let john = AccountId::new("John Doe").unwrap();

        let refused = store.write(&john, &Epoch::new("ep-1").unwrap()).await.map(|_| "opens");

        let report = AdapterReport::new(
            "postgres",
            "sync.meta holds no row, so the store holds no epoch",
        );
        assert_eq!(
            refused,
            Err(OpenError::Store(StoreFault::Fault(FaultCause::Adapter(
                report
            ))))
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_lock_held_past_the_lock_timeout_is_transient() {
    with_store("lock_timeout", async |store, _pool| {
        let mut locks = ScopeLocks::new();
        locks.create(&writable(&probe_scope("John Doe")), LockMode::Update);

        let mut holder = store.maintain().await.unwrap();
        holder.scopes().lock(&locks).await.unwrap();
        let mut waiter = store.maintain().await.unwrap();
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
async fn every_transaction_bounds_its_statements_itself_and_a_maintenance_has_longer() {
    with_store("bounds", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let bounds = async |connection: &mut PgConnection| {
            let bounds = "select current_setting('lock_timeout') || ' for a lock, ' || current_setting('statement_timeout') || ' for a statement'";
            sqlx::query_scalar::<_, String>(bounds).fetch_one(connection).await.unwrap()
        };

        let mut write = store.write(&AccountId::new("John Doe").unwrap(), &Epoch::new("ep-1").unwrap()).await.unwrap();
        let of_a_write = bounds(write.connection()).await;
        write.rollback().await.unwrap();

        let mut maintenance = store.maintain().await.unwrap();
        let of_a_maintenance = bounds(maintenance.connection()).await;
        maintenance.rollback().await.unwrap();

        let mut read = store.read().await.unwrap();
        let of_a_read = bounds(read.connection()).await;
        drop(read);
        let of_the_session = bounds(&mut pool.acquire().await.unwrap()).await;

        assert_eq!(
            [of_a_write, of_a_maintenance, of_a_read, of_the_session],
            [
                "2s for a lock, 5s for a statement",
                "2s for a lock, 1min for a statement",
                "0 for a lock, 5s for a statement",
                "0 for a lock, 0 for a statement",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_statement_that_reads_past_the_statement_timeout_is_a_fault() {
    with_store("statement_timeout", async |store, _pool| {
        let card = probe_registry().type_id("card").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let rows = [RowAddress::new(
            probe_scope("John Doe").key().clone(),
            RecordKey::new(card, id),
        )];

        let mut holder = store.maintain().await.unwrap();
        let locked = "lock table sync.rows, sync.scopes in access exclusive mode";
        holder.connection().execute(locked).await.unwrap();

        let mut reads_rows = store.maintain().await.unwrap();
        let mut reads_overlays = store.maintain().await.unwrap();
        for waiter in [&mut reads_rows, &mut reads_overlays] {
            waiter.connection().execute("set local statement_timeout = 100").await.unwrap();
        }
        let timed_out = [
            reads_rows.rows().lock(&rows).await.map(|_| ()),
            reads_overlays.scopes().lock_governed(&[]).await.map(|_| ()),
        ];

        let read_too_long = [(), ()].map(|()| {
            let report = AdapterReport::new(
                "postgres",
                "57014 canceling statement due to statement timeout",
            );
            Err(StoreFault::Fault(FaultCause::StatementTimeout(report)))
        });
        assert_eq!(timed_out, read_too_long);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn scope_and_id_locks_waiting_past_the_statement_timeout_are_transient() {
    with_store("locks_timeout", async |store, _pool| {
        let mut scopes = ScopeLocks::new();
        scopes.create(&writable(&probe_scope("John Doe")), LockMode::Update);
        let card = probe_registry().type_id("card").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let ids = [RecordKey::new(card, id)];

        let mut holder = store.maintain().await.unwrap();
        holder.scopes().lock(&scopes).await.unwrap();
        holder.rows().lock_ids(&ids).await.unwrap();

        let mut scope_waiter = store.maintain().await.unwrap();
        let mut id_waiter = store.maintain().await.unwrap();
        for waiter in [&mut scope_waiter, &mut id_waiter] {
            waiter.connection().execute("set local statement_timeout = 100").await.unwrap();
        }
        let timed_out = [
            scope_waiter.scopes().lock(&scopes).await.map(|_| ()),
            id_waiter.rows().lock_ids(&ids).await,
        ];

        let waited_too_long = [(), ()].map(|()| {
            let report = AdapterReport::new(
                "postgres",
                "57014 canceling statement due to statement timeout",
            );
            Err(StoreFault::Transient(TransientCause::LockTimeout(report)))
        });
        assert_eq!(timed_out, waited_too_long);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_lock_passes_waiting_on_each_other_end_in_one_transient_deadlock() {
    with_store("deadlock", async |store, pool| {
        let mut john = ScopeLocks::new();
        john.create(&writable(&probe_scope("John Doe")), LockMode::Update);
        let mut jane = ScopeLocks::new();
        jane.create(&writable(&probe_scope("Jane Doe")), LockMode::Update);

        let mut first = store.maintain().await.unwrap();
        first.scopes().lock(&john).await.unwrap();
        let mut second = store.maintain().await.unwrap();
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
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut snapshot = pool.begin_with("begin isolation level repeatable read").await.unwrap();
        snapshot.execute("select seq from sync.scopes").await.unwrap();

        let mut batch = Batch::new();
        batch.put_scope(head.with_seq(Seq::new(1).unwrap()));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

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

        let holder = store.maintain().await.unwrap();
        let exhausted = store.maintain().await.err();
        drop(holder);
        store.pool().close().await;
        let closed = store.maintain().await.err();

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
