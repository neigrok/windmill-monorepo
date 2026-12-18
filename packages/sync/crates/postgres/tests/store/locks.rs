use std::slice;

use futures_util::future::join_all;
use sqlx::Row;
use sqlx::postgres::PgPoolOptions;
use sync_conformance::relay::Relay;
use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, RequestId, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_postgres::errors::store_fault;
use sync_postgres::scopes::ScopeColumns;
use sync_postgres::store::PgStore;
use sync_server::access::Reader;
use sync_server::errors::{AdapterReport, StoreFault, TransientCause};
use sync_server::ports::store::{
    Batch, Epoch, HeldScope, LockMode, ReadTransaction, Replica, ReplicaRepository, Request,
    RequestKey, RequestRepository, RowAddress, RowRepository, ScopeHead, ScopeLocks,
    ScopeRepository, Store, WriteTransaction,
};

use crate::database::{
    probe_registry, probe_scope, probe_tree, row_write, wait_for_lock_waiters, with_store, writable,
};

// A lock's outcome in a word, so whole lists compare: it passed, or waited out the lock timeout.
fn verdict<T>(outcome: Result<T, StoreFault>) -> String {
    let Err(fault) = outcome else {
        return "passes".to_string();
    };

    let report = AdapterReport::new("postgres", "55P03 canceling statement due to lock timeout");
    if fault == StoreFault::Transient(TransientCause::LockTimeout(report)) {
        return "waits".to_string();
    }
    fault.to_string()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn lock_modes_conflict_as_engine_md_orders_them() {
    with_store("lock_modes", async |store, _pool| {
        let pairs = [
            (LockMode::KeyShare, LockMode::NoKeyUpdate),
            (LockMode::KeyShare, LockMode::Update),
            (LockMode::Share, LockMode::NoKeyUpdate),
            (LockMode::NoKeyUpdate, LockMode::NoKeyUpdate),
            (LockMode::NoKeyUpdate, LockMode::KeyShare),
        ];
        let trees = [
            "b_00000001",
            "b_00000002",
            "b_00000003",
            "b_00000004",
            "b_00000005",
        ];
        let heads = trees.map(|tree| probe_tree("John Doe", tree));

        let mut batch = Batch::new();
        for head in &heads {
            batch.put_scope(head.clone());
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut holders = Vec::new();
        for (head, (held, _)) in heads.iter().zip(pairs) {
            let mut locks = ScopeLocks::new();
            locks.lock(&writable(head), held);
            let mut holder = store.maintain().await.unwrap();
            holder.scopes().lock(&locks).await.unwrap();
            holders.push(holder);
        }

        let waiters = heads.iter().zip(pairs).map(|(head, (held, asked))| {
            let store = &store;
            async move {
                let mut locks = ScopeLocks::new();
                locks.lock(&writable(head), asked);
                let mut waiter = store.maintain().await.unwrap();
                let outcome = verdict(waiter.scopes().lock(&locks).await);
                format!("{held:?} then {asked:?}: {outcome}")
            }
        });
        let outcomes = join_all(waiters).await;

        assert_eq!(
            outcomes,
            [
                "KeyShare then NoKeyUpdate: passes",
                "KeyShare then Update: waits",
                "Share then NoKeyUpdate: waits",
                "NoKeyUpdate then NoKeyUpdate: waits",
                "NoKeyUpdate then KeyShare: passes",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_lock_pass_locks_in_key_byte_order_whatever_order_it_is_given() {
    with_store("lock_order", async |store, pool| {
        let registry = probe_registry();
        let lower = probe_scope("ann doe");
        let upper = probe_scope("Zed Doe");

        let mut batch = Batch::new();
        batch.put_scope(lower.clone());
        batch.put_scope(upper.clone());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut columns = ScopeColumns::new(&registry);
        columns.push(lower.key(), None);
        columns.push(upper.key(), None);
        let pass = sqlx::query(
            "select (held.head).key
             from sync.lock_scopes($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
                  as held",
        );
        let locked = columns.bind(pass).bind(["key share", "key share"]).fetch_all(&pool).await;
        let locked: Vec<String> = locked.unwrap().iter().map(|row| row.get("key")).collect();

        assert_eq!(locked, ["acct:Zed Doe/probe", "acct:ann doe/probe"]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn every_lock_a_write_takes_is_held_in_its_mode_until_the_write_ends() {
    with_store("held_locks", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_id("card").unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let seen_at = EpochMs::new(1_000).unwrap();
        let request = RequestKey::new(john.clone(), RequestId::new("Big request").unwrap());

        let product = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = product.key().clone();
        let tree = probe_tree("John Doe", "b_00000001");
        let dying = writable(&tree);
        let overlay = ScopeHead::overlay(jane, TreeId::new("b_00000001").unwrap());

        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let card_id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(card, card_id));

        let mut batch = Batch::new();
        batch.put_scope(product);
        batch.put_scope(tree);
        batch.put_scope(overlay);
        batch.put_row(row_write(&registry, &scope, big_task));
        batch.put_replica(Replica::new(replica, john.clone(), seen_at));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut holder = store.maintain().await.unwrap();
        holder.replicas().bind(&replica, &john, seen_at).await.unwrap();
        holder.requests().lock(&request).await.unwrap();
        holder.rows().lock(slice::from_ref(&address)).await.unwrap();
        holder.scopes().lock_governed(slice::from_ref(&dying)).await.unwrap();

        let mut binder = store.maintain().await.unwrap();
        let mut request_locker = store.maintain().await.unwrap();
        let mut row_locker = store.maintain().await.unwrap();
        let mut row_reader = store.maintain().await.unwrap();
        let mut overlay_reader = store.maintain().await.unwrap();

        let second_bind = async { binder.replicas().bind(&replica, &john, seen_at).await };
        let second_request_lock = async { request_locker.requests().lock(&request).await };
        let second_row_lock = async { row_locker.rows().lock(slice::from_ref(&address)).await };
        let row_share = async {
            let shared = sqlx::query("select 1 from sync.rows for key share");
            shared.execute(row_reader.connection()).await.map_err(store_fault)
        };
        let overlay_share = async {
            let shared =
                sqlx::query("select 1 from sync.scopes where kind = 'overlay' for key share");
            shared.execute(overlay_reader.connection()).await.map_err(store_fault)
        };
        let (bound, request_locked, row_locked, row_shared, overlay_shared) = tokio::join!(
            second_bind,
            second_request_lock,
            second_row_lock,
            row_share,
            overlay_share
        );

        assert_eq!(
            [
                format!("a second bind of the replica {}", verdict(bound)),
                format!("a second lock of the request {}", verdict(request_locked)),
                format!("a second lock of the row {}", verdict(row_locked)),
                format!("a key share on the row {}", verdict(row_shared)),
                format!("a key share on the governed overlay {}", verdict(overlay_shared)),
            ],
            [
                "a second bind of the replica waits",
                "a second lock of the request waits",
                "a second lock of the row waits",
                "a key share on the row passes",
                "a key share on the governed overlay waits",
            ]
        );
    })
    .await;
}

// What was sent by the moment each commit answers: its write and its ROLLBACK. One thread runs here, so a
// rollback that nobody awaits would be sent later.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_commit_whose_write_failed_answers_once_its_rollback_has() {
    with_store("failed_commit", async |_, pool| {
        sqlx::raw_sql("alter table sync.replicas add constraint damaged check (last_n < 5)")
            .execute(&pool)
            .await
            .unwrap();
        let relay = Relay::new(&pool.connect_options()).await.unwrap();
        let store = PgStore::new(
            relay.options().clone(),
            PgPoolOptions::new(),
            probe_registry(),
        );
        let phone = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let replica = Replica::new(phone, john, EpochMs::new(1_000).unwrap());

        let mut sent = Vec::new();
        for _ in 0..3 {
            let mut batch = Batch::new();
            batch.put_replica(replica.clone().with_last_n(IntentNumber::new(5).unwrap()));
            let fails = store.maintain().await.unwrap();
            relay.take();

            let fault = fails.commit(batch).await.unwrap_err();
            sent.push(relay.take().statements());
            assert!(
                fault.to_string().contains("violates check constraint \"damaged\""),
                "{fault}"
            );
        }

        assert_eq!(sent, [2; 3]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_lock_pass_inserts_an_absent_scope_which_its_own_reads_see_and_its_commit_keeps() {
    with_store("lock_pass_insert", async |store, _pool| {
        let created = probe_scope("John Doe");
        let stored = probe_scope("Jane Doe").with_seq(Seq::new(4).unwrap());
        let keys = [created.key().clone(), stored.key().clone()];

        let mut batch = Batch::new();
        batch.put_scope(stored.clone());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut locks = ScopeLocks::new();
        locks.create(&writable(&created), LockMode::NoKeyUpdate);
        locks.create(&writable(&stored), LockMode::Update);
        let mut write = store.maintain().await.unwrap();
        let locked = write.scopes().lock(&locks).await.unwrap();
        let seen = write.scopes().find(&keys).await.unwrap();
        write.commit(Batch::new()).await.unwrap();

        let mut read = store.read().await.unwrap();
        let committed = read.find_scopes(&keys).await.unwrap();

        let both = [stored.clone(), created.clone()];
        assert_eq!(
            locked,
            [
                HeldScope::new(stored, LockMode::Update, false),
                HeldScope::new(created, LockMode::NoKeyUpdate, true)
            ]
        );
        assert_eq!(seen, both);
        assert_eq!(committed, both);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_tree_locks_every_overlay_it_governs_stored_or_inserted_by_its_lock_pass_and_no_other() {
    with_store("governed", async |store, _pool| {
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let big_tree = probe_tree("John Doe", "b_00000001").with_open(true);
        let overlay = |account: &AccountId, tree: &str| {
            ScopeHead::overlay(account.clone(), TreeId::new(tree).unwrap())
        };

        let mut batch = Batch::new();
        batch.put_scope(overlay(&john, "b_00000001"));
        batch.put_scope(overlay(&john, "b_00000002"));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let janes_overlay = overlay(&jane, "b_00000001");
        let janes_overlay = Reader::new(Some(&jane)).writable(janes_overlay.key(), Some(&big_tree));
        let mut locks = ScopeLocks::new();
        locks.create(&janes_overlay.unwrap(), LockMode::NoKeyUpdate);
        let mut write = store.maintain().await.unwrap();
        write.scopes().lock(&locks).await.unwrap();

        let governed = write.scopes().lock_governed(&[writable(&big_tree)]).await.unwrap();

        let keys: Vec<&str> = governed.iter().map(|head| head.key().as_str()).collect();
        assert_eq!(
            keys,
            [
                "acct:Jane Doe/overlay/b_00000001",
                "acct:John Doe/overlay/b_00000001"
            ]
        );
    })
    .await;
}

// An erasure's lock of a tree waits for an overlay's writer while it holds nothing that writer still takes.
// Jane's admission holds John's tree shared, as an overlay's admission does, and only then takes her overlay:
// the erasure, which waits for the tree, holds no overlay yet, so her lock is granted at once and both go on.
// An erasure that took the overlays before the tree would hold hers, and one of the two would end in
// `deadlock detected`.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasures_tree_lock_waits_for_an_overlay_writer_holding_nothing_it_takes() {
    with_store("erasure_tree_order", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let tree = probe_tree("John Doe", "b_00000001");
        let overlay = ScopeHead::overlay(jane.clone(), TreeId::new("b_00000001").unwrap());

        let mut batch = Batch::new();
        batch.put_scope(tree.clone());
        batch.put_scope(overlay.clone());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut writer = store.write(&jane, &Epoch::new("ep-1").unwrap()).await.unwrap();
        sqlx::query("select 1 from sync.scopes where key = $1 for share")
            .bind(tree.key().as_str())
            .execute(writer.connection())
            .await
            .unwrap();

        let mut erasure = store.maintain().await.unwrap();
        let erasing = async {
            let held = erasure.scopes().lock_with_overlays(tree.key()).await;
            let keys = held.map(|held| held.iter().map(|head| head.key().to_string()).collect());
            keys.map_err(|fault| fault.to_string())
        };
        let writing = async {
            wait_for_lock_waiters(&pool, 1).await;
            let overlay_lock = sqlx::query("select 1 from sync.scopes where key = $1 for update")
                .bind(overlay.key().as_str())
                .execute(writer.connection())
                .await;
            writer.commit(Batch::new()).await.unwrap();
            overlay_lock.map(|_| "locked").map_err(|error| error.to_string())
        };
        let (held, overlay_lock) = tokio::join!(erasing, writing);
        erasure.rollback().await.unwrap();

        assert_eq!(overlay_lock, Ok("locked"));
        assert_eq!(
            held,
            Ok(vec![
                "tree:b_00000001".to_string(),
                "acct:Jane Doe/overlay/b_00000001".to_string()
            ])
        );
    })
    .await;
}

// An erasure's lock of an account's requests waits for a sweep while it holds none the sweep takes next. The
// sweep holds John's first request, the erasure waits for it holding nothing, and the sweep then takes his
// second at once and ends. An erasure that locked them in another order than the sweep would hold the
// second, and one of the two would end in `deadlock detected`.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_erasures_request_lock_waits_for_a_sweep_holding_nothing_it_takes() {
    with_store("erasure_request_order", async |store, pool| {
        let john = AccountId::new("John Doe").unwrap();
        let started_at = EpochMs::new(1_000).unwrap();
        let digest = PayloadDigest::new(&Canonical::new(&Json::Null));
        let first = RequestKey::new(john.clone(), RequestId::new("First request").unwrap());
        let second = RequestKey::new(john.clone(), RequestId::new("Second request").unwrap());

        let mut batch = Batch::new();
        batch.put_request(Request::new(first.clone(), digest, started_at));
        batch.put_request(Request::new(second.clone(), digest, started_at));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut sweep = store.maintain().await.unwrap();
        let held_first = sweep.requests().lock_started(slice::from_ref(&first)).await.unwrap();

        let mut erasure = store.maintain().await.unwrap();
        let erasing = async {
            let locked = erasure.requests().lock_owned(&john).await;
            locked.map_err(|fault| fault.to_string())
        };
        let sweeping = async {
            wait_for_lock_waiters(&pool, 1).await;
            let held_second = sweep.requests().lock_started(slice::from_ref(&second)).await;
            sweep.commit(Batch::new()).await.unwrap();
            held_second.map(|held| held.len()).map_err(|fault| fault.to_string())
        };
        let (locked, held_second) = tokio::join!(erasing, sweeping);
        erasure.rollback().await.unwrap();

        assert_eq!((held_first.len(), held_second), (1, Ok(1)));
        assert_eq!(locked, Ok(vec![first, second]));
    })
    .await;
}
