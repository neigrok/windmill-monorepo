use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use sqlx::{AssertSqlSafe, PgPool};
use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, ReplicaId, RequestId, ScopeKey, ScopePlace, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::errors::store_fault;
use sync_postgres::store::PgStore;
use sync_server::access::Reader;
use sync_server::errors::{FaultCause, StoreFault, TransientCause};
use sync_server::ports::store::{
    Batch, Epoch, LockMode, ReadTransaction, Replica, ReplicaRepository, Request, RequestKey,
    RequestRepository, ScopeHead, ScopeLocks, ScopeRepository, Store, WriteTransaction,
};
use tokio::time::{sleep, timeout};

use crate::database::with_store;
use crate::measured::IndexReads;

fn at(ms: u64) -> EpochMs {
    EpochMs::new(ms).unwrap()
}

fn phone(n: u64) -> ReplicaId {
    ReplicaId::new(&format!("rp_{n:032x}")).unwrap()
}

// 200,000 replicas and requests and 5,000 small dead scopes, half of each past the horizon of 1,000,000 ms,
// beside four scopes of 5,000 rows and their revisions, with no statistics until the test analyzes them.
// Beside a few thousand entries the planner scans their table whole instead, where that costs it less than
// five hundred keys do.
async fn fill(pool: &PgPool) {
    let seeds = [
        "insert into sync.replicas select 'rp_' || lpad(to_hex(i), 32, '0'), 'John Doe', 2, i * 10 from generate_series(1, 200000) i",
        "insert into sync.results select 'rp_' || lpad(to_hex(i), 32, '0'), n, sha256(''), 'null', 0, sha256('null')
         from generate_series(1, 200000) i, generate_series(1, 2) n",
        "insert into sync.requests select 'John Doe', 'request ' || i, sha256(''), 'done', 'null', i * 10, '[]', sha256('null'), sha256('[]') from generate_series(1, 200000) i",
        "insert into sync.scopes (key, kind, owner, state, seq, counters, digest, open, clock_ms, dead_at)
         select 'acct:Account ' || i || '/probe', 'product', 'Account ' || i, 'dead', 1, '{}', sha256(''), false, 0, i * 400
         from generate_series(1, 5000) i",
        "insert into sync.scopes (key, kind, owner, state, seq, counters, digest, open, clock_ms)
         select 'acct:Large ' || i || '/probe', 'product', 'Large ' || i, 'alive', 1, '{}', sha256(''), false, 0 from generate_series(1, 4) i",
        "insert into sync.rows (scope_id, type, id, seq, state, wire, hash, rc, ru, boot, visible)
         select s.id, 'lap', convert_to('\"lap' || n || '\"', 'UTF8'), n, 'present', '{}', sha256('{}'), 1, 1, true, true
         from sync.scopes s, lateral generate_series(1, case s.state when 'alive' then 5000 else 3 end) n",
        "insert into sync.row_serials select scope_id, type, id, 'no', sha256(''), seq from sync.rows",
        "insert into sync.text_revisions select scope_id, type, id, 'memo', 1, 'Big task', '{}', sha256('Big task'), sha256('{}') from sync.rows",
    ];
    for table in [
        "replicas",
        "results",
        "requests",
        "scopes",
        "rows",
        "row_serials",
        "text_revisions",
    ] {
        let unvisited = format!("alter table sync.{table} set (autovacuum_enabled = false)");
        sqlx::query(AssertSqlSafe(unvisited)).execute(pool).await.unwrap();
    }
    for seed in seeds {
        sqlx::query(AssertSqlSafe(seed)).execute(pool).await.unwrap();
    }
}

// A sweep of every kind step by step and undone, each step with the index entries and the scans it read.
async fn read_by_a_sweep(store: &PgStore) -> Vec<String> {
    let tables = [
        "replicas",
        "results",
        "requests",
        "scopes",
        "rows",
        "row_serials",
        "text_revisions",
    ];
    let horizon = at(1_000_000);
    let mut write = store.maintain().await.unwrap();
    let mut batch = Batch::new();
    let mut steps = Vec::new();

    steps.push((
        "",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    let replicas = write.replicas().find_seen_before(None, horizon, 500).await.unwrap();
    let replicas: Vec<ReplicaId> = replicas.iter().map(|found| *found.key()).collect();
    steps.push((
        "find replicas",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    for replica in write.replicas().lock_all(&replicas).await.unwrap() {
        batch.drop_replica(*replica.id());
    }
    steps.push((
        "lock them",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    let removals = write.count_removals(&batch).await.unwrap();
    steps.push((
        "count results",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    write.results().write(&batch).await.unwrap();
    steps.push((
        "delete results",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    write.replicas().write(&batch).await.unwrap();
    steps.push((
        "delete replicas",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    assert_eq!((removals.replicas(), removals.results()), (500, 1000));

    let requests = write.requests().find_started_before(None, horizon, 500).await.unwrap();
    let requests: Vec<RequestKey> = requests.iter().map(|found| found.key().clone()).collect();
    steps.push((
        "find requests",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    for request in write.requests().lock_started(&requests).await.unwrap().into_keys() {
        batch.drop_request(request);
    }
    steps.push((
        "lock them",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    write.requests().write(&batch).await.unwrap();
    steps.push((
        "delete requests",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    assert_eq!(batch.requests().len(), 500);

    let scopes = write.scopes().find_dead_before(None, horizon, 1).await.unwrap();
    let scopes: BTreeSet<ScopeKey> = scopes.iter().map(|found| found.key().clone()).collect();
    steps.push((
        "find a scope",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    let purged = write.scopes().find_ids(&scopes).await.unwrap();
    steps.push((
        "find its id",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    let rows = write.rows().count(&purged).await.unwrap();
    let revisions = write.revisions().count(&purged).await.unwrap();
    steps.push((
        "count its rows",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    write.revisions().purge(&purged).await.unwrap();
    write.rows().purge(&purged).await.unwrap();
    steps.push((
        "delete them",
        IndexReads::new(write.connection(), "sync", &tables).await,
    ));
    assert_eq!((purged.len(), rows, revisions), (1, 3, 3));

    write.rollback().await.unwrap();

    steps.windows(2).map(|pair| format!("{}: {}", pair[1].0, pair[1].1.since(&pair[0].1))).collect()
}

// Without statistics, as after a restore, and with them, when the planner reads one entry more to find
// replicas and requests: where the index begins, which its plan asks.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweep_reads_only_its_batch_among_hundreds_of_thousands_of_entries_analyzed_or_not() {
    with_store("sweep_reads", async |store, pool| {
        fill(&pool).await;
        let unanalyzed = read_by_a_sweep(&store).await;
        sqlx::query("analyze").execute(&pool).await.unwrap();
        let analyzed = read_by_a_sweep(&store).await;

        let mut its_batch = [
            "find replicas: replicas 500",
            "lock them: replicas 500",
            "count results: results 1000",
            "delete results: results 1000",
            "delete replicas: replicas 500",
            "find requests: requests 500",
            "lock them: requests 500",
            "delete requests: requests 500",
            "find a scope: scopes 1",
            "find its id: scopes 1",
            "count its rows: rows 3, text_revisions 3",
            "delete them: row_serials 6, rows 3, text_revisions 3",
        ];
        assert_eq!(unanalyzed, its_batch);

        its_batch[0] = "find replicas: replicas 501";
        its_batch[5] = "find requests: requests 501";
        assert_eq!(analyzed, its_batch);
    })
    .await;
}

// A snapshot older than a sweep keeps PostgreSQL from dropping what the sweep's batches delete, so their
// index entries stand, dead, before the next one's. A batch that goes on after the last reads none of them,
// the planner's one entry aside.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_batch_goes_past_what_the_batches_before_it_deleted_while_an_older_snapshot_is_open() {
    with_store("sweep_marks", async |store, pool| {
        fill(&pool).await;
        sqlx::query("analyze").execute(&pool).await.unwrap();
        let tables = ["replicas", "requests", "scopes"];
        let horizon = at(1_000_000);
        let mut older = store.read().await.unwrap();
        older.find_clock_floor().await.unwrap();

        let mut batch = Batch::new();
        let mut write = store.maintain().await.unwrap();
        let replicas = write.replicas().find_seen_before(None, horizon, 500).await.unwrap();
        for replica in &replicas {
            batch.drop_replica(*replica.key());
        }
        let requests = write.requests().find_started_before(None, horizon, 500).await.unwrap();
        for request in &requests {
            batch.drop_request(request.key().clone());
        }
        let scopes = write.scopes().find_dead_before(None, horizon, 500).await.unwrap();
        for scope in &scopes {
            let ScopePlace::Product { account, .. } = scope.key().place() else {
                unreachable!("every dead scope filled is a product");
            };
            let owned = Reader::new(Some(&account)).writable(scope.key(), None).unwrap();
            let mut locks = ScopeLocks::new();
            locks.lock(&owned, LockMode::Update);
            let held = write.scopes().lock(&locks).await.unwrap().remove(0);
            batch.purge(held.into_head().purged().unwrap());
        }
        write.commit(batch).await.unwrap();

        let mut reads = Vec::new();
        for (batch, replica, request, scope) in [
            ("from the oldest", None, None, None),
            (
                "after the last",
                replicas.last(),
                requests.last(),
                scopes.last(),
            ),
        ] {
            let mut write = store.maintain().await.unwrap();
            let before = IndexReads::new(write.connection(), "sync", &tables).await;
            let replicas = write.replicas().find_seen_before(replica, horizon, 500).await.unwrap();
            let requests =
                write.requests().find_started_before(request, horizon, 500).await.unwrap();
            let scopes = write.scopes().find_dead_before(scope, horizon, 500).await.unwrap();
            let after = IndexReads::new(write.connection(), "sync", &tables).await;

            assert_eq!(
                (replicas.len(), requests.len(), scopes.len()),
                (500, 500, 500)
            );
            reads.push(format!("{batch}: {}", after.since(&before)));
        }
        assert_eq!(
            reads,
            [
                "from the oldest: replicas 1001, requests 1001, scopes 1000",
                "after the last: replicas 501, requests 501, scopes 500",
            ]
        );
    })
    .await;
}

// What a sweep finds in a store, then what its locks answer, of entries written and bound in turn.
async fn found<S: Store>(store: &S) -> Vec<String> {
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let digest = PayloadDigest::new(&Canonical::new(&Json::Null));
    let request = |name: &str| RequestKey::new(john.clone(), RequestId::new(name).unwrap());
    let tree = |id: &str, died_at: u64| {
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let board = store.registry().type_id("board").unwrap();
        let tree = TreeId::new(id).unwrap();
        ScopeHead::tree(tree, john.clone(), product, board).unwrap().killed(at(died_at))
    };

    let mut batch = Batch::new();
    for (n, last_seen) in [(1, 300), (2, 100), (3, 100), (4, 200), (5, 1_000), (6, 100)] {
        batch.put_replica(Replica::new(phone(n), john.clone(), at(last_seen)));
    }
    for (name, started_at) in [("a", 300), ("b", 100), ("c", 100), ("d", 1_000)] {
        batch.put_request(Request::new(request(name), digest, at(started_at)));
    }
    let purged = tree("b_00000005", 50);
    batch.purge(purged.purged().unwrap());
    for (id, died_at) in [
        ("b_00000001", 300),
        ("b_00000002", 100),
        ("b_00000003", 100),
        ("b_00000004", 1_000),
    ] {
        batch.put_scope(tree(id, died_at));
    }
    store.maintain().await.unwrap().commit(batch).await.unwrap();

    let mut write = store.maintain().await.unwrap();
    let a_day_on = write.replicas().bind(&phone(2), &john, at(86_400_100)).await.unwrap();
    let within_the_day = write.replicas().bind(&phone(4), &john, at(86_400_199)).await.unwrap();
    let rewound = write.replicas().bind(&phone(1), &john, at(150)).await.unwrap();
    let foreign = write.replicas().bind(&phone(3), &jane, at(86_400_100)).await.unwrap();
    let seen = [a_day_on, within_the_day, rewound, foreign];
    let seen = seen.map(|bound| bound.replica().last_seen().get());
    write.commit(Batch::new()).await.unwrap();

    let mut write = store.maintain().await.unwrap();
    let mut found = vec![format!("seen at {seen:?}")];
    let mut after_replica = None;
    let mut after_request = None;
    let mut after_scope = None;
    for limit in [1, 2, 10] {
        let replicas = write
            .replicas()
            .find_seen_before(after_replica.as_ref(), at(1_000), limit)
            .await
            .unwrap();
        let requests = write
            .requests()
            .find_started_before(after_request.as_ref(), at(1_000), limit)
            .await
            .unwrap();
        let scopes =
            write.scopes().find_dead_before(after_scope.as_ref(), at(1_000), limit).await.unwrap();

        let replica_names = replicas.iter().map(|found| {
            let id = found.key().as_str().trim_start_matches("rp_").trim_start_matches('0');
            format!("{id} at {}", found.since().get())
        });
        let request_names = requests
            .iter()
            .map(|found| format!("{} at {}", found.key().id().as_str(), found.since().get()));
        let scope_names = scopes
            .iter()
            .map(|found| format!("{} at {}", found.key().as_str(), found.since().get()));
        let names = replica_names.chain(request_names).chain(scope_names);
        found.push(format!(
            "next {limit}: {}",
            names.collect::<Vec<String>>().join(", ")
        ));

        after_replica = replicas.last().cloned();
        after_request = requests.last().cloned();
        after_scope = scopes.last().cloned();
    }

    let locked = write.replicas().lock_all(&[phone(9), phone(4), phone(2)]).await.unwrap();
    let locked: Vec<String> = locked
        .iter()
        .map(|replica| {
            format!(
                "{} seen at {}",
                replica.account().as_str(),
                replica.last_seen().get()
            )
        })
        .collect();
    let started = write.requests().lock_started(&[request("z"), request("b")]).await.unwrap();
    let started: Vec<String> =
        started.iter().map(|(key, at)| format!("{} at {}", key.id().as_str(), at.get())).collect();
    found.push(format!("locked {locked:?} {started:?}"));
    found
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweep_finds_the_oldest_first_in_either_store_and_a_bind_moves_only_its_own_replica_on() {
    with_store("sweep_finds", async |store, _| {
        let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
        let memory = MemoryStore::new(Arc::clone(store.registry()), tables);

        let expected = [
            "seen at [86400100, 200, 300, 100]",
            "next 1: 3 at 100, b at 100, tree:b_00000002 at 100",
            "next 2: 6 at 100, 4 at 200, c at 100, a at 300, tree:b_00000003 at 100, tree:b_00000001 at 300",
            "next 10: 1 at 300",
            r#"locked ["John Doe seen at 86400100", "John Doe seen at 200"] ["b at 100"]"#,
        ];
        assert_eq!(found(&memory).await, expected);
        assert_eq!(found(&store).await, expected);
    })
    .await;
}

// A replica's version is the row that its last write left: a bind within a day of its date locks it and writes
// none, and one a day after writes it once.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_replicas_binds_write_its_row_once_a_day() {
    with_store("sweep_binds", async |store, pool| {
        let john = AccountId::new("John Doe").unwrap();
        let version =
            "select ctid || ' by ' || xmin || ' seen at ' || last_seen from sync.replicas";

        let mut versions: Vec<String> = Vec::new();
        for now in [
            1_000,
            1_001,
            86_400_999,
            86_401_000,
            172_800_999,
            172_801_000,
        ] {
            let mut write = store.maintain().await.unwrap();
            write.replicas().bind(&phone(1), &john, at(now)).await.unwrap();
            write.commit(Batch::new()).await.unwrap();

            versions.push(sqlx::query_scalar(version).fetch_one(&pool).await.unwrap());
        }
        let seen: Vec<&str> =
            versions.iter().map(|version| version.split_once(" seen at ").unwrap().1).collect();

        assert_eq!(
            seen,
            ["1000", "1000", "1000", "86401000", "86401000", "172801000"]
        );
        assert_eq!(versions[..3], [versions[0].as_str(); 3]);
        assert_eq!(versions[3..5], [versions[3].as_str(); 2]);
    })
    .await;
}

// The place a sweep claims is its transaction's: the server ends one that goes silent or stays at one
// statement past its time, here half a second, and the next claim has the place. The session keeps no
// trace of the bounds.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_sweeping_session_gone_silent_or_slow_is_ended_and_the_next_claim_has_its_place() {
    with_store("sweep_claims", async |store, _| {
        let bounds = "select current_setting('statement_timeout') || ' ' || current_setting('idle_in_transaction_session_timeout')";
        let mut unclaimed = store.maintain().await.unwrap();
        let before: String =
            sqlx::query_scalar(bounds).fetch_one(unclaimed.connection()).await.unwrap();
        unclaimed.rollback().await.unwrap();

        let shortened = "select set_config('statement_timeout', '500', true), set_config('idle_in_transaction_session_timeout', '500', true)";
        let mut silent = store.maintain().await.unwrap();
        let mut beside = store.maintain().await.unwrap();
        let claimed = silent.claim_sweep().await.unwrap();
        sqlx::query(shortened).execute(silent.connection()).await.unwrap();
        let claimed_beside = beside.claim_sweep().await.unwrap();
        beside.rollback().await.unwrap();
        assert_eq!((claimed, claimed_beside), (true, false));

        let takes_over = async {
            loop {
                let mut next = store.maintain().await.unwrap();
                if next.claim_sweep().await.unwrap() {
                    sqlx::query(shortened).execute(next.connection()).await.unwrap();
                    return next;
                }
                next.rollback().await.unwrap();
                sleep(Duration::from_millis(10)).await;
            }
        };
        let mut slow = timeout(Duration::from_secs(20), takes_over).await.unwrap();
        let silent = silent.commit(Batch::new()).await.unwrap_err();
        assert!(matches!(silent, StoreFault::Transient(TransientCause::Connection(_))), "{silent}");

        let slept = sqlx::query("select pg_sleep(20)").execute(slow.connection()).await;
        let slept = store_fault(slept.unwrap_err());
        assert!(matches!(slept, StoreFault::Fault(FaultCause::StatementTimeout(_))), "{slept}");
        slow.rollback().await.unwrap();

        let mut last = store.maintain().await.unwrap();
        assert!(last.claim_sweep().await.unwrap());
        let session = "select pg_backend_pid()";
        let claimer: i32 =
            sqlx::query_scalar(session).fetch_one(last.connection()).await.unwrap();
        last.commit(Batch::new()).await.unwrap();

        let mut others = Vec::new();
        let after: String = loop {
            let mut unclaimed = store.maintain().await.unwrap();
            let pid: i32 =
                sqlx::query_scalar(session).fetch_one(unclaimed.connection()).await.unwrap();
            if pid == claimer {
                break sqlx::query_scalar(bounds).fetch_one(unclaimed.connection()).await.unwrap();
            }
            others.push(unclaimed);
        };
        assert_eq!(after, before);
    })
    .await;
}

// Each row's delete has the server look for a serial that still names it, and it plans that by what most
// scopes are like: here each holds one serial, on a row whose id every scope uses. The ids are long, since
// beside short ones an index that reads the whole scope is planned the dearer by chance.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_large_scopes_purge_reads_its_rows_once_and_each_serial_twice_whatever_other_scopes_hold()
{
    with_store("sweep_serials", async |store, pool| {
        let seeds = [
            "insert into sync.scopes (key, kind, owner, state, seq, counters, digest, open, clock_ms, dead_at)
             select 'acct:Account ' || i || '/probe', 'product', 'Account ' || i, 'dead', 1, '{}', sha256(''), false, 0, 1
             from generate_series(1, 50000) i",
            "insert into sync.rows (scope_id, type, id, seq, state, wire, hash, rc, ru, boot, visible)
             select s.id, 'lap', convert_to('\"lap' || lpad(n::text, 40, '0') || '\"', 'UTF8'), n, 'present', '{}', sha256('{}'), 1, 1, true, true
             from sync.scopes s, lateral generate_series(1, case s.owner when 'Account 1' then 2000 else 1 end) n",
            "analyze",
            "insert into sync.row_serials select scope_id, type, id, 'no', sha256(''), seq from sync.rows",
            "analyze",
        ];
        for seed in seeds {
            sqlx::query(AssertSqlSafe(seed)).execute(&pool).await.unwrap();
        }
        let large = ScopeKey::parse("acct:Account 1/probe").unwrap();

        let mut write = store.maintain().await.unwrap();
        let purged = write.scopes().find_ids(&BTreeSet::from([large])).await.unwrap();
        let before = IndexReads::new(write.connection(), "sync", &["rows", "row_serials"]).await;
        write.rows().purge(&purged).await.unwrap();
        let after = IndexReads::new(write.connection(), "sync", &["rows", "row_serials"]).await;

        assert_eq!(after.since(&before), "row_serials 4000, rows 2000");
    })
    .await;
}
