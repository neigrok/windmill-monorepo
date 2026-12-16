use futures_util::future::join_all;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_server::ports::store::{
    Batch, Bound, HeldScope, LockMode, ReadTransaction, Replica, ReplicaRepository, RowRepository,
    ScopeLocks, ScopeRepository, Store, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, wait_for_lock_waiters, with_store, writable};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_binds_of_one_new_replica_insert_it_once_neither_faults_and_the_last_n_stands() {
    with_store("bind_race", async |store, pool| {
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let seen_at = EpochMs::new(1_000).unwrap();

        let mut first = store.maintain().await.unwrap();
        let mut second = store.maintain().await.unwrap();
        let first_bound = first.replicas().bind(&replica, &john, seen_at).await.unwrap();

        let mut batch = Batch::new();
        batch.put_replica(first_bound.replica().clone().with_last_n(IntentNumber::new(1).unwrap()));
        let second_bind = async { second.replicas().bind(&replica, &john, seen_at).await };
        let first_commit = async {
            wait_for_lock_waiters(&pool, 1).await;
            first.commit(batch).await
        };
        let (second_bound, first_commit) = tokio::join!(second_bind, first_commit);
        let second_bound = second_bound.unwrap();
        let second_commit = second.commit(Batch::new()).await;

        let replicas: i64 = sqlx::query_scalar("select count(*) from sync.replicas")
            .fetch_one(&pool)
            .await
            .unwrap();

        let unbound = Replica::new(replica, john, seen_at);
        let committed = unbound.clone().with_last_n(IntentNumber::new(1).unwrap());
        assert_eq!(first_bound, Bound::new(unbound, true));
        assert_eq!(second_bound, Bound::new(committed, false));
        assert_eq!(first_commit, Ok(()));
        assert_eq!(second_commit, Ok(()));
        assert_eq!(replicas, 1);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_lock_passes_creating_one_scope_insert_one_head_and_the_later_locks_it_as_committed() {
    with_store("lock_pass_race", async |store, pool| {
        let created = probe_scope("John Doe");
        let mut locks = ScopeLocks::new();
        locks.create(&writable(&created), LockMode::NoKeyUpdate);

        let mut first = store.maintain().await.unwrap();
        let mut second = store.maintain().await.unwrap();
        let first_locked = first.scopes().lock(&locks).await.unwrap();

        let written = created.clone().with_seq(Seq::new(1).unwrap());
        let mut batch = Batch::new();
        batch.put_scope(written.clone());
        let second_pass = async { second.scopes().lock(&locks).await };
        let first_commit = async {
            wait_for_lock_waiters(&pool, 1).await;
            first.commit(batch).await
        };
        let (second_locked, first_commit) = tokio::join!(second_pass, first_commit);
        let second_locked = second_locked.unwrap();
        let second_commit = second.commit(Batch::new()).await;

        let mut read = store.read().await.unwrap();
        let committed = read.find_scopes(&[created.key().clone()]).await.unwrap();

        assert_eq!(
            first_locked,
            [HeldScope::new(created.clone(), LockMode::NoKeyUpdate, true)]
        );
        assert_eq!(
            second_locked,
            [HeldScope::new(
                written.clone(),
                LockMode::NoKeyUpdate,
                false
            )]
        );
        assert_eq!(first_commit, Ok(()));
        assert_eq!(second_commit, Ok(()));
        assert_eq!(committed, [written]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn writers_locking_many_ids_in_opposite_orders_queue_rather_than_deadlock() {
    with_store("lock_ids_race", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_id("card").unwrap();
        let tag = registry.type_id("tag").unwrap();
        let keys: Vec<RecordKey> = (0..200)
            .flat_map(|n| {
                let card_id = RecordId::new(&Json::String(format!("card{n:04}").into())).unwrap();
                let tag_id = RecordId::new(&Json::String(format!("tag{n:04}").into())).unwrap();
                [RecordKey::new(card, card_id), RecordKey::new(tag, tag_id)]
            })
            .collect();
        let reversed: Vec<RecordKey> = keys.iter().rev().cloned().collect();

        let writers = (0..6).map(|writer| {
            let store = &store;
            let order = match writer % 2 {
                0 => &keys,
                _ => &reversed,
            };
            async move {
                let mut faults = Vec::new();
                for _ in 0..15 {
                    let mut write = store.maintain().await.unwrap();
                    let locked = write.rows().lock_ids(order).await;
                    let committed = write.commit(Batch::new()).await;
                    if let Err(fault) = locked.and(committed) {
                        faults.push(fault.to_string());
                    }
                }
                faults
            }
        });
        let faults: Vec<String> = join_all(writers).await.into_iter().flatten().collect();

        assert_eq!(faults, Vec::<String>::new());
    })
    .await;
}
