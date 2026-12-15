use std::slice;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, RequestId, TreeId};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, Seq};
use sync_postgres::store::PgStore;
use sync_server::ports::store::{
    Account, Batch, BootPosition, Epoch, FeedMark, LockMode, MetaRepository, ReadTransaction,
    Replica, ReplicaRepository, Request, RequestKey, RequestRepository, ResultKey,
    ResultRepository, Revision, RevisionKey, RevisionRepository, RowAddress, RowRepository,
    RowWrite, ScopeHead, ScopeLocks, ScopeRepository, SerialGroup, Store, StoredResult, TextField,
    WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, row_write, with_store};
use crate::measured::RoundTrips;

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn every_port_call_is_one_round_trip_once_its_statement_is_prepared() {
    with_store("round_trips", async |store, pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let board = registry.type_id("board").unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let tree_id = TreeId::new("b_00000001").unwrap();
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();

        let product = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = product.key().clone();
        let tree = ScopeHead::tree(tree_id.clone(), john.clone(), scope.clone(), board).unwrap();
        let tree_key = tree.key().clone();
        let overlay = ScopeHead::overlay(jane, tree_id);

        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let card_id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let card_key = RecordKey::new(card.id(), card_id.clone());
        let address = RowAddress::new(scope.clone(), card_key.clone());
        let title = TextField::new(address.clone(), card.field("title").unwrap().id());
        let body = TextField::new(address.clone(), card.field("body").unwrap().id());
        let first_title = RevisionKey::new(title.clone(), Seq::new(1).unwrap());
        let first_body = RevisionKey::new(body.clone(), Seq::new(1).unwrap());

        let lap = |id: &str, run: &str, no: u64| {
            let row = format!(
                r#"{{"t": "lap", "id": "{id}", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["{run}", "1200:0:r_aaaaaaaaaaaa"]}},
                    "v": {{"no": {no}}}, "seq": 1, "rc": 1200, "ru": 1200}}"#
            );
            Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        };
        let first_lap = lap("lap00001", "run00001", 1);
        let second_lap = lap("lap00002", "run00002", 1);
        let lap_type = first_lap.type_decl().id();
        let lap_no = first_lap.record().type_decl().field("no").unwrap();
        let groups = [
            SerialGroup::new(scope.clone(), first_lap.record(), lap_no),
            SerialGroup::new(scope.clone(), second_lap.record(), lap_no),
        ];
        let lap_key = |row: &Row| RecordKey::new(row.type_decl().id(), row.id().clone());
        let ids = [card_key.clone(), lap_key(&first_lap), lap_key(&second_lap)];
        let run_id = RecordId::new(&Json::String("run00001".into())).unwrap();
        let first_run = RecordKey::new(registry.type_id("run").unwrap(), run_id);
        let first_run = RowAddress::new(scope.clone(), first_run);

        let result_key = ResultKey::new(replica, IntentNumber::new(1).unwrap());
        let request_key = RequestKey::new(john.clone(), RequestId::new("Big request").unwrap());
        let started_at = EpochMs::new(1000).unwrap();

        let mut batch = Batch::new();
        batch.put_scope(product.clone());
        batch.put_scope(tree);
        batch.put_scope(overlay);
        batch.put_row(row_write(&registry, &scope, big_task));
        batch.put_row(RowWrite::new(scope.clone(), &first_lap));
        batch.put_row(RowWrite::new(scope.clone(), &second_lap));
        batch.keep_revision(Revision::new(first_title.clone(), "Big task", Object::default()));
        batch.keep_revision(Revision::new(first_body.clone(), "Big body", Object::default()));
        batch.put_replica(Replica::new(replica, john.clone()));
        batch.put_result(StoredResult::new(result_key, digest, Some(Json::Null), 0));
        batch.put_request(Request::new(request_key.clone(), digest, started_at));

        let mut seeding = store.write().await.unwrap();
        seeding.meta().insert(&Epoch::new("ep-1")).await.unwrap();
        seeding.accounts().put(&[Account::new(john.clone(), "John Doe")]).await.unwrap();
        seeding.commit(batch).await.unwrap();

        let round_trips = RoundTrips::new(&pool.connect_options()).await;
        let one_connection = PgPoolOptions::new().max_connections(1);
        let counted_options = round_trips.options().clone();
        let counted_store = PgStore::new(counted_options, one_connection, Arc::clone(&registry));
        let counted_pool = counted_store.pool().clone();

        let mut locks = ScopeLocks::new();
        locks.lock(tree_key.clone(), LockMode::KeyShare);
        locks.create(product.clone(), LockMode::NoKeyUpdate);
        locks.create(probe_scope("Jane Doe"), LockMode::NoKeyUpdate);

        let whole = BootPosition::new(Seq::new(2).unwrap(), None).unwrap();
        let from_start = FeedMark::new(Seq::ZERO, None);
        let budget = ByteCount::new(1_000_000);

        let mut passes = Vec::new();
        for _ in 0..2 {
            let mut counted = Vec::new();

            let mut write = counted_store.write().await.unwrap();
            counted.push(format!("begin a write: {}", round_trips.take()));

            write.scopes().lock(&locks).await.unwrap();
            counted.push(format!("lock or create three scopes: {}", round_trips.take()));

            write.scopes().find(&[scope.clone(), tree_key.clone()]).await.unwrap();
            counted.push(format!("find two scopes: {}", round_trips.take()));

            write.scopes().lock_governed(slice::from_ref(&tree_key)).await.unwrap();
            counted.push(format!("lock a tree's overlays: {}", round_trips.take()));

            write.rows().lock_ids(&ids).await.unwrap();
            counted.push(format!("lock three ids of two types: {}", round_trips.take()));

            write.rows().find_holders(&ids).await.unwrap();
            counted.push(format!("find three ids' holders: {}", round_trips.take()));

            write.rows().find_max_serials(&groups).await.unwrap();
            counted.push(format!("find two groups' greatest serials: {}", round_trips.take()));

            write.rows().lock(slice::from_ref(&address)).await.unwrap();
            counted.push(format!("lock rows: {}", round_trips.take()));

            write.rows().find_children(slice::from_ref(&first_run), lap_type).await.unwrap();
            counted.push(format!("find a run's laps: {}", round_trips.take()));

            write.rows().find_alive(&scope).await.unwrap();
            counted.push(format!("find a scope's alive rows: {}", round_trips.take()));

            write.revisions().find(&[first_title.clone(), first_body.clone()]).await.unwrap();
            counted.push(format!("find two fields' revisions: {}", round_trips.take()));

            let bound = write.replicas().bind(&replica, &john).await.unwrap();
            counted.push(format!("bind a replica: {}", round_trips.take()));

            write.replicas().lock(&replica).await.unwrap();
            counted.push(format!("lock a replica: {}", round_trips.take()));

            write.results().find(&[result_key]).await.unwrap();
            counted.push(format!("find results: {}", round_trips.take()));

            write.requests().lock(&request_key).await.unwrap();
            counted.push(format!("lock a request: {}", round_trips.take()));

            write.meta().find_epoch().await.unwrap();
            counted.push(format!("find the epoch: {}", round_trips.take()));

            let done = Request::new(request_key.clone(), digest, started_at).done(Json::Null);
            let mut batch = Batch::new();
            batch.put_scope(product.clone().with_seq(Seq::new(2).unwrap()));
            batch.put_row(row_write(&registry, &scope, big_task));
            batch.put_row(RowWrite::new(scope.clone(), &first_lap));
            batch.put_row(RowWrite::new(scope.clone(), &second_lap));
            batch.drop_revision(first_title.clone());
            batch.prune_revisions(title.clone(), 1);
            batch.prune_revisions(body.clone(), 1);
            batch.put_replica(bound.replica().clone().with_last_n(IntentNumber::new(2).unwrap()));
            batch.prune_results(replica, IntentNumber::new(1).unwrap());
            batch.put_request(done);
            write.commit(batch).await.unwrap();
            let committed = round_trips.take();
            counted.push(format!("commit six tables with serials and prunes: {committed}"));
            let released = round_trips.take_once_released(&counted_pool).await;
            counted.push(format!("return the connection: {released}"));

            let untouched = counted_store.write().await.unwrap();
            untouched.commit(Batch::new()).await.unwrap();
            counted.push(format!("begin and commit nothing: {}", round_trips.take()));
            let released = round_trips.take_once_released(&counted_pool).await;
            counted.push(format!("return the connection: {released}"));

            let undone = counted_store.write().await.unwrap();
            undone.rollback().await.unwrap();
            counted.push(format!("begin and roll back: {}", round_trips.take()));
            let released = round_trips.take_once_released(&counted_pool).await;
            counted.push(format!("return the connection: {released}"));

            let mut read = counted_store.read().await.unwrap();
            counted.push(format!("begin a read: {}", round_trips.take()));

            read.find_epoch().await.unwrap();
            counted.push(format!("read the epoch: {}", round_trips.take()));

            read.find_accounts(slice::from_ref(&john)).await.unwrap();
            counted.push(format!("read accounts: {}", round_trips.take()));

            read.find_scopes(slice::from_ref(&scope)).await.unwrap();
            counted.push(format!("read scopes: {}", round_trips.take()));

            read.find_clock_floor().await.unwrap();
            counted.push(format!("read the clock floor: {}", round_trips.take()));

            read.read_boot_page(&scope, &whole, budget).await.unwrap();
            counted.push(format!("read a boot page: {}", round_trips.take()));

            read.holds_visible(&scope, &[card.id(), lap_type]).await.unwrap();
            counted.push(format!("ask two types for a visible row: {}", round_trips.take()));

            read.tally_visible(&scope, card.id()).await.unwrap();
            counted.push(format!("tally a type's visible rows: {}", round_trips.take()));

            read.count_boot_rows(&scope, Seq::new(2).unwrap()).await.unwrap();
            counted.push(format!("count a boot's rows: {}", round_trips.take()));

            read.read_live_page(&scope, &from_start, budget).await.unwrap();
            counted.push(format!("read a live page: {}", round_trips.take()));

            read.find_rows(&scope, card.id()).await.unwrap();
            counted.push(format!("read a type's rows: {}", round_trips.take()));

            read.find_rows_by_ids(&scope, card.id(), slice::from_ref(&card_id)).await.unwrap();
            counted.push(format!("read rows by id: {}", round_trips.take()));

            drop(read);
            let released = round_trips.take_once_released(&counted_pool).await;
            counted.push(format!("end the read and return the connection: {released}"));

            passes.push(counted);
        }

        counted_pool.close().await;
        assert_eq!(
            passes,
            [
                [
                    "begin a write: 2",
                    "lock or create three scopes: 2",
                    "find two scopes: 2",
                    "lock a tree's overlays: 2",
                    "lock three ids of two types: 2",
                    "find three ids' holders: 2",
                    "find two groups' greatest serials: 2",
                    "lock rows: 2",
                    "find a run's laps: 2",
                    "find a scope's alive rows: 2",
                    "find two fields' revisions: 2",
                    "bind a replica: 2",
                    "lock a replica: 2",
                    "find results: 2",
                    "lock a request: 2",
                    "find the epoch: 2",
                    "commit six tables with serials and prunes: 13",
                    "return the connection: 1",
                    "begin and commit nothing: 2",
                    "return the connection: 1",
                    "begin and roll back: 2",
                    "return the connection: 1",
                    "begin a read: 1",
                    "read the epoch: 1",
                    "read accounts: 2",
                    "read scopes: 1",
                    "read the clock floor: 2",
                    "read a boot page: 2",
                    "ask two types for a visible row: 2",
                    "tally a type's visible rows: 2",
                    "count a boot's rows: 2",
                    "read a live page: 1",
                    "read a type's rows: 2",
                    "read rows by id: 1",
                    "end the read and return the connection: 2",
                ],
                [
                    "begin a write: 1",
                    "lock or create three scopes: 1",
                    "find two scopes: 1",
                    "lock a tree's overlays: 1",
                    "lock three ids of two types: 1",
                    "find three ids' holders: 1",
                    "find two groups' greatest serials: 1",
                    "lock rows: 1",
                    "find a run's laps: 1",
                    "find a scope's alive rows: 1",
                    "find two fields' revisions: 1",
                    "bind a replica: 1",
                    "lock a replica: 1",
                    "find results: 1",
                    "lock a request: 1",
                    "find the epoch: 1",
                    "commit six tables with serials and prunes: 7",
                    "return the connection: 1",
                    "begin and commit nothing: 2",
                    "return the connection: 1",
                    "begin and roll back: 2",
                    "return the connection: 1",
                    "begin a read: 1",
                    "read the epoch: 1",
                    "read accounts: 1",
                    "read scopes: 1",
                    "read the clock floor: 1",
                    "read a boot page: 1",
                    "ask two types for a visible row: 1",
                    "tally a type's visible rows: 1",
                    "count a boot's rows: 1",
                    "read a live page: 1",
                    "read a type's rows: 1",
                    "read rows by id: 1",
                    "end the read and return the connection: 2",
                ],
            ]
        );
    })
    .await;
}
